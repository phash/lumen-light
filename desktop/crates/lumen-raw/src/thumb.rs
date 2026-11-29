//! Eingebettete Kamera-Vorschau (nur JPEG), groesste vorhandene.

use std::path::Path;

use crate::{DecoderRegistry, EmbeddedPreview, RawError, RawSource};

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
