//! Atomares Schreiben ohne Ueberschreiben: Temp, fsync, rename ohne Ersetzen.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
    /// Interner Fehler des Export-Ablaufs (z. B. Thread abgestuerzt).
    #[error("internal: {0}")]
    Internal(String),
}

fn map_io(e: &io::Error, dir: &Path) -> ExportError {
    #[cfg(unix)]
    match e.raw_os_error() {
        Some(libc::ENOSPC) => return ExportError::DiskFull,
        Some(libc::EACCES) | Some(libc::EROFS) | Some(libc::EPERM) => {
            return ExportError::NotWritable(dir.to_path_buf());
        }
        _ => {}
    }
    match e.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            ExportError::NotWritable(dir.to_path_buf())
        }
        io::ErrorKind::StorageFull => ExportError::DiskFull,
        k => ExportError::Io(k),
    }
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

#[cfg(target_os = "linux")]
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<Renamed> {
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

#[cfg(windows)]
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<Renamed> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    const ERROR_FILE_EXISTS: i32 = 80;
    const ERROR_ALREADY_EXISTS: i32 = 183;
    let w = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() };
    let (f, t) = (w(from), w(to));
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
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<Renamed> {
    link_remove(from, to)
}

/// Rueckfall: harter Link scheitert bei vorhandenem Ziel (= Exists). Jeder andere
/// Linkfehler (exFAT, SMB, EPERM): Kopie unter dem Endnamen per `create_new`.
/// Ein fehlgeschlagenes Entfernen der Temp-Datei ist kein Fehler (Wachposten raeumt).
#[cfg_attr(windows, allow(dead_code))]
fn link_remove(from: &Path, to: &Path) -> io::Result<Renamed> {
    match fs::hard_link(from, to) {
        Ok(()) => {
            let _ = fs::remove_file(from);
            Ok(Renamed::Done)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Renamed::Exists),
        Err(_) => copy_create_new(from, to),
    }
}

/// Schreibt den Inhalt von `from` nach `to` mit `create_new` (nie ersetzen).
#[cfg_attr(windows, allow(dead_code))]
fn copy_create_new(from: &Path, to: &Path) -> io::Result<Renamed> {
    let bytes = fs::read(from)?;
    let mut f = match OpenOptions::new().write(true).create_new(true).open(to) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(Renamed::Exists),
        Err(e) => return Err(e),
    };
    let r = f.write_all(&bytes).and_then(|()| f.sync_all());
    drop(f);
    if let Err(e) = r {
        let _ = fs::remove_file(to);
        return Err(e);
    }
    let _ = fs::remove_file(from);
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

/// Schreibt `bytes` nach `<dir>/<stem>.<ext>`, bei Kollision `<stem>-2.<ext>`, `-3`, ...
/// Ueberschreibt nie; legt `dir` an.
pub fn write_new(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf, ExportError> {
    fs::create_dir_all(dir).map_err(|e| map_io(&e, dir))?;

    let mut guard = TempGuard(None);
    let mut file = loop {
        let tmp = dir.join(format!(".{stem}.{}.lumen-tmp", random_token()));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => {
                guard.0 = Some(tmp);
                break f;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(map_io(&e, dir)),
        }
    };
    file.write_all(bytes).map_err(|e| map_io(&e, dir))?;
    file.sync_all().map_err(|e| map_io(&e, dir))?;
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
        match rename_noreplace(&tmp, &target).map_err(|e| map_io(&e, dir))? {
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
    fn kopie_rueckfall_schreibt_und_ersetzt_nie() {
        let d = dir("kopie");
        fs::write(d.join("t"), b"neu").unwrap();
        fs::write(d.join("x.jpg"), b"alt").unwrap();
        assert!(matches!(
            copy_create_new(&d.join("t"), &d.join("x.jpg")).unwrap(),
            Renamed::Exists
        ));
        assert_eq!(fs::read(d.join("x.jpg")).unwrap(), b"alt");
        assert!(d.join("t").exists());
        assert!(matches!(
            copy_create_new(&d.join("t"), &d.join("y.jpg")).unwrap(),
            Renamed::Done
        ));
        assert_eq!(fs::read(d.join("y.jpg")).unwrap(), b"neu");
        assert!(!d.join("t").exists());
        fs::remove_dir_all(&d).unwrap();
    }
}
