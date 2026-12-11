//! Ordner blaettern (Spec „Ordner blättern“): Liste der Bilder eines Ordners
//! in natuerlicher Sortierung, Position und Nachbarn ohne Umbruch.
//!
//! Gelesen wird nur auf `lumen-io` (`io_worker`); dieses Modul ist bis auf
//! `list_folder` rein.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use lumen_core::formats::RAW_EXT_COUNT;
// Unterstuetzte Endungen (klein; Gross/Klein egal), die ersten elf RAW; die
// Liste lebt in `lumen_core::formats` (Plan N6 Builder-Ruling 15).
pub use lumen_core::formats::SUPPORTED_EXT;

/// Richtung beim Blaettern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavDir {
    Prev,
    Next,
}

/// Endung klein, ohne Punkt.
fn ext_lower(p: &Path) -> Option<String> {
    p.extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
}

/// Endung ist unterstuetzt (Ordnerliste, Dialogfilter).
pub fn is_supported(p: &Path) -> bool {
    ext_lower(p).is_some_and(|e| SUPPORTED_EXT.contains(&e.as_str()))
}

/// Endung ist eine RAW-Endung (Text des Dekodier-Banners; dekodiert wird
/// trotzdem nach Inhalt).
pub fn is_raw_ext(p: &Path) -> bool {
    ext_lower(p).is_some_and(|e| SUPPORTED_EXT[..RAW_EXT_COUNT].contains(&e.as_str()))
}

/// Natuerliche Sortierung: Gross/Klein egal, Ziffernfolgen numerisch
/// (`DSC_2` vor `DSC_10`), Gleichstand nach den Bytes des Namens. Logik in
/// `lumen_core::util::natural` (gleiche Ordnung wie `images.name_key`); hier
/// nur der Weg ueber `to_string_lossy` und der Gleichstand nach den
/// Originalbytes (nicht-UTF-8-Namen).
pub fn natural_cmp(a: &OsStr, b: &OsStr) -> Ordering {
    lumen_core::util::natural::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
        .then_with(|| a.as_encoded_bytes().cmp(b.as_encoded_bytes()))
}

/// Bilder eines Ordners in natuerlicher Sortierung. Seit N6 nur fuer lose
/// Dateien (Dateidialog, Kommandozeile, Ablegen); Katalog-Bilder blaettern
/// ueber die Ergebnisliste der Bibliothek.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderList {
    pub dir: PathBuf,
    pub entries: Vec<PathBuf>,
    /// Aenderungszeit des Ordners beim Lesen.
    pub mtime: Option<SystemTime>,
}

#[cfg(windows)]
fn versteckt_windows(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    /// `FILE_ATTRIBUTE_HIDDEN`.
    const HIDDEN: u32 = 0x2;
    m.file_attributes() & HIDDEN != 0
}

#[cfg(not(windows))]
fn versteckt_windows(_: &std::fs::Metadata) -> bool {
    false
}

/// Liest den Ordner (nicht rekursiv): nur regulaere Dateien (Verweise werden
/// verfolgt) mit unterstuetzter Endung, ohne versteckte (Punkt am Anfang,
/// unter Windows das Attribut), ohne `*.lumen` und Temp-Dateien. Raeumt
/// dabei liegen gebliebene eigene Temp-Dateien auf (`cleanup_temp`).
pub fn list_folder(dir: &Path) -> io::Result<FolderList> {
    let mtime = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
    let mut entries = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        let name = e.file_name();
        if name.as_encoded_bytes().first() == Some(&b'.') {
            continue;
        }
        let path = e.path();
        if !is_supported(&path) {
            continue;
        }
        let Ok(m) = std::fs::metadata(&path) else {
            continue;
        };
        if !m.is_file() || versteckt_windows(&m) {
            continue;
        }
        entries.push(path);
    }
    entries.sort_by(|a, b| {
        natural_cmp(
            a.file_name().unwrap_or_default(),
            b.file_name().unwrap_or_default(),
        )
    });
    lumen_sidecar::cleanup_temp(dir, SystemTime::now());
    Ok(FolderList {
        dir: dir.to_path_buf(),
        entries,
        mtime,
    })
}

impl FolderList {
    /// Index des Eintrags mit diesem Dateinamen.
    pub fn position(&self, name: &OsStr) -> Option<usize> {
        self.entries
            .iter()
            .position(|p| p.file_name() == Some(name))
    }

    /// Index, an dem ein (nicht mehr vorhandener) Name einsortiert waere,
    /// also der naechste vorhandene Nachbar.
    pub fn insertion_point(&self, name: &OsStr) -> usize {
        self.entries
            .partition_point(|p| natural_cmp(p.file_name().unwrap_or_default(), name).is_lt())
    }

    /// Nachbar ohne Umbruch; `None` am Rand oder bei ungueltigem `from`.
    pub fn neighbour(&self, from: usize, dir: NavDir) -> Option<usize> {
        if from >= self.entries.len() {
            return None;
        }
        match dir {
            NavDir::Prev => from.checked_sub(1),
            NavDir::Next => (from + 1 < self.entries.len()).then_some(from + 1),
        }
    }
}
