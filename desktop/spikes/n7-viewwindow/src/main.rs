//! Spike N7 Task 1 (Wegwerf): Vorab-Render, Zoom-Kachel ueber die N8-Naht
//! (`RenderRef`, `source_window`, `render_uncached_ref`), GPU-Spitze im
//! Zoom, Paritaet Kachel gegen Vollbild, Schaerfemessung (Prototyp
//! `sharp.rs`) und Schaerfe-Overlay-Pass (Prototyp, WGSL unten).
//!
//! Aufruf ueber `desktop/scripts/n7-measure.sh <modus> <datei>`:
//! - `prefetch <nef>`: `prefetch_render_ms` (Proxy 2560 hochladen + Develop
//!   in Proxy-Ausgabegroesse, `frame_sets::frame_edit`) und
//!   `prefetch_render_denoise_ms` (dasselbe mit `frame_sets::detail`),
//!   Caches je Wiederholung kalt.
//! - `tile <nef>`: `zoom_tile_ms` (Fenster aus `Full` schneiden + hochladen +
//!   `render_uncached_ref` fuer R = 3840 x 2160, `frame_edit`, + Kachel-
//!   Schaerfemaske `measure_tile` fuer `r.window`), `sharpness_tile_ms`
//!   (`measure_tile` allein) und `zoom_tile_denoise_ms` (R auf 6 MP
//!   gedeckelt, `detail`, sigma vorab, nicht gemessen; ebenfalls inkl.
//!   `measure_tile`).
//! - `peak <nef>`: GPU-Spitze im Zoom (Allocator-Bericht von wgpu, je Pass
//!   abgefragt) fuer 12 MP ohne und 6 MP mit Entrauschen, je samt 3
//!   Ausgabetexturen 2560 x 1707 RGBA8, OOM ja/nein.
//! - `sharp <nef>`: `sharpness_ms` (`measure` auf `Full`, alle Kerne) und
//!   `sharpness_overlay_ms` (Overlay-Pass Kanten bzw. Heatmap in
//!   Proxy-Ausgabegroesse ueber `Geo` mit `frame_edit`-Linse).
//! - `parity <nef>`: Kachel gegen Ausschnitt des Vollbild-Renders (Quelle =
//!   3000 x 2000-Ausschnitt aus der Bildmitte des Decodes), Regel N8
//!   (`lumen-gpu/tests/common/paritaet.rs`).
//! - `calib <korpus-ordner>`: Kalibrierung der Schaerfemessung am Korpus
//!   (Manifest `../manifest.json`, nur `decodable`) und an synthetischem
//!   ISO-12 800-Rauschen auf dem Z6III.
//! - `shot <datei>`: Bildschirmfotos beider Overlays (1600 px lange Kante)
//!   nach `spikes/n7-viewwindow/out/`.
//!
//! Zeiten: 5 Laeufe zu je 20 Wiederholungen (nach >= 3 Aufwaermrunden und
//! >= 1 s Aufwaermen); je
//! Wiederholung CPU-Uhr fuer Schneiden, Upload (inkl. `poll(Wait)`) und
//! Schaerfemaske plus GPU-Zeitstempel vom ersten bis zum letzten Pass. Je
//! Lauf p95 (naechster Rang), dazu schlechtester p95 und Mittel der p95.

#[path = "../../../crates/lumen-gpu/tests/common/paritaet.rs"]
mod paritaet;
mod sharp;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lumen_core::adjustments::Adjustments;
use lumen_core::lens::DISTORTION_GAIN;
use lumen_gpu::{
    DevelopParams, Developer, EXPORT_FORMAT, EXPORT_TILE_BORDER, Geo, Gpu, GpuError, GpuTimer,
    RenderRef, SourceTexture, Variant, estimate_noise, frame_sets, half_to_u16, output_size,
    source_window,
};
use lumen_raw::{DecoderRegistry, OpenOptions, Rgb16Image, StageEvent, open_staged};
use serde_json::{Value, json};
use wgpu::util::DeviceExt;

use paritaet::{ParitaetBericht, paritaet_bericht};
use sharp::{Calib, Thresholds};

const SETS_JSON: &str = include_str!("../../../../tests-fixtures/goldens/sets.json");
const PROXY_LONG_EDGE: u32 = 2560;
const RUNS: usize = 5;
const REPS: usize = 20;
const WARMUP: usize = 3;
const WARMUP_MS: f64 = 1000.0;
const NOISE_STRIDE: u32 = 2;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Ausgabetexturen der App (out_full/out_drag/out_before) im Zoom.
const OUT_TEX: [u32; 2] = [2560, 1707];
const ZOOM_R: [u32; 2] = [3840, 2160];
const CAP_PX: u64 = 12_000_000;
const CAP_DENOISE_PX: u64 = 6_000_000;
const SHOT_LONG: u32 = 1600;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn r4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

/// Perzentil nach naechstem Rang (wie lumen-bench `percentile`).
fn percentile(v: &[f64], p: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let rank = ((p / 100.0) * s.len() as f64).ceil() as usize;
    s[rank.clamp(1, s.len()) - 1]
}

fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    if n % 2 == 0 {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    } else {
        s[n / 2]
    }
}

fn set_adjustments(id: &str) -> Adjustments {
    let sets: Value = serde_json::from_str(SETS_JSON).expect("sets.json");
    let s = sets
        .as_array()
        .and_then(|a| a.iter().find(|s| s["id"] == id))
        .unwrap_or_else(|| panic!("Set {id} fehlt"));
    serde_json::from_value(s["adjustments"].clone()).expect("Set lesbar")
}

/// Wie lumen-bench `frame_adjustments`: combo-pv2 + Dynamik 0,3 + HSL aus
/// hsl-mix + Kurve aus curve-s.
fn base_params() -> DevelopParams {
    let mut a = set_adjustments("combo-pv2");
    a.vibrance = 0.3;
    a.hsl = set_adjustments("hsl-mix").hsl;
    a.tone_curve = set_adjustments("curve-s").tone_curve;
    DevelopParams::from_adjustments(&a)
}

/// Proxy (2560) und voller Decode wie die App (`open_staged`).
fn decode(path: &Path) -> (Rgb16Image, Rgb16Image) {
    let opts = OpenOptions {
        proxy_long_edge: PROXY_LONG_EDGE,
        full: true,
        max_threads: None,
        ..OpenOptions::default()
    };
    let open = open_staged(
        path.to_path_buf(),
        opts,
        Arc::new(DecoderRegistry::with_builtin()),
    );
    let mut proxy = None;
    let mut full = None;
    while proxy.is_none() || full.is_none() {
        match open.recv_timeout(Duration::from_secs(180)) {
            Some(StageEvent::Editable { proxy: p, .. }) => proxy = Some(p),
            Some(StageEvent::Full { image, .. }) => full = Some(image),
            Some(StageEvent::Failed(e)) => panic!("Decode {}: {e}", path.display()),
            Some(_) => {}
            None => panic!("Decode {}: keine Stufe mehr", path.display()),
        }
    }
    (proxy.expect("proxy"), full.expect("full"))
}

fn target(gpu: &Gpu, size: [u32; 2], label: &str) -> (wgpu::Texture, wgpu::TextureView) {
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let v = t.create_view(&wgpu::TextureViewDescriptor::default());
    (t, v)
}

