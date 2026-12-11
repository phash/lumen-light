//! Synthetische Testbilder (Plan Task 1 Schritt 4): 256x256, sRGB-kodiert,
//! Rauschen im linearen Raum, Poisson+Gauss `var = a*x + b` je Kanal
//! unabhaengig (a = 0.002, b = 1e-5), eigener xorshift-PRNG + Box-Muller.

use crate::starlet::{Img, linear_to_srgb};

pub const SIZE: usize = 256;
pub const NOISE_A: f64 = 0.002;
pub const NOISE_B: f64 = 1e-5;
/// Graustufen der Flaechen (linear).
pub const FLAT_LEVELS: [f32; 5] = [0.02, 0.08, 0.18, 0.45, 0.8];
/// Kantenmitte (Spalte), Pixelmitten bei x + 0.5.
pub const EDGE_X: f64 = 128.0;

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Gleichverteilt in (0, 1].
    pub fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 1.0) / (1u64 << 53) as f64
    }
    /// Standardnormal (Box-Muller, beide Werte werden nicht gepuffert).
    pub fn gauss(&mut self) -> f64 {
        let u1 = self.uniform();
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

/// erf nach Abramowitz/Stegun 7.1.26 (Fehler < 1.5e-7).
pub fn erf(x: f64) -> f64 {
    let s = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let y = 1.0
        - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t
            + 0.254_829_592)
            * t
            * (-x * x).exp();
    s * y
}

/// Gauss-geglaettete Stufe (sigma 1 px) bei `EDGE_X`: Anteil der hellen Seite.
pub fn edge_t(x: usize) -> f64 {
    let z = (x as f64 + 0.5 - EDGE_X) / 1.0;
    0.5 * (1.0 + erf(z / std::f64::consts::SQRT_2))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Flat,
    FlatCorr,
    Edge,
    ColorEdge,
    Stripes,
    Shadow,
    Saturated,
}

pub struct Case {
    pub name: String,
    pub kind: Kind,
    /// Sauberes Bild (sRGB).
    pub clean: Img,
    /// Verrauschtes Bild (sRGB, auf unorm16 gerundet wie die Quelle).
    pub noisy: Img,
}

/// Lineares RGB je Pixel -> sauberes Img.
fn encode(lin: &[[f32; 3]]) -> Img {
    Img {
        w: SIZE,
        h: SIZE,
        px: lin
            .iter()
            .map(|p| {
                [
                    linear_to_srgb(p[0]),
                    linear_to_srgb(p[1]),
                    linear_to_srgb(p[2]),
                ]
            })
            .collect(),
    }
}

/// Weisses Standardrauschen je Kanal; `corr`: 3x3-Box (torisch) und auf
/// Varianz 1 skaliert (Faktor 3).
fn noise_field(rng: &mut Rng, corr: bool) -> Vec<[f64; 3]> {
    let n = SIZE * SIZE;
    let white: Vec<[f64; 3]> = (0..n)
        .map(|_| [rng.gauss(), rng.gauss(), rng.gauss()])
        .collect();
    if !corr {
        return white;
    }
    let mut out = vec![[0.0; 3]; n];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut s = [0.0; 3];
            for dy in [SIZE - 1, 0, 1] {
                for dx in [SIZE - 1, 0, 1] {
                    let v = white[((y + dy) % SIZE) * SIZE + (x + dx) % SIZE];
                    for i in 0..3 {
                        s[i] += v[i];
                    }
                }
            }
            // Mittel von 9 iid hat Std 1/3 -> * 3 = Summe / 3.
            out[y * SIZE + x] = [s[0] / 3.0, s[1] / 3.0, s[2] / 3.0];
        }
    }
    out
}

fn noisy(lin: &[[f32; 3]], field: &[[f64; 3]]) -> Img {
    let px: Vec<[f32; 3]> = lin
        .iter()
        .zip(field)
        .map(|(p, n)| {
            let mut o = [0.0f32; 3];
            for i in 0..3 {
                let x = f64::from(p[i]);
                let v = (x + (NOISE_A * x + NOISE_B).sqrt() * n[i]).clamp(0.0, 1.0);
                o[i] = linear_to_srgb(v as f32);
            }
            o
        })
        .collect();
    // Auf unorm16 runden wie die Quelle (Rgb16Image).
    Img::from_rgb16(
        &Img {
            w: SIZE,
            h: SIZE,
            px,
        }
        .to_rgb16(),
    )
}

