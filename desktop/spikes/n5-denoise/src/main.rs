//! Spike N5 Task 1 (Wegwerf): Starlet-Entrauschen auf der UHD 630 messen.
//!
//! Aufruf ueber `desktop/scripts/n5-spike.sh <modus> ...`:
//! - `factors`: k_1..k_5 numerisch.
//! - `quality --baseline`: Bilateral (nr 1) auf den synthetischen Faellen.
//! - `quality --sigma`: Genauigkeit der MAD-Schaetzung, MIN_CLASS_SAMPLES.
//! - `quality --grid --xy <dB>`: Kalibrier-Raster (CPU), Auswahl, GPU-Pruefung.
//! - `quality --check <LG> <CG> <DG> --xy <dB>`: eine Kombination, CPU + GPU.
//! - `perf <datei>`: Zeiten auf Proxy (2560) und Ziehbild (1280), Compute-
//!   Variante, CPU-Schaetzung, Speicher.
//! - `raw --iso <dateien>`: ISO je Datei ueber libraw-sys.
//! - `raw <datei> <ordner>`: Sicht-Ausgaben (1024er-Quelle) als PNG + RGBA.
//! - `cmp <ordner-a> <ordner-b>`: Abweichung der RGBA-Ausgaben (Treiber).
//!
//! - `sigma-raw <dateien>` (Runde 2): sigma Streifenbild und RAW-Proxys,
//!   Runde-1-MAD gegen Schwachtextur-Schaetzung.
//!
//! Faktoren per Umgebung ueberschreibbar: `N5_LG`, `N5_CG`, `N5_DG`,
//! `N5_MIN_SAMPLES` (Runde 2: Standard 8000).
//! Runde 2 (Manuel A): `N5_SHRINK=soft` (sonst Garrote), `N5_EST=mad` (sonst
//! Schwachtextur), `N5_WT_Q` (0,25), `N5_WT_CAP=0` (Rauschhuelle aus),
//! `N5_CP_E0` (Chroma-Schutz, 3; 0 = aus), Raster `N5_GRID_LG/CG/DG`.
//! Runde 3 (Manuel 1b/2a): Stufenmodell (`starlet::estimate_levels`, sigma je
//! Stufe, Klasse und Kanal) per `N5_MODEL=levels`; Standard ist seit Task 1d
//! (Manuel a, 2026-12-05) wieder das Runde-2-Modell (sigma * k_i), auch fuer
//! die GPU-Zeiten in `perf`; `N5_SYN_STRIDE` (1) Schrittweite der synthetischen Modelle;
//! `N5_LV_FULL=1` Stufenmodell ohne Teilgitter; `quality --levels` prueft das
//! Stufenmodell gegen das Orakel (Std von d_i). Variante B = sRGB-Position von
//! Y(c_1) als R16Float, Stufentabelle je Stufe im Uniform (8 x vec4).

mod bilateral;
mod gpu;
mod metrics;
mod starlet;
mod synth;

use std::path::Path;
use std::time::Instant;

use lumen_core::adjustments::Adjustments;
use lumen_gpu::{DevelopParams, Developer, Gpu, GpuTimer, SourceTexture, output_size};
use lumen_raw::{DecodeMode, box_downscale, drag_proxy_long_edge};

use gpu::{Denoiser, Scratch, Stamps, level_uniforms};
use starlet::{CLASSES, DnParams, Img, LevelTable, estimate_noise, noise_factors};
use synth::Kind;

const SETS_JSON: &str = include_str!("../../../../tests-fixtures/goldens/sets.json");
/// Wie `measure.rs::PROXY_LONG_EDGE`.
const PROXY_LONG_EDGE: u32 = 2560;
const RUNS: usize = 5;
const FRAMES: usize = 50;
const WARMUP: usize = 5;
const SIGHT_EDGE: u32 = 1024;
/// Runde 2: lange Kante des Ziehbilds beim Ziehen an Entrauschen-Reglern.
const DENOISE_DRAG_EDGE: u32 = 960;

fn env_f32(name: &str, default: f32) -> f32 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Komma-Liste aus der Umgebung (Raster der Runde 2), sonst `default`.
fn env_list(name: &str, default: &[f32]) -> Vec<f32> {
    std::env::var(name)
        .ok()
        .map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| default.to_vec())
}

