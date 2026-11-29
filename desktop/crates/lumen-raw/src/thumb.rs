//! Eingebettete Kamera-Vorschau (nur JPEG).

use std::path::Path;

use libraw_sys as sys;

use crate::handle::Handle;
use crate::{EmbeddedPreview, RawError, RawSource};

/// Liest die eingebettete JPEG-Vorschau aus dem mmap der Quelle (kurzer,
/// begrenzter Zugriff, Ruling 18). `None` bei fehlender oder Bitmap-Vorschau.
pub fn embedded_preview(src: &RawSource) -> Result<Option<EmbeddedPreview>, RawError> {
    let mut handle = Handle::open(src.bytes(), false)?;
    if !handle.unpack_thumb()? {
        return Ok(None);
    }
    let mem = handle.make_mem_thumb()?;
    if mem.kind() != sys::LIBRAW_IMAGE_JPEG {
        return Ok(None);
    }
    let (tw, th) = handle.thumb_size();
    let width = if mem.width() > 0 { mem.width() } else { tw };
    let height = if mem.height() > 0 { mem.height() } else { th };
    Ok(Some(EmbeddedPreview {
        width,
        height,
        jpeg: mem.bytes().to_vec(),
    }))
}

/// Duenne Huelle fuer Aufrufer mit Pfad (Bench): oeffnet die Quelle und liest die Vorschau.
pub fn embedded_preview_path(path: &Path) -> Result<Option<EmbeddedPreview>, RawError> {
    embedded_preview(&RawSource::open(path)?)
}