fn case(name: &str, kind: Kind, lin: Vec<[f32; 3]>, seed: u64, corr: bool) -> Case {
    let mut rng = Rng::new(seed);
    let field = noise_field(&mut rng, corr);
    Case {
        name: name.to_string(),
        kind,
        clean: encode(&lin),
        noisy: noisy(&lin, &field),
    }
}

fn uniform(c: [f32; 3]) -> Vec<[f32; 3]> {
    vec![c; SIZE * SIZE]
}

/// Gleichhelle Rot/Gruen-Paare (gleiches lineares Y = 0.185).
pub const RED: [f32; 3] = [0.5, 0.1, 0.1];
pub const GREEN: [f32; 3] = [0.1, 0.218_9, 0.1];

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    for (i, l) in FLAT_LEVELS.iter().enumerate() {
        v.push(case(
            &format!("flat-{l}"),
            Kind::Flat,
            uniform([*l; 3]),
            11 + i as u64,
            false,
        ));
    }
    for (i, l) in FLAT_LEVELS.iter().enumerate() {
        v.push(case(
            &format!("corr-{l}"),
            Kind::FlatCorr,
            uniform([*l; 3]),
            31 + i as u64,
            true,
        ));
    }
    let edge: Vec<[f32; 3]> = (0..SIZE * SIZE)
        .map(|i| {
            let t = edge_t(i % SIZE) as f32;
            [0.2 + 0.6 * t; 3]
        })
        .collect();
    v.push(case("edge", Kind::Edge, edge, 51, false));
    let cedge: Vec<[f32; 3]> = (0..SIZE * SIZE)
        .map(|i| {
            let t = edge_t(i % SIZE) as f32;
            [
                RED[0] + (GREEN[0] - RED[0]) * t,
                RED[1] + (GREEN[1] - RED[1]) * t,
                RED[2] + (GREEN[2] - RED[2]) * t,
            ]
        })
        .collect();
    v.push(case("color-edge", Kind::ColorEdge, cedge, 61, false));
    let stripes: Vec<[f32; 3]> = (0..SIZE * SIZE)
        .map(|i| {
            let x = (i % SIZE) as f64;
            let s = 0.4 + 0.05 * (2.0 * std::f64::consts::PI * x / 4.0).sin();
            [s as f32; 3]
        })
        .collect();
    v.push(case("stripes", Kind::Stripes, stripes, 71, false));
    v.push(case(
        "shadow-0.01",
        Kind::Shadow,
        uniform([0.01; 3]),
        81,
        false,
    ));
    v.push(case(
        "sat-red",
        Kind::Saturated,
        uniform([0.6, 0.05, 0.05]),
        91,
        false,
    ));
    v.push(case(
        "sat-blue",
        Kind::Saturated,
        uniform([0.05, 0.05, 0.6]),
        92,
        false,
    ));
    v
}

/// 512x512 mit 8 waagerechten Helligkeitsstreifen auf den Klassenmitten
/// (sRGB (k + 0.5)/8), Rauschen wie oben: Wahrheit sigma je Klasse.
pub fn class_stripes(seed: u64) -> (Img, [f32; 8]) {
    const N: usize = 512;
    let mut rng = Rng::new(seed);
    let mut px = Vec::with_capacity(N * N);
    let mut levels = [0.0f32; 8];
    for (k, l) in levels.iter_mut().enumerate() {
        *l = crate::starlet::srgb_to_linear((k as f32 + 0.5) / 8.0);
    }
    for y in 0..N {
        let l = f64::from(levels[y * 8 / N]);
        for _ in 0..N {
            let mut o = [0.0f32; 3];
            for c in &mut o {
                let v = (l + (NOISE_A * l + NOISE_B).sqrt() * rng.gauss()).clamp(0.0, 1.0);
                *c = linear_to_srgb(v as f32);
            }
            px.push(o);
        }
    }
    let img = Img::from_rgb16(&Img { w: N, h: N, px }.to_rgb16());
    (img, levels)
}
