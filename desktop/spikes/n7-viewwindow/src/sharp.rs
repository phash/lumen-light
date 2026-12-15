#![allow(dead_code)]

//! Prototyp der Schaerfemessung (N7 Spec „Schaerfe-Overlay“, Plan Task 7a),
//! Wegwerf: Sobel-Gradientenbetrag auf linearem Y (BT.709) in voller
//! Aufloesung, Schwelle je Helligkeitsklasse aus dem vollen Rauschmodell
//! (`estimate_noise(full, 2)`), Kanten-Maske per Max-Pooling auf die
//! Proxy-Quellgroesse, Heatmap aus 64er-Bloecken (90. Perzentil von
//! Gradient/T der Pixel ueber T).
//!
//! Abweichungen vom spaeteren Task 7a, nur fuer die Kalibrierung: die
//! Kalibrierwerte stecken in `Calib` (per Umgebung ueberschreibbar), nicht
//! in Konstanten.

use std::sync::OnceLock;

use lumen_gpu::{NOISE_CLASSES, NoiseModel};
use lumen_raw::Rgb16Image;

/// Standardabweichung des Sobel-Betrags `sqrt(gx^2 + gy^2)` bei weissem
/// Rauschen sigma = 1. gx und gy (Gewichte 1-2-1 / -1-2-1) haben je Varianz
/// 2 · (1 + 4 + 1) = 12 und sind unkorreliert (Kovarianz = Summe der
/// Gewichtsprodukte an den vier Ecken = 1 - 1 - 1 + 1 = 0); bei
/// Normalverteilung ist der Betrag Rayleigh-verteilt mit Skala sqrt(12),
/// Standardabweichung sqrt(12 · (4 - pi) / 2) = sqrt(6 · (4 - pi)).
pub fn sobel_noise_gain() -> f32 {
    (6.0 * (4.0 - std::f64::consts::PI)).sqrt() as f32
}

/// Mittelwert des Sobel-Betrags bei sigma = 1 (Rayleigh: sqrt(12 · pi / 2)).
pub fn sobel_noise_mean() -> f32 {
    (12.0 * std::f64::consts::PI / 2.0).sqrt() as f32
}

/// Kalibrierwerte (Spec: Task 1 legt sie fest).
#[derive(Debug, Clone, Copy)]
pub struct Calib {
    pub k_edge: f32,
    /// Untergrenze in 8-bit-Stufen sRGB (1,0 = eine Stufe 1/255), je Klasse
    /// an der Klassenmitte linearisiert.
    pub sigma_floor: f32,
    pub min_edge_fraction: f32,
    pub heat_lo: f32,
    pub heat_hi: f32,
}

impl Calib {
    /// Endwerte aus Task 1 (K 7, Boden 1, 2 %, Heat 3,1..5), ueberschreibbar per `N7_K_EDGE`,
    /// `N7_SIGMA_FLOOR`, `N7_MIN_EDGE_FRACTION`, `N7_HEAT_LO`, `N7_HEAT_HI`.
    pub fn from_env() -> Calib {
        let f = |k: &str, d: f32| {
            std::env::var(k)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(d)
        };
        Calib {
            k_edge: f("N7_K_EDGE", 7.0),
            sigma_floor: f("N7_SIGMA_FLOOR", 1.0),
            min_edge_fraction: f("N7_MIN_EDGE_FRACTION", 0.02),
            heat_lo: f("N7_HEAT_LO", 3.1),
            heat_hi: f("N7_HEAT_HI", 5.0),
        }
    }
}

pub const HEAT_BLOCK_PX: u32 = 64;
pub const HEAT_NO_STRUCTURE: f32 = -1.0;

fn srgb_to_linear(c: f64) -> f64 {
    if c >= 0.04045 {
        ((c + 0.055) / 1.055).powf(2.4)
    } else {
        c / 12.92
    }
}

