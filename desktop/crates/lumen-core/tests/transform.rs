//! `transform` und `overlay_keys` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/transform.ts`.
mod common;

use common::{Fixture, assert_close, cases, num};
use lumen_core::overlay_keys::{NUDGE_STEP, NUDGE_STEP_LARGE, NudgeKey, nudge_delta};
use lumen_core::transform::{
    AspectRatio, CropDrag, CropHandle, CropRect, DEFAULT_MIN_CROP_SIZE, IDENTITY_MAT3, PixelSize,
    UvMat3, UvMat3F64, apply_uv, apply_uv_f64, clamp_crop_rect, crop_display_rect,
    crop_output_size, display_delta_to_source, invert_uv_transform, invert_uv_transform_f64,
    update_crop_on_drag, uv_transform_matrix, uv_transform_matrix_f64,
};
use serde_json::{Value, json};

/// f32-Ausgaben (Float32Array): Toleranz laut Plan.
const F32_EPS: f64 = 1e-6;
/// f64 aus `+ - * /`.
const F64_EPS: f64 = 1e-12;

fn fx() -> Fixture {
    fixture!("transform")
}

/// Crop aus dem Fixture-Format (Zahlen koennen "NaN"/"Infinity"/"-0" sein).
fn crop_from(v: &Value) -> CropRect {
    CropRect {
        x0: num(&v["x0"]),
        y0: num(&v["y0"]),
        x1: num(&v["x1"]),
        y1: num(&v["y1"]),
    }
}

fn mat_from(v: &Value) -> UvMat3 {
    let a = v.as_array().expect("Matrix");
    assert_eq!(a.len(), 9, "Matrix braucht 9 Werte");
    let mut m = [0.0f32; 9];
    for (dst, src) in m.iter_mut().zip(a) {
        let x = num(src);
        // Float32Array-Werte sind in f32 exakt darstellbar.
        assert!(x.is_nan() || (x as f32) as f64 == x, "kein f32-Wert: {x}");
        *dst = x as f32;
    }
    m
}

fn assert_crop(got: CropRect, want: &Value, eps: f64, ctx: &str) {
    assert_close(got.x0, num(&want["x0"]), eps, &format!("{ctx} x0"));
    assert_close(got.y0, num(&want["y0"]), eps, &format!("{ctx} y0"));
    assert_close(got.x1, num(&want["x1"]), eps, &format!("{ctx} x1"));
    assert_close(got.y1, num(&want["y1"]), eps, &format!("{ctx} y1"));
}

fn assert_mat(got: &UvMat3, want: &Value, eps: f64, ctx: &str) {
    let want = want.as_array().expect("Matrix");
    assert_eq!(want.len(), 9, "{ctx}");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert_close(*g as f64, num(w), eps, &format!("{ctx} m{i}"));
    }
}