fn min_samples() -> usize {
    std::env::var("N5_MIN_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8000)
}

fn gains() -> (f32, f32, f32) {
    (
        env_f32("N5_LG", 3.0),
        env_f32("N5_CG", 3.0),
        env_f32("N5_DG", 0.8),
    )
}

fn dn(nr: f32, nrc: f32, detail: f32, g: (f32, f32, f32)) -> DnParams {
    DnParams {
        nr,
        nrc,
        detail,
        luma_gain: g.0,
        chroma_gain: g.1,
        detail_gain: g.2,
        garrote: starlet::garrote_from_env(),
        cp_e0: starlet::cp_e0_from_env(),
    }
}

/// p-Perzentil nach naechstem Rang (wie `measure.rs::percentile`).
fn percentile(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let rank = ((p / 100.0) * s.len() as f64).ceil() as usize;
    s[rank.clamp(1, s.len()) - 1]
}

fn set_adjustments(id: &str) -> Adjustments {
    let sets: serde_json::Value = serde_json::from_str(SETS_JSON).expect("sets.json");
    let s = sets
        .as_array()
        .and_then(|a| a.iter().find(|s| s["id"] == id))
        .unwrap_or_else(|| panic!("Set {id} fehlt"));
    serde_json::from_value(s["adjustments"].clone()).expect("adjustments")
}

/// Frame-Set `detail` aus Plan Task 8: `frame_adjustments` + 7c2/7d/7e.
fn detail_adjustments() -> Adjustments {
    let mut a = set_adjustments("combo-pv2");
    a.vibrance = 0.3;
    a.hsl = set_adjustments("hsl-mix").hsl;
    a.tone_curve = set_adjustments("curve-s").tone_curve;
    a.highlight_recovery = 0.5;
    a.sharpness = 0.5;
    a.local_contrast = 0.4;
    a.noise_reduction = 0.4;
    a
}

const DETAIL_MARKER: &str = "// N5: 7c2. Highlight-Recovery, 7d. Sharpening, 7e. Local Contrast.";

/// Kosten-Attrappe der Detail-Stufen im Develop (Plan Task 1 Schritt 7):
/// 7c2 als Pixelrechnung, 4 Loads (bilineare Cache-Interpolation) + 25 Loads
/// (direkter Pfad), Schaerfen und lokaler Kontrast. Gelesen wird Bindung 1
/// (hier `denoised`, Rgba16Float) statt des Rgba32Float-Caches; beide Pfade
/// zugleich statt entweder/oder (konservativ).
const DETAIL_DUMMY: &str = r"
  {
    let clipped = step(vec3<f32>(0.94), c);
    let n_cl = clipped.r + clipped.g + clipped.b;
    if (n_cl > 0.5 && n_cl < 2.5) {
      let unc = c * (1.0 - clipped);
      let refv = (unc.r + unc.g + unc.b) / max(0.001, 3.0 - n_cl);
      c = mix(c, mix(c, vec3<f32>(refv), clipped), 0.5);
    }
    let dims_f = vec2<f32>(textureDimensions(src_tex));
    let mx = vec2<i32>(textureDimensions(src_tex)) - 1;
    let xy = src_uv * dims_f - 0.5;
    let fl = floor(xy);
    let i0 = vec2<i32>(fl);
    let fr = xy - fl;
    let q00 = textureLoad(src_tex, clamp(i0, vec2<i32>(0), mx), 0);
    let q10 = textureLoad(src_tex, clamp(i0 + vec2<i32>(1, 0), vec2<i32>(0), mx), 0);
    let q01 = textureLoad(src_tex, clamp(i0 + vec2<i32>(0, 1), vec2<i32>(0), mx), 0);
    let q11 = textureLoad(src_tex, clamp(i0 + vec2<i32>(1, 1), vec2<i32>(0), mx), 0);
    let cache = mix(mix(q00, q10, fr.x), mix(q01, q11, fr.x), fr.y);
    var yb = 0.0;
    var ws = 0.0;
    for (var oy = -2; oy <= 2; oy++) {
      for (var ox = -2; ox <= 2; ox++) {
        let w = exp(-f32(ox * ox + oy * oy) / 4.5);
        yb += luminance(textureLoad(src_tex, clamp(i0 + vec2<i32>(ox, oy), vec2<i32>(0), mx), 0).rgb) * w;
        ws += w;
      }
    }
    yb /= ws;
    let hf = src.rgb - cache.rgb;
    c = clamp(c + hf * 0.5 * 1.5, vec3<f32>(0.0), vec3<f32>(1.0));
    let gy = mix(cache.a, yb, 0.5);
    let ysrc = luminance(src.rgb);
    let d_y = ysrc - gy;
    let lc_gain = 0.4 * LOCAL_CONTRAST_GAIN;
    let y_curr = luminance(c);
    if (y_curr > 1e-4 && ysrc + d_y * lc_gain > 0.0) {
      c = clamp(c * ((y_curr + d_y * lc_gain) / y_curr), vec3<f32>(0.0), vec3<f32>(1.0));
    }
  }
";

/// N4-Develop als spezifische Variante `develop-m0-t0-l0` (wie die Bench-
/// Serie `core`) plus Detail-Attrappe.
fn spike_develop_wgsl() -> String {
    let mut s = lumen_gpu::shader::develop_wgsl();
    for (alt, neu) in [
        (
            "override MASK_STAGE: bool = true;",
            "override MASK_STAGE: bool = false;",
        ),
        (
            "override TCA_STAGE: bool = true;",
            "override TCA_STAGE: bool = false;",
        ),
        (
            "override LENS_STAGE: bool = true;",
            "override LENS_STAGE: bool = false;",
        ),
        (DETAIL_MARKER, DETAIL_DUMMY),
    ] {
        assert!(s.contains(alt), "Develop-WGSL ohne {alt}");
        s = s.replace(alt, neu);
    }
    s
}

fn headless() -> Gpu {
    let gpu = Gpu::headless().expect("GPU");
    let i = &gpu.adapter_info;
    println!(
        "[gpu] {} ({:?}, {}, {})",
        i.name, i.backend, i.driver, i.driver_info
    );
    gpu
}

fn gpu_denoise(gpu: &Gpu, den: &Denoiser, img: &Img, table: &LevelTable, p: &DnParams) -> Img {
    let src = SourceTexture::upload(gpu, &img.to_rgb16()).expect("upload");
    let sc = Scratch::new(gpu, img.w as u32, img.h as u32, false);
    den.write_levels(gpu, &level_uniforms(table, p));
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    den.encode_fragment(gpu, &mut enc, &src.view, &sc, None, false, None);
    gpu.queue.submit([enc.finish()]);
    let px = gpu::read_rgba16f(gpu, &sc.denoised.texture, sc.w, sc.h)
        .into_iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    Img {
        w: img.w,
        h: img.h,
        px,
    }
}

// ---------------------------------------------------------------- quality

#[derive(Debug, Clone)]
struct Quality {
    flat_gain: f64,
    chroma_rest: f64,
    edge_growth: f64,
    halo: f64,
    stripes: f64,
    fringe: f64,
    corr_gain: f64,
    shadow_sat_gain: f64,
    drift: f64,
}

fn evaluate(cases: &[synth::Case], mut den: impl FnMut(&synth::Case) -> Img) -> Quality {
    let mut q = Quality {
        flat_gain: f64::MAX,
        chroma_rest: 0.0,
        edge_growth: 0.0,
        halo: 0.0,
        stripes: 0.0,
        fringe: 0.0,
        corr_gain: f64::MAX,
        shadow_sat_gain: f64::MAX,
        drift: 0.0,
    };
    for c in cases {
        let out = den(c);
        match c.kind {
            Kind::Flat => {
                q.flat_gain = q
                    .flat_gain
                    .min(metrics::luma_gain(&c.clean, &c.noisy, &out));
                q.chroma_rest = q.chroma_rest.max(metrics::chroma_rest(&c.noisy, &out));
            }
            Kind::FlatCorr => {
                q.corr_gain = q
                    .corr_gain
                    .min(metrics::luma_gain(&c.clean, &c.noisy, &out));
            }
            Kind::Edge => {
                let e = metrics::edge(&c.clean, &out);
                q.edge_growth = e.growth;
                q.halo = e.halo;
            }
            Kind::ColorEdge => q.fringe = metrics::color_fringe(&c.clean, &out),
            Kind::Stripes => q.stripes = metrics::stripes(&c.clean, &out),
            Kind::Shadow | Kind::Saturated => {
                q.shadow_sat_gain = q
                    .shadow_sat_gain
                    .min(metrics::luma_gain(&c.clean, &c.noisy, &out));
                q.drift = q.drift.max(metrics::hue_drift(&c.clean, &out));
            }
        }
    }
    q
}

/// (Name, Wert, Grenze, true = Wert >= Grenze gefordert).
fn criteria(q: &Quality, xy: f64) -> Vec<(&'static str, f64, f64, bool)> {
    vec![
        ("X_Y luma_gain_flat_dB", q.flat_gain, xy, true),
        ("X_C chroma_rest_%", q.chroma_rest, 20.0, false),
        ("Y edge_growth_%", q.edge_growth, 20.0, false),
        ("Z halo_255", q.halo, 2.0, false),
        ("W stripes_%", q.stripes, 70.0, true),
        ("V fringe_255", q.fringe, 2.0, false),
        // Task 1d (Manuel a): korreliertes Rauschen >= X_Y/3 statt X_Y/2.
        ("corr_gain_dB", q.corr_gain, xy / 3.0, true),
        ("shadow_sat_gain_dB", q.shadow_sat_gain, xy - 1.0, true),
        ("drift_255", q.drift, 1.0, false),
    ]
}

/// Kleinster relativer Abstand zu den Grenzen (negativ = verletzt).
fn margin(q: &Quality, xy: f64) -> f64 {
    criteria(q, xy)
        .iter()
        .map(|(_, v, lim, ge)| {
            if *ge {
                (v - lim) / lim.abs()
            } else {
                (lim - v) / lim.abs()
            }
        })
        .fold(f64::MAX, f64::min)
}

fn print_quality(tag: &str, q: &Quality, xy: f64) {
    for (name, v, lim, ge) in criteria(q, xy) {
        let ok = if ge { v >= lim } else { v <= lim };
        println!(
            "[{tag}] {name}: {v:.3} ({} {lim:.3}) {}",
            if ge { ">=" } else { "<=" },
            if ok { "ok" } else { "VERLETZT" }
        );
    }
}

fn arg_value(args: &[String], key: &str) -> Option<f64> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
}