/// unorm16 sRGB -> linear.
fn lin_lut() -> &'static [f32] {
    static LUT: OnceLock<Vec<f32>> = OnceLock::new();
    LUT.get_or_init(|| {
        (0..=u16::MAX)
            .map(|v| srgb_to_linear(f64::from(v) / 65535.0) as f32)
            .collect()
    })
}

/// Lineare Klassengrenzen: Klasse k <=> Y in [b[k-1], b[k]) mit
/// b[k] = lin((k + 1) / 8) (wie `class_of`, ohne `powf` je Pixel).
fn class_bounds() -> [f32; NOISE_CLASSES - 1] {
    std::array::from_fn(|k| srgb_to_linear((k as f64 + 1.0) / NOISE_CLASSES as f64) as f32)
}

#[inline]
fn class_fast(y: f32, b: &[f32; NOISE_CLASSES - 1]) -> usize {
    let mut k = 0;
    while k < b.len() && y >= b[k] {
        k += 1;
    }
    k
}

/// Untergrenze je Klasse: `steps` 8-bit-Stufen sRGB an der Klassenmitte
/// linearisiert (Ableitung der sRGB-Kurve mal steps / 255).
pub fn floor_per_class(steps: f32) -> [f32; NOISE_CLASSES] {
    std::array::from_fn(|k| {
        let mid = (k as f64 + 0.5) / NOISE_CLASSES as f64;
        let h = 1e-4;
        let d = (srgb_to_linear(mid + h) - srgb_to_linear(mid - h)) / (2.0 * h);
        (d * f64::from(steps) / 255.0) as f32
    })
}

/// Schwelle je Klasse (lineares Y, Sobel-Einheit).
#[derive(Debug, Clone, Copy)]
pub struct Thresholds {
    pub t: [f32; NOISE_CLASSES],
    pub sigma_eff: [f32; NOISE_CLASSES],
    pub floor_used: [bool; NOISE_CLASSES],
}

impl Thresholds {
    pub fn from_noise(noise: &NoiseModel, long_edge: u32, c: &Calib) -> Thresholds {
        let s = noise.scaled(long_edge)[0];
        let fl = floor_per_class(c.sigma_floor);
        let gain = sobel_noise_gain();
        let mut t = [0f32; NOISE_CLASSES];
        let mut se = [0f32; NOISE_CLASSES];
        let mut used = [false; NOISE_CLASSES];
        for k in 0..NOISE_CLASSES {
            se[k] = s[k].max(fl[k]);
            used[k] = fl[k] > s[k];
            t[k] = c.k_edge * se[k] * gain;
        }
        Thresholds {
            t,
            sigma_eff: se,
            floor_used: used,
        }
    }
}

/// Ergebnis von `measure`.
pub struct SharpnessMap {
    pub edges: Vec<u8>,
    pub edges_size: [u32; 2],
    pub heat: Vec<f32>,
    pub heat_grid: [u32; 2],
    pub src_size: [u32; 2],
    pub thresholds: Thresholds,
    /// Pixel mit Gradient > T (volle Aufloesung).
    pub px_over: u64,
    /// Anteil der Kantenpixel (>= `EDGE_MIN`, gepoolt, ohne Rand).
    pub edges_fraction: f64,
    /// Je Heatmap-Block: Anteil Pixel ueber T.
    pub block_fraction: Vec<f32>,
}

/// Groesse der gepoolten Maske: lange Kante `long`, Seitenverhaeltnis wie
/// die Quelle (gerundet, mindestens 1).
pub fn pooled_size(w: u32, h: u32, long: u32) -> [u32; 2] {
    if w.max(h) <= long {
        return [w, h];
    }
    if w >= h {
        let hh = ((f64::from(h) * f64::from(long) / f64::from(w)).round() as u32).max(1);
        [long, hh]
    } else {
        let ww = ((f64::from(w) * f64::from(long) / f64::from(h)).round() as u32).max(1);
        [ww, long]
    }
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(std::num::NonZero::get)
        .unwrap_or(4)
}

