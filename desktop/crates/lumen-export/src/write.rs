//! Atomares Schreiben ohne Ueberschreiben: Temp, fsync, rename ohne Ersetzen.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    #[error("io: {0:?}")]
    Io(io::ErrorKind),
    #[error("disk full")]
    DiskFull,
    #[error("not writable: {0}")]
    NotWritable(PathBuf),
    #[error("encode: {0}")]
    Encode(String),
    #[error("offline")]
    Offline,
    #[error("on card")]
    OnCard,
    #[error("decode: {0}")]
    Decode(String),
    #[error("gpu: {0}")]
    Gpu(String),
    #[error("cancelled")]
    Cancelled,
    /// Fester Zielordner fehlt (z. B. abgezogenes Laufwerk); er wird nie
    /// still angelegt (`DirMode::MustExist`).
    #[error("target missing: {0}")]
    TargetMissing(PathBuf),
    /// Interner Fehler des Export-Ablaufs (z. B. Thread abgestuerzt).
    #[error("internal: {0}")]
    Internal(String),
    /// Zielname auf diesem Dateisystem zu lang oder ungueltig
    /// (`ENAMETOOLONG`/`EINVAL`, z. B. `:` auf exFAT).
    #[error("bad name: {0}")]
    BadName(String),
}

fn map_io(e: &io::Error, dir: &Path) -> ExportError {
    #[cfg(unix)]
    match e.raw_os_error() {
        Some(libc::ENOSPC) => return ExportError::DiskFull,
        Some(libc::ENAMETOOLONG) | Some(libc::EINVAL) => {
            return ExportError::BadName(e.to_string());
        }
        Some(libc::EACCES) | Some(libc::EROFS) | Some(libc::EPERM) => {
            return ExportError::NotWritable(dir.to_path_buf());
        }
        _ => {}
    }
    // Windows: Name zu lang bzw. ungueltig (ERROR_INVALID_NAME,
    // ERROR_BAD_PATHNAME, ERROR_FILENAME_EXCED_RANGE), unabhaengig davon,
    // wie die Standardbibliothek sie einordnet.
    #[cfg(windows)]
    if matches!(e.raw_os_error(), Some(123 | 161 | 206)) {
        return ExportError::BadName(e.to_string());
    }
    match e.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            ExportError::NotWritable(dir.to_path_buf())
        }
        io::ErrorKind::StorageFull => ExportError::DiskFull,
        io::ErrorKind::InvalidFilename => ExportError::BadName(e.to_string()),
        k => ExportError::Io(k),
    }
}

/// Wie `map_io`, aber fuer Daten-E/A (`write_all`, `sync_all`): `EINVAL`
/// hat dort nichts mit dem Namen zu tun (z. B. `fsync` auf FUSE-/Netz-
/// Dateisystemen) und wird nicht als `BadName` gemeldet (Review r2
/// EXPORTBENCH-3).
fn map_io_data(e: &io::Error, dir: &Path) -> ExportError {
    #[cfg(unix)]
    if e.raw_os_error() == Some(libc::EINVAL) {
        return ExportError::Io(io::ErrorKind::InvalidInput);
    }
    map_io(e, dir)
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn random_token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:x}{:x}{:x}", std::process::id(), nanos, n)
}

/// Entfernt die Temp-Datei beim Verlassen, solange sie nicht uebernommen wurde.
struct TempGuard(Option<PathBuf>);

impl Drop for TempGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_file(p);
        }
    }
}

enum Renamed {
    Done,
    Exists,
}

/// Umbenennen, ohne ein vorhandenes Ziel je zu ersetzen: `Ok(true)` =
/// umbenannt, `Ok(false)` = Name belegt (Datei, Ordner, Link; auf faltenden
/// Dateisystemen auch ein Gross/Klein-Zwilling), Quelle unberuehrt. Linux
/// `renameat2(RENAME_NOREPLACE)`, Windows `MoveFileExW` ohne
/// `MOVEFILE_REPLACE_EXISTING`; nur wo das Dateisystem es nicht kann
/// (`EINVAL`/`ENOSYS`) harter Link bzw. Platzhalter + `rename`. Nie
/// „pruefen, dann umbenennen“. Auch fuer den Kamera-Import (CATALOGA-2).
pub fn rename_noreplace(from: &Path, to: &Path) -> io::Result<bool> {
    Ok(matches!(rename_os(from, to)?, Renamed::Done))
}

