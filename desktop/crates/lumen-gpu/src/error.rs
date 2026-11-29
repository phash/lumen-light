//! Fehlertyp fuer GPU-Initialisierung, Upload, Rendern und Readback.

use thiserror::Error;

/// Fehler der GPU-Schicht. Die Texte sind fuer die Anzeige gedacht.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GpuError {
    #[error("Kein passender GPU-Adapter gefunden (Vulkan-, DX12- oder GL-Treiber prüfen).")]
    NoAdapter,
    #[error("GPU-Gerät konnte nicht angelegt werden: {0}")]
    RequestDevice(String),
    #[error("Bild {width}×{height} ist größer als das Texturlimit der GPU ({max} px).")]
    TextureTooLarge { width: u32, height: u32, max: u32 },
    #[error("Das Bild hat keine Pixel (Breite oder Höhe 0).")]
    EmptyImage,
    #[error("Bilddaten passen nicht zur Größe: {expected} Werte erwartet, {got} erhalten.")]
    BadLength { expected: usize, got: usize },
    #[error("Ergebnis konnte nicht von der GPU gelesen werden: {0}")]
    Readback(String),
    #[error("Die Verbindung zur GPU ist verloren gegangen: {0}")]
    DeviceLost(String),
    #[error("Textur ist für das Histogramm nicht geeignet: {0}")]
    BadTexture(String),
}
