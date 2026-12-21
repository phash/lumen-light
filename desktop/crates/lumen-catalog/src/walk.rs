//! Phase 1 des Referenz-Imports: Verzeichnisbaum durchlaufen (Spec
//! „Referenz-Import“, Regeln). Rekursiv mit `walkdir`, symbolische Links (und
//! unter Windows Junctions) werden nie verfolgt, versteckte Eintraege und
//! `.lumen-tmp-*` uebersprungen, Namen ausserhalb von UTF-8 gezaehlt (A10).
//! Export-Unterordner (`is_export_dir`, N8) und der eigene Lumen-Ordner
//! (`in_own_dir`, N11) werden nicht betreten.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use lumen_core::formats::SUPPORTED_EXT;
use walkdir::WalkDir;

/// Rolle eines Verzeichniseintrags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Candidate {
    /// Unterstuetzte Bildendung (`lumen_core::formats::SUPPORTED_EXT`).
    Image,
    /// `<name>.lumen` (Begleitdatei, Task 9).
    Sidecar,
    /// `<base>.xmp` bzw. `<name>.xmp` (Task 19).
    Xmp,
    Skip,
}

/// Rolle nach Name: versteckt (`.`-Praefix oder Windows-Attribut
/// HIDDEN/SYSTEM, `is_hidden_attr`) und `.lumen-tmp-*` = `Skip`, sonst nach
/// Endung (Gross/Klein egal).
pub fn is_candidate(name: &str, is_hidden_attr: bool) -> Candidate {
    if is_hidden_attr || name.starts_with('.') {
        return Candidate::Skip;
    }
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return Candidate::Skip;
    };
    if stem.is_empty() {
        return Candidate::Skip;
    }
    let ext = ext.to_ascii_lowercase();
    if SUPPORTED_EXT.contains(&ext.as_str()) {
        Candidate::Image
    } else if ext == "lumen" {
        Candidate::Sidecar
    } else if ext == "xmp" {
        Candidate::Xmp
    } else {
        Candidate::Skip
    }
}

/// Export-Unterordner (`lumen_export::EXPORT_DIR`, N8 I1): Exporte „neben
/// dem Original“ kommen nie von selbst in den Katalog. Import, Watcher und
/// Abgleich ueberspringen Ordner dieses Namens unterhalb einer Wurzel (eine
/// Wurzel, die selbst so heisst, wird normal importiert). Unter Windows ohne
/// Gross/Klein wie NTFS.
pub fn is_export_dir(name: &str) -> bool {
    if cfg!(windows) {
        name.eq_ignore_ascii_case(lumen_export::EXPORT_DIR)
    } else {
        name == lumen_export::EXPORT_DIR
    }
}

/// Liegt `path` in einem Export-Unterordner von `root` (`is_export_dir` fuer
/// einen Teil zwischen `root` und `path`, `path` selbst eingeschlossen)?
pub fn in_export_dir(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|rel| {
        rel.components()
            .any(|c| c.as_os_str().to_str().is_some_and(is_export_dir))
    })
}

/// Schluessel der eigenen Lumen-Ordner (Daten- und Cache-Wurzel) fuer
/// `in_own_dir`: kanonisch, soweit vorhanden, unter Windows ohne
/// Gross/Klein (`own_writes::same_key`).
pub(crate) fn own_keys(dirs: &[&Path]) -> Vec<PathBuf> {
    dirs.iter()
        .map(|d| crate::own_writes::same_key(&crate::card::resolve_lenient(d)))
        .collect()
}

/// Liegt `path` in einem eigenen Lumen-Ordner (oder ist er einer)? Liegt
/// der Lumen-Ordner in einer importierten Wurzel (N11: frei waehlbar, z. B.
/// `D:\Fotos\Lumen`), kommen seine Vorschaubilder und Ausweich-
/// Begleitdateien so nie als Fotos in den Katalog (Final-Review storage-1).
/// `path` stammt aus einem Durchlauf ab einer kanonischen Wurzel.
pub(crate) fn in_own_dir(path: &Path, own: &[PathBuf]) -> bool {
    if own.is_empty() {
        return false;
    }
    let k = crate::own_writes::same_key(path);
    own.iter().any(|o| k.starts_with(o))
}

/// Ein Fund im Baum.
pub(crate) enum WalkEvent<'a> {
    /// Unterordner (nie die Wurzel); `rel`/`parent_rel` '/'-getrennt relativ
    /// zur Volume-Wurzel.
    Dir { rel: &'a str, parent_rel: &'a str },
    /// Bilddatei.
    File {
        dir_rel: &'a str,
        name: &'a str,
        path: &'a Path,
        size: u64,
        mtime_ns: i64,
    },
    /// Begleitdatei `<name>.lumen` (Task 9: Waisen-Suche).
    Sidecar { path: &'a Path },
    /// Name ausserhalb von UTF-8 (Bilddatei oder Ordner) uebersprungen.
    NonUtf8,
    /// Ordner, den der Durchlauf absichtlich nicht betritt (versteckt oder
    /// symbolischer Link auf einen Ordner); `rel` wie bei `Dir`. Seine
    /// Bilder im Katalog werden nicht als „fehlt“ markiert.
    Skipped { rel: String },
    /// Eintrag nicht lesbar; `dir_rel` = betroffener Ordner, falls bekannt
    /// (dessen Bilder werden dann nicht als „fehlt“ markiert).
    Error {
        path: PathBuf,
        dir_rel: Option<String>,
        msg: String,
    },
}

/// Windows: Attribut HIDDEN oder SYSTEM (wie N3 `list_folder`).
#[cfg(windows)]
fn hidden_attr(e: &walkdir::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    e.metadata()
        .is_ok_and(|m| m.file_attributes() & (HIDDEN | SYSTEM) != 0)
}

