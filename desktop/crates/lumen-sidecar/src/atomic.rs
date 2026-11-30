//! Atomar schreiben (Spec „Atomar schreiben“), auch fuer `settings.toml`
//! (Plan-Ruling 12).
//!
//! 1. Temp-Datei im selben Ordner: `.<name>.<pid>.<zaehler>.tmp`
//! 2. Inhalt schreiben, `sync_all()`
//! 3. Haken `before_rename` (Konfliktpruefung des Stores)
//! 4. `rename` auf das Ziel; unter Linux danach `fsync` des Ordners
//!    (Fehler ignoriert, z. B. Netzlaufwerk)
//!
//! Bei jedem Fehler wird die Temp-Datei geloescht.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Schreibt `bytes` atomar nach `target`. `before_rename` sieht den Pfad der
/// fertigen, synchronisierten Temp-Datei; ein `Err` dort bricht ab, das Ziel
/// bleibt unveraendert.
pub fn write_atomic(
    target: &Path,
    bytes: &[u8],
    before_rename: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    write_atomic_steps(target, bytes, before_rename, |from, to| {
        std::fs::rename(from, to)
    })
    .map_err(|f| f.error)
}

/// Schritt, an dem `write_atomic_steps` gescheitert ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Temp-Datei anlegen, schreiben, `sync_all`: nur hier bedeutet ein
    /// Rechte-Fehler „Ordner nicht beschreibbar“.
    Temp,
    /// Haken `before_rename`.
    Hook,
    /// Umbenennen auf das Ziel (unter Windows z. B. Sperre durch
    /// Virenscanner/Sync-Dienst, `ERROR_ACCESS_DENIED`): Wiederholung beim
    /// Aufrufer, kein Ausweichen.
    Rename,
}

#[derive(Debug)]
pub(crate) struct StepError {
    pub step: Step,
    pub error: io::Error,
}

/// Wie `write_atomic`, meldet aber den gescheiterten Schritt; `rename` ist
/// austauschbar (Testnaht des Stores).
pub(crate) fn write_atomic_steps(
    target: &Path,
    bytes: &[u8],
    before_rename: impl FnOnce(&Path) -> io::Result<()>,
    rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<(), StepError> {
    let at = |step: Step| move |error: io::Error| StepError { step, error };
    let name = target.file_name().ok_or_else(|| StepError {
        step: Step::Temp,
        error: io::Error::new(io::ErrorKind::InvalidInput, "Ziel ohne Dateinamen"),
    })?;
    let dir = target.parent().unwrap_or(Path::new(""));
    let tmp = temp_path(dir, name);
    let result = (|| {
        (|| {
            let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()
        })()
        .map_err(at(Step::Temp))?;
        before_rename(&tmp).map_err(at(Step::Hook))?;
        rename(&tmp, target).map_err(at(Step::Rename))
    })();
    match result {
        Ok(()) => {
            sync_dir(dir);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn temp_path(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut s = std::ffi::OsString::from(".");
    s.push(name);
    s.push(format!(".{}.{n}.tmp", std::process::id()));
    dir.join(s)
}

#[cfg(target_os = "linux")]
fn sync_dir(dir: &Path) {
    let d = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    if let Ok(f) = std::fs::File::open(d) {
        let _ = f.sync_all();
    }
}

#[cfg(not(target_os = "linux"))]
fn sync_dir(_dir: &Path) {}

/// Fehler, die „Ordner nicht beschreibbar“ bedeuten und still auf den
/// Ausweichordner umschalten (der Store wertet sie nur beim Anlegen und
/// Schreiben der Temp-Datei so aus, nicht beim Umbenennen): `PermissionDenied`, `ReadOnlyFilesystem`,
/// unter Windows `ERROR_ACCESS_DENIED` (5) und `ERROR_WRITE_PROTECT` (19).
pub fn is_readonly_error(e: &io::Error) -> bool {
    if matches!(
        e.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    ) {
        return true;
    }
    cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 19))
}
