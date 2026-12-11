//! CPU-Referenz des Starlet-Entrauschens (Spec „Entrauschen (neu)“ 1-4,
//! Plan-Rulings 4 und 5) und die CPU-Schaetzung des Rauschmodells per MAD
//! (Ruling 3). Wegwerf-Code: der Produktionscode (Task 5/6) uebernimmt nur
//! geprueft.

use lumen_raw::Rgb16Image;

pub const LEVELS: usize = 5;
pub const CLASSES: usize = 8;
/// B3-Spline-Kern `[1,4,6,4,1]/16`.
pub const B3: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
/// BT.709-Gewichte (linear).
pub const WR: f32 = 0.2126;
pub const WG: f32 = 0.7152;
pub const WB: f32 = 0.0722;
pub const CB_DIV: f32 = 1.8556;
pub const CR_DIV: f32 = 1.5748;

pub fn srgb_to_linear(c: f32) -> f32 {
    if c >= 0.04045 {
        ((c + 0.055) / 1.055).powf(2.4)
    } else {
        c / 12.92
    }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.max(0.0);
    if c >= 0.003_130_8 {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    } else {
        c * 12.92
    }
}

pub fn rgb_to_ycbcr(l: [f32; 3]) -> [f32; 3] {
    let y = WR * l[0] + WG * l[1] + WB * l[2];
    [y, (l[2] - y) / CB_DIV, (l[0] - y) / CR_DIV]
}

pub fn ycbcr_to_rgb(c: [f32; 3]) -> [f32; 3] {
    let r = c[0] + CR_DIV * c[2];
    let b = c[0] + CB_DIV * c[1];
    let g = (c[0] - WR * r - WB * b) / WG;
    [r, g, b]
}

/// Rauschfaktoren `k_i` (i = 1..5): Norm der 2D-Impulsantwort von `d_i`
/// fuer weisses Rauschen sigma 1, separabler B3-Kern mit Schritt
/// `2^(i-1)`, numerisch auf einem 257x257-Raster (Reichweite 62 < 128).
pub fn noise_factors() -> [f64; LEVELS] {
    const N: usize = 257;
    let mut c = vec![0.0f64; N * N];
    c[(N / 2) * N + N / 2] = 1.0;
    let mut k = [0.0; LEVELS];
    for (i, ki) in k.iter_mut().enumerate() {
        let s = 1usize << i;
        let mut tmp = vec![0.0f64; N * N];
        for y in 0..N {
            for x in 0..N {
                let mut acc = 0.0;
                for (t, w) in B3.iter().enumerate() {
                    let xx = x as isize + (t as isize - 2) * s as isize;
                    if (0..N as isize).contains(&xx) {
                        acc += f64::from(*w) * c[y * N + xx as usize];
                    }
                }
                tmp[y * N + x] = acc;
            }
        }
        let mut next = vec![0.0f64; N * N];
        for y in 0..N {
            for x in 0..N {
                let mut acc = 0.0;
                for (t, w) in B3.iter().enumerate() {
                    let yy = y as isize + (t as isize - 2) * s as isize;
                    if (0..N as isize).contains(&yy) {
                        acc += f64::from(*w) * tmp[yy as usize * N + x];
                    }
                }
                next[y * N + x] = acc;
            }
        }
        let e: f64 = c.iter().zip(&next).map(|(a, b)| (a - b) * (a - b)).sum();
        *ki = e.sqrt();
        c = next;
    }
    k
}

/// Bild in sRGB-Kodierung 0..1, RGB verschachtelt.
#[derive(Clone)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f32; 3]>,
}

impl Img {
    pub fn from_rgb16(img: &Rgb16Image) -> Img {
        let px = img
            .data
            .chunks_exact(3)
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

    pub fn at(&self, x: isize, y: isize) -> [f32; 3] {
        let xx = x.clamp(0, self.w as isize - 1) as usize;
        let yy = y.clamp(0, self.h as isize - 1) as usize;
        self.px[yy * self.w + xx]
    }
}

/// Rauschmodell: sigma des Bildrauschens je Klasse (Y, Cb, Cr, linear).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseModel {
    pub sigma: [[f32; CLASSES]; 3],
    pub ref_long_edge: u32,
    pub counts: [usize; CLASSES],
}

impl NoiseModel {
    pub fn scaled(&self, long_edge: u32) -> [[f32; CLASSES]; 3] {
        let f = self.ref_long_edge as f32 / long_edge.max(1) as f32;
        let mut s = self.sigma;
        for ch in &mut s {
            for v in ch.iter_mut() {
                *v /= f;
            }
        }
        s
    }
}

/// Klasse nach Ruling 5: `min(7, floor(8 * linear_to_srgb(Y(c_1))))`.
pub fn class_of(y_lin: f32) -> usize {
    let v = linear_to_srgb(y_lin).clamp(0.0, 1.0);
    ((v * 8.0).floor() as usize).min(CLASSES - 1)
}

/// sigma linear zwischen den Klassenmitten interpoliert (Ruling 5).
pub fn sigma_at(row: &[f32; CLASSES], y_lin: f32) -> f32 {
    let v = linear_to_srgb(y_lin).clamp(0.0, 1.0);
    let pos = (v * 8.0 - 0.5).clamp(0.0, 7.0);
    let i0 = pos.floor() as usize;
    let i1 = (i0 + 1).min(CLASSES - 1);
    let f = pos - i0 as f32;
    row[i0] + (row[i1] - row[i0]) * f
}

/// Tabelle unorm16 -> linear.
fn lin_lut() -> Vec<f32> {
    (0..=u16::MAX)
        .map(|v| srgb_to_linear(f32::from(v) / 65535.0))
        .collect()
}

/// |d_1| je Klasse und Kanal (Y, Cb, Cr) an jeder `stride`-ten Probe.
pub type Samples = [[Vec<f32>; 3]; CLASSES];

fn empty_samples() -> Samples {
    std::array::from_fn(|_| std::array::from_fn(|_| Vec::new()))
}

