//! Schaerfemessung fuer das Schaerfe-Overlay der Lupe (N7 Task 7a, Spec
//! „Schärfe-Overlay“ → „Was gemessen wird“, „Messverfahren“).
//!
//! Rein, ohne GPU, auf der CPU (wie `denoise::estimate_noise`). Gemessen
//! wird das **unbearbeitete** volle Decode (`Full`) auf **linearem** Y
//! (BT.709): Sobel-Gradientenbetrag je Pixel, Schwelle je Helligkeitsklasse
//! aus dem Y-Kanal des Rauschmodells
//! `T = K_EDGE · max(sigma_Y(Klasse), Boden(Klasse)) · SOBEL_NOISE_GAIN`.
//!
//! Prototyp-Wahlen aus Task 1, an denen die Kalibrierung haengt (Spike
//! `spikes/n7-viewwindow/src/sharp.rs`, hier unveraendert uebernommen):
//! - Rauschklasse je Pixel aus dem 3x3-Mittel von linearem Y, nicht aus dem
//!   Einzelpixel (robuster an Kanten). Die Klassengrenzen sind die von
//!   `class_of` (`Y >= lin((k + 1) / 8)`), vorab linear berechnet.
//! - `SIGMA_FLOOR` in 8-Bit-sRGB-Stufen, je Klassenmitte linearisiert.
//! - sRGB -> linear ueber eine unorm16-Tabelle (f64 gerechnet, f32 gespeichert).
//!
//! Ergebnis `SharpnessMap`: Kanten-Maske R8 (Max-Pooling auf die
//! Proxy-Quellgroesse) und Heatmap aus `HEAT_BLOCK_PX`-Bloecken. Maskenformat
//! (Task 1, Manuel 2026-12-15): 0 = nichts, `EDGE_RAND` = dunkler 1-px-Rand
//! neben einer Kante (auf der CPU gesetzt, der Overlay-Pass liest einen
//! Texel), `EDGE_MIN..=255` = Kante mit Staerke `min(1, Gradient/T - 1)`.

use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

pub use lumen_core::library::sharpness::SharpnessVerdict;
use lumen_raw::{DecodeMode, DecoderRegistry, RawError, RawSource, Rgb16Image, TaskCx};

use crate::denoise::{NOISE_CLASSES, NoiseModel, estimate_noise};

/// Kantenschwelle in Vielfachen des Sobel-Rauschens (Task 1: kleinstes K mit
/// gepooltem reinem Rauschen < 0,1 % mit Abstand, max. 0,019 %).
pub const K_EDGE: f32 = 7.0;
/// Untergrenze fuer sigma in 8-Bit-sRGB-Stufen, je Klassenmitte linearisiert
/// (Task 1).
pub const SIGMA_FLOOR: f32 = 1.0;
/// Mindestanteil Pixel ueber T je Heatmap-Block, sonst „keine Struktur“.
pub const MIN_EDGE_FRACTION: f32 = 0.02;
/// Kantenlaenge eines Heatmap-Blocks in Quellpixeln.
pub const HEAT_BLOCK_PX: u32 = 64;
/// Untere Grenze der absoluten Heatmap-Farbskala (Gradient/T).
pub const HEAT_LO: f32 = 3.1;
/// Obere Grenze der absoluten Heatmap-Farbskala (Gradient/T).
pub const HEAT_HI: f32 = 5.0;
/// Blockwert „keine Struktur“ (weniger als `MIN_EDGE_FRACTION` ueber T).
pub const HEAT_NO_STRUCTURE: f32 = -1.0;
/// Maskenwert des dunklen 1-px-Rands neben einer Kante.
pub const EDGE_RAND: u8 = 1;
/// Kleinster Maskenwert einer Kante (Staerke 0).
pub const EDGE_MIN: u8 = 2;

