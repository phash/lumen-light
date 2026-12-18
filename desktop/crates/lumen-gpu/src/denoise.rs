//! Rauschmodell des Entrauschens auf der CPU (N5 Task 5, Rulings 3, 5, 16).
//!
//! Rein, ohne GPU. `estimate_noise` schaetzt das Bildrauschen je
//! Helligkeitsklasse und Kanal (Y, Cb, Cr, linear) aus schwach texturierten
//! Bloecken mit Rauschhuelle (Spike `starlet::estimate_noise_wt`, Ledger
//! Task 1b „(2)“). Stufe i des Starlet-Entrauschens nutzt `sigma · k_i`
//! (`starlet_noise_factors`, Ruling 5); die Chroma-Fuehrung normiert mit
//! `g_i` (`starlet_guide_factors`, Ruling 16). Kein Modell je Wavelet-Stufe
//! (Manuel a, 2026-12-05).
//!
//! Seit N5 Task 6 auch der Vorpass-Schluessel `DenoiseKey`, das
//! Stufen-Uniform `DenoiseLevel` und `level_uniforms` (rein, CPU); die
//! GPU-Paesse selbst baut `denoise_pass`.

use bytemuck::{Pod, Zeroable};
use lumen_core::adjustments::Adjustments;
use lumen_raw::Rgb16Image;
use std::sync::OnceLock;

use crate::device::SourceTexture;
use crate::lru::CacheKey;
use crate::params::{DevelopParams, STAGE_THRESHOLD, denoise_active};

/// Starlet-Stufen (Schrittweiten 1, 2, 4, 8, 16).
pub const DENOISE_LEVELS: usize = 5;
/// Helligkeitsklassen des Rauschmodells (Ruling 5).
pub const NOISE_CLASSES: usize = 8;
/// Mindestproben einer Klasse; weniger = Nachbarklasse (Ruling 5, Spike 1b).
pub const MIN_CLASS_SAMPLES: usize = 8000;
/// Luma-Schwelle je Einheit `noiseReduction` (Spike-Kalibrierung).
pub const DENOISE_LUMA_GAIN: f64 = 3.0;
/// Chroma-Schwelle je Einheit `noiseReductionColor`.
pub const DENOISE_CHROMA_GAIN: f64 = 3.0;
/// Senkung der Luma-Schwelle der Stufen 1-2 je Einheit `noiseReductionDetail`.
pub const DENOISE_DETAIL_GAIN: f64 = 0.8;
/// Kantenschwelle E0 der Chroma-Fuehrung (Ruling 16).
pub const DENOISE_GUIDE_E0: f64 = 3.0;
/// Blockkante in Proben (8 x 8 Proben je Block).
pub const WT_BLOCK: usize = 8;
/// Anteil der texturaermsten Bloecke je Klasse und Kanal.
pub const WT_QUANTILE: f64 = 0.25;
/// Std des 1D-Detailfilters `x0 - B3 * x` fuer weisses Rauschen sigma 1:
/// sqrt(0,625² + 2·0,25² + 2·0,0625²).
pub const WT_RESID_STD: f64 = 0.723_489_5;
/// Korrektur der Auswahl-Verzerrung (Minimum ueber vier Richtungen, unterstes
/// Quantil) fuer Schrittweite 1 und 2, numerisch auf weissem Rauschen
/// (Test `korrektur_numerisch`).
pub const WT_CORR: [f64; 2] = [1.2302, 1.1872];

/// B3-Spline-Kern `[1,4,6,4,1]/16`.
const B3: [f64; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
/// Mindestproben eines Randblocks (halber Block).
const WT_MIN_BLOCK: u32 = (WT_BLOCK * WT_BLOCK / 2) as u32;
/// BT.709-Gewichte (linear) und Chroma-Teiler.
const WR: f32 = 0.2126;
const WG: f32 = 0.7152;
const WB: f32 = 0.0722;
const CB_DIV: f32 = 1.8556;
const CR_DIV: f32 = 1.5748;

/// Rauschfaktoren `k_i` (i = 1..5): Norm der 2D-Impulsantwort von
/// `d_i = c_{i-1} - c_i` fuer weisses Rauschen sigma 1 (separabler B3-Kern
/// mit Schrittweite `2^(i-1)`), numerisch auf einem 257x257-Raster
/// (Reichweite 62 < 128). Einmal gerechnet und gemerkt.
pub fn starlet_noise_factors() -> [f64; DENOISE_LEVELS] {
    impulse_factors().0
}

/// Fuehrungsfaktoren `g_i` (i = 1..5, Ruling 16): Rauschstd von
/// `c_{i-1}(p + 2s·e) - c_{i-1}(p - 2s·e)` entlang einer Achse fuer weisses
/// Rauschen sigma 1, `s = 2^(i-1)`, `c_0` = Bild; numerisch wie `k_i`.
pub fn starlet_guide_factors() -> [f64; DENOISE_LEVELS] {
    impulse_factors().1
}

/// `(k_i, g_i)` aus derselben Impulsantwort.
fn impulse_factors() -> &'static ([f64; DENOISE_LEVELS], [f64; DENOISE_LEVELS]) {
    static F: OnceLock<([f64; DENOISE_LEVELS], [f64; DENOISE_LEVELS])> = OnceLock::new();
    F.get_or_init(|| {
        const N: usize = 257;
        let mut c = vec![0.0f64; N * N];
        c[(N / 2) * N + N / 2] = 1.0;
        let mut k = [0.0; DENOISE_LEVELS];
        let mut g = [0.0; DENOISE_LEVELS];
        for i in 0..DENOISE_LEVELS {
            let s = 1isize << i;
            let at = |v: &[f64], x: isize, y: isize| {
                if (0..N as isize).contains(&x) && (0..N as isize).contains(&y) {
                    v[y as usize * N + x as usize]
                } else {
                    0.0
                }
            };
            let mut e = 0.0;
            for y in 0..N as isize {
                for x in 0..N as isize {
                    let d = at(&c, x + 2 * s, y) - at(&c, x - 2 * s, y);
                    e += d * d;
                }
            }
            g[i] = e.sqrt();
            let mut tmp = vec![0.0f64; N * N];
            for y in 0..N as isize {
                for x in 0..N as isize {
                    tmp[y as usize * N + x as usize] = B3
                        .iter()
                        .enumerate()
                        .map(|(t, w)| w * at(&c, x + (t as isize - 2) * s, y))
                        .sum();
                }
            }
            let mut next = vec![0.0f64; N * N];
            for y in 0..N as isize {
                for x in 0..N as isize {
                    next[y as usize * N + x as usize] = B3
                        .iter()
                        .enumerate()
                        .map(|(t, w)| w * at(&tmp, x, y + (t as isize - 2) * s))
                        .sum();
                }
            }
            let e: f64 = c.iter().zip(&next).map(|(a, b)| (a - b) * (a - b)).sum();
            k[i] = e.sqrt();
            c = next;
        }
        (k, g)
    })
}

fn srgb_to_linear(c: f32) -> f32 {
    if c >= 0.04045 {
        ((c + 0.055) / 1.055).powf(2.4)
    } else {
        c / 12.92
    }
}

/// Wie `linear_to_srgb` in `develop.wgsl` (Eingang auf >= 0 geklemmt).
fn linear_to_srgb(c: f32) -> f32 {
    let c = c.max(0.0);
    if c >= 0.003_130_8 {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    } else {
        c * 12.92
    }
}

