//! `tonemap` gegen die Referenzvektoren aus `frontend/scripts/vectors/tonemap.ts`.
mod common;

use common::{Fixture, assert_close, cases, num};
use lumen_core::adjustments::{Adjustments, ProcessVersion};
use lumen_core::tonemap::{
    Rgb, TEMP_GAIN, TINT_GAIN, TM_KNEE, TONEMAP_SHADER_CONSTANTS, ToneParams, display_transform,
    linear_to_srgb, luminance, shoulder, smoothstep, srgb_to_linear, tone_range_ev, tone_stage,
};
use serde_json::Value;

/// f64 ueber `pow`/`log2`-Ketten (V8-libm gegen System-libm, je Aufruf bis 1 ulp).
const POW_EPS: f64 = 1e-9;
/// f64 nur aus `+ - * /`.
const F64_EPS: f64 = 1e-12;

fn fx() -> Fixture {
    fixture!("tonemap")
}

fn nums(v: &Value) -> Vec<f64> {
    v.as_array().expect("Array").iter().map(num).collect()
}

fn rgb(v: &Value) -> Rgb {
    let n = nums(v);
    assert_eq!(n.len(), 3, "Rgb hat drei Kanaele: {v}");
    [n[0], n[1], n[2]]
}

fn rgbs(v: &Value) -> Vec<Rgb> {
    v.as_array().expect("Array").iter().map(rgb).collect()
}

fn params(v: &Value) -> ToneParams {
    ToneParams {
        exposure: num(&v["exposure"]),
        contrast: num(&v["contrast"]),
        highlights: num(&v["highlights"]),
        shadows: num(&v["shadows"]),
        whites: num(&v["whites"]),
        blacks: num(&v["blacks"]),
        temperature: num(&v["temperature"]),
        tint: num(&v["tint"]),
    }
}

fn assert_rgb(actual: Rgb, expected: Rgb, eps: f64, ctx: &str) {
    for i in 0..3 {
        assert_close(actual[i], expected[i], eps, &format!("{ctx} [{i}]"));
    }
}

/// Raster `x = start + i / div` fuer `i = 0..count` (genau wie im Exporter).
fn raster(input: &Value) -> Vec<f64> {
    let start = input.get("start").map_or(0.0, num);
    let div = num(&input["div"]);
    let count = input["count"].as_u64().expect("count") as usize;
    (0..count)
        .map(|i| {
            let q = i as f64 / div;
            if input.get("start").is_some() {
                start + q
            } else {
                q
            }
        })
        .collect()
}

/// Skalare Funktion ueber Raster und Zusatzwerte pruefen; liefert die Fallzahl.
fn check_scalar(f: &Fixture, fn_name: &str, eps: f64, g: impl Fn(&Value, f64) -> f64) -> usize {
    let mut n = 0;
    for c in cases(f, fn_name) {
        let xs = raster(&c.input);
        let grid = nums(&c.output["grid"]);
        assert_eq!(xs.len(), grid.len(), "{fn_name}/{}", c.name);
        for (x, e) in xs.iter().zip(&grid) {
            assert_close(
                g(&c.input, *x),
                *e,
                eps,
                &format!("{fn_name}/{} x={x}", c.name),
            );
            n += 1;
        }
        let extra = nums(&c.input["extra"]);
        let out = nums(&c.output["extra"]);
        assert_eq!(extra.len(), out.len());
        for (x, e) in extra.iter().zip(&out) {
            assert_close(
                g(&c.input, *x),
                *e,
                eps,
                &format!("{fn_name}/{} x={x:?}", c.name),
            );
            n += 1;
        }
    }
    n
}

#[test]
fn konstanten_wie_ts() {
    let f = fx();
    let c = cases(&f, "constants");
    let ts = c[0].output["TONEMAP_GLSL_CONSTANTS"]
        .as_array()
        .expect("Array");
    assert_eq!(ts.len(), TONEMAP_SHADER_CONSTANTS.len());
    for (entry, (name, value)) in ts.iter().zip(TONEMAP_SHADER_CONSTANTS) {
        assert_eq!(entry[0].as_str(), Some(name), "Name/Reihenfolge");
        // Exakt, nicht mit Toleranz: dieselben Literale.
        assert_eq!(num(&entry[1]).to_bits(), value.to_bits(), "{name}");
    }
    assert_eq!(
        params(&c[0].output["NEUTRAL_TONE_PARAMS"]),
        ToneParams::NEUTRAL
    );
    assert_eq!(TEMP_GAIN, 0.4);
    assert_eq!(TINT_GAIN, 0.3);
}

#[test]
fn hilfsfunktionen_wie_ts() {
    let f = fx();
    let mut n = 0;
    n += check_scalar(&f, "srgbToLinear", POW_EPS, |_, x| srgb_to_linear(x));
    n += check_scalar(&f, "linearToSrgb", POW_EPS, |_, x| linear_to_srgb(x));
    n += check_scalar(&f, "shoulder", POW_EPS, |_, x| shoulder(x));
    n += check_scalar(&f, "smoothstep", F64_EPS, |i, x| {
        smoothstep(num(&i["edge0"]), num(&i["edge1"]), x)
    });
    n += check_scalar(&f, "toneRangeEv", F64_EPS, |i, ev| {
        tone_range_ev(ev, &params(&i["params"]))
    });

    for c in cases(&f, "displayTransform") {
        let xs = raster(&c.input);
        let grid = rgbs(&c.output["grid"]);
        assert_eq!(xs.len(), grid.len());
        for (x, e) in xs.iter().zip(&grid) {
            let a = display_transform([*x, x / 2.0, x / 4.0]);
            assert_rgb(a, *e, POW_EPS, &format!("displayTransform x={x}"));
            n += 1;
        }
        for (lin, e) in rgbs(&c.input["extra"]).iter().zip(rgbs(&c.output["extra"])) {
            assert_rgb(
                display_transform(*lin),
                e,
                POW_EPS,
                &format!("displayTransform {lin:?}"),
            );
            n += 1;
        }
    }
    for c in cases(&f, "luminance") {
        for (col, e) in rgbs(&c.input["colours"]).iter().zip(nums(&c.output)) {
            assert_close(luminance(*col), e, F64_EPS, &format!("luminance {col:?}"));
            n += 1;
        }
    }
    assert!(n > 1500, "zu wenige Hilfsfunktions-Faelle: {n}");
}

