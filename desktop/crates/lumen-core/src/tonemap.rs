//! Port von `frontend/src/editor/tonemap.ts`: szenenbezogene Tonabbildung
//! (Prozessversion 2) und die CPU-Referenz der kompletten Ton-Stufe fuer PV1
//! und PV2 (Weissabgleich, Belichtung, Tonbereiche, Kontrast, Display-
//! Transform).
//!
//! Alles in f64 wie die JS-Zahlen: lumen-core ist das Orakel fuer den
//! f32-Shader (`lumen-gpu/src/shaders/develop.wgsl`), keine bitgenaue Kopie
//! der GPU. Die Konstanten setzt `lumen_gpu::shader` per Codegen in das WGSL
//! ein (`lumen-gpu/tests/wgsl_codegen.rs`).
//!
//! NaN-Semantik wie JS (Builder-Ruling 2): `js::max`/`js::min` statt
//! `f64::max`/`f64::min`. `Math.pow` wird zu `powf`; Basis 1 mit unendlichem
//! Exponenten (dort weicht JS ab) kommt hier nicht vor, alle Potenzen mit
//! moeglicherweise unendlichem Exponenten haben die Basis 2.

use crate::adjustments::{Adjustments, ProcessVersion};
use crate::js;

/// Mittelgrau (linear) — Pivot fuer Log-Belichtung und Kontrast.
pub const TM_PIVOT: f64 = 0.18;
/// Untergrenze der Luminanz vor log2 (vermeidet -inf bei Schwarz).
pub const TM_EPS: f64 = 0.00001;
/// Knie der Schulter (linear). Darunter ist f die Identitaet.
pub const TM_KNEE: f64 = 0.955;
/// Exponent des Schulter-Auslaufs.
pub const TM_TAIL: f64 = 0.3;
/// Ab Norm 1.0 laeuft die Entsaettigung ueber so viele Blendenstufen
/// von 0 auf 1 ("path to white").
pub const TM_PTW_EV: f64 = 5.0;

// Tonbereich-Masken im Log-Raum: ev = log2(Y / TM_PIVOT). GAIN =
// Blendenstufen bei Regler +-1 und voller Maske.
pub const TM_SHADOWS_GAIN: f64 = 2.5;
pub const TM_SHADOWS_LO: f64 = -3.0;
pub const TM_SHADOWS_HI: f64 = 0.5;
pub const TM_HIGHLIGHTS_GAIN: f64 = 1.5;
pub const TM_HIGHLIGHTS_LO: f64 = -0.5;
pub const TM_HIGHLIGHTS_HI: f64 = 2.5;
pub const TM_BLACKS_GAIN: f64 = 2.0;
pub const TM_BLACKS_LO: f64 = -4.5;
pub const TM_BLACKS_HI: f64 = -1.5;
pub const TM_WHITES_GAIN: f64 = 1.0;
pub const TM_WHITES_LO: f64 = 1.0;
pub const TM_WHITES_HI: f64 = 3.0;

/// Alle 17 Konstanten, die als `const NAME: f32 = WERT;` im Shader stehen,
/// in der Reihenfolge von `TONEMAP_GLSL_CONSTANTS`.
pub const TONEMAP_SHADER_CONSTANTS: [(&str, f64); 17] = [
    ("TM_PIVOT", TM_PIVOT),
    ("TM_EPS", TM_EPS),
    ("TM_KNEE", TM_KNEE),
    ("TM_TAIL", TM_TAIL),
    ("TM_PTW_EV", TM_PTW_EV),
    ("TM_SHADOWS_GAIN", TM_SHADOWS_GAIN),
    ("TM_SHADOWS_LO", TM_SHADOWS_LO),
    ("TM_SHADOWS_HI", TM_SHADOWS_HI),
    ("TM_HIGHLIGHTS_GAIN", TM_HIGHLIGHTS_GAIN),
    ("TM_HIGHLIGHTS_LO", TM_HIGHLIGHTS_LO),
    ("TM_HIGHLIGHTS_HI", TM_HIGHLIGHTS_HI),
    ("TM_BLACKS_GAIN", TM_BLACKS_GAIN),
    ("TM_BLACKS_LO", TM_BLACKS_LO),
    ("TM_BLACKS_HI", TM_BLACKS_HI),
    ("TM_WHITES_GAIN", TM_WHITES_GAIN),
    ("TM_WHITES_LO", TM_WHITES_LO),
    ("TM_WHITES_HI", TM_WHITES_HI),
];