/// Klasse nach Ruling 5: `min(7, floor(8 · linear_to_srgb(Y)))` ueber das
/// lineare Y; NaN und Werte <= 0 = Klasse 0. Dieselbe Funktion wie im
/// Shader (dort ueber `Y(c_1)`).
pub fn class_of(y_lin: f32) -> usize {
    if y_lin.is_nan() {
        return 0;
    }
    let v = linear_to_srgb(y_lin).clamp(0.0, 1.0);
    ((v * 8.0).floor() as usize).min(NOISE_CLASSES - 1)
}

/// Lineares RGB -> YCbCr (BT.709, linear): `Y = 0.2126 R + 0.7152 G +
/// 0.0722 B`, `Cb = (B - Y) / 1.8556`, `Cr = (R - Y) / 1.5748`.
pub fn rgb_to_ycbcr(lin: [f32; 3]) -> [f32; 3] {
    let y = WR * lin[0] + WG * lin[1] + WB * lin[2];
    [y, (lin[2] - y) / CB_DIV, (lin[0] - y) / CR_DIV]
}

/// Umkehrung von `rgb_to_ycbcr`.
pub fn ycbcr_to_rgb(c: [f32; 3]) -> [f32; 3] {
    let r = c[0] + CR_DIV * c[2];
    let b = c[0] + CB_DIV * c[1];
    let g = (c[0] - WR * r - WB * b) / WG;
    [r, g, b]
}

/// Rauschmodell: Bildrauschen-sigma je Kanal (Y, Cb, Cr, linear) und
/// Helligkeitsklasse (Ruling 5), bezogen auf die volle Aufloesung des
/// geschaetzten Bildes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseModel {
    /// Y, Cb, Cr je Klasse, Bildrauschen, linear.
    pub sigma: [[f32; NOISE_CLASSES]; 3],
    /// Immer die lange Kante des geschaetzten Bildes, unabhaengig von der
    /// Schrittweite (sigma gilt fuer die volle Aufloesung).
    pub ref_long_edge: u32,
}

impl NoiseModel {
    /// sigma fuer ein Bild mit langer Kante `long_edge`: `sigma / f`,
    /// `f = ref_long_edge / long_edge` (Box-Verkleinerung um `f` senkt
    /// weisses Rauschen um `f`).
    pub fn scaled(&self, long_edge: u32) -> [[f32; NOISE_CLASSES]; 3] {
        if long_edge == self.ref_long_edge {
            return self.sigma;
        }
        let f = f64::from(self.ref_long_edge.max(1)) / f64::from(long_edge.max(1));
        self.sigma.map(|ch| ch.map(|v| (f64::from(v) / f) as f32))
    }

    /// Stufentabelle (Ruling 5): Stufe i, Klasse k = `(Y, Cb, Cr) =
    /// scaled(long_edge)[.][k] · k_i`, w = 0.
    pub fn level_table(&self, long_edge: u32) -> [[[f32; 4]; NOISE_CLASSES]; DENOISE_LEVELS] {
        let s = self.scaled(long_edge);
        let k = starlet_noise_factors();
        std::array::from_fn(|i| {
            let ki = k[i] as f32;
            std::array::from_fn(|kl| [s[0][kl] * ki, s[1][kl] * ki, s[2][kl] * ki, 0.0])
        })
    }
}

/// Schwachtextur-Schaetzung mit Rauschhuelle (Spike
/// `starlet::estimate_noise_wt`, Ledger Task 1b „(2)“), `stride` 1 oder 2
/// (App und Bench 2, Sicht-Golden 1):
/// 1. sRGB unorm16 -> linear -> YCbCr BT.709.
/// 2. Proben auf dem Raster `2 + stride·j` in x und y (nur innen, alle
///    Abgriffe ±2 liegen im Bild; Kante < 5 -> keine Proben).
/// 3. Je Probe und Kanal vier gerichtete 1D-Residuen
///    `r = 0,625·x0 - 0,25·(x-1 + x+1) - 0,0625·(x-2 + x+2)` waagerecht,
///    senkrecht und auf beiden Diagonalen (Abstaende in voller Aufloesung).
/// 4. Block = 8 x 8 Proben (Randbloecke ab 32); je Block und Kanal das
///    kleinste mittlere |r| der vier Richtungen, Block-sigma = das ·
///    sqrt(π/2) / `WT_RESID_STD`; Klasse = `class_of(mittleres Y)`.
/// 5. Je Klasse und Kanal die texturaermsten `ceil(WT_QUANTILE·n)` Bloecke,
///    Rohwert = deren Median · `WT_CORR[stride - 1]`.
/// 6. Rauschhuelle `sigma_k <= sigma_j · sqrt(x_k / x_j)` (j >= 1 dunkler).
/// 7. Klassen mit < `MIN_CLASS_SAMPLES` Proben nehmen die naechste Klasse
///    mit genug Proben (Gleichstand: die dunklere), ganz ohne -> 0.
///
/// 4 Threads ueber Blockzeilen, Ergebnis unabhaengig von der Aufteilung.
pub fn estimate_noise(img: &Rgb16Image, stride: u32) -> NoiseModel {
    assert!(
        stride == 1 || stride == 2,
        "Schrittweite {stride}: nur 1 oder 2 erlaubt"
    );
    let mut st = image_stats(img, stride);
    let (mut raw, x) = raw_from_blocks(&mut st, WT_CORR[stride as usize - 1] as f32);
    noise_hull(&mut raw, &x, &st.counts);
    NoiseModel {
        sigma: fill_classes(&raw, &st.counts),
        ref_long_edge: img.width.max(img.height),
    }
}

/// Block-sigmas mit mittlerem Y des Blocks (linear) je Klasse und Kanal
/// plus Proben je Klasse.
struct BlockStats {
    sigma: [[Vec<(f32, f32)>; 3]; NOISE_CLASSES],
    counts: [usize; NOISE_CLASSES],
}

#[derive(Clone, Copy, Default)]
struct BlockAcc {
    sum_y: f64,
    n: u32,
    /// Summe |r| je Kanal und Richtung (waagerecht, senkrecht, zwei Diagonalen).
    abs: [[f32; 4]; 3],
}