/// Lineares Y der Zeile `y` (an der Quelle geklemmt) nach `out`.
#[inline]
fn y_row(img: &Rgb16Image, y: i64, out: &mut [f32]) {
    let lut = lin_lut();
    let yy = y.clamp(0, i64::from(img.height) - 1) as usize;
    let w = img.width as usize;
    let row = &img.data[yy * w * 3..(yy + 1) * w * 3];
    for (o, px) in out.iter_mut().zip(row.as_chunks::<3>().0) {
        *o = 0.2126 * lut[usize::from(px[0])]
            + 0.7152 * lut[usize::from(px[1])]
            + 0.0722 * lut[usize::from(px[2])];
    }
}

/// Verhaeltnis Gradient/T am Pixel x der Mittelzeile (Zeilen a, b, c =
/// y-1, y, y+1, Spalten an der Quelle geklemmt); 0, wenn <= 1 (unter T).
#[inline]
fn ratio_at(
    a: &[f32],
    b: &[f32],
    c: &[f32],
    x: usize,
    w: usize,
    t2: &[f32; NOISE_CLASSES],
    tinv: &[f32; NOISE_CLASSES],
    bounds: &[f32; NOISE_CLASSES - 1],
) -> f32 {
    let l = x.saturating_sub(1);
    let r = (x + 1).min(w - 1);
    let gx = (a[r] + 2.0 * b[r] + c[r]) - (a[l] + 2.0 * b[l] + c[l]);
    let gy = (c[l] + 2.0 * c[x] + c[r]) - (a[l] + 2.0 * a[x] + a[r]);
    let g2 = gx * gx + gy * gy;
    // Klasse aus dem 3x3-Mittel (robuster an Kanten als der Mittelpixel).
    let m = (a[l] + a[x] + a[r] + b[l] + b[x] + b[r] + c[l] + c[x] + c[r]) * (1.0 / 9.0);
    let k = class_fast(m, bounds);
    if g2 <= t2[k] {
        return 0.0;
    }
    g2.sqrt() * tinv[k]
}

/// Maskenformat R8 (Entscheidung Manuel 2026-12-15, Rand auf der CPU):
/// 0 = nichts, `EDGE_RAND` (1) = dunkler 1-px-Rand neben einer Kante,
/// `EDGE_MIN`..=255 = Kante, Staerke `(v - EDGE_MIN) / (255 - EDGE_MIN)`
/// = `min(1, Gradient/T - 1)`. Der Overlay-Pass liest einen Texel.
pub const EDGE_RAND: u8 = 1;
pub const EDGE_MIN: u8 = 2;

/// Kantenwert fuer Staerke `s` in [0, 1].
#[inline]
pub fn edge_code(s: f32) -> u8 {
    EDGE_MIN + (s.clamp(0.0, 1.0) * f32::from(255 - EDGE_MIN)).round() as u8
}

#[inline]
fn mask_value(r: f32) -> u8 {
    if r <= 1.0 { 0 } else { edge_code(r - 1.0) }
}

/// Setzt `EDGE_RAND` auf jedes Nullpixel mit einer Kante (>= `EDGE_MIN`)
/// in der 4er-Nachbarschaft (am Rand der Maske geklemmt). Zeilenbaender
/// parallel, liest eine Kopie.
pub fn add_rand(mask: &mut [u8], w: usize, h: usize) {
    if w == 0 || h == 0 {
        return;
    }
    let src = mask.to_vec();
    let n = threads().min(h).max(1);
    let per = h.div_ceil(n);
    let src = &src;
    std::thread::scope(|s| {
        for (i, chunk) in mask.chunks_mut(per * w).enumerate() {
            s.spawn(move || {
                let y0 = i * per;
                for (j, row) in chunk.chunks_mut(w).enumerate() {
                    let y = y0 + j;
                    let up = &src[y.saturating_sub(1) * w..][..w];
                    let mid = &src[y * w..][..w];
                    let dn = &src[(y + 1).min(h - 1) * w..][..w];
                    for (x, o) in row.iter_mut().enumerate() {
                        if *o != 0 {
                            continue;
                        }
                        let l = mid[x.saturating_sub(1)];
                        let r = mid[(x + 1).min(w - 1)];
                        if up[x].max(dn[x]).max(l).max(r) >= EDGE_MIN {
                            *o = EDGE_RAND;
                        }
                    }
                }
            });
        }
    });
}

