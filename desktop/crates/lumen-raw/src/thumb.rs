//! Eingebettete Kamera-Vorschau (nur JPEG) und Vorschaubild-Pixel.

use std::path::Path;

use crate::{DecoderRegistry, EmbeddedPreview, RawError, RawSource, TaskCx, decode_preview_rgba8};

/// Groesste eingebettete JPEG-Vorschau aus dem mmap der Quelle (kurzer,
/// begrenzter Zugriff, Ruling 18). `None` bei fehlender oder Bitmap-Vorschau.
/// Fuer Stufe 1 die kleinste ausreichende: `DecoderRegistry::embedded_preview`.
pub fn embedded_preview(src: &RawSource) -> Result<Option<EmbeddedPreview>, RawError> {
    DecoderRegistry::with_builtin().embedded_preview(src, u32::MAX)
}

/// Duenne Huelle fuer Aufrufer mit Pfad (Bench): oeffnet die Quelle und liest die Vorschau.
pub fn embedded_preview_path(path: &Path) -> Result<Option<EmbeddedPreview>, RawError> {
    embedded_preview(&RawSource::open(path)?)
}

/// Pixel eines Vorschaubilds, RGBA8, Orientierung angewendet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbPixels {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// `true` = eingebettete Kamera-Vorschau des RAW, `false` = das Bild selbst.
    pub from_embedded: bool,
}

/// Pixel fuer ein Vorschaubild, unverkleinert (Verkleinern macht der
/// Aufrufer). RAW: kleinste eingebettete Vorschau mit langer Kante
/// `>= min_long_edge` (sonst die groesste), `None` ohne Vorschau.
/// JPEG/PNG/TIFF: voller Decode ueber das `image`-Crate mit EXIF-Orientierung.
pub fn thumb_rgba8(
    src: &RawSource,
    reg: &DecoderRegistry,
    min_long_edge: u32,
    cx: &TaskCx,
) -> Result<Option<ThumbPixels>, RawError> {
    if cx.is_cancelled() {
        return Err(RawError::Cancelled);
    }
    if DecoderRegistry::is_raw(src) {
        let Some(p) = reg.embedded_preview(src, min_long_edge)? else {
            return Ok(None);
        };
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        let (w, h, rgba) = decode_preview_rgba8(&p)?;
        return Ok(Some(ThumbPixels {
            w,
            h,
            rgba,
            from_embedded: true,
        }));
    }
    let (w, h, rgba) = crate::image_decoder::decode_rgba8(src, cx)?;
    Ok(Some(ThumbPixels {
        w,
        h,
        rgba,
        from_embedded: false,
    }))
}
