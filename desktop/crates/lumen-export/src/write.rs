//! Atomares Schreiben ohne Ueberschreiben: Temp, fsync, rename ohne Ersetzen.

use std::fs::{self, File, OpenOptions};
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

#[cfg(not(target_os = "linux"))]
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<Renamed> {
    link_remove(from, to)
}

/// Rueckfall: harter Link scheitert bei vorhandenem Ziel, dann Temp entfernen.
fn link_remove(from: &Path, to: &Path) -> io::Result<Renamed> {
    match fs::hard_link(from, to) {
        Ok(()) => {
            fs::remove_file(from)?;
            Ok(Renamed::Done)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Renamed::Exists),
        Err(e) => Err(e),
    }
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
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
                guard.0 = None;
                sync_dir(dir);
                return Ok(target);
            }
            Renamed::Exists => n += 1,
        }
    }
}
