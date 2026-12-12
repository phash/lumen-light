//! Dateinamen und Zielordner.

use crate::options::Target;
use std::path::{Path, PathBuf};

pub const EXPORT_DIR: &str = "Export";

/// Dateiname ohne letzte Endung; `.hidden` bleibt `.hidden`.
pub fn stem_of(original: &Path) -> String {
    let name = original
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].to_string(),
        _ => name,
    }
}

pub fn target_dir(original: &Path, t: &Target) -> PathBuf {
    match t {
        Target::Folder(f) => f.clone(),
        Target::BesideOriginal => original
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join(EXPORT_DIR),
    }
}
