//! Fehlertyp fuer alle Decode-Pfade.

use thiserror::Error;

use crate::RawCompression;

/// Meldung fuer Nikon HE/HE★ (wortgleich aus der Spec, sichtbar fuer Nutzer).
pub const HE_UNSUPPORTED_MESSAGE: &str = "Nikon HE/HE★ wird noch nicht unterstützt – Kamera auf ‚verlustfrei komprimiert‘ stellen. Die eingebettete Vorschau wird angezeigt.";

/// Fehler beim Lesen oder Dekodieren einer RAW-Datei.
#[derive(Debug, Error)]
pub enum RawError {
    #[error("Datei nicht lesbar: {0}")]
    Io(#[from] std::io::Error),
    #[error("Format nicht unterstuetzt: {detail}")]
    Unsupported { detail: String },
    #[error("RAW-Datei beschaedigt (LibRaw-Code {code}): {detail}")]
    Corrupt { code: i32, detail: String },
    #[error("Zu wenig Speicher fuer den RAW-Decode")]
    OutOfMemory,
    #[error("Decode abgebrochen")]
    Cancelled,
    #[error("Bild zu groß: {width}×{height} (höchstens 16384 Pixel je Kante)")]
    TooLarge { width: u32, height: u32 },
    #[error("{}", compression_message(.0))]
    UnsupportedCompression(RawCompression),
}

fn compression_message(c: &RawCompression) -> String {
    if c.is_high_efficiency() {
        HE_UNSUPPORTED_MESSAGE.to_owned()
    } else {
        format!("Kompression {c:?} wird nicht unterstützt.")
    }
}