/// Weissabgleich: Temperatur verschiebt R/B um `temperature * TEMP_GAIN`.
/// Gemeinsame Quelle fuer Ton-Stufe, Auto-WB und WB-Pipette.
pub const TEMP_GAIN: f64 = 0.4;
/// Weissabgleich: Tint verschiebt G gegen Magenta um `tint * TINT_GAIN`.
pub const TINT_GAIN: f64 = 0.3;

pub type Rgb = [f64; 3];

/// Regler der Ton-Stufe (global + Masken-Anteil bereits aufaddiert).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ToneParams {
    pub exposure: f64,
    pub contrast: f64,
    pub highlights: f64,
    pub shadows: f64,
    pub whites: f64,
    pub blacks: f64,
    pub temperature: f64,
    pub tint: f64,
}

impl ToneParams {
    /// `NEUTRAL_TONE_PARAMS`: alle Regler 0.
    pub const NEUTRAL: Self = Self {
        exposure: 0.0,
        contrast: 0.0,
        highlights: 0.0,
        shadows: 0.0,
        whites: 0.0,
        blacks: 0.0,
        temperature: 0.0,
        tint: 0.0,
    };

    /// Die acht Ton-Regler aus den globalen Adjustments (ohne Masken-Anteil).
    pub fn from_adjustments(a: &Adjustments) -> Self {
        Self {
            exposure: a.exposure,
            contrast: a.contrast,
            highlights: a.highlights,
            shadows: a.shadows,
            whites: a.whites,
            blacks: a.blacks,
            temperature: a.temperature,
            tint: a.tint,
        }
    }
}