/// Task 1d (Manuel a): Runde-2-Modell (sigma * k_i) ist Standard,
/// `N5_MODEL=levels` = Stufenmodell der Runde 3. Schrittweite
/// `N5_SYN_STRIDE` (Standard 1).
fn white_model() -> bool {
    !std::env::var("N5_MODEL").is_ok_and(|v| v == "levels")
}

fn syn_stride() -> u32 {
    std::env::var("N5_SYN_STRIDE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
}

fn table_of(img: &lumen_raw::Rgb16Image, stride: u32) -> LevelTable {
    let edge = img.width.max(img.height);
    if white_model() {
        estimate_noise(img, stride, min_samples()).white_table(edge)
    } else {
        starlet::estimate_levels(img, stride, min_samples(), starlet::wt_q()).s
    }
}

fn model_of(c: &synth::Case) -> LevelTable {
    table_of(&c.noisy.to_rgb16(), syn_stride())
}

fn quality(args: &[String]) {
    let cases = synth::cases();
    if args.iter().any(|a| a == "--baseline") {
        let mut flat = Vec::new();
        for c in &cases {
            let out = bilateral::bilateral_cpu(&c.noisy, 1.0);
            let g = metrics::luma_gain(&c.clean, &c.noisy, &out);
            println!(
                "[baseline] bilateral nr=1 {}: luma_gain {g:.3} dB, chroma_rest {:.1} %",
                c.name,
                metrics::chroma_rest(&c.noisy, &out)
            );
            if c.kind == Kind::Flat {
                flat.push(g);
            }
        }
        let min = flat.iter().copied().fold(f64::MAX, f64::min);
        let q = evaluate(&cases, |c| bilateral::bilateral_cpu(&c.noisy, 1.0));
        println!("[baseline] bilateral nr=1 Flaechen min luma_gain {min:.3} dB");
        println!(
            "[baseline] Startregel X_Y = {min:.3} + 2 = {:.3} dB",
            min + 2.0
        );
        print_quality("baseline-bilateral", &q, min + 2.0);
        return;
    }
    if args.iter().any(|a| a == "--sigma") {
        sigma_study();
        return;
    }
    if args.iter().any(|a| a == "--diag") {
        diag(&cases);
        return;
    }
    if args.iter().any(|a| a == "--levels") {
        levels_study(&cases);
        return;
    }
    let xy = arg_value(args, "--xy").expect("--xy <dB> fehlt");
    let models: Vec<LevelTable> = cases.iter().map(model_of).collect();
    let run_cpu = |p: DnParams| {
        let mut i = 0;
        evaluate(&cases, |c| {
            let out = starlet::denoise_cpu(&c.noisy, &models[i], &p);
            i += 1;
            out
        })
    };
    let chosen: (f32, f32, f32) = if args.iter().any(|a| a == "--grid") {
        let mut best: Option<((f32, f32, f32), f64)> = None;
        println!(
            "[grid] LG CG DG | luma_gain chroma_rest edge_growth halo stripes fringe corr shadow_sat drift | margin"
        );
        for lg in env_list("N5_GRID_LG", &[2.0, 2.5, 3.0, 3.5, 4.0]) {
            for &cg in &env_list("N5_GRID_CG", &[3.0, 4.0, 5.0, 6.0]) {
                for &dg in &env_list("N5_GRID_DG", &[0.6, 0.8, 0.9]) {
                    let q = run_cpu(dn(0.6, 0.8, 0.5, (lg, cg, dg)));
                    let m = margin(&q, xy);
                    println!(
                        "[grid] {lg} {cg} {dg} | {:.2} {:.1} {:.1} {:.2} {:.1} {:.2} {:.2} {:.2} {:.2} | {m:.3}{}",
                        q.flat_gain,
                        q.chroma_rest,
                        q.edge_growth,
                        q.halo,
                        q.stripes,
                        q.fringe,
                        q.corr_gain,
                        q.shadow_sat_gain,
                        q.drift,
                        if m >= 0.0 { " ok" } else { "" }
                    );
                    if m >= 0.0 && best.is_none_or(|(_, bm)| m > bm) {
                        best = Some(((lg, cg, dg), m));
                    }
                }
            }
        }
        match best {
            Some((g, m)) => {
                println!(
                    "[grid] gewaehlt LG {} CG {} DG {} (Abstand {m:.3})",
                    g.0, g.1, g.2
                );
                g
            }
            None => {
                println!("[grid] KEINE Kombination erfuellt alle Zielwerte");
                return;
            }
        }
    } else {
        let pos = args
            .iter()
            .position(|a| a == "--check")
            .expect("--grid oder --check");
        let f = |i: usize| args[pos + i].parse::<f32>().expect("Faktor");
        (f(1), f(2), f(3))
    };
    let p = dn(0.6, 0.8, 0.5, chosen);
    let q_cpu = run_cpu(p);
    print_quality("cpu", &q_cpu, xy);
    let gpu = headless();
    let den = Denoiser::new(&gpu);
    let mut i = 0;
    let mut maxdiff = 0.0f64;
    let q_gpu = evaluate(&cases, |c| {
        let out = gpu_denoise(&gpu, &den, &c.noisy, &models[i], &p);
        let cpu = starlet::denoise_cpu(&c.noisy, &models[i], &p);
        maxdiff = maxdiff.max(metrics::diff(&out, &cpu).0);
        i += 1;
        out
    });
    print_quality("gpu", &q_gpu, xy);
    println!("[gpu] max |GPU - CPU| ueber alle Faelle: {maxdiff:.3}/255");
    // Rauschfreie Bilder: Abweichung <= 1/255 bei allen Reglern (Spec Tests).
    let mut flat_max = 0.0f64;
    for c in cases.iter().filter(|c| c.kind != Kind::Stripes) {
        for (nr, nrc, det) in [(0.5, 0.5, 0.0), (1.0, 1.0, 1.0), (1.0, 1.0, 0.0)] {
            let pp = dn(nr, nrc, det, chosen);
            let m = table_of(&c.clean.to_rgb16(), syn_stride());
            let clean16 = Img::from_rgb16(&c.clean.to_rgb16());
            let out = gpu_denoise(&gpu, &den, &clean16, &m, &pp);
            flat_max = flat_max.max(metrics::diff(&out, &clean16).0);
        }
    }
    println!("[gpu] rauschfrei max |Delta| {flat_max:.3}/255 (Soll <= 1)");
    // Monotonie Luma (Reststd) und Detail.
    let flat = &cases[2];
    let mut prev = f64::MAX;
    for nr in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let out = starlet::denoise_cpu(&flat.noisy, &models[2], &dn(nr, 0.0, 0.5, chosen));
        let g = metrics::luma_psnr(&flat.clean, &out);
        let rest = 10f64.powf(-g / 10.0);
        println!(
            "[mono] nr {nr}: Luma-MSE {rest:.3e}{}",
            if rest > prev { " STEIGT" } else { "" }
        );
        prev = rest;
    }
}