fn wait(gpu: &Gpu) {
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

fn upload_timed(gpu: &Gpu, img: &Rgb16Image) -> (SourceTexture, f64) {
    let t = Instant::now();
    let src = SourceTexture::upload(gpu, img).expect("Upload");
    wait(gpu);
    (src, ms(t))
}

/// Ausschnitt `f` (x, y, w, h) einer `Rgb16Image` (wie `export::ausschnitt`).
fn cut(img: &Rgb16Image, f: [u32; 4]) -> Rgb16Image {
    let mut data = Vec::with_capacity(f[2] as usize * f[3] as usize * 3);
    let breite = img.width as usize;
    for y in f[1] as usize..(f[1] + f[3]) as usize {
        let s = (y * breite + f[0] as usize) * 3;
        data.extend_from_slice(&img.data[s..s + f[2] as usize * 3]);
    }
    Rgb16Image {
        width: f[2],
        height: f[3],
        data,
    }
}

/// R mit Groesse `size` (gekappt auf `out_full`) um die Mitte `center`
/// (Ausgabepixel), auf das Ausgabebild geschoben.
fn rect_at(center: [f64; 2], size: [u32; 2], out_full: [u32; 2]) -> [u32; 4] {
    let w = size[0].min(out_full[0]);
    let h = size[1].min(out_full[1]);
    let x = (center[0] - f64::from(w) / 2.0).round().max(0.0) as u32;
    let y = (center[1] - f64::from(h) / 2.0).round().max(0.0) as u32;
    [x.min(out_full[0] - w), y.min(out_full[1] - h), w, h]
}

/// Seitenmasse mit Flaeche <= `cap_px` und Seitenverhaeltnis von `size`
/// (Deckel der Spec: 12 MP ohne, 6 MP mit Entrauschen).
fn capped(size: [u32; 2], cap_px: u64) -> [u32; 2] {
    let a = u64::from(size[0]) * u64::from(size[1]);
    if a <= cap_px {
        return size;
    }
    let f = (cap_px as f64 / a as f64).sqrt();
    let mut w = (f64::from(size[0]) * f).floor() as u32;
    let mut h = (f64::from(size[1]) * f).floor() as u32;
    while u64::from(w) * u64::from(h) > cap_px {
        if w >= h { w -= 1 } else { h -= 1 }
    }
    [w, h]
}

fn area(r: [u32; 4]) -> u64 {
    u64::from(r[2]) * u64::from(r[3])
}

/// GPU-Zeitstempel um eine Folge von Command-Buffern (Stempel in eigenen
/// Encodern davor und danach, `TIMESTAMP_QUERY_INSIDE_ENCODERS`).
struct Stempel {
    qs: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period_ns: f64,
    inside: bool,
}

impl Stempel {
    fn new(gpu: &Gpu) -> Stempel {
        let inside = gpu.device.features().contains(
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
        );
        Stempel {
            qs: gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("n7-stempel"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolve: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("n7-stempel-resolve"),
                size: 16,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("n7-stempel-read"),
                size: 16,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            period_ns: f64::from(gpu.queue.get_timestamp_period()),
            inside,
        }
    }

    /// Reicht `bufs` ein, wartet; GPU-Spanne in ms (`None` ohne Feature).
    fn run(&self, gpu: &Gpu, bufs: Vec<wgpu::CommandBuffer>) -> Option<f64> {
        self.run_after(gpu, Vec::new(), bufs)
    }

    /// Wie `run`, aber `pre` laeuft ungestoppt direkt davor in derselben
    /// Einreichung (GPU beschaeftigt wie im Frame nach dem Develop-Pass).
    fn run_after(
        &self,
        gpu: &Gpu,
        pre: Vec<wgpu::CommandBuffer>,
        bufs: Vec<wgpu::CommandBuffer>,
    ) -> Option<f64> {
        if !self.inside {
            gpu.queue.submit(pre.into_iter().chain(bufs));
            wait(gpu);
            return None;
        }
        let enc = || {
            gpu.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None })
        };
        let mut e0 = enc();
        e0.write_timestamp(&self.qs, 0);
        let mut e1 = enc();
        e1.write_timestamp(&self.qs, 1);
        e1.resolve_query_set(&self.qs, 0..2, &self.resolve, 0);
        e1.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, 16);
        let mut alle = pre;
        alle.push(e0.finish());
        alle.extend(bufs);
        alle.push(e1.finish());
        gpu.queue.submit(alle);
        self.read
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        wait(gpu);
        let t = {
            let d = self.read.slice(..).get_mapped_range().expect("mapped");
            let a = u64::from_le_bytes(d[0..8].try_into().expect("8"));
            let b = u64::from_le_bytes(d[8..16].try_into().expect("8"));
            (b > a).then(|| (b - a) as f64 * self.period_ns / 1e6)
        };
        self.read.unmap();
        t
    }
}

/// `render_uncached_ref`, alle Paesse gesammelt und mit Stempel
/// eingereicht. Rueckgabe Textur, GPU-ms (Stempel), Wandzeit (Kodieren +
/// GPU).
fn render_ref_timed(
    gpu: &Gpu,
    dev: &Developer,
    src: &SourceTexture,
    p: &DevelopParams,
    r: RenderRef,
    st: &Stempel,
) -> Result<(wgpu::Texture, Option<f64>, f64), GpuError> {
    let t = Instant::now();
    let mut bufs = Vec::new();
    let tex = dev.render_uncached_ref(gpu, src, p, r, &mut |cmd, _| {
        bufs.push(cmd);
        None
    })?;
    let g = st.run(gpu, bufs);
    Ok((tex, g, ms(t)))
}

