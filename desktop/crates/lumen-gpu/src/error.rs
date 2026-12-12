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
    /// `render_to_rgba8` hat `READBACK_TIMEOUT` (10 s) auf die GPU oder den
    /// Abbild-Callback gewartet (N4, Entscheidung des Spec-Autors 18).
    #[error("Die GPU hat das Ergebnis nicht innerhalb von 10 s geliefert.")]
    ReadbackTimeout,
    #[error("Die Verbindung zur GPU ist verloren gegangen: {0}")]
    DeviceLost(String),
    #[error("Textur ist für das Histogramm nicht geeignet: {0}")]
    BadTexture(String),
    /// Ein `ErrorFilter::OutOfMemory`-Bereich um eine Textur-Anlage meldete
    /// einen Fehler (N4: Neuanlage der Ausgabeziele bei Groessenwechsel).
    #[error("Zu wenig Grafikspeicher: {0}")]
    OutOfMemory(String),
    /// Hintergrundarbeit vor dem Einreichen abgebrochen (Beenden,
    /// Geraeteverlust; N6 `GpuScheduler::submit_background_or_stop`).
    #[error("Hintergrundarbeit abgebrochen.")]
    Cancelled,
    /// `render_uncached_ref`: Fenster oder Kachel liegen nicht in Quelle
    /// bzw. Ausgabe oder passen nicht zur Textur (N8 Task 5).
    #[error("Ungültiger Kachel-Bezug: {0}")]
    BadRenderRef(String),
}
