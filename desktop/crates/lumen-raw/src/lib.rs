//! RAW-Decode fuer Lumen Desktop ueber LibRaw.
//!
//! Decode als `half_size` oder voll. `open_staged` liefert von einem
//! Worker-Thread nacheinander die eingebettete JPEG-Vorschau, den Proxy
//! (aus dem vollen Decode, Entscheidung F3) und das volle Bild, dazu
//! Dateigroesse und SHA-256-Fingerabdruck (N3). N6: `read_meta` (Metadaten
//! ohne Pixel), `meta_registry` (Schluessel-Wert-Leser), `hash` (SHA-256 als
//! Strom), `RawSource::open_read` (ohne mmap), `thumb_rgba8`, `head`
//! (Aufnahmedatum aus begrenztem Praefix, ohne LibRaw).
//! Decode-Einstellungen entsprechen `RAW_DECODE_SETTINGS` im Web-Editor.
//! Eingang ist die `DecoderRegistry` (LibRaw fuer RAW, `image` fuer
//! JPEG/PNG/TIFF), Antworten prueft der Host (`check_answer`).

pub mod alloc;
mod compression;
mod decode;
mod decoder;
mod downscale;
mod error;
mod handle;
pub mod hash;
mod head;
mod image_decoder;
mod libraw_decoder;
mod meta;
pub mod meta_registry;
mod probe;
mod proxy;
mod source;
mod staged;
pub mod testutil;
mod threads;
mod thumb;
mod tiff;

#[doc(hidden)]
pub use compression::__nikon_compression_fundstelle;
pub use compression::{RawCompression, nikon_compression};
pub use decode::{decode, decode_bytes};
pub use decoder::{
    Claim, Decoder, DecoderRegistry, ImageSink, MAX_EDGE, MAX_IMAGE_PIXELS, MAX_META_BYTES,
    MAX_PREVIEW_PIXELS, OrientedPreview, PixelFormat, TaskCx, VecSink, check_answer,
    decode_preview_rgba8,
};
pub use downscale::box_downscale;
pub use error::{HE_UNSUPPORTED_MESSAGE, RawError};
#[doc(hidden)]
pub use handle::__libraw_opens_on_this_thread;
pub use head::{HEAD_MAX, HEAD_PREFIX, HeadInfo, read_head, read_head_path};
pub use image_decoder::ImageDecoder;
pub use libraw_decoder::__unpacks_on_this_thread;
pub use libraw_decoder::LibRawDecoder;
pub use meta::{MAX_META_TEXT_BYTES, RawMeta, local_wall_clock, read_meta};
pub use probe::{RawFormat, SourceFormat, detect_format, refine_format};
pub use proxy::{DRAG_PROXY_MIN_EDGE, PROXY_MAX_LONG_EDGE, drag_proxy_long_edge, proxy_long_edge};
pub use source::{__fail_next_reserve_on_this_thread, MAX_SOURCE_BYTES, RawSource};
#[doc(hidden)]
pub use staged::{__open_staged_source, __staged_source, HashGate};
pub use staged::{Notify, OpenOptions, StageEvent, StagePoll, StagedOpen, open_staged};
#[doc(hidden)]
pub use threads::__with_thread_cap;
pub use threads::decode_threads;
pub use thumb::{ThumbPixels, embedded_preview, embedded_preview_path, thumb_rgba8};
/// Nur fuer Tests (Review r1 RAW-4): EXIF-Orientierung aus IFD0.
#[doc(hidden)]
pub fn __ifd0_orientation(bytes: &[u8]) -> Option<u8> {
    tiff::ifd0_orientation(bytes)
}
pub use tiff::{JpegPreview, is_dng, jpeg_previews, largest_jpeg_preview, pick_preview};

/// 16-bit-RGB-Bild, `width * height * 3` Werte (RGB verschachtelt, kein Alpha).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgb16Image {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u16>,
}

/// Decode-Stufe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeMode {
    /// LibRaw `half_size`: halbe Kantenlaenge, ohne Demosaic.
    Half,
    /// Voller Decode mit Demosaic.
    Full,
}

/// Eingebettete JPEG-Vorschau aus dem RAW. Masse aus dem SOF des JPEG (wie
/// gespeichert, vor der Drehung), `orientation` = EXIF-Orientierung 1..8 des
/// RAW, die `decode_preview_rgba8` anwendet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedPreview {
    pub width: u32,
    pub height: u32,
    pub orientation: u8,
    pub jpeg: Vec<u8>,
}