/// Ursachen-Diagnose nach einem Raster ohne Treffer (nur Bericht).
fn diag(cases: &[synth::Case]) {
    let by = |n: &str| cases.iter().find(|c| c.name == n).expect("Fall");
    let ce = by("color-edge");
    let m = model_of(ce);
    println!("[diag] Farbkante Modell s_1 Cb {:?}", m[0][1]);
    println!("[diag] Farbkante Modell s_1 Cr {:?}", m[0][2]);
    println!(
        "[diag] Farbsaum ohne Entrauschen (verrauscht): {:.2}/255",
        metrics::color_fringe(&ce.clean, &ce.noisy)
    );
    for (nr, nrc, cg) in [
        (0.0f32, 0.0f32, 3.0f32),
        (0.6, 0.0, 3.0),
        (0.0, 0.8, 3.0),
        (0.0, 0.8, 2.0),
        (0.0, 0.8, 1.5),
        (0.0, 0.8, 1.0),
        (0.0, 0.8, 0.5),
        (0.0, 0.4, 3.0),
        (0.0, 0.2, 3.0),
    ] {
        let p = dn(nr, nrc, 0.5, (3.0, cg, 0.8));
        let out = starlet::denoise_cpu(&ce.noisy, &m, &p);
        // Chroma-Rest auf der grauen Flaeche 0,18 mit denselben Reglern.
        let f = by("flat-0.18");
        let fo = starlet::denoise_cpu(&f.noisy, &model_of(f), &p);
        println!(
            "[diag] nr {nr} nrc {nrc} CG {cg}: Farbsaum {:.2}/255, Chroma-Rest (flat-0.18) {:.1} %",
            metrics::color_fringe(&ce.clean, &out),
            metrics::chroma_rest(&f.noisy, &fo)
        );
    }
    // Farbsaum je Spalte (nrc 0,8, CG 3): wo liegt die Abweichung?
    let out = starlet::denoise_cpu(&ce.noisy, &m, &dn(0.0, 0.8, 0.5, (3.0, 3.0, 0.8)));
    for x in 120..136 {
        let col = |img: &Img| {
            let (mut cb, mut cr) = (0.0, 0.0);
            for y in 32..224 {
                let (b, r) = metrics::chroma(img.px[y * img.w + x]);
                cb += b;
                cr += r;
            }
            (cb / 192.0 * 255.0, cr / 192.0 * 255.0)
        };
        let (cb0, cr0) = col(&ce.clean);
        let (cb1, cr1) = col(&out);
        println!(
            "[diag] x {x}: Cb' sauber {cb0:.2} nachher {cb1:.2}, Cr' sauber {cr0:.2} nachher {cr1:.2}"
        );
    }
    // Streifen: geschaetztes Modell gegen Wahrheit (Orakel).
    let st = by("stripes");
    let ms = model_of(st);
    let l = 0.4f64;
    let v = (synth::NOISE_A * l + synth::NOISE_B) as f32;
    let sy = ((0.2126f32 * 0.2126 + 0.7152 * 0.7152 + 0.0722 * 0.0722) * v).sqrt();
    println!(
        "[diag] Streifen s_1 Y geschaetzt {:?}, wahr ~{:.5}",
        ms[0][0],
        sy * noise_factors()[0] as f32
    );
    let mut oracle = ms;
    for (l, lvl) in oracle.iter_mut().enumerate() {
        lvl[0] = [sy * noise_factors()[l] as f32; CLASSES];
    }
    for (lg, dg) in [(3.0f32, 0.8f32), (2.0, 0.9), (1.5, 0.9), (1.0, 0.9)] {
        for (name, model) in [("geschaetzt", &ms), ("Orakel", &oracle)] {
            let out = starlet::denoise_cpu(&st.noisy, model, &dn(0.6, 0.8, 0.5, (lg, 3.0, dg)));
            let f = by("flat-0.02");
            let fo =
                starlet::denoise_cpu(&f.noisy, &model_of(f), &dn(0.6, 0.8, 0.5, (lg, 3.0, dg)));
            let e = by("edge");
            let eo =
                starlet::denoise_cpu(&e.noisy, &model_of(e), &dn(0.6, 0.8, 0.5, (lg, 3.0, dg)));
            let em = metrics::edge(&e.clean, &eo);
            println!(
                "[diag] LG {lg} DG {dg} Modell {name}: Streifen {:.1} %, Gewinn flat-0.02 {:.2} dB, Kante {:+.1} % (Breite sauber {:.2} px, nachher {:.2} px)",
                metrics::stripes(&st.clean, &out),
                metrics::luma_gain(&f.clean, &f.noisy, &fo),
                em.growth,
                em.width_clean,
                em.width_out
            );
        }
    }
    let raw_st = metrics::stripes(&st.clean, &st.noisy);
    println!("[diag] Streifen verrauscht ohne Entrauschen {raw_st:.1} %");
}

/// Runde 3: Stufenmodell gegen das Orakel (Std von d_i des verrauschten
/// flachen Bildes) fuer weisses und 3x3-korreliertes Rauschen, dazu das
/// Runde-2-Modell (sigma * k_i). Hauptklasse = Klasse mit den meisten Proben.
fn levels_study(cases: &[synth::Case]) {
    let ms = min_samples();
    let q = starlet::wt_q();
    for stride in [1u32, 2] {
        println!(
            "[levels] Korrektur Schrittweite {stride}: {:?}",
            starlet::level_corr(q, stride)
        );
    }
    for c in cases
        .iter()
        .filter(|c| matches!(c.kind, Kind::Flat | Kind::FlatCorr))
    {
        let n16 = c.noisy.to_rgb16();
        let oracle = starlet::level_std_oracle(&c.noisy);
        for stride in [1u32, 2] {
            let lm = starlet::estimate_levels(&n16, stride, ms, q);
            let wm = estimate_noise(&n16, stride, ms).white_table(n16.width.max(n16.height));
            let kk = (0..CLASSES).max_by_key(|&k| lm.counts[k]).unwrap_or(0);
            for l in 0..starlet::LEVELS {
                let rel = |v: f32, o: f64| (f64::from(v) / o - 1.0) * 100.0;
                println!(
                    "[levels] {} s{stride} Stufe {}: Orakel Y/Cb/Cr {:.5} {:.5} {:.5} | Stufenmodell {:+.1}% {:+.1}% {:+.1}% | weiss (Runde 2) {:+.1}% {:+.1}% {:+.1}%",
                    c.name,
                    l + 1,
                    oracle[l][0],
                    oracle[l][1],
                    oracle[l][2],
                    rel(lm.s[l][0][kk], oracle[l][0]),
                    rel(lm.s[l][1][kk], oracle[l][1]),
                    rel(lm.s[l][2][kk], oracle[l][2]),
                    rel(wm[l][0][kk], oracle[l][0]),
                    rel(wm[l][1][kk], oracle[l][1]),
                    rel(wm[l][2][kk], oracle[l][2]),
                );
            }
        }
    }
    // Streifen: Stufe 1/2 duerfen die Textur nicht als Rauschen zaehlen.
    let st = cases.iter().find(|c| c.name == "stripes").expect("stripes");
    let lm = starlet::estimate_levels(&st.noisy.to_rgb16(), 1, ms, q);
    let fl = cases.iter().find(|c| c.name == "flat-0.45").expect("flat");
    let of = starlet::level_std_oracle(&fl.noisy);
    let kk = (0..CLASSES).max_by_key(|&k| lm.counts[k]).unwrap_or(0);
    for l in 0..starlet::LEVELS {
        println!(
            "[levels] stripes Stufe {}: s Y {:.5} (Rauschen allein ~{:.5}, flat-0.45 Orakel)",
            l + 1,
            lm.s[l][0][kk],
            of[l][0]
        );
    }
}