#[cfg(not(windows))]
fn hidden_attr(_e: &walkdir::DirEntry) -> bool {
    false
}

/// `rel` von `path` unter `root` (beide aus demselben Durchlauf), mit
/// `root_rel` davor. `None`, wenn ein Teil kein UTF-8 ist.
fn rel_of(root: &Path, root_rel: &str, path: &Path) -> Option<String> {
    let mut rel = root_rel.to_owned();
    for c in path.strip_prefix(root).ok()?.components() {
        let s = c.as_os_str().to_str()?;
        if !rel.is_empty() {
            rel.push('/');
        }
        rel.push_str(s);
    }
    Some(rel)
}

/// mtime in Nanosekunden seit 1970 (davor negativ, unbekannt 0).
pub(crate) fn mtime_ns(m: &std::fs::Metadata) -> i64 {
    match m.modified() {
        Ok(t) => match t.duration_since(UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_nanos()).unwrap_or(i64::MAX),
            Err(e) => -i64::try_from(e.duration().as_nanos()).unwrap_or(i64::MAX),
        },
        Err(_) => 0,
    }
}

/// Durchlaeuft `root` (kanonisch, liegt bei `root_rel` auf seinem Volume).
/// `f` bekommt jeden Fund; `false` beendet den Durchlauf. Prueft `cancel` je
/// Eintrag. Ordner in `own` (`own_keys`) werden uebersprungen wie versteckte.
pub(crate) fn walk(
    root: &Path,
    root_rel: &str,
    own: &[PathBuf],
    cancel: &AtomicBool,
    mut f: impl FnMut(WalkEvent<'_>) -> bool,
) {
    let mut it = WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter();
    while let Some(entry) = it.next() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let e = match entry {
            Ok(e) => e,
            Err(err) => {
                let path = err
                    .path()
                    .map_or_else(|| root.to_path_buf(), Path::to_path_buf);
                let dir_rel = if err.depth() == 0 || path.is_dir() {
                    rel_of(root, root_rel, &path)
                } else {
                    path.parent().and_then(|p| rel_of(root, root_rel, p))
                };
                let msg = err
                    .io_error()
                    .map_or_else(|| err.to_string(), ToString::to_string);
                if !f(WalkEvent::Error { path, dir_rel, msg }) {
                    return;
                }
                continue;
            }
        };
        if e.depth() == 0 {
            continue;
        }
        let ft = e.file_type();
        if ft.is_symlink() {
            // Nur Links auf Ordner melden (ein stat je Link, selten).
            if e.path().is_dir()
                && let Some(rel) = rel_of(root, root_rel, e.path())
                && !f(WalkEvent::Skipped { rel })
            {
                return;
            }
            continue;
        }
        let hidden = hidden_attr(&e);
        let Some(name) = e.file_name().to_str() else {
            if ft.is_dir() {
                it.skip_current_dir();
                if !f(WalkEvent::NonUtf8) {
                    return;
                }
            } else if is_candidate(&e.file_name().to_string_lossy(), hidden) == Candidate::Image
                && !f(WalkEvent::NonUtf8)
            {
                return;
            }
            continue;
        };
        if ft.is_dir() {
            if hidden || name.starts_with('.') || is_export_dir(name) || in_own_dir(e.path(), own) {
                it.skip_current_dir();
                if let Some(rel) = rel_of(root, root_rel, e.path())
                    && !f(WalkEvent::Skipped { rel })
                {
                    return;
                }
                continue;
            }
            let (Some(rel), Some(parent_rel)) = (
                rel_of(root, root_rel, e.path()),
                e.path().parent().and_then(|p| rel_of(root, root_rel, p)),
            ) else {
                it.skip_current_dir();
                continue;
            };
            if !f(WalkEvent::Dir {
                rel: &rel,
                parent_rel: &parent_rel,
            }) {
                return;
            }
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        match is_candidate(name, hidden) {
            Candidate::Image => {}
            Candidate::Sidecar => {
                if !f(WalkEvent::Sidecar { path: e.path() }) {
                    return;
                }
                continue;
            }
            Candidate::Xmp | Candidate::Skip => continue,
        }
        let Some(dir_rel) = e.path().parent().and_then(|p| rel_of(root, root_rel, p)) else {
            continue;
        };
        let ev = match e.metadata() {
            Ok(m) => WalkEvent::File {
                dir_rel: &dir_rel,
                name,
                path: e.path(),
                size: m.len(),
                mtime_ns: mtime_ns(&m),
            },
            // Nur „gibt es nicht“ darf die Zeile als fehlend werten; jeder
            // andere Fehler (EIO/EACCES auf Netz-/FUSE-Laufwerken) laesst den
            // ganzen Ordner unbewertet (CATALOGA-8).
            Err(err) => WalkEvent::Error {
                path: e.path().to_path_buf(),
                dir_rel: (err.io_error().map(std::io::Error::kind)
                    != Some(std::io::ErrorKind::NotFound))
                .then(|| dir_rel.clone()),
                msg: err
                    .io_error()
                    .map_or_else(|| err.to_string(), ToString::to_string),
            },
        };
        if !f(ev) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_mit_wurzel() {
        let root = Path::new("/v/fotos");
        assert_eq!(
            rel_of(root, "fotos", Path::new("/v/fotos/a/b")).as_deref(),
            Some("fotos/a/b")
        );
        assert_eq!(
            rel_of(root, "", Path::new("/v/fotos/a")).as_deref(),
            Some("a")
        );
        assert_eq!(rel_of(root, "x", root).as_deref(), Some("x"));
    }
}
