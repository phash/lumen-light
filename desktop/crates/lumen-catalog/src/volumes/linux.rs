//! Linux-Teil von `volumes`: mountinfo lesen, Identitaet, Art aus `/sys`.
//! Die reinen Funktionen sind auf allen Plattformen uebersetzt (Tests), die
//! Quelle `SystemVolumes` nur unter Linux.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{VolumeInfo, VolumeKind};

/// Eine Zeile aus `/proc/self/mountinfo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountEntry {
    /// Feld 5 (Escapes aufgeloest).
    pub mount_point: PathBuf,
    /// Feld 4: Wurzel des eingehaengten Teilbaums (`/@home`, Bind-Unterpfad).
    pub mount_root: String,
    pub fs_type: String,
    pub source: String,
    /// Feld 3 `major:minor` (btrfs: anonymes Geraet, siehe `effective_dev`).
    pub dev: (u32, u32),
}

/// Netz-Dateisysteme: Identitaet `net:<quelle>`, Art `Network`.
const NETWORK_FS: &[&str] = &["nfs", "nfs4", "cifs", "smb3", "fuse.sshfs", "9p"];

/// Dateisysteme ohne Gross/Klein-Unterscheidung (A58).
const CASE_INSENSITIVE_FS: &[&str] = &["vfat", "exfat", "ntfs", "ntfs3", "fuseblk"];

/// Pseudo-Dateisysteme, die nie Fotos tragen; sie fallen aus der Liste.
const PSEUDO_FS: &[&str] = &[
    "proc",
    "sysfs",
    "devtmpfs",
    "devpts",
    "cgroup",
    "cgroup2",
    "securityfs",
    "debugfs",
    "tracefs",
    "bpf",
    "pstore",
    "mqueue",
    "hugetlbfs",
    "configfs",
    "fusectl",
    "efivarfs",
    "binfmt_misc",
    "autofs",
    "nsfs",
    "overlay",
    "squashfs",
    "rpc_pipefs",
    "selinuxfs",
    "ramfs",
    "fuse.portal",
    "fuse.gvfsd-fuse",
];

/// mountinfo-Escapes `\ooo` (Leerzeichen `\040`, Tab `\011`, Zeilenumbruch
/// `\012`, Backslash `\134`).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
            && let Ok(v) = u8::try_from(
                u32::from(b[i + 1] - b'0') * 64
                    + u32::from(b[i + 2] - b'0') * 8
                    + u32::from(b[i + 3] - b'0'),
            )
        {
            out.push(v);
            i += 4;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_dev(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once(':')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// Liest mountinfo; Zeilen ohne die Pflichtfelder fallen weg.
pub fn parse_mountinfo(text: &str) -> Vec<MountEntry> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 10 {
                return None;
            }
            // Optionale Felder ab 6 bis zum Trenner "-".
            let sep = f.iter().skip(6).position(|x| *x == "-")? + 6;
            let fs_type = f.get(sep + 1)?;
            let source = f.get(sep + 2)?;
            Some(MountEntry {
                mount_point: PathBuf::from(unescape(f[4])),
                mount_root: unescape(f[3]),
                fs_type: (*fs_type).to_owned(),
                source: unescape(source),
                dev: parse_dev(f[2])?,
            })
        })
        .collect()
}

pub fn case_insensitive_fs(fs_type: &str) -> bool {
    CASE_INSENSITIVE_FS.contains(&fs_type)
}

fn is_network_fs(fs_type: &str) -> bool {
    NETWORK_FS.contains(&fs_type)
}

/// Blockgeraet fuer UUID und `/sys`: btrfs (und andere) melden in mountinfo
/// ein anonymes Geraet `0:n`; dann zaehlt die Geraetenummer der Quelle
/// (`/dev/nvme0n1p2`), falls bekannt.
pub fn effective_dev(entry: &MountEntry, source_rdev: Option<(u32, u32)>) -> (u32, u32) {
    match source_rdev {
        Some(d) if entry.dev.0 == 0 || d == entry.dev => d,
        Some(_) | None => entry.dev,
    }
}

/// Identitaet (A41): Netz `net:<quelle>`; bekannte UUID
/// `uuid:<uuid>:<mount-root>`; sonst `path:<einhaengepunkt>`.
pub fn identity_for(entry: &MountEntry, by_uuid: &HashMap<(u32, u32), String>) -> String {
    if is_network_fs(&entry.fs_type) {
        return format!("net:{}", entry.source);
    }
    match by_uuid.get(&entry.dev) {
        Some(uuid) => format!("uuid:{uuid}:{}", entry.mount_root),
        None => format!("path:{}", entry.mount_point.display()),
    }
}

