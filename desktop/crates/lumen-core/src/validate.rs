//! Wertebereich-Pruefung, wo frueher das Backend (Pydantic) validiert hat
//! (Builder-Ruling 9). Grenzen sind inklusiv, nicht endliche Werte sind immer
//! ein Fehler. Die Texte sind fuer Nutzer sichtbar (echte Umlaute).

use thiserror::Error;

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
    // `kind` wird in Task 3 zu `Option<MaskKind>`; `None` = alle Masken zusammen.
    #[error("Zu viele Masken{}: {got}, erlaubt sind höchstens {max}.", kind_suffix(*.kind))]
    TooManyMasks {
        kind: Option<&'static str>,
        got: usize,
        max: usize,
    },
}

fn kind_suffix(kind: Option<&'static str>) -> String {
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
