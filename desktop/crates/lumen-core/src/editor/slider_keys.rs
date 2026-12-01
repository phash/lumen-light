//! Tastenschritte und Zeiger-Abbildung eines Reglers, Port von
//! `frontend/src/editor/Slider.tsx` (`setFromX` :40-51, `snap` :72-77,
//! `onKeyDown` :79-118).

use crate::adjustments::AdjustmentDefinition;
use crate::js;

/// Wertebereich, Raster und Standardwert eines Reglers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderSpec {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub default: f64,
}

impl SliderSpec {
    /// HSL-Regler (`HslPanel.tsx:113-115`): -1..1, Raster 0,01, Standard 0.
    pub const HSL: SliderSpec = SliderSpec {
        min: -1.0,
        max: 1.0,
        step: 0.01,
        default: 0.0,
    };
}

impl From<&AdjustmentDefinition> for SliderSpec {
    fn from(d: &AdjustmentDefinition) -> Self {
        SliderSpec {
            min: d.min,
            max: d.max,
            step: d.step,
            default: d.default,
        }
    }
}

/// Tasten, die der Regler selbst verarbeitet (`KeyboardEvent.key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SliderKey {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    /// Enter und Entf: Tastatur-Pendant zum Doppelklick (Standardwert).
    Enter,
    Delete,
}

/// `snap` (`Slider.tsx:72-77`): aufs Raster runden, ueber `toFixed` mit den
/// Nachkommastellen des Rasters (gegen Float-Drift wie 0.30000000000000004),
/// dann klemmen.
fn snap(spec: &SliderSpec, v: f64) -> f64 {
    let decimals = js::max(0.0, (-spec.step.log10()).ceil());
    // Nicht-endliche Stellen (step 0 oder NaN) wie in JS: toFixed wirft dort
    // nicht, sondern bekommt NaN -> 0 Stellen; Infinity waere ein RangeError,
    // der fuer echte Regler nicht vorkommt.
    let digits = if decimals.is_finite() {
        decimals.min(100.0) as u32
    } else {
        0
    };
    let rounded = js::round(v / spec.step) * spec.step;
    let snapped: f64 = js::to_fixed(rounded, digits).parse().unwrap_or(f64::NAN);
    js::max(spec.min, js::min(spec.max, snapped))
}

/// `onKeyDown` (`Slider.tsx:79-118`): neuer Wert nach Taste `key`. Umschalt
/// verzehnfacht die Pfeilschritte; Bild hoch/runter = max(Raster, Spanne/10).
pub fn slider_key(spec: &SliderSpec, value: f64, key: SliderKey, shift: bool) -> f64 {
    let factor = if shift { 10.0 } else { 1.0 };
    let page = js::max(spec.step, (spec.max - spec.min) / 10.0);
    let next = match key {
        SliderKey::Left | SliderKey::Down => value - spec.step * factor,
        SliderKey::Right | SliderKey::Up => value + spec.step * factor,
        SliderKey::PageDown => value - page,
        SliderKey::PageUp => value + page,
        SliderKey::Home => spec.min,
        SliderKey::End => spec.max,
        SliderKey::Enter | SliderKey::Delete => spec.default,
    };
    snap(spec, next)
}

/// `setFromX` (`Slider.tsx:40-51`): `t` = (x - links) / Breite, hier geklemmt
/// auf 0..1; aufs Raster gerundet und geklemmt, ohne `toFixed` wie im Web.
pub fn slider_from_pointer(spec: &SliderSpec, t: f64) -> f64 {
    let t = js::max(0.0, js::min(1.0, t));
    let raw = spec.min + t * (spec.max - spec.min);
    let snapped = js::round(raw / spec.step) * spec.step;
    js::max(spec.min, js::min(spec.max, snapped))
}