/// Proben fuer die MAD-Schaetzung, 4 Threads (`std::thread::scope`). Die
/// Proben-Mengen sind unabhaengig von der Aufteilung (Median deterministisch).
pub fn collect_samples(img: &Rgb16Image, stride: u32) -> Samples {
    let lut = lin_lut();
    let (w, h) = (img.width as usize, img.height as usize);
    let stride = stride.max(1) as usize;
    let cols: Vec<usize> = (0..w).step_by(stride).collect();
    let rows: Vec<usize> = (0..h).step_by(stride).collect();
    let threads = 4usize;
    let chunk = rows.len().div_ceil(threads).max(1);
    let ycc_row = |r: usize, out: &mut Vec<[f32; 3]>| {
        out.clear();
        let base = r * w * 3;
        for x in 0..w {
            let p = &img.data[base + x * 3..base + x * 3 + 3];
            out.push(rgb_to_ycbcr([
                lut[p[0] as usize],
                lut[p[1] as usize],
                lut[p[2] as usize],
            ]));
        }
    };
    let teile: Vec<Samples> = std::thread::scope(|s| {
        let handles: Vec<_> = rows
            .chunks(chunk)
            .map(|meine| {
                let cols = &cols;
                let ycc_row = &ycc_row;
                s.spawn(move || {
                    let mut out = empty_samples();
                    if meine.is_empty() {
                        return out;
                    }
                    let r0 = meine[0].saturating_sub(2);
                    let r1 = (meine[meine.len() - 1] + 2).min(h - 1);
                    // Horizontal geglaettete Zeilen r0..=r1 an den Probenspalten.
                    let mut hrows: Vec<Vec<[f32; 3]>> = Vec::with_capacity(r1 - r0 + 1);
                    let mut center: Vec<Vec<[f32; 3]>> = Vec::with_capacity(r1 - r0 + 1);
                    let mut row = Vec::with_capacity(w);
                    for r in r0..=r1 {
                        ycc_row(r, &mut row);
                        let mut hr = Vec::with_capacity(cols.len());
                        let mut cr = Vec::with_capacity(cols.len());
                        for &x in cols {
                            let mut acc = [0.0f32; 3];
                            for (t, wt) in B3.iter().enumerate() {
                                let xx =
                                    (x as isize + t as isize - 2).clamp(0, w as isize - 1) as usize;
                                let v = row[xx];
                                acc[0] += wt * v[0];
                                acc[1] += wt * v[1];
                                acc[2] += wt * v[2];
                            }
                            hr.push(acc);
                            cr.push(row[x]);
                        }
                        hrows.push(hr);
                        center.push(cr);
                    }
                    for &y in meine {
                        for j in 0..cols.len() {
                            let mut c1 = [0.0f32; 3];
                            for (t, wt) in B3.iter().enumerate() {
                                let yy =
                                    (y as isize + t as isize - 2).clamp(0, h as isize - 1) as usize;
                                let v = hrows[yy - r0][j];
                                c1[0] += wt * v[0];
                                c1[1] += wt * v[1];
                                c1[2] += wt * v[2];
                            }
                            let c0 = center[y - r0][j];
                            let k = class_of(c1[0]);
                            for ch in 0..3 {
                                out[k][ch].push((c0[ch] - c1[ch]).abs());
                            }
                        }
                    }
                    out
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("thread"))
            .collect()
    });
    let mut all = empty_samples();
    for t in teile {
        for (k, kl) in t.into_iter().enumerate() {
            for (ch, v) in kl.into_iter().enumerate() {
                all[k][ch].extend(v);
            }
        }
    }
    all
}

/// Oberer Median (Element n/2 nach Auswahl), 0 bei leer.
pub fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let n = v.len() / 2;
    let (_, m, _) = v.select_nth_unstable_by(n, f32::total_cmp);
    *m
}

/// Schaetzung (Runde 2): `N5_EST=mad` = Runde 1 (MAD der Stufe 1 ueber alle
/// Proben), sonst Schwachtextur-Schaetzung (`estimate_noise_wt`).
pub fn estimate_noise(img: &Rgb16Image, stride: u32, min_samples: usize) -> NoiseModel {
    if std::env::var("N5_EST").is_ok_and(|v| v == "mad") {
        estimate_noise_mad(img, stride, min_samples)
    } else {
        estimate_noise_wt(img, stride, min_samples, wt_q())
    }
}

/// Schaetzung wie Task 5: MAD/0,6745/k_1 je Klasse und Kanal; Klassen mit
/// weniger als `min_samples` Proben nehmen die naechste Klasse mit genug
/// Proben (Gleichstand: die dunklere), ganz ohne -> 0.
pub fn estimate_noise_mad(img: &Rgb16Image, stride: u32, min_samples: usize) -> NoiseModel {
    let k1 = noise_factors()[0] as f32;
    let t = std::time::Instant::now();
    let mut s = collect_samples(img, stride);
    let t_collect = t.elapsed();
    let m = model_from_samples(&mut s, k1, min_samples, img.width.max(img.height));
    if std::env::var("N5_PROFILE").is_ok() {
        println!(
            "[profile] estimate_noise: Proben {:.1} ms, Mediane {:.1} ms",
            t_collect.as_secs_f64() * 1e3,
            (t.elapsed() - t_collect).as_secs_f64() * 1e3
        );
    }
    m
}

pub fn model_from_samples(
    s: &mut Samples,
    k1: f32,
    min_samples: usize,
    ref_long_edge: u32,
) -> NoiseModel {
    let mut raw = [[0.0f32; CLASSES]; 3];
    let mut counts = [0usize; CLASSES];
    for k in 0..CLASSES {
        counts[k] = s[k][0].len();
    }
    // 24 Medianauswahlen, auf 4 Threads verteilt (Ergebnis unabhaengig davon).
    let mut jobs: Vec<(usize, usize, &mut Vec<f32>)> = Vec::new();
    for (k, kl) in s.iter_mut().enumerate() {
        for (ch, v) in kl.iter_mut().enumerate() {
            jobs.push((k, ch, v));
        }
    }
    let per = jobs.len().div_ceil(4);
    let meds: Vec<(usize, usize, f32)> = std::thread::scope(|sc| {
        let hs: Vec<_> = jobs
            .chunks_mut(per)
            .map(|c| {
                sc.spawn(move || {
                    c.iter_mut()
                        .map(|(k, ch, v)| (*k, *ch, median(v)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().expect("thread"))
            .collect()
    });
    for (k, ch, m) in meds {
        raw[ch][k] = m / 0.6745 / k1;
    }
    fill_classes(raw, counts, min_samples, ref_long_edge)
}

/// Klassen mit weniger als `min_samples` Proben nehmen die naechste Klasse
/// mit genug Proben (Gleichstand: die dunklere), ganz ohne -> 0.
fn fill_classes(
    raw: [[f32; CLASSES]; 3],
    counts: [usize; CLASSES],
    min_samples: usize,
    ref_long_edge: u32,
) -> NoiseModel {
    let mut sigma = [[0.0f32; CLASSES]; 3];
    for k in 0..CLASSES {
        let quelle = (0..CLASSES)
            .filter(|&j| counts[j] >= min_samples.max(1))
            .min_by_key(|&j| (j.abs_diff(k), j));
        for ch in 0..3 {
            sigma[ch][k] = quelle.map_or(0.0, |j| raw[ch][j]);
        }
    }
    NoiseModel {
        sigma,
        ref_long_edge,
        counts,
    }
}

// ------------------------------------------------- Runde 2: Schwachtextur

/// Blockkante in Proben (8 x 8 Proben je Block).
pub const WT_BLOCK: usize = 8;
/// Mindestproben eines Randblocks (halber Block).
const WT_MIN_BLOCK: u32 = (WT_BLOCK * WT_BLOCK / 2) as u32;
/// Std des 1D-B3-Detailfilters `x0 - B3 * x` fuer weisses Rauschen sigma 1:
/// sqrt(0,625^2 + 2*0,25^2 + 2*0,0625^2).
pub const WT_RESID_STD: f32 = 0.723_489_5;

/// Anteil der texturaermsten Bloecke je Klasse und Kanal (`N5_WT_Q`).
pub fn wt_q() -> f32 {
    std::env::var("N5_WT_Q")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.25)
}

/// Rohes Block-sigma mit mittlerem Y des Blocks (linear) je Klasse und Kanal
/// (Y, Cb, Cr) plus Proben je Klasse.
pub struct BlockStats {
    pub sigma: [[Vec<(f32, f32)>; 3]; CLASSES],
    pub counts: [usize; CLASSES],
}

#[derive(Clone, Copy, Default)]
struct BlockAcc {
    sum_y: f64,
    n: u32,
    /// Summe |r| je Kanal und Richtung (waagerecht, senkrecht, zwei Diagonalen).
    abs: [[f32; 4]; 3],
}

/// Block-Statistik der Schwachtextur-Schaetzung. Proben auf dem Raster
/// `2 + stride * i` (nur innen, alle Abgriffe +-2 liegen im Bild). Je Probe
/// und Kanal vier gerichtete Residuen `r = x0 - B3 * x` (1D-Stufe-1-Detail
/// entlang waagerecht, senkrecht, beiden Diagonalen); je Block 8 x 8 Proben
/// zaehlt die Richtung mit dem kleinsten mittleren |r| (Textur liegt meist
/// in einer Richtung, Rauschen in allen). Block-sigma = mittleres |r| *
/// sqrt(pi/2) / WT_RESID_STD. Klasse = Klasse des mittleren Y des Blocks.
/// 4 Threads ueber Blockzeilen, Ergebnis unabhaengig von der Aufteilung.
pub fn wt_blocks<F>(w: usize, h: usize, stride: u32, row: F) -> BlockStats
where
    F: Fn(usize, &mut Vec<[f32; 3]>) + Sync,
{
    let stride = stride.max(1) as usize;
    let xs: Vec<usize> = if w >= 5 {
        (2..w - 2).step_by(stride).collect()
    } else {
        Vec::new()
    };
    let ys: Vec<usize> = if h >= 5 {
        (2..h - 2).step_by(stride).collect()
    } else {
        Vec::new()
    };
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
                    let r0 = ys[sy0] - 2;
                    let r1 = ys[sy1 - 1] + 2;
                    let mut rows: Vec<Vec<[f32; 3]>> = Vec::with_capacity(r1 - r0 + 1);
                    for r in r0..=r1 {
                        let mut v = Vec::with_capacity(w);
                        row(r, &mut v);
                        rows.push(v);
                    }
                    let at = |x: usize, y: usize| rows[y - r0][x];
                    for (si, &y) in ys.iter().enumerate().take(sy1).skip(sy0) {
                        let brow = si / WT_BLOCK - br0;
                        for (sj, &x) in xs.iter().enumerate() {
                            let b = &mut part[brow * bcols + sj / WT_BLOCK];
                            let c = at(x, y);
                            b.sum_y += f64::from(c[0]);
                            b.n += 1;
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
        counts: [0; CLASSES],
    };
    let scale = (std::f32::consts::PI / 2.0).sqrt() / WT_RESID_STD;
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

/// Rohwert einer Klasse und eines Kanals: Median der texturaermsten
/// `ceil(q * n)` Block-sigmas (mindestens einer) und das mittlere Y dieser
/// Bloecke; (0, 0) bei leer.
pub fn wt_select(v: &mut [(f32, f32)], q: f32) -> (f32, f32) {
    if v.is_empty() {
        return (0.0, 0.0);
    }
    v.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let m = ((q * v.len() as f32).ceil() as usize).clamp(1, v.len());
    let y = v[..m].iter().map(|p| f64::from(p.1)).sum::<f64>() / m as f64;
    (v[m / 2].0, y as f32)
}

/// Rauschhuelle (Runde 2): Sensorrauschen (Poisson + Gauss, `var = a x + b`,
/// a, b >= 0) waechst hoechstens proportional zur Helligkeit, also
/// `sigma_k <= sigma_j * sqrt(x_k / x_j)` fuer jede dunklere gueltige Klasse
/// j >= 1 (Klasse 0 nicht als Quelle: Klemmung bei Schwarz drueckt ihr
/// sigma). Kappt Klassen, in denen auch die texturaermsten Bloecke noch
/// Textur tragen (Wiese im Licht). `N5_WT_CAP=0` schaltet ab.
fn noise_hull(
    raw: &mut [[f32; CLASSES]; 3],
    x: &[[f32; CLASSES]; 3],
    counts: &[usize; CLASSES],
    min_samples: usize,
) {
    if std::env::var("N5_WT_CAP").is_ok_and(|v| v == "0") {
        return;
    }
    for ch in 0..3 {
        for k in 2..CLASSES {
            if counts[k] < min_samples.max(1) || x[ch][k] <= 0.0 {
                continue;
            }
            let mut cap = f32::MAX;
            for j in 1..k {
                if counts[j] >= min_samples.max(1) && x[ch][j] > 0.0 && raw[ch][j] > 0.0 {
                    cap = cap.min(raw[ch][j] * (x[ch][k] / x[ch][j]).sqrt());
                }
            }
            raw[ch][k] = raw[ch][k].min(cap);
        }
    }
}

/// Korrektur der Auswahl-Verzerrung (Minimum ueber vier Richtungen, unterstes
/// Quantil): numerisch auf weissem Gauss-Rauschen sigma 1, 1024 x 1024, mit
/// derselben Schrittweite (benachbarte Residuen teilen bei Schrittweite 1
/// Pixel, die Streuung der Block-sigmas haengt davon ab), fester Seed;
/// Faktor = 1 / Schaetzung (Mittel der drei Kanaele). Je (q, Schrittweite)
/// einmal gerechnet und gemerkt.
pub fn wt_corr(q: f32, stride: u32) -> f32 {
    use std::sync::Mutex;
    static CACHE: Mutex<Vec<((u32, u32), f32)>> = Mutex::new(Vec::new());
    let key = (q.to_bits(), stride.max(1));
    if let Some((_, c)) = CACHE.lock().expect("cache").iter().find(|(k, _)| *k == key) {
        return *c;
    }
    const N: usize = 1024;
    let st = wt_blocks(N, N, stride, |r, out| {
        out.clear();
        let mut rng = crate::synth::Rng::new(0x5eed_0000 + r as u64);
        for _ in 0..N {
            out.push([rng.gauss() as f32, rng.gauss() as f32, rng.gauss() as f32]);
        }
    });
    let mut est = 0.0f32;
    let mut sig = st.sigma;
    let mut m = 0;
    for kl in sig.iter_mut() {
        for v in kl.iter_mut() {
            if !v.is_empty() {
                est += wt_select(v, q).0;
                m += 1;
            }
        }
    }
    let c = m as f32 / est;
    CACHE.lock().expect("cache").push((key, c));
    c
}

/// Modell aus der Block-Statistik: je Klasse und Kanal `wt_select * corr`.
pub fn model_from_blocks(
    st: &mut BlockStats,
    q: f32,
    corr: f32,
    min_samples: usize,
    ref_long_edge: u32,
) -> NoiseModel {
    let mut raw = [[0.0f32; CLASSES]; 3];
    let mut x = [[0.0f32; CLASSES]; 3];
    for k in 0..CLASSES {
        for ch in 0..3 {
            let (sg, y) = wt_select(&mut st.sigma[k][ch], q);
            raw[ch][k] = sg * corr;
            x[ch][k] = y;
        }
    }
    noise_hull(&mut raw, &x, &st.counts, min_samples);
    fill_classes(raw, st.counts, min_samples, ref_long_edge)
}

/// Schwachtextur-Schaetzung (Runde 2, Manuel A Punkt 2) auf einem RGB16-Bild.
pub fn estimate_noise_wt(img: &Rgb16Image, stride: u32, min_samples: usize, q: f32) -> NoiseModel {
    let corr = wt_corr(q, stride);
    let t = std::time::Instant::now();
    let mut st = wt_stats(img, stride);
    let t_collect = t.elapsed();
    let m = model_from_blocks(&mut st, q, corr, min_samples, img.width.max(img.height));
    if std::env::var("N5_PROFILE").is_ok() {
        println!(
            "[profile] estimate_noise_wt: Bloecke {:.1} ms, Auswahl {:.1} ms",
            t_collect.as_secs_f64() * 1e3,
            (t.elapsed() - t_collect).as_secs_f64() * 1e3
        );
    }
    m
}

pub fn wt_stats(img: &Rgb16Image, stride: u32) -> BlockStats {
    let lut = lin_lut_cached();
    let w = img.width as usize;
    wt_blocks(w, img.height as usize, stride, |r, out| {
        out.clear();
        let base = r * w * 3;
        for p in img.data[base..base + w * 3].chunks_exact(3) {
            out.push(rgb_to_ycbcr([
                lut[p[0] as usize],
                lut[p[1] as usize],
                lut[p[2] as usize],
            ]));
        }
    })
}

fn lin_lut_cached() -> &'static [f32] {
    static LUT: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    LUT.get_or_init(lin_lut)
}

/// Regler und Faktoren des Entrauschens.
#[derive(Debug, Clone, Copy)]
pub struct DnParams {
    pub nr: f32,
    pub nrc: f32,
    pub detail: f32,
    pub luma_gain: f32,
    pub chroma_gain: f32,
    pub detail_gain: f32,
    /// Runde 2: nicht-negative Garrote statt Soft-Threshold (`N5_SHRINK=soft`
    /// schaltet fuer Vergleiche zurueck).
    pub garrote: bool,
    /// Runde 2: kantengefuehrter Chroma-Schutz (Spec Punkt 5), Schwelle E0 der
    /// normierten Kantenstaerke; 0 = aus. Faktor der Chroma-Schwelle
    /// `1 - smoothstep(E0, 2 E0, E)`.
    pub cp_e0: f32,
}

/// `N5_CP_E0` (Standard 3; 0 schaltet den Chroma-Schutz ab).
pub fn cp_e0_from_env() -> f32 {
    std::env::var("N5_CP_E0")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3.0)
}

/// Rauschstd der Fuehrungsdifferenz `c_{i-1}(p + 2s e) - c_{i-1}(p - 2s e)`
/// (eine Achse) fuer weisses Rauschen sigma 1, Stufe i = 1..5, numerisch wie
/// `noise_factors` (c_0 = Bild, c_i = B3 mit Schritt 2^(i-1)).
pub fn guide_factors() -> [f64; LEVELS] {
    const N: usize = 257;
    let mut c = vec![0.0f64; N * N];
    c[(N / 2) * N + N / 2] = 1.0;
    let mut g = [0.0; LEVELS];
    for (i, gi) in g.iter_mut().enumerate() {
        let s = 1isize << i;
        let mut e = 0.0;
        for y in 0..N {
            for x in 0..N {
                let at = |xx: isize| {
                    if (0..N as isize).contains(&xx) {
                        c[y * N + xx as usize]
                    } else {
                        0.0
                    }
                };
                let d = at(x as isize + 2 * s) - at(x as isize - 2 * s);
                e += d * d;
            }
        }
        *gi = e.sqrt();
        // naechstes c_i = B3 (Schritt s) * c_{i-1}, separiert.
        let mut tmp = vec![0.0f64; N * N];
        for y in 0..N {
            for x in 0..N {
                let mut acc = 0.0;
                for (t, w) in B3.iter().enumerate() {
                    let xx = x as isize + (t as isize - 2) * s;
                    if (0..N as isize).contains(&xx) {
                        acc += f64::from(*w) * c[y * N + xx as usize];
                    }
                }
                tmp[y * N + x] = acc;
            }
        }
        let mut next = vec![0.0f64; N * N];
        for y in 0..N {
            for x in 0..N {
                let mut acc = 0.0;
                for (t, w) in B3.iter().enumerate() {
                    let yy = y as isize + (t as isize - 2) * s;
                    if (0..N as isize).contains(&yy) {
                        acc += f64::from(*w) * tmp[yy as usize * N + x];
                    }
                }
                next[y * N + x] = acc;
            }
        }
        c = next;
    }
    g
}

/// Schutzfaktor der Chroma-Schwelle aus der normierten Kantenstaerke E.
pub fn protect_factor(e: f32, e0: f32) -> f32 {
    if e0 <= 0.0 {
        return 1.0;
    }
    let t = ((e - e0) / e0).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Schwellenform aus der Umgebung: `N5_SHRINK=soft` = Runde 1, sonst Garrote.
pub fn garrote_from_env() -> bool {
    std::env::var("N5_SHRINK").map_or(true, |v| v != "soft")
}

/// (Luma-, Chroma-Faktor) der Stufe `level` (1..5): Schwelle = Faktor *
/// s_i(Klasse) aus der Stufentabelle (Runde 3: `s_i` = Rauschstd von d_i,
/// beim weissen Modell sigma * k_i). Luma: nr * LG * (i <= 2 ? 1 - DG *
/// detail : 1), Chroma: nrc * CG.
pub fn level_factors(p: &DnParams, level: usize) -> (f32, f32) {
    let det = if level <= 2 {
        1.0 - p.detail_gain * p.detail
    } else {
        1.0
    };
    (p.nr * p.luma_gain * det, p.nrc * p.chroma_gain)
}

fn soft(d: f32, t: f32) -> f32 {
    d.signum() * (d.abs() - t).max(0.0)
}

/// Nicht-negative Garrote `d * max(0, 1 - t^2/d^2)` = `d - t^2/d` fuer
/// |d| > t, sonst 0 (kein Teilen durch 0: |d| <= t faengt d = 0 ab).
pub fn garrote(d: f32, t: f32) -> f32 {
    if d.abs() <= t { 0.0 } else { d - t * t / d }
}

pub fn shrink(d: f32, t: f32, g: bool) -> f32 {
    if g { garrote(d, t) } else { soft(d, t) }
}

fn smooth(c: &[[f32; 3]], w: usize, h: usize, s: isize) -> Vec<[f32; 3]> {
    let mut tmp = vec![[0.0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            for (t, wt) in B3.iter().enumerate() {
                let xx = (x as isize + (t as isize - 2) * s).clamp(0, w as isize - 1) as usize;
                let v = c[y * w + xx];
                for i in 0..3 {
                    acc[i] += wt * v[i];
                }
            }
            tmp[y * w + x] = acc;
        }
    }
    let mut out = vec![[0.0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            for (t, wt) in B3.iter().enumerate() {
                let yy = (y as isize + (t as isize - 2) * s).clamp(0, h as isize - 1) as usize;
                let v = tmp[yy * w + x];
                for i in 0..3 {
                    acc[i] += wt * v[i];
                }
            }
            out[y * w + x] = acc;
        }
    }
    out
}

/// Starlet-Entrauschen auf der CPU (f32), Ausgabe sRGB 0..1.
pub fn denoise_cpu(img: &Img, table: &LevelTable, p: &DnParams) -> Img {
    let k = noise_factors();
    let gf = guide_factors();
    let (w, h) = (img.w, img.h);
    let mut c: Vec<[f32; 3]> = img
        .px
        .iter()
        .map(|q| {
            rgb_to_ycbcr([
                srgb_to_linear(q[0]),
                srgb_to_linear(q[1]),
                srgb_to_linear(q[2]),
            ])
        })
        .collect();
    let mut acc = vec![[0.0f32; 3]; w * h];
    let mut class_y = vec![0.0f32; w * h];
    for level in 1..=LEVELS {
        let s = 1isize << (level - 1);
        let next = smooth(&c, w, h, s);
        if level == 1 {
            for (cy, n) in class_y.iter_mut().zip(&next) {
                *cy = n[0];
            }
        }
        let (fl, fc) = level_factors(p, level);
        // Fuehrung normiert mit g_i * sigma_eq, sigma_eq = s_i / k_i (Runde 3).
        let g = (gf[level - 1] / k[level - 1]) as f32;
        let sigma = &table[level - 1];
        for i in 0..w * h {
            let yc = class_y[i];
            let sg = [
                sigma_at(&sigma[0], yc),
                sigma_at(&sigma[1], yc),
                sigma_at(&sigma[2], yc),
            ];
            let ty = fl * sg[0];
            let mut tb = fc * sg[1];
            let mut tr = fc * sg[2];
            if p.cp_e0 > 0.0 {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                let at = |xx: isize, yy: isize| {
                    c[yy.clamp(0, h as isize - 1) as usize * w
                        + xx.clamp(0, w as isize - 1) as usize]
                };
                let (l, r, u, d) = (
                    at(x - 2 * s, y),
                    at(x + 2 * s, y),
                    at(x, y - 2 * s),
                    at(x, y + 2 * s),
                );
                let mut e = 0.0f32;
                for ch in 0..3 {
                    if sg[ch] > 0.0 {
                        let dx = r[ch] - l[ch];
                        let dy = d[ch] - u[ch];
                        e = e.max((dx * dx + dy * dy).sqrt() / (g * sg[ch]));
                    }
                }
                let m = protect_factor(e, p.cp_e0);
                tb *= m;
                tr *= m;
            }
            let d = [
                c[i][0] - next[i][0],
                c[i][1] - next[i][1],
                c[i][2] - next[i][2],
            ];
            acc[i][0] += shrink(d[0], ty, p.garrote);
            acc[i][1] += shrink(d[1], tb, p.garrote);
            acc[i][2] += shrink(d[2], tr, p.garrote);
        }
        c = next;
    }
    let px = c
        .iter()
        .zip(&acc)
        .map(|(c5, a)| {
            let rgb = ycbcr_to_rgb([c5[0] + a[0], c5[1] + a[1], c5[2] + a[2]]);
            [
                linear_to_srgb(rgb[0]).clamp(0.0, 1.0),
                linear_to_srgb(rgb[1]).clamp(0.0, 1.0),
                linear_to_srgb(rgb[2]).clamp(0.0, 1.0),
            ]
        })
        .collect();
    Img { w, h, px }
}

// ------------------------------------------------- Runde 3: Stufenmodell

/// Rauschstd je Stufe, Kanal und Klasse: `[stufe][kanal][klasse]`, linear,
/// fuer die Aufloesung, auf der das Modell gilt (Runde 3, Manuel 1b).
pub type LevelTable = [[[f32; CLASSES]; 3]; LEVELS];

impl NoiseModel {
    /// Runde-2-Modell (weisses Rauschen) als Stufentabelle: `s_i = sigma * k_i`
    /// nach der Umrechnung auf `long_edge`.
    pub fn white_table(&self, long_edge: u32) -> LevelTable {
        let k = noise_factors();
        let s = self.scaled(long_edge);
        std::array::from_fn(|i| s.map(|row| row.map(|v| v * k[i] as f32)))
    }
}

/// Stufenmodell (Runde 3): `s` = Rauschstd von d_i je Stufe, Kanal und Klasse,
/// direkt auf texturarmen Bloecken gemessen (kein `sigma * k_i`), damit
/// raeumlich korreliertes Rauschen (Demosaik) stimmt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelModel {
    pub s: LevelTable,
    pub ref_long_edge: u32,
    pub counts: [usize; CLASSES],
}

impl LevelModel {
    /// Tabelle fuer ein Bild mit langer Kante `long_edge` (Box-Verkleinerung um
    /// `f = ref / long_edge`). Je Stufe j heisst `e_j = s_j / k_j` das
    /// gleichwertige weisse sigma, das Stufe j sieht. Stufe i des verkleinerten
    /// Bildes deckt das Band von Stufe `i + log2 f` des Originals; dort gilt
    /// weisses Rauschen `e / f`. Also `s'_i = e(i + log2 f) / f * k_i`, `e`
    /// linear zwischen den Stufen, ausserhalb 1..5 geklemmt. `f = 1` gibt `s`
    /// unveraendert; ein weisses Modell (`e_j` gleich) gibt `sigma / f * k_i`
    /// wie `NoiseModel::scaled`.
    pub fn scaled(&self, long_edge: u32) -> LevelTable {
        let k = noise_factors();
        let f = self.ref_long_edge as f32 / long_edge.max(1) as f32;
        let shift = f.log2();
        let mut out = [[[0.0f32; CLASSES]; 3]; LEVELS];
        for (i, lvl) in out.iter_mut().enumerate() {
            let j = (i as f32 + 1.0 + shift).clamp(1.0, LEVELS as f32);
            let j0 = j.floor() as usize;
            let j1 = (j0 + 1).min(LEVELS);
            let t = j - j0 as f32;
            for (ch, row) in lvl.iter_mut().enumerate() {
                for (c, v) in row.iter_mut().enumerate() {
                    let e0 = self.s[j0 - 1][ch][c] / k[j0 - 1] as f32;
                    let e1 = self.s[j1 - 1][ch][c] / k[j1 - 1] as f32;
                    *v = (e0 + (e1 - e0) * t) / f * k[i] as f32;
                }
            }
        }
        out
    }
}

/// Rand der Streifen (Zeilen): Reichweite c_4 (2 * (1+2+4+8) = 30) plus
/// Residuum der Stufe 5 (2 * 16 = 32).
pub const LV_MARGIN: usize = 62;
/// Blockzeilen je Streifen (Speicher je Thread gegen Randanteil).
pub const LV_STRIP_BLOCKS: usize = 32;
/// Ab Stufe 2 jede `LV_SUB`-te Probe je Achse (Runde 3, Laufzeit).
pub const LV_SUB: usize = 2;
/// Richtungen der Residuen: waagerecht, senkrecht, zwei Diagonalen.
const LV_DIRS: [(isize, isize); 4] = [(1, 0), (0, 1), (1, 1), (1, -1)];

#[derive(Clone, Copy, Default)]
struct LvAcc {
    sum_y: f64,
    n: u32,
    /// Proben je Stufe (ab Stufe 2 nur jede zweite Probe je Achse).
    nl: [u32; LEVELS],
    /// Summe |r| je Stufe, Kanal und Richtung.
    abs: [[[f32; 4]; 3]; LEVELS],
}

/// Blockwerte je Stufe, Klasse und Kanal: (Block-sigma, mittleres Y).
pub struct LevelStats {
    pub v: Vec<[[Vec<(f32, f32)>; 3]; CLASSES]>,
    pub counts: [usize; CLASSES],
}

/// Streifen-Zerlegung in Ebenen (planar, f32).
struct Planes {
    w: usize,
    rows: usize,
    p: [Vec<f32>; 3],
}

impl Planes {
    fn new() -> Planes {
        Planes {
            w: 0,
            rows: 0,
            p: [Vec::new(), Vec::new(), Vec::new()],
        }
    }
    fn resize(&mut self, w: usize, rows: usize) {
        self.w = w;
        self.rows = rows;
        for c in &mut self.p {
            c.resize(w * rows, 0.0);
        }
    }
}

/// B3-Glaettung mit Schritt `s`: waagerecht auf das Bild geklemmt, senkrecht
/// auf das Fenster (Fensterrand = Bildrand, sonst liegt der Fehler im Rand
/// `LV_MARGIN`, der nicht ausgewertet wird).
fn smooth_planes(cur: &Planes, tmp: &mut Planes, next: &mut Planes, s: usize) {
    let (w, rows) = (cur.w, cur.rows);
    tmp.resize(w, rows);
    next.resize(w, rows);
    for ch in 0..3 {
        let src = &cur.p[ch];
        let t = &mut tmp.p[ch];
        for r in 0..rows {
            let row = &src[r * w..(r + 1) * w];
            let out = &mut t[r * w..(r + 1) * w];
            let at = |x: isize| row[x.clamp(0, w as isize - 1) as usize];
            let lo = (2 * s).min(w);
            let hi = w.saturating_sub(2 * s).max(lo);
            for (x, o) in out.iter_mut().enumerate().take(lo) {
                let x = x as isize;
                let si = s as isize;
                *o = B3[0] * at(x - 2 * si)
                    + B3[1] * at(x - si)
                    + B3[2] * at(x)
                    + B3[3] * at(x + si)
                    + B3[4] * at(x + 2 * si);
            }
            for x in lo..hi {
                out[x] = B3[0] * row[x - 2 * s]
                    + B3[1] * row[x - s]
                    + B3[2] * row[x]
                    + B3[3] * row[x + s]
                    + B3[4] * row[x + 2 * s];
            }
            for (x, o) in out.iter_mut().enumerate().skip(hi) {
                let x = x as isize;
                let si = s as isize;
                *o = B3[0] * at(x - 2 * si)
                    + B3[1] * at(x - si)
                    + B3[2] * at(x)
                    + B3[3] * at(x + si)
                    + B3[4] * at(x + 2 * si);
            }
        }
        let t = &tmp.p[ch];
        let n = &mut next.p[ch];
        for r in 0..rows {
            let rr = |d: isize| {
                let q = (r as isize + d * s as isize).clamp(0, rows as isize - 1) as usize;
                &t[q * w..(q + 1) * w]
            };
            let (a, b, c, d, e) = (rr(-2), rr(-1), rr(0), rr(1), rr(2));
            let out = &mut n[r * w..(r + 1) * w];
            for x in 0..w {
                out[x] = B3[0] * a[x] + B3[1] * b[x] + B3[2] * c[x] + B3[3] * d[x] + B3[4] * e[x];
            }
        }
    }
}

/// `N5_LV_FULL=1`: Stufenmodell ohne Teilgitter (Vergleich).
fn lv_full_from_env() -> bool {
    std::env::var("N5_LV_FULL").is_ok_and(|v| v == "1")
}

/// Residuen der Stufe `level` an den Proben `ys` (Index ab `sy0`) aus den
/// Ebenen `pl` (Teilgitter-Faktor `g`: Ebenen-Koordinate = Bild / g, Zeile
/// relativ zu `r0`). Indizes auf die Ebene geklemmt (= Bild bzw. Fenster).
#[allow(clippy::too_many_arguments)]
fn accum_level(
    part: &mut [LvAcc],
    bcols: usize,
    br0: usize,
    xs: &[usize],
    ys: &[usize],
    sy0: usize,
    pl: &Planes,
    g: usize,
    r0: usize,
    level: usize,
) {
    let s = ((1usize << (level - 1)) / g) as isize;
    let (pw, ph) = (pl.w as isize, pl.rows as isize);
    // Runde 3: ab Stufe 2 nur jede zweite Probe je Achse (grobe Residuen sind
    // ueber mehrere Proben korreliert; Korrektur `level_corr` misst dasselbe).
    let m = if level == 1 { 1 } else { LV_SUB };
    let reach = 2 * s;
    let offs: [[isize; 4]; 4] = std::array::from_fn(|d| {
        let (dx, dy) = LV_DIRS[d];
        let o = (dy * pw + dx) * s;
        [-2 * o, -o, o, 2 * o]
    });
    for (i, &y) in ys.iter().enumerate() {
        let si = sy0 + i;
        if si % m != 0 {
            continue;
        }
        let brow = si / WT_BLOCK - br0;
        let py = ((y - r0) / g) as isize;
        for (sj, &x) in xs.iter().enumerate() {
            if sj % m != 0 {
                continue;
            }
            let px = (x / g) as isize;
            let b = &mut part[brow * bcols + sj / WT_BLOCK];
            let i0 = py * pw + px;
            if level == 1 {
                b.sum_y += f64::from(pl.p[0][i0 as usize]);
                b.n += 1;
            }
            b.nl[level - 1] += 1;
            let inner = px >= reach && px + reach < pw && py >= reach && py + reach < ph;
            for (di, &(dx, dy)) in LV_DIRS.iter().enumerate() {
                let (im2, im1, ip1, ip2) = if inner {
                    let o = &offs[di];
                    (
                        (i0 + o[0]) as usize,
                        (i0 + o[1]) as usize,
                        (i0 + o[2]) as usize,
                        (i0 + o[3]) as usize,
                    )
                } else {
                    let idx = |k: isize| {
                        let xx = (px + k * dx * s).clamp(0, pw - 1);
                        let yy = (py + k * dy * s).clamp(0, ph - 1);
                        (yy * pw + xx) as usize
                    };
                    (idx(-2), idx(-1), idx(1), idx(2))
                };
                let i0 = i0 as usize;
                for ch in 0..3 {
                    let c = &pl.p[ch];
                    let r = 0.625 * c[i0] - 0.25 * (c[im1] + c[ip1]) - 0.0625 * (c[im2] + c[ip2]);
                    b.abs[level - 1][ch][di] += r.abs();
                }
            }
        }
    }
}

/// c_1 (B3, Schritt 1) nur auf dem geraden Teilgitter: Spalten 0, 2, 4, ...,
/// Zeilen r0, r0 + 2, ... (r0 gerade). Waagerecht auf das Bild geklemmt,
/// senkrecht auf das Fenster.
fn decimate_c1(cur: &Planes, tmp: &mut Planes, sub: &mut Planes) {
    let (w, rows) = (cur.w, cur.rows);
    let sw = w.div_ceil(2);
    let srows = rows.div_ceil(2);
    tmp.resize(sw, rows);
    sub.resize(sw, srows);
    for ch in 0..3 {
        let src = &cur.p[ch];
        let t = &mut tmp.p[ch];
        for r in 0..rows {
            let row = &src[r * w..(r + 1) * w];
            let out = &mut t[r * sw..(r + 1) * sw];
            for (j, o) in out.iter_mut().enumerate() {
                let x = 2 * j as isize;
                let at = |d: isize| row[(x + d).clamp(0, w as isize - 1) as usize];
                *o =
                    B3[0] * at(-2) + B3[1] * at(-1) + B3[2] * at(0) + B3[3] * at(1) + B3[4] * at(2);
            }
        }
        let t = &tmp.p[ch];
        let n = &mut sub.p[ch];
        for rr in 0..srows {
            let r = 2 * rr as isize;
            let row = |d: isize| {
                let q = (r + d).clamp(0, rows as isize - 1) as usize;
                &t[q * sw..(q + 1) * sw]
            };
            let (a, b, c, d, e) = (row(-2), row(-1), row(0), row(1), row(2));
            let out = &mut n[rr * sw..(rr + 1) * sw];
            for x in 0..sw {
                out[x] = B3[0] * a[x] + B3[1] * b[x] + B3[2] * c[x] + B3[3] * d[x] + B3[4] * e[x];
            }
        }
    }
}

/// Block-Statistik des Stufenmodells. Proben, Bloecke und Klassen wie
/// `wt_blocks` (Raster `2 + stride * i`, 8 x 8 Proben, Klasse des mittleren
/// Y). Je Stufe i = 1..5 und Probe vier gerichtete Residuen von c_{i-1} mit
/// Schritt `s = 2^(i-1)`: `r = c(p) - B3 * c(p + k s e)`, k = -2..2 (Stufe 1
/// ist genau das Runde-2-Residuum). Block-Wert je Stufe und Kanal =
/// kleinstes mittleres |r| der vier Richtungen * sqrt(pi/2). Die Zerlegung
/// c_1..c_4 laeuft in Streifen von `LV_STRIP_BLOCKS` Blockzeilen mit Rand
/// `LV_MARGIN`, 4 Threads ueber Blockzeilen; Ergebnis unabhaengig von der
/// Aufteilung.
pub fn level_blocks<F>(w: usize, h: usize, stride: u32, row: F) -> LevelStats
where
    F: Fn(usize, &mut Vec<[f32; 3]>) + Sync,
{
    let stride = stride.max(1) as usize;
    let xs: Vec<usize> = if w >= 5 {
        (2..w - 2).step_by(stride).collect()
    } else {
        Vec::new()
    };
    let ys: Vec<usize> = if h >= 5 {
        (2..h - 2).step_by(stride).collect()
    } else {
        Vec::new()
    };
    let bcols = xs.len().div_ceil(WT_BLOCK);
    let brows = ys.len().div_ceil(WT_BLOCK);
    let mut blocks = vec![LvAcc::default(); bcols * brows];
    if bcols > 0 && brows > 0 {
        let per = brows.div_ceil(4).max(1);
        std::thread::scope(|sc| {
            for (ti, part) in blocks.chunks_mut(per * bcols).enumerate() {
                let (xs, ys, row) = (&xs, &ys, &row);
                sc.spawn(move || {
                    let br0 = ti * per;
                    let nbr = part.len() / bcols;
                    let (mut cur, mut tmp, mut next) =
                        (Planes::new(), Planes::new(), Planes::new());
                    let mut sub = Planes::new();
                    let mut line = Vec::with_capacity(w);
                    let mut sb = 0;
                    while sb < nbr {
                        let sb1 = (sb + LV_STRIP_BLOCKS).min(nbr);
                        let sy0 = (br0 + sb) * WT_BLOCK;
                        let sy1 = ((br0 + sb1) * WT_BLOCK).min(ys.len());
                        let r0 = ys[sy0].saturating_sub(LV_MARGIN);
                        let r1 = (ys[sy1 - 1] + LV_MARGIN).min(h - 1);
                        let rows = r1 - r0 + 1;
                        cur.resize(w, rows);
                        for r in 0..rows {
                            row(r0 + r, &mut line);
                            for (x, v) in line.iter().enumerate() {
                                cur.p[0][r * w + x] = v[0];
                                cur.p[1][r * w + x] = v[1];
                                cur.p[2][r * w + x] = v[2];
                            }
                        }
                        accum_level(part, bcols, br0, xs, &ys[sy0..sy1], sy0, &cur, 1, r0, 1);
                        if stride == 2 && !lv_full_from_env() {
                            // Runde 3: ab Stufe 2 sind alle Abgriffe gerade
                            // (Schritt 2^(i-1) >= 2, Proben auf geraden
                            // Koordinaten): c_1 nur auf dem geraden Teilgitter,
                            // dort Schritt s/2 (gleiche Werte, 1/4 der Pixel).
                            decimate_c1(&cur, &mut tmp, &mut next);
                            std::mem::swap(&mut sub, &mut next);
                            for level in 2..=LEVELS {
                                accum_level(
                                    part,
                                    bcols,
                                    br0,
                                    xs,
                                    &ys[sy0..sy1],
                                    sy0,
                                    &sub,
                                    2,
                                    r0,
                                    level,
                                );
                                if level < LEVELS {
                                    smooth_planes(&sub, &mut tmp, &mut next, 1 << (level - 2));
                                    std::mem::swap(&mut sub, &mut next);
                                }
                            }
                        } else {
                            for level in 2..=LEVELS {
                                smooth_planes(&cur, &mut tmp, &mut next, 1 << (level - 2));
                                std::mem::swap(&mut cur, &mut next);
                                accum_level(
                                    part,
                                    bcols,
                                    br0,
                                    xs,
                                    &ys[sy0..sy1],
                                    sy0,
                                    &cur,
                                    1,
                                    r0,
                                    level,
                                );
                            }
                        }
                        sb = sb1;
                    }
                });
            }
        });
    }
    let mut out = LevelStats {
        v: (0..LEVELS)
            .map(|_| std::array::from_fn(|_| std::array::from_fn(|_| Vec::new())))
            .collect(),
        counts: [0; CLASSES],
    };
    let scale = (std::f32::consts::PI / 2.0).sqrt();
    for b in &blocks {
        if b.n < WT_MIN_BLOCK {
            continue;
        }
        let y = (b.sum_y / f64::from(b.n)) as f32;
        let k = class_of(y);
        out.counts[k] += b.n as usize;
        for l in 0..LEVELS {
            if b.nl[l] == 0 {
                continue;
            }
            for ch in 0..3 {
                let m = b.abs[l][ch].iter().copied().fold(f32::MAX, f32::min);
                out.v[l][k][ch].push((m / b.nl[l] as f32 * scale, y));
            }
        }
    }
    out
}

/// Korrektur je Stufe: weisses Gauss-Rauschen sigma 1, 1024 x 1024, gleiche
/// Schrittweite, gleiche Auswahl (unterstes Quantil q, Median); Faktor so,
/// dass weisses Rauschen genau `k_i` ergibt (das Stufenmodell ist dann fuer
/// weisses Rauschen gleich dem Runde-2-Modell, Stufe 1 bitnah gleich).
pub fn level_corr(q: f32, stride: u32) -> [f32; LEVELS] {
    use std::sync::Mutex;
    type Entry = ((u32, u32), [f32; LEVELS]);
    static CACHE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    let key = (q.to_bits(), stride.max(1));
    if let Some((_, c)) = CACHE.lock().expect("cache").iter().find(|(k, _)| *k == key) {
        return *c;
    }
    const N: usize = 1024;
    let mut st = level_blocks(N, N, stride, |r, out| {
        out.clear();
        let mut rng = crate::synth::Rng::new(0x5eed_0000 + r as u64);
        for _ in 0..N {
            out.push([rng.gauss() as f32, rng.gauss() as f32, rng.gauss() as f32]);
        }
    });
    let k = noise_factors();
    let mut c = [0.0f32; LEVELS];
    for (l, cl) in c.iter_mut().enumerate() {
        let mut est = 0.0f32;
        let mut m = 0;
        for kl in st.v[l].iter_mut() {
            for v in kl.iter_mut() {
                if !v.is_empty() {
                    est += wt_select(v, q).0;
                    m += 1;
                }
            }
        }
        *cl = k[l] as f32 * m as f32 / est;
    }
    CACHE.lock().expect("cache").push((key, c));
    c
}

/// Stufenmodell aus der Block-Statistik: je Stufe wie Runde 2 (Auswahl,
/// Median, Korrektur, Rauschhuelle je Stufe, Nachbarklassen).
pub fn model_from_levels(
    st: &mut LevelStats,
    q: f32,
    corr: &[f32; LEVELS],
    min_samples: usize,
    ref_long_edge: u32,
) -> LevelModel {
    let mut s = [[[0.0f32; CLASSES]; 3]; LEVELS];
    for l in 0..LEVELS {
        let mut raw = [[0.0f32; CLASSES]; 3];
        let mut x = [[0.0f32; CLASSES]; 3];
        for k in 0..CLASSES {
            for ch in 0..3 {
                let (sg, y) = wt_select(&mut st.v[l][k][ch], q);
                raw[ch][k] = sg * corr[l];
                x[ch][k] = y;
            }
        }
        noise_hull(&mut raw, &x, &st.counts, min_samples);
        s[l] = fill_classes(raw, st.counts, min_samples, ref_long_edge).sigma;
    }
    LevelModel {
        s,
        ref_long_edge,
        counts: st.counts,
    }
}

pub fn level_stats(img: &Rgb16Image, stride: u32) -> LevelStats {
    let lut = lin_lut_cached();
    let w = img.width as usize;
    level_blocks(w, img.height as usize, stride, |r, out| {
        out.clear();
        let base = r * w * 3;
        for p in img.data[base..base + w * 3].chunks_exact(3) {
            out.push(rgb_to_ycbcr([
                lut[p[0] as usize],
                lut[p[1] as usize],
                lut[p[2] as usize],
            ]));
        }
    })
}

/// Stufenmodell (Runde 3, Manuel 1b) auf einem RGB16-Bild.
pub fn estimate_levels(img: &Rgb16Image, stride: u32, min_samples: usize, q: f32) -> LevelModel {
    let corr = level_corr(q, stride);
    let t = std::time::Instant::now();
    let mut st = level_stats(img, stride);
    let t_collect = t.elapsed();
    let m = model_from_levels(&mut st, q, &corr, min_samples, img.width.max(img.height));
    if std::env::var("N5_PROFILE").is_ok() {
        println!(
            "[profile] estimate_levels: Zerlegung+Bloecke {:.1} ms, Auswahl {:.1} ms",
            t_collect.as_secs_f64() * 1e3,
            (t.elapsed() - t_collect).as_secs_f64() * 1e3
        );
    }
    m
}

/// Orakel fuer die Pruefung: Std von d_i je Kanal ueber das Innere (Rand
/// `LV_MARGIN + 2`) eines Bildes (sRGB 0..1), auf dem nur Rauschen Struktur
/// hat (flache Faelle).
pub fn level_std_oracle(img: &Img) -> [[f64; 3]; LEVELS] {
    let (w, h) = (img.w, img.h);
    let mut c: Vec<[f32; 3]> = img
        .px
        .iter()
        .map(|q| {
            rgb_to_ycbcr([
                srgb_to_linear(q[0]),
                srgb_to_linear(q[1]),
                srgb_to_linear(q[2]),
            ])
        })
        .collect();
    let mut out = [[0.0f64; 3]; LEVELS];
    let m = LV_MARGIN + 2;
    for (l, o) in out.iter_mut().enumerate() {
        let next = smooth(&c, w, h, 1isize << l);
        let mut sum = [0.0f64; 3];
        let mut sq = [0.0f64; 3];
        let mut n = 0.0f64;
        for y in m..h.saturating_sub(m) {
            for x in m..w.saturating_sub(m) {
                let i = y * w + x;
                for ch in 0..3 {
                    let d = f64::from(c[i][ch] - next[i][ch]);
                    sum[ch] += d;
                    sq[ch] += d * d;
                }
                n += 1.0;
            }
        }
        for ch in 0..3 {
            let mean = sum[ch] / n.max(1.0);
            o[ch] = (sq[ch] / n.max(1.0) - mean * mean).max(0.0).sqrt();
        }
        c = next;
    }
    out
}
