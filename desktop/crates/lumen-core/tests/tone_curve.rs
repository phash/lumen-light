//! `tone_curve` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/tone_curve.ts`.
mod common;

use common::{Fixture, assert_close, cases, num};
use lumen_core::adjustments::{ToneCurve, ToneCurvePoint};
use lumen_core::tone_curve::{
    PreparedToneCurve, TONE_CURVE_LUT_SIZE, compute_tone_curve_lut, evaluate_tone_curve, tangents,
};
use serde_json::Value;

/// f64 aus `+ - * /` (plus `sqrt`, korrekt gerundet).
const F64_EPS: f64 = 1e-12;

fn fx() -> Fixture {
    fixture!("tone_curve")
}

fn points_from(v: &Value) -> Vec<ToneCurvePoint> {
    v.as_array()
        .expect("points ist ein Array")
        .iter()
        .map(|p| ToneCurvePoint {
            x: num(&p["x"]),
            y: num(&p["y"]),
        })
        .collect()
}

fn curve_from(v: &Value) -> ToneCurve {
    ToneCurve {
        points: points_from(&v["points"]),
    }
}

fn nums(v: &Value) -> Vec<f64> {
    v.as_array().expect("Array").iter().map(num).collect()
}

fn lut_from(v: &Value) -> Vec<u8> {
    v.as_array()
        .expect("Array")
        .iter()
        .map(|b| u8::try_from(b.as_u64().expect("Byte")).expect("Byte 0..255"))
        .collect()
}

#[test]
fn konstanten_wie_ts() {
    let f = fx();
    let c = cases(&f, "constants");
    assert_eq!(
        c[0].output["TONE_CURVE_LUT_SIZE"].as_u64(),
        Some(TONE_CURVE_LUT_SIZE as u64)
    );
}

#[test]
fn tangenten_wie_ts() {
    let f = fx();
    let cs = cases(&f, "tangents");
    for c in &cs {
        let got = tangents(&points_from(&c.input["points"]));
        let want = nums(&c.output);
        assert_eq!(got.len(), want.len(), "{}: Laenge", c.name);
        for (i, (g, w)) in got.iter().zip(&want).enumerate() {
            assert_close(*g, *w, F64_EPS, &format!("{} m[{i}]", c.name));
        }
    }
    assert!(cs.len() > 1);
}

#[test]
fn auswerten_wie_ts() {
    let f = fx();
    let cs = cases(&f, "evaluateToneCurve");
    let mut checked = 0usize;
    for c in &cs {
        let curve = curve_from(&c.input["curve"]);
        let prepared = PreparedToneCurve::new(&curve);
        let steps = c.input["steps"].as_u64().expect("steps");
        let grid = nums(&c.output["grid"]);
        assert_eq!(grid.len() as u64, steps + 1, "{}: Raster", c.name);
        for (i, want) in grid.iter().enumerate() {
            let x = i as f64 / steps as f64;
            let ctx = format!("{} x={x}", c.name);
            assert_close(prepared.evaluate(x), *want, F64_EPS, &ctx);
            assert_close(evaluate_tone_curve(&curve, x), *want, F64_EPS, &ctx);
            checked += 1;
        }
        let xs = nums(&c.input["extra"]);
        let want = nums(&c.output["extra"]);
        assert_eq!(xs.len(), want.len(), "{}: extra", c.name);
        for (x, w) in xs.iter().zip(&want) {
            let ctx = format!("{} extra x={x:?}", c.name);
            assert_close(prepared.evaluate(*x), *w, F64_EPS, &ctx);
            checked += 1;
        }
    }
    assert!(checked > 9_000, "nur {checked} Werte geprueft");
}

#[test]
fn lut_bitgleich_wie_ts() {
    let f = fx();
    let cs = cases(&f, "computeToneCurveLut");
    for c in &cs {
        let curve = curve_from(&c.input["curve"]);
        let want = lut_from(&c.output);
        assert_eq!(want.len(), TONE_CURVE_LUT_SIZE, "{}", c.name);
        assert_eq!(
            compute_tone_curve_lut(&curve).as_slice(),
            want,
            "{}",
            c.name
        );
        assert_eq!(
            PreparedToneCurve::new(&curve).lut().as_slice(),
            want,
            "{} (vorbereitet)",
            c.name
        );
    }
    assert!(cs.len() > 1);
}

#[test]
fn lut_stimmt_mit_auswertung_ueberein() {
    // Inventar: lut[i] == round(evaluate(i/255) * 255) fuer jede Kurve.
    let f = fx();
    for c in cases(&f, "computeToneCurveLut") {
        let curve = curve_from(&c.input["curve"]);
        let prepared = PreparedToneCurve::new(&curve);
        let lut = prepared.lut();
        for (i, b) in lut.iter().enumerate() {
            let y = prepared.evaluate(i as f64 / 255.0);
            assert_eq!(f64::from(*b), (y * 255.0).round(), "{} lut[{i}]", c.name);
        }
    }
}

#[test]
fn leere_kurve_ist_identitaet() {
    let empty = ToneCurve { points: vec![] };
    let lut = compute_tone_curve_lut(&empty);
    for (i, b) in lut.iter().enumerate() {
        assert_eq!(usize::from(*b), i, "lut[{i}]");
    }
    assert_eq!(PreparedToneCurve::new(&empty).lut(), lut);
    assert!(tangents(&[]).is_empty());
    assert_eq!(evaluate_tone_curve(&empty, 0.25), 0.25);
    assert_eq!(evaluate_tone_curve(&empty, -1.0), 0.0);
    assert_eq!(evaluate_tone_curve(&empty, 3.0), 1.0);
    assert!(evaluate_tone_curve(&empty, f64::NAN).is_nan());
}

#[test]
fn ein_punkt_mit_nan_ohne_panik() {
    // TS wirft hier (pts[1] fehlt); Rust gibt NaN zurueck wie bei jeder anderen Kurve.
    let one = ToneCurve {
        points: vec![ToneCurvePoint { x: 0.4, y: 0.6 }],
    };
    assert!(evaluate_tone_curve(&one, f64::NAN).is_nan());
    assert_eq!(evaluate_tone_curve(&one, 0.1), 0.6);
    assert!(compute_tone_curve_lut(&one).iter().all(|b| *b == 153));
}

#[test]
fn kaputte_punkte_ohne_panik() {
    // Nicht wire-gueltig (Validate lehnt ab), darf aber nicht abstuerzen.
    let curve = ToneCurve {
        points: vec![
            ToneCurvePoint {
                x: 0.0,
                y: f64::NAN,
            },
            ToneCurvePoint {
                x: f64::NAN,
                y: 0.5,
            },
            ToneCurvePoint { x: 0.9, y: 0.1 },
            ToneCurvePoint { x: 0.2, y: 1.0 },
        ],
    };
    let prepared = PreparedToneCurve::new(&curve);
    let _ = prepared.lut();
    for i in 0..=100 {
        let _ = prepared.evaluate(f64::from(i) / 100.0);
    }
}