/// Ein gemessener Render ueber `render_timed` (Prefetch).
fn render_span(
    gpu: &Gpu,
    dev: &Developer,
    src: &SourceTexture,
    p: &DevelopParams,
    view: &wgpu::TextureView,
    size: [u32; 2],
    timer: &mut GpuTimer,
) -> (f64, f64) {
    let t = Instant::now();
    dev.render_timed(gpu, src, p, view, size, timer)
        .expect("render_timed");
    wait(gpu);
    let wall = ms(t);
    for _ in 0..50 {
        timer.poll_results();
        let werte = timer.drain_recorded();
        if let Some(&g) = werte.last() {
            return (g, wall);
        }
        wait(gpu);
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("kein Zeitstempel");
}

#[derive(Clone, Copy, Default)]
struct Probe {
    cut_ms: f64,
    upload_ms: f64,
    gpu_ms: f64,
    sharp_ms: f64,
    wall_ms: f64,
}

impl Probe {
    fn total(self) -> f64 {
        self.cut_ms + self.upload_ms + self.gpu_ms + self.sharp_ms
    }
}

/// `RUNS` Laeufe zu `REPS` Wiederholungen (nach `WARMUP`).
fn series(name: &str, mut f: impl FnMut() -> Probe) -> Value {
    // Aufwaermen: mindestens `WARMUP` Wiederholungen und mindestens
    // `WARMUP_MS` (kurze GPU-Paesse liefen sonst im ersten Lauf bei
    // niedrigem Takt, 680M: Overlay 2,34 statt 0,37 ms).
    let t = Instant::now();
    let mut n = 0;
    while n < WARMUP || ms(t) < WARMUP_MS {
        f();
        n += 1;
    }
    let mut laeufe = Vec::new();
    let mut p95s = Vec::new();
    for lauf in 0..RUNS {
        let probes: Vec<Probe> = (0..REPS).map(|_| f()).collect();
        let col = |g: fn(&Probe) -> f64| probes.iter().map(g).collect::<Vec<f64>>();
        let total = col(|p| p.total());
        let p95 = percentile(&total, 95.0);
        p95s.push(p95);
        let zeile = json!({
            "lauf": lauf + 1,
            "p95_ms": r2(p95),
            "median_ms": r2(median(&total)),
            "cut_ms_median": r2(median(&col(|p| p.cut_ms))),
            "upload_ms_median": r2(median(&col(|p| p.upload_ms))),
            "upload_ms_p95": r2(percentile(&col(|p| p.upload_ms), 95.0)),
            "gpu_ms_median": r2(median(&col(|p| p.gpu_ms))),
            "gpu_ms_p95": r2(percentile(&col(|p| p.gpu_ms), 95.0)),
            "sharp_ms_median": r2(median(&col(|p| p.sharp_ms))),
            "sharp_ms_p95": r2(percentile(&col(|p| p.sharp_ms), 95.0)),
            "ohne_sharp_p95_ms": r2(percentile(&col(|p| p.total() - p.sharp_ms), 95.0)),
            "wall_render_ms_median": r2(median(&col(|p| p.wall_ms))),
        });
        eprintln!("[n7] {name} {zeile}");
        laeufe.push(zeile);
    }
    let worst = p95s.iter().copied().fold(f64::MIN, f64::max);
    let mean = p95s.iter().sum::<f64>() / p95s.len() as f64;
    println!(
        "[n7] {name}: schlechtester p95 {:.2} ms, Mittel der p95 {:.2} ms ({})",
        worst,
        mean,
        p95s.iter()
            .map(|v| format!("{v:.2}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    json!({ "name": name, "worst_p95_ms": r2(worst), "mean_p95_ms": r2(mean), "runs": laeufe })
}

fn adapter(gpu: &Gpu) -> Value {
    json!({
        "name": gpu.adapter_info.name,
        "backend": format!("{:?}", gpu.adapter_info.backend),
        "device_type": format!("{:?}", gpu.adapter_info.device_type),
        "driver": gpu.adapter_info.driver,
        "driver_info": gpu.adapter_info.driver_info,
    })
}

/// f32 in [0, 1] -> IEEE-Half-Bits (naechste, bei Gleichstand gerade).
fn f32_to_half(v: f32) -> u16 {
    debug_assert!((0.0..=1.0).contains(&v));
    let b = v.to_bits();
    let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let man = b & 0x7f_ffff;
    if v == 0.0 {
        return 0;
    }
    if exp <= 0 {
        // Subnormal: Mantisse mit implizitem Bit verschieben.
        let m = man | 0x80_0000;
        let shift = (14 - exp) as u32;
        let h = m >> shift;
        let rest = m & ((1 << shift) - 1);
        let half = 1 << (shift - 1);
        let up = rest > half || (rest == half && h & 1 == 1);
        return (h + u32::from(up)) as u16;
    }
    let h = ((exp as u32) << 10) | (man >> 13);
    let rest = man & 0x1fff;
    let up = rest > 0x1000 || (rest == 0x1000 && h & 1 == 1);
    (h + u32::from(up)) as u16
}

fn half_lut() -> &'static [u16] {
    static LUT: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    LUT.get_or_init(|| {
        (0..=65535u32)
            .map(|i| f32_to_half(i as f32 / 65535.0))
            .collect()
    })
}

static PAR_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 48);

/// Wie `SourceTexture::upload`, Umrechnung in Zeilenbaendern auf allen Kernen.
fn upload_par(gpu: &Gpu, img: &Rgb16Image) -> SourceTexture {
    let lut = half_lut();
    let (w, h) = (img.width as usize, img.height as usize);
    let mut rgba = vec![0u16; w * h * 4];
    let n = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let rows = h.div_ceil(n);
    std::thread::scope(|sc| {
        for (i, band) in rgba.chunks_mut(rows * w * 4).enumerate() {
            let src = &img.data[i * rows * w * 3..];
            sc.spawn(move || {
                for (d, px) in band.chunks_exact_mut(4).zip(src.chunks_exact(3)) {
                    d[0] = lut[px[0] as usize];
                    d[1] = lut[px[1] as usize];
                    d[2] = lut[px[2] as usize];
                    d[3] = 0x3c00;
                }
            });
        }
    });
    let size = wgpu::Extent3d {
        width: img.width,
        height: img.height,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lumen-source-par"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&rgba),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(img.width * 8),
            rows_per_image: Some(img.height),
        },
        size,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    SourceTexture {
        id: PAR_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        texture,
        view,
        width: img.width,
        height: img.height,
    }
}

fn mode_prefetch(gpu: &Gpu, path: &Path) -> Value {
    let (proxy, full) = decode(path);
    drop(full);
    let base = base_params();
    let edit = frame_sets::frame_edit(base.clone());
    let detail = frame_sets::detail(base, estimate_noise(&proxy, NOISE_STRIDE));
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    let mut timer = GpuTimer::new(gpu).expect("TIMESTAMP_QUERY");
    let mut out = Vec::new();
    for (name, p) in [
        ("prefetch_render_ms", &edit),
        ("prefetch_render_denoise_ms", &detail),
    ] {
        let size = output_size(proxy.width, proxy.height, p);
        let (_t, view) = target(gpu, size, "prefetch-out");
        let mut s = series(name, || {
            dev.invalidate_caches();
            let (src, up) = upload_timed(gpu, &proxy);
            let (g, w) = render_span(gpu, &dev, &src, p, &view, size, &mut timer);
            Probe {
                upload_ms: up,
                gpu_ms: g,
                wall_ms: w,
                ..Probe::default()
            }
        });
        s["variant"] = json!(dev.__last_variant().label());
        s["passes"] = json!(dev.__last_pass_labels());
        s["size"] = json!(size);
        out.push(s);
    }
    // Diagnose: wie `prefetch_render_ms`, aber die unorm16->Half-Umrechnung
    // auf allen Kernen (`upload_par`) statt einfaedig wie
    // `SourceTexture::upload`. Zeigt, was eine parallele Umrechnung bringt.
    let size = output_size(proxy.width, proxy.height, &edit);
    let (_t, view) = target(gpu, size, "prefetch-out-par");
    let mut s = series("prefetch_render_par_upload_ms", || {
        dev.invalidate_caches();
        let t = Instant::now();
        let src = upload_par(gpu, &proxy);
        wait(gpu);
        let up = ms(t);
        let (g, w) = render_span(gpu, &dev, &src, &edit, &view, size, &mut timer);
        Probe {
            upload_ms: up,
            gpu_ms: g,
            wall_ms: w,
            ..Probe::default()
        }
    });
    s["diagnose"] = json!(true);
    out.push(s);
    // Aufteilung des Uploads: Textur anlegen + write_texture eines schon
    // nach Half umgerechneten Puffers + poll (ohne CPU-Umrechnung).
    let half = vec![0u8; proxy.width as usize * proxy.height as usize * 8];
    let ext = wgpu::Extent3d {
        width: proxy.width,
        height: proxy.height,
        depth_or_array_layers: 1,
    };
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("split-upload"),
        size: ext,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut s = series("prefetch_write_texture_only_ms", || {
        let t = Instant::now();
        gpu.queue.write_texture(
            tex.as_image_copy(),
            &half,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(proxy.width * 8),
                rows_per_image: Some(proxy.height),
            },
            ext,
        );
        gpu.queue.submit([]);
        wait(gpu);
        Probe {
            upload_ms: ms(t),
            ..Probe::default()
        }
    });
    s["diagnose"] = json!(true);
    out.push(s);
    json!({ "mode": "prefetch", "proxy": [proxy.width, proxy.height], "series": out })
}

fn mode_tile(gpu: &Gpu, path: &Path) -> Value {
    let (proxy, full) = decode(path);
    drop(proxy);
    let src_size = [full.width, full.height];
    let full_long = full.width.max(full.height);
    let base = base_params();
    let calib = Calib::from_env();
    let t = Instant::now();
    let noise_full = estimate_noise(&full, NOISE_STRIDE);
    let sigma_ms = ms(t);
    let th = Thresholds::from_noise(&noise_full, full_long, &calib);
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    let st = Stempel::new(gpu);
    let mut out = Vec::new();

    let edit = frame_sets::frame_edit(base.clone());
    let det = frame_sets::detail(base, noise_full);
    let mut fenster = Vec::new();
    for (name, p, cap) in [
        ("zoom_tile_ms", &edit, u64::MAX),
        ("zoom_tile_denoise_ms", &det, CAP_DENOISE_PX),
    ] {
        let out_full = output_size(full.width, full.height, p);
        let mitte = [f64::from(out_full[0]) / 2.0, f64::from(out_full[1]) / 2.0];
        let r = rect_at(mitte, capped(ZOOM_R, cap), out_full);
        let window = source_window(p, src_size, out_full, r);
        let rr = RenderRef {
            src_size,
            window,
            out_size: out_full,
            out_tile: r,
        };
        let mut s = series(name, || {
            let t = Instant::now();
            let img = cut(&full, window);
            let c = ms(t);
            let (src, up) = upload_timed(gpu, &img);
            let (_tex, g, w) = render_ref_timed(gpu, &dev, &src, p, rr, &st).expect("render");
            let t = Instant::now();
            let maske = sharp::measure_tile(&full, window, &th);
            let sm = ms(t);
            std::hint::black_box(maske);
            Probe {
                cut_ms: c,
                upload_ms: up,
                gpu_ms: g.unwrap_or(w),
                sharp_ms: sm,
                wall_ms: w,
            }
        });
        s["r"] = json!(r);
        s["r_mp"] = json!(r2(area(r) as f64 / 1e6));
        s["window"] = json!(window);
        s["window_mp"] = json!(r2(area(window) as f64 / 1e6));
        s["passes"] = json!(dev.__last_pass_labels());
        s["variant"] = json!(Variant::for_render(p, r[2], r[3]).label());
        s["gpu_timestamps"] = json!(st.inside);
        out.push(s);
        fenster.push(window);
    }
    // sharpness_tile_ms: measure_tile allein (Fenster der Zoom-Kachel).
    let w0 = fenster[0];
    let mut s = series("sharpness_tile_ms", || {
        let t = Instant::now();
        let m = sharp::measure_tile(&full, w0, &th);
        let sm = ms(t);
        std::hint::black_box(m);
        Probe {
            sharp_ms: sm,
            ..Probe::default()
        }
    });
    s["window"] = json!(w0);
    out.push(s);
    json!({
        "mode": "tile",
        "full": src_size,
        "border": EXPORT_TILE_BORDER,
        "sigma_estimate_full_ms": r2(sigma_ms),
        "threads": std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(0),
        "series": out,
    })
}

fn allocated(gpu: &Gpu) -> Option<u64> {
    gpu.device
        .generate_allocator_report()
        .map(|r| r.total_allocated_bytes)
}

fn mb(b: u64) -> f64 {
    r2(b as f64 / (1024.0 * 1024.0))
}

/// Rechnerische Spitze: Fenster (Rgba16Float), Ziel R (RGBA8),
/// Masken-Wirkung (Rgba16Float, R), Detail-Cache (Rgba32Float, Fenster +
/// 2·2), Entrauschen (`denoised` Rgba16Float + 4 x Rgba16Float + R16Float
/// je Fenster), 3 Ausgabetexturen.
fn formula(r: [u32; 4], t: [u32; 4], masks: bool, detail: bool, denoise: bool) -> Value {
    let tile = area(t);
    let rr = area(r);
    let src = tile * 8;
    let ziel = rr * 4;
    let maske = if masks { rr * 8 } else { 0 };
    let det = if detail {
        u64::from(t[2] + 4) * u64::from(t[3] + 4) * 16
    } else {
        0
    };
    let dn = if denoise { tile * (8 + 4 * 8 + 2) } else { 0 };
    let outs = 3 * u64::from(OUT_TEX[0]) * u64::from(OUT_TEX[1]) * 4;
    let sum = src + ziel + maske + det + dn + outs;
    json!({
        "window_mb": mb(src), "target_mb": mb(ziel), "mask_effect_mb": mb(maske),
        "detail_cache_mb": mb(det), "denoise_mb": mb(dn), "outputs_mb": mb(outs),
        "sum_mb": mb(sum),
    })
}

fn mode_peak(gpu: &Gpu, path: &Path) -> Value {
    let (proxy, full) = decode(path);
    drop(proxy);
    let src_size = [full.width, full.height];
    let base = base_params();
    let noise_full = estimate_noise(&full, NOISE_STRIDE);
    // Groesste Flaeche (7680 x 4320) erweitert -> Deckel greift.
    let flaeche = [7680_u32, 4320];
    let mut ohne = frame_sets::frame_edit(base.clone());
    ohne.adjustments.sharpness = 0.5;
    ohne.adjustments.local_contrast = 0.4;
    ohne.adjustments.highlight_recovery = 0.5;
    let mit = frame_sets::detail(frame_sets::frame_edit(base), noise_full);
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    let mut out = Vec::new();
    for (name, p, cap, denoise) in [
        ("12mp_ohne_entrauschen", ohne, CAP_PX, false),
        ("6mp_mit_entrauschen", mit, CAP_DENOISE_PX, true),
    ] {
        let out_full = output_size(full.width, full.height, &p);
        let mitte = [f64::from(out_full[0]) / 2.0, f64::from(out_full[1]) / 2.0];
        let r = rect_at(mitte, capped(flaeche, cap), out_full);
        let window = source_window(&p, src_size, out_full, r);
        let rr = RenderRef {
            src_size,
            window,
            out_size: out_full,
            out_tile: r,
        };
        wait(gpu);
        let vorher = allocated(gpu);
        let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let ausgaben: Vec<_> = (0..3).map(|_| target(gpu, OUT_TEX, "app-out")).collect();
        let img = cut(&full, window);
        let src = SourceTexture::upload(gpu, &img).expect("Upload");
        drop(img);
        let mut spitze = allocated(gpu);
        let res = dev.render_uncached_ref(gpu, &src, &p, rr, &mut |cmd, _| {
            gpu.queue.submit([cmd]);
            if let Some(a) = allocated(gpu) {
                spitze = Some(spitze.map_or(a, |s| s.max(a)));
            }
            None
        });
        wait(gpu);
        if let Some(a) = allocated(gpu) {
            spitze = Some(spitze.map_or(a, |s| s.max(a)));
        }
        let oom = pollster::block_on(scope.pop());
        let peak = match (vorher, spitze) {
            (Some(a), Some(b)) => Some(mb(b.saturating_sub(a))),
            _ => None,
        };
        let e = json!({
            "name": name,
            "r": r,
            "r_mp": r2(area(r) as f64 / 1e6),
            "window": window,
            "window_mp": r2(area(window) as f64 / 1e6),
            "passes": dev.__last_pass_labels(),
            "render_error": res.as_ref().err().map(|e| e.to_string()),
            "oom": oom.map(|e| e.to_string()),
            "allocator_before_mb": vorher.map(mb),
            "allocator_peak_mb": spitze.map(mb),
            "peak_mb": peak,
            "formula": formula(r, window, !p.masks.is_empty(), true, denoise),
        });
        println!("[n7] peak {e}");
        out.push(e);
        drop(res);
        drop(ausgaben);
        drop(src);
        wait(gpu);
    }
    json!({ "mode": "peak", "full": src_size, "border": EXPORT_TILE_BORDER, "cases": out })
}

/// Liest eine Textur (Zeilen von oben, ohne Polster).
fn read_texture(gpu: &Gpu, tex: &wgpu::Texture, texel: u32) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = w * texel;
    let padded = row.div_ceil(256) * 256;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("n7-read"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        tex.size(),
    );
    gpu.queue.submit([enc.finish()]);
    buf.slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    wait(gpu);
    let daten = buf.slice(..).get_mapped_range().expect("mapped");
    let mut out = Vec::with_capacity((row * h) as usize);
    for y in 0..h as usize {
        let a = y * padded as usize;
        out.extend_from_slice(&daten[a..a + row as usize]);
    }
    out
}

