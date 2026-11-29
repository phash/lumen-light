//! Port von `frontend/src/editor/suggestPreset.ts`: Genre-Tipp aus Brennweite
//! und Histogramm-Statistik. Ohne Gesichtserkennung (Spec: der Desktop schlaegt
//! ohne Gesichter vor), `faceCount` faellt also weg.
//!
//! Regelreihenfolge wie im TS-Code (der Kopfkommentar dort ist veraltet):
//! 1. Brennweite >= 200: Tiere bei gruener Szene, sonst Sport.
//! 2. Brennweite <= 30: Stadt bei blau und gedaempfter Saettigung, sonst Landschaft.
//! 3. Brennweite 50..=135: Portrait bei Hauttoenen, sonst weiter.
//! 4. Natur bei stark gruener Szene.
//! 5. Kein Vorschlag.
//!
//! Brennweite 31..49 und 136..199 sowie `None`/NaN erreichen nur Regel 4.

use serde::{Deserialize, Serialize};

use crate::auto_adjust::HistogramStats;
use crate::js;

/// Vorgeschlagenes Genre. Die Namen sind die deutschen Namen der
/// Standard-Presets (die App sucht `preset.name == genre`), nicht
/// [`crate::genre_label::PresetGenre`] (Builder-Ruling 11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Genre {
    Portrait,
    Landschaft,
    Stadt,
    Natur,
    Tiere,
    Sport,
}

/// Eingabe der Heuristik; Mittel und Median in 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SuggestionInput {
    pub focal_len: Option<f64>,
    pub mean_r: f64,
    pub mean_g: f64,
    pub mean_b: f64,
    pub p500: f64,
}

impl SuggestionInput {
    /// Wie `Editor.tsx`: ungetrimmte Kanalmittel plus Median.
    pub fn from_stats(focal_len: Option<f64>, s: &HistogramStats) -> Self {
        Self {
            focal_len,
            mean_r: s.mean_r,
            mean_g: s.mean_g,
            mean_b: s.mean_b,
            p500: s.p500,
        }
    }
}

/// `suggestGenre` ohne `faceCount`. Vergleiche wie TS (NaN ergibt ueberall
/// `false`, `Math.max`/`Math.min` lassen NaN durch).
pub fn suggest_genre(input: &SuggestionInput) -> Option<Genre> {
    let SuggestionInput {
        focal_len,
        mean_r: r,
        mean_g: g,
        mean_b: b,
        p500,
    } = *input;
    let sat = js::max(js::max(r, g), b) - js::min(js::min(r, g), b);

    if let Some(f) = focal_len {
        if f >= 200.0 {
            if g > r && g > b && g - b > 0.05 {
                return Some(Genre::Tiere);
            }
            return Some(Genre::Sport);
        }
        if f <= 30.0 {
            if b > r && b - r > 0.05 && sat < 0.15 {
                return Some(Genre::Stadt);
            }
            return Some(Genre::Landschaft);
        }
        if (50.0..=135.0).contains(&f) && p500 > 0.35 && p500 < 0.7 && r > g && r - b > 0.03 {
            return Some(Genre::Portrait);
        }
    }

    if g > r && g > b && g - js::max(r, b) > 0.08 {
        return Some(Genre::Natur);
    }
    None
}
