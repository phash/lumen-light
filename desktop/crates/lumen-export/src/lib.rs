//! Export von Bildern: Optionen, Namen, Schreiben ohne Ueberschreiben.

pub mod encode;
pub mod exif;
pub mod icc;
pub mod naming;
pub mod options;
pub mod preview;
pub mod resize;
pub mod write;

pub use encode::encode;
pub use exif::{ExportMeta, exif_bytes};
pub use icc::SRGB_ICC;
pub use naming::{EXPORT_DIR, stem_of, target_dir};
pub use options::{ExportOptions, Format, MetaMode, Preset, Size, Target};
pub use preview::{
    MULTIPART_RESERVE, PREVIEW_STEPS, PreviewTooBig, REQUEST_LIMIT, encode_preview_under,
    preview_limit,
};
pub use resize::resize_to;
pub use write::{DirMode, ExportError, rename_noreplace, write_new, write_new_in};