#[test]
fn konstanten_wie_ts() {
    let f = fx();
    let o = &cases(&f, "constants")[0].output;
    assert_close(NUDGE_STEP, num(&o["NUDGE_STEP"]), 0.0, "NUDGE_STEP");
    assert_close(
        NUDGE_STEP_LARGE,
        num(&o["NUDGE_STEP_LARGE"]),
        0.0,
        "NUDGE_STEP_LARGE",
    );
    assert_crop(CropRect::default(), &o["defaultCropRect"], 0.0, "default");
    assert_eq!(DEFAULT_MIN_CROP_SIZE, 0.05);
    assert_eq!(IDENTITY_MAT3, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn zuschnitt_klemmen_wie_ts() {
    let f = fx();
    let all = cases(&f, "clampCropRect");
    for c in &all {
        let rect = crop_from(&c.input["rect"]);
        let min_size = c.input.get("minSize").map_or(DEFAULT_MIN_CROP_SIZE, num);
        // Exakt, inklusive Vorzeichen der Null (Math.max(0, -0) = +0).
        assert_crop(clamp_crop_rect(rect, min_size), &c.output, 0.0, &c.name);
    }
    assert!(all.len() >= 15);
}

#[test]
fn identitaet_wie_ts() {
    let f = fx();
    for c in cases(&f, "isIdentityCrop") {
        let rect = crop_from(&c.input["rect"]);
        assert_eq!(
            rect.is_identity(),
            c.output.as_bool().expect("bool"),
            "{}",
            c.name
        );
    }
    assert!(CropRect::default().is_identity());
}

#[test]
fn seitenverhaeltnis_wie_ts() {
    let f = fx();
    for c in cases(&f, "aspectValue") {
        let ratio: AspectRatio = serde_json::from_value(c.input["ratio"].clone()).expect("ratio");
        // serde-Name = TS-String, in beide Richtungen.
        assert_eq!(serde_json::to_value(ratio).unwrap(), c.input["ratio"]);
        match ratio.value() {
            None => assert!(c.output.is_null(), "{}", c.name),
            Some(v) => assert_close(v, num(&c.output), 0.0, &c.name),
        }
    }
    assert_eq!(AspectRatio::default(), AspectRatio::Free);
    assert!(serde_json::from_value::<AspectRatio>(json!("2:1")).is_err());
}

#[test]
fn ausgabegroesse_wie_ts() {
    let f = fx();
    for c in cases(&f, "cropOutputSize") {
        let w = c.input["width"].as_u64().expect("width") as u32;
        let h = c.input["height"].as_u64().expect("height") as u32;
        let crop = crop_from(&c.input["crop"]);
        let got = crop_output_size(w, h, &crop);
        let want = PixelSize {
            width: c.output["width"].as_u64().expect("width") as u32,
            height: c.output["height"].as_u64().expect("height") as u32,
        };
        assert_eq!(got, want, "{}", c.name);
    }
}

#[test]
fn ausgabegroesse_nicht_endlich_ist_minimum() {
    // TS liefert hier NaN/Infinity; Rust definiert: nicht-endliche Ausdehnung = 0.05.
    for crop in [
        CropRect {
            x0: f64::NAN,
            ..CropRect::default()
        },
        CropRect {
            x1: f64::INFINITY,
            y1: f64::NEG_INFINITY,
            ..CropRect::default()
        },
    ] {
        let got = crop_output_size(1000, 2000, &crop);
        let w = if (crop.x1 - crop.x0).is_finite() {
            1000
        } else {
            50
        };
        let h = if (crop.y1 - crop.y0).is_finite() {
            2000
        } else {
            100
        };
        assert_eq!(
            got,
            PixelSize {
                width: w,
                height: h
            },
            "{crop:?}"
        );
    }
    // Sehr grosse Crops saettigen statt umzubrechen.
    let big = CropRect {
        x0: 0.0,
        y0: 0.0,
        x1: 1e12,
        y1: 1.0,
    };
    assert_eq!(crop_output_size(u32::MAX, 1, &big).width, u32::MAX);
}

#[test]
fn matrix_wie_ts() {
    let f = fx();
    for c in cases(&f, "uvTransformMatrix") {
        let crop = crop_from(&c.input["crop"]);
        let angle = num(&c.input["angle"]);
        let aspect = c.input.get("aspect").map_or(1.0, num);
        let got = uv_transform_matrix(&crop, angle, aspect);
        assert_mat(&got, &c.output, F32_EPS, &c.name);
    }
}

#[test]
fn umkehr_wie_ts() {
    let f = fx();
    for c in cases(&f, "invertUvTransform") {
        let m = mat_from(&c.input["m"]);
        assert_mat(&invert_uv_transform(&m), &c.output, F32_EPS, &c.name);
    }
    let degenerate = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 1.0];
    assert_eq!(invert_uv_transform(&degenerate), IDENTITY_MAT3);
}

#[test]
fn punkte_abbilden_wie_ts() {
    let f = fx();
    for c in cases(&f, "applyUv") {
        let m = mat_from(&c.input["m"]);
        let pts = c.input["points"].as_array().expect("points");
        let want = c.output.as_array().expect("output");
        assert_eq!(pts.len(), want.len(), "{}", c.name);
        for (i, (p, w)) in pts.iter().zip(want).enumerate() {
            let (x, y) = apply_uv(&m, num(&p[0]), num(&p[1]));
            assert_close(x, num(&w[0]), F64_EPS, &format!("{} p{i} x", c.name));
            assert_close(y, num(&w[1]), F64_EPS, &format!("{} p{i} y", c.name));
        }
    }
}

#[test]
fn ziehen_wie_ts() {
    let f = fx();
    let all = cases(&f, "updateCropOnDrag");
    for c in &all {
        // Die Eingabe ist zugleich die serde-Form von CropDrag (camelCase).
        let drag: CropDrag =
            serde_json::from_value(c.input.clone()).unwrap_or_else(|e| panic!("{}: {e}", c.name));
        assert_crop(update_crop_on_drag(&drag), &c.output, F64_EPS, &c.name);
    }
    // 8 Griffe x 5 Verhaeltnisse x (5 Zuege innen + 2 voll) + 3 Sonderfaelle
    assert_eq!(all.len(), 8 * 5 * 7 + 3);
}

#[test]
fn griffe_serde_wie_ts() {
    let names = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
    for (h, name) in CropHandle::ALL.iter().zip(names) {
        assert_eq!(serde_json::to_value(h).unwrap(), json!(name));
        let back: CropHandle = serde_json::from_value(json!(name)).unwrap();
        assert_eq!(back, *h);
    }
    assert!(serde_json::from_value::<CropHandle>(json!("NW")).is_err());
}

#[test]
fn zuschnitt_wireform() {
    let r: CropRect =
        serde_json::from_value(json!({"x0": 0.1, "y0": 0.2, "x1": 0.9, "y1": 0.8})).unwrap();
    assert_eq!(
        r,
        CropRect {
            x0: 0.1,
            y0: 0.2,
            x1: 0.9,
            y1: 0.8
        }
    );
    assert_eq!(
        serde_json::to_value(r).unwrap(),
        json!({"x0": 0.1, "y0": 0.2, "x1": 0.9, "y1": 0.8})
    );
    // Pydantic CropRect: extra="forbid", alle vier Felder Pflicht.
    assert!(
        serde_json::from_value::<CropRect>(json!({"x0": 0, "y0": 0, "x1": 1, "y1": 1, "angle": 0}))
            .is_err()
    );
    assert!(serde_json::from_value::<CropRect>(json!({"x0": 0, "y0": 0, "x1": 1})).is_err());
}

#[test]
fn pfeiltasten_wie_ts() {
    let f = fx();
    for c in cases(&f, "nudgeDelta") {
        let key = NudgeKey {
            key: c.input["key"].as_str().expect("key").to_owned(),
            shift: c.input["shiftKey"].as_bool().expect("shiftKey"),
        };
        match nudge_delta(&key) {
            None => assert!(c.output.is_null(), "{}: erwartet {}", c.name, c.output),
            Some((dx, dy)) => {
                assert!(!c.output.is_null(), "{}: erwartet null", c.name);
                // exakt, inklusive -0 (dy: 0 ist in TS +0)
                assert_close(dx, num(&c.output["dx"]), 0.0, &format!("{} dx", c.name));
                assert_close(dy, num(&c.output["dy"]), 0.0, &format!("{} dy", c.name));
            }
        }
    }
}

// --- N4: f64-Matrix und Anzeige-Rechteck des Crop-Modus (Ruling 11) -----

/// f64-Pfade (Ruling 11).
const F64_PFAD_EPS: f64 = 1e-9;
/// 10 Grad im Bogenmass, Vorzeichen wie `uv_transform_matrix`.
const ZEHN_GRAD: f64 = 0.174_532_925_199_432_95;

/// Kleiner LCG, damit der Test ohne Zufalls-Crate deterministisch bleibt.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        #[allow(clippy::cast_precision_loss)]
        let x = (self.0 >> 11) as f64 / (1u64 << 53) as f64;
        x
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

fn rect(x0: f64, y0: f64, w: f64, h: f64) -> CropRect {
    CropRect {
        x0,
        y0,
        x1: x0 + w,
        y1: y0 + h,
    }
}

fn mitte(r: &CropRect) -> (f64, f64) {
    ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
}

/// `L = D^-1 R D` wie in der Spec, ausgeschrieben (Zeilen; Vorzeichen wie
/// `uv_transform_matrix`, das mit `-angle` rechnet).
fn l_matrix(angle: f64, aspect: f64) -> [[f64; 2]; 2] {
    let c = (-angle).cos();
    let s = (-angle).sin();
    [[c, -s / aspect], [s * aspect, c]]
}

fn mul(l: &[[f64; 2]; 2], x: f64, y: f64) -> (f64, f64) {
    (l[0][0] * x + l[0][1] * y, l[1][0] * x + l[1][1] * y)
}

/// Analytisches Anzeige-Rechteck: Mitte `0.5 + L^-1 (c - 0.5)`, Groesse gleich.
fn anzeige_analytisch(crop: &CropRect, angle: f64, aspect: f64) -> CropRect {
    let l = l_matrix(angle, aspect);
    let det = l[0][0] * l[1][1] - l[0][1] * l[1][0];
    let inv = [
        [l[1][1] / det, -l[0][1] / det],
        [-l[1][0] / det, l[0][0] / det],
    ];
    let (cx, cy) = mitte(crop);
    let (dx, dy) = mul(&inv, cx - 0.5, cy - 0.5);
    let (w, h) = (crop.x1 - crop.x0, crop.y1 - crop.y0);
    rect(0.5 + dx - w / 2.0, 0.5 + dy - h / 2.0, w, h)
}

fn assert_rect(got: &CropRect, want: &CropRect, eps: f64, ctx: &str) {
    assert_close(got.x0, want.x0, eps, &format!("{ctx} x0"));
    assert_close(got.y0, want.y0, eps, &format!("{ctx} y0"));
    assert_close(got.x1, want.x1, eps, &format!("{ctx} x1"));
    assert_close(got.y1, want.y1, eps, &format!("{ctx} y1"));
}

#[test]
fn f64_matrix_wie_f32() {
    let mut rng = Lcg(0x4e34);
    for i in 0..1000 {
        let x0 = rng.range(-0.2, 0.9);
        let y0 = rng.range(-0.2, 0.9);
        let crop = rect(x0, y0, rng.range(0.05, 1.2), rng.range(0.05, 1.2));
        let angle = rng.range(-0.2, 0.2);
        let aspect = if i % 10 == 0 {
            -1.0
        } else {
            rng.range(0.25, 4.0)
        };
        let f32m = uv_transform_matrix(&crop, angle, aspect);
        let f64m: UvMat3F64 = uv_transform_matrix_f64(&crop, angle, aspect);
        #[allow(clippy::cast_possible_truncation)]
        let gerundet: UvMat3 = f64m.map(|x| x as f32);
        assert_eq!(
            f32m, gerundet,
            "Fall {i}: f32-Matrix = gerundete f64-Matrix"
        );
        for k in 0..9 {
            assert_close(
                f64::from(f32m[k]),
                f64m[k],
                F32_EPS,
                &format!("Fall {i} Element {k}"),
            );
        }
    }
}

#[test]
fn inverse_f64_hin_und_zurueck() {
    let m = uv_transform_matrix_f64(&rect(0.1, 0.2, 0.5, 0.4), 0.1, 1.5);
    let inv = invert_uv_transform_f64(&m).expect("regulaer");
    let (u, v) = apply_uv_f64(&m, 0.3, 0.7);
    let (u2, v2) = apply_uv_f64(&inv, u, v);
    assert_close(u2, 0.3, 1e-12, "u");
    assert_close(v2, 0.7, 1e-12, "v");
    // Entartet: Breite 0 -> keine Inverse.
    let flach = uv_transform_matrix_f64(&rect(0.1, 0.2, 0.0, 0.4), 0.0, 1.0);
    assert_eq!(invert_uv_transform_f64(&flach), None);
}

#[test]
fn anzeige_rect_identitaet_bei_null_grad() {
    for crop in [
        rect(0.0, 0.2, 0.5, 0.6),
        rect(0.3, 0.1, 0.2, 0.7),
        CropRect::default(),
    ] {
        for aspect in [1.0, 1.5, 0.66] {
            let d = crop_display_rect(&crop, 0.0, aspect);
            assert_rect(&d, &crop, 1e-15, "Winkel 0");
            assert_eq!(
                display_delta_to_source(0.12, -0.07, 0.0, aspect),
                (0.12, -0.07)
            );
        }
    }
}

#[test]
fn anzeige_mitte_gegen_matrix() {
    let (theta, a) = (0.1745, 1.5);
    let crop = rect(0.05, 0.1, 0.4, 0.4);
    let f = uv_transform_matrix_f64(&CropRect::default(), theta, a);
    let d = crop_display_rect(&crop, theta, a);
    let (dx, dy) = mitte(&d);
    let (u, v) = apply_uv_f64(&f, dx, dy);
    let (cx, cy) = mitte(&crop);
    assert_close(u, cx, F64_EPS, "Mitte u");
    assert_close(v, cy, F64_EPS, "Mitte v");
    assert_close(d.x1 - d.x0, 0.4, F64_EPS, "Breite");
    assert_close(d.y1 - d.y0, 0.4, F64_EPS, "Hoehe");
}

#[test]
fn anzeige_ecken_bilden_auf_crop_ab() {
    let (theta, a) = (0.1745, 1.5);
    let crop = rect(0.05, 0.1, 0.4, 0.4);
    let f = uv_transform_matrix_f64(&CropRect::default(), theta, a);
    let l = l_matrix(theta, a);
    let d = crop_display_rect(&crop, theta, a);
    let (cx, cy) = mitte(&crop);
    let (hw, hh) = (0.2, 0.2);
    for (sx, sy, ex, ey) in [
        (-1.0, -1.0, d.x0, d.y0),
        (1.0, -1.0, d.x1, d.y0),
        (1.0, 1.0, d.x1, d.y1),
        (-1.0, 1.0, d.x0, d.y1),
    ] {
        let (u, v) = apply_uv_f64(&f, ex, ey);
        let (lx, ly) = mul(&l, sx * hw, sy * hh);
        assert_close(u, cx + lx, F64_EPS, &format!("Ecke {sx}/{sy} u"));
        assert_close(v, cy + ly, F64_EPS, &format!("Ecke {sx}/{sy} v"));
    }
}

#[test]
fn anzeige_rect_analytisch() {
    let crop = rect(0.0, 0.2, 0.5, 0.6);
    let d = crop_display_rect(&crop, ZEHN_GRAD, 1.5);
    assert_rect(
        &d,
        &anzeige_analytisch(&crop, ZEHN_GRAD, 1.5),
        F64_PFAD_EPS,
        "analytisch",
    );
    // Festgehaltene Werte (Ledger N4, Task 3).
    assert_close(d.x0, 0.003_798_061_746_947_967, F64_PFAD_EPS, "x0 Literal");
    assert_close(d.y0, 0.134_881_933_374_901_06, F64_PFAD_EPS, "y0 Literal");
}

#[test]
fn rahmen_ragt_bei_drehung_heraus() {
    // Crop unten links am Bildrand: bei +10 Grad ragt das Anzeige-Rechteck
    // links ueber die Anzeige hinaus, der Quell-Crop bleibt gueltig.
    let crop = rect(0.0, 0.6, 0.4, 0.4);
    let d = crop_display_rect(&crop, ZEHN_GRAD, 1.5);
    assert!(d.x0 < 0.0, "x0 = {} muss < 0 sein", d.x0);
    assert_rect(
        &d,
        &anzeige_analytisch(&crop, ZEHN_GRAD, 1.5),
        F64_PFAD_EPS,
        "analytisch",
    );
    assert_close(d.x0, -0.030_171_961_437_048_45, F64_PFAD_EPS, "x0 Literal");
}

#[test]
fn delta_linear() {
    let mut rng = Lcg(7);
    for i in 0..100 {
        let (du, dv) = (rng.range(-0.5, 0.5), rng.range(-0.5, 0.5));
        let angle = rng.range(-0.2, 0.2);
        let aspect = rng.range(0.5, 2.0);
        let (x1, y1) = display_delta_to_source(du, dv, angle, aspect);
        let (x2, y2) = display_delta_to_source(2.0 * du, 2.0 * dv, angle, aspect);
        assert_close(x2, 2.0 * x1, F64_EPS, &format!("Fall {i} x"));
        assert_close(y2, 2.0 * y1, F64_EPS, &format!("Fall {i} y"));
        let (lx, ly) = mul(&l_matrix(angle, aspect), du, dv);
        assert_close(x1, lx, F64_EPS, &format!("Fall {i} L x"));
        assert_close(y1, ly, F64_EPS, &format!("Fall {i} L y"));
    }
}
