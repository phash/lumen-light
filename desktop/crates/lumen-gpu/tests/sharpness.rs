//! N7 Task 7a: Schaerfemessung `lumen_gpu::sharpness` (CPU) mit
//! synthetischen Bildern (festes Rauschen per eigenem xorshift) und dem
//! Korpus (`LUMEN_REQUIRE_FIXTURES`). Kalibrierwerte aus Task 1. N11 Task 8:
//! Urteil, Thread-Deckel und `judge_file`.

use std::path::{Path, PathBuf};

use lumen_gpu::sharpness::{
    SHARP_MIN_BLOCKS, SharpnessVerdict, judge_file, measure, measure_tile, measure_with_threads,
    verdict, verdict_stats,
};
use lumen_gpu::{
    EDGE_MIN, EDGE_RAND, HEAT_NO_STRUCTURE, NOISE_CLASSES, NoiseModel, SOBEL_NOISE_GAIN,
    SharpnessMap, Thresholds, class_of, estimate_noise,
};
use lumen_raw::{DecodeMode, DecoderRegistry, Rgb16Image, TaskCx, decode, testutil};

/// Lange Kante des Proxys (Pooling-Ziel wie in der App).
const PROXY_LONG: u32 = 2560;
/// Schrittweite der Rausch-Schaetzung wie App und Bench.
const NOISE_STRIDE: u32 = 2;
/// ISO-12800-Niveau: Modell-sigma x 8 (Task 1).
const ISO_12800_FAKTOR: f32 = 8.0;
/// Dekodierbare Korpusdateien (Manifest, Z6III HE/HE★ ausgenommen).
const KORPUS_ANZAHL: usize = 9;

// ---------------------------------------------------------------- Helfer

