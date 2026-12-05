//! Synthetische Testbilder und Metriken des Entrauschens (N5 Task 6, fuer
//! Task 7 mitbenutzt), geprueft aus `spikes/n5-denoise/src/{synth,metrics,
//! bilateral}.rs` uebernommen (Ruling 12): 256x256, sRGB-kodiert, Rauschen im
//! linearen Raum, Poisson+Gauss `var = a*x + b` je Kanal unabhaengig
//! (a = 0.002, b = 1e-5), eigener xorshift-PRNG + Box-Muller (kein `rand`).
//! Bilder als `Img` (f32 je Kanal, sRGB 0..1) mit `to_rgb16`/`from_rgb16`
//! fuer `SourceTexture::upload`. Metriken auf sRGB-Werten wie im Spike
//! (Ledger Task 1 „Metriken“). `bilateral_cpu` = CPU-Port des
//! Web-Bilaterals (`shaders.ts:259-281`) als Vergleich fuer Task 7.

#![allow(dead_code)]

use lumen_raw::Rgb16Image;

/// sRGB -> linear (wie `denoise.rs`).
pub fn srgb_to_linear(c: f32) -> f32 {
    if c >= 0.04045 {
        ((c + 0.055) / 1.055).powf(2.4)
    } else {
        c / 12.92
    }
}

/// Linear -> sRGB (Eingang auf >= 0 geklemmt).
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.max(0.0);
    if c >= 0.003_130_8 {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    } else {
        c * 12.92
    }
}

/// Bild mit sRGB-kodierten f32-Werten je Kanal.
#[derive(Debug, Clone, PartialEq)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f32; 3]>,
}

impl Img {
    pub fn from_rgb16(img: &Rgb16Image) -> Img {
        let px = img
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| {
                [
                    f32::from(p[0]) / 65535.0,
                    f32::from(p[1]) / 65535.0,
                    f32::from(p[2]) / 65535.0,
                ]
            })
            .collect();
        Img {
            w: img.width as usize,
            h: img.height as usize,
            px,
        }
    }

    pub fn to_rgb16(&self) -> Rgb16Image {
        let mut data = Vec::with_capacity(self.px.len() * 3);
        for p in &self.px {
            for c in p {
                data.push((c.clamp(0.0, 1.0) * 65535.0).round() as u16);
            }
        }
        Rgb16Image {
            width: self.w as u32,
            height: self.h as u32,
            data,
        }
    }

    /// Aus einer GPU-Rueckgabe (`[f32; 4]` je Pixel, Alpha verworfen).
    pub fn from_rgba(w: usize, h: usize, px: &[[f32; 4]]) -> Img {
        assert_eq!(px.len(), w * h);
        Img {
            w,
            h,
            px: px.iter().map(|p| [p[0], p[1], p[2]]).collect(),
        }
    }

    /// Pixel an geklemmten Indizes.
    pub fn at(&self, x: isize, y: isize) -> [f32; 3] {
        let xx = x.clamp(0, self.w as isize - 1) as usize;
        let yy = y.clamp(0, self.h as isize - 1) as usize;
        self.px[yy * self.w + xx]
    }
}

/// Bild `w` x `h` aus linearem RGB je Pixel; mit `seed` Poisson+Gauss-
/// Rauschen wie `cases()`, auf unorm16 gerundet wie die Quelle.
pub fn bild(w: usize, h: usize, seed: Option<u64>, f: impl Fn(usize, usize) -> [f32; 3]) -> Img {
    let mut rng = seed.map(Rng::new);
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let lin = f(x, y);
            let mut o = [0.0f32; 3];
            for i in 0..3 {
                let l = f64::from(lin[i]);
                let v = match rng.as_mut() {
                    Some(r) => (l + (NOISE_A * l + NOISE_B).sqrt() * r.gauss()).clamp(0.0, 1.0),
                    None => l.clamp(0.0, 1.0),
                };
                o[i] = linear_to_srgb(v as f32);
            }
            px.push(o);
        }
    }
    Img::from_rgb16(&Img { w, h, px }.to_rgb16())
}