/// sRGB-EOTF.
pub fn srgb_to_linear(c: f64) -> f64 {
    if c < 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB-OETF, Eingang vorher auf >= 0 geklemmt.
pub fn linear_to_srgb(c: f64) -> f64 {
    let v = js::max(c, 0.0);
    if v < 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// GLSL-smoothstep ohne Sonderfall: gleiche Kanten ergeben bei x == edge0 NaN.
pub fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = js::min(1.0, js::max(0.0, (x - edge0) / (edge1 - edge0)));
    t * t * (3.0 - 2.0 * t)
}

/// Rec.709-Luminanz.
pub fn luminance(c: Rgb) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn clamp01(x: f64) -> f64 {
    js::min(1.0, js::max(0.0, x))
}

/// Schulter-Kurve f (linear -> linear, Display-Bereich [0,1)): Identitaet bis
/// zum Knie (negativ auf 0 geklemmt), danach C1-stetiger Potenz-Auslauf.
pub fn shoulder(x: f64) -> f64 {
    if x <= TM_KNEE {
        return js::max(x, 0.0);
    }
    let w = 1.0 - TM_KNEE;
    1.0 - w * (1.0 + (x - TM_KNEE) / (TM_TAIL * w)).powf(-TM_TAIL)
}

/// Weissabgleich + Belichtung in linear, identisch fuer PV1 und PV2.
fn white_balance_and_exposure(srgb: Rgb, p: &ToneParams) -> Rgb {
    let mut r = srgb_to_linear(srgb[0]);
    let mut g = srgb_to_linear(srgb[1]);
    let mut b = srgb_to_linear(srgb[2]);
    let temp_k = p.temperature * TEMP_GAIN;
    let tint_k = p.tint * TINT_GAIN;
    r *= 1.0 + temp_k;
    b *= 1.0 - temp_k;
    g *= 1.0 + tint_k;
    r *= 1.0 - tint_k * 0.5;
    b *= 1.0 - tint_k * 0.5;
    let e = 2f64.powf(p.exposure);
    [
        js::max(r * e, 0.0),
        js::max(g * e, 0.0),
        js::max(b * e, 0.0),
    ]
}

/// PV1-Referenz: Tonwertarbeit im Display-Raum, ein Skalar fuer alle Kanaele.
fn tone_v1(lin: Rgb, p: &ToneParams) -> Rgb {
    let c = lin.map(|v| js::min(2.0, js::max(0.0, linear_to_srgb(v))));
    let l = luminance(c);
    // TS-Form 1 - smoothstep(e0, e1, L); das WGSL schreibt ss(e1, e0, L).
    let shadow_mask = 1.0 - smoothstep(0.0, 0.55, l);
    let highlight_mask = smoothstep(0.45, 1.0, l);
    let black_mask = 1.0 - smoothstep(0.0, 0.25, l);
    let white_mask = smoothstep(0.75, 1.0, l);
    let add = p.shadows * 0.3 * shadow_mask
        + p.highlights * 0.3 * highlight_mask
        + p.blacks * 0.25 * black_mask
        + p.whites * 0.25 * white_mask;
    c.map(|v| clamp01((v + add - 0.5) * (1.0 + p.contrast) + 0.5))
}

/// Log-Belichtung relativ zu Mittelgrau.
fn ev_of(lin: Rgb) -> f64 {
    (js::max(luminance(lin), TM_EPS) / TM_PIVOT).log2()
}

/// Summe der Tonbereich-Gains in Blendenstufen fuer einen ev-Wert
/// (Summationsreihenfolge wie TS).
pub fn tone_range_ev(ev: f64, p: &ToneParams) -> f64 {
    p.shadows * TM_SHADOWS_GAIN * (1.0 - smoothstep(TM_SHADOWS_LO, TM_SHADOWS_HI, ev))
        + p.highlights * TM_HIGHLIGHTS_GAIN * smoothstep(TM_HIGHLIGHTS_LO, TM_HIGHLIGHTS_HI, ev)
        + p.blacks * TM_BLACKS_GAIN * (1.0 - smoothstep(TM_BLACKS_LO, TM_BLACKS_HI, ev))
        + p.whites * TM_WHITES_GAIN * smoothstep(TM_WHITES_LO, TM_WHITES_HI, ev)
}

/// Display-Transform: Schulter auf max(r,g,b) als Verhaeltnis, Entsaettigung
/// Richtung Weiss. Eingang linear (unbegrenzt), Ausgang sRGB in [0,1].
pub fn display_transform(lin: Rgb) -> Rgb {
    let n = js::max(js::max(lin[0], lin[1]), lin[2]);
    if n <= 1e-6 {
        return [0.0, 0.0, 0.0];
    }
    let f_n = shoulder(n);
    let k = f_n / n;
    let d = smoothstep(0.0, TM_PTW_EV, n.log2());
    let white = linear_to_srgb(f_n);
    lin.map(|v| {
        let s = linear_to_srgb(v * k);
        // Form s + (white - s) * d wie TS (nicht s*(1-d) + white*d).
        clamp01(s + (white - s) * d)
    })
}

/// PV2-Referenz (Shader toneProcessV2).
fn tone_v2(lin: Rgb, p: &ToneParams) -> Rgb {
    let g = 2f64.powf(tone_range_ev(ev_of(lin), p));
    let ranged = [lin[0] * g, lin[1] * g, lin[2] * g];
    // ev nach dem Tonbereich-Gain neu bestimmt.
    let k = 2f64.powf(ev_of(ranged) * p.contrast);
    display_transform([ranged[0] * k, ranged[1] * k, ranged[2] * k])
}

/// Komplette Ton-Stufe: sRGB-Eingang (0..1) -> sRGB-Ausgang (0..1) vor
/// Saettigung/HSL/Tonkurve.
pub fn tone_stage(srgb: Rgb, p: &ToneParams, pv: ProcessVersion) -> Rgb {
    let lin = white_balance_and_exposure(srgb, p);
    match pv {
        ProcessVersion::V2 => tone_v2(lin, p),
        ProcessVersion::V1 => tone_v1(lin, p),
    }
}
