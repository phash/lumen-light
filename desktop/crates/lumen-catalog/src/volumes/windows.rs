//! Windows-Teil von `volumes` (Spec „Volumes“, „Kartenerkennung“, A48).
//! Reine Hilfsfunktionen sind auf allen Plattformen uebersetzt (Tests); die
//! Quelle `SystemVolumes` (Laufwerksabfrage alle 1,5 s) nur unter Windows.

use std::path::{Component, Path, Prefix};

/// Identitaet eines Laufwerks: Netz → `net:<UNC>` (sonst `net:<Wurzel>`);
/// mit Volume-GUID (`\\?\Volume{…}\`) → `win:{…}`; ohne (z. B. `subst`) →
/// `path:<Laufwerkswurzel>`. `media_serial` (nur `DRIVE_REMOVABLE`): die
/// Volume-GUID eines Kartenlesers haengt am Schacht, nicht an der Karte;
/// die Seriennummer des Dateisystems (wie die vfat/exFAT-UUID unter Linux)
/// haengt dann als `:XXXXXXXX` an, damit zwei Karten im selben Schacht
/// verschiedene Volumes sind (Spec „Kartenerkennung“, Windows).
pub fn windows_identity(
    root: &str,
    remote: bool,
    volume_guid: Option<&str>,
    unc: Option<&str>,
    media_serial: Option<u32>,
) -> String {
    if remote {
        return format!("net:{}", unc.unwrap_or(root));
    }
    match volume_guid {
        Some(g) => {
            let g = g.trim_end_matches('\\');
            let g = g.strip_prefix("\\\\?\\Volume").unwrap_or(g);
            match media_serial {
                Some(n) => format!("win:{g}:{n:08X}"),
                None => format!("win:{g}"),
            }
        }
        None => format!("path:{root}"),
    }
}

/// Ziellaufwerk eines `subst`-Laufwerks aus `QueryDosDeviceW` (`\??\C:\…`).
pub fn subst_target(dos_device: &str) -> Option<char> {
    let rest = dos_device.strip_prefix("\\??\\")?;
    let mut it = rest.chars();
    let letter = it.next()?;
    (letter.is_ascii_alphabetic() && it.next() == Some(':')).then(|| letter.to_ascii_uppercase())
}

/// Systemlaufwerk per Buchstabe (Wurzel von `GetSystemWindowsDirectoryW`),
/// nicht per Volume: ein `subst`-Laufwerk auf C: bleibt erkennbar (A48).
pub fn is_system_drive(letter: char, windir_root: &Path) -> bool {
    let sys = windir_root.components().next().and_then(|c| match c {
        Component::Prefix(p) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => Some(char::from(d)),
            _ => None,
        },
        // Unter Unix (Tests) ist `C:\Windows` ein einziger Pfadteil.
        Component::Normal(n) => {
            let s = n.to_string_lossy();
            let mut it = s.chars();
            match (it.next(), it.next()) {
                (Some(l), Some(':')) if l.is_ascii_alphabetic() => Some(l),
                _ => None,
            }
        }
        _ => None,
    });
    sys.is_some_and(|s| s.eq_ignore_ascii_case(&letter))
}

#[cfg(windows)]
pub use sys::SystemVolumes;

#[cfg(windows)]
mod sys {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::WNet::{
        UNIVERSAL_NAME_INFO_LEVEL, UNIVERSAL_NAME_INFOW, WNetGetUniversalNameW,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BusType1394, BusTypeMmc, BusTypeSd, BusTypeUsb, CreateFileW, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
        GetVolumeNameForVolumeMountPointW, OPEN_EXISTING, QueryDosDeviceW,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SetThreadErrorMode,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
        STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
    };
    use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    use windows_sys::Win32::System::WindowsProgramming::{
        DRIVE_CDROM, DRIVE_NO_ROOT_DIR, DRIVE_REMOTE, DRIVE_REMOVABLE,
    };

    use super::{is_system_drive, subst_target, windows_identity};
    use crate::card::{CardInfo, cards_from_volumes};
    use crate::volumes::{VolumeInfo, VolumeKind, VolumeSource};

    /// Abfrage-Abstand (Spec: 1,5 s).
    const POLL: Duration = Duration::from_millis(1500);
    /// `GetDriveTypeW`: Typ unbekannt.
    const DRIVE_UNKNOWN: u32 = 0;

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn from_wide(buf: &[u16]) -> String {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        OsString::from_wide(&buf[..n])
            .to_string_lossy()
            .into_owned()
    }