/// Standardabweichung des Sobel-Betrags `sqrt(gx² + gy²)` bei weissem
/// Rauschen mit sigma = 1.
///
/// Herleitung: gx und gy (Gewichte 1-2-1 quer, ±1 laengs) sind Summen von je
/// sechs unabhaengigen Pixeln mit Gewichten ±1, ±2, ±1, also Varianz
/// `2 · (1 + 4 + 1) = 12`. Ihre Kovarianz ist die Summe der Gewichtsprodukte
/// gemeinsamer Pixel; das sind nur die vier Ecken mit `1 - 1 - 1 + 1 = 0`,
/// sie sind also unkorreliert. Bei Normalverteilung ist der Betrag
/// Rayleigh-verteilt mit Skala `s = sqrt(12)`, Standardabweichung
/// `s · sqrt((4 - pi) / 2) = sqrt(6 · (4 - pi)) = 2,269459…` (Task 1
/// gemessen 2,26946).
pub const SOBEL_NOISE_GAIN: f32 = 2.269_459;

/// Kantenwert fuer Staerke `s` in [0, 1]: `EDGE_MIN + round(s · 253)`.
#[inline]
pub fn edge_code(s: f32) -> u8 {
    EDGE_MIN + (s.clamp(0.0, 1.0) * f32::from(255 - EDGE_MIN)).round() as u8
}

/// Schwelle T je Helligkeitsklasse (lineares Y, Sobel-Einheit).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    pub t: [f32; NOISE_CLASSES],
}

impl Thresholds {
    /// `T[k] = K_EDGE · max(sigma_Y[k], Boden[k]) · SOBEL_NOISE_GAIN` mit
    /// sigma aus `noise.scaled(long_edge)` (Y-Kanal) und dem Boden
    /// `SIGMA_FLOOR` 8-Bit-sRGB-Stufen an der Klassenmitte linearisiert.
    pub fn from_noise(noise: &NoiseModel, long_edge: u32) -> Thresholds {
        let s = noise.scaled(long_edge)[0];
        let fl = floor_per_class(SIGMA_FLOOR);
        Thresholds {
            t: std::array::from_fn(|k| K_EDGE * s[k].max(fl[k]) * SOBEL_NOISE_GAIN),
        }
    }
}

/// Ergebnis von `measure`, in Quellkoordinaten (vor Crop/Drehung/Linse).
#[derive(Debug, Clone, PartialEq)]
pub struct SharpnessMap {
    /// R8-Maske `edges_size`, zeilenweise (Format siehe Modulkommentar).
    pub edges: Vec<u8>,
    pub edges_size: [u32; 2],
    /// Je Block das 90. Perzentil von Gradient/T der Pixel ueber T, sonst
    /// `HEAT_NO_STRUCTURE`; zeilenweise `heat_grid`.
    pub heat: Vec<f32>,
    pub heat_grid: [u32; 2],
    pub block_px: u32,
    pub src_size: [u32; 2],
    pub thresholds: Thresholds,
}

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
/// `b[k] = lin((k + 1) / 8)` (wie `class_of`, ohne `powf` je Pixel).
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

/// Untergrenze je Klasse: `steps` 8-Bit-Stufen sRGB an der Klassenmitte
/// linearisiert (Ableitung der sRGB-Kurve mal `steps / 255`).
fn floor_per_class(steps: f32) -> [f32; NOISE_CLASSES] {
    std::array::from_fn(|k| {
        let mid = (k as f64 + 0.5) / NOISE_CLASSES as f64;
        let h = 1e-4;
        let d = (srgb_to_linear(mid + h) - srgb_to_linear(mid - h)) / (2.0 * h);
        (d * f64::from(steps) / 255.0) as f32
    })
}