struct Band {
    /// Erste Ausgabezeile der gepoolten Maske in `edges`.
    oy0: usize,
    edges: Vec<u8>,
    heat: Vec<f32>,
    frac: Vec<f32>,
    px_over: u64,
}

/// Messung auf dem vollen Bild (Prototyp `lumen_gpu::sharpness::measure`).
pub fn measure(
    img: &Rgb16Image,
    noise: &NoiseModel,
    edges_long_edge: u32,
    c: &Calib,
) -> SharpnessMap {
    let th = Thresholds::from_noise(noise, img.width.max(img.height), c);
    measure_with(img, &th, edges_long_edge, c)
}

/// Wie `measure`, Schwellen vorgegeben.
pub fn measure_with(
    img: &Rgb16Image,
    th: &Thresholds,
    edges_long_edge: u32,
    c: &Calib,
) -> SharpnessMap {
    let (w, h) = (img.width as usize, img.height as usize);
    let [ew, eh] = pooled_size(img.width, img.height, edges_long_edge);
    let (ew, eh) = (ew as usize, eh as usize);
    let ox: Vec<u32> = (0..w).map(|x| (x * ew / w) as u32).collect();
    let bp = HEAT_BLOCK_PX as usize;
    let gw = w.div_ceil(bp);
    let gh = h.div_ceil(bp);
    let t2: [f32; NOISE_CLASSES] = th.t.map(|t| t * t);
    let tinv: [f32; NOISE_CLASSES] = th.t.map(|t| if t > 0.0 { 1.0 / t } else { f32::MAX });
    let bounds = class_bounds();
    let n = threads().min(gh).max(1);
    let per = gh.div_ceil(n);
    let min_frac = c.min_edge_fraction;
    let bands: Vec<Band> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..n)
            .map(|i| {
                let (ox, t2, tinv, bounds) = (&ox, &t2, &tinv, &bounds);
                s.spawn(move || {
                    let by0 = i * per;
                    let by1 = ((i + 1) * per).min(gh);
                    let y0 = by0 * bp;
                    let y1 = (by1 * bp).min(h);
                    if y0 >= y1 {
                        return Band {
                            oy0: 0,
                            edges: Vec::new(),
                            heat: Vec::new(),
                            frac: Vec::new(),
                            px_over: 0,
                        };
                    }
                    let oy0 = y0 * eh / h;
                    let oy1 = (y1 - 1) * eh / h;
                    let mut edges = vec![0u8; (oy1 - oy0 + 1) * ew];
                    let mut heat = Vec::with_capacity((by1 - by0) * gw);
                    let mut frac = Vec::with_capacity((by1 - by0) * gw);
                    let mut px_over = 0u64;
                    let mut rows = [vec![0f32; w], vec![0f32; w], vec![0f32; w]];
                    let mut blocks: Vec<Vec<f32>> = vec![Vec::new(); gw];
                    y_row(img, y0 as i64 - 1, &mut rows[0]);
                    y_row(img, y0 as i64, &mut rows[1]);
                    for y in y0..y1 {
                        y_row(img, y as i64 + 1, &mut rows[2]);
                        let oy = y * eh / h - oy0;
                        let erow = &mut edges[oy * ew..(oy + 1) * ew];
                        {
                            let (a, b, cc) = (&rows[0], &rows[1], &rows[2]);
                            for x in 0..w {
                                let r = ratio_at(a, b, cc, x, w, t2, tinv, bounds);
                                if r > 0.0 {
                                    px_over += 1;
                                    let v = mask_value(r);
                                    let e = &mut erow[ox[x] as usize];
                                    *e = (*e).max(v);
                                    blocks[x / bp].push(r);
                                }
                            }
                        }
                        rows.rotate_left(1);
                        if (y + 1) % bp == 0 || y + 1 == y1 {
                            let bh = (y - (y / bp) * bp + 1) as f32;
                            for (bx, v) in blocks.iter_mut().enumerate() {
                                let bw = (bp.min(w - bx * bp)) as f32;
                                let f = v.len() as f32 / (bw * bh);
                                frac.push(f);
                                if v.is_empty() || f < min_frac {
                                    heat.push(HEAT_NO_STRUCTURE);
                                } else {
                                    let k = ((v.len() as f64 * 0.9).ceil() as usize)
                                        .clamp(1, v.len())
                                        - 1;
                                    let (_, p, _) = v.select_nth_unstable_by(k, f32::total_cmp);
                                    heat.push(*p);
                                }
                                v.clear();
                            }
                        }
                    }
                    Band {
                        oy0,
                        edges,
                        heat,
                        frac,
                        px_over,
                    }
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().expect("Thread")).collect()
    });
    let mut edges = vec![0u8; ew * eh];
    let mut heat = Vec::with_capacity(gw * gh);
    let mut frac = Vec::with_capacity(gw * gh);
    let mut px_over = 0;
    for b in bands {
        for (i, v) in b.edges.iter().enumerate() {
            let e = &mut edges[b.oy0 * ew + i];
            *e = (*e).max(*v);
        }
        heat.extend(b.heat);
        frac.extend(b.frac);
        px_over += b.px_over;
    }
    add_rand(&mut edges, ew, eh);
    let nz = edges.iter().filter(|v| **v >= EDGE_MIN).count();
    SharpnessMap {
        edges_fraction: nz as f64 / edges.len() as f64,
        edges,
        edges_size: [ew as u32, eh as u32],
        heat,
        heat_grid: [gw as u32, gh as u32],
        src_size: [img.width, img.height],
        thresholds: *th,
        px_over,
        block_fraction: frac,
    }
}

