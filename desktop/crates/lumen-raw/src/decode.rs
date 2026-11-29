//! Decode in Stufen: `half_size` oder voll, immer 16 bit sRGB. Duenne Huellen
//! ueber `DecoderRegistry::with_builtin()`.

use std::path::Path;

use crate::{DecodeMode, DecoderRegistry, RawError, RawMeta, RawSource, Rgb16Image, TaskCx};

/// Dekodiert eine Bilddatei (RAW ueber LibRaw, JPEG/PNG/TIFF ueber `image`).
pub fn decode(path: &Path, mode: DecodeMode) -> Result<(Rgb16Image, RawMeta), RawError> {
    let src = RawSource::open(path)?;
    DecoderRegistry::with_builtin().decode(&src, mode, &TaskCx::default())
}

/// Dekodiert ein Bild aus dem Speicher. Ohne Dateinamen entscheiden nur die
/// Magic-Bytes: ein reiner TIFF-Kopf ohne CR2-Kennung (NEF, ARW, ...) ist
/// dann `Unsupported`; dafuer `RawSource::from_bytes` mit Namen nutzen.
pub fn decode_bytes(bytes: &[u8], mode: DecodeMode) -> Result<(Rgb16Image, RawMeta), RawError> {
    let src = RawSource::from_bytes("", bytes.to_vec());
    DecoderRegistry::with_builtin().decode(&src, mode, &TaskCx::default())
}