/// Block-Statistik ueber ein Bild `w` x `h`, dessen Zeile `r` (YCbCr linear)
/// `row(r, out)` liefert (Schritte 2-4 von `estimate_noise`).
fn block_stats<F>(w: usize, h: usize, stride: u32, row: F) -> BlockStats
where
    F: Fn(usize, &mut Vec<[f32; 3]>) + Sync,
{
    let stride = stride.max(1) as usize;
    let inner = |n: usize| -> Vec<usize> {
        if n >= 5 {
            (2..n - 2).step_by(stride).collect()
        } else {
            Vec::new()
        }
    };
    let (xs, ys) = (inner(w), inner(h));
    let bcols = xs.len().div_ceil(WT_BLOCK);
    let brows = ys.len().div_ceil(WT_BLOCK);
    let mut blocks = vec![BlockAcc::default(); bcols * brows];
    if bcols > 0 && brows > 0 {
        let per = brows.div_ceil(4).max(1);
        std::thread::scope(|s| {
            for (ti, part) in blocks.chunks_mut(per * bcols).enumerate() {
                let (xs, ys, row) = (&xs, &ys, &row);
                s.spawn(move || {
                    let br0 = ti * per;
                    let nbr = part.len() / bcols;
                    let sy0 = br0 * WT_BLOCK;
                    let sy1 = ((br0 + nbr) * WT_BLOCK).min(ys.len());
                    // Ringpuffer aus 5 Zeilen (y-2..=y+2), Zeile r in Platz
                    // r % 5 (Review r1 GPU-3: frueher alle Zeilen des Bandes,
                    // zusammen 12 B/px). Gleiche Zeilenwerte, gleiche
                    // Akkumulationsreihenfolge: Ergebnis bitgleich.
                    let mut ring: [(usize, Vec<[f32; 3]>); 5] =
                        std::array::from_fn(|_| (usize::MAX, Vec::with_capacity(w)));
                    for (si, &y) in ys.iter().enumerate().take(sy1).skip(sy0) {
                        for r in y - 2..=y + 2 {
                            let platz = &mut ring[r % 5];
                            if platz.0 != r {
                                row(r, &mut platz.1);
                                assert_eq!(platz.1.len(), w, "Zeile {r}: Laenge");
                                platz.0 = r;
                            }
                        }
                        let ring = &ring;
                        let at = |x: usize, y: usize| ring[y % 5].1[x];
                        let brow = si / WT_BLOCK - br0;
                        for (sj, &x) in xs.iter().enumerate() {
                            let b = &mut part[brow * bcols + sj / WT_BLOCK];
                            let c = at(x, y);
                            b.sum_y += f64::from(c[0]);
                            b.n += 1;
                            // Je Richtung die Abgriffe -2, -1, +1, +2.
                            let dirs: [[[f32; 3]; 4]; 4] = [
                                [at(x - 2, y), at(x - 1, y), at(x + 1, y), at(x + 2, y)],
                                [at(x, y - 2), at(x, y - 1), at(x, y + 1), at(x, y + 2)],
                                [
                                    at(x - 2, y - 2),
                                    at(x - 1, y - 1),
                                    at(x + 1, y + 1),
                                    at(x + 2, y + 2),
                                ],
                                [
                                    at(x - 2, y + 2),
                                    at(x - 1, y + 1),
                                    at(x + 1, y - 1),
                                    at(x + 2, y - 2),
                                ],
                            ];
                            for (di, d) in dirs.iter().enumerate() {
                                for ch in 0..3 {
                                    let r = 0.625 * c[ch]
                                        - 0.25 * (d[1][ch] + d[2][ch])
                                        - 0.0625 * (d[0][ch] + d[3][ch]);
                                    b.abs[ch][di] += r.abs();
                                }
                            }
                        }
                    }
                });
            }
        });
    }
    let mut out = BlockStats {
        sigma: std::array::from_fn(|_| std::array::from_fn(|_| Vec::new())),
        counts: [0; NOISE_CLASSES],
    };
    let scale = ((std::f64::consts::PI / 2.0).sqrt() / WT_RESID_STD) as f32;
    for b in &blocks {
        if b.n < WT_MIN_BLOCK {
            continue;
        }
        let y = (b.sum_y / f64::from(b.n)) as f32;
        let k = class_of(y);
        out.counts[k] += b.n as usize;
        for ch in 0..3 {
            let m = b.abs[ch].iter().copied().fold(f32::MAX, f32::min);
            out.sigma[k][ch].push((m / b.n as f32 * scale, y));
        }
    }
    out
}

/// Tabelle unorm16 -> linear.
fn lin_lut() -> &'static [f32] {
    static LUT: OnceLock<Vec<f32>> = OnceLock::new();
    LUT.get_or_init(|| {
        (0..=u16::MAX)
            .map(|v| srgb_to_linear(f32::from(v) / 65535.0))
            .collect()
    })
}

/// Block-Statistik eines RGB16-Bildes (sRGB unorm16).
fn image_stats(img: &Rgb16Image, stride: u32) -> BlockStats {
    let lut = lin_lut();
    let w = img.width as usize;
    block_stats(w, img.height as usize, stride, |r, out| {
        out.clear();
        let base = r * w * 3;
        for &[r, g, b] in img.data[base..base + w * 3].as_chunks::<3>().0 {
            out.push(rgb_to_ycbcr([
                lut[usize::from(r)],
                lut[usize::from(g)],
                lut[usize::from(b)],
            ]));
        }
    })
}

/// Rohwert einer Klasse und eines Kanals: Median der texturaermsten
/// `m = clamp(ceil(WT_QUANTILE · n), 1, n)` Block-sigmas (Element `m/2`
/// der aufsteigend sortierten Liste) und das mittlere Y dieser `m`
/// Bloecke; (0, 0) bei leer.
fn select(v: &mut [(f32, f32)]) -> (f32, f32) {
    if v.is_empty() {
        return (0.0, 0.0);
    }
    v.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let m = ((WT_QUANTILE * v.len() as f64).ceil() as usize).clamp(1, v.len());
    let y = v[..m].iter().map(|p| f64::from(p.1)).sum::<f64>() / m as f64;
    (v[m / 2].0, y as f32)
}

/// Rohwerte und mittleres Y der Auswahl je Kanal und Klasse.
type Raw = ([[f32; NOISE_CLASSES]; 3], [[f32; NOISE_CLASSES]; 3]);

/// Schritt 5: Rohwert `select · corr` und mittleres Y je Kanal und Klasse.
fn raw_from_blocks(st: &mut BlockStats, corr: f32) -> Raw {
    let mut raw = [[0.0f32; NOISE_CLASSES]; 3];
    let mut x = [[0.0f32; NOISE_CLASSES]; 3];
    for k in 0..NOISE_CLASSES {
        for ch in 0..3 {
            let (sg, y) = select(&mut st.sigma[k][ch]);
            raw[ch][k] = sg * corr;
            x[ch][k] = y;
        }
    }
    (raw, x)
}

/// Schritt 6, Rauschhuelle: Sensorrauschen (`var = a·x + b`, a, b >= 0)
/// waechst hoechstens proportional zur Helligkeit, also
/// `sigma_k <= sigma_j · sqrt(x_k / x_j)` fuer jede dunklere gueltige Klasse
/// j >= 1 (Klasse 0 nie Quelle: die Klemmung bei Schwarz drueckt ihr sigma).
/// Kappt Klassen, in denen auch die texturaermsten Bloecke Textur tragen.
fn noise_hull(
    raw: &mut [[f32; NOISE_CLASSES]; 3],
    x: &[[f32; NOISE_CLASSES]; 3],
    counts: &[usize; NOISE_CLASSES],
) {
    for ch in 0..3 {
        for k in 2..NOISE_CLASSES {
            if counts[k] < MIN_CLASS_SAMPLES || x[ch][k] <= 0.0 {
                continue;
            }
            let mut cap = f32::MAX;
            for j in 1..k {
                if counts[j] >= MIN_CLASS_SAMPLES && x[ch][j] > 0.0 && raw[ch][j] > 0.0 {
                    cap = cap.min(raw[ch][j] * (x[ch][k] / x[ch][j]).sqrt());
                }
            }
            raw[ch][k] = raw[ch][k].min(cap);
        }
    }
}