// ---- Generatoren (spike synth.rs) ----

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
        *l = srgb_to_linear((k as f32 + 0.5) / 8.0);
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

// ---- Metriken (spike metrics.rs) ----

pub fn luma(p: [f32; 3]) -> f64 {
    0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])
}

pub fn chroma(p: [f32; 3]) -> (f64, f64) {
    let y = luma(p);
    (
        (f64::from(p[2]) - y) / 1.8556,
        (f64::from(p[0]) - y) / 1.5748,
    )
}

/// PSNR der Luma in dB (Spitze 1).
pub fn luma_psnr(clean: &Img, x: &Img) -> f64 {
    let mse: f64 = clean
        .px
        .iter()
        .zip(&x.px)
        .map(|(a, b)| (luma(*a) - luma(*b)).powi(2))
        .sum::<f64>()
        / clean.px.len() as f64;
    10.0 * (1.0 / mse.max(1e-20)).log10()
}

/// Luma-PSNR-Gewinn in dB: PSNR(nachher) - PSNR(verrauscht).
pub fn luma_gain(clean: &Img, noisy: &Img, out: &Img) -> f64 {
    luma_psnr(clean, out) - luma_psnr(clean, noisy)
}

fn var(v: &[f64]) -> f64 {
    let m = v.iter().sum::<f64>() / v.len() as f64;
    v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64
}

/// Chroma-Rest in %: sqrt((var Cb' + var Cr') nachher / vorher).
pub fn chroma_rest(noisy: &Img, out: &Img) -> f64 {
    let s = |img: &Img| {
        let (cb, cr): (Vec<f64>, Vec<f64>) = img.px.iter().map(|p| chroma(*p)).unzip();
        var(&cb) + var(&cr)
    };
    100.0 * (s(out) / s(noisy).max(1e-30)).sqrt()
}

/// Mittleres Luma-Profil ueber die Zeilen `rows`.
fn profile(img: &Img, rows: std::ops::Range<usize>) -> Vec<f64> {
    let n = rows.len() as f64;
    (0..img.w)
        .map(|x| {
            rows.clone()
                .map(|y| luma(img.px[y * img.w + x]))
                .sum::<f64>()
                / n
        })
        .collect()
}

/// 10-90-%-Breite eines steigenden Profils zwischen `lo` und `hi`, erste
/// Kreuzung im Fenster um die Kante, linear interpoliert.
fn width_10_90(p: &[f64], lo: f64, hi: f64) -> f64 {
    let cross = |q: f64| {
        let ziel = lo + q * (hi - lo);
        let start = EDGE_X as usize - 32;
        for x in start..start + 64 {
            if p[x] < ziel && p[x + 1] >= ziel {
                return x as f64 + (ziel - p[x]) / (p[x + 1] - p[x]);
            }
        }
        f64::NAN
    };
    cross(0.9) - cross(0.1)
}

pub struct EdgeMetric {
    pub width_clean: f64,
    pub width_out: f64,
    /// Zuwachs in %.
    pub growth: f64,
    /// Ueberschwinger in 1/255.
    pub halo: f64,
}

/// Kante: Mittel von 64 Zeilen (96..160), Plateaus aus dem sauberen Profil
/// (Spalten 16 und 240); Halo = groesster Ueberschwinger ueber/unter den
/// Plateaus im Bereich x 64..192, in 1/255.
pub fn edge(clean: &Img, out: &Img) -> EdgeMetric {
    let pc = profile(clean, 96..160);
    let po = profile(out, 96..160);
    let (lo, hi) = (pc[16], pc[240]);
    let wc = width_10_90(&pc, lo, hi);
    let wo = width_10_90(&po, lo, hi);
    let halo = po[64..192]
        .iter()
        .map(|v| (v - hi).max(lo - v).max(0.0))
        .fold(0.0, f64::max)
        * 255.0;
    EdgeMetric {
        width_clean: wc,
        width_out: wo,
        growth: (wo / wc - 1.0) * 100.0,
        halo,
    }
}