/// `Rgba16Float`-Textur -> RGB16 wie der Export (`half_to_u16`).
fn read_rgb16(gpu: &Gpu, tex: &wgpu::Texture) -> Rgb16Image {
    let b = read_texture(gpu, tex, 8);
    let mut data = Vec::with_capacity(b.len() / 8 * 3);
    for t in b.as_chunks::<8>().0 {
        for c in 0..3 {
            data.push(half_to_u16(u16::from_le_bytes([t[2 * c], t[2 * c + 1]])));
        }
    }
    Rgb16Image {
        width: tex.width(),
        height: tex.height(),
        data,
    }
}

fn render_rgb16(
    gpu: &Gpu,
    dev: &Developer,
    src: &SourceTexture,
    p: &DevelopParams,
    r: RenderRef,
) -> Rgb16Image {
    let tex = dev
        .render_uncached_ref(gpu, src, p, r, &mut |cmd, _| {
            gpu.queue.submit([cmd]);
            None
        })
        .expect("render");
    wait(gpu);
    read_rgb16(gpu, &tex)
}

/// Setzt `k` an `t` in eine Kopie von `ganz`.
fn einsetzen(ganz: &Rgb16Image, t: [u32; 4], k: &Rgb16Image) -> Rgb16Image {
    let mut out = ganz.clone();
    let zeile = t[2] as usize * 3;
    for j in 0..t[3] as usize {
        let d = ((t[1] as usize + j) * ganz.width as usize + t[0] as usize) * 3;
        out.data[d..d + zeile].copy_from_slice(&k.data[j * zeile..(j + 1) * zeile]);
    }
    out
}

fn bericht_json(b: &ParitaetBericht) -> Value {
    json!({
        "werte": b.werte, "max16": b.max16, "ungleich": b.ungleich, "max8": b.max8,
        "ausreisser": b.ausreisser,
        "anteil_prozent": r4(b.ausreisser as f64 * 100.0 / b.werte as f64),
        "naht_max": b.naht_max, "naehte": b.naehte,
    })
}