/// Deterministischer xorshift + Box-Muller (kein `rand`).
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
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
    fn gauss(&mut self) -> f32 {
        let (u1, u2) = (self.uni(), self.uni());
        ((-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()) as f32
    }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c >= 0.04045 {
        ((c + 0.055) / 1.055).powf(2.4)
    } else {
        c / 12.92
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

fn lin_zu_u16(y: f32) -> u16 {
    (linear_to_srgb(y).clamp(0.0, 1.0) * 65535.0).round() as u16
}

/// Graues Bild aus linearem Y je Pixel.
fn grau(w: u32, h: u32, mut f: impl FnMut(u32, u32) -> f32) -> Rgb16Image {
    let mut data = Vec::with_capacity(w as usize * h as usize * 3);
    for y in 0..h {
        for x in 0..w {
            let v = lin_zu_u16(f(x, y));
            data.extend_from_slice(&[v, v, v]);
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

/// Rauschmodell mit sigma_Y je Klasse (Cb/Cr 0) fuer lange Kante `long`.
fn modell(sigma_y: [f32; NOISE_CLASSES], long: u32) -> NoiseModel {
    NoiseModel {
        sigma: [sigma_y, [0.0; NOISE_CLASSES], [0.0; NOISE_CLASSES]],
        ref_long_edge: long,
    }
}

/// Mitte jeder Klasse als lineares Y.
fn klassen_mitte(k: usize) -> f32 {
    srgb_to_linear((k as f32 + 0.5) / NOISE_CLASSES as f32)
}

/// Anteil Kantenwerte (>= `EDGE_MIN`; `EDGE_RAND` zaehlt nicht).
fn kanten_anteil(m: &SharpnessMap) -> f64 {
    let n = m.edges.iter().filter(|v| **v >= EDGE_MIN).count();
    n as f64 / m.edges.len() as f64
}

/// Median der Heatmap-Bloecke mit Struktur.
fn heat_median(m: &SharpnessMap) -> Option<f32> {
    let mut v: Vec<f32> = m.heat.iter().copied().filter(|h| *h >= 0.0).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

fn wert(m: &SharpnessMap, x: u32, y: u32) -> u8 {
    m.edges[(y * m.edges_size[0] + x) as usize]
}

fn heat_block(m: &SharpnessMap, bx: u32, by: u32) -> f32 {
    m.heat[(by * m.heat_grid[0] + bx) as usize]
}

/// Senkrechte Stufe 0,2 -> 0,6 linear bei Spalte `kante`, optional
/// gaussgefiltert (sigma in Pixeln, in linearem Y), plus Rauschen sigma.
fn stufe(w: u32, h: u32, kante: u32, blur: f32, sigma: f32, seed: u64) -> Rgb16Image {
    let profil: Vec<f32> = (0..w)
        .map(|x| {
            let roh = |xx: i64| if xx >= i64::from(kante) { 0.6 } else { 0.2 };
            if blur <= 0.0 {
                return roh(i64::from(x));
            }
            let r = (4.0 * blur).ceil() as i64;
            let (mut acc, mut sum) = (0f32, 0f32);
            for t in -r..=r {
                let g = (-(t * t) as f32 / (2.0 * blur * blur)).exp();
                acc += g * roh(i64::from(x) + t);
                sum += g;
            }
            acc / sum
        })
        .collect();
    let mut rng = Rng::new(seed);
    grau(w, h, |x, _| profil[x as usize] + sigma * rng.gauss())
}

/// Fuegt weisses Rauschen in linearem RGB hinzu (je Kanal unabhaengig), so
/// dass Y je Klasse die Standardabweichung `sigma_y[k]` hat.
fn rauschen_dazu(img: &Rgb16Image, sigma_y: &[f32; NOISE_CLASSES], seed: u64) -> Rgb16Image {
    let lut: Vec<f32> = (0..=u16::MAX)
        .map(|v| srgb_to_linear(f32::from(v) / 65535.0))
        .collect();
    // sigma_Y = sqrt(wr² + wg² + wb²) · sigma_Kanal.
    let f = (0.2126f32 * 0.2126 + 0.7152 * 0.7152 + 0.0722 * 0.0722).sqrt();
    let mut rng = Rng::new(seed);
    let mut data = Vec::with_capacity(img.data.len());
    for px in img.data.as_chunks::<3>().0 {
        let l = px.map(|v| lut[usize::from(v)]);
        let y = 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2];
        let s = sigma_y[class_of(y)] / f;
        for v in l {
            data.push(lin_zu_u16(v + s * rng.gauss()));
        }
    }
    Rgb16Image {
        width: img.width,
        height: img.height,
        data,
    }
}

/// RAW -> 8 bit -> JPEG Qualitaet 90 (`image`-Crate) -> wieder 16 bit.
fn als_jpeg(img: &Rgb16Image) -> Rgb16Image {
    use image::ImageEncoder;
    let rgb8: Vec<u8> = img
        .data
        .iter()
        .map(|v| ((u32::from(*v) * 255 + 32767) / 65535) as u8)
        .collect();
    let mut buf = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90)
        .write_image(&rgb8, img.width, img.height, image::ExtendedColorType::Rgb8)
        .expect("JPEG schreiben");
    let dec = image::load_from_memory_with_format(&buf, image::ImageFormat::Jpeg)
        .expect("JPEG lesen")
        .to_rgb8();
    Rgb16Image {
        width: dec.width(),
        height: dec.height(),
        data: dec.as_raw().iter().map(|v| u16::from(*v) * 257).collect(),
    }
}

/// Korpusdatei; `None` (SKIP) nur ohne `LUMEN_REQUIRE_FIXTURES`.
fn korpus(name: &str) -> Option<PathBuf> {
    let p = testutil::fixture(name);
    assert!(
        p.is_some() || !testutil::require_fixtures(),
        "LUMEN_REQUIRE_FIXTURES: {name} fehlt"
    );
    p
}

fn voll(path: &Path) -> Rgb16Image {
    decode(path, DecodeMode::Full)
        .unwrap_or_else(|e| panic!("{}: Decode: {e}", path.display()))
        .0
}

fn messe_korpus(img: &Rgb16Image) -> SharpnessMap {
    measure(img, &estimate_noise(img, NOISE_STRIDE), PROXY_LONG)
}

// ---------------------------------------------------------------- Synthetisch

/// Kante mitten in Block 4 (Spalten 256..320), damit der Block an der
/// harten Kante mit 2 von 64 Spalten ueber `MIN_EDGE_FRACTION` liegt.
const KANTE_X: u32 = 288;

#[test]
fn harte_kante_gibt_maske() {
    let img = stufe(512, 512, KANTE_X, 0.0, 0.002, 1);
    let m = measure(&img, &modell([0.002; NOISE_CLASSES], 512), 256);
    assert_eq!(m.edges_size, [256, 256]);
    let kx = KANTE_X / 2;
    for y in 0..256 {
        let mut kante_da = false;
        for x in 0..256 {
            let v = wert(&m, x, y);
            if v >= EDGE_MIN {
                assert!(
                    x.abs_diff(kx) <= 1,
                    "Kantenwert {v} bei ({x},{y}), Kante bei Spalte {kx}"
                );
                kante_da = true;
            } else if v == EDGE_RAND {
                let l = x.checked_sub(1).map_or(0, |xl| wert(&m, xl, y));
                let r = if x + 1 < 256 { wert(&m, x + 1, y) } else { 0 };
                assert!(
                    l >= EDGE_MIN || r >= EDGE_MIN,
                    "EDGE_RAND bei ({x},{y}) nicht direkt links/rechts neben der Kante"
                );
            }
        }
        assert!(kante_da, "Zeile {y}: keine Kante");
    }
    let h = heat_block(&m, KANTE_X / 64, 2);
    assert!(h > 1.0, "harter Kantenblock ohne Heat-Wert: {h}");
}

// Ruling (Controller, Task 7a): nur das Heat-Kriterium. Die Kantenmaske ist
// rauschrelativ (K 7); die Schaerfe unterscheidet die Heatmap. Gemessen
// (testbox, 2026-12-15): Kantenanteil der weichen Stufe 2,46 %, Maskenwert
// bis 255 (Gradient/T ~ 5,9) - kein Pruefkriterium.
#[test]
fn weiche_kante_schwach_in_heatmap() {
    let modell = modell([0.002; NOISE_CLASSES], 512);
    let hart = measure(&stufe(512, 512, KANTE_X, 0.0, 0.002, 1), &modell, 256);
    let weich = measure(&stufe(512, 512, KANTE_X, 3.0, 0.002, 1), &modell, 256);
    eprintln!(
        "weiche Kante: Kantenanteil {:.4} % (nur Bericht)",
        kanten_anteil(&weich) * 100.0
    );
    let bx = KANTE_X / 64;
    for by in 0..weich.heat_grid[1] {
        let (h, w) = (heat_block(&hart, bx, by), heat_block(&weich, bx, by));
        assert!(
            w == HEAT_NO_STRUCTURE || w < h / 2.0,
            "Block ({bx},{by}): weich {w} nicht < hart {h} / 2"
        );
    }
}

#[test]
fn rauschen_ohne_kanten() {
    // Je Helligkeit eine flache Flaeche mit Rauschen, sigma ueber dem Boden.
    for (k, sigma) in [(1usize, 0.004f32), (3, 0.006), (6, 0.012)] {
        let mitte = klassen_mitte(k);
        let mut rng = Rng::new(0x5eed + k as u64);
        let img = grau(1536, 1024, |_, _| mitte + sigma * rng.gauss());
        let m = measure(&img, &modell([sigma; NOISE_CLASSES], 1536), 768);
        let anteil = kanten_anteil(&m);
        eprintln!("Klasse {k}: Kantenanteil {:.4} %", anteil * 100.0);
        assert!(anteil < 0.001, "Klasse {k}: Rauschen als Kante {anteil}");
    }
}

#[test]
fn flaeche_keine_struktur() {
    let img = grau(1024, 512, |x, _| 0.05 + 0.85 * x as f32 / 1023.0);
    let m = measure(&img, &modell([0.002; NOISE_CLASSES], 1024), 1024);
    assert_eq!(m.heat_grid, [16, 8]);
    assert_eq!(m.block_px, 64);
    for (i, h) in m.heat.iter().enumerate() {
        assert_eq!(*h, HEAT_NO_STRUCTURE, "Block {i}: {h}");
    }
}

#[test]
fn sigma_null_untergrenze() {
    // Leichter Verlauf in 8-Bit-Stufen (sRGB) plus eine Kante bei Spalte 700.
    let img = grau(1024, 512, |x, _| {
        let lin = 0.05 + 0.85 * x as f32 / 1023.0;
        let s8 = (linear_to_srgb(lin) * 255.0).round() / 255.0;
        let v = srgb_to_linear(s8);
        if x >= 700 { (v + 0.1).min(1.0) } else { v }
    });
    let m = measure(&img, &modell([0.0; NOISE_CLASSES], 1024), 1024);
    let mut treffer = 0;
    for y in 0..512 {
        for x in 0..1024 {
            if wert(&m, x, y) >= EDGE_MIN {
                assert!(x.abs_diff(700) <= 1, "Kantenwert bei ({x},{y})");
                treffer += 1;
            }
        }
    }
    assert!(treffer >= 512, "Kante fehlt: {treffer}");
}

#[test]
fn pooling_verliert_keine_1px_linie() {
    // Leicht schraege 1-px-Linie x = 2000 + y/4 in 6000x4000.
    let (w, h) = (6000u32, 4000u32);
    let linie = |y: u32| 2000 + y / 4;
    let img = grau(w, h, |x, y| if x == linie(y) { 0.6 } else { 0.2 });
    let m = measure(&img, &modell([0.002; NOISE_CLASSES], w), PROXY_LONG);
    let [ew, eh] = m.edges_size;
    assert_eq!(ew, PROXY_LONG);
    for oy in 0..eh {
        // Quellzeilen dieser Maskenzeile und ihre Linienspalten.
        let ys = (oy * h).div_ceil(eh)..((oy + 1) * h).div_ceil(eh);
        let ox_lo = (linie(ys.start) - 1) * ew / w;
        let ox_hi = (linie(ys.end - 1) + 1) * ew / w;
        let da = (ox_lo..=ox_hi).any(|ox| wert(&m, ox, oy) >= EDGE_MIN);
        assert!(da, "Maskenzeile {oy}: Linie fehlt bei {ox_lo}..={ox_hi}");
    }
}

#[test]
fn sobel_noise_gain_stimmt() {
    let n = 1024usize;
    let sigma = 0.01f64;
    let mut rng = Rng::new(0x50be1);
    let y: Vec<f64> = (0..n * n)
        .map(|_| 0.5 + sigma * f64::from(rng.gauss()))
        .collect();
    let at = |x: usize, yy: usize| y[yy * n + x];
    let (mut s, mut s2, mut cnt) = (0f64, 0f64, 0f64);
    for yy in 1..n - 1 {
        for x in 1..n - 1 {
            let gx = (at(x + 1, yy - 1) + 2.0 * at(x + 1, yy) + at(x + 1, yy + 1))
                - (at(x - 1, yy - 1) + 2.0 * at(x - 1, yy) + at(x - 1, yy + 1));
            let gy = (at(x - 1, yy + 1) + 2.0 * at(x, yy + 1) + at(x + 1, yy + 1))
                - (at(x - 1, yy - 1) + 2.0 * at(x, yy - 1) + at(x + 1, yy - 1));
            let g = (gx * gx + gy * gy).sqrt();
            s += g;
            s2 += g * g;
            cnt += 1.0;
        }
    }
    let std = (s2 / cnt - (s / cnt).powi(2)).sqrt();
    let gain = std / sigma;
    eprintln!("Sobel-Rauschgewinn gemessen {gain:.5}, Konstante {SOBEL_NOISE_GAIN}");
    let rel = (gain / f64::from(SOBEL_NOISE_GAIN) - 1.0).abs();
    assert!(rel <= 0.02, "Abweichung {:.3} %", rel * 100.0);
}

#[test]
fn linear_nicht_srgb() {
    // Dunkel: 0,02 -> 0,034 (Klasse 1, sigma 0,002); hell: 0,5 -> 0,57
    // (Klasse 5/6, sigma 0,01): gleicher linearer Kontrast/sigma = 7. Sobel
    // 4 x 7 sigma gegen T = 7 x 2,27 sigma -> Verhaeltnis ~1,76, also nicht
    // gesaettigt (Abschluss-Review R1 gpu-raw: vorher Kontrast 10, beide 255
    // und nur `>= EDGE_MIN` geprueft; eine Messung in sRGB bestand auch).
    let mut sig = [0.01f32; NOISE_CLASSES];
    sig[..3].fill(0.002);
    let mut rng = Rng::new(0x11);
    let img = grau(1024, 512, |x, _| {
        let (v, s) = match x {
            0..256 => (0.02, 0.002),
            256..512 => (0.034, 0.002),
            512..768 => (0.5, 0.01),
            _ => (0.57, 0.01),
        };
        v + s * rng.gauss()
    });
    let m = measure(&img, &modell(sig, 1024), 1024);
    let mut median = Vec::new();
    for kante in [256u32, 768] {
        let mut staerke: Vec<u8> = (0..512)
            .map(|y| {
                (kante - 1..=kante)
                    .map(|x| wert(&m, x, y))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        for (y, v) in staerke.iter().enumerate() {
            assert!(*v >= EDGE_MIN, "Kante {kante}, Zeile {y}: kein Kantenwert");
        }
        staerke.sort_unstable();
        median.push(staerke[staerke.len() / 2]);
    }
    let (dunkel, hell) = (median[0], median[1]);
    eprintln!("Kantenstaerke Median dunkel {dunkel}, hell {hell}");
    assert!(
        dunkel < 255 && hell < 255,
        "gesaettigt: dunkel {dunkel}, hell {hell}"
    );
    assert!(
        dunkel.abs_diff(hell) <= 10,
        "gleicher linearer Kontrast, ungleiche Staerke: dunkel {dunkel}, hell {hell}"
    );
}

/// Abschluss-Review R1 gpu-raw (Finding 4): `measure` und `measure_tile`
/// haengen nicht von der Thread-Zahl ab (Streifengrenzen beim Pooling, beim
/// Rand und in der Heatmap), bitgleich fuer 1, 2, 3, 5, 7 und 16 Threads.
#[test]
fn messung_unabhaengig_von_threads() {
    // Rechtecke mit Rauschen; Hoehe kein Vielfaches von HEAT_BLOCK_PX und
    // Pooling mit ungeradem Faktor, damit Streifen mitten in gepoolten
    // Zeilen enden.
    let (w, h) = (700u32, 650u32);
    let mut rng = Rng::new(0x7a11);
    let rechtecke: Vec<[u32; 4]> = (0..30)
        .map(|_| {
            let x = (rng.next_u64() % u64::from(w)) as u32;
            let y = (rng.next_u64() % u64::from(h)) as u32;
            [
                x,
                y,
                5 + (rng.next_u64() % 120) as u32,
                1 + (rng.next_u64() % 90) as u32,
            ]
        })
        .collect();
    let img = grau(w, h, |x, y| {
        let innen = rechtecke
            .iter()
            .filter(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
            .count();
        0.15 + 0.12 * innen as f32 + 0.004 * rng.gauss()
    });
    let noise = modell([0.004; NOISE_CLASSES], w);
    let fenster = [33, 61, 311, 257];
    let bits = |m: &SharpnessMap| m.heat.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    let (ref_m, ref_t) = lumen_gpu::sharpness::__with_threads(1, || {
        (
            measure(&img, &noise, 233),
            measure_tile(&img, fenster, &Thresholds::from_noise(&noise, w)),
        )
    });
    assert_eq!(ref_m.edges_size, [233, 216], "gepoolt");
    for n in [2usize, 3, 5, 7, 16] {
        let (m, t) = lumen_gpu::sharpness::__with_threads(n, || {
            (
                measure(&img, &noise, 233),
                measure_tile(&img, fenster, &Thresholds::from_noise(&noise, w)),
            )
        });
        assert!(m.edges == ref_m.edges, "{n} Threads: Kanten anders");
        assert_eq!(bits(&m), bits(&ref_m), "{n} Threads: Heatmap anders");
        assert!(t == ref_t, "{n} Threads: Kachel anders");
    }
}

#[test]
fn tile_wie_ganzes() {
    // Rechtecke mit Rauschen, 640x480.
    let (w, h) = (640u32, 480u32);
    let mut rng = Rng::new(0x7e57);
    let rechtecke: Vec<[u32; 4]> = (0..24)
        .map(|_| {
            let x = (rng.next_u64() % u64::from(w)) as u32;
            let y = (rng.next_u64() % u64::from(h)) as u32;
            let rw = 5 + (rng.next_u64() % 120) as u32;
            let rh = 5 + (rng.next_u64() % 120) as u32;
            [x, y, rw, rh]
        })
        .collect();
    let pegel: Vec<f32> = (0..24).map(|i| 0.05 + 0.035 * i as f32).collect();
    let img = grau(w, h, |x, y| {
        let mut v = 0.18;
        for (r, p) in rechtecke.iter().zip(&pegel) {
            if x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3] {
                v = *p;
            }
        }
        v + 0.003 * rng.gauss()
    });
    let th = Thresholds::from_noise(&modell([0.003; NOISE_CLASSES], w), w);
    let ganz = measure_tile(&img, [0, 0, w, h], &th);
    assert!(ganz.iter().any(|v| *v >= EDGE_MIN), "Testbild ohne Kanten");
    assert!(ganz.contains(&EDGE_RAND), "Testbild ohne Rand");
    // Ungepoolte Vollmaske von `measure` = `measure_tile` ueber das ganze Bild.
    let m = measure(&img, &modell([0.003; NOISE_CLASSES], w), w);
    assert_eq!(m.thresholds, th);
    assert!(m.edges == ganz, "measure (ungepoolt) != measure_tile ganz");
    for (name, win) in [
        ("mitte", [200, 150, 180, 120]),
        ("ecke", [0, 0, 100, 80]),
        ("rand", [w - 90, 200, 90, 100]),
        ("ecke unten rechts", [w - 101, h - 77, 101, 77]),
        ("oberer rand", [333, 0, 64, 1]),
    ] {
        let t = measure_tile(&img, win, &th);
        assert_eq!(t.len(), (win[2] * win[3]) as usize, "{name}: Groesse");
        let mut abw = 0usize;
        for r in 0..win[3] as usize {
            let a = (win[1] as usize + r) * w as usize + win[0] as usize;
            let g = &ganz[a..a + win[2] as usize];
            let k = &t[r * win[2] as usize..(r + 1) * win[2] as usize];
            abw += g.iter().zip(k).filter(|(x, y)| x != y).count();
        }
        assert_eq!(abw, 0, "{name} {win:?}: {abw} Abweichungen");
    }
}

/// 7a-Review: `edges_long_edge == 0` panikte (leere Maskenzeile); jetzt
/// gilt mindestens 1.
#[test]
fn pooling_ziel_null_wird_eins() {
    let img = grau(130, 70, |x, _| if x < 65 { 0.05 } else { 0.6 });
    let m = measure(&img, &modell([0.0; NOISE_CLASSES], 130), 0);
    assert_eq!(m.edges_size, [1, 1]);
    assert_eq!(m.edges.len(), 1);
    assert!(m.edges[0] >= EDGE_MIN, "Kante geht beim Pooling verloren");
}

/// 7a-Review: `wx + ww` lief ueber und liess ein Fenster ausserhalb der
/// Quelle durch (Release); jetzt die klare Meldung.
#[test]
#[should_panic(expected = "ausserhalb der Quelle")]
fn tile_fenster_ueberlauf_klare_meldung() {
    let img = grau(16, 16, |_, _| 0.2);
    let th = Thresholds {
        t: [1.0; NOISE_CLASSES],
    };
    let _ = measure_tile(&img, [u32::MAX - 1, 0, 2, 4], &th);
}

/// Wie `tile_fenster_ueberlauf_klare_meldung` fuer die Hoehe.
#[test]
#[should_panic(expected = "ausserhalb der Quelle")]
fn tile_fenster_ueberlauf_hoehe_klare_meldung() {
    let img = grau(16, 16, |_, _| 0.2);
    let th = Thresholds {
        t: [1.0; NOISE_CLASSES],
    };
    let _ = measure_tile(&img, [0, u32::MAX - 1, 4, 2], &th);
}

// ---------------------------------------------------------------- Korpus

#[test]
fn korpus_alle_dateien() {
    let text = std::fs::read_to_string(testutil::repo_path("tests-fixtures/manifest.json"))
        .expect("manifest.json lesbar");
    let json: serde_json::Value = serde_json::from_str(&text).expect("manifest.json gueltig");
    let mut geprueft = 0usize;
    for s in json["samples"].as_array().expect("samples") {
        let name = s["filename"].as_str().expect("filename");
        if !s["decodable"].as_bool().unwrap_or(true) {
            eprintln!("SKIP {name}: decodable=false");
            continue;
        }
        let Some(path) = korpus(name) else {
            continue;
        };
        let img = voll(&path);
        let m = messe_korpus(&img);
        let anteil = kanten_anteil(&m);
        eprintln!(
            "{name}: {}x{} Kantenanteil {:.2} %, Heat-Median {:?}",
            img.width,
            img.height,
            anteil * 100.0,
            heat_median(&m)
        );
        assert!(
            (0.10..=0.95).contains(&anteil),
            "{name}: Kantenanteil {:.2} % ausserhalb 10..95 %",
            anteil * 100.0
        );
        geprueft += 1;
    }
    if testutil::require_fixtures() {
        assert_eq!(geprueft, KORPUS_ANZAHL, "Anzahl gepruefter Dateien");
    }
}

#[test]
fn scharf_vor_unscharf() {
    let (Some(scharf), Some(unscharf)) = (
        korpus("Nikon_Z6III_lossless.NEF"),
        korpus("Nikon_1_S2_portrait.NEF"),
    ) else {
        return;
    };
    let mu = heat_median(&messe_korpus(&voll(&unscharf))).expect("unscharf ohne Struktur");
    let z6 = voll(&scharf);
    let noise = estimate_noise(&z6, NOISE_STRIDE);
    let ms = heat_median(&measure(&z6, &noise, PROXY_LONG)).expect("scharf ohne Struktur");
    let s12800 = noise.sigma[0].map(|v| v * ISO_12800_FAKTOR);
    let verrauscht = rauschen_dazu(&z6, &s12800, 0x0a11);
    drop(z6);
    let mr = heat_median(&messe_korpus(&verrauscht)).expect("verrauscht ohne Struktur");
    eprintln!("Heat-Median: Z6III {ms:.2}, Z6III ISO 12800 {mr:.2}, Nikon_1_S2 {mu:.2}");
    assert!(ms > mu, "scharf {ms} nicht > unscharf {mu}");
    assert!(mr > mu, "scharf verrauscht {mr} nicht > unscharf {mu}");
}

#[test]
fn jpeg_nur_kanten() {
    let Some(path) = korpus("Nikon_D7100.NEF") else {
        return;
    };
    let raw = voll(&path);
    let a_raw = kanten_anteil(&messe_korpus(&raw));
    let jpg = als_jpeg(&raw);
    drop(raw);
    let a_jpg = kanten_anteil(&messe_korpus(&jpg));
    eprintln!(
        "D7100 Kantenanteil RAW {:.2} %, JPEG Q90 {:.2} %",
        a_raw * 100.0,
        a_jpg * 100.0
    );
    assert!(
        (0.10..=0.95).contains(&a_jpg),
        "JPEG-Kantenanteil {:.2} %",
        a_jpg * 100.0
    );
    assert!(
        a_jpg <= a_raw + 0.05,
        "JPEG {:.2} % mehr als RAW {:.2} % + 5 Punkte",
        a_jpg * 100.0,
        a_raw * 100.0
    );
}

// ---------------------------------------------------------------- N11 Urteil

/// Schachbrett 0,2/0,6 (linear) mit Feldern `feld` px.
fn schachbrett(w: u32, h: u32, feld: u32) -> Rgb16Image {
    grau(w, h, |x, y| {
        if (x / feld + y / feld).is_multiple_of(2) {
            0.2
        } else {
            0.6
        }
    })
}

#[test]
fn urteil_harte_kanten_scharf() {
    let img = schachbrett(640, 480, 32);
    let m = measure(&img, &modell([0.002; NOISE_CLASSES], 640), 640);
    let s = verdict_stats(&m.heat, m.heat_grid);
    assert!(s.structured > 0);
    assert!(
        s.largest_cluster >= SHARP_MIN_BLOCKS,
        "groesster Bereich {}",
        s.largest_cluster
    );
    assert_eq!(verdict(&m), SharpnessVerdict::Sharp);
}

#[test]
fn urteil_flaeche_nicht_beurteilbar() {
    let img = grau(1024, 512, |x, _| 0.05 + 0.85 * x as f32 / 1023.0);
    let m = measure(&img, &modell([0.002; NOISE_CLASSES], 1024), 1024);
    assert_eq!(verdict(&m), SharpnessVerdict::Unknown);
}

#[test]
fn thread_deckel_gleiches_ergebnis() {
    let mut rng = Rng::new(0x5ca1);
    let basis = schachbrett(700, 650, 24);
    let img = rauschen_dazu(&basis, &[0.004; NOISE_CLASSES], rng.next_u64());
    let noise = modell([0.004; NOISE_CLASSES], 700);
    let voll = measure(&img, &noise, 233);
    for n in [1usize, 2, 3, 64] {
        assert!(
            measure_with_threads(&img, &noise, 233, n) == voll,
            "{n} Threads: anders als measure"
        );
    }
    // 0 gilt als 1.
    assert!(measure_with_threads(&img, &noise, 233, 0) == voll);
}

#[test]
fn judge_file_fehlende_datei_ist_fehler() {
    let registry = DecoderRegistry::with_builtin();
    let pfad = std::env::temp_dir().join(format!(
        "lumen-judge-fehlt-{}/gibt-es-nicht.NEF",
        std::process::id()
    ));
    let r = judge_file(&registry, &pfad, &TaskCx::default(), 2);
    assert!(r.is_err(), "fehlende Datei: {r:?}");
}

#[test]
fn judge_file_jpeg() {
    let dir = std::env::temp_dir().join(format!("lumen-judge-jpeg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("Temp-Ordner");
    let pfad = dir.join("schachbrett.jpg");
    let bild = image::RgbImage::from_fn(640, 480, |x, y| {
        let v = if (x / 32 + y / 32).is_multiple_of(2) {
            40
        } else {
            220
        };
        image::Rgb([v, v, v])
    });
    bild.save_with_format(&pfad, image::ImageFormat::Jpeg)
        .expect("JPEG schreiben");
    let registry = DecoderRegistry::with_builtin();
    let r = judge_file(&registry, &pfad, &TaskCx::default(), 2);
    let _ = std::fs::remove_dir_all(&dir);
    let j = r.expect("JPEG messbar");
    eprintln!("judge_file JPEG: {j:?}");
    assert_eq!(j.verdict, SharpnessVerdict::Sharp);
    assert!(j.stats.largest_cluster >= SHARP_MIN_BLOCKS);
    assert!(j.decode_ms >= 0.0 && j.noise_ms >= 0.0 && j.measure_ms >= 0.0);
}