#[test]
fn tonstufe_wie_ts() {
    let f = fx();
    let shared = rgbs(&cases(&f, "toneStageColours")[0].output);
    assert_eq!(shared.len(), 64);
    let mut n = 0;
    for c in cases(&f, "toneStage") {
        let p = params(&c.input["params"]);
        // Ohne colours gilt die gemeinsame 64er-Liste.
        let colours = c.input.get("colours").map_or_else(|| shared.clone(), rgbs);
        for (key, pv) in [("pv1", ProcessVersion::V1), ("pv2", ProcessVersion::V2)] {
            let expected = rgbs(&c.output[key]);
            assert_eq!(colours.len(), expected.len());
            for (col, e) in colours.iter().zip(&expected) {
                let a = tone_stage(*col, &p, pv);
                assert_rgb(
                    a,
                    *e,
                    POW_EPS,
                    &format!("toneStage/{}/{key} {col:?}", c.name),
                );
                n += 1;
            }
        }
    }
    assert!(n >= 12 * 64 * 2, "zu wenige Ton-Faelle: {n}");
}

#[test]
fn pv1_bleibt_pv1() {
    // Kontrast 0.5 drueckt 0.15 unter PV1 hart auf 0, unter PV2 nicht.
    let k = ToneParams {
        contrast: 0.5,
        ..ToneParams::NEUTRAL
    };
    let g = [0.15; 3];
    assert_eq!(tone_stage(g, &k, ProcessVersion::V1), [0.0; 3]);
    let v2 = tone_stage(g, &k, ProcessVersion::V2)[0];
    assert!(v2 > 0.0 && v2 < 0.15, "PV2: {v2}");

    // Belichtung 2 mit Lichtern -1: PV1 klemmt 0.8 und 1.0 exakt auf 1.
    let e = ToneParams {
        exposure: 2.0,
        highlights: -1.0,
        ..ToneParams::NEUTRAL
    };
    for v in [0.8, 1.0] {
        assert_eq!(
            tone_stage([v; 3], &e, ProcessVersion::V1),
            [1.0; 3],
            "PV1 {v}"
        );
        assert!(
            tone_stage([v; 3], &e, ProcessVersion::V2)[0] < 1.0,
            "PV2 {v}"
        );
    }

    // PV1 = Formel im Display-Raum: Mittelgrau bleibt bei neutralen Reglern.
    let n = tone_stage([0.5; 3], &ToneParams::NEUTRAL, ProcessVersion::V1);
    assert_rgb(n, [0.5; 3], F64_EPS, "PV1 neutral");
}

#[test]
fn schulter_eigenschaften() {
    // Wie tonemap.test.ts "Schulter f".
    assert_eq!(shoulder(0.0), 0.0);
    let mut prev = shoulder(0.0);
    for i in 1..=6400 {
        let y = shoulder(f64::from(i) * 0.01);
        assert!(y >= prev, "monoton bei {i}");
        prev = y;
    }
    for x in [1.0, 2.0, 8.0, 64.0, 1e3, 1e6] {
        assert!(shoulder(x) <= 1.0, "f({x}) <= 1");
    }
    for x in [0.01, 0.18, 0.5, TM_KNEE] {
        assert_close(shoulder(x), x, 1e-12, "Identitaet unter dem Knie");
    }
    let h = 1e-6;
    let slope = (shoulder(TM_KNEE + h) - shoulder(TM_KNEE - h)) / (2.0 * h);
    assert!((slope - 1.0).abs() < 1e-3, "Steigung im Knie {slope}");
    assert!(shoulder(1.0) >= 0.97);
    assert!(shoulder(8.0) < 1.0 && shoulder(8.0) - shoulder(4.0) > 1e-3);
}

#[test]
fn ton_parameter_aus_adjustments() {
    let a: Adjustments = serde_json::from_value(serde_json::json!({
        "exposure": 0.7, "contrast": 0.3, "highlights": -0.6, "shadows": 0.4,
        "whites": 0.1, "blacks": -0.2, "temperature": 0.2, "tint": -0.1, "saturation": 0.5
    }))
    .expect("Adjustments");
    let p = ToneParams::from_adjustments(&a);
    assert_eq!(
        p,
        ToneParams {
            exposure: 0.7,
            contrast: 0.3,
            highlights: -0.6,
            shadows: 0.4,
            whites: 0.1,
            blacks: -0.2,
            temperature: 0.2,
            tint: -0.1,
        }
    );
    assert_eq!(
        ToneParams::from_adjustments(&Adjustments::new_image()),
        ToneParams::NEUTRAL
    );
}