/// Einhaengepunkt des Desktop-Automounters (`/run/media/…`, `/media/…`).
fn automount_point(mount: &Path) -> bool {
    mount.starts_with("/run/media") || mount.starts_with("/media")
}

/// Art (Spec „Volumes“): Netz-Dateisystem → `Network`; Einhaengepunkt unter
/// `/run/media/` oder `/media/` → `Removable`; sonst
/// `<sysfs>/dev/block/<maj:min>` aufloesen, bei einer Partition den
/// Elternblock nehmen: `removable` = 1 oder Geraetepfad mit `/usb` bzw.
/// `/mmc_host/` → `Removable`, sonst (auch nicht lesbar) `Fixed`.
pub fn classify_kind(entry: &MountEntry, sysfs_root: &Path) -> VolumeKind {
    if is_network_fs(&entry.fs_type) {
        return VolumeKind::Network;
    }
    if automount_point(&entry.mount_point) {
        return VolumeKind::Removable;
    }
    let link = sysfs_root
        .join("dev/block")
        .join(format!("{}:{}", entry.dev.0, entry.dev.1));
    let (Ok(dev), Ok(root)) = (
        std::fs::canonicalize(&link),
        std::fs::canonicalize(sysfs_root),
    ) else {
        return VolumeKind::Fixed;
    };
    let block = if dev.join("partition").exists() {
        dev.parent().map_or_else(|| dev.clone(), Path::to_path_buf)
    } else {
        dev.clone()
    };
    let removable = std::fs::read_to_string(block.join("removable"))
        .map(|s| s.trim() == "1")
        .unwrap_or(false);
    // Nur der Teil unterhalb der sysfs-Wurzel zaehlt.
    let rel = dev.strip_prefix(&root).unwrap_or(&dev);
    let rel = format!("/{}/", rel.to_string_lossy());
    if removable || rel.contains("/usb") || rel.contains("/mmc_host/") {
        VolumeKind::Removable
    } else {
        VolumeKind::Fixed
    }
}

/// Was `SystemVolumes` je Abfrage aus dem System liest (Tests bauen es von
/// Hand).
#[derive(Clone, Debug, Default)]
pub struct LinuxProbe {
    /// Blockgeraet → Dateisystem-UUID (`/dev/disk/by-uuid`).
    pub by_uuid: HashMap<(u32, u32), String>,
    /// Blockgeraet → Label (`/dev/disk/by-label`).
    pub by_label: HashMap<(u32, u32), String>,
    /// Quelle (`/dev/…`) → Geraetenummer des Blockgeraets.
    pub source_rdev: HashMap<String, (u32, u32)>,
    pub sysfs_root: PathBuf,
}

/// Volumes aus mountinfo: Pseudo-Dateisysteme fallen weg; ein spaeter
/// Eintrag fuer denselben Einhaengepunkt verdeckt den frueheren.
/// `has_dcim` prueft `DCIM/` in der Wurzel; nie fuer Netz-Dateisysteme
/// (eine Karte ist nie ein Netz-Volume, und ein `stat` auf einem haengenden
/// `hard`-NFS-Mount bliebe sonst ewig stehen).
pub fn linux_volume_infos(
    entries: &[MountEntry],
    probe: &LinuxProbe,
    has_dcim: &dyn Fn(&Path) -> bool,
) -> Vec<VolumeInfo> {
    let mut out: Vec<VolumeInfo> = Vec::new();
    for e in entries {
        if PSEUDO_FS.contains(&e.fs_type.as_str()) {
            continue;
        }
        let mut e = e.clone();
        let network = is_network_fs(&e.fs_type);
        if !network {
            e.dev = effective_dev(&e, probe.source_rdev.get(&e.source).copied());
        }
        let info = VolumeInfo {
            identity: identity_for(&e, &probe.by_uuid),
            kind: classify_kind(&e, &probe.sysfs_root),
            is_card: !network && has_dcim(&e.mount_point),
            case_insensitive: case_insensitive_fs(&e.fs_type),
            label: probe.by_label.get(&e.dev).cloned(),
            mount_path: e.mount_point.clone(),
        };
        out.retain(|v| v.mount_path != info.mount_path);
        out.push(info);
    }
    out
}

/// `/dev/disk/by-label`-Namen kodieren Sonderzeichen als `\xHH`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn unescape_hex(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1] == b'x'
            && b[i + 2].is_ascii_hexdigit()
            && b[i + 3].is_ascii_hexdigit()
            && let Ok(v) = u8::from_str_radix(&s[i + 2..i + 4], 16)
        {
            out.push(v);
            i += 4;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(target_os = "linux")]