/// MAD-Genauigkeit auf dem 512er-Streifenbild und MIN_CLASS_SAMPLES.
fn sigma_study() {
    use starlet::{CB_DIV, CR_DIV, WB, WG, WR};
    let (img, levels) = synth::class_stripes(4242);
    let rgb16 = img.to_rgb16();
    let k1 = noise_factors()[0] as f32;
    let truth = |l: f32| {
        let v = synth::NOISE_A as f32 * l + synth::NOISE_B as f32;
        let sy = ((WR * WR + WG * WG + WB * WB) * v).sqrt();
        let scb = ((WR * WR + WG * WG + (1.0 - WB) * (1.0 - WB)) * v).sqrt() / CB_DIV;
        let scr = (((1.0 - WR) * (1.0 - WR) + WG * WG + WB * WB) * v).sqrt() / CR_DIV;
        [sy, scb, scr]
    };
    for stride in [1u32, 2] {
        let m = estimate_noise(&rgb16, stride, min_samples());
        for (k, l) in levels.iter().enumerate() {
            let t = truth(*l);
            let rel: Vec<String> = (0..3)
                .map(|ch| format!("{:+.1}%", (m.sigma[ch][k] / t[ch] - 1.0) * 100.0))
                .collect();
            println!(
                "[sigma] stride {stride} Klasse {k} (lin {l:.4}, n {}): Y {:.5} (wahr {:.5}) Fehler Y/Cb/Cr {}",
                m.counts[k],
                m.sigma[0][k],
                t[0],
                rel.join(" ")
            );
        }
    }
    if !std::env::var("N5_EST").is_ok_and(|v| v == "mad") {
        sigma_study_wt(&rgb16, &levels, &truth);
        return;
    }
    // Teilproben: 99. Perzentil des relativen Fehlers ueber 200 Ziehungen.
    let mut samples = starlet::collect_samples(&rgb16, 1);
    let mut rng = synth::Rng::new(7);
    for n in [250usize, 500, 1000, 2000, 4000] {
        let mut worst = 0.0f64;
        for k in 0..CLASSES {
            let t = truth(levels[k]);
            for ch in 0..3 {
                let all = &mut samples[k][ch];
                let mut errs = Vec::new();
                for _ in 0..200 {
                    let mut sub: Vec<f32> = (0..n)
                        .map(|_| all[(rng.next_u64() % all.len() as u64) as usize])
                        .collect();
                    let s = starlet::median(&mut sub) / 0.6745 / k1;
                    errs.push(f64::from((s / t[ch] - 1.0).abs()));
                }
                worst = worst.max(percentile(&errs, 99.0));
            }
        }
        println!(
            "[sigma] Teilprobe n {n}: p99 |rel. Fehler| schlechteste Klasse/Kanal {:.1} %",
            worst * 100.0
        );
    }
}

/// Runde 2: Teilproben der Schwachtextur-Schaetzung. Gezogen werden ganze
/// Bloecke (n / 64 Bloecke je Klasse), dann Auswahl + Median + Korrektur.
fn sigma_study_wt(
    rgb16: &lumen_raw::Rgb16Image,
    levels: &[f32; 8],
    truth: &dyn Fn(f32) -> [f32; 3],
) {
    let q = starlet::wt_q();
    for stride in [1u32, 2] {
        let corr = starlet::wt_corr(q, stride);
        println!("[sigma] Schwachtextur q {q}, Schrittweite {stride}, Korrektur {corr:.4}");
        let st = starlet::wt_stats(rgb16, stride);
        let mut rng = synth::Rng::new(7);
        for n in [1000usize, 2000, 4000, 8000] {
            let nb = n / (starlet::WT_BLOCK * starlet::WT_BLOCK);
            let mut worst = 0.0f64;
            for k in 0..CLASSES {
                let t = truth(levels[k]);
                for ch in 0..3 {
                    let all = &st.sigma[k][ch];
                    let mut errs = Vec::new();
                    for _ in 0..200 {
                        let mut sub: Vec<(f32, f32)> = (0..nb)
                            .map(|_| all[(rng.next_u64() % all.len() as u64) as usize])
                            .collect();
                        let s = starlet::wt_select(&mut sub, q).0 * corr;
                        errs.push(f64::from((s / t[ch] - 1.0).abs()));
                    }
                    worst = worst.max(percentile(&errs, 99.0));
                }
            }
            println!(
                "[sigma] Schrittweite {stride} Teilprobe n {n} ({nb} Bloecke): p99 |rel. Fehler| schlechteste Klasse/Kanal {:.1} %",
                worst * 100.0
            );
        }
    }
}

