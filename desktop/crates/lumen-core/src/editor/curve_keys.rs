//! Tastenschritte der Kurvenpunkte und Einfuegestelle des Hinzufuegen-Knopfs,
//! Port aus `frontend/src/editor/ToneCurvePanel.tsx` (`largestGapMidpoint`
//! :36-51, `onPointKeyDown` :110-148).

use crate::adjustments::ToneCurve;
use crate::js;

/// Normaler Schritt: ein Tonwert (`KEY_STEP`, :28).
pub const CURVE_KEY_STEP: f64 = 1.0 / 255.0;
/// Grosser Schritt mit Umschalt (`KEY_STEP_LARGE`, :29).
pub const CURVE_KEY_STEP_LARGE: f64 = 10.0 / 255.0;

/// Tasten, die ein fokussierter Kurvenpunkt verarbeitet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CurveKey {
    Up,
    Down,
    Left,
    Right,
    Delete,
    Backspace,
}

/// Ergebnis einer Taste auf einem Kurvenpunkt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CurveKeyResult {
    /// `set_tone_curve_point(idx, x, y)`, Werte schon auf 0..1 geklemmt.
    Move { x: f64, y: f64 },
    /// Innerer Punkt entfernen, danach Fokus auf `focus` (`max(0, idx - 1)`).
    Remove { focus: usize },
    /// Taste verbraucht (Entf/Rueck auf einem Endpunkt), keine Aenderung.
    ConsumedNoop,
    /// Nicht verbraucht: die Taste darf weiter (z. B. zum Editor) laufen.
    NotConsumed,
}

/// `onPointKeyDown(idx, inner)`: Endpunkte (erster, letzter) bewegen sich nur
/// senkrecht; links/rechts auf ihnen ist nicht verbraucht, Entf/Rueck schon.
/// Unbekannter Index: nicht verbraucht (`if (!p) return`).
pub fn curve_key(curve: &ToneCurve, idx: usize, key: CurveKey, shift: bool) -> CurveKeyResult {
    let Some(p) = curve.points.get(idx) else {
        return CurveKeyResult::NotConsumed;
    };
    // `inner = idx > 0 && !last` (:253).
    let inner = idx > 0 && idx + 1 < curve.points.len();
    let step = if shift {
        CURVE_KEY_STEP_LARGE
    } else {
        CURVE_KEY_STEP
    };
    let (mut nx, mut ny) = (p.x, p.y);
    match key {
        CurveKey::Up => ny = p.y + step,
        CurveKey::Down => ny = p.y - step,
        CurveKey::Left | CurveKey::Right if !inner => return CurveKeyResult::NotConsumed,
        CurveKey::Left => nx = p.x - step,
        CurveKey::Right => nx = p.x + step,
        CurveKey::Delete | CurveKey::Backspace => {
            return if inner {
                CurveKeyResult::Remove { focus: idx - 1 }
            } else {
                CurveKeyResult::ConsumedNoop
            };
        }
    }
    CurveKeyResult::Move {
        x: js::max(0.0, js::min(1.0, nx)),
        y: js::max(0.0, js::min(1.0, ny)),
    }
}

/// `largestGapMidpoint`: Mitte der groessten x-Luecke zwischen Nachbarpunkten;
/// bei Gleichstand die erste, ohne Luecke 0,5.
pub fn largest_gap_midpoint(curve: &ToneCurve) -> f64 {
    let mut best_x = 0.5;
    let mut best_gap = -1.0;
    for w in curve.points.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let gap = b.x - a.x;
        if gap > best_gap {
            best_gap = gap;
            best_x = (a.x + b.x) / 2.0;
        }
    }
    best_x
}