pub use sys::SystemVolumes;

#[cfg(target_os = "linux")]
mod sys {
    use std::collections::HashMap;
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::{LinuxProbe, linux_volume_infos, parse_mountinfo, unescape_hex};
    use crate::card::{CardInfo, cards_from_volumes, linux_card_mount};
    use crate::volumes::{VolumeInfo, VolumeSource};

    const MOUNTINFO: &str = "/proc/self/mountinfo";

    /// `dev_t` → (major, minor) wie glibc `gnu_dev_major/minor`.
    fn split_dev(d: u64) -> (u32, u32) {
        let major = ((d >> 8) & 0xfff) | ((d >> 32) & !0xfff);
        let minor = (d & 0xff) | ((d >> 12) & !0xff);
        (
            u32::try_from(major).unwrap_or(u32::MAX),
            u32::try_from(minor).unwrap_or(u32::MAX),
        )
    }

    fn block_dev(path: &Path) -> Option<(u32, u32)> {
        let m = std::fs::metadata(path).ok()?;
        m.file_type().is_block_device().then(|| split_dev(m.rdev()))
    }

    /// `/dev/disk/by-uuid` bzw. `by-label`: Name → Geraet.
    fn disk_map(dir: &str, hex: bool) -> HashMap<(u32, u32), String> {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return HashMap::new();
        };
        rd.flatten()
            .filter_map(|e| {
                let dev = block_dev(&e.path())?;
                let name = e.file_name().to_string_lossy().into_owned();
                Some((dev, if hex { unescape_hex(&name) } else { name }))
            })
            .collect()
    }

    /// Linux-Quelle: `poll` auf mountinfo (`POLLPRI|POLLERR` bei jedem Ein-
    /// und Aushaengen), Rueckfall per Zeit im Thread.
    pub struct SystemVolumes {
        file: Option<File>,
        user: Option<String>,
    }

    impl Default for SystemVolumes {
        fn default() -> Self {
            Self::new()
        }
    }

    impl SystemVolumes {
        pub fn new() -> Self {
            let user = std::env::var("USER")
                .or_else(|_| std::env::var("LOGNAME"))
                .ok()
                .filter(|u| !u.is_empty());
            Self {
                file: File::open(MOUNTINFO).ok(),
                user,
            }
        }

        fn read_mountinfo(&mut self) -> String {
            let mut text = String::new();
            if let Some(f) = &mut self.file {
                // Lesen ueber denselben Deskriptor quittiert das Ereignis.
                if f.seek(SeekFrom::Start(0)).is_ok() && f.read_to_string(&mut text).is_ok() {
                    return text;
                }
                text.clear();
            }
            std::fs::read_to_string(MOUNTINFO).unwrap_or_default()
        }
    }

    impl VolumeSource for SystemVolumes {
        fn scan(&mut self) -> Vec<VolumeInfo> {
            let entries = parse_mountinfo(&self.read_mountinfo());
            let mut probe = LinuxProbe {
                by_uuid: disk_map("/dev/disk/by-uuid", false),
                by_label: disk_map("/dev/disk/by-label", true),
                source_rdev: HashMap::new(),
                sysfs_root: PathBuf::from("/sys"),
            };
            for e in &entries {
                if e.source.starts_with("/dev/")
                    && let Some(d) = block_dev(Path::new(&e.source))
                {
                    probe.source_rdev.insert(e.source.clone(), d);
                }
            }
            linux_volume_infos(&entries, &probe, &|m| crate::card::is_card_root(m))
        }

        fn wait_change(&mut self, timeout: Duration) -> bool {
            let Some(f) = &self.file else {
                std::thread::sleep(timeout);
                return false;
            };
            let mut fds = libc::pollfd {
                fd: f.as_raw_fd(),
                events: libc::POLLPRI | libc::POLLERR,
                revents: 0,
            };
            let ms = libc::c_int::try_from(timeout.as_millis()).unwrap_or(libc::c_int::MAX);
            // SAFETY: ein gueltiger pollfd auf dem Stack, Laenge 1.
            let n = unsafe { libc::poll(&raw mut fds, 1, ms) };
            if n < 0 {
                std::thread::sleep(timeout);
                return false;
            }
            n > 0 && fds.revents & (libc::POLLPRI | libc::POLLERR) != 0
        }

        fn cards(&mut self, vols: &[VolumeInfo]) -> Vec<CardInfo> {
            let user = self.user.as_deref();
            let candidates: Vec<VolumeInfo> = vols
                .iter()
                .filter(|v| linux_card_mount(&v.mount_path, user))
                .cloned()
                .collect();
            cards_from_volumes(&candidates)
        }
    }
}
