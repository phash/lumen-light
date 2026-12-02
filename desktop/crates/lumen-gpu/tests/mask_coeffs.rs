//! Masken-Koeffizienten (Spec N4 „Koeffizienten“): die Shader-Formel in f32
//! auf den Koeffizienten aus `pack_masks` trifft `MaskShape::factor` (f64,
//! Port von `mask.ts`) auf |Delta| <= 2e-3.
//!
//! Masken = alle Masken der Faktor-Faelle aus den lumen-core-Vektoren
//! `tests/fixtures/mask.json` (ueber `repo_root()`, also `LUMEN_REPO_ROOT`-
//! faehig). Masken mit nicht endlichen Werten packt `pack_masks` nicht.

#[path = "common/golden.rs"]
mod golden;

use golden::repo_root;
use lumen_core::mask::{
    LinearMask, LocalAdjustments, MaskId, MaskInstance, MaskShape, PointUv, RadialMask,
};
use lumen_gpu::{LINEAR_BASE, MaskSlot, Masks, RADIAL_BASE, pack_masks};
use serde_json::Value;

/// Endliche Masken der Faelle: 45 linear + 38 radial.
const ENDLICH: usize = 83;
/// Nicht endliche Masken der Faelle: 6 linear + 13 radial.
const NICHT_ENDLICH: usize = 19;
const PUNKTE: usize = 10_000;
const TOLERANZ: f64 = 2e-3;

/// Zahl aus dem Fixture-Format ("NaN", "Infinity", "-Infinity", "-0").
fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().expect("Zahl"),
        Value::String(s) => match s.as_str() {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            "-0" => -0.0,
            other => panic!("unbekannte Zahl {other:?}"),
        },
        other => panic!("keine Zahl: {other}"),
    }
}

fn pt(v: &Value) -> PointUv {
    PointUv {
        u: num(&v["u"]),
        v: num(&v["v"]),
    }
}

/// Alle Masken der Faktor-Faelle in Fixture-Reihenfolge.
fn fixture_masken() -> Vec<MaskShape> {
    let pfad = repo_root().join("desktop/crates/lumen-core/tests/fixtures/mask.json");
    let bytes =
        std::fs::read(&pfad).unwrap_or_else(|e| panic!("{} nicht lesbar: {e}", pfad.display()));
    let fx: Value = serde_json::from_slice(&bytes).expect("mask.json");
    fx["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter_map(|c| {
            let m = &c["input"]["mask"];
            match c["fn"].as_str() {
                Some("computeLinearMaskFactor") => Some(MaskShape::Linear(LinearMask {
                    p1: pt(&m["p1"]),
                    p2: pt(&m["p2"]),
                    feather: num(&m["feather"]),
                })),
                Some("computeRadialMaskFactor") => Some(MaskShape::Radial(RadialMask {
                    center: pt(&m["center"]),
                    rx: num(&m["rx"]),
                    ry: num(&m["ry"]),
                    feather: num(&m["feather"]),
                })),
                _ => None,
            }
        })
        .collect()
}

/// Deterministischer Zufall (xorshift64*), keine neue Abhaengigkeit.
struct Zufall(u64);

impl Zufall {
    /// Gleichverteilt in [0, 1) als f32.
    fn f32(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let x = self.0.wrapping_mul(0x2545_f491_4f6c_dd1d);
        (x >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Shader-Formel der Verlaufsmaske in f32 (`develop.wgsl`).
fn shader_linear(s: &MaskSlot, uv: [f32; 2]) -> f32 {
    let x = (uv[0] * s.geom[0] + uv[1] * s.geom[1] + s.geom[2]).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Shader-Formel der Radialmaske in f32 (`develop.wgsl`).
fn shader_radial(s: &MaskSlot, uv: [f32; 2]) -> f32 {
    let q = [uv[0] * s.geom[0] + s.geom[2], uv[1] * s.geom[1] + s.geom[3]];
    let x = ((q[0] * q[0] + q[1] * q[1]) * s.ramp[0] + s.ramp[1]).clamp(0.0, 1.0);
    1.0 - x * x * (3.0 - 2.0 * x)
}

fn instanz(shape: MaskShape) -> MaskInstance {
    MaskInstance {
        id: MaskId("m0".into()),
        shape,
        local_adj: LocalAdjustments {
            exposure: 1.0,
            ..LocalAdjustments::default()
        },
    }
}

#[test]
fn koeffizienten_wie_factor() {
    let masken = fixture_masken();
    let mut zufall = Zufall(0x9e37_79b9_7f4a_7c15);
    let mut geprueft = 0usize;
    let mut verworfen = 0usize;
    let mut max_delta = 0.0f64;
    for shape in &masken {
        let packed: Masks = pack_masks(&[instanz(*shape)]);
        let slot = match shape {
            MaskShape::Linear(_) if packed.counts == [1, 0, 0, 0] => packed.slots[LINEAR_BASE],
            MaskShape::Radial(_) if packed.counts == [0, 1, 0, 0] => packed.slots[RADIAL_BASE],
            _ => {
                assert_eq!(packed.counts, [0; 4], "{shape:?}");
                verworfen += 1;
                continue;
            }
        };
        let mut max_maske = 0.0f64;
        for _ in 0..PUNKTE {
            let uv = [zufall.f32(), zufall.f32()];
            let gpu = match shape {
                MaskShape::Linear(_) => shader_linear(&slot, uv),
                MaskShape::Radial(_) => shader_radial(&slot, uv),
            };
            let referenz = shape.factor(PointUv {
                u: f64::from(uv[0]),
                v: f64::from(uv[1]),
            });
            let delta = (f64::from(gpu) - referenz).abs();
            assert!(
                delta <= TOLERANZ,
                "{shape:?} bei {uv:?}: Shader {gpu}, factor {referenz}"
            );
            max_maske = max_maske.max(delta);
        }
        max_delta = max_delta.max(max_maske);
        geprueft += 1;
    }
    eprintln!(
        "Koeffizienten: {geprueft} Masken x {PUNKTE} Punkte, max |Delta| {max_delta:.2e}, \
         {verworfen} nicht endlich verworfen"
    );
    assert_eq!(geprueft, ENDLICH, "gepruefte Masken");
    assert_eq!(verworfen, NICHT_ENDLICH, "verworfene Masken");
}
