//! Name und Ort der Begleitdatei (Spec „Name und Ort“).
//!
//! - neben dem Foto: voller Dateiname + `.lumen` (`DSC_0001.NEF.lumen`),
//!   Gross/Kleinschreibung bleibt; nie `.xmp`
//! - Ausweichordner: `data_dir/sidecars/<32 Hex>.lumen`, Hex = Anfang von
//!   SHA-256 ueber die Bytes des kanonischen Pfads (Windows: UTF-16LE)

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::format::{Fingerprint, ImageRef};

/// Endung der Begleitdatei.
pub(crate) const EXT: &str = ".lumen";
/// Unterordner im Datenordner.
pub(crate) const FALLBACK_SUBDIR: &str = "sidecars";

/// `<voller Name>.lumen` im Ordner des Fotos.
pub fn beside_path(photo: &Path) -> PathBuf {
    let mut name = photo
        .file_name()
        .unwrap_or(photo.as_os_str())
        .to_os_string();
    name.push(EXT);
    photo.with_file_name(name)
}

/// Dateiname im Ausweichordner: erste 32 Hex-Zeichen von SHA-256 ueber den
/// kanonischen Pfad plus `.lumen`.
pub fn fallback_name(canonical: &Path) -> String {
    let digest = Sha256::digest(path_bytes(canonical));
    let mut out = String::with_capacity(32 + EXT.len());
    for b in &digest[..16] {
        out.push_str(&format!("{b:02x}"));
    }
    out.push_str(EXT);
    out
}

/// `data_dir/sidecars/<fallback_name>`.
pub fn fallback_path(canonical: &Path, data_dir: &Path) -> PathBuf {
    data_dir
        .join(FALLBACK_SUBDIR)
        .join(fallback_name(canonical))
}

#[cfg(unix)]
fn path_bytes(p: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    p.as_os_str().as_bytes().to_vec()
}

#[cfg(windows)]
fn path_bytes(p: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(not(any(unix, windows)))]
fn path_bytes(p: &Path) -> Vec<u8> {
    p.to_string_lossy().into_owned().into_bytes()
}

/// Pfad als Text fuer `image.path` (verlustbehaftet nur bei Nicht-UTF-8;
/// verglichen wird immer dieselbe Form).
pub(crate) fn path_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl ImageRef {
    /// Einzige Stelle, die einen `ImageRef` aus einem Foto baut:
    /// `file_name` = Dateiname (verlustbehaftet bei Nicht-UTF-8), `path`
    /// unveraendert uebernommen (der Store setzt ihn beim Schreiben je Ort).
    pub fn for_photo(photo: &Path, size: u64, fp: Fingerprint, path: Option<String>) -> ImageRef {
        ImageRef {
            file_name: photo
                .file_name()
                .unwrap_or(photo.as_os_str())
                .to_string_lossy()
                .into_owned(),
            path,
            size,
            fingerprint: fp,
        }
    }
}