#[cfg(target_os = "linux")]
fn rename_os(from: &Path, to: &Path) -> io::Result<Renamed> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (f, t) = (c(from)?, c(to)?);
    // SAFETY: gueltige, nullterminierte Pfade; kein Zeiger wird behalten.
    let r = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            f.as_ptr(),
            libc::AT_FDCWD,
            t.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if r == 0 {
        return Ok(Renamed::Done);
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::EEXIST) => Ok(Renamed::Exists),
        Some(libc::EINVAL) | Some(libc::ENOSYS) => link_remove(from, to),
        _ => Err(e),
    }
}

/// Pfad fuer einen direkten Win32-Aufruf ohne `MAX_PATH`-Grenze, wie es
/// die Standardbibliothek fuer ihre eigenen Aufrufe macht: absolut machen
/// (`GetFullPathNameW`: `/` -> `\`, `.`/`..` aufgeloest), dann `\\?\`
/// bzw. `\\?\UNC\` davor; schon woertliche Pfade (`\\?\`, `\\.\`)
/// bleiben. Ohne das scheiterte `MoveFileExW` bei mehr als 260 Zeichen mit
/// `ERROR_PATH_NOT_FOUND` (langer Stamm in tiefem Ordner: `Io(NotFound)`
/// statt einer Datei bzw. `BadName`). Nullterminiert.
#[cfg(windows)]
fn woertlich_utf16(p: &Path) -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Prefix};
    let abs = std::path::absolute(p)?;
    let breit: Vec<u16> = abs.as_os_str().encode_wide().collect();
    let utf16 = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    let mut out = match abs.components().next() {
        Some(Component::Prefix(pre)) => match pre.kind() {
            Prefix::Disk(_) => [utf16(r"\\?\"), breit].concat(),
            // `\\server\share\…` -> `\\?\UNC\server\share\…`
            Prefix::UNC(..) => [utf16(r"\\?\UNC\"), breit[2..].to_vec()].concat(),
            _ => breit,
        },
        _ => breit,
    };
    out.push(0);
    Ok(out)
}

#[cfg(windows)]
fn rename_os(from: &Path, to: &Path) -> io::Result<Renamed> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    const ERROR_FILE_EXISTS: i32 = 80;
    const ERROR_ALREADY_EXISTS: i32 = 183;
    let (f, t) = (woertlich_utf16(from)?, woertlich_utf16(to)?);
    // SAFETY: nullterminierte UTF-16-Pfade; ohne MOVEFILE_REPLACE_EXISTING (Flags 0).
    let ok = unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), 0) };
    if ok != 0 {
        return Ok(Renamed::Done);
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(ERROR_FILE_EXISTS) | Some(ERROR_ALREADY_EXISTS) => Ok(Renamed::Exists),
        _ => Err(e),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn rename_os(from: &Path, to: &Path) -> io::Result<Renamed> {
    link_remove(from, to)
}

/// Rueckfall: harter Link scheitert bei vorhandenem Ziel (= Exists). Jeder andere
/// Linkfehler (exFAT, SMB, EPERM): Platzhalter + `rename` (`reserve_rename`).
/// Ein fehlgeschlagenes Entfernen der Temp-Datei ist kein Fehler (Wachposten raeumt).
#[cfg_attr(windows, allow(dead_code))]
fn link_remove(from: &Path, to: &Path) -> io::Result<Renamed> {
    match fs::hard_link(from, to) {
        Ok(()) => {
            let _ = fs::remove_file(from);
            Ok(Renamed::Done)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Renamed::Exists),
        Err(_) => reserve_rename(from, to),
    }
}

/// Letzter Rueckfall ohne `RENAME_NOREPLACE` und ohne harte Links: den
/// Endnamen per `create_new` als leeren Platzhalter reservieren (nie ein
/// fremdes Ziel ersetzen), dann die fertige Temp-Datei per `rename` darueber
/// legen. Der Inhalt erscheint so atomar, nie halb (frueher: Kopie unter
/// dem Endnamen). Was bleibt: stirbt der Prozess genau zwischen Platzhalter
/// und `rename`, steht eine leere Datei unter dem Endnamen. Ganz atomar
/// geht es auf solchen Dateisystemen nicht, weil „anlegen, falls frei“ und
/// „Inhalt tauschen“ dort zwei Aufrufe sind.
#[cfg_attr(windows, allow(dead_code))]
fn reserve_rename(from: &Path, to: &Path) -> io::Result<Renamed> {
    match OpenOptions::new().write(true).create_new(true).open(to) {
        Ok(f) => drop(f),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(Renamed::Exists),
        Err(e) => return Err(e),
    }
    // Der Platzhalter gehoert uns: `rename` ersetzt nur ihn.
    if let Err(e) = fs::rename(from, to) {
        let _ = fs::remove_file(to);
        return Err(e);
    }
    Ok(Renamed::Done)
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Ab diesem Alter gilt eine eigene Temp-Datei als liegengeblieben
/// (Absturz, SIGKILL); juenger kann sie zu einem laufenden Export gehoeren.
pub const STALE_TEMP_AGE: Duration = Duration::from_secs(3600);

/// Ordner, deren alte Temp-Dateien dieser Prozess schon geraeumt hat.
static CLEANED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Eigenes Temp-Muster `.lumen-<hex>.lumen-tmp` (siehe `write_new_in`, kurz
/// und unabhaengig vom Stamm, Review r1 EB-4) bzw. das alte
/// `.<stamm>.<hex>.lumen-tmp` (Reste aelterer Versionen); nicht das
/// `.lumen-tmp-*` des Kamera-Imports.
fn is_own_temp(name: &str) -> bool {
    let Some(rest) = name
        .strip_prefix('.')
        .and_then(|n| n.strip_suffix(".lumen-tmp"))
    else {
        return false;
    };
    let hex = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_hexdigit());
    if let Some(token) = rest.strip_prefix("lumen-") {
        return hex(token);
    }
    rest.rsplit_once('.').is_some_and(|(_, token)| hex(token))
}

/// Entfernt einmal je Prozess und Ordner eigene Temp-Dateien aelter als
/// `STALE_TEMP_AGE`. Fehler sind egal (nur Aufraeumen).
fn clean_stale_temps(dir: &Path) {
    {
        let mut done = CLEANED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if done.iter().any(|d| d == dir) {
            return;
        }
        done.push(dir.to_path_buf());
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for e in rd.flatten() {
        let name = e.file_name();
        if !name.to_str().is_some_and(is_own_temp) {
            continue;
        }
        let alt = e
            .metadata()
            .ok()
            .filter(fs::Metadata::is_file)
            .and_then(|m| m.modified().ok().and_then(|t| now.duration_since(t).ok()));
        if alt.is_some_and(|a| a >= STALE_TEMP_AGE) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Zielordner anlegen oder vorhanden verlangen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirMode {
    /// Bei Bedarf anlegen (`Export/` neben dem Original): nur der Ordner
    /// selbst, sein Elternordner muss bestehen, sonst `Offline` (ein
    /// ausgehaengtes Laufwerk legt nie die Kette auf der Systemplatte an,
    /// Review r1 EB-2).
    Create,
    /// Muss existieren (fester Ordner), sonst `TargetMissing`.
    MustExist,
}

/// Wie `write_new_in` mit `DirMode::Create`.
pub fn write_new(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf, ExportError> {
    write_new_in(dir, stem, ext, bytes, DirMode::Create)
}

/// Schreibt `bytes` nach `<dir>/<stem>.<ext>`, bei Kollision `<stem>-2.<ext>`, `-3`, ...
/// Ueberschreibt nie; legt `dir` je nach `mode` an. Raeumt vorher alte
/// eigene Temp-Dateien im Ordner (`clean_stale_temps`).
pub fn write_new_in(
    dir: &Path,
    stem: &str,
    ext: &str,
    bytes: &[u8],
    mode: DirMode,
) -> Result<PathBuf, ExportError> {
    match mode {
        DirMode::Create => {
            if !dir.parent().is_some_and(Path::is_dir) {
                return Err(ExportError::Offline);
            }
            match fs::create_dir(dir) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dir.is_dir() => {}
                Err(e) => return Err(map_io(&e, dir)),
            }
        }
        DirMode::MustExist => {
            if !dir.is_dir() {
                return Err(ExportError::TargetMissing(dir.to_path_buf()));
            }
        }
    }
    clean_stale_temps(dir);

    let mut guard = TempGuard(None);
    let mut file = loop {
        let tmp = dir.join(format!(".lumen-{}.lumen-tmp", random_token()));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => {
                guard.0 = Some(tmp);
                break f;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(map_io(&e, dir)),
        }
    };
    file.write_all(bytes).map_err(|e| map_io_data(&e, dir))?;
    file.sync_all().map_err(|e| map_io_data(&e, dir))?;
    drop(file);
    let tmp = guard.0.clone().unwrap_or_default();

    let mut n = 1u32;
    loop {
        let name = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}-{n}.{ext}")
        };
        let target = dir.join(name);
        match rename_os(&tmp, &target).map_err(|e| map_io(&e, dir))? {
            Renamed::Done => {
                // Wachposten bleibt: entfernt eine uebrig gebliebene Temp-Datei.
                sync_dir(dir);
                return Ok(target);
            }
            Renamed::Exists => n += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lumen-export-u-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn link_weg_vorhandenes_ziel_ist_exists() {
        let d = dir("link");
        fs::write(d.join("t"), b"neu").unwrap();
        fs::write(d.join("x.jpg"), b"alt").unwrap();
        assert!(matches!(
            link_remove(&d.join("t"), &d.join("x.jpg")).unwrap(),
            Renamed::Exists
        ));
        assert_eq!(fs::read(d.join("x.jpg")).unwrap(), b"alt");
        assert!(matches!(
            link_remove(&d.join("t"), &d.join("x-2.jpg")).unwrap(),
            Renamed::Done
        ));
        assert_eq!(fs::read(d.join("x-2.jpg")).unwrap(), b"neu");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn platzhalter_rueckfall_atomar_und_ersetzt_nie() {
        let d = dir("kopie");
        fs::write(d.join("t"), b"neu").unwrap();
        fs::write(d.join("x.jpg"), b"alt").unwrap();
        assert!(matches!(
            reserve_rename(&d.join("t"), &d.join("x.jpg")).unwrap(),
            Renamed::Exists
        ));
        assert_eq!(fs::read(d.join("x.jpg")).unwrap(), b"alt");
        assert!(d.join("t").exists());
        let laenge = |p: &Path| fs::metadata(p).map(|m| m.len()).unwrap();
        let groesse = laenge(&d.join("t"));
        assert!(matches!(
            reserve_rename(&d.join("t"), &d.join("y.jpg")).unwrap(),
            Renamed::Done
        ));
        // Die Temp-Datei selbst wurde umbenannt (keine zweite Kopie).
        assert_eq!(fs::read(d.join("y.jpg")).unwrap(), b"neu");
        assert_eq!(laenge(&d.join("y.jpg")), groesse);
        assert!(!d.join("t").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn einval_beim_schreiben_kein_namensfehler() {
        let e = io::Error::from_raw_os_error(libc::EINVAL);
        let d = Path::new("/x");
        assert_eq!(
            map_io_data(&e, d),
            ExportError::Io(io::ErrorKind::InvalidInput)
        );
        assert!(matches!(map_io(&e, d), ExportError::BadName(_)));
        // Andere Fehler bleiben gleich abgebildet.
        let voll = io::Error::from_raw_os_error(libc::ENOSPC);
        assert_eq!(map_io_data(&voll, d), ExportError::DiskFull);
    }

    #[test]
    fn eigenes_temp_muster() {
        assert!(is_own_temp(".lumen-1a2b.lumen-tmp"));
        assert!(!is_own_temp(".lumen-.lumen-tmp"));
        assert!(!is_own_temp(".lumen-zz.lumen-tmp"));
        assert!(is_own_temp(".DSC_0001.1a2b.lumen-tmp"));
        assert!(is_own_temp(".a.b.ff.lumen-tmp"));
        assert!(!is_own_temp(".lumen-tmp-0123-z.jpg"));
        assert!(!is_own_temp("DSC.ff.lumen-tmp"));
        assert!(!is_own_temp(".DSC.zz.lumen-tmp"));
        assert!(!is_own_temp(".DSC.lumen-tmp"));
    }

    /// Windows: Pfade fuer `MoveFileExW` werden woertlich (`\\?\`), damit
    /// lange Pfade nicht an `MAX_PATH` scheitern.
    #[cfg(windows)]
    #[test]
    fn woertlicher_pfad_unter_windows() {
        let s = |p: &str| {
            let v = woertlich_utf16(Path::new(p)).unwrap();
            assert_eq!(v.last(), Some(&0));
            String::from_utf16(&v[..v.len() - 1]).unwrap()
        };
        assert_eq!(s(r"C:\a\b.jpg"), r"\\?\C:\a\b.jpg");
        assert_eq!(s("C:/a/./x/../b.jpg"), r"\\?\C:\a\b.jpg");
        assert_eq!(s(r"\\srv\share\a.jpg"), r"\\?\UNC\srv\share\a.jpg");
        assert_eq!(s(r"\\?\C:\a.jpg"), r"\\?\C:\a.jpg");
        // Relativ: absolut zum aktuellen Verzeichnis.
        assert!(s("rel.jpg").starts_with(r"\\?\"));
    }
}