fn mode_parity(gpu: &Gpu, path: &Path) -> Value {
    let (_proxy, decoded) = decode(path);
    // Quelle: 3000 x 2000 aus der Bildmitte (Plan Task 1 Schritt 4 / Task 2).
    let q = [
        (decoded.width - 3000) / 2,
        (decoded.height - 2000) / 2,
        3000,
        2000,
    ];
    let src_img = cut(&decoded, q);
    drop(decoded);
    let src_size = [src_img.width, src_img.height];
    let noise: lumen_gpu::NoiseModel = estimate_noise(&src_img, NOISE_STRIDE);
    let base = base_params();
    let mut lk = base.clone();
    lk.adjustments.sharpness = 0.5;
    lk.adjustments.local_contrast = 0.4;
    let dn = frame_sets::detail(base.clone(), noise);
    let mut geo = base.clone();
    geo.geometry.crop = lumen_core::transform::CropRect {
        x0: 0.1,
        y0: 0.05,
        x1: 0.85,
        y1: 0.9,
    };
    geo.geometry.straighten_angle = 10f64.to_radians();
    geo.geometry.lens = lumen_core::lens::LensCorrection {
        distortion: -0.7,
        vignette: 0.3,
        tca_r: 0.6,
        tca_b: -0.6,
    };
    let geo_dn = frame_sets::detail(geo.clone(), noise);
    let mut nur_crop = base.clone();
    nur_crop.geometry.crop = geo.geometry.crop;
    nur_crop.geometry.straighten_angle = geo.geometry.straighten_angle;
    let mut nur_linse = base.clone();
    nur_linse.geometry.lens = geo.geometry.lens;
    let masken = frame_sets::heavy(base.clone());
    let dev = Developer::new(gpu, EXPORT_FORMAT);
    let full_src = SourceTexture::upload(gpu, &src_img).expect("Upload");
    let software = gpu.adapter_info.device_type == wgpu::DeviceType::Cpu;
    let mut out = Vec::new();
    let mut verletzt = Vec::new();
    // (Name, Params, Pflichtfall der Stop-Regel, Identitaet = bitgleich)
    let faelle: [(&str, &DevelopParams, bool, bool); 8] = [
        ("identitaet", &base, true, true),
        ("schaerfen_lokaler_kontrast", &lk, true, false),
        ("entrauschen", &dn, true, false),
        ("crop_10grad", &nur_crop, false, false),
        ("linse_tca", &nur_linse, false, false),
        ("crop_10grad_linse_tca", &geo, false, false),
        ("crop_10grad_linse_tca_entrauschen", &geo_dn, false, false),
        ("heavy_4_4_masken_linse_tca", &masken, false, false),
    ];
    for (name, p, pflicht, identitaet) in faelle {
        let out_full = output_size(src_size[0], src_size[1], p);
        let ganz = render_rgb16(
            gpu,
            &dev,
            &full_src,
            p,
            RenderRef::whole(src_size[0], src_size[1], out_full),
        );
        // Sichtflaeche 1280 x 720, R = V + 25 % je Seite (wie Task 2).
        let groesse = [1920.min(out_full[0]), 1080.min(out_full[1])];
        let mitte = [f64::from(out_full[0]) / 2.0, f64::from(out_full[1]) / 2.0];
        for (lage, r) in [
            ("mitte", rect_at(mitte, groesse, out_full)),
            ("ecke_oben_links", rect_at([0.0, 0.0], groesse, out_full)),
            (
                "ecke_unten_rechts",
                rect_at(
                    [f64::from(out_full[0]), f64::from(out_full[1])],
                    groesse,
                    out_full,
                ),
            ),
        ] {
            let window = source_window(p, src_size, out_full, r);
            let img = cut(&src_img, window);
            let tsrc = SourceTexture::upload(gpu, &img).expect("Upload");
            let rr = RenderRef {
                src_size,
                window,
                out_size: out_full,
                out_tile: r,
            };
            let kachel = render_rgb16(gpu, &dev, &tsrc, p, rr);
            let anteil = paritaet_bericht(&cut(&ganz, r), &kachel, &[]);
            let naht = paritaet_bericht(&ganz, &einsetzen(&ganz, r, &kachel), &[r]);
            let mut regel = anteil.verletzung(software);
            if regel.is_none() && !naht.naehte.is_empty() {
                regel = naht.verletzung(software);
            }
            if identitaet && !anteil.bitgleich() {
                regel = Some(format!(
                    "Identitaet nicht bitgleich (max16 {})",
                    anteil.max16
                ));
            }
            if let Some(g) = &regel {
                verletzt
                    .push(json!({ "fall": name, "lage": lage, "pflicht": pflicht, "grund": g }));
            }
            let e = json!({
                "fall": name, "lage": lage, "pflicht": pflicht, "r": r, "window": window,
                "out_full": out_full,
                "kachel": bericht_json(&anteil),
                "naht_max": naht.naht_max,
                "regel_ok": regel.is_none(),
                "grund": regel,
            });
            println!("[n7] parity {e}");
            out.push(e);
        }
    }
    let pflicht_verletzt = verletzt.iter().any(|v| v["pflicht"] == json!(true));
    println!(
        "[n7] parity: Pflichtfaelle verletzt: {pflicht_verletzt}, alle Verletzungen: {verletzt:?}"
    );
    json!({
        "mode": "parity", "source": q, "border": EXPORT_TILE_BORDER, "software": software,
        "cases": out, "verletzt": verletzt, "pflicht_verletzt": pflicht_verletzt,
    })
}

/// Overlay-Prototyp (Spec „Zeichnen“): Ausgabepixel -> Quell-UV ueber
/// `Geo` (UV-Matrix, Verzeichnung, `src_win`), Kanten R8 bzw. Heatmap
/// R16Float nachschlagen, RGBA8 (gerade Alpha) schreiben.
fn overlay_wgsl() -> String {
    format!(
        r#"
const DISTORTION_GAIN: f32 = {DISTORTION_GAIN:?};
struct Geo {{
  uv_c0: vec4<f32>, uv_c1: vec4<f32>, uv_c2: vec4<f32>, lens: vec4<f32>,
  flags: vec4<u32>, src_win: vec4<f32>,
}}
struct Ov {{
  mode: u32, _p0: u32, _p1: u32, _p2: u32,
  heat_lo: f32, heat_hi: f32, heat_scale: vec2<f32>,
  out_texel: vec2<f32>, _p3: vec2<f32>,
}}
@group(0) @binding(0) var<uniform> geo: Geo;
@group(0) @binding(1) var<uniform> ov: Ov;
@group(0) @binding(2) var edges: texture_2d<f32>;
@group(0) @binding(3) var heat: texture_2d<f32>;
@group(0) @binding(4) var samp: sampler;

struct VsOut {{ @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> }}
@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {{
  let x = f32(i32(i & 1u) * 4 - 1);
  let y = f32(i32(i >> 1u) * 4 - 1);
  let uv01 = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
  let m = mat3x3<f32>(geo.uv_c0.xyz, geo.uv_c1.xyz, geo.uv_c2.xyz);
  var out: VsOut;
  out.pos = vec4<f32>(x, y, 0.0, 1.0);
  out.uv = (m * vec3<f32>(uv01, 1.0)).xy;
  return out;
}}

fn lens_uv(v_uv: vec2<f32>) -> vec2<f32> {{
  let dc = v_uv - 0.5;
  if (geo.flags.x != 0u) {{
    return dc * (1.0 + geo.lens.x * DISTORTION_GAIN * dot(dc, dc)) + 0.5;
  }}
  return v_uv;
}}
fn win_uv(uv: vec2<f32>) -> vec2<f32> {{ return geo.src_win.xy + uv * geo.src_win.zw; }}
// Maske R8 als Code (0 nichts, 1 Rand, 2..255 Kante): nur textureLoad,
// nie filtern.
fn e_code(uv: vec2<f32>) -> u32 {{
  let dim = vec2<i32>(textureDimensions(edges));
  let p = clamp(vec2<i32>(floor(uv * vec2<f32>(dim))), vec2<i32>(0), dim - 1);
  return u32(round(textureLoad(edges, p, 0).r * 255.0));
}}

fn cividis(t: f32) -> vec3<f32> {{
  let a = vec3<f32>(0.0, 0.135, 0.304);
  let b = vec3<f32>(0.486, 0.486, 0.471);
  let c = vec3<f32>(0.995, 0.909, 0.217);
  if (t < 0.5) {{ return mix(a, b, t * 2.0); }}
  return mix(b, c, t * 2.0 - 1.0);
}}

@fragment
fn fs_main(vin: VsOut) -> @location(0) vec4<f32> {{
  let uv = win_uv(lens_uv(vin.uv));
  if (ov.mode == 1u) {{
    let c = e_code(uv);
    if (c == 0u) {{ return vec4<f32>(0.0); }}
    if (c == 1u) {{ return vec4<f32>(0.0, 0.0, 0.0, 0.6); }}
    let e = f32(c - 2u) / 253.0;
    return vec4<f32>(0.2, 1.0, 0.4, max(e, 1.0 / 253.0));
  }}
  let h = textureSampleLevel(heat, samp, uv * ov.heat_scale, 0.0).r;
  if (h < 0.0) {{ return vec4<f32>(0.5, 0.5, 0.5, 0.25); }}
  let t = clamp((log(h) - log(ov.heat_lo)) / (log(ov.heat_hi) - log(ov.heat_lo)), 0.0, 1.0);
  return vec4<f32>(cividis(t), 0.45);
}}
"#
    )
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OvUniform {
    mode: u32,
    _p: [u32; 3],
    heat_lo: f32,
    heat_hi: f32,
    heat_scale: [f32; 2],
    out_texel: [f32; 2],
    _p3: [f32; 2],
}

fn ov_bytes(u: &OvUniform) -> Vec<u8> {
    let mut v = Vec::with_capacity(48);
    for x in [u.mode, 0, 0, 0] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    for x in [
        u.heat_lo,
        u.heat_hi,
        u.heat_scale[0],
        u.heat_scale[1],
        u.out_texel[0],
        u.out_texel[1],
        0.0,
        0.0,
    ] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v
}

/// f32 -> Half-Bits (Runden zur naechsten, ohne Subnormale; reicht fuer
/// Heatmap-Werte -1 und 1..1000).
fn f16_bits(f: f32) -> u16 {
    let b = f.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
    if exp <= 0 {
        return sign;
    }
    if exp >= 31 {
        return sign | 0x7c00;
    }
    let mant = b & 0x7f_ffff;
    let mut h = (u32::from(sign) | ((exp as u32) << 10) | (mant >> 13)) as u16;
    if mant & 0x1000 != 0 {
        h += 1;
    }
    h
}

struct Overlay {
    pipeline: wgpu::RenderPipeline,
    bg: wgpu::BindGroup,
    ov_buf: wgpu::Buffer,
}

impl Overlay {
    fn new(gpu: &Gpu, map: &sharp::SharpnessMap, geo: &Geo) -> Overlay {
        let d = &gpu.device;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sharpness-overlay"),
            source: wgpu::ShaderSource::Wgsl(overlay_wgsl().into()),
        });
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sharpness-overlay"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let tex = |label, size: [u32; 2], format, bytes: &[u8], bpp: u32| {
            d.create_texture_with_data(
                &gpu.queue,
                &wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &bytes[..(size[0] * size[1] * bpp) as usize],
            )
        };
        let edges = tex(
            "sharp-edges",
            map.edges_size,
            wgpu::TextureFormat::R8Unorm,
            &map.edges,
            1,
        );
        let heat_bytes: Vec<u8> = map
            .heat
            .iter()
            .flat_map(|h| f16_bits(*h).to_le_bytes())
            .collect();
        let heat = tex(
            "sharp-heat",
            map.heat_grid,
            wgpu::TextureFormat::R16Float,
            &heat_bytes,
            2,
        );
        let samp = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sharp-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let geo_buf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sharp-geo"),
            contents: bytemuck::bytes_of(geo),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let ov_buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sharp-ov"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ev = edges.create_view(&Default::default());
        let hv = heat.create_view(&Default::default());
        let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sharp-bg"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: geo_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: ov_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&ev),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&hv),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&samp),
                },
            ],
        });
        Overlay {
            pipeline,
            bg,
            ov_buf,
        }
    }

    /// Ein Overlay-Pass nach `view`; Command-Buffer zurueck.
    fn encode(&self, gpu: &Gpu, u: &OvUniform, view: &wgpu::TextureView) -> wgpu::CommandBuffer {
        self.encode_n(gpu, u, view, 1)
    }

    /// `n` gleiche Overlay-Paesse hintereinander in einem Command-Buffer
    /// (Diagnose: Takt/Latenz einzelner kurzer Paesse herausrechnen).
    fn encode_n(
        &self,
        gpu: &Gpu,
        u: &OvUniform,
        view: &wgpu::TextureView,
        n: u32,
    ) -> wgpu::CommandBuffer {
        gpu.queue.write_buffer(&self.ov_buf, 0, &ov_bytes(u));
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        for _ in 0..n {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sharpness-overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bg, &[]);
            pass.draw(0..3, 0..1);
        }
        enc.finish()
    }
}