/// Schritt 7: Klassen mit weniger als `MIN_CLASS_SAMPLES` Proben nehmen die
/// naechste Klasse mit genug Proben (Gleichstand: die dunklere), ganz ohne
/// -> 0.
fn fill_classes(
    raw: &[[f32; NOISE_CLASSES]; 3],
    counts: &[usize; NOISE_CLASSES],
) -> [[f32; NOISE_CLASSES]; 3] {
    let quelle: [Option<usize>; NOISE_CLASSES] = std::array::from_fn(|k| {
        (0..NOISE_CLASSES)
            .filter(|&j| counts[j] >= MIN_CLASS_SAMPLES)
            .min_by_key(|&j| (j.abs_diff(k), j))
    });
    raw.map(|ch| quelle.map(|q| q.map_or(0.0, |j| ch[j])))
}

// ---------------------------------------------------------------------------
// Vorpass-Schluessel und Stufen-Uniforms (N5 Task 6, Rulings 4, 5, 16). Rein,
// ohne GPU-Aufruf; die Paesse selbst stehen in `denoise_pass`.

/// Format des Entrauschen-Ergebnisses `denoised` (sRGB-kodiert wie die
/// Quelle, Quellgroesse; ersetzt die Quelle an Develop-Bindung 1).
pub const DENOISE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Alles, wovon `denoised` abhaengt: Quelle (ID, Groesse), die wirksamen
/// Regler und die Stufentabelle in Zielgroesse (f32-Bits). Belichtung,
/// Detail-Regler, Masken und Geometrie gehoeren nicht dazu.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct DenoiseKey {
    source: u64,
    size: [u32; 2],
    nr: u32,
    nrc: u32,
    detail: u32,
    /// Bits von `NoiseModel::scaled(lange Kante von size)`.
    sigma: [[u32; NOISE_CLASSES]; 3],
}

/// Wirksame Regler `(nr, nrc, detail)`: unter der Stufenschwelle (`> 0.001`
/// wie im GLSL) 0; `detail` wirkt nur mit aktiver Luminanz und liegt in
/// [0, 1], nicht endlich = 0 (Review r1 GPU-7: `DevelopParams` ist
/// oeffentlich, ein Detail ueber 1,25 machte den Luma-Faktor negativ und
/// die Garrote teilte durch 0).
///
/// Review r2 GPU-2: auch `nr`/`nrc` nur endlich und in [0, 1] (Reglerbereich),
/// sonst ergab +inf mit einer Rauschklasse sigma 0 eine NaN-Schwelle.
fn wirksame_regler(a: &Adjustments) -> (f64, f64, f64) {
    let an = |v: f64| {
        if v.is_finite() && v > STAGE_THRESHOLD {
            v.min(1.0)
        } else {
            0.0
        }
    };
    let nr = an(a.noise_reduction);
    let nrc = an(a.noise_reduction_color);
    let detail = if nr > 0.0 && a.noise_reduction_detail.is_finite() {
        a.noise_reduction_detail.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (nr, nrc, detail)
}

impl DenoiseKey {
    /// `None` bei Bypass, ohne aktives Entrauschen (`denoise_active`) oder
    /// ohne Rauschmodell; dann laeuft kein Vorpass und Develop liest die
    /// Quelle.
    pub(crate) fn new(p: &DevelopParams, src: &SourceTexture) -> Option<DenoiseKey> {
        Self::for_source(p, src.id, [src.width, src.height])
    }

    /// Wie `new`, mit Quell-ID und -Groesse statt der Textur.
    pub(crate) fn for_source(p: &DevelopParams, id: u64, size: [u32; 2]) -> Option<DenoiseKey> {
        if p.bypass || !denoise_active(&p.adjustments) {
            return None;
        }
        let model = p.noise.as_ref()?;
        let (nr, nrc, detail) = wirksame_regler(&p.adjustments);
        let lange = size[0].max(size[1]);
        Some(DenoiseKey {
            source: id,
            size,
            nr: (nr as f32).to_bits(),
            nrc: (nrc as f32).to_bits(),
            detail: (detail as f32).to_bits(),
            sigma: model.scaled(lange).map(|ch| ch.map(f32::to_bits)),
        })
    }

    /// `SourceTexture::id` der Quelle (`Developer::evict_source`).
    pub(crate) fn source(&self) -> u64 {
        self.source
    }
}

impl CacheKey for DenoiseKey {
    fn size(&self) -> [u32; 2] {
        self.size
    }
}

/// Uniform einer Starlet-Stufe (160 B, `struct DenoiseLevel` in
/// `denoise.wgsl`; Offsets `sigma` 0, `gains` 128, `step` 144, `level` 148).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct DenoiseLevel {
    /// `(s_Y, s_Cb, s_Cr, 0)` je Klasse = `level_table` dieser Stufe (Ruling 5).
    pub sigma: [[f32; 4]; NOISE_CLASSES],
    /// Ruling 16: x Luma-Faktor, y Chroma-Faktor, z `k_i / g_i`, w E0.
    pub gains: [f32; 4],
    /// Schrittweite `2^(i-1)`.
    pub step: u32,
    /// Stufe i (1..5).
    pub level: u32,
    pub _pad: [u32; 2],
}

/// Stufen-Uniforms fuer ein Bild mit langer Kante `long_edge` (Ruling 16):
/// `gains.x = nr · DENOISE_LUMA_GAIN · (i <= 2 ? 1 - DENOISE_DETAIL_GAIN ·
/// detail : 1)`, `gains.y = nrc · DENOISE_CHROMA_GAIN`, `gains.z = k_i / g_i`,
/// `gains.w = DENOISE_GUIDE_E0`; Regler unter der Schwelle zaehlen als 0.
pub(crate) fn level_uniforms(
    model: &NoiseModel,
    long_edge: u32,
    a: &Adjustments,
) -> [DenoiseLevel; DENOISE_LEVELS] {
    let table = model.level_table(long_edge);
    let k = starlet_noise_factors();
    let g = starlet_guide_factors();
    let (nr, nrc, detail) = wirksame_regler(a);
    std::array::from_fn(|i| {
        let stufe = i + 1;
        let detail_faktor = if stufe <= 2 {
            1.0 - DENOISE_DETAIL_GAIN * detail
        } else {
            1.0
        };
        DenoiseLevel {
            sigma: table[i],
            gains: [
                // Nie negativ (Review r1 GPU-7): eine negative Schwelle
                // liesse `thresh` durch 0 teilen.
                (nr * DENOISE_LUMA_GAIN * detail_faktor).max(0.0) as f32,
                (nrc * DENOISE_CHROMA_GAIN).max(0.0) as f32,
                (k[i] / g[i]) as f32,
                DENOISE_GUIDE_E0 as f32,
            ],
            step: 1 << i,
            level: stufe as u32,
            _pad: [0; 2],
        }
    })
}

