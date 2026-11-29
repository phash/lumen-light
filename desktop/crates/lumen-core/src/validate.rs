//! Wertebereich-Pruefung, wo frueher das Backend (Pydantic) validiert hat
//! (Builder-Ruling 9). Grenzen sind inklusiv, nicht endliche Werte sind immer
//! ein Fehler. Die Texte sind fuer Nutzer sichtbar (echte Umlaute).

use thiserror::Error;

use crate::mask::MaskKind;

pub trait Validate {
    fn validate(&self) -> Result<(), ValidationError>;
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum ValidationError {
    #[error("{field}: Wert {value} liegt außerhalb des Bereichs {min} bis {max}.")]
    OutOfRange {
        field: String,
        value: f64,
        min: f64,
        max: f64,
    },
    #[error("{field}: Wert ist keine endliche Zahl.")]
    NotFinite { field: String },
    #[error("Tonkurve braucht 2 bis 8 Punkte, hat {0}.")]
    ToneCurvePointCount(usize),
    #[error("Tonkurve-Punkte müssen nach x sortiert sein.")]
    ToneCurveUnsorted,
    // Pydantic `max_length` bei Texten, gezaehlt in Zeichen.
    #[error("{field}: Text ist zu lang ({len} Zeichen, erlaubt sind höchstens {max}).")]
    TooLong {
        field: String,
        len: usize,
        max: usize,
    },
    // Form-Fehler beim Lesen einer Datei (falscher Typ, unbekanntes oder
    // fehlendes Feld); `message` ist ein fertiger deutscher Satz.
    #[error("{field}: {message}")]
    Format { field: String, message: String },
    // `kind`: `None` = alle Masken zusammen (Listenlaenge), sonst die Art.
    #[error("Zu viele Masken{}: {got}, erlaubt sind höchstens {max}.", kind_suffix(*.kind))]
    TooManyMasks {
        kind: Option<MaskKind>,
        got: usize,
        max: usize,
    },
}

fn kind_suffix(kind: Option<MaskKind>) -> String {
    kind.map(|k| format!(" ({k})")).unwrap_or_default()
}

/// Prueft `value` auf Endlichkeit und `min <= value <= max`.
pub(crate) fn check_range(
    field: impl FnOnce() -> String,
    value: f64,
    min: f64,
    max: f64,
) -> Result<(), ValidationError> {
    if !value.is_finite() {
        return Err(ValidationError::NotFinite { field: field() });
    }
    if value < min || value > max {
        return Err(ValidationError::OutOfRange {
            field: field(),
            value,
            min,
            max,
        });
    }
    Ok(())
}
