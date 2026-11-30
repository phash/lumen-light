//! `editor::slider_keys` und `editor::curve_keys`: Tastenschritte und
//! Zeiger-Abbildung des Reglers (`Slider.tsx:40-118`) und der Kurvenpunkte
//! (`ToneCurvePanel.tsx:36-148`).

use lumen_core::adjustments::{AdjustmentKey, ToneCurve, ToneCurvePoint};
use lumen_core::editor::curve_keys::{
    CURVE_KEY_STEP, CURVE_KEY_STEP_LARGE, CurveKey, CurveKeyResult, curve_key, largest_gap_midpoint,
};
use lumen_core::editor::slider_keys::{SliderKey, SliderSpec, slider_from_pointer, slider_key};

fn belichtung() -> SliderSpec {
    SliderSpec::from(AdjustmentKey::Exposure.definition())
}

#[test]
fn regler_spec_aus_definition() {
    let s = belichtung();
    assert_eq!((s.min, s.max, s.step, s.default), (-5.0, 5.0, 0.01, 0.0));
    let h = SliderSpec::HSL;
    assert_eq!((h.min, h.max, h.step, h.default), (-1.0, 1.0, 0.01, 0.0));
}

#[test]
fn regler_schritte() {
    let s = belichtung();
    assert_eq!(slider_key(&s, 0.0, SliderKey::Right, false), 0.01);
    assert_eq!(slider_key(&s, 0.0, SliderKey::Up, false), 0.01);
    assert_eq!(slider_key(&s, 0.0, SliderKey::Right, true), 0.1);
    assert_eq!(slider_key(&s, 0.0, SliderKey::Left, false), -0.01);
    assert_eq!(slider_key(&s, 0.0, SliderKey::Down, true), -0.1);
    assert_eq!(slider_key(&s, 0.0, SliderKey::PageUp, false), 1.0);
    assert_eq!(slider_key(&s, 0.0, SliderKey::PageDown, false), -1.0);
    assert_eq!(slider_key(&s, 0.0, SliderKey::Home, false), -5.0);
    assert_eq!(slider_key(&s, 0.0, SliderKey::End, false), 5.0);
    assert_eq!(slider_key(&s, 2.5, SliderKey::Enter, false), 0.0);
    assert_eq!(slider_key(&s, 2.5, SliderKey::Delete, false), 0.0);
    // Raster ohne Float-Drift.
    assert_eq!(slider_key(&s, 0.29, SliderKey::Right, false), 0.3);
    // Geklemmt.
    assert_eq!(slider_key(&s, 4.95, SliderKey::Right, true), 5.0);
    assert_eq!(slider_key(&s, -4.5, SliderKey::PageDown, false), -5.0);
}

#[test]
fn regler_schritte_hsl_und_ganzzahl() {
    let h = SliderSpec::HSL;
    assert_eq!(slider_key(&h, 0.07, SliderKey::Right, true), 0.17);
    // PageUp = max(step, Spanne / 10).
    assert_eq!(slider_key(&h, 0.0, SliderKey::PageUp, false), 0.2);
    let ganz = SliderSpec {
        min: -100.0,
        max: 100.0,
        step: 1.0,
        default: 0.0,
    };
    assert_eq!(slider_key(&ganz, 3.0, SliderKey::Left, false), 2.0);
    assert_eq!(slider_key(&ganz, 3.0, SliderKey::PageUp, false), 23.0);
}

#[test]
fn regler_zeiger() {
    let s = belichtung();
    assert_eq!(slider_from_pointer(&s, 0.0), -5.0);
    assert_eq!(slider_from_pointer(&s, 1.0), 5.0);
    assert_eq!(slider_from_pointer(&s, 0.5004), 0.0);
    assert_eq!(slider_from_pointer(&s, -1.0), -5.0);
    assert_eq!(slider_from_pointer(&s, 2.0), 5.0);
}

fn drei_punkte() -> ToneCurve {
    ToneCurve {
        points: vec![
            ToneCurvePoint { x: 0.0, y: 0.0 },
            ToneCurvePoint { x: 0.5, y: 0.4 },
            ToneCurvePoint { x: 1.0, y: 1.0 },
        ],
    }
}

#[test]
fn kurve_tasten() {
    let c = drei_punkte();
    assert_eq!(
        curve_key(&c, 1, CurveKey::Up, false),
        CurveKeyResult::Move {
            x: 0.5,
            y: 0.4 + CURVE_KEY_STEP
        }
    );
    assert_eq!(
        curve_key(&c, 1, CurveKey::Down, true),
        CurveKeyResult::Move {
            x: 0.5,
            y: 0.4 - CURVE_KEY_STEP_LARGE
        }
    );
    assert_eq!(
        curve_key(&c, 1, CurveKey::Right, false),
        CurveKeyResult::Move {
            x: 0.5 + CURVE_KEY_STEP,
            y: 0.4
        }
    );
    assert_eq!(
        curve_key(&c, 0, CurveKey::Left, false),
        CurveKeyResult::NotConsumed
    );
    assert_eq!(
        curve_key(&c, 2, CurveKey::Right, false),
        CurveKeyResult::NotConsumed
    );
    assert_eq!(
        curve_key(&c, 0, CurveKey::Delete, false),
        CurveKeyResult::ConsumedNoop
    );
    assert_eq!(
        curve_key(&c, 2, CurveKey::Backspace, false),
        CurveKeyResult::ConsumedNoop
    );
    assert_eq!(
        curve_key(&c, 1, CurveKey::Delete, false),
        CurveKeyResult::Remove { focus: 0 }
    );
    // Endpunkte bewegen sich senkrecht, geklemmt auf 0..1.
    assert_eq!(
        curve_key(&c, 0, CurveKey::Down, false),
        CurveKeyResult::Move { x: 0.0, y: 0.0 }
    );
    assert_eq!(
        curve_key(&c, 2, CurveKey::Up, true),
        CurveKeyResult::Move { x: 1.0, y: 1.0 }
    );
    // Index ausserhalb: nichts verbraucht.
    assert_eq!(
        curve_key(&c, 3, CurveKey::Up, false),
        CurveKeyResult::NotConsumed
    );
}

#[test]
fn kurve_entfernen_fokus() {
    let mut c = drei_punkte();
    c.points.insert(2, ToneCurvePoint { x: 0.7, y: 0.8 });
    assert_eq!(
        curve_key(&c, 2, CurveKey::Backspace, false),
        CurveKeyResult::Remove { focus: 1 }
    );
}

#[test]
fn groesste_luecke() {
    let c = ToneCurve {
        points: vec![
            ToneCurvePoint { x: 0.0, y: 0.0 },
            ToneCurvePoint { x: 0.2, y: 0.3 },
            ToneCurvePoint { x: 1.0, y: 1.0 },
        ],
    };
    assert_eq!(largest_gap_midpoint(&c), 0.6);
    assert_eq!(largest_gap_midpoint(&ToneCurve::identity()), 0.5);
    // Gleich grosse Luecken: die erste gewinnt (strikt groesser wie TS).
    assert_eq!(largest_gap_midpoint(&drei_punkte()), 0.25);
    assert_eq!(largest_gap_midpoint(&ToneCurve { points: vec![] }), 0.5);
}