/// Kachel-Maske (Prototyp `measure_tile`): R8 in Fenstergroesse (Format wie
/// `edges`, mit Rand), Sobel mit 1 Pixel Rand aus `img`, an der Quelle
/// geklemmt. Der Rand (`EDGE_RAND`) wird auf dem um 1 Pixel erweiterten
/// Fenster (an der Quelle geklemmt) bestimmt und dann zugeschnitten: so ist
/// die Kachelmaske bitgleich zum Ausschnitt der ungepoolten Vollmaske, auch
/// wenn die Kante, die den Rand ausloest, knapp ausserhalb liegt.
pub fn measure_tile(img: &Rgb16Image, window: [u32; 4], th: &Thresholds) -> Vec<u8> {
    let [wx, wy, ww, wh] = window;
    let x0 = wx.saturating_sub(1);
    let y0 = wy.saturating_sub(1);
    let x1 = (wx + ww + 1).min(img.width);
    let y1 = (wy + wh + 1).min(img.height);
    let (ew, eh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut ext = tile_kanten(img, [x0, y0, x1 - x0, y1 - y0], th);
    add_rand(&mut ext, ew, eh);
    let (dx, dy) = ((wx - x0) as usize, (wy - y0) as usize);
    let mut out = Vec::with_capacity(ww as usize * wh as usize);
    for r in 0..wh as usize {
        let a = (dy + r) * ew + dx;
        out.extend_from_slice(&ext[a..a + ww as usize]);
    }
    out
}

/// Kantenwerte ohne Rand im Fenster `window`.
fn tile_kanten(img: &Rgb16Image, window: [u32; 4], th: &Thresholds) -> Vec<u8> {
    let [wx, wy, ww, wh] = window.map(|v| v as usize);
    let w = img.width as usize;
    let t2: [f32; NOISE_CLASSES] = th.t.map(|t| t * t);
    let tinv: [f32; NOISE_CLASSES] = th.t.map(|t| if t > 0.0 { 1.0 / t } else { f32::MAX });
    let bounds = class_bounds();
    let mut out = vec![0u8; ww * wh];
    let n = threads().min(wh).max(1);
    let per = wh.div_ceil(n);
    std::thread::scope(|s| {
        for (i, chunk) in out.chunks_mut(per * ww).enumerate() {
            let (t2, tinv, bounds) = (&t2, &tinv, &bounds);
            s.spawn(move || {
                let r0 = i * per;
                let mut rows = [vec![0f32; w], vec![0f32; w], vec![0f32; w]];
                let y0 = wy + r0;
                y_row(img, y0 as i64 - 1, &mut rows[0]);
                y_row(img, y0 as i64, &mut rows[1]);
                for (j, orow) in chunk.chunks_mut(ww).enumerate() {
                    let y = y0 + j;
                    y_row(img, y as i64 + 1, &mut rows[2]);
                    let (a, b, c) = (&rows[0], &rows[1], &rows[2]);
                    for (x, o) in orow.iter_mut().enumerate() {
                        *o = mask_value(ratio_at(a, b, c, wx + x, w, t2, tinv, bounds));
                    }
                    rows.rotate_left(1);
                }
            });
        }
    });
    out
}

/// Gauss-Filter sigma `s` (Pixel), separierbar, Radius 3 sigma, Rand
/// geklemmt; je Kanal auf den unorm16-Werten (sRGB), wie ein unscharfes
/// Foto nach der Kodierung genuegt das fuer die Kalibrierung.
pub fn gauss(img: &Rgb16Image, s: f64) -> Rgb16Image {
    let r = (3.0 * s).ceil() as i64;
    let k: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f64 / (2.0 * s * s)).exp() as f32)
        .collect();
    let sum: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|v| v / sum).collect();
    let (w, h) = (img.width as usize, img.height as usize);
    let mut tmp = vec![0f32; w * h * 3];
    let n = threads();
    let per = h.div_ceil(n);
    std::thread::scope(|sc| {
        for (i, chunk) in tmp.chunks_mut(per * w * 3).enumerate() {
            let k = &k;
            sc.spawn(move || {
                for (j, row) in chunk.chunks_mut(w * 3).enumerate() {
                    let y = i * per + j;
                    let src = &img.data[y * w * 3..(y + 1) * w * 3];
                    for x in 0..w {
                        let mut acc = [0f32; 3];
                        for (t, kv) in k.iter().enumerate() {
                            let xx = (x as i64 + t as i64 - r).clamp(0, w as i64 - 1) as usize;
                            for ch in 0..3 {
                                acc[ch] += kv * f32::from(src[xx * 3 + ch]);
                            }
                        }
                        row[x * 3..x * 3 + 3].copy_from_slice(&acc);
                    }
                }
            });
        }
    });
    let mut data = vec![0u16; w * h * 3];
    std::thread::scope(|sc| {
        for (i, chunk) in data.chunks_mut(per * w * 3).enumerate() {
            let (k, tmp) = (&k, &tmp);
            sc.spawn(move || {
                for (j, row) in chunk.chunks_mut(w * 3).enumerate() {
                    let y = i * per + j;
                    for x in 0..w {
                        let mut acc = [0f32; 3];
                        for (t, kv) in k.iter().enumerate() {
                            let yy = (y as i64 + t as i64 - r).clamp(0, h as i64 - 1) as usize;
                            for ch in 0..3 {
                                acc[ch] += kv * tmp[(yy * w + x) * 3 + ch];
                            }
                        }
                        for ch in 0..3 {
                            row[x * 3 + ch] = acc[ch].round().clamp(0.0, 65535.0) as u16;
                        }
                    }
                }
            });
        }
    });
    Rgb16Image {
        width: img.width,
        height: img.height,
        data,
    }
}

