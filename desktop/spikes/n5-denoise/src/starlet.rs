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

/// Schaetzung wie Task 5: MAD/0,6745/k_1 je Klasse und Kanal; Klassen mit
/// weniger als `min_samples` Proben nehmen die naechste Klasse mit genug
/// Proben (Gleichstand: die dunklere), ganz ohne -> 0.
pub fn estimate_noise(img: &Rgb16Image, stride: u32, min_samples: usize) -> NoiseModel {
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

/// Regler und Faktoren des Entrauschens.
#[derive(Debug, Clone, Copy)]
pub struct DnParams {
    pub nr: f32,
    pub nrc: f32,
    pub detail: f32,
    pub luma_gain: f32,
    pub chroma_gain: f32,
    pub detail_gain: f32,
}

/// (Luma-, Chroma-Faktor) der Stufe `level` (1..5): Schwelle = Faktor *
/// sigma(Klasse). Luma: nr * LG * k_i * (i <= 2 ? 1 - DG * detail : 1).
pub fn level_factors(p: &DnParams, k: &[f64; LEVELS], level: usize) -> (f32, f32) {
    let ki = k[level - 1] as f32;
    let det = if level <= 2 {
        1.0 - p.detail_gain * p.detail
    } else {
        1.0
    };
    (p.nr * p.luma_gain * ki * det, p.nrc * p.chroma_gain * ki)
}

fn soft(d: f32, t: f32) -> f32 {
    d.signum() * (d.abs() - t).max(0.0)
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
pub fn denoise_cpu(img: &Img, sigma: &[[f32; CLASSES]; 3], p: &DnParams) -> Img {
    let k = noise_factors();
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
        let (fl, fc) = level_factors(p, &k, level);
        for i in 0..w * h {
            let yc = class_y[i];
            let ty = fl * sigma_at(&sigma[0], yc);
            let tb = fc * sigma_at(&sigma[1], yc);
            let tr = fc * sigma_at(&sigma[2], yc);
            let d = [
                c[i][0] - next[i][0],
                c[i][1] - next[i][1],
                c[i][2] - next[i][2],
            ];
            acc[i][0] += soft(d[0], ty);
            acc[i][1] += soft(d[1], tb);
            acc[i][2] += soft(d[2], tr);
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