/// Runde 2, Punkt 2: sigma auf dem Streifenbild und auf RAW-Proxys (Z6III
/// ISO 200, DC-G9 ISO 3200): Runde-1-MAD gegen Schwachtextur, Proxy mit
/// Schrittweite 1 und 2, voller Decode (Schrittweite 2) auf die Proxy-Kante
/// umgerechnet (gleiches Rauschen muss gleiches Modell ergeben).
fn sigma_raw(files: &[String]) {
    let ms = min_samples();
    let q = starlet::wt_q();
    let fmt = |v: &[f32; CLASSES]| {
        v.iter()
            .map(|x| format!("{x:.5}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let st = synth::cases()
        .into_iter()
        .find(|c| c.name == "stripes")
        .expect("stripes");
    let v = (synth::NOISE_A * 0.4 + synth::NOISE_B) as f32;
    let sy = ((0.2126f32 * 0.2126 + 0.7152 * 0.7152 + 0.0722 * 0.0722) * v).sqrt();
    let s16 = st.noisy.to_rgb16();
    let mad = starlet::estimate_noise_mad(&s16, 1, ms);
    let wt = starlet::estimate_noise_wt(&s16, 1, ms, q);
    let kk = (0..CLASSES).max_by_key(|&k| mad.counts[k]).unwrap_or(0);
    println!(
        "[sigma-raw] Streifen (Klasse {kk}): wahr sigma_Y {sy:.5}, MAD {:.5} ({:+.1} %), Schwachtextur {:.5} ({:+.1} %)",
        mad.sigma[0][kk],
        (mad.sigma[0][kk] / sy - 1.0) * 100.0,
        wt.sigma[0][kk],
        (wt.sigma[0][kk] / sy - 1.0) * 100.0
    );
    for f in files {
        let (full, _) = lumen_raw::decode(Path::new(f), DecodeMode::Full).expect("decode");
        let proxy = box_downscale(&full, PROXY_LONG_EDGE);
        let pe = proxy.width.max(proxy.height);
        let name = Path::new(f)
            .file_name()
            .map_or(f.clone(), |n| n.to_string_lossy().into_owned());
        println!(
            "[sigma-raw] {name}: voll {}x{}, Proxy {}x{}",
            full.width, full.height, proxy.width, proxy.height
        );
        let rows: Vec<(&str, starlet::NoiseModel)> = vec![
            (
                "Proxy MAD s1 (Runde 1)",
                starlet::estimate_noise_mad(&proxy, 1, ms),
            ),
            ("Proxy WT s1", starlet::estimate_noise_wt(&proxy, 1, ms, q)),
            ("Proxy WT s2", starlet::estimate_noise_wt(&proxy, 2, ms, q)),
            (
                "voll WT s2 -> Proxy",
                starlet::estimate_noise_wt(&full, 2, ms, q),
            ),
            (
                "voll MAD s2 -> Proxy",
                starlet::estimate_noise_mad(&full, 2, ms),
            ),
            ("voll WT s2 ohne Huelle -> Proxy", {
                let mut st = starlet::wt_stats(&full, 2);
                let mut raw = [[0.0f32; CLASSES]; 3];
                for k in 0..CLASSES {
                    for ch in 0..3 {
                        raw[ch][k] =
                            starlet::wt_select(&mut st.sigma[k][ch], q).0 * starlet::wt_corr(q, 2);
                    }
                }
                starlet::NoiseModel {
                    sigma: raw,
                    ref_long_edge: full.width.max(full.height),
                    counts: st.counts,
                }
            }),
        ];
        for (label, m) in rows {
            let sc = m.scaled(pe);
            println!("[sigma-raw] {name} {label}: Y {}", fmt(&sc[0]));
            println!("[sigma-raw] {name} {label}: Cb {}", fmt(&sc[1]));
            println!("[sigma-raw] {name} {label}: Cr {}", fmt(&sc[2]));
            println!("[sigma-raw] {name} {label}: Proben {:?}", m.counts);
        }
        // Runde 3: Stufenmodell. Je Stufe s_i Y (Proxy-Massstab) und das
        // Verhaeltnis zu sigma * k_i des Runde-2-Modells derselben Quelle.
        let fe = full.width.max(full.height);
        let w_proxy = starlet::estimate_noise_wt(&proxy, 2, ms, q).white_table(pe);
        let w_full_at_full = starlet::estimate_noise_wt(&full, 2, ms, q).white_table(fe);
        let w_full = starlet::estimate_noise_wt(&full, 2, ms, q).white_table(pe);
        let lv_proxy = starlet::estimate_levels(&proxy, 2, ms, q);
        let lv_full = starlet::estimate_levels(&full, 2, ms, q);
        let ratio = |a: &LevelTable, b: &LevelTable, l: usize| {
            (0..CLASSES)
                .map(|k| {
                    if b[l][0][k] > 0.0 {
                        format!("{:.2}", a[l][0][k] / b[l][0][k])
                    } else {
                        "-".into()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        for l in 0..starlet::LEVELS {
            println!(
                "[sigma-raw] {name} Stufe {}: voll (eigener Massstab) s Y {} | / weiss {}",
                l + 1,
                fmt(&lv_full.s[l][0]),
                ratio(&lv_full.s, &w_full_at_full, l)
            );
        }
        let lf = lv_full.scaled(pe);
        for l in 0..starlet::LEVELS {
            println!(
                "[sigma-raw] {name} Stufe {}: Proxy s2 s Y {} | / weiss {} || voll->Proxy s Y {} | / weiss(voll->Proxy) {}",
                l + 1,
                fmt(&lv_proxy.s[l][0]),
                ratio(&lv_proxy.s, &w_proxy, l),
                fmt(&lf[l][0]),
                ratio(&lf, &w_full, l)
            );
        }
    }
}

// ---------------------------------------------------------------- perf

#[derive(Clone, Copy, PartialEq)]
enum Path_ {
    Fragment,
    /// Variante B: sigma-Karte statt Y(c_1) (gleiche Rechnung).
    FragmentB,
    Compute,
}

struct RunStats {
    pre_p95: f64,
    vorpass_p95: f64,
    detail_p95: f64,
    develop_p95: f64,
    wall_p50: f64,
}

#[allow(clippy::too_many_arguments)]
fn measure_run(
    gpu: &Gpu,
    den: &Denoiser,
    dev: &Developer,
    src: &SourceTexture,
    sc: &Scratch,
    params: &DevelopParams,
    table: &LevelTable,
    path: Path_,
) -> RunStats {
    let stamps = Stamps::new(gpu);
    let size = output_size(sc.w, sc.h, params);
    let target = gpu::tex(
        gpu,
        "spike-target",
        size[0],
        size[1],
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT,
    );
    let mut timer = GpuTimer::new(gpu).expect("TIMESTAMP_QUERY");
    let dsrc = gpu::as_source(sc);
    let (mut pre, mut vor, mut det, mut wall) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let g = gains();
    for i in 0..WARMUP + FRAMES {
        if i == WARMUP {
            timer.invalidate();
        }
        let nr = 0.4 + ((i % 21) as f32 - 10.0) * 1e-4;
        den.write_levels(gpu, &level_uniforms(table, &dn(nr, 0.5, 0.5, g)));
        let t = Instant::now();
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        match path {
            Path_::Fragment => {
                den.encode_fragment(gpu, &mut enc, &src.view, sc, Some(&stamps), false, None)
            }
            Path_::FragmentB => {
                den.encode_fragment(gpu, &mut enc, &src.view, sc, Some(&stamps), true, None)
            }
            Path_::Compute => den.encode_compute(gpu, &mut enc, &src.view, sc, Some(&stamps)),
        }
        den.encode_detail(gpu, &mut enc, sc, Some(&stamps));
        stamps.resolve(&mut enc);
        gpu.queue.submit([enc.finish()]);
        dev.render_timed(gpu, &dsrc, params, &target.view, size, &mut timer)
            .expect("render");
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        let w = t.elapsed().as_secs_f64() * 1000.0;
        timer.poll_results();
        let (v, d, p) = stamps.read(gpu);
        if i >= WARMUP {
            pre.push(p);
            vor.push(v);
            det.push(d);
            wall.push(w);
        }
    }
    RunStats {
        pre_p95: percentile(&pre, 95.0),
        vorpass_p95: percentile(&vor, 95.0),
        detail_p95: percentile(&det, 95.0),
        develop_p95: timer.core_p95().unwrap_or(f64::NAN),
        wall_p50: percentile(&wall, 50.0),
    }
}

fn perf(path: &str) {
    let t = Instant::now();
    let (full, _) = lumen_raw::decode(Path::new(path), DecodeMode::Full).expect("decode");
    println!(
        "[perf] voll {}x{} in {:.0} ms",
        full.width,
        full.height,
        t.elapsed().as_secs_f64() * 1e3
    );
    let proxy = box_downscale(&full, PROXY_LONG_EDGE);
    // Runde 2 (Manuel A Punkt 3): Entrauschen-Ziehbild lange Kante 960
    // (kleiner als das N4-Ziehbild `drag_proxy_long_edge(2560)` = 1280).
    let drag_edge = DENOISE_DRAG_EDGE.min(drag_proxy_long_edge(proxy.width.max(proxy.height)));
    let drag = box_downscale(&proxy, drag_edge);
    let drag1280 = box_downscale(&proxy, drag_proxy_long_edge(proxy.width.max(proxy.height)));
    println!(
        "[perf] Proxy {}x{}, Entrauschen-Ziehbild {}x{}, N4-Ziehbild {}x{}",
        proxy.width, proxy.height, drag.width, drag.height, drag1280.width, drag1280.height
    );

    // CPU-Schaetzung (Ruling 3), 4 Threads, je 5 Laeufe. Korrektur vorab.
    let ms = min_samples();
    let _ = starlet::wt_corr(starlet::wt_q(), 1);
    let _ = starlet::wt_corr(starlet::wt_q(), 2);
    let cpu_cases = vec![
        ("proxy", &proxy, 2u32),
        ("proxy", &proxy, 1u32),
        ("voll", &full, 2u32),
    ];
    for (name, img, stride) in cpu_cases {
        let mut times = Vec::new();
        for _ in 0..RUNS {
            let t = Instant::now();
            let m = estimate_noise(img, stride, ms);
            times.push(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(m);
        }
        println!(
            "[perf] estimate_noise {name} (Schrittweite {stride}): p95 {:.1} ms ({})",
            percentile(&times, 95.0),
            times
                .iter()
                .map(|t| format!("{t:.1}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    // Runde 3 (Manuel 1b): Stufenmodell nach `Editable` (Proxy) und nach
    // `Full` (voller Decode), Schrittweite 1 und 2, je 5 Laeufe. Seit Task 1d
    // nur mit `N5_MODEL=levels`.
    let q = starlet::wt_q();
    let levels = !white_model();
    if levels {
        let _ = starlet::level_corr(q, 1);
        let _ = starlet::level_corr(q, 2);
    }
    for (name, img, stride) in [
        ("proxy", &proxy, 2u32),
        ("proxy", &proxy, 1u32),
        ("voll", &full, 2u32),
    ]
    .into_iter()
    .filter(|_| levels)
    {
        let mut times = Vec::new();
        for _ in 0..RUNS {
            let t = Instant::now();
            let m = starlet::estimate_levels(img, stride, ms, q);
            times.push(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(m);
        }
        println!(
            "[perf] estimate_levels {name} (Schrittweite {stride}): p95 {:.1} ms ({})",
            percentile(&times, 95.0),
            times
                .iter()
                .map(|t| format!("{t:.1}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    // Task 1d: GPU-Zeiten mit dem Runde-2-Modell der Proxy-Schaetzung
    // (Schrittweite 2, wie vor `Editable`), sonst Stufenmodell voll.
    let wmodel = estimate_noise(&proxy, 2, ms);
    let lmodel = levels.then(|| starlet::estimate_levels(&full, 2, ms, q));
    drop(full);
    let table_for = |edge: u32| -> LevelTable {
        match &lmodel {
            Some(l) => l.scaled(edge),
            None => wmodel.white_table(edge),
        }
    };
    println!(
        "[perf] Modell {} s_i Y Klasse 4 auf Proxy: {:?}",
        if levels {
            "Stufen (voll, Schrittweite 2)"
        } else {
            "Runde 2 (Proxy, Schrittweite 2)"
        },
        table_for(PROXY_LONG_EDGE).map(|l| l[0][4])
    );

    let gpu = headless();
    let den = Denoiser::new(&gpu);
    let dev = Developer::__from_wgsl(&gpu, &spike_develop_wgsl());
    let params = DevelopParams::from_adjustments(&detail_adjustments());

    let mut summary = Vec::new();
    for (name, img, path_) in [
        ("ziehbild960-fragment", &drag, Path_::Fragment),
        ("ziehbild960-fragment-b", &drag, Path_::FragmentB),
        ("ziehbild1280-fragment", &drag1280, Path_::Fragment),
        ("ziehbild960-compute", &drag, Path_::Compute),
        ("proxy-fragment", &proxy, Path_::Fragment),
        ("proxy-fragment-b", &proxy, Path_::FragmentB),
    ] {
        // Compute ist seit Runde 1 verworfen (2,2x langsamer): nur auf Wunsch.
        let only = std::env::var("N5_ONLY").ok();
        let wanted = match &only {
            Some(o) => o.split(',').any(|x| x == name),
            None => path_ != Path_::Compute,
        };
        if !wanted {
            continue;
        }
        let src = SourceTexture::upload(&gpu, img).expect("upload");
        let sc = Scratch::new(&gpu, img.width, img.height, path_ == Path_::Compute);
        if name == "proxy-fragment" {
            let mb = sc.fragment_bytes() as f64 / 1e6;
            println!("[perf] zusaetzlicher GPU-Speicher Proxy (Fragment-Pfad): {mb:.1} MB");
            let mb = sc.fragment_b_bytes() as f64 / 1e6;
            println!("[perf] zusaetzlicher GPU-Speicher Proxy (Variante B): {mb:.1} MB");
        }
        let table = table_for(img.width.max(img.height));
        let mut worst = 0.0f64;
        let mut totals = Vec::new();
        for run in 0..RUNS {
            let r = measure_run(&gpu, &den, &dev, &src, &sc, &params, &table, path_);
            let total = r.pre_p95 + r.develop_p95;
            worst = worst.max(total);
            totals.push(total);
            println!(
                "[perf] {name} Lauf {}: gesamt {total:.2} ms = Vorpass+Detail p95 {:.2} + Develop p95 {:.2}; Vorpass allein p95 {:.2}, Detail-Cache p95 {:.2}, Wand p50 {:.2}",
                run + 1,
                r.pre_p95,
                r.develop_p95,
                r.vorpass_p95,
                r.detail_p95,
                r.wall_p50
            );
        }
        let mean = totals.iter().sum::<f64>() / totals.len() as f64;
        println!("[perf] {name}: schlechtester p95 {worst:.2} ms, Mittel {mean:.2} ms");
        summary.push((name, worst));
    }
    // Compute gegen Fragment: gleiches Ergebnis?
    let src = SourceTexture::upload(&gpu, &drag).expect("upload");
    let scf = Scratch::new(&gpu, drag.width, drag.height, false);
    let scc = Scratch::new(&gpu, drag.width, drag.height, true);
    den.write_levels(
        &gpu,
        &level_uniforms(&table_for(drag_edge), &dn(0.4, 0.5, 0.5, gains())),
    );
    let scb = Scratch::new(&gpu, drag.width, drag.height, false);
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    den.encode_fragment(&gpu, &mut enc, &src.view, &scf, None, false, None);
    den.encode_compute(&gpu, &mut enc, &src.view, &scc, None);
    den.encode_fragment(&gpu, &mut enc, &src.view, &scb, None, true, None);
    gpu.queue.submit([enc.finish()]);
    let a = gpu::read_rgba16f(&gpu, &scf.denoised.texture, scf.w, scf.h);
    let maxd = |o: &Scratch| {
        gpu::read_rgba16f(&gpu, &o.denoised.texture, o.w, o.h)
            .iter()
            .zip(&a)
            .flat_map(|(x, y)| (0..3).map(move |i| (x[i] - y[i]).abs()))
            .fold(0.0f32, f32::max)
            * 255.0
    };
    println!(
        "[perf] Compute vs Fragment max |Delta| {:.3}/255",
        maxd(&scc)
    );
    println!(
        "[perf] Variante B vs Fragment max |Delta| {:.3}/255",
        maxd(&scb)
    );
    // Zeit je Pass (Mittel ueber 20 Frames), Ziehbild, beide Fragment-Varianten.
    for b in [false, true] {
        let q = gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("pp"),
            ty: wgpu::QueryType::Timestamp,
            count: 22,
        });
        let res = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 22 * 8,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let rd = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 22 * 8,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let period = f64::from(gpu.queue.get_timestamp_period());
        let mut sum = [0.0f64; 11];
        for f in 0..25 {
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            den.encode_fragment(
                &gpu,
                &mut enc,
                &src.view,
                if b { &scb } else { &scf },
                None,
                b,
                Some(&q),
            );
            enc.resolve_query_set(&q, 0..22, &res, 0);
            enc.copy_buffer_to_buffer(&res, 0, &rd, 0, 22 * 8);
            gpu.queue.submit([enc.finish()]);
            rd.slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll");
            let t: Vec<u64> =
                bytemuck::pod_collect_to_vec(&rd.slice(..).get_mapped_range().expect("range"));
            rd.unmap();
            if f >= 5 {
                for (j, s) in sum.iter_mut().enumerate() {
                    *s += t[2 * j + 1].saturating_sub(t[2 * j]) as f64 * period / 1e6 / 20.0;
                }
            }
        }
        let names = [
            "h1", "v1", "h2", "v2", "h3", "v3", "h4", "v4", "h5", "v5", "compose",
        ];
        let txt: Vec<String> = names
            .iter()
            .zip(&sum)
            .map(|(n, v)| format!("{n} {v:.2}"))
            .collect();
        println!(
            "[perf] Ziehbild je Pass{} (ms, Mittel): {} | Summe {:.2}",
            if b { " Variante B" } else { "" },
            txt.join(", "),
            sum.iter().sum::<f64>()
        );
    }
    for (n, w) in summary {
        println!("[perf] ERGEBNIS {n}: schlechtester p95 {w:.2} ms");
    }
}

// ---------------------------------------------------------------- raw

fn iso(files: &[String]) {
    for f in files {
        let bytes = match std::fs::read(f) {
            Ok(b) => b,
            Err(e) => {
                println!("[iso] {f}: {e}");
                continue;
            }
        };
        // SAFETY: Handle aus libraw_init, Puffer lebt bis libraw_close.
        unsafe {
            let h = libraw_sys::libraw_init(0);
            if h.is_null() {
                println!("[iso] {f}: libraw_init NULL");
                continue;
            }
            let rc = libraw_sys::libraw_open_buffer(h, bytes.as_ptr().cast(), bytes.len());
            if rc == 0 {
                let o = &(*h).other;
                println!(
                    "[iso] {}: ISO {} ({}x{}, {})",
                    Path::new(f)
                        .file_name()
                        .map_or(f.clone(), |n| n.to_string_lossy().into_owned()),
                    o.iso_speed,
                    (*h).sizes.width,
                    (*h).sizes.height,
                    std::ffi::CStr::from_ptr((*h).idata.model.as_ptr()).to_string_lossy()
                );
            } else {
                println!("[iso] {f}: open_buffer {rc}");
            }
            libraw_sys::libraw_close(h);
        }
    }
}

fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    let f = std::fs::File::create(path).expect("png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().expect("header");
    wr.write_image_data(rgba).expect("png data");
}

fn crop(rgba: &[u8], w: u32, h: u32, cw: u32, ch: u32) -> Vec<u8> {
    let (x0, y0) = ((w - cw.min(w)) / 2, (h - ch.min(h)) / 2);
    let mut out = Vec::new();
    for y in y0..y0 + ch.min(h) {
        let s = ((y * w + x0) * 4) as usize;
        out.extend_from_slice(&rgba[s..s + (cw.min(w) * 4) as usize]);
    }
    out
}

fn raw(path: &str, out: &str) {
    let out = Path::new(out);
    std::fs::create_dir_all(out).expect("Ausgabeordner");
    let (full, _) = lumen_raw::decode(Path::new(path), DecodeMode::Full).expect("decode");
    let img = box_downscale(&full, SIGHT_EDGE);
    drop(full);
    let table = table_of(&img, 1);
    for (l, t) in table.iter().enumerate() {
        println!(
            "[raw] {}x{}, Modell s_{} Y {:?} Cb {:?} Cr {:?}",
            img.width,
            img.height,
            l + 1,
            t[0],
            t[1],
            t[2]
        );
    }
    let gpu = headless();
    let den = Denoiser::new(&gpu);
    let dev = Developer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let params = DevelopParams::from_adjustments(&set_adjustments("neutral-pv2"));
    let g = gains();
    let render = |src: &SourceTexture| dev.render_to_rgba8(&gpu, src, &params).expect("render");
    let save = |name: &str, rgba: &[u8]| {
        write_png(
            &out.join(format!("{name}.png")),
            img.width,
            img.height,
            rgba,
        );
        let c = crop(rgba, img.width, img.height, 512, 512);
        write_png(
            &out.join(format!("{name}-crop.png")),
            512.min(img.width),
            512.min(img.height),
            &c,
        );
        std::fs::write(out.join(format!("{name}.rgba")), rgba).expect("rgba");
        println!("[raw] {name} geschrieben");
    };
    let src = SourceTexture::upload(&gpu, &img).expect("upload");
    save("source", &render(&src));
    let bil = bilateral::bilateral_cpu(&Img::from_rgb16(&img), 1.0).to_rgb16();
    let bsrc = SourceTexture::upload(&gpu, &bil).expect("upload");
    save("bilateral-nr1", &render(&bsrc));
    let sc = Scratch::new(&gpu, img.width, img.height, false);
    // denoise-combo: Schaerfen 0,4 kann der N4-Develop nicht (Stufe 7d fehlt).
    for (name, nr, nrc, det) in [
        ("denoise-luma", 0.6, 0.0, 0.5),
        ("denoise-color", 0.0, 0.8, 0.5),
        ("denoise-combo", 0.6, 0.6, 0.3),
    ] {
        den.write_levels(&gpu, &level_uniforms(&table, &dn(nr, nrc, det, g)));
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        den.encode_fragment(&gpu, &mut enc, &src.view, &sc, None, false, None);
        gpu.queue.submit([enc.finish()]);
        save(name, &render(&gpu::as_source(&sc)));
    }
}

fn cmp(a: &str, b: &str) {
    let mut names: Vec<_> = std::fs::read_dir(a)
        .expect("Ordner a")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".rgba"))
        .collect();
    names.sort();
    let mut worst = 0u8;
    for n in names {
        let x = std::fs::read(Path::new(a).join(&n)).expect("a");
        let Ok(y) = std::fs::read(Path::new(b).join(&n)) else {
            println!("[cmp] {n}: fehlt in b");
            continue;
        };
        let mut mx = 0u8;
        let mut sum = 0u64;
        let mut cnt = 0u64;
        let mut diffs = Vec::new();
        for (i, (p, q)) in x.iter().zip(&y).enumerate() {
            if i % 4 == 3 {
                continue;
            }
            let d = p.abs_diff(*q);
            mx = mx.max(d);
            sum += u64::from(d);
            cnt += 1;
            diffs.push(f64::from(d));
        }
        worst = worst.max(mx);
        println!(
            "[cmp] {n}: max {mx}/255, Mittel {:.4}/255, p99 {}/255",
            sum as f64 / cnt as f64,
            percentile(&diffs, 99.0)
        );
    }
    println!("[cmp] groesste Abweichung {worst}/255");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]);
    match args.first().map(String::as_str) {
        Some("factors") => {
            let k = noise_factors();
            for (i, v) in k.iter().enumerate() {
                println!("[factors] k_{} = {v:.6}", i + 1);
            }
            for (i, v) in starlet::guide_factors().iter().enumerate() {
                println!(
                    "[factors] g_{} = {v:.6} (Fuehrungsdifferenz, Runde 2)",
                    i + 1
                );
            }
        }
        Some("quality") => quality(rest),
        Some("perf") => perf(rest.first().expect("Datei")),
        Some("raw") if rest.first().map(String::as_str) == Some("--iso") => iso(&rest[1..]),
        Some("raw") => raw(
            rest.first().expect("Datei"),
            rest.get(1).map_or("/tmp/n5-raw", String::as_str),
        ),
        Some("cmp") => cmp(&rest[0], &rest[1]),
        Some("sigma-raw") => sigma_raw(rest),
        _ => {
            eprintln!("Aufruf: n5-denoise <factors|quality|perf|raw|cmp> ...");
            std::process::exit(2);
        }
    }
}