/// Median der Heatmap-Bloecke mit Struktur (`None`, wenn keiner).
pub fn heat_median(m: &SharpnessMap) -> Option<f32> {
    let mut v: Vec<f32> = m.heat.iter().copied().filter(|h| *h >= 0.0).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

/// Perzentil (naechster Rang) der Bloecke mit Struktur.
pub fn heat_percentile(m: &SharpnessMap, p: f64) -> Option<f32> {
    let mut v: Vec<f32> = m.heat.iter().copied().filter(|h| *h >= 0.0).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    let k = ((p / 100.0) * v.len() as f64).ceil() as usize;
    Some(v[k.clamp(1, v.len()) - 1])
}

/// Histogramm der Block-Kantenanteile (Grenzen in Prozent).
pub const FRAC_BINS: [f32; 8] = [0.001, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5];

pub fn frac_hist(m: &SharpnessMap) -> Vec<u32> {
    let mut h = vec![0u32; FRAC_BINS.len() + 1];
    for f in &m.block_fraction {
        let i = FRAC_BINS
            .iter()
            .position(|b| f < b)
            .unwrap_or(FRAC_BINS.len());
        h[i] += 1;
    }
    h
}

/// Deterministischer xorshift + Box-Muller (kein `rand`).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn uni(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    pub fn gauss(&mut self) -> f32 {
        let (u1, u2) = (self.uni(), self.uni());
        ((-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()) as f32
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.max(0.0);
    if c >= 0.003_130_8 {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    } else {
        c * 12.92
    }
}

/// Fuegt weisses Rauschen in linearem RGB hinzu (je Kanal unabhaengig),
/// so dass Y je Klasse die Standardabweichung `sigma_y[k]` hat.
pub fn add_noise(img: &Rgb16Image, sigma_y: &[f32; NOISE_CLASSES], seed: u64) -> Rgb16Image {
    let lut = lin_lut();
    let bounds = class_bounds();
    // sigma_Y = sqrt(wr^2 + wg^2 + wb^2) · sigma_kanal.
    let f = (0.2126f32 * 0.2126 + 0.7152 * 0.7152 + 0.0722 * 0.0722).sqrt();
    let mut rng = Rng::new(seed);
    let mut data = Vec::with_capacity(img.data.len());
    for px in img.data.as_chunks::<3>().0 {
        let l = px.map(|v| lut[usize::from(v)]);
        let y = 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2];
        let s = sigma_y[class_fast(y, &bounds)] / f;
        for v in l {
            let n = v + s * rng.gauss();
            data.push((linear_to_srgb(n).clamp(0.0, 1.0) * 65535.0).round() as u16);
        }
    }
    Rgb16Image {
        width: img.width,
        height: img.height,
        data,
    }
}

/// Flaches Bild mit linearem Grau `y`.
pub fn flat(w: u32, h: u32, y: f32) -> Rgb16Image {
    let v = (linear_to_srgb(y).clamp(0.0, 1.0) * 65535.0).round() as u16;
    Rgb16Image {
        width: w,
        height: h,
        data: vec![v; w as usize * h as usize * 3],
    }
}

/// Waagerechter Verlauf linear `a` -> `b`, auf `bits` quantisiert (sRGB).
pub fn gradient(w: u32, h: u32, a: f32, b: f32, bits: u32) -> Rgb16Image {
    let q = f64::from((1u32 << bits) - 1);
    let mut data = Vec::with_capacity(w as usize * h as usize * 3);
    for _ in 0..h {
        for x in 0..w {
            let y = a + (b - a) * x as f32 / (w - 1) as f32;
            let s = f64::from(linear_to_srgb(y).clamp(0.0, 1.0));
            let v = ((s * q).round() / q * 65535.0).round() as u16;
            data.extend_from_slice(&[v, v, v]);
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

/// Mitte jeder Klasse als lineares Y.
pub fn class_mid(k: usize) -> f32 {
    srgb_to_linear((k as f64 + 0.5) / NOISE_CLASSES as f64) as f32
}
