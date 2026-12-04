//! Metriken (Plan Task 1 Schritt 4). Alle auf sRGB-kodierten Werten 0..1;
//! Luma Y' und Chroma Cb'/Cr' mit BT.709-Gewichten auf den sRGB-Werten
//! (Cb' = (B' - Y') / 1.8556, Cr' = (R' - Y') / 1.5748).

use crate::starlet::Img;
use crate::synth::EDGE_X;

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