fn ov_uniform(mode: u32, map: &sharp::SharpnessMap, c: &Calib, out: [u32; 2]) -> OvUniform {
    let b = sharp::HEAT_BLOCK_PX as f32;
    OvUniform {
        mode,
        _p: [0; 3],
        heat_lo: c.heat_lo,
        heat_hi: c.heat_hi,
        // Quell-UV -> Heat-Textur-UV: Bloecke decken ceil(src/64)*64 ab.
        heat_scale: [
            map.src_size[0] as f32 / (b * map.heat_grid[0] as f32),
            map.src_size[1] as f32 / (b * map.heat_grid[1] as f32),
        ],
        out_texel: [1.0 / out[0] as f32, 1.0 / out[1] as f32],
        _p3: [0.0; 2],
    }
}

fn mode_sharp(gpu: &Gpu, path: &Path) -> Value {
    let (proxy, full) = decode(path);
    let calib = Calib::from_env();
    let t = Instant::now();
    let noise = estimate_noise(&full, NOISE_STRIDE);
    let sigma_ms = ms(t);
    let long_proxy = proxy.width.max(proxy.height);
    let mut out = Vec::new();
    let mut letzte = None;
    let s = series("sharpness_ms", || {
        let t = Instant::now();
        let m = sharp::measure(&full, &noise, long_proxy, &calib);
        let sm = ms(t);
        letzte = Some(m);
        Probe {
            sharp_ms: sm,
            ..Probe::default()
        }
    });
    out.push(s);
    let map = letzte.expect("Messung");
    // Overlay in Proxy-Ausgabegroesse mit frame_edit-Geometrie (Linse).
    let edit = frame_sets::frame_edit(base_params());
    let size = output_size(proxy.width, proxy.height, &edit);
    let geo = Geo::new(&edit, proxy.width, proxy.height);
    let ov = Overlay::new(gpu, &map, &geo);
    let st = Stempel::new(gpu);
    let (_t, view) = target(gpu, size, "overlay-out");
    for (name, mode) in [
        ("sharpness_overlay_edges_ms", 1u32),
        ("sharpness_overlay_heat_ms", 2),
    ] {
        let u = ov_uniform(mode, &map, &calib, size);
        let mut d = series(&format!("{name}_x10_je_pass"), || {
            let t = Instant::now();
            let cmd = ov.encode_n(gpu, &u, &view, 10);
            let g = st.run(gpu, vec![cmd]);
            let w = ms(t);
            Probe {
                gpu_ms: g.unwrap_or(w) / 10.0,
                wall_ms: w,
                ..Probe::default()
            }
        });
        d["diagnose"] = json!(true);
        out.push(d);
        // Gate-Wert: ein Pass direkt nach Vorarbeit (10 gleiche Paesse,
        // ungestoppt) in derselben Einreichung, wie im Frame nach dem
        // Develop-Pass. Ohne Vorarbeit misst der Einzelpass auf anv das
        // Hochtakten nach Leerlauf mit (Diagnose `_kalt`).
        let mut s = series(name, || {
            let t = Instant::now();
            let pre = ov.encode_n(gpu, &u, &view, 10);
            let cmd = ov.encode(gpu, &u, &view);
            let g = st.run_after(gpu, vec![pre], vec![cmd]);
            let w = ms(t);
            Probe {
                gpu_ms: g.unwrap_or(w),
                wall_ms: w,
                ..Probe::default()
            }
        });
        s["size"] = json!(size);
        s["gpu_timestamps"] = json!(st.inside);
        out.push(s);
        let mut s = series(&format!("{name}_kalt"), || {
            let t = Instant::now();
            let cmd = ov.encode(gpu, &u, &view);
            let g = st.run(gpu, vec![cmd]);
            let w = ms(t);
            Probe {
                gpu_ms: g.unwrap_or(w),
                wall_ms: w,
                ..Probe::default()
            }
        });
        s["diagnose"] = json!(true);
        out.push(s);
    }
    json!({
        "mode": "sharp",
        "full": [full.width, full.height],
        "edges_size": map.edges_size,
        "heat_grid": map.heat_grid,
        "sigma_estimate_full_ms": r2(sigma_ms),
        "threads": std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(0),
        "calib": format!("{calib:?}"),
        "edges_fraction": r4(map.edges_fraction),
        "series": out,
    })
}

fn repo_root() -> PathBuf {
    std::env::var_os("LUMEN_REPO_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".."))
}

/// Dateien mit `decodable` != false aus `tests-fixtures/manifest.json`.
fn decodable_files() -> Vec<String> {
    let m: Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("tests-fixtures/manifest.json"))
            .expect("manifest.json"),
    )
    .expect("manifest");
    m["samples"]
        .as_array()
        .expect("samples")
        .iter()
        .filter(|s| s["decodable"] != json!(false))
        .map(|s| s["filename"].as_str().expect("filename").to_owned())
        .collect()
}

fn map_stats(m: &sharp::SharpnessMap) -> Value {
    let n = f64::from(m.src_size[0]) * f64::from(m.src_size[1]);
    let st = m.heat.iter().filter(|h| **h >= 0.0).count();
    json!({
        "px_over_prozent": r4(m.px_over as f64 * 100.0 / n),
        "edges_prozent": r4(m.edges_fraction * 100.0),
        "heat_median": sharp::heat_median(m).map(|v| r2(f64::from(v))),
        "heat_p90": sharp::heat_percentile(m, 90.0).map(|v| r2(f64::from(v))),
        "heat_p10": sharp::heat_percentile(m, 10.0).map(|v| r2(f64::from(v))),
        "bloecke_struktur_prozent": r2(st as f64 * 100.0 / m.heat.len() as f64),
    })
}

const KS: [f32; 9] = [3.0, 4.0, 5.0, 5.5, 6.0, 6.5, 7.0, 8.0, 10.0];
/// ISO 200 -> 12 800 = Faktor 64 Verstaerkung, Schrotrauschen ~ sqrt(64).
const ISO_12800_FAKTOR: f32 = 8.0;