/// Groesse der gepoolten Maske: lange Kante `long`, Seitenverhaeltnis wie
/// die Quelle (gerundet, mindestens 1); kleinere Bilder unveraendert.
fn pooled_size(w: u32, h: u32, long: u32) -> [u32; 2] {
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

std::thread_local! {
    /// Testhaken `__with_threads`: Thread-Zahl dieses (aufrufenden) Threads.
    static THREADS_OVERRIDE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

fn threads() -> usize {
    if let Some(n) = THREADS_OVERRIDE.with(std::cell::Cell::get) {
        return n.max(1);
    }
    std::thread::available_parallelism()
        .map(std::num::NonZero::get)
        .unwrap_or(4)
}

/// Nur Tests (Abschluss-Review R1 gpu-raw): `measure`/`measure_tile`
/// rechnen in `f` mit `n` Threads statt `available_parallelism`. Gilt nur
/// fuer den aufrufenden Thread (keine prozessweite Einstellung, parallele
/// Tests stoeren sich nicht).
#[doc(hidden)]
pub fn __with_threads<R>(n: usize, f: impl FnOnce() -> R) -> R {
    struct Zurueck(Option<usize>);
    impl Drop for Zurueck {
        fn drop(&mut self) {
            THREADS_OVERRIDE.with(|c| c.set(self.0));
        }
    }
    let _zurueck = Zurueck(THREADS_OVERRIDE.with(|c| c.replace(Some(n))));
    f()
}

/// Lineares Y der Zeile `y` (an der Quelle geklemmt), Spalten `x0..x0 +
/// out.len()`, nach `out`.
#[inline]
fn y_row(img: &Rgb16Image, y: i64, x0: usize, out: &mut [f32]) {
    let lut = lin_lut();
    let yy = y.clamp(0, i64::from(img.height) - 1) as usize;
    let w = img.width as usize;
    let row = &img.data[(yy * w + x0) * 3..(yy * w + x0 + out.len()) * 3];
    for (o, px) in out.iter_mut().zip(row.as_chunks::<3>().0) {
        *o = 0.2126 * lut[usize::from(px[0])]
            + 0.7152 * lut[usize::from(px[1])]
            + 0.0722 * lut[usize::from(px[2])];
    }
}

/// Vorberechnete Schwellen fuer `ratio_at`.
struct Cmp {
    t2: [f32; NOISE_CLASSES],
    tinv: [f32; NOISE_CLASSES],
    bounds: [f32; NOISE_CLASSES - 1],
}

impl Cmp {
    fn new(th: &Thresholds) -> Cmp {
        Cmp {
            t2: th.t.map(|t| t * t),
            tinv: th.t.map(|t| if t > 0.0 { 1.0 / t } else { f32::MAX }),
            bounds: class_bounds(),
        }
    }

    /// Verhaeltnis Gradient/T am Pixel `x` der Mittelzeile (Zeilen a, b, c =
    /// y-1, y, y+1; `l`/`r` = linker/rechter Nachbar, an der Quelle
    /// geklemmt, Indizes im Zeilenpuffer); 0, wenn <= T.
    #[inline]
    fn ratio_at(&self, a: &[f32], b: &[f32], c: &[f32], l: usize, x: usize, r: usize) -> f32 {
        let gx = (a[r] + 2.0 * b[r] + c[r]) - (a[l] + 2.0 * b[l] + c[l]);
        let gy = (c[l] + 2.0 * c[x] + c[r]) - (a[l] + 2.0 * a[x] + a[r]);
        let g2 = gx * gx + gy * gy;
        // Klasse aus dem 3x3-Mittel (robuster an Kanten als der Mittelpixel).
        let m = (a[l] + a[x] + a[r] + b[l] + b[x] + b[r] + c[l] + c[x] + c[r]) * (1.0 / 9.0);
        let k = class_fast(m, &self.bounds);
        if g2 <= self.t2[k] {
            return 0.0;
        }
        g2.sqrt() * self.tinv[k]
    }
}

#[inline]
fn mask_value(r: f32) -> u8 {
    if r <= 1.0 { 0 } else { edge_code(r - 1.0) }
}

/// Setzt `EDGE_RAND` auf jedes Nullpixel mit einer Kante (>= `EDGE_MIN`) in
/// der 4er-Nachbarschaft (am Maskenrand geklemmt). Zeilenbaender parallel,
/// liest eine Kopie.
fn add_rand(mask: &mut [u8], w: usize, h: usize) {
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

/// Ergebnis eines Streifens von `measure`.
struct Band {
    /// Erste Zeile der gepoolten Maske, die `edges` abdeckt.
    oy0: usize,
    edges: Vec<u8>,
    heat: Vec<f32>,
}

/// Misst ein volles Decode: Schwellen aus `noise` fuer die lange Kante von
/// `img`, Sobel auf linearem Y in voller Aufloesung, Kanten-Maske per
/// Max-Pooling auf die lange Kante `edges_long_edge` (mindestens 1; Proxy-Quellgroesse;
/// kleinere Bilder ungepoolt), Heatmap je `HEAT_BLOCK_PX`-Block (90.
/// Perzentil von Gradient/T der Pixel ueber T, `HEAT_NO_STRUCTURE` unter
/// `MIN_EDGE_FRACTION`). Streifen aus ganzen Blockzeilen parallel ueber
/// `std::thread::scope` mit `available_parallelism` Threads; das Ergebnis
/// haengt nicht von der Aufteilung ab.
pub fn measure(img: &Rgb16Image, noise: &NoiseModel, edges_long_edge: u32) -> SharpnessMap {
    measure_with_threads(img, noise, edges_long_edge, threads())
}

/// Wie `measure`, aber mit hoechstens `max_threads` Threads (mindestens 1;
/// N11 Schaerfe-Check: Obergrenze aus `CpuBudget::background_workers`).
/// Das Ergebnis ist bitgleich zu `measure`.
pub fn measure_with_threads(
    img: &Rgb16Image,
    noise: &NoiseModel,
    edges_long_edge: u32,
    max_threads: usize,
) -> SharpnessMap {
    let th = Thresholds::from_noise(noise, img.width.max(img.height));
    let (w, h) = (img.width as usize, img.height as usize);
    // Mindestens 1 (7a-Review: 0 ergab eine leere Maskenzeile, Panik).
    let [ew, eh] = pooled_size(img.width, img.height, edges_long_edge.max(1));
    let (ew, eh) = (ew as usize, eh as usize);
    let ox: Vec<u32> = (0..w).map(|x| (x * ew / w) as u32).collect();
    let bp = HEAT_BLOCK_PX as usize;
    let gw = w.div_ceil(bp);
    let gh = h.div_ceil(bp);
    let cmp = Cmp::new(&th);
    let n = max_threads.max(1).min(gh).max(1);
    let per = gh.div_ceil(n);
    let bands: Vec<Band> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..n)
            .map(|i| {
                let (ox, cmp) = (&ox, &cmp);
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
                        };
                    }
                    let oy0 = y0 * eh / h;
                    let oy1 = (y1 - 1) * eh / h;
                    let mut edges = vec![0u8; (oy1 - oy0 + 1) * ew];
                    let mut heat = Vec::with_capacity((by1 - by0) * gw);
                    let mut rows = [vec![0f32; w], vec![0f32; w], vec![0f32; w]];
                    let mut blocks: Vec<Vec<f32>> = vec![Vec::new(); gw];
                    y_row(img, y0 as i64 - 1, 0, &mut rows[0]);
                    y_row(img, y0 as i64, 0, &mut rows[1]);
                    for y in y0..y1 {
                        y_row(img, y as i64 + 1, 0, &mut rows[2]);
                        let oy = y * eh / h - oy0;
                        let erow = &mut edges[oy * ew..(oy + 1) * ew];
                        {
                            let (a, b, c) = (&rows[0], &rows[1], &rows[2]);
                            for x in 0..w {
                                let l = x.saturating_sub(1);
                                let r = (x + 1).min(w - 1);
                                let q = cmp.ratio_at(a, b, c, l, x, r);
                                if q > 0.0 {
                                    let v = mask_value(q);
                                    let e = &mut erow[ox[x] as usize];
                                    *e = (*e).max(v);
                                    blocks[x / bp].push(q);
                                }
                            }
                        }
                        rows.rotate_left(1);
                        if (y + 1) % bp == 0 || y + 1 == y1 {
                            let bh = (y - (y / bp) * bp + 1) as f32;
                            for (bx, v) in blocks.iter_mut().enumerate() {
                                let bw = (bp.min(w - bx * bp)) as f32;
                                let f = v.len() as f32 / (bw * bh);
                                if v.is_empty() || f < MIN_EDGE_FRACTION {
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
                    Band { oy0, edges, heat }
                })
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("Schaerfe-Streifen"))
            .collect()
    });
    let mut edges = vec![0u8; ew * eh];
    let mut heat = Vec::with_capacity(gw * gh);
    for b in bands {
        for (i, v) in b.edges.iter().enumerate() {
            let e = &mut edges[b.oy0 * ew + i];
            *e = (*e).max(*v);
        }
        heat.extend(b.heat);
    }
    add_rand(&mut edges, ew, eh);
    SharpnessMap {
        edges,
        edges_size: [ew as u32, eh as u32],
        heat,
        heat_grid: [gw as u32, gh as u32],
        block_px: HEAT_BLOCK_PX,
        src_size: [img.width, img.height],
        thresholds: th,
    }
}

/// Kachel-Maske fuer das Quellfenster `window = [x, y, w, h]`: R8 in
/// Fenstergroesse, Format wie `SharpnessMap::edges` (ungepoolt). Sobel mit 1
/// Pixel Rand aus `img`, an der Quelle geklemmt. `EDGE_RAND` wird auf dem um
/// 1 Pixel erweiterten Fenster (an der Quelle geklemmt) bestimmt und dann
/// zugeschnitten: so ist die Kachelmaske bitgleich zum Ausschnitt der
/// Vollmaske (`measure_tile` ueber das ganze Bild), auch wenn die Kante, die
/// den Rand ausloest, knapp ausserhalb liegt. Y wird je Zeile nur fuer die
/// Fensterbreite + 2 Spalten gerechnet.
pub fn measure_tile(img: &Rgb16Image, window: [u32; 4], thresholds: &Thresholds) -> Vec<u8> {
    let [wx, wy, ww, wh] = window;
    assert!(
        wx.checked_add(ww).is_some_and(|e| e <= img.width)
            && wy.checked_add(wh).is_some_and(|e| e <= img.height),
        "Fenster {window:?} ausserhalb der Quelle {}x{}",
        img.width,
        img.height
    );
    let x0 = wx.saturating_sub(1);
    let y0 = wy.saturating_sub(1);
    let x1 = (wx + ww + 1).min(img.width);
    let y1 = (wy + wh + 1).min(img.height);
    let (ew, eh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut ext = tile_edges(img, [x0, y0, x1 - x0, y1 - y0], thresholds);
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
fn tile_edges(img: &Rgb16Image, window: [u32; 4], th: &Thresholds) -> Vec<u8> {
    let [wx, wy, ww, wh] = window.map(|v| v as usize);
    let w = img.width as usize;
    let mut out = vec![0u8; ww * wh];
    if ww == 0 || wh == 0 {
        return out;
    }
    // Zeilenpuffer = Spalten c0..c1 (Fenster + 1 Spalte je Seite, geklemmt).
    let c0 = wx.saturating_sub(1);
    let c1 = (wx + ww + 1).min(w);
    let cmp = Cmp::new(th);
    let n = threads().min(wh).max(1);
    let per = wh.div_ceil(n);
    std::thread::scope(|s| {
        for (i, chunk) in out.chunks_mut(per * ww).enumerate() {
            let cmp = &cmp;
            s.spawn(move || {
                let r0 = i * per;
                let mut rows = [
                    vec![0f32; c1 - c0],
                    vec![0f32; c1 - c0],
                    vec![0f32; c1 - c0],
                ];
                let y0 = wy + r0;
                y_row(img, y0 as i64 - 1, c0, &mut rows[0]);
                y_row(img, y0 as i64, c0, &mut rows[1]);
                for (j, orow) in chunk.chunks_mut(ww).enumerate() {
                    let y = y0 + j;
                    y_row(img, y as i64 + 1, c0, &mut rows[2]);
                    let (a, b, c) = (&rows[0], &rows[1], &rows[2]);
                    for (k, o) in orow.iter_mut().enumerate() {
                        let x = wx + k;
                        let l = x.saturating_sub(1) - c0;
                        let r = (x + 1).min(w - 1) - c0;
                        *o = mask_value(cmp.ratio_at(a, b, c, l, x - c0, r));
                    }
                    rows.rotate_left(1);
                }
            });
        }
    });
    out
}

// ------------------------------------------------------------ N11 Urteil

/// Mindestzahl 4-benachbarter Bloecke mit `heat >= HEAT_HI`, ab der ein Bild
/// als scharf gilt (N11 Spec „Schärfe prüfen“ → „Urteil“). Vorlaeufig:
/// Kalibrierung nur auf dem Testkorpus (Task 8 Step 7), Manuels markierte
/// Menge steht aus.
pub const SHARP_MIN_BLOCKS: u32 = 4;

/// Kennzahlen der Heatmap fuer das Urteil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VerdictStats {
    /// Bloecke mit Struktur (`heat != HEAT_NO_STRUCTURE`).
    pub structured: u32,
    /// Strukturierte Bloecke mit `heat >= HEAT_HI`.
    pub sharp_blocks: u32,
    /// Groesster 4-zusammenhaengender Bereich scharfer Bloecke.
    pub largest_cluster: u32,
}

/// `verdict_stats` mit `HEAT_HI` als Schwelle.
pub fn verdict_stats(heat: &[f32], grid: [u32; 2]) -> VerdictStats {
    verdict_stats_at(heat, grid, HEAT_HI)
}

/// Kennzahlen mit frei waehlbarer Schwelle (Kalibrierung `lumen-bench
/// sharpness-calib` fegt sie ueber `HEAT_LO..=HEAT_HI`). Nachbarschaft = 4
/// (links/rechts/oben/unten, kein Zeilenumbruch, keine Diagonale);
/// Flutfuellung mit eigenem Stapel. `heat` hat `grid[0] * grid[1]` Werte.
pub fn verdict_stats_at(heat: &[f32], grid: [u32; 2], threshold: f32) -> VerdictStats {
    let (gw, gh) = (grid[0] as usize, grid[1] as usize);
    assert_eq!(heat.len(), gw * gh, "Heatmap passt nicht zum Gitter");
    let scharf = |v: f32| v.to_bits() != HEAT_NO_STRUCTURE.to_bits() && v >= threshold;
    let structured = heat
        .iter()
        .filter(|v| v.to_bits() != HEAT_NO_STRUCTURE.to_bits())
        .count() as u32;
    let mut besucht = vec![false; heat.len()];
    let mut stapel: Vec<usize> = Vec::new();
    let (mut sharp_blocks, mut largest_cluster) = (0u32, 0u32);
    for start in 0..heat.len() {
        if besucht[start] || !scharf(heat[start]) {
            continue;
        }
        besucht[start] = true;
        stapel.push(start);
        let mut groesse = 0u32;
        while let Some(i) = stapel.pop() {
            groesse += 1;
            let (x, y) = (i % gw, i / gw);
            let mut nachbar = |j: usize| {
                if !besucht[j] && scharf(heat[j]) {
                    besucht[j] = true;
                    stapel.push(j);
                }
            };
            if x > 0 {
                nachbar(i - 1);
            }
            if x + 1 < gw {
                nachbar(i + 1);
            }
            if y > 0 {
                nachbar(i - gw);
            }
            if y + 1 < gh {
                nachbar(i + gw);
            }
        }
        sharp_blocks += groesse;
        largest_cluster = largest_cluster.max(groesse);
    }
    VerdictStats {
        structured,
        sharp_blocks,
        largest_cluster,
    }
}

/// Regel: keine Struktur -> `Unknown`; `largest_cluster >= min_blocks` ->
/// `Sharp`; sonst `Unsharp`.
pub fn verdict_from_stats(s: &VerdictStats, min_blocks: u32) -> SharpnessVerdict {
    if s.structured == 0 {
        SharpnessVerdict::Unknown
    } else if s.largest_cluster >= min_blocks {
        SharpnessVerdict::Sharp
    } else {
        SharpnessVerdict::Unsharp
    }
}

/// Urteil einer Messung mit `HEAT_HI` und `SHARP_MIN_BLOCKS`.
pub fn verdict(map: &SharpnessMap) -> SharpnessVerdict {
    verdict_from_stats(&verdict_stats(&map.heat, map.heat_grid), SHARP_MIN_BLOCKS)
}

/// Ergebnis von `judge_file`: Urteil, Kennzahlen und Zeiten (ms).
#[derive(Debug, Clone, PartialEq)]
pub struct Judged {
    pub verdict: SharpnessVerdict,
    pub stats: VerdictStats,
    pub decode_ms: f64,
    pub noise_ms: f64,
    pub measure_ms: f64,
}

/// Lange Kante der Kanten-Maske bei `judge_file` (die Maske wird nicht
/// gebraucht; klein halten).
const JUDGE_EDGES_LONG_EDGE: u32 = 1600;

/// Misst eine Datei fuer den Schaerfe-Check (einziger Messweg fuer App und
/// `lumen-bench`): Lesen ohne mmap (`RawSource::open_read`), voller Decode,
/// `estimate_noise(img, 2)`, `measure_with_threads(.., measure_threads)`,
/// Urteil; danach Bild freigeben und `lumen_raw::alloc::trim()`.
pub fn judge_file(
    registry: &DecoderRegistry,
    path: &Path,
    cx: &TaskCx,
    measure_threads: usize,
) -> Result<Judged, RawError> {
    judge_file_heat(registry, path, cx, measure_threads).map(|j| j.judged)
}

/// `judge_file` plus Heatmap (Kalibrierung).
#[derive(Debug, Clone, PartialEq)]
pub struct JudgedHeat {
    pub judged: Judged,
    pub heat: Vec<f32>,
    pub heat_grid: [u32; 2],
}

/// Wie `judge_file`, gibt zusaetzlich die Heatmap (Werte, Gitter) zurueck
/// (Kalibrierung: Kennzahlen fuer andere Schwellen). Gleicher Messweg.
pub fn judge_file_heat(
    registry: &DecoderRegistry,
    path: &Path,
    cx: &TaskCx,
    measure_threads: usize,
) -> Result<JudgedHeat, RawError> {
    let t0 = Instant::now();
    let src = RawSource::open_read(path)?;
    let (img, _meta) = registry.decode(&src, DecodeMode::Full, cx)?;
    drop(src);
    let decode_ms = ms_seit(t0);
    if cx.is_cancelled() {
        drop(img);
        lumen_raw::alloc::trim();
        return Err(RawError::Cancelled);
    }
    let t1 = Instant::now();
    let noise = estimate_noise(&img, 2);
    let noise_ms = ms_seit(t1);
    let t2 = Instant::now();
    let map = measure_with_threads(&img, &noise, JUDGE_EDGES_LONG_EDGE, measure_threads);
    let measure_ms = ms_seit(t2);
    drop(img);
    let SharpnessMap {
        heat, heat_grid, ..
    } = map;
    lumen_raw::alloc::trim();
    let stats = verdict_stats(&heat, heat_grid);
    let judged = Judged {
        verdict: verdict_from_stats(&stats, SHARP_MIN_BLOCKS),
        stats,
        decode_ms,
        noise_ms,
        measure_ms,
    };
    Ok(JudgedHeat {
        judged,
        heat,
        heat_grid,
    })
}

fn ms_seit(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}