/// Nicht-negative Garrote (Ruling 16): `d - t²/d` fuer |d| > t, sonst 0
/// (|d| <= t faengt d = 0 ab, kein Teilen durch 0). CPU-Referenz des
/// Shaders (`thresh` in `denoise.wgsl`); nur Tests.
#[cfg(test)]
pub(crate) fn garrote(d: f32, t: f32) -> f32 {
    if d.abs() <= t { 0.0 } else { d - t * t / d }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::tonemap::{linear_to_srgb, srgb_to_linear};

    /// Review r1 GPU-7: Regler ausserhalb des Bereichs geben nie eine
    /// negative oder nicht endliche Schwelle.
    #[test]
    fn garrote_negative_schwelle_ohne_nan() {
        let model = NoiseModel {
            sigma: [[0.01; NOISE_CLASSES]; 3],
            ref_long_edge: 1000,
        };
        for detail in [5.0, 1.3, -2.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut a = Adjustments::new_image();
            a.noise_reduction = 0.8;
            a.noise_reduction_color = 0.5;
            a.noise_reduction_detail = detail;
            for l in level_uniforms(&model, 1000, &a) {
                assert!(
                    l.gains[0].is_finite() && l.gains[0] >= 0.0,
                    "{detail}: {:?}",
                    l.gains
                );
                assert!(l.gains[1].is_finite() && l.gains[1] >= 0.0);
            }
        }
        // Gueltige Werte unveraendert.
        let mut a = Adjustments::new_image();
        a.noise_reduction = 0.8;
        a.noise_reduction_detail = 0.5;
        let l = level_uniforms(&model, 1000, &a);
        assert_eq!(
            l[0].gains[0],
            (0.8 * DENOISE_LUMA_GAIN * (1.0 - DENOISE_DETAIL_GAIN * 0.5)) as f32
        );
    }

    /// Review r2 GPU-2: nicht endliche oder riesige `nr`/`nrc` geben nie
    /// eine unendliche Schwelle (mit einer Klasse sigma 0 waere sie NaN).
    #[test]
    fn garrote_nicht_endliche_regler() {
        let model = NoiseModel {
            sigma: [[0.0; NOISE_CLASSES]; 3],
            ref_long_edge: 1000,
        };
        for v in [f64::INFINITY, 1e300, f64::NAN, -1.0, f64::NEG_INFINITY, 5.0] {
            for luma in [true, false] {
                let mut a = Adjustments::new_image();
                if luma {
                    a.noise_reduction = v;
                    a.noise_reduction_color = 0.5;
                } else {
                    a.noise_reduction = 0.5;
                    a.noise_reduction_color = v;
                }
                for l in level_uniforms(&model, 1000, &a) {
                    for g in &l.gains[..2] {
                        assert!(g.is_finite() && *g >= 0.0, "{v} luma {luma}: {:?}", l.gains);
                    }
                    // Schwelle wie im Shader: gains * sigma bleibt endlich.
                    for c in &l.sigma {
                        assert!((l.gains[0] * c[0]).is_finite());
                        assert!((l.gains[1] * c[1]).is_finite());
                    }
                }
            }
            // Nur ein nicht endlicher Regler schaltet das Entrauschen nicht
            // ein.
            let mut a = Adjustments::new_image();
            a.noise_reduction = v;
            if !v.is_finite() {
                assert!(!crate::params::denoise_active(&a), "{v}");
            }
        }
        // Ueber 1 wie 1 (Reglerbereich).
        let mut a = Adjustments::new_image();
        a.noise_reduction = 5.0;
        let mut b = Adjustments::new_image();
        b.noise_reduction = 1.0;
        assert_eq!(
            level_uniforms(&model, 1000, &a),
            level_uniforms(&model, 1000, &b)
        );
    }

    const NOISE_A: f64 = 0.002;
    const NOISE_B: f64 = 1e-5;

    /// xorshift64* mit Box-Muller (wie der Spike).
    struct Zufall(u64);

    impl Zufall {
        fn new(seed: u64) -> Zufall {
            Zufall(seed.max(1))
        }
        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        /// Gleichverteilt in (0, 1].
        fn uniform(&mut self) -> f64 {
            ((self.next_u64() >> 11) as f64 + 1.0) / (1u64 << 53) as f64
        }
        fn gauss(&mut self) -> f64 {
            let u1 = self.uniform();
            let u2 = self.uniform();
            (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
        }
    }

    fn kodiere(lin: f64) -> u16 {
        (linear_to_srgb(lin.clamp(0.0, 1.0)) * 65535.0).round() as u16
    }

    /// Bild aus linearem RGB je Pixel; mit `rauschen` Poisson+Gauss
    /// `var = 0.002 x + 1e-5` je Kanal unabhaengig.
    fn bild(
        w: usize,
        h: usize,
        seed: u64,
        rauschen: bool,
        f: impl Fn(usize, usize) -> [f64; 3],
    ) -> Rgb16Image {
        let mut rng = Zufall::new(seed);
        let mut data = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                for c in f(x, y) {
                    let v = if rauschen {
                        c + (NOISE_A * c + NOISE_B).sqrt() * rng.gauss()
                    } else {
                        c
                    };
                    data.push(kodiere(v));
                }
            }
        }
        Rgb16Image {
            width: w as u32,
            height: h as u32,
            data,
        }
    }

    /// Wahres sigma (Y, Cb, Cr) bei linearer Helligkeit `l`.
    fn wahr(l: f64) -> [f64; 3] {
        let (wr, wg, wb) = (f64::from(WR), f64::from(WG), f64::from(WB));
        let v = NOISE_A * l + NOISE_B;
        [
            ((wr * wr + wg * wg + wb * wb) * v).sqrt(),
            ((wr * wr + wg * wg + (1.0 - wb) * (1.0 - wb)) * v).sqrt() / f64::from(CB_DIV),
            (((1.0 - wr) * (1.0 - wr) + wg * wg + wb * wb) * v).sqrt() / f64::from(CR_DIV),
        ]
    }

    /// Lineare Helligkeit der Klassenmitte (sRGB (k + 0,5) / 8).
    fn mitte(k: usize) -> f64 {
        srgb_to_linear((k as f64 + 0.5) / 8.0)
    }

    /// n x n, 8 waagerechte Streifen auf den Klassenmitten, mit Rauschen.
    fn klassen_streifen(n: usize, seed: u64) -> Rgb16Image {
        bild(n, n, seed, true, |_, y| [mitte(y * 8 / n); 3])
    }

    fn rel(v: f32, t: f64) -> f64 {
        f64::from(v) / t - 1.0
    }

    fn stats(img: &Rgb16Image, stride: u32) -> BlockStats {
        image_stats(img, stride)
    }

    #[test]
    fn faktoren_numerisch() {
        let k = starlet_noise_factors();
        let soll = [0.890796, 0.200664, 0.085508, 0.041217, 0.020425];
        for (i, (a, b)) in k.iter().zip(soll).enumerate() {
            assert!((a - b).abs() < 1e-6, "k_{}: {a} statt {b}", i + 1);
        }
        assert!(k.windows(2).all(|p| p[1] < p[0]), "streng fallend: {k:?}");
    }

    #[test]
    fn fuehrungsfaktoren_numerisch() {
        let g = starlet_guide_factors();
        let soll = [
            std::f64::consts::SQRT_2,
            0.386699,
            0.174619,
            0.085361,
            0.042447,
        ];
        for (i, (a, b)) in g.iter().zip(soll).enumerate() {
            assert!((a - b).abs() < 1e-6, "g_{}: {a} statt {b}", i + 1);
        }
    }

    #[test]
    fn korrektur_numerisch() {
        const N: usize = 1024;
        for stride in [1u32, 2] {
            let mut st = block_stats(N, N, stride, |r, out| {
                out.clear();
                let mut rng = Zufall::new(0x5eed_0000 + r as u64);
                for _ in 0..N {
                    out.push([rng.gauss() as f32, rng.gauss() as f32, rng.gauss() as f32]);
                }
            });
            let mut summe = 0.0f64;
            let mut m = 0usize;
            for kl in st.sigma.iter_mut() {
                for v in kl.iter_mut() {
                    if !v.is_empty() {
                        summe += f64::from(select(v).0);
                        m += 1;
                    }
                }
            }
            let corr = m as f64 / summe;
            let soll = WT_CORR[stride as usize - 1];
            eprintln!("WT_CORR Schrittweite {stride}: {corr:.5} (Konstante {soll})");
            assert!(
                (corr / soll - 1.0).abs() <= 0.01,
                "Schrittweite {stride}: {corr} statt {soll}"
            );
        }
    }

    #[test]
    fn klasse_srgb() {
        assert_eq!(class_of(0.0), 0);
        assert_eq!(class_of(1.0), 7);
        assert_eq!(class_of(f32::NAN), 0);
        assert_eq!(class_of(-0.5), 0);
        assert_eq!(class_of(2.0), 7);
        let lin = |s: f64| srgb_to_linear(s) as f32;
        assert_eq!(class_of(lin(0.124)), 0);
        assert_eq!(class_of(lin(0.126)), 1);
        assert_eq!(class_of(lin(0.874)), 6);
        assert_eq!(class_of(lin(0.876)), 7);
        for k in 0..NOISE_CLASSES {
            assert_eq!(class_of(mitte(k) as f32), k);
        }
    }

    #[test]
    fn ycbcr_rundreise() {
        let mut rng = Zufall::new(17);
        for _ in 0..10_000 {
            let c = [
                rng.uniform() as f32,
                rng.uniform() as f32,
                rng.uniform() as f32,
            ];
            let back = ycbcr_to_rgb(rgb_to_ycbcr(c));
            for i in 0..3 {
                assert!((back[i] - c[i]).abs() <= 1e-6, "{c:?} -> {back:?}");
            }
        }
        // BT.709-Definition.
        let y = rgb_to_ycbcr([1.0, 0.0, 0.0]);
        assert!((y[0] - 0.2126).abs() < 1e-7);
        assert!((y[2] - (1.0 - 0.2126) / 1.5748).abs() < 1e-7);
        let b = rgb_to_ycbcr([0.0, 0.0, 1.0]);
        assert!((b[1] - (1.0 - 0.0722) / 1.8556).abs() < 1e-7);
    }

    #[test]
    fn schaetzung_poisson_gauss() {
        for (stride, n) in [(1u32, 512usize), (2, 1024)] {
            let img = klassen_streifen(n, 4242);
            let m = estimate_noise(&img, stride);
            let st = stats(&img, stride);
            for k in 0..NOISE_CLASSES {
                assert!(
                    st.counts[k] >= MIN_CLASS_SAMPLES,
                    "Schrittweite {stride} Klasse {k}: nur {} Proben",
                    st.counts[k]
                );
                let t = wahr(mitte(k));
                for ch in 0..3 {
                    let e = rel(m.sigma[ch][k], t[ch]);
                    eprintln!(
                        "Schrittweite {stride} Klasse {k} Kanal {ch}: {:.5} wahr {:.5} ({:+.1} %)",
                        m.sigma[ch][k],
                        t[ch],
                        e * 100.0
                    );
                    assert!(
                        e.abs() <= 0.15,
                        "Schrittweite {stride} Klasse {k} Kanal {ch}"
                    );
                }
            }
        }
    }

    #[test]
    fn streifen_nicht_als_rauschen() {
        let img = bild(256, 256, 71, true, |x, _| {
            let s = 0.4 + 0.05 * (2.0 * std::f64::consts::PI * x as f64 / 4.0).sin();
            [s; 3]
        });
        let m = estimate_noise(&img, 1);
        let k = class_of(0.4);
        assert_eq!(k, 5);
        let t = wahr(0.4)[0];
        let e = rel(m.sigma[0][k], t);
        eprintln!(
            "Streifen: sigma_Y {:.5} wahr {t:.5} ({:+.1} %)",
            m.sigma[0][k],
            e * 100.0
        );
        assert!(e.abs() <= 0.15);
    }

    #[test]
    fn rauschhuelle_kappt() {
        let (l2, l5) = (mitte(2), mitte(5));
        let img = bild(256, 256, 99, true, |x, y| {
            if x < 128 {
                [l2; 3]
            } else {
                let s = if ((x / 2) + (y / 2)) % 2 == 0 {
                    0.08
                } else {
                    -0.08
                };
                [l5 + s; 3]
            }
        });
        let m = estimate_noise(&img, 1);
        let mut st = stats(&img, 1);
        assert!(st.counts[2] >= MIN_CLASS_SAMPLES && st.counts[5] >= MIN_CLASS_SAMPLES);
        let (raw, x) = raw_from_blocks(&mut st, WT_CORR[0] as f32);
        let cap = m.sigma[0][2] * (x[0][5] / x[0][2]).sqrt();
        eprintln!(
            "Huelle: Klasse 5 roh {:.5}, gekappt {:.5}, Kappe {cap:.5}, Klasse 2 {:.5}",
            raw[0][5], m.sigma[0][5], m.sigma[0][2]
        );
        assert!(m.sigma[0][2] > 0.0);
        assert!(m.sigma[0][5] <= cap * (1.0 + 1e-6));
        assert!(
            raw[0][5] > 2.0 * cap,
            "ohne Huelle laege Klasse 5 weit darueber"
        );
    }

    #[test]
    fn schaetzung_flache_bilder() {
        for farbe in [[0.0; 3], [1.0; 3], [0.6, 0.05, 0.05]] {
            let img = bild(64, 64, 1, false, |_, _| farbe);
            let m = estimate_noise(&img, 1);
            for ch in m.sigma {
                for v in ch {
                    assert!(v == 0.0, "{farbe:?}: {m:?}");
                }
            }
        }
        for (w, h) in [(1usize, 1usize), (3, 2), (4, 100)] {
            let img = bild(w, h, 5, true, |_, _| [0.3; 3]);
            for stride in [1, 2] {
                let m = estimate_noise(&img, stride);
                assert_eq!(m.sigma, [[0.0; NOISE_CLASSES]; 3], "{w}x{h}");
                assert_eq!(m.ref_long_edge, w.max(h) as u32);
            }
        }
    }

    #[test]
    fn leere_klasse_nimmt_nachbarn() {
        let (l2, l6) = (mitte(2), mitte(6));
        let img = bild(
            256,
            256,
            7,
            true,
            |x, _| if x < 128 { [l2; 3] } else { [l6; 3] },
        );
        let st = stats(&img, 1);
        assert!(st.counts[2] >= MIN_CLASS_SAMPLES && st.counts[6] >= MIN_CLASS_SAMPLES);
        for k in [0, 1, 3, 4, 5, 7] {
            assert!(
                st.counts[k] < MIN_CLASS_SAMPLES,
                "Klasse {k}: {}",
                st.counts[k]
            );
        }
        let m = estimate_noise(&img, 1);
        for (ch, row) in m.sigma.iter().enumerate() {
            assert!(row[2] > 0.0 && row[6] > 0.0);
            assert_ne!(row[2], row[6]);
            for k in [0, 1, 3, 4] {
                assert_eq!(row[k], row[2], "Kanal {ch} Klasse {k}");
            }
            for k in [5, 7] {
                assert_eq!(row[k], row[6], "Kanal {ch} Klasse {k}");
            }
        }
    }

    #[test]
    fn zu_wenig_proben_nimmt_nachbarn() {
        // 22 Blockzeilen; die Blockzeilen 20 und 21 (Pixelzeilen 162..178)
        // liegen in Klasse 6: 16 Probenzeilen x 252 = 4032 Proben.
        let (l2, l6) = (mitte(2), mitte(6));
        let img = bild(
            256,
            180,
            11,
            true,
            |_, y| if y >= 162 { [l6; 3] } else { [l2; 3] },
        );
        let st = stats(&img, 1);
        assert_eq!(st.counts[6], 4032);
        assert!(st.counts[2] >= MIN_CLASS_SAMPLES);
        let m = estimate_noise(&img, 1);
        for (ch, row) in m.sigma.iter().enumerate() {
            assert!(row[2] > 0.0);
            assert_eq!(row[6], row[2], "Kanal {ch}");
        }
    }

    #[test]
    fn schrittweite_2_wie_1() {
        let img = klassen_streifen(1024, 4243);
        let a = estimate_noise(&img, 1);
        let b = estimate_noise(&img, 2);
        for k in 0..NOISE_CLASSES {
            for ch in 0..3 {
                let e = f64::from(b.sigma[ch][k]) / f64::from(a.sigma[ch][k]) - 1.0;
                eprintln!("Klasse {k} Kanal {ch}: s2/s1 {:+.2} %", e * 100.0);
                assert!(e.abs() <= 0.05, "Klasse {k} Kanal {ch}");
            }
        }
    }

    #[test]
    fn deterministisch() {
        let img = klassen_streifen(512, 1);
        for stride in [1, 2] {
            let a = estimate_noise(&img, stride);
            let b = estimate_noise(&img, stride);
            for ch in 0..3 {
                for k in 0..NOISE_CLASSES {
                    assert_eq!(a.sigma[ch][k].to_bits(), b.sigma[ch][k].to_bits());
                }
            }
            assert_eq!(a.ref_long_edge, b.ref_long_edge);
        }
    }

    fn modell() -> NoiseModel {
        let mut sigma = [[0.0f32; NOISE_CLASSES]; 3];
        for (ch, row) in sigma.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v = 0.001 * (k as f32 + 1.0) * (ch as f32 + 1.0);
            }
        }
        NoiseModel {
            sigma,
            ref_long_edge: 6048,
        }
    }

    #[test]
    fn umrechnung() {
        let m = modell();
        let s = m.scaled(2560);
        for ch in 0..3 {
            for k in 0..NOISE_CLASSES {
                let soll = f64::from(m.sigma[ch][k]) * 2560.0 / 6048.0;
                assert!((f64::from(s[ch][k]) - soll).abs() <= 1e-6);
            }
        }
        assert_eq!(m.scaled(6048), m.sigma);
    }

    #[test]
    fn stufentabelle() {
        let m = modell();
        let k = starlet_noise_factors();
        for e in [6048u32, 2560, 960] {
            let s = m.scaled(e);
            let t = m.level_table(e);
            for (i, ki) in k.iter().enumerate() {
                for kl in 0..NOISE_CLASSES {
                    let soll = [
                        s[0][kl] * *ki as f32,
                        s[1][kl] * *ki as f32,
                        s[2][kl] * *ki as f32,
                        0.0,
                    ];
                    assert_eq!(t[i][kl], soll, "Stufe {i} Klasse {kl}");
                }
            }
        }
    }

    #[test]
    fn ref_kante_unabhaengig_von_schrittweite() {
        let img = bild(300, 120, 3, true, |_, _| [0.2; 3]);
        assert_eq!(estimate_noise(&img, 2).ref_long_edge, 300);
        assert_eq!(estimate_noise(&img, 1).ref_long_edge, 300);
        let hoch = bild(40, 90, 3, true, |_, _| [0.2; 3]);
        assert_eq!(estimate_noise(&hoch, 2).ref_long_edge, 90);
    }

    #[test]
    #[should_panic(expected = "Schrittweite")]
    fn schrittweite_nur_1_oder_2() {
        let img = bild(16, 16, 3, false, |_, _| [0.2; 3]);
        let _ = estimate_noise(&img, 3);
    }

    /// Z6III voll bzw. als Proxy 2560; p95 (naechster Rang) ueber 5 Laeufe.
    fn zeit(proxy: bool) {
        use lumen_raw::{DecodeMode, box_downscale, decode, testutil};
        let Some(path) = testutil::fixture("Nikon_Z6III_lossless.NEF") else {
            assert!(!testutil::require_fixtures(), "Z6III fehlt");
            return;
        };
        let (full, _) = decode(&path, DecodeMode::Full).expect("decode");
        let img = if proxy {
            box_downscale(&full, 2560)
        } else {
            full
        };
        let _ = estimate_noise(&img, 2);
        let mut ms: Vec<f64> = (0..5)
            .map(|_| {
                let t = std::time::Instant::now();
                let m = estimate_noise(&img, 2);
                std::hint::black_box(m);
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        eprintln!(
            "estimate_noise {}x{} Schrittweite 2: p95 {:.1} ms, Laeufe {ms:.1?}",
            img.width, img.height, ms[4]
        );
    }

    #[test]
    #[ignore = "Zeitmessung, von Hand auf testbox"]
    fn zeit_voller_decode() {
        zeit(false);
    }

    #[test]
    #[ignore = "Zeitmessung, von Hand auf testbox"]
    fn zeit_proxy() {
        zeit(true);
    }

    // ---- Task 6: Schluessel, Stufen-Uniforms, Garrote ----

    const QUELLE: u64 = 7;
    const GROESSE: [u32; 2] = [512, 341];

    fn entrauschen(f: impl FnOnce(&mut Adjustments)) -> DevelopParams {
        let mut a = Adjustments::new_image();
        a.noise_reduction = 0.5;
        f(&mut a);
        DevelopParams::from_adjustments(&a).with_noise(Some(modell()))
    }

    #[test]
    fn stufen_uniforms() {
        let mut a = Adjustments::new_image();
        a.noise_reduction = 0.6;
        a.noise_reduction_color = 0.8;
        a.noise_reduction_detail = 0.5;
        let m = modell();
        let kante = 2560;
        let u = level_uniforms(&m, kante, &a);
        let tabelle = m.level_table(kante);
        let k = starlet_noise_factors();
        let g = starlet_guide_factors();
        let nah = |x: f32, soll: f64| (f64::from(x) - soll).abs() <= 1e-6;
        for (i, l) in u.iter().enumerate() {
            let luma = if i < 2 {
                0.6 * 3.0 * (1.0 - 0.8 * 0.5)
            } else {
                1.8
            };
            assert!(nah(l.gains[0], luma), "Stufe {} Luma {}", i + 1, l.gains[0]);
            assert!(
                nah(l.gains[1], 2.4),
                "Stufe {} Chroma {}",
                i + 1,
                l.gains[1]
            );
            assert!(nah(l.gains[2], k[i] / g[i]), "Stufe {} k/g", i + 1);
            assert!(nah(l.gains[3], 3.0), "Stufe {} E0", i + 1);
            assert_eq!(l.step, [1, 2, 4, 8, 16][i]);
            assert_eq!(l.level, i as u32 + 1);
            assert_eq!(l.sigma, tabelle[i]);
            assert_eq!(l._pad, [0, 0]);
        }
        assert!(nah(u[0].gains[0], 1.08));
        // Regler unter der Schwelle zaehlen als 0 (wie das GLSL, > 0.001).
        a.noise_reduction = 0.001;
        a.noise_reduction_color = 0.0005;
        let aus = level_uniforms(&m, kante, &a);
        assert!(aus.iter().all(|l| l.gains[0] == 0.0 && l.gains[1] == 0.0));
    }

    #[test]
    fn garrote_wie_formel() {
        assert_eq!(garrote(0.0, 0.0), 0.0);
        assert_eq!(garrote(0.0, 0.1), 0.0);
        assert_eq!(garrote(0.05, 0.1), 0.0);
        assert_eq!(garrote(-0.1, 0.1), 0.0, "|d| = t");
        assert_eq!(garrote(0.3, 0.0), 0.3, "t = 0 laesst d");
        assert_eq!(garrote(-0.3, 0.0), -0.3);
        let d = 0.3f32;
        let t = 0.1f32;
        assert!((garrote(d, t) - (d - t * t / d)).abs() <= 1e-7);
        assert!((garrote(-d, t) + (d - t * t / d)).abs() <= 1e-7, "ungerade");
        for i in -100..=100 {
            let d = i as f32 * 0.003;
            for t in [0.0f32, 0.01, 0.1] {
                let v = garrote(d, t);
                assert!(v.is_finite());
                assert!(v.abs() <= d.abs(), "schrumpft nur");
                assert!(
                    v == 0.0 || v.signum() == d.signum(),
                    "nicht negativ skaliert"
                );
            }
        }
    }

    #[test]
    fn schluessel_none() {
        let p = entrauschen(|_| {});
        assert!(DenoiseKey::for_source(&p, QUELLE, GROESSE).is_some());
        assert_eq!(
            DenoiseKey::for_source(&p.clone().with_bypass(true), QUELLE, GROESSE),
            None,
            "Bypass"
        );
        assert_eq!(
            DenoiseKey::for_source(
                &entrauschen(|a| {
                    a.noise_reduction = 0.0;
                    a.noise_reduction_color = 0.0;
                    a.noise_reduction_detail = 1.0;
                }),
                QUELLE,
                GROESSE
            ),
            None,
            "nr = nrc = 0"
        );
        assert_eq!(
            DenoiseKey::for_source(&p.clone().with_noise(None), QUELLE, GROESSE),
            None,
            "ohne Modell"
        );
        assert!(
            DenoiseKey::for_source(
                &entrauschen(|a| {
                    a.noise_reduction = 0.0;
                    a.noise_reduction_color = 0.0011;
                }),
                QUELLE,
                GROESSE
            )
            .is_some(),
            "nur Farbe"
        );
    }

    #[test]
    fn schluessel_ignoriert_andere_regler() {
        use crate::params::Geometry;
        use lumen_core::lens::LensCorrection;
        use lumen_core::transform::CropRect;
        let basis = DenoiseKey::for_source(&entrauschen(|_| {}), QUELLE, GROESSE);
        assert!(basis.is_some());
        let mut p = entrauschen(|a| {
            a.exposure = 1.3;
            a.contrast = 0.4;
            a.sharpness = 0.9;
            a.local_contrast = -0.5;
            a.highlight_recovery = 0.7;
        });
        p = crate::frame_sets::frame_edit(p);
        assert!(!p.masks.is_empty(), "frame_edit hat Masken");
        p = p.with_geometry(Geometry {
            crop: CropRect {
                x0: 0.1,
                y0: 0.2,
                x1: 0.8,
                y1: 0.9,
            },
            straighten_angle: 0.2,
            lens: LensCorrection {
                distortion: 0.3,
                vignette: -0.2,
                tca_r: 0.4,
                tca_b: -0.4,
            },
        });
        assert_eq!(DenoiseKey::for_source(&p, QUELLE, GROESSE), basis);
    }

    #[test]
    fn schluessel_aendert_sich() {
        let schluessel = |p: &DevelopParams, id: u64, size: [u32; 2]| {
            DenoiseKey::for_source(p, id, size).expect("Schluessel")
        };
        let basis = schluessel(&entrauschen(|_| {}), QUELLE, GROESSE);
        let mut anderes_modell = modell();
        anderes_modell.sigma[1][3] *= 1.5;
        let varianten = [
            schluessel(&entrauschen(|a| a.noise_reduction = 0.6), QUELLE, GROESSE),
            schluessel(
                &entrauschen(|a| a.noise_reduction_color = 0.3),
                QUELLE,
                GROESSE,
            ),
            schluessel(
                &entrauschen(|a| a.noise_reduction_detail = 0.9),
                QUELLE,
                GROESSE,
            ),
            schluessel(
                &entrauschen(|_| {}).with_noise(Some(anderes_modell)),
                QUELLE,
                GROESSE,
            ),
            schluessel(&entrauschen(|_| {}), QUELLE + 1, GROESSE),
            schluessel(&entrauschen(|_| {}), QUELLE, [256, 170]),
        ];
        for (i, v) in varianten.iter().enumerate() {
            assert_ne!(*v, basis, "Variante {i}");
        }
        assert_eq!(basis.size(), GROESSE);
    }

    #[test]
    fn denoise_uniform_layout_wie_wgsl() {
        let src = crate::shader::denoise_wgsl();
        let module = naga::front::wgsl::parse_str(&src)
            .unwrap_or_else(|e| panic!("WGSL nicht lesbar:\n{}", e.emit_to_string(&src)));
        let globals: Vec<_> = module
            .global_variables
            .iter()
            .filter(|(_, g)| g.space == naga::AddressSpace::Uniform)
            .collect();
        assert_eq!(globals.len(), 1, "genau ein Stufen-Uniform erwartet");
        let ty = &module.types[globals[0].1.ty];
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("Uniform ist kein Struct: {:?}", ty.inner);
        };
        let wgsl: Vec<(String, usize)> = members
            .iter()
            .map(|m| (m.name.clone().unwrap_or_default(), m.offset as usize))
            .collect();
        let rust = vec![
            (
                "sigma".to_owned(),
                std::mem::offset_of!(DenoiseLevel, sigma),
            ),
            (
                "gains".to_owned(),
                std::mem::offset_of!(DenoiseLevel, gains),
            ),
            ("step".to_owned(), std::mem::offset_of!(DenoiseLevel, step)),
            (
                "level".to_owned(),
                std::mem::offset_of!(DenoiseLevel, level),
            ),
            ("_pad".to_owned(), std::mem::offset_of!(DenoiseLevel, _pad)),
        ];
        assert_eq!(wgsl, rust);
        assert_eq!(*span as usize, std::mem::size_of::<DenoiseLevel>());
        assert_eq!(std::mem::size_of::<DenoiseLevel>(), 160);
        assert_eq!(std::mem::offset_of!(DenoiseLevel, gains), 128);
        assert_eq!(std::mem::offset_of!(DenoiseLevel, step), 144);
        assert_eq!(std::mem::offset_of!(DenoiseLevel, level), 148);
    }
}
