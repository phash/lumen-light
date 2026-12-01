//! Port von `frontend/src/editor/lens.ts`: Objektivkorrektur (Brown-Conrady
//! 1-Term-Verzeichnung, Vignette) als reine Funktionen, gleich der Formel im
//! Fragment-Shader. TCA gibt es hier wie in TS nur als Daten plus Konstante.

use serde::{Deserialize, Serialize};

use crate::js;

/// Slider-Werte der Objektivkorrektur, jeweils -1..+1 (Wire camelCase:
/// `distortion`, `vignette`, `tcaR`, `tcaB`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LensCorrection {
    pub distortion: f64,
    pub vignette: f64,
    /// Transversale chromatische Aberration, Rot-Kanal (Gruen ist Referenz).
    /// `tca_r` nimmt Pydantic (`populate_by_name`) beim Lesen auch an.
    #[serde(alias = "tca_r")]
    pub tca_r: f64,
    /// Transversale chromatische Aberration, Blau-Kanal.
    #[serde(alias = "tca_b")]
    pub tca_b: f64,
}

/// Skalierungsfaktor fuer k1 in der Brown-Conrady-Formel.
pub const DISTORTION_GAIN: f64 = 0.4;

/// Skalierungsfaktor fuer den Vignette-Effekt.
pub const VIGNETTE_GAIN: f64 = 2.0;

/// Skalierungsfaktor fuer TCA (typische Lensfun-Werte liegen unter 0.005).
pub const TCA_GAIN: f64 = 0.05;

/// Nicht-finite Werte werden 0 (neutral, nicht +-1), sonst Klemmen auf -1..1.
pub fn clamp_lens(c: LensCorrection) -> LensCorrection {
    let f = |v: f64| {
        if v.is_finite() {
            js::max(-1.0, js::min(1.0, v))
        } else {
            0.0
        }
    };
    LensCorrection {
        distortion: f(c.distortion),
        vignette: f(c.vignette),
        tca_r: f(c.tca_r),
        tca_b: f(c.tca_b),
    }
}

/// Brown-Conrady 1-Term im UV-Raum. `distortion` wird nicht geklemmt, die
/// Ausgabe darf 0..1 verlassen (der Sampler klemmt mit CLAMP_TO_EDGE).
pub fn apply_distortion(u: f64, v: f64, distortion: f64) -> (f64, f64) {
    let cu = u - 0.5;
    let cv = v - 0.5;
    let r2 = cu * cu + cv * cv;
    let k1 = distortion * DISTORTION_GAIN;
    let factor = 1.0 + k1 * r2;
    (cu * factor + 0.5, cv * factor + 0.5)
}

/// Vignette-Multiplikator: 1 in der Mitte, `1 + vignette * VIGNETTE_GAIN * r^2`
/// sonst. Nicht geklemmt (kann negativ werden), der Shader klemmt danach.
pub fn vignette_multiplier(u: f64, v: f64, vignette: f64) -> f64 {
    let cu = u - 0.5;
    let cv = v - 0.5;
    let r2 = cu * cu + cv * cv;
    1.0 + vignette * VIGNETTE_GAIN * r2
}