/// Plan Task 7a (Entscheidung Manuel 2026-12-15): scharfes und weiches
/// Korpusbild je sauber und mit ISO-12800-Rauschen (eigenes Modell-sigma
/// x `ISO_12800_FAKTOR`, Modell danach neu geschaetzt): Heat-Median und
/// Kantenanteil. Scharf muss auch verrauscht vor unscharf liegen.
fn mode_noisecheck(dir: &Path) -> Value {
    let calib = Calib::from_env();
    let mut out = Vec::new();
    for (rolle, name) in [
        ("scharf", "Nikon_Z6III_lossless.NEF"),
        ("unscharf", "Nikon_1_S2_portrait.NEF"),
    ] {
        let (proxy, full) = decode(&dir.join(name));
        let pool = proxy.width.max(proxy.height);
        let noise = estimate_noise(&full, NOISE_STRIDE);
        let m = sharp::measure(&full, &noise, pool, &calib);
        let s12800 = noise.sigma[0].map(|v| v * ISO_12800_FAKTOR);
        let noisy = sharp::add_noise(&full, &s12800, 0x0a11);
        let est = estimate_noise(&noisy, NOISE_STRIDE);
        let mn = sharp::measure(&noisy, &est, pool, &calib);
        let e = json!({
            "rolle": rolle,
            "file": name,
            "sauber_heat_median": sharp::heat_median(&m).map(|v| r2(f64::from(v))),
            "sauber_edges_prozent": r4(m.edges_fraction * 100.0),
            "rauschen_heat_median": sharp::heat_median(&mn).map(|v| r2(f64::from(v))),
            "rauschen_edges_prozent": r4(mn.edges_fraction * 100.0),
        });
        println!("[n7] noisecheck {e}");
        out.push(e);
    }
    json!({ "mode": "noisecheck", "calib": format!("{calib:?}"), "files": out })
}

/// RAW -> 8 bit -> JPEG Qualitaet 90 (`image`-Crate) -> wieder 16 bit, wie
/// Plan Task 7a `jpeg_nur_kanten` (Preflight C-M9).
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
        .expect("JPEG");
    let dec = image::load_from_memory_with_format(&buf, image::ImageFormat::Jpeg)
        .expect("JPEG lesen")
        .to_rgb8();
    Rgb16Image {
        width: dec.width(),
        height: dec.height(),
        data: dec.as_raw().iter().map(|v| u16::from(*v) * 257).collect(),
    }
}

/// Plan Task 7a `jpeg_nur_kanten`: Kantenanteil RAW gegen JPEG Q90 aus
/// demselben Decode (Modell je Quelle neu geschaetzt), alle Korpusdateien.
fn mode_jpegcheck(dir: &Path) -> Value {
    let calib = Calib::from_env();
    let mut out = Vec::new();
    for name in decodable_files() {
        let (proxy, full) = decode(&dir.join(&name));
        let pool = proxy.width.max(proxy.height);
        let noise = estimate_noise(&full, NOISE_STRIDE);
        let m = sharp::measure(&full, &noise, pool, &calib);
        let jpg = als_jpeg(&full);
        let nj = estimate_noise(&jpg, NOISE_STRIDE);
        let mj = sharp::measure(&jpg, &nj, pool, &calib);
        let e = json!({
            "file": name,
            "raw_edges_prozent": r4(m.edges_fraction * 100.0),
            "jpeg_edges_prozent": r4(mj.edges_fraction * 100.0),
            "differenz_punkte": r4((mj.edges_fraction - m.edges_fraction) * 100.0),
            "raw_heat_median": sharp::heat_median(&m).map(|v| r2(f64::from(v))),
            "jpeg_heat_median": sharp::heat_median(&mj).map(|v| r2(f64::from(v))),
        });
        println!("[n7] jpegcheck {e}");
        out.push(e);
    }
    json!({ "mode": "jpegcheck", "calib": format!("{calib:?}"), "files": out })
}

/// Plan Task 7a `tile_wie_ganzes`: `measure_tile` auf Fenstern (Mitte,
/// Ecke, Rand) = Ausschnitt der ungepoolten Vollmaske, bitgleich (inkl.
/// `EDGE_RAND`).
fn mode_tilecheck(path: &Path) -> Value {
    let calib = Calib::from_env();
    let (_proxy, full) = decode(path);
    let noise = estimate_noise(&full, NOISE_STRIDE);
    let th = Thresholds::from_noise(&noise, full.width.max(full.height), &calib);
    let (w, h) = (full.width, full.height);
    let ganz = sharp::measure_tile(&full, [0, 0, w, h], &th);
    let mut out = Vec::new();
    for win in [
        [w / 3, h / 3, 1000, 700],
        [0, 0, 900, 600],
        [w - 800, h - 500, 800, 500],
        [w / 2, 0, 777, 333],
    ] {
        let t = sharp::measure_tile(&full, win, &th);
        let mut abw = 0usize;
        for r in 0..win[3] as usize {
            let a = (win[1] as usize + r) * w as usize + win[0] as usize;
            let g = &ganz[a..a + win[2] as usize];
            let k = &t[r * win[2] as usize..(r + 1) * win[2] as usize];
            abw += g.iter().zip(k).filter(|(x, y)| x != y).count();
        }
        let e = json!({ "window": win, "abweichungen": abw });
        println!("[n7] tilecheck {e}");
        out.push(e);
    }
    json!({ "mode": "tilecheck", "files": out })
}