/// Michelson-Kontrast der Luma ueber die 4 Phasen (x mod 4), Zeilen und
/// Spalten 32..224.
pub fn michelson(img: &Img) -> f64 {
    let mut s = [0.0f64; 4];
    let mut n = [0usize; 4];
    for y in 32..224 {
        for x in 32..224 {
            s[x % 4] += luma(img.px[y * img.w + x]);
            n[x % 4] += 1;
        }
    }
    let m: Vec<f64> = s.iter().zip(&n).map(|(a, b)| a / *b as f64).collect();
    let mx = m.iter().copied().fold(f64::MIN, f64::max);
    let mn = m.iter().copied().fold(f64::MAX, f64::min);
    (mx - mn) / (mx + mn)
}

/// Streifen-Kontrast nachher / sauber in %.
pub fn stripes(clean: &Img, out: &Img) -> f64 {
    100.0 * michelson(out) / michelson(clean)
}

/// Farbsaum: max |mittleres dCb'|, |dCr'| (Spaltenmittel der Zeilen
/// 32..224) im Band +-4 px um die Kante, in 1/255.
pub fn color_fringe(clean: &Img, out: &Img) -> f64 {
    let col = |img: &Img, x: usize| {
        let (mut cb, mut cr) = (0.0, 0.0);
        for y in 32..224 {
            let (b, r) = chroma(img.px[y * img.w + x]);
            cb += b;
            cr += r;
        }
        (cb / 192.0, cr / 192.0)
    };
    let e = EDGE_X as usize;
    let mut m = 0.0f64;
    for x in e - 4..e + 4 {
        let (cb0, cr0) = col(clean, x);
        let (cb1, cr1) = col(out, x);
        m = m.max((cb1 - cb0).abs()).max((cr1 - cr0).abs());
    }
    m * 255.0
}

/// Farbton-Drift: max je Kanal |Mittel nachher - Mittel sauber| in 1/255.
pub fn hue_drift(clean: &Img, out: &Img) -> f64 {
    let mean = |img: &Img, c: usize| {
        img.px.iter().map(|p| f64::from(p[c])).sum::<f64>() / img.px.len() as f64
    };
    (0..3)
        .map(|c| (mean(out, c) - mean(clean, c)).abs())
        .fold(0.0, f64::max)
        * 255.0
}

/// Groesste und mittlere Abweichung zweier Bilder in 1/255.
pub fn diff(a: &Img, b: &Img) -> (f64, f64) {
    let mut mx = 0.0f64;
    let mut sum = 0.0f64;
    for (p, q) in a.px.iter().zip(&b.px) {
        for i in 0..3 {
            let d = f64::from((p[i] - q[i]).abs());
            mx = mx.max(d);
            sum += d;
        }
    }
    (mx * 255.0, sum / (a.px.len() * 3) as f64 * 255.0)
}

// ---- Bilateral (spike bilateral.rs) ----

fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

pub fn bilateral_cpu(img: &Img, nr: f32) -> Img {
    if nr <= 0.001 {
        return img.clone();
    }
    let tonal = 0.05 + (1.0 - nr) * 0.3;
    let mut px = Vec::with_capacity(img.px.len());
    for y in 0..img.h as isize {
        for x in 0..img.w as isize {
            let src = img.at(x, y);
            let ls = luminance(src);
            let mut sum = [0.0f32; 3];
            let mut wsum = 0.0f32;
            for oy in -1..=1isize {
                for ox in -1..=1isize {
                    let sn = img.at(x + ox, y + oy);
                    let dl = luminance(sn) - ls;
                    let wt = (-(dl * dl) / (tonal * tonal)).exp();
                    let wsx = if ox == 0 { 1.0 } else { 0.5 };
                    let wsy = if oy == 0 { 1.0 } else { 0.5 };
                    let w = wt * wsx * wsy;
                    for i in 0..3 {
                        sum[i] += sn[i] * w;
                    }
                    wsum += w;
                }
            }
            let d = wsum.max(1e-4);
            px.push([
                src[0] + (sum[0] / d - src[0]) * nr,
                src[1] + (sum[1] / d - src[1]) * nr,
                src[2] + (sum[2] / d - src[2]) * nr,
            ]);
        }
    }
    Img {
        w: img.w,
        h: img.h,
        px,
    }
}
