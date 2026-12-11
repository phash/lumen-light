//! `thumbs`: Vorschaubild-Pipeline je Format, ein Thread (Schaetzung G5,
//! Einzelbild = G3 ohne UI-Latenz): `RawSource::open` ->
//! `embedded_preview(&src, 400)` -> `decode_preview_rgba8` -> Box auf 400 ->
//! JPEG q85 (`image`). Nicht-RAW ohne eingebettete Vorschau: voller Decode
//! ueber `image`.

use std::path::Path;
use std::time::Instant;

use lumen_raw::{DecoderRegistry, RawSource, decode_preview_rgba8};

use crate::insert::ensure_bench_data;
use crate::{Res, max, mean, summary};

const KANTE: u32 = 400;

/// Flaechenmittel auf hoechstens `kante` lange Kante (RGBA8).
fn box_rgba8(w: u32, h: u32, px: &[u8], kante: u32) -> (u32, u32, Vec<u8>) {
    let lang = w.max(h);
    if lang <= kante {
        return (w, h, px.to_vec());
    }
    let ow = ((w as u64 * kante as u64) / lang as u64).max(1) as u32;
    let oh = ((h as u64 * kante as u64) / lang as u64).max(1) as u32;
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    for oy in 0..oh {
        let y0 = (oy as u64 * h as u64 / oh as u64) as u32;
        let y1 = (((oy + 1) as u64 * h as u64) / oh as u64).max(y0 as u64 + 1) as u32;
        for ox in 0..ow {
            let x0 = (ox as u64 * w as u64 / ow as u64) as u32;
            let x1 = (((ox + 1) as u64 * w as u64) / ow as u64).max(x0 as u64 + 1) as u32;
            let mut s = [0u32; 4];
            for y in y0..y1 {
                let zeile = &px[((y * w + x0) * 4) as usize..((y * w + x1) * 4) as usize];
                for p in zeile.chunks_exact(4) {
                    s[0] += p[0] as u32;
                    s[1] += p[1] as u32;
                    s[2] += p[2] as u32;
                    s[3] += p[3] as u32;
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((oy * ow + ox) * 4) as usize;
            for k in 0..4 {
                out[o + k] = ((s[k] + n / 2) / n) as u8;
            }
        }
    }
    (ow, oh, out)
}

fn jpeg_q85(w: u32, h: u32, rgba: &[u8]) -> Res<Vec<u8>> {
    let rgb: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut buf = Vec::with_capacity(64 * 1024);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 85).encode(
        &rgb,
        w,
        h,
        image::ExtendedColorType::Rgb8,
    )?;
    Ok(buf)
}

struct Zeit {
    open: f64,
    preview: f64,
    decode: f64,
    boxen: f64,
    jpeg: f64,
    total: f64,
    info: String,
}

fn ein_bild(reg: &DecoderRegistry, path: &Path) -> Res<Zeit> {
    let t0 = Instant::now();
    let src = RawSource::open(path)?;
    let t1 = Instant::now();
    let prev = reg.embedded_preview(&src, KANTE)?;
    let t2 = Instant::now();
    let (w, h, px, info) = match &prev {
        Some(p) => {
            let (w, h, px) = decode_preview_rgba8(p)?;
            (
                w,
                h,
                px,
                format!("Vorschau {}x{} -> {w}x{h}", p.width, p.height),
            )
        }
        None => {
            let img = image::load_from_memory(src.bytes())?.to_rgba8();
            let (w, h) = img.dimensions();
            (w, h, img.into_raw(), format!("ohne Vorschau, voll {w}x{h}"))
        }
    };
    let t3 = Instant::now();
    let (bw, bh, klein) = box_rgba8(w, h, &px, KANTE);
    let t4 = Instant::now();
    let jpeg = jpeg_q85(bw, bh, &klein)?;
    let t5 = Instant::now();
    let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e3;
    Ok(Zeit {
        open: ms(t0, t1),
        preview: ms(t1, t2),
        decode: ms(t2, t3),
        boxen: ms(t3, t4),
        jpeg: ms(t4, t5),
        total: ms(t0, t5),
        info: format!("{info}, 400er {bw}x{bh}, JPEG {} KB", jpeg.len() / 1024),
    })
}

pub fn run(runs: usize) -> Res<()> {
    let quellen = ensure_bench_data()?;
    let reg = DecoderRegistry::with_builtin();
    let mut mittel_runs = Vec::new();
    let mut max_runs = Vec::new();
    for lauf in 1..=runs {
        let mut totals = Vec::new();
        for q in &quellen {
            let name = q.file_name().unwrap_or_default().to_string_lossy();
            match ein_bild(&reg, q) {
                Ok(z) => {
                    if lauf == 1 || lauf == runs {
                        println!(
                            "[n6-spike] thumbs Lauf {lauf} {name}: {:.1} ms (open {:.1}, Vorschau {:.1}, Dekodieren {:.1}, Box {:.1}, JPEG {:.1}) {}",
                            z.total, z.open, z.preview, z.decode, z.boxen, z.jpeg, z.info
                        );
                    }
                    totals.push(z.total);
                }
                Err(e) => println!("[n6-spike] thumbs Lauf {lauf} {name}: FEHLER {e}"),
            }
        }
        let m = mean(&totals);
        println!(
            "[n6-spike] thumbs Lauf {lauf}: {} Bilder, Mittel {m:.1} ms, max {:.1} ms -> 5000/4 Worker {:.0} s",
            totals.len(),
            max(&totals),
            m * 5000.0 / 4.0 / 1e3
        );
        mittel_runs.push(m);
        max_runs.push(max(&totals));
    }
    summary("thumb_mittel_ms", "ms", &mittel_runs, false);
    summary(
        "thumb_einzel_max_ms (G3-Schaetzung)",
        "ms",
        &max_runs,
        false,
    );
    let g5: Vec<f64> = mittel_runs.iter().map(|m| m * 5000.0 / 4.0 / 1e3).collect();
    summary("g5_schaetzung_s (Mittel x 5000 / 4)", "s", &g5, false);
    Ok(())
}
