//! Vorschaubild fuers Veroeffentlichen im Marketplace (N9, Spec „Veröffentlichen
//! aus der App“): JPEG ohne EXIF/XMP (nur die sRGB-Kennzeichnung), lange Kante
//! hoechstens 1600 px, so dass der ganze Multipart-Request unter dem
//! Body-Limit des Servers (1 MiB) bleibt.

use lumen_raw::Rgb16Image;

use crate::encode::encode;
use crate::options::{Format, Size};
use crate::resize::resize_to;

/// Body-Limit des Servers fuer den ganzen Request.
pub const REQUEST_LIMIT: usize = 1024 * 1024;
/// Reserve fuer Multipart-Kopfzeilen und Grenzen.
pub const MULTIPART_RESERVE: usize = 4 * 1024;
/// Stufen (lange Kante, JPEG-Qualitaet) in dieser Reihenfolge.
pub const PREVIEW_STEPS: [(u32, u8); 4] = [(1600, 85), (1600, 75), (1600, 65), (1280, 75)];

/// Platz fuer das JPEG: 1 MiB minus Teil `preset` minus 4 KiB Reserve.
pub fn preview_limit(preset_json_len: usize) -> usize {
    REQUEST_LIMIT
        .saturating_sub(preset_json_len)
        .saturating_sub(MULTIPART_RESERVE)
}

/// Auch die letzte Stufe ist groesser als die Grenze.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("preview too big")]
pub struct PreviewTooBig;

/// Kodiert `img` (fertig entwickelt, sRGB) stufenweise nach
/// [`PREVIEW_STEPS`] und liefert das erste JPEG mit hoechstens `limit` Byte.
/// Ein Kodierfehler einer Stufe zaehlt wie „zu gross“ (nur im Speicher,
/// praktisch nie).
pub fn encode_preview_under(img: &Rgb16Image, limit: usize) -> Result<Vec<u8>, PreviewTooBig> {
    let mut kante = 0;
    let mut klein = None;
    for (edge, quality) in PREVIEW_STEPS {
        if edge != kante || klein.is_none() {
            klein = Some(resize_to(img, Size::LongEdge(edge)));
            kante = edge;
        }
        let bild = klein.as_ref().expect("gerade gesetzt");
        if let Ok(jpeg) = encode(bild, Format::Jpeg { quality }, None)
            && jpeg.len() <= limit
        {
            return Ok(jpeg);
        }
    }
    Err(PreviewTooBig)
}
