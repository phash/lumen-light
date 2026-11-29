//! RAW-Decode fuer Lumen Desktop ueber LibRaw.
//!
//! Stufen: eingebettete JPEG-Vorschau, `half_size`-Decode, voller Decode.
//! Decode-Einstellungen entsprechen `RAW_DECODE_SETTINGS` im Web-Editor.

mod compression;
mod decode;
mod downscale;
mod error;
mod handle;
mod probe;
mod source;
pub mod testutil;
mod threads;
mod thumb;
mod tiff;

#[doc(hidden)]
pub use compression::__nikon_compression_fundstelle;
pub use compression::{RawCompression, nikon_compression};
pub use decode::{decode, decode_bytes};
pub use downscale::box_downscale;
pub use error::RawError;
pub use probe::{RawFormat, SourceFormat, detect_format, refine_format};
pub use source::RawSource;
#[doc(hidden)]
pub use threads::__with_thread_cap;
pub use threads::decode_threads;
pub use thumb::{embedded_preview, embedded_preview_path};
pub use tiff::{JpegPreview, is_dng, jpeg_previews, largest_jpeg_preview, pick_preview};

/// 16-bit-RGB-Bild, `width * height * 3` Werte (RGB verschachtelt, kein Alpha).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgb16Image {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u16>,
}

/// Metadaten aus dem RAW.
#[derive(Debug, Clone, PartialEq)]
pub struct RawMeta {
    pub make: String,
    pub model: String,
    pub focal_len: Option<f32>,
    /// `true`, wenn LibRaw das Bild gemaess EXIF-Orientierung gedreht/gespiegelt hat.
    pub orientation_applied: bool,
}

/// Decode-Stufe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeMode {
    /// LibRaw `half_size`: halbe Kantenlaenge, ohne Demosaic.
    Half,
    /// Voller Decode mit Demosaic.
    Full,
}

/// Eingebettete JPEG-Vorschau aus dem RAW.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedPreview {
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
}