    fn drive_type(root: &str) -> u32 {
        let w = wide(root);
        // SAFETY: nullterminierte Zeichenkette.
        unsafe { GetDriveTypeW(w.as_ptr()) }
    }

    /// Label und Seriennummer des Dateisystems; `None` = kein Medium (leere
    /// Kartenleser-Schaechte behalten ihren Buchstaben,
    /// `GetVolumeInformationW` scheitert dann). Nie fuer `DRIVE_REMOTE`
    /// aufrufen: ein getrenntes Netzlaufwerk kann hier lange blockieren.
    fn volume_info(root: &str) -> Option<(String, u32)> {
        let w = wide(root);
        let mut label = [0u16; 261];
        let mut serial = 0u32;
        let mut maxlen = 0u32;
        let mut flags = 0u32;
        let mut fs = [0u16; 261];
        // SAFETY: alle Puffer leben bis zum Ende des Aufrufs, Laengen passen.
        let ok = unsafe {
            GetVolumeInformationW(
                w.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                &raw mut serial,
                &raw mut maxlen,
                &raw mut flags,
                fs.as_mut_ptr(),
                fs.len() as u32,
            )
        };
        (ok != 0).then(|| (from_wide(&label), serial))
    }

    fn volume_guid(root: &str) -> Option<String> {
        let w = wide(root);
        let mut buf = [0u16; 64];
        // SAFETY: Puffer mit 64 Zeichen (GUID-Pfad hat 49).
        let ok = unsafe {
            GetVolumeNameForVolumeMountPointW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32)
        };
        (ok != 0).then(|| from_wide(&buf))
    }

    fn universal_name(root: &str) -> Option<String> {
        let w = wide(root);
        let mut buf = vec![0u8; 2048];
        let mut size = buf.len() as u32;
        // SAFETY: Puffer und Groesse passen; Ergebnis beginnt mit
        // UNIVERSAL_NAME_INFOW, dessen Zeiger in denselben Puffer zeigt.
        let rc = unsafe {
            WNetGetUniversalNameW(
                w.as_ptr(),
                UNIVERSAL_NAME_INFO_LEVEL,
                buf.as_mut_ptr().cast(),
                &raw mut size,
            )
        };
        if rc != NO_ERROR {
            return None;
        }
        // SAFETY: Erfolg → der Puffer beginnt mit einer gueltigen Struktur,
        // `lpUniversalName` ist nullterminiert und liegt im Puffer.
        unsafe {
            let info = buf.as_ptr().cast::<UNIVERSAL_NAME_INFOW>().read_unaligned();
            let p = info.lpUniversalName;
            if p.is_null() {
                return None;
            }
            let mut n = 0usize;
            while *p.add(n) != 0 {
                n += 1;
            }
            Some(
                OsString::from_wide(std::slice::from_raw_parts(p, n))
                    .to_string_lossy()
                    .into_owned(),
            )
        }
    }

    fn dos_device(letter: char) -> Option<String> {
        let w = wide(&format!("{letter}:"));
        let mut buf = [0u16; 1024];
        // SAFETY: Puffer und Laenge passen.
        let n = unsafe { QueryDosDeviceW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        (n != 0).then(|| from_wide(&buf))
    }

    /// Bus-Typ ueber `IOCTL_STORAGE_QUERY_PROPERTY` (nur Abfragerecht).
    fn removable_bus(letter: char) -> bool {
        let w = wide(&format!("\\\\.\\{letter}:"));
        // SAFETY: Zugriff 0 = nur Abfrage; Handle wird unten geschlossen.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let mut out = [0u8; 1024];
        let mut got = 0u32;
        // SAFETY: Ein- und Ausgabepuffer leben bis zum Ende, Laengen passen.
        let ok = unsafe {
            DeviceIoControl(
                h,
                IOCTL_STORAGE_QUERY_PROPERTY,
                (&raw const query).cast(),
                size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                out.as_mut_ptr().cast(),
                out.len() as u32,
                &raw mut got,
                std::ptr::null_mut(),
            )
        };
        // SAFETY: gueltiges Handle aus CreateFileW.
        unsafe { CloseHandle(h) };
        if ok == 0 || (got as usize) < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
            return false;
        }
        // SAFETY: mindestens eine ganze Struktur wurde geschrieben.
        let desc = unsafe {
            out.as_ptr()
                .cast::<STORAGE_DEVICE_DESCRIPTOR>()
                .read_unaligned()
        };
        [BusTypeUsb, BusTypeSd, BusTypeMmc, BusType1394].contains(&desc.BusType)
    }

    fn system_letter_root() -> PathBuf {
        let mut buf = [0u16; 260];
        // SAFETY: Puffer und Laenge passen.
        let n = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
        if n == 0 {
            return PathBuf::new();
        }
        PathBuf::from(from_wide(&buf))
    }

    fn kind_of(letter: char, dt: u32) -> VolumeKind {
        if dt == DRIVE_REMOTE {
            VolumeKind::Network
        } else if dt == DRIVE_REMOVABLE || dt == DRIVE_CDROM || removable_bus(letter) {
            VolumeKind::Removable
        } else {
            VolumeKind::Fixed
        }
    }

    /// Windows-Quelle: alle Laufwerksbuchstaben alle 1,5 s.
    pub struct SystemVolumes {
        last: Option<Instant>,
        /// Laufwerkstyp je Identitaet aus dem letzten `scan` (fuer `cards`).
        drive_types: HashMap<String, u32>,
        windir: Option<PathBuf>,
    }

    impl Default for SystemVolumes {
        fn default() -> Self {
            Self::new()
        }
    }

    impl SystemVolumes {
        pub fn new() -> Self {
            Self {
                last: None,
                drive_types: HashMap::new(),
                windir: None,
            }
        }
    }

    impl VolumeSource for SystemVolumes {
        fn scan(&mut self) -> Vec<VolumeInfo> {
            // Kein Systemdialog „Kein Datenträger“ fuer leere Schaechte.
            // SAFETY: nur Fehlermodus des eigenen Threads.
            unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, std::ptr::null_mut()) };
            self.last = Some(Instant::now());
            self.drive_types.clear();
            // SAFETY: ohne Argumente.
            let mask = unsafe { GetLogicalDrives() };
            let mut out = Vec::new();
            for i in 0..26u8 {
                if mask & (1 << i) == 0 {
                    continue;
                }
                let letter = char::from(b'A' + i);
                let root = format!("{letter}:\\");
                let dt = drive_type(&root);
                if dt == DRIVE_UNKNOWN || dt == DRIVE_NO_ROOT_DIR {
                    continue;
                }
                let remote = dt == DRIVE_REMOTE;
                // Netz: keine Abfrage am Laufwerk selbst (haengt bei getrennter
                // Freigabe); Label leer, nie eine Karte.
                let (label, serial) = if remote {
                    (String::new(), None)
                } else {
                    let Some((label, serial)) = volume_info(&root) else {
                        continue;
                    };
                    (label, Some(serial))
                };
                let guid = if remote { None } else { volume_guid(&root) };
                let unc = if remote { universal_name(&root) } else { None };
                let media_serial = serial.filter(|_| dt == DRIVE_REMOVABLE);
                let identity =
                    windows_identity(&root, remote, guid.as_deref(), unc.as_deref(), media_serial);
                let kind = match (&guid, remote) {
                    // subst: Art wie das Ziellaufwerk.
                    (None, false) => match dos_device(letter).as_deref().and_then(subst_target) {
                        Some(t) => kind_of(t, drive_type(&format!("{t}:\\"))),
                        None => kind_of(letter, dt),
                    },
                    _ => kind_of(letter, dt),
                };
                self.drive_types.insert(identity.clone(), dt);
                out.push(VolumeInfo {
                    identity,
                    kind,
                    is_card: !remote && crate::card::is_card_root(Path::new(&root)),
                    case_insensitive: true,
                    label: Some(label).filter(|l| !l.is_empty()),
                    mount_path: PathBuf::from(root),
                });
            }
            out
        }

        fn wait_change(&mut self, timeout: Duration) -> bool {
            std::thread::sleep(timeout);
            self.last.is_none_or(|t| t.elapsed() >= POLL)
        }

        fn cards(&mut self, vols: &[VolumeInfo]) -> Vec<CardInfo> {
            let windir = self.windir.get_or_insert_with(system_letter_root).clone();
            let candidates: Vec<VolumeInfo> = vols
                .iter()
                .filter(|v| {
                    let dt = self.drive_types.get(&v.identity).copied().unwrap_or(0);
                    let letter = v.mount_path.to_string_lossy().chars().next().unwrap_or('?');
                    dt != DRIVE_REMOTE
                        && dt != DRIVE_CDROM
                        && dt != DRIVE_NO_ROOT_DIR
                        && !is_system_drive(letter, &windir)
                })
                .cloned()
                .collect();
            cards_from_volumes(&candidates)
        }
    }
}
