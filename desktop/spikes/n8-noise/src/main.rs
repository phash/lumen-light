//! Spike N8 Task 1 (Wegwerf): korreliertes Rauschen in voller Aufloesung.
//!
//! Frage (Spec N8 „Korreliertes Rauschen in voller Aufloesung“): entrauscht
//! der Export (voller Render, `sigma · k_i` auf voller Quelle) sichtbar
//! schwaecher als die Proxy-Vorschau bei gleichen Reglern?
//!
//! Je Bild (drei High-ISO-RAWs verschiedener Kameras, hoechste ISO laut
//! `RawMeta.iso`), Luminanz 0,5 und 1,0, Detail 0,5, Farbe 0,5:
//! - (c) ohne Entrauschen (Proxy-Quelle bzw. volle Quelle),
//! - (a) Proxy-Vorpass (GPU, `proxy_long_edge(2560, 1.0)` wie die App bei
//!   voller Anzeige), Modell `estimate_noise(voll, 2)` per `scaled`,
//! - (b) Vorpass auf voller Quelle (GPU), danach `box_downscale` auf
//!   Proxy-Groesse,
//! - (b') wie (b), aber Stufenmodell mit Stufen-Huelle (`e_i = s_i/k_i` ab
//!   Stufe 3 auf `e_2` gedeckelt, Stufenmodell `estimate_levels(voll, 2)` aus
//!   dem N5-Spike). Die Produktions-GPU nimmt nur das weisse Modell, darum
//!   rechnet (b') die CPU-Referenz `starlet::denoise_cpu` (Kopie N5-Spike);
//!   zur Kontrolle laeuft (b) auch auf der CPU (Abweichung zur GPU im Log).
//!
//! Mass: Rausch-Std (Ebene je Block abgezogen) in 8 flachen 64²-Bloecken der
//! Proxy-Groesse, Y'/Cb/Cr aus sRGB-Werten, Einheit sRGB·255; dazu 1:1 in den
//! gleichen Bildbereichen der vollen Aufloesung. PNG-Ausschnitte und eine
//! Montage je Bild nach `OUT` (Standard `/tmp/n8-spike`).
//!
//! Aufruf: `n8-noise <korpus-ordner> [out]`.

#[allow(dead_code, clippy::all)]
mod starlet;
#[allow(dead_code, clippy::all)]
mod synth;

use std::path::{Path, PathBuf};
use std::time::Instant;

use lumen_core::adjustments::Adjustments;
use lumen_gpu::{DevelopParams, Developer, Gpu, NoiseModel, SourceTexture, estimate_noise};
use lumen_raw::{
    DecodeMode, DecoderRegistry, RawSource, Rgb16Image, TaskCx, box_downscale, decode,
    proxy_long_edge, read_meta,
};
use starlet::{DnParams, Img, LevelTable};

const BLOCK: usize = 64;
const FLAT_BLOCKS: usize = 8;
const CROP: usize = 512;
const NR_WERTE: [f64; 2] = [0.5, 1.0];
const DETAIL: f64 = 0.5;
const FARBE: f64 = 0.5;
const THREADS: usize = 6;

// ---------------------------------------------------------------- Auswahl

struct Kandidat {
    path: PathBuf,
    kamera: String,
    iso: u32,
}

fn auswahl(korpus: &Path) -> Vec<Kandidat> {
    let reg = DecoderRegistry::with_builtin();
    let cx = TaskCx::default();
    let mut alle: Vec<Kandidat> = Vec::new();
    let mut eintraege: Vec<PathBuf> = std::fs::read_dir(korpus)
        .expect("Korpus lesbar")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    eintraege.sort();
    for p in eintraege {
        let Ok(src) = RawSource::open(&p) else {
            continue;
        };
        let Ok(m) = read_meta(&src, &reg, &cx) else {
            println!("META FEHLT {}", p.display());
            continue;
        };
        let kamera = format!("{} {}", m.make, m.model);
        println!("meta {} kamera={kamera} iso={:?}", p.display(), m.iso);
        // Nikon HE/HE* dekodiert LibRaw nicht (UnsupportedCompression).
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name.contains("_HE") {
            continue;
        }
        if let Some(iso) = m.iso {
            alle.push(Kandidat {
                path: p,
                kamera,
                iso,
            });
        }
    }
    // Je Kamera die hoechste ISO, dann die drei hoechsten.
    alle.sort_by(|a, b| b.iso.cmp(&a.iso).then(a.path.cmp(&b.path)));
    let mut out: Vec<Kandidat> = Vec::new();
    for k in alle {
        if out.iter().all(|o| o.kamera != k.kamera) {
            out.push(k);
        }
    }
    out.truncate(3);
    out
}