fn mode_calib(dir: &Path) -> Value {
    let calib = Calib::from_env();
    let mut files = Vec::new();
    let mut z6 = None;
    for name in decodable_files() {
        let p = dir.join(&name);
        let t = Instant::now();
        let (_proxy, full) = decode(&p);
        let dec = ms(t);
        let long = full.width.max(full.height);
        let noise = estimate_noise(&full, NOISE_STRIDE);
        let th = Thresholds::from_noise(&noise, long, &calib);
        let mut je_k = Vec::new();
        for k in KS {
            let c = Calib { k_edge: k, ..calib };
            let m = sharp::measure(&full, &noise, PROXY_LONG_EDGE, &c);
            let n = f64::from(full.width) * f64::from(full.height);
            je_k.push(json!({
                "k": k,
                "px_over_prozent": r4(m.px_over as f64 * 100.0 / n),
                "edges_prozent": r4(m.edges_fraction * 100.0),
                "heat_median": sharp::heat_median(&m).map(|v| r2(f64::from(v))),
            }));
        }
        let m = sharp::measure(&full, &noise, PROXY_LONG_EDGE, &calib);
        let blur = sharp::gauss(&full, 2.0);
        // Unscharf: Schwellen des Originals (Rauschen = Sensor, nicht Optik).
        let mb_ = sharp::measure_with(&blur, &th, PROXY_LONG_EDGE, &calib);
        let nb = estimate_noise(&blur, NOISE_STRIDE);
        let mb_eigen = sharp::measure(&blur, &nb, PROXY_LONG_EDGE, &calib);
        let e = json!({
            "file": name,
            "size": [full.width, full.height],
            "decode_ms": r2(dec),
            "sigma_y_klassen": noise.sigma[0].map(|v| r4(f64::from(v) * 1000.0)),
            "sigma_eff_klassen_x1000": th.sigma_eff.map(|v| r4(f64::from(v) * 1000.0)),
            "floor_aktiv": th.floor_used,
            "je_k": je_k,
            "start": map_stats(&m),
            "block_hist_grenzen": sharp::FRAC_BINS,
            "block_hist": sharp::frac_hist(&m),
            "gauss2": map_stats(&mb_),
            "gauss2_eigene_schwelle": map_stats(&mb_eigen),
        });
        println!("[n7] calib {e}");
        files.push(e);
        if name.contains("Z6III") {
            z6 = Some((full, noise));
        }
    }
    // Synthetisch: ISO-12 800-Rauschen auf Z6III-Niveau.
    let mut synth = json!(null);
    if let Some((full, noise)) = z6 {
        let s12800: [f32; lumen_gpu::NOISE_CLASSES] = noise.sigma[0].map(|v| v * ISO_12800_FAKTOR);
        // Reines Rauschen je Klasse: flaches Grau 1024^2, Pooling wie
        // 6048 -> 2560 (lange Kante 1024 -> 433).
        let pool_long = (1024.0 * f64::from(PROXY_LONG_EDGE)
            / f64::from(full.width.max(full.height)))
        .round() as u32;
        let mut flach = Vec::new();
        for kl in 0..lumen_gpu::NOISE_CLASSES {
            let img = sharp::flat(1024, 1024, sharp::class_mid(kl));
            let noisy = sharp::add_noise(&img, &s12800, 0x5eed + kl as u64);
            let est = estimate_noise(&noisy, NOISE_STRIDE);
            let mut je_k = Vec::new();
            for k in KS {
                let c = Calib { k_edge: k, ..calib };
                let m = sharp::measure(&noisy, &est, pool_long, &c);
                je_k.push(json!({
                    "k": k,
                    "px_over_prozent": r4(m.px_over as f64 * 100.0 / (1024.0 * 1024.0)),
                    "edges_prozent": r4(m.edges_fraction * 100.0),
                }));
            }
            flach.push(json!({
                "klasse": kl,
                "sigma_soll_x1000": r4(f64::from(s12800[kl]) * 1000.0),
                "sigma_geschaetzt_x1000": r4(f64::from(est.sigma[0][kl]) * 1000.0),
                "je_k": je_k,
            }));
        }
        // Z6III-Ausschnitt 2000^2 Mitte: Kanten bleiben erhalten?
        let q = [
            (full.width - 2000) / 2,
            (full.height - 2000) / 2,
            2000,
            2000,
        ];
        let crop = cut(&full, q);
        let noisy = sharp::add_noise(&crop, &s12800, 0xbeef);
        let est_n = estimate_noise(&noisy, NOISE_STRIDE);
        let mut kanten = Vec::new();
        for k in KS {
            let c = Calib { k_edge: k, ..calib };
            // Saubere Referenz mit den Schwellen des vollen Bildes.
            let th_c = Thresholds::from_noise(&noise, full.width.max(full.height), &c);
            let th_n = Thresholds::from_noise(&est_n, 2000, &c);
            let a = sharp::measure_tile(&crop, [0, 0, 2000, 2000], &th_c);
            let b = sharp::measure_tile(&noisy, [0, 0, 2000, 2000], &th_n);
            let sauber = a.iter().filter(|v| **v >= sharp::EDGE_MIN).count();
            let stark = a.iter().filter(|v| **v >= sharp::edge_code(0.5)).count();
            let beide = a
                .iter()
                .zip(&b)
                .filter(|(x, y)| **x >= sharp::EDGE_MIN && **y >= sharp::EDGE_MIN)
                .count();
            let beide_stark = a
                .iter()
                .zip(&b)
                .filter(|(x, y)| **x >= sharp::edge_code(0.5) && **y >= sharp::EDGE_MIN)
                .count();
            let falsch = a
                .iter()
                .zip(&b)
                .filter(|(x, y)| **x < sharp::EDGE_MIN && **y >= sharp::EDGE_MIN)
                .count();
            kanten.push(json!({
                "k": k,
                "sauber_prozent": r4(sauber as f64 * 100.0 / 4e6),
                "erhalten_prozent": r2(beide as f64 * 100.0 / sauber.max(1) as f64),
                "stark_erhalten_prozent": r2(beide_stark as f64 * 100.0 / stark.max(1) as f64),
                "neu_im_rauschen_prozent": r4(falsch as f64 * 100.0 / 4e6),
            }));
        }
        // Untergrenze: sauberer Verlauf 16 bit und 8 bit (Banding).
        let mut boden = Vec::new();
        for floor in [0.5f32, 1.0, 2.0] {
            for bits in [16u32, 8] {
                let g = sharp::gradient(1024, 1024, 0.02, 0.6, bits);
                let est = estimate_noise(&g, NOISE_STRIDE);
                let c = Calib {
                    sigma_floor: floor,
                    ..calib
                };
                let m = sharp::measure(&g, &est, 1024, &c);
                boden.push(json!({
                    "sigma_floor": floor, "bits": bits,
                    "sigma_geschaetzt_max": est.sigma[0].iter().copied().fold(0.0f32, f32::max),
                    "px_over_prozent": r4(m.px_over as f64 * 100.0 / (1024.0 * 1024.0)),
                    "floor_aktiv": m.thresholds.floor_used,
                }));
            }
        }
        synth = json!({
            "iso_faktor": ISO_12800_FAKTOR,
            "flach": flach,
            "z6_ausschnitt": kanten,
            "boden": boden,
            "sobel_noise_gain": sharp::sobel_noise_gain(),
        });
        println!("[n7] calib synth {synth}");
    }
    json!({ "mode": "calib", "calib": format!("{calib:?}"), "files": files, "synth": synth })
}

/// RGBA8 auf RGBA8 (gerade Alpha) blenden.
fn blend(base: &[u8], ov: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(base.len());
    for (b, o) in base.as_chunks::<4>().0.iter().zip(ov.as_chunks::<4>().0) {
        let a = f32::from(o[3]) / 255.0;
        for c in 0..3 {
            let v = f32::from(o[c]) * a + f32::from(b[c]) * (1.0 - a);
            out.push(v.round() as u8);
        }
        out.push(255);
    }
    out
}

fn write_png(path: &Path, size: [u32; 2], rgba: &[u8]) {
    let f = std::fs::File::create(path).expect("PNG anlegen");
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), size[0], size[1]);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()
        .expect("PNG-Kopf")
        .write_image_data(rgba)
        .expect("PNG-Daten");
}

fn mode_shot(gpu: &Gpu, path: &Path) -> Value {
    let (proxy, full) = decode(path);
    let calib = Calib::from_env();
    let noise = estimate_noise(&full, NOISE_STRIDE);
    let map = sharp::measure(&full, &noise, proxy.width.max(proxy.height), &calib);
    drop(full);
    let base = base_params();
    let size = sharp::pooled_size(proxy.width, proxy.height, SHOT_LONG);
    let dev = Developer::new(gpu, FORMAT);
    let src = SourceTexture::upload(gpu, &proxy).expect("Upload");
    let tex = dev
        .render_uncached_ref(
            gpu,
            &src,
            &base,
            RenderRef::whole(proxy.width, proxy.height, size),
            &mut |cmd, _| {
                gpu.queue.submit([cmd]);
                None
            },
        )
        .expect("render");
    wait(gpu);
    let bild = read_texture(gpu, &tex, 4);
    let geo = Geo::new(&base, proxy.width, proxy.height);
    let ov = Overlay::new(gpu, &map, &geo);
    let (ot, oview) = target(gpu, size, "shot-ov");
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let out_dir = PathBuf::from("spikes/n7-viewwindow/out");
    std::fs::create_dir_all(&out_dir).expect("out/");
    let mut dateien = Vec::new();
    for (mode, name) in [(1u32, "kanten"), (2, "heatmap")] {
        let u = ov_uniform(mode, &map, &calib, size);
        gpu.queue.submit([ov.encode(gpu, &u, &oview)]);
        wait(gpu);
        let o = read_texture(gpu, &ot, 4);
        let f = out_dir.join(format!("{stem}-{name}.png"));
        write_png(&f, size, &blend(&bild, &o));
        dateien.push(f.display().to_string());
    }
    let f = out_dir.join(format!("{stem}-ohne.png"));
    write_png(&f, size, &bild);
    dateien.push(f.display().to_string());
    json!({
        "mode": "shot", "size": size, "calib": format!("{calib:?}"),
        "stats": map_stats(&map), "files": dateien,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (modus, pfad) = match args.as_slice() {
        [m, p] => (m.as_str(), PathBuf::from(p)),
        _ => {
            eprintln!(
                "Aufruf: n7-viewwindow <prefetch|tile|peak|sharp|parity|calib|noisecheck|jpegcheck|tilecheck|shot> <datei|ordner>"
            );
            std::process::exit(2);
        }
    };
    let mut ergebnis = if modus == "calib" {
        mode_calib(&pfad)
    } else if modus == "noisecheck" {
        mode_noisecheck(&pfad)
    } else if modus == "jpegcheck" {
        mode_jpegcheck(&pfad)
    } else if modus == "tilecheck" {
        mode_tilecheck(&pfad)
    } else {
        let gpu = Gpu::headless().expect("GPU");
        println!(
            "[n7] Adapter {} ({:?}, {} {}), Rand {}",
            gpu.adapter_info.name,
            gpu.adapter_info.backend,
            gpu.adapter_info.driver,
            gpu.adapter_info.driver_info,
            EXPORT_TILE_BORDER
        );
        let mut e = match modus {
            "prefetch" => mode_prefetch(&gpu, &pfad),
            "tile" => mode_tile(&gpu, &pfad),
            "peak" => mode_peak(&gpu, &pfad),
            "sharp" => mode_sharp(&gpu, &pfad),
            "parity" => mode_parity(&gpu, &pfad),
            "shot" => mode_shot(&gpu, &pfad),
            other => {
                eprintln!("[n7] unbekannter Modus {other}");
                std::process::exit(2);
            }
        };
        e["adapter"] = adapter(&gpu);
        e
    };
    ergebnis["file"] = json!(pfad.display().to_string());
    let datei = format!("n7-{modus}.json");
    std::fs::write(
        &datei,
        serde_json::to_string_pretty(&ergebnis).expect("json"),
    )
    .expect("JSON schreiben");
    println!("[n7] geschrieben: {datei}");
}