// ---------------------------------------------------------------- Bilder

/// Bild in sRGB f32, RGB verschachtelt.
#[derive(Clone)]
struct Bild {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Bild {
    fn aus_rgb16(i: &Rgb16Image) -> Bild {
        let img = Img::from_rgb16(i);
        Bild {
            w: img.w,
            h: img.h,
            px: img.px,
        }
    }
    fn aus_rgba_f32(w: u32, h: u32, v: &[[f32; 4]]) -> Bild {
        Bild {
            w: w as usize,
            h: h as usize,
            px: v.iter().map(|p| [p[0], p[1], p[2]]).collect(),
        }
    }
    fn rgb16(&self) -> Rgb16Image {
        Img {
            w: self.w,
            h: self.h,
            px: self.px.clone(),
        }
        .to_rgb16()
    }
    fn verkleinert(&self, kante: u32) -> Bild {
        Bild::aus_rgb16(&box_downscale(&self.rgb16(), kante))
    }
}

fn rgba8_zu_rgb16(w: u32, h: u32, v: &[u8]) -> Rgb16Image {
    let data = v
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .map(|x| u16::from(x) * 257)
        .collect();
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

fn rgb16_zu_rgb8(i: &Rgb16Image) -> Vec<u8> {
    i.data
        .iter()
        .map(|&v| ((u32::from(v) + 128) / 257) as u8)
        .collect()
}

// ---------------------------------------------------------------- Mass

/// sRGB -> Y'CbCr (BT.709 auf sRGB-Werten), Einheit ·255.
fn ycc(p: [f32; 3]) -> [f64; 3] {
    let (r, g, b) = (f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    [
        y * 255.0,
        (b - y) / 1.8556 * 255.0,
        (r - y) / 1.5748 * 255.0,
    ]
}

/// Std je Kanal nach Abzug einer Ebene `a + b x + c y` (kleinste Quadrate).
fn block_std(b: &Bild, x0: usize, y0: usize, n: usize) -> [f64; 3] {
    let m = (n * n) as f64;
    let mitte = (n as f64 - 1.0) / 2.0;
    let sxx: f64 = (0..n).map(|i| (i as f64 - mitte).powi(2)).sum::<f64>() * n as f64;
    let mut out = [0.0; 3];
    for (ch, o) in out.iter_mut().enumerate() {
        let (mut s, mut sx, mut sy) = (0.0, 0.0, 0.0);
        for y in 0..n {
            for x in 0..n {
                let v = ycc(b.px[(y0 + y) * b.w + x0 + x])[ch];
                s += v;
                sx += v * (x as f64 - mitte);
                sy += v * (y as f64 - mitte);
            }
        }
        let (a, bx, by) = (s / m, sx / sxx, sy / sxx);
        let mut q = 0.0;
        for y in 0..n {
            for x in 0..n {
                let v = ycc(b.px[(y0 + y) * b.w + x0 + x])[ch];
                let r = v - a - bx * (x as f64 - mitte) - by * (y as f64 - mitte);
                q += r * r;
            }
        }
        *o = (q / m).sqrt();
    }
    out
}

/// RMS der Block-Std ueber alle Bloecke (`(x, y, n)`).
fn mass(b: &Bild, bloecke: &[(usize, usize, usize)]) -> [f64; 3] {
    let mut acc = [0.0; 3];
    for &(x, y, n) in bloecke {
        let s = block_std(b, x, y, n);
        for c in 0..3 {
            acc[c] += s[c] * s[c];
        }
    }
    acc.map(|v| (v / bloecke.len() as f64).sqrt())
}

/// Strukturmass eines Blocks: Rest-Std der 8x8-Zellmittel von Y' nach
/// Ebenenabzug (Rauschen zaehlt nur noch mit 1/8).
fn struktur(b: &Bild, x0: usize, y0: usize) -> Option<(f64, f64)> {
    let z = BLOCK / 8;
    let mut zellen = Bild {
        w: 8,
        h: 8,
        px: vec![[0.0; 3]; 64],
    };
    let mut y_sum = 0.0;
    for cy in 0..8 {
        for cx in 0..8 {
            let mut acc = [0.0f32; 3];
            for y in 0..z {
                for x in 0..z {
                    let p = b.px[(y0 + cy * z + y) * b.w + x0 + cx * z + x];
                    if p.iter().any(|&v| !(0.01..=0.98).contains(&v)) {
                        return None;
                    }
                    for c in 0..3 {
                        acc[c] += p[c];
                    }
                }
            }
            let n = (z * z) as f32;
            zellen.px[cy * 8 + cx] = acc.map(|v| v / n);
            y_sum += ycc(zellen.px[cy * 8 + cx])[0];
        }
    }
    let y_mittel = y_sum / 64.0 / 255.0;
    Some((block_std(&zellen, 0, 0, 8)[0], y_mittel))
}

/// 8 flachste Bloecke (Y' 0,12..0,88, ohne Clipping) und ein Strukturblock
/// (hoechstes Strukturmass, Y' 0,2..0,8) im Proxy, Raster 64, Rand 64.
fn bloecke_waehlen(p: &Bild) -> (Vec<(usize, usize)>, (usize, usize)) {
    let mut kand: Vec<(f64, f64, usize, usize)> = Vec::new();
    let mut y0 = BLOCK;
    while y0 + 2 * BLOCK <= p.h {
        let mut x0 = BLOCK;
        while x0 + 2 * BLOCK <= p.w {
            if let Some((s, ym)) = struktur(p, x0, y0) {
                kand.push((s, ym, x0, y0));
            }
            x0 += BLOCK;
        }
        y0 += BLOCK;
    }
    let mut flach: Vec<_> = kand
        .iter()
        .filter(|k| (0.12..=0.88).contains(&k.1))
        .copied()
        .collect();
    flach.sort_by(|a, b| a.0.total_cmp(&b.0));
    let flach: Vec<(usize, usize)> = flach.iter().take(FLAT_BLOCKS).map(|k| (k.2, k.3)).collect();
    let tex = kand
        .iter()
        .filter(|k| (0.2..=0.8).contains(&k.1))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|k| (k.2, k.3))
        .expect("Strukturblock");
    (flach, tex)
}

// ---------------------------------------------------------------- CPU-Starlet

fn dn(nr: f64) -> DnParams {
    DnParams {
        nr: nr as f32,
        nrc: FARBE as f32,
        detail: DETAIL as f32,
        luma_gain: lumen_gpu::denoise::DENOISE_LUMA_GAIN as f32,
        chroma_gain: lumen_gpu::denoise::DENOISE_CHROMA_GAIN as f32,
        detail_gain: lumen_gpu::denoise::DENOISE_DETAIL_GAIN as f32,
        garrote: true,
        cp_e0: lumen_gpu::denoise::DENOISE_GUIDE_E0 as f32,
    }
}

/// Weisse Tabelle (Produktion): `s_i = scaled(long_edge) · k_i`.
fn weisse_tabelle(m: &NoiseModel, lang: u32) -> LevelTable {
    let k = lumen_gpu::starlet_noise_factors();
    let s = m.scaled(lang);
    std::array::from_fn(|i| s.map(|row| row.map(|v| v * k[i] as f32)))
}

/// Stufen-Huelle (b'): Stufenmodell in voller Aufloesung, `e_i = s_i/k_i`
/// ab Stufe 3 auf `e_2` gedeckelt.
fn huellen_tabelle(lm: &starlet::LevelModel) -> LevelTable {
    let k = starlet::noise_factors();
    let mut t = lm.s;
    for i in 2..starlet::LEVELS {
        for ch in 0..3 {
            for cl in 0..starlet::CLASSES {
                let e2 = lm.s[1][ch][cl] / k[1] as f32;
                let ei = lm.s[i][ch][cl] / k[i] as f32;
                t[i][ch][cl] = ei.min(e2) * k[i] as f32;
            }
        }
    }
    t
}

/// Separabler B3-Schritt `s`, parallel ueber Zeilen.
fn glaetten(c: &[[f32; 3]], w: usize, h: usize, s: isize) -> Vec<[f32; 3]> {
    let b3 = starlet::B3;
    let mut tmp = vec![[0.0f32; 3]; w * h];
    let zeilen = h.div_ceil(THREADS);
    std::thread::scope(|sc| {
        for (ti, teil) in tmp.chunks_mut(zeilen * w).enumerate() {
            sc.spawn(move || {
                for (j, o) in teil.iter_mut().enumerate() {
                    let i = ti * zeilen * w + j;
                    let (x, y) = (i % w, i / w);
                    let mut acc = [0.0f32; 3];
                    for (t, wt) in b3.iter().enumerate() {
                        let xx = (x as isize + (t as isize - 2) * s).clamp(0, w as isize - 1);
                        let v = c[y * w + xx as usize];
                        for k in 0..3 {
                            acc[k] += wt * v[k];
                        }
                    }
                    *o = acc;
                }
            });
        }
    });
    let mut out = vec![[0.0f32; 3]; w * h];
    let tmp = &tmp;
    std::thread::scope(|sc| {
        for (ti, teil) in out.chunks_mut(zeilen * w).enumerate() {
            sc.spawn(move || {
                for (j, o) in teil.iter_mut().enumerate() {
                    let i = ti * zeilen * w + j;
                    let (x, y) = (i % w, i / w);
                    let mut acc = [0.0f32; 3];
                    for (t, wt) in b3.iter().enumerate() {
                        let yy = (y as isize + (t as isize - 2) * s).clamp(0, h as isize - 1);
                        let v = tmp[yy as usize * w + x];
                        for k in 0..3 {
                            acc[k] += wt * v[k];
                        }
                    }
                    *o = acc;
                }
            });
        }
    });
    out
}

/// `starlet::denoise_cpu` (N5-Spike, Runde-2/3-Form = Shader `denoise.wgsl`)
/// parallel ueber Zeilen; gleiche Formeln.
fn denoise_par(img: &Bild, table: &LevelTable, p: &DnParams) -> Bild {
    use starlet::*;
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
    let zeilen = h.div_ceil(THREADS);
    for level in 1..=LEVELS {
        let s = 1isize << (level - 1);
        let next = glaetten(&c, w, h, s);
        if level == 1 {
            for (cy, n) in class_y.iter_mut().zip(&next) {
                *cy = n[0];
            }
        }
        let (fl, fc) = level_factors(p, level);
        let g = (gf[level - 1] / k[level - 1]) as f32;
        let sigma = &table[level - 1];
        let (c_r, next_r, cls_r) = (&c, &next, &class_y);
        std::thread::scope(|sc| {
            for (ti, teil) in acc.chunks_mut(zeilen * w).enumerate() {
                sc.spawn(move || {
                    for (j, a) in teil.iter_mut().enumerate() {
                        let i = ti * zeilen * w + j;
                        let yc = cls_r[i];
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
                                c_r[yy.clamp(0, h as isize - 1) as usize * w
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
                        let dd = [
                            c_r[i][0] - next_r[i][0],
                            c_r[i][1] - next_r[i][1],
                            c_r[i][2] - next_r[i][2],
                        ];
                        a[0] += shrink(dd[0], ty, p.garrote);
                        a[1] += shrink(dd[1], tb, p.garrote);
                        a[2] += shrink(dd[2], tr, p.garrote);
                    }
                });
            }
        });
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
    Bild { w, h, px }
}

/// Differenzbild `a - b` (Werte duerfen negativ sein).
fn differenz(a: &Bild, b: &Bild) -> Bild {
    Bild {
        w: a.w,
        h: a.h,
        px: a
            .px
            .iter()
            .zip(&b.px)
            .map(|(p, q)| [p[0] - q[0], p[1] - q[1], p[2] - q[2]])
            .collect(),
    }
}

/// Mittel und Maximum |A-B| in sRGB·255 ueber alle Kanaele.
fn abweichung(a: &Bild, b: &Bild) -> (f64, f64) {
    let mut s = 0.0;
    let mut mx = 0.0f64;
    for (p, q) in a.px.iter().zip(&b.px) {
        for c in 0..3 {
            let d = f64::from((p[c] - q[c]).abs()) * 255.0;
            s += d;
            mx = mx.max(d);
        }
    }
    (s / (a.px.len() * 3) as f64, mx)
}

// ---------------------------------------------------------------- PNG

fn png_schreiben(path: &Path, w: usize, h: usize, rgb: &[u8]) {
    let f = std::fs::File::create(path).expect("PNG anlegen");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().expect("PNG-Kopf");
    wr.write_image_data(rgb).expect("PNG-Daten");
}

/// 512²-Ausschnitt (RGB8) um die Mitte `(cx, cy)`, ins Bild geklemmt.
fn ausschnitt(rgb: &[u8], w: usize, h: usize, cx: usize, cy: usize) -> Vec<u8> {
    let x0 = cx.saturating_sub(CROP / 2).min(w - CROP);
    let y0 = cy.saturating_sub(CROP / 2).min(h - CROP);
    let mut out = Vec::with_capacity(CROP * CROP * 3);
    for y in y0..y0 + CROP {
        out.extend_from_slice(&rgb[(y * w + x0) * 3..(y * w + x0 + CROP) * 3]);
    }
    out
}

/// Montage: Zeilen x Spalten aus 512²-Kacheln, 8 px weisse Fugen.
fn montage(path: &Path, zeilen: &[Vec<Vec<u8>>]) {
    let fuge = 8;
    let sp = zeilen[0].len();
    let w = sp * CROP + (sp - 1) * fuge;
    let h = zeilen.len() * CROP + (zeilen.len() - 1) * fuge;
    let mut out = vec![255u8; w * h * 3];
    for (zi, z) in zeilen.iter().enumerate() {
        for (si, k) in z.iter().enumerate() {
            let (x0, y0) = (si * (CROP + fuge), zi * (CROP + fuge));
            for y in 0..CROP {
                let d = ((y0 + y) * w + x0) * 3;
                out[d..d + CROP * 3].copy_from_slice(&k[y * CROP * 3..(y + 1) * CROP * 3]);
            }
        }
    }
    png_schreiben(path, w, h, &out);
}

// ---------------------------------------------------------------- Ablauf

fn params(nr: f64, model: Option<NoiseModel>) -> DevelopParams {
    let mut a = Adjustments::new_image();
    a.noise_reduction = nr;
    a.noise_reduction_color = if model.is_some() { FARBE } else { 0.0 };
    a.noise_reduction_detail = DETAIL;
    DevelopParams::from_adjustments(&a).with_noise(model)
}

fn fmt3(v: [f64; 3]) -> String {
    format!("{:.3} / {:.3} / {:.3}", v[0], v[1], v[2])
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let korpus = PathBuf::from(args.get(1).expect("Aufruf: n8-noise <korpus> [out]"));
    let out = PathBuf::from(args.get(2).map_or("/tmp/n8-spike", String::as_str));
    std::fs::create_dir_all(&out).expect("Ausgabeordner");

    let gpu = Gpu::headless().expect("GPU");
    println!(
        "Adapter: {} ({:?}, {} {})",
        gpu.adapter_info.name,
        gpu.adapter_info.backend,
        gpu.adapter_info.driver,
        gpu.adapter_info.driver_info
    );
    let dev = Developer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();

    let proxy_kante = proxy_long_edge(2560, 1.0);
    let wahl = auswahl(&korpus);
    for k in &wahl {
        println!(
            "GEWAEHLT {} ({}, ISO {})",
            k.path.display(),
            k.kamera,
            k.iso
        );
    }

    for k in &wahl {
        let stamm = k
            .path
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .replace(' ', "_");
        println!("\n=== {} ({}, ISO {}) ===", stamm, k.kamera, k.iso);
        let t = Instant::now();
        let (voll, _) = decode(&k.path, DecodeMode::Full).expect("Full-Decode");
        let lang = voll.width.max(voll.height);
        let proxy = box_downscale(&voll, proxy_kante);
        let f = f64::from(lang) / f64::from(proxy.width.max(proxy.height));
        println!(
            "voll {}x{}, proxy {}x{}, f {:.3}, Decode {:.0} ms",
            voll.width,
            voll.height,
            proxy.width,
            proxy.height,
            f,
            t.elapsed().as_secs_f64() * 1e3
        );
        let model = estimate_noise(&voll, 2);
        let lm = starlet::estimate_levels(&voll, 2, lumen_gpu::MIN_CLASS_SAMPLES, 0.25);
        println!("sigma_Y voll {:?}", model.sigma[0]);
        let kf = starlet::noise_factors();
        for (i, lvl) in lm.s.iter().enumerate() {
            let r: Vec<String> = (0..starlet::CLASSES)
                .map(|cl| {
                    let w = model.sigma[0][cl] * kf[i] as f32;
                    if w > 0.0 {
                        format!("{:.2}", lvl[0][cl] / w)
                    } else {
                        "-".into()
                    }
                })
                .collect();
            println!(
                "Stufe {} s_i/(sigma k_i) Y je Klasse: {}",
                i + 1,
                r.join(" ")
            );
        }
        let huelle = huellen_tabelle(&lm);
        let weiss_voll = weisse_tabelle(&model, lang);

        let c_proxy = Bild::aus_rgb16(&proxy);
        let c_voll = Bild::aus_rgb16(&voll);
        let (flach, tex) = bloecke_waehlen(&c_proxy);
        println!("flache Bloecke (Proxy, x,y): {flach:?}, Struktur {tex:?}");
        let b_proxy: Vec<(usize, usize, usize)> =
            flach.iter().map(|&(x, y)| (x, y, BLOCK)).collect();
        let n_voll = (BLOCK as f64 * f).round() as usize;
        let b_voll: Vec<(usize, usize, usize)> = flach
            .iter()
            .map(|&(x, y)| {
                (
                    ((x as f64 * f).round() as usize).min(c_voll.w - n_voll),
                    ((y as f64 * f).round() as usize).min(c_voll.h - n_voll),
                    n_voll,
                )
            })
            .collect();
        let m_c = mass(&c_proxy, &b_proxy);
        let m_c_voll = mass(&c_voll, &b_voll);
        println!("MESS {stamm} c  proxy {}", fmt3(m_c));
        println!("MESS {stamm} c  1:1   {}", fmt3(m_c_voll));

        let src_p = SourceTexture::upload(&gpu, &proxy).expect("Upload Proxy");
        let src_v = SourceTexture::upload(&gpu, &voll).expect("Upload voll");

        // Renders ohne Entrauschen (Spalte c).
        let r_c_p = dev
            .render_to_rgba8(&gpu, &src_p, &params(0.0, None))
            .expect("Render c Proxy");
        let rgb_c_p = rgb16_zu_rgb8(&rgba8_zu_rgb16(proxy.width, proxy.height, &r_c_p));
        let r_c_v = dev
            .render_to_rgba8(&gpu, &src_v, &params(0.0, None))
            .expect("Render c voll");
        let rgb_c_v = rgb16_zu_rgb8(&rgba8_zu_rgb16(voll.width, voll.height, &r_c_v));
        drop(r_c_v);

        let (pw, ph) = (proxy.width as usize, proxy.height as usize);
        let (vw, vh) = (voll.width as usize, voll.height as usize);
        let zf = (flach[0].0 + BLOCK / 2, flach[0].1 + BLOCK / 2);
        let zt = (tex.0 + BLOCK / 2, tex.1 + BLOCK / 2);
        let zu_voll = |z: (usize, usize)| ((z.0 as f64 * f) as usize, (z.1 as f64 * f) as usize);
        let mut zeilen_flach: Vec<Vec<Vec<u8>>> = Vec::new();
        let mut zeilen_tex: Vec<Vec<Vec<u8>>> = Vec::new();

        for nr in NR_WERTE {
            let tag = format!("nr{:02}", (nr * 10.0).round() as u32);
            let p = params(nr, Some(model));
            // (a) Proxy-Vorpass GPU.
            let t = Instant::now();
            let den_a = dev.__denoise_only(&gpu, &src_p, &p).expect("Vorpass Proxy");
            let a = Bild::aus_rgba_f32(proxy.width, proxy.height, &den_a);
            println!(
                "{tag} (a) GPU Proxy {:.0} ms",
                t.elapsed().as_secs_f64() * 1e3
            );
            dev.invalidate_caches();
            // (b) Vorpass voll GPU.
            let t = Instant::now();
            let den_b = dev.__denoise_only(&gpu, &src_v, &p).expect("Vorpass voll");
            let b = Bild::aus_rgba_f32(voll.width, voll.height, &den_b);
            drop(den_b);
            println!(
                "{tag} (b) GPU voll {:.0} ms",
                t.elapsed().as_secs_f64() * 1e3
            );
            dev.invalidate_caches();
            // Kontrolle CPU-Referenz gegen GPU (Proxy und voll, weisses Modell).
            let t = Instant::now();
            let a_cpu = denoise_par(&c_proxy, &weisse_tabelle(&model, proxy_kante), &dn(nr));
            let b_cpu = denoise_par(&c_voll, &weiss_voll, &dn(nr));
            let (am, ax) = abweichung(&a_cpu, &a);
            let (bm, bx) = abweichung(&b_cpu, &b);
            println!(
                "{tag} CPU-vs-GPU |A-B|*255: Proxy Mittel {am:.4} max {ax:.2}; voll Mittel {bm:.4} max {bx:.2} ({:.0} ms)",
                t.elapsed().as_secs_f64() * 1e3
            );
            // (b') Stufen-Huelle CPU.
            let t = Instant::now();
            let bh = denoise_par(&c_voll, &huelle, &dn(nr));
            println!(
                "{tag} (b') CPU voll {:.0} ms",
                t.elapsed().as_secs_f64() * 1e3
            );

            let b_d = b.verkleinert(proxy_kante);
            let bc_d = b_cpu.verkleinert(proxy_kante);
            let bh_d = bh.verkleinert(proxy_kante);
            let m_a = mass(&a, &b_proxy);
            let m_b = mass(&b_d, &b_proxy);
            let m_bc = mass(&bc_d, &b_proxy);
            let m_bh = mass(&bh_d, &b_proxy);
            let m_b11 = mass(&b, &b_voll);
            let m_bh11 = mass(&bh, &b_voll);
            println!("MESS {stamm} {tag} a   proxy {}", fmt3(m_a));
            println!("MESS {stamm} {tag} b   proxy {}", fmt3(m_b));
            println!("MESS {stamm} {tag} bC  proxy {}", fmt3(m_bc));
            println!("MESS {stamm} {tag} b'  proxy {}", fmt3(m_bh));
            println!("MESS {stamm} {tag} b   1:1   {}", fmt3(m_b11));
            println!("MESS {stamm} {tag} b'  1:1   {}", fmt3(m_bh11));
            let q = |x: [f64; 3], y: [f64; 3]| [x[0] / y[0], x[1] / y[1], x[2] / y[2]];
            // Entfernter Anteil: Std von (Variante - c) in denselben Bloecken,
            // unempfindlich gegen Reststruktur der Bloecke.
            let e_a = mass(&differenz(&a, &c_proxy), &b_proxy);
            let e_b = mass(&differenz(&b_d, &c_proxy), &b_proxy);
            let e_bh = mass(&differenz(&bh_d, &c_proxy), &b_proxy);
            println!("ENTF {stamm} {tag} a   proxy {}", fmt3(e_a));
            println!("ENTF {stamm} {tag} b   proxy {}", fmt3(e_b));
            println!("ENTF {stamm} {tag} b'  proxy {}", fmt3(e_bh));
            println!("QENT {stamm} {tag} b/a  {}", fmt3(q(e_b, e_a)));
            println!("QENT {stamm} {tag} b'/a {}", fmt3(q(e_bh, e_a)));
            println!("QUOT {stamm} {tag} b/a  {}", fmt3(q(m_b, m_a)));
            println!("QUOT {stamm} {tag} b'/a {}", fmt3(q(m_bh, m_a)));
            println!("QUOT {stamm} {tag} a/c  {}", fmt3(q(m_a, m_c)));
            println!("QUOT {stamm} {tag} b/c  {}", fmt3(q(m_b, m_c)));
            println!("QUOT {stamm} {tag} b'/c {}", fmt3(q(m_bh, m_c)));

            // Renders (Develop mit Standardreglern): a, b (GPU-Pipeline voll),
            // b' (CPU-Vorpass als Quelle, Entrauschen aus).
            let r_a = dev.render_to_rgba8(&gpu, &src_p, &p).expect("Render a");
            let rgb_a = rgb16_zu_rgb8(&rgba8_zu_rgb16(proxy.width, proxy.height, &r_a));
            dev.invalidate_caches();
            let r_b = dev.render_to_rgba8(&gpu, &src_v, &p).expect("Render b");
            let r_b16 = rgba8_zu_rgb16(voll.width, voll.height, &r_b);
            drop(r_b);
            dev.invalidate_caches();
            let src_bh = SourceTexture::upload(&gpu, &bh.rgb16()).expect("Upload b'");
            let r_bh = dev
                .render_to_rgba8(&gpu, &src_bh, &params(0.0, None))
                .expect("Render b'");
            drop(src_bh);
            let r_bh16 = rgba8_zu_rgb16(voll.width, voll.height, &r_bh);
            drop(r_bh);
            let rgb_b_d = rgb16_zu_rgb8(&box_downscale(&r_b16, proxy_kante));
            let rgb_bh_d = rgb16_zu_rgb8(&box_downscale(&r_bh16, proxy_kante));
            let rgb_b = rgb16_zu_rgb8(&r_b16);
            let rgb_bh = rgb16_zu_rgb8(&r_bh16);

            for (bereich, z, zeilen) in [
                ("flach", zf, &mut zeilen_flach),
                ("struktur", zt, &mut zeilen_tex),
            ] {
                let c_ = ausschnitt(&rgb_c_p, pw, ph, z.0, z.1);
                let a_ = ausschnitt(&rgb_a, pw, ph, z.0, z.1);
                let b_ = ausschnitt(&rgb_b_d, pw, ph, z.0, z.1);
                let bh_ = ausschnitt(&rgb_bh_d, pw, ph, z.0, z.1);
                for (n, d) in [("c", &c_), ("a", &a_), ("b", &b_), ("bh", &bh_)] {
                    png_schreiben(
                        &out.join(format!("{stamm}-{tag}-{bereich}-proxy-{n}.png")),
                        CROP,
                        CROP,
                        d,
                    );
                }
                let zv = zu_voll(z);
                for (n, d) in [("c", &rgb_c_v), ("b", &rgb_b), ("bh", &rgb_bh)] {
                    png_schreiben(
                        &out.join(format!("{stamm}-{tag}-{bereich}-voll-{n}.png")),
                        CROP,
                        CROP,
                        &ausschnitt(d, vw, vh, zv.0, zv.1),
                    );
                }
                zeilen.push(vec![c_, a_, b_, bh_]);
            }
        }
        let mut alle = zeilen_flach;
        alle.extend(zeilen_tex);
        montage(&out.join(format!("{stamm}-montage.png")), &alle);
        dev.invalidate_caches();
    }
}
