//! N7 Task 16: Lupen-Gates (`prefetch_render_ms`, `zoom_tile_ms`,
//! `zoom_tile_denoise_ms`, `sharpness_ms`, `sharpness_overlay_ms`) und die
//! Berichtswerte `prefetch_render_denoise_ms`, `sharpness_tile_ms`.
//!
//! Messweg wie der Spike Task 1 (`desktop/spikes/n7-viewwindow`, Ledger
//! Task 1), aber mit den Crate-Funktionen (`lumen_gpu::sharpness::measure`,
//! `measure_tile`, `Developer::render_sharpness_overlay`):
//!
//! - Decode einmal ueber `open_staged` (Proxy 2560 + voller Decode).
//! - Je Wert `runs` Laeufe zu 20 Wiederholungen nach mindestens 3
//!   Aufwaermrunden und mindestens 1 s Aufwaermen; p95 je Lauf nach
//!   naechstem Rang; Wert = schlechtestes p95 (Mittel der p95 im JSON).
//! - `prefetch_render_ms`: `invalidate_caches`, `SourceTexture::upload`
//!   (Proxy) + Warten, dann Develop `FRAME_EDIT` in Proxy-Ausgabegroesse ueber
//!   `render_timed` (GPU-Zeit aus `GpuTimer`); Summe Upload + GPU.
//!   `prefetch_render_denoise_ms` dasselbe mit Frame-Set `detail`
//!   (Rauschmodell auf dem Proxy).
//! - `zoom_tile_ms`: R = 3840 x 2160 in der Mitte der vollen Ausgabe
//!   (`FRAME_EDIT`), `source_window`; je Wiederholung `upload_window` +
//!   `render_uncached_ref` (alle Paesse gesammelt, eine Einreichung zwischen
//!   zwei Zeitstempeln) + `measure_tile` des Fensters. `zoom_tile_denoise_ms`
//!   dasselbe mit `detail` (Rauschmodell auf `Full`), R auf 6 MP gedeckelt.
//!   `sharpness_tile_ms` = `measure_tile` allein (Fenster von `zoom_tile_ms`).
//! - `sharpness_ms` = CPU-Zeit `measure(Full, Rauschmodell Full, Proxy-Kante)`.
//! - `sharpness_overlay_ms` = GPU-Zeit eines warmen Overlay-Passes (Kanten)
//!   in Proxy-Ausgabegroesse mit `FRAME_EDIT`-Geometrie: 10 gleiche Paesse
//!   ungestoppt davor in derselben Einreichung, Zeitstempel nur um den
//!   gemessenen Pass (nie ein Pass allein nach Leerlauf, Task 1 kalt
//!   4,35-4,55 ms). Heatmap wird gleich gemessen und berichtet.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lumen_gpu::sharpness::{Thresholds, measure, measure_tile};
use lumen_gpu::{
    DevelopParams, Developer, Gpu, GpuTimer, NoiseModel, OverlayMode, RenderRef, SharpnessTextures,
    SourceTexture, estimate_noise, frame_sets, output_size, source_window,
};
use lumen_raw::{DecoderRegistry, OpenOptions, Rgb16Image, StageEvent, open_staged};
use serde_json::{Value, json};

use crate::gate::LoupeResult;
use crate::measure::{PROXY_LONG_EDGE, frame_adjustments, median, percentile, round2};

/// Wiederholungen je Lauf, Aufwaermen (Task 1).
const REPS: usize = 20;
const WARMUP: usize = 3;
const WARMUP_MS: f64 = 1_000.0;
/// Rauschschaetzung wie die App (`NOISE_STRIDE`).
const NOISE_STRIDE: u32 = 2;
/// Kachel R und Deckel mit Entrauschen (Spec „Zoom“).
const ZOOM_R: [u32; 2] = [3840, 2160];
const CAP_DENOISE_PX: u64 = 6_000_000;
/// Ungestoppte Overlay-Paesse vor dem gemessenen (Task 1).
const OVERLAY_PRE: usize = 10;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DECODE_TIMEOUT: Duration = Duration::from_secs(180);

pub const METHOD: &str = "N7 Task 1/16: je Wert runs Laeufe x 20 nach >= 3 Aufwaermrunden und >= 1 s; p95 naechster Rang je Lauf, Wert = schlechtestes p95. prefetch: invalidate_caches + SourceTexture::upload(Proxy 2560) + render_timed FRAME_EDIT bzw. detail(Proxy-Modell) in Proxy-Ausgabegroesse (GPU-Zeit GpuTimer). zoom_tile: R 3840x2160 Mitte (denoise: <= 6 MP), source_window, upload_window (Task 16, ohne Schnitt) + render_uncached_ref (eine Einreichung zwischen Zeitstempeln) + measure_tile. sharpness_ms: measure(Full, Modell Full, Proxy-Kante). sharpness_overlay: render_sharpness_overlay in Proxy-Ausgabegroesse FRAME_EDIT, 10 Paesse ungestoppt davor, Zeitstempel nur um den gemessenen Pass; Gate = Kanten";

/// Ergebnis der Lupen-Messung.
pub struct LoupeMeasure {
    pub result: LoupeResult,
    pub json: Value,
}

/// Dekodierte Eingaben (fuer die Wiederholung unter `--retry-red-frames`).
pub struct LoupeInputs {
    proxy: Rgb16Image,
    full: Rgb16Image,
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn wait(gpu: &Gpu) -> Result<(), String> {
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map(|_| ())
        .map_err(|e| format!("poll: {e}"))
}

/// Proxy (2560) und voller Decode wie die App (`open_staged`).
pub fn decode(path: &Path, registry: &Arc<DecoderRegistry>) -> Result<LoupeInputs, String> {
    let opts = OpenOptions {
        proxy_long_edge: PROXY_LONG_EDGE,
        full: true,
        max_threads: None,
        ..OpenOptions::default()
    };
    let open = open_staged(path.to_path_buf(), opts, Arc::clone(registry));
    let mut proxy = None;
    let mut full = None;
    while proxy.is_none() || full.is_none() {
        match open.recv_timeout(DECODE_TIMEOUT) {
            Some(StageEvent::Editable { proxy: p, .. }) => proxy = Some(p),
            Some(StageEvent::Full { image, .. }) => full = Some(image),
            Some(StageEvent::Failed(e)) => return Err(format!("Decode {}: {e}", path.display())),
            Some(_) => {}
            None => return Err(format!("Decode {}: keine Stufe mehr", path.display())),
        }
    }
    match (proxy, full) {
        (Some(proxy), Some(full)) => Ok(LoupeInputs { proxy, full }),
        _ => Err("Decode unvollstaendig".to_string()),
    }
}

/// R mit Groesse `size` (gekappt auf `out_full`) um die Mitte `center`.
fn rect_at(center: [f64; 2], size: [u32; 2], out_full: [u32; 2]) -> [u32; 4] {
    let w = size[0].min(out_full[0]);
    let h = size[1].min(out_full[1]);
    let x = (center[0] - f64::from(w) / 2.0).round().max(0.0) as u32;
    let y = (center[1] - f64::from(h) / 2.0).round().max(0.0) as u32;
    [x.min(out_full[0] - w), y.min(out_full[1] - h), w, h]
}

/// Seitenmasse mit Flaeche <= `cap_px` und Seitenverhaeltnis von `size`.
fn capped(size: [u32; 2], cap_px: u64) -> [u32; 2] {
    let a = u64::from(size[0]) * u64::from(size[1]);
    if a <= cap_px {
        return size;
    }
    let f = (cap_px as f64 / a as f64).sqrt();
    let mut w = (f64::from(size[0]) * f).floor() as u32;
    let mut h = (f64::from(size[1]) * f).floor() as u32;
    while u64::from(w) * u64::from(h) > cap_px {
        if w >= h {
            w -= 1;
        } else {
            h -= 1;
        }
    }
    [w, h]
}

fn ziel(gpu: &Gpu, size: [u32; 2]) -> (wgpu::Texture, wgpu::TextureView) {
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench-loupe-out"),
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

/// GPU-Zeitstempel um eine Folge von Command-Buffern (Stempel in eigenen
/// Encodern davor und danach, `TIMESTAMP_QUERY_INSIDE_ENCODERS`).
struct Stempel {
    qs: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period_ns: f64,
}

impl Stempel {
    fn new(gpu: &Gpu) -> Result<Stempel, String> {
        let noetig =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if !gpu.device.features().contains(noetig) {
            return Err("keine Zeitstempel in Encodern".to_string());
        }
        Ok(Stempel {
            qs: gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("bench-loupe-stempel"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolve: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bench-loupe-stempel-resolve"),
                size: 16,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bench-loupe-stempel-read"),
                size: 16,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            period_ns: f64::from(gpu.queue.get_timestamp_period()),
        })
    }

    /// `pre` laeuft ungestoppt direkt vor `bufs` in derselben Einreichung;
    /// GPU-Spanne nur um `bufs` in ms.
    fn run_after(
        &self,
        gpu: &Gpu,
        pre: Vec<wgpu::CommandBuffer>,
        bufs: Vec<wgpu::CommandBuffer>,
    ) -> Result<f64, String> {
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
        let (tx, rx) = std::sync::mpsc::channel();
        self.read
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        wait(gpu)?;
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|e| format!("Zeitstempel: {e}"))?
            .map_err(|e| format!("Zeitstempel: {e}"))?;
        let t = {
            let d = self
                .read
                .slice(..)
                .get_mapped_range()
                .map_err(|e| format!("Zeitstempel: {e}"))?;
            let a = u64::from_le_bytes(d[0..8].try_into().unwrap_or([0; 8]));
            let b = u64::from_le_bytes(d[8..16].try_into().unwrap_or([0; 8]));
            (b > a).then(|| (b - a) as f64 * self.period_ns / 1e6)
        };
        self.read.unmap();
        t.ok_or_else(|| "Zeitstempel ohne Spanne".to_string())
    }
}

/// Teilzeiten einer Wiederholung (ms).
#[derive(Clone, Copy, Default)]
struct Probe {
    cut_ms: f64,
    upload_ms: f64,
    gpu_ms: f64,
    sharp_ms: f64,
}

impl Probe {
    fn total(self) -> f64 {
        self.cut_ms + self.upload_ms + self.gpu_ms + self.sharp_ms
    }
}

/// `runs` Laeufe zu `REPS` Wiederholungen nach dem Aufwaermen; Rueckgabe
/// schlechtestes p95 und JSON.
fn series(
    name: &str,
    runs: usize,
    mut f: impl FnMut() -> Result<Probe, String>,
) -> Result<(f64, Value), String> {
    let t = Instant::now();
    let mut n = 0;
    while n < WARMUP || ms(t) < WARMUP_MS {
        f()?;
        n += 1;
    }
    let mut laeufe = Vec::new();
    let mut p95s = Vec::new();
    for lauf in 0..runs.max(1) {
        let probes = (0..REPS).map(|_| f()).collect::<Result<Vec<_>, _>>()?;
        let col = |g: fn(&Probe) -> f64| probes.iter().map(g).collect::<Vec<f64>>();
        let total = col(|p| p.total());
        let p95 = percentile(&total, 95.0);
        p95s.push(p95);
        laeufe.push(json!({
            "lauf": lauf + 1,
            "p95_ms": round2(p95),
            "median_ms": round2(median(&total)),
            "cut_ms_median": round2(median(&col(|p| p.cut_ms))),
            "upload_ms_median": round2(median(&col(|p| p.upload_ms))),
            "gpu_ms_median": round2(median(&col(|p| p.gpu_ms))),
            "gpu_ms_p95": round2(percentile(&col(|p| p.gpu_ms), 95.0)),
            "sharp_ms_median": round2(median(&col(|p| p.sharp_ms))),
        }));
    }
    let worst = p95s.iter().copied().fold(f64::MIN, f64::max);
    let mean = p95s.iter().sum::<f64>() / p95s.len() as f64;
    eprintln!(
        "[loupe] {name}: schlechtester p95 {worst:.2} ms, Mittel {mean:.2} ms ({})",
        p95s.iter()
            .map(|v| format!("{v:.2}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    Ok((
        worst,
        json!({ "worst_p95_ms": round2(worst), "mean_p95_ms": round2(mean), "runs": laeufe }),
    ))
}

fn base_params() -> Result<DevelopParams, String> {
    Ok(DevelopParams::from_adjustments(&frame_adjustments()?))
}

/// Proxy-Upload + Develop in Proxy-Ausgabegroesse (`render_timed`).
fn prefetch(
    gpu: &Gpu,
    dev: &Developer,
    proxy: &Rgb16Image,
    p: &DevelopParams,
    runs: usize,
    name: &str,
) -> Result<(f64, Value), String> {
    let size = output_size(proxy.width, proxy.height, p);
    let (_t, view) = ziel(gpu, size);
    let mut timer = GpuTimer::new(gpu).ok_or("kein GpuTimer (TIMESTAMP_QUERY)")?;
    let (worst, mut j) = series(name, runs, || {
        dev.invalidate_caches();
        let t = Instant::now();
        let src = SourceTexture::upload(gpu, proxy).map_err(|e| e.to_string())?;
        wait(gpu)?;
        let upload_ms = ms(t);
        dev.render_timed(gpu, &src, p, &view, size, &mut timer)
            .map_err(|e| e.to_string())?;
        wait(gpu)?;
        for _ in 0..50 {
            timer.poll_results();
            if let Some(&g) = timer.drain_recorded().last() {
                return Ok(Probe {
                    upload_ms,
                    gpu_ms: g,
                    ..Probe::default()
                });
            }
            wait(gpu)?;
            std::thread::sleep(Duration::from_millis(1));
        }
        Err("kein Zeitstempel".to_string())
    })?;
    j["size"] = json!(size);
    j["passes"] = json!(dev.__last_pass_labels());
    Ok((worst, j))
}

/// Kachel R (Mitte der vollen Ausgabe, `ZOOM_R` auf `cap` gedeckelt) und
/// ihr Quellfenster; reine CPU-Geometrie, kein Geraet (`sharpness_tile_ms`
/// misst damit auch auf Software-Adaptern).
fn zoom_geometrie(full: &Rgb16Image, p: &DevelopParams, cap: u64) -> RenderRef {
    let src_size = [full.width, full.height];
    let out_full = output_size(full.width, full.height, p);
    let mitte = [f64::from(out_full[0]) / 2.0, f64::from(out_full[1]) / 2.0];
    let r = rect_at(mitte, capped(ZOOM_R, cap), out_full);
    RenderRef {
        src_size,
        window: source_window(p, src_size, out_full, r),
        out_size: out_full,
        out_tile: r,
    }
}

/// Zoom-Kachel: `upload_window` + Render (Stempel) + `measure_tile`.
#[allow(clippy::too_many_arguments)]
fn zoom(
    gpu: &Gpu,
    dev: &Developer,
    st: &Stempel,
    full: &Rgb16Image,
    p: &DevelopParams,
    cap: u64,
    th: &Thresholds,
    runs: usize,
    name: &str,
) -> Result<(f64, Value), String> {
    let rr = zoom_geometrie(full, p, cap);
    let (r, window) = (rr.out_tile, rr.window);
    let (worst, mut j) = series(name, runs, || {
        // Wie die App seit Task 16 (Optimierungsrunde): Fenster direkt aus
        // `full` hochladen, kein Ausschnitt mehr (`cut_ms` bleibt 0).
        let cut_ms = 0.0;
        let t = Instant::now();
        let src = SourceTexture::upload_window(gpu, full, window).map_err(|e| e.to_string())?;
        wait(gpu)?;
        let upload_ms = ms(t);
        let mut bufs = Vec::new();
        let _tex = dev
            .render_uncached_ref(gpu, &src, p, rr, &mut |cmd, _| {
                bufs.push(cmd);
                None
            })
            .map_err(|e| e.to_string())?;
        let gpu_ms = st.run_after(gpu, Vec::new(), bufs)?;
        let t = Instant::now();
        let maske = measure_tile(full, window, th);
        let sharp_ms = ms(t);
        std::hint::black_box(maske);
        Ok(Probe {
            cut_ms,
            upload_ms,
            gpu_ms,
            sharp_ms,
        })
    })?;
    j["r"] = json!(r);
    j["window"] = json!(window);
    j["passes"] = json!(dev.__last_pass_labels());
    Ok((worst, j))
}

/// Gemeinsamer Stand der Overlay-Serien.
#[derive(Clone, Copy)]
struct OverlayCx<'a> {
    gpu: &'a Gpu,
    dev: &'a Developer,
    st: &'a Stempel,
    tex: &'a SharpnessTextures,
    p: &'a DevelopParams,
    r: RenderRef,
}

/// Warmer Overlay-Pass in Proxy-Ausgabegroesse (`FRAME_EDIT`).
fn overlay(
    cx: &OverlayCx<'_>,
    mode: OverlayMode,
    runs: usize,
    name: &str,
) -> Result<(f64, Value), String> {
    let OverlayCx {
        gpu,
        dev,
        st,
        tex,
        p,
        r,
    } = *cx;
    // Eine Ausgabetextur fuer alle Paesse wie in der App (je Platz eine,
    // wiederverwendet; Optimierungsrunde Task 16).
    let mut ziel: Option<wgpu::Texture> = None;
    let (worst, mut j) = series(name, runs, || {
        let mut pre = Vec::new();
        for _ in 0..OVERLAY_PRE {
            let t = dev
                .render_sharpness_overlay_into(
                    gpu,
                    tex,
                    p,
                    r,
                    mode,
                    ziel.as_ref(),
                    &mut |cmd, _| {
                        pre.push(cmd);
                        None
                    },
                )
                .map_err(|e| e.to_string())?;
            ziel = Some(t);
        }
        let mut bufs = Vec::new();
        let t = dev
            .render_sharpness_overlay_into(gpu, tex, p, r, mode, ziel.as_ref(), &mut |cmd, _| {
                bufs.push(cmd);
                None
            })
            .map_err(|e| e.to_string())?;
        ziel = Some(t);
        Ok(Probe {
            gpu_ms: st.run_after(gpu, pre, bufs)?,
            ..Probe::default()
        })
    })?;
    j["size"] = json!([r.out_tile[2], r.out_tile[3]]);
    Ok((worst, j))
}

/// Overlay-Serien beider Anzeigearten (Gate = Kanten).
pub fn overlay_series(
    gpu: &Gpu,
    inputs: &LoupeInputs,
    runs: usize,
) -> Result<(f64, f64, Value), String> {
    let LoupeInputs { proxy, full } = inputs;
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    let st = Stempel::new(gpu)?;
    let noise = estimate_noise(full, NOISE_STRIDE);
    let map = measure(full, &noise, proxy.width.max(proxy.height));
    let edit = frame_sets::frame_edit(base_params()?);
    let size = output_size(proxy.width, proxy.height, &edit);
    let r = RenderRef::whole(map.src_size[0], map.src_size[1], size);
    let tex = SharpnessTextures::upload(gpu, &map).map_err(|e| e.to_string())?;
    let cx = OverlayCx {
        gpu,
        dev: &dev,
        st: &st,
        tex: &tex,
        p: &edit,
        r,
    };
    let (kanten, kj) = overlay(&cx, OverlayMode::Edges, runs, "sharpness_overlay_edges_ms")?;
    let (heat, hj) = overlay(&cx, OverlayMode::Heatmap, runs, "sharpness_overlay_heat_ms")?;
    Ok((kanten, heat, json!({ "edges": kj, "heatmap": hj })))
}

/// Nach der 4C-Wiederholung von `sharpness_overlay_ms`, wenn sie zaehlt:
/// Kanten-Serie im Block `loupe` (`json`) durch die der Wiederholung
/// (`retry`, JSON von `overlay_series`) ersetzen, damit der Block zu den
/// Werten oben passt; der Erstversuch bleibt unter `edges_first_attempt`
/// (Abschluss-Review R1 tooling). Heatmap bleibt vom Erstlauf (wie
/// `merge_loupe_overlay_retry`).
pub fn overlay_retry_in_json(json: &mut Value, retry: &Value) {
    let (Some(ov), Some(edges)) = (json.get_mut("sharpness_overlay"), retry.get("edges")) else {
        return;
    };
    if let Value::Object(o) = ov {
        if let Some(first) = o.insert("edges".into(), edges.clone()) {
            o.insert("edges_first_attempt".into(), first);
        }
        o.insert("edges_retry".into(), json!(true));
    }
}

/// Die ganze Lupen-Messung. `sharpness_ms` (und der Bericht
/// `sharpness_tile_ms`) ist reine CPU-Zeit und wird auf jedem Adapter
/// gemessen; die vier GPU-Werte nicht auf Software-Adaptern (die Gates SKIPpen
/// bzw. scheitern dort wie `core_p95`). Scheitert nur der GPU-Teil (z. B.
/// keine Zeitstempel in Encodern), steht der Grund in `gpu_error` und die
/// CPU-Werte bleiben (Abschluss-Review R1 tooling).
pub fn measure_loupe(
    gpu: &Gpu,
    path: &str,
    registry: &Arc<DecoderRegistry>,
    runs: usize,
) -> (LoupeMeasure, Option<LoupeInputs>) {
    let a = gpu.adapter_summary();
    let software = a.software || a.device_type == wgpu::DeviceType::Cpu;
    let inputs = match crate::measure::guarded(|| decode(Path::new(path), registry)) {
        Ok(i) => i,
        Err(e) => {
            return (
                LoupeMeasure {
                    result: LoupeResult {
                        error: Some(e.clone()),
                        ..LoupeResult::default()
                    },
                    json: json!({ "error": e }),
                },
                None,
            );
        }
    };
    let m = messen((!software).then_some(gpu), &inputs, runs);
    (m, Some(inputs))
}

/// Werte des ersten GPU-Teils (Vorab-Entwickeln, Zoom-Kachel).
struct GpuVorab {
    pre: (f64, Value),
    pre_dn: (f64, Value),
    tile: (f64, Value),
    tile_dn: (f64, Value),
}

fn gpu_vorab(
    gpu: &Gpu,
    inputs: &LoupeInputs,
    base: &DevelopParams,
    noise_full: &NoiseModel,
    th: &Thresholds,
    runs: usize,
) -> Result<GpuVorab, String> {
    let LoupeInputs { proxy, full } = inputs;
    let edit = frame_sets::frame_edit(base.clone());
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    let st = Stempel::new(gpu)?;
    // Vorab-Entwickeln.
    let detail_proxy = frame_sets::detail(base.clone(), estimate_noise(proxy, NOISE_STRIDE));
    let pre = prefetch(gpu, &dev, proxy, &edit, runs, "prefetch_render_ms")?;
    let pre_dn = prefetch(
        gpu,
        &dev,
        proxy,
        &detail_proxy,
        runs,
        "prefetch_render_denoise_ms",
    )?;
    // Zoom-Kachel.
    let detail_full = frame_sets::detail(base.clone(), *noise_full);
    let tile = zoom(
        gpu,
        &dev,
        &st,
        full,
        &edit,
        u64::MAX,
        th,
        runs,
        "zoom_tile_ms",
    )?;
    let tile_dn = zoom(
        gpu,
        &dev,
        &st,
        full,
        &detail_full,
        CAP_DENOISE_PX,
        th,
        runs,
        "zoom_tile_denoise_ms",
    )?;
    Ok(GpuVorab {
        pre,
        pre_dn,
        tile,
        tile_dn,
    })
}

/// CPU-Teil: `sharpness_tile_ms` (Fenster von `zoom_tile_ms`) und
/// `sharpness_ms` auf `Full`.
type CpuWerte = ((f64, Value), (f64, Value));

fn cpu_teil(
    inputs: &LoupeInputs,
    base: &DevelopParams,
    noise_full: &NoiseModel,
    th: &Thresholds,
    runs: usize,
) -> Result<CpuWerte, String> {
    let LoupeInputs { proxy, full } = inputs;
    let w0 = zoom_geometrie(full, &frame_sets::frame_edit(base.clone()), u64::MAX).window;
    let tile = series("sharpness_tile_ms", runs, || {
        let t = Instant::now();
        let m = measure_tile(full, w0, th);
        let sharp_ms = ms(t);
        std::hint::black_box(m);
        Ok(Probe {
            sharp_ms,
            ..Probe::default()
        })
    })?;
    let long_proxy = proxy.width.max(proxy.height);
    let sharp = series("sharpness_ms", runs, || {
        let t = Instant::now();
        let m = measure(full, noise_full, long_proxy);
        let sharp_ms = ms(t);
        std::hint::black_box(m);
        Ok(Probe {
            sharp_ms,
            ..Probe::default()
        })
    })?;
    Ok((tile, sharp))
}

/// `gpu = None`: Software-Adapter, nur der CPU-Teil. Reihenfolge wie bisher:
/// Vorab-Entwickeln, Zoom-Kachel, Schaerfe (CPU), Overlay.
fn messen(gpu: Option<&Gpu>, inputs: &LoupeInputs, runs: usize) -> LoupeMeasure {
    use crate::measure::guarded;
    let LoupeInputs { proxy, full } = inputs;
    let mut result = LoupeResult::default();
    let mut j = json!({
        "method": METHOD,
        "proxy": [proxy.width, proxy.height],
        "full": [full.width, full.height],
    });
    let vorab = guarded(|| {
        let base = base_params()?;
        let t = Instant::now();
        let noise_full = estimate_noise(full, NOISE_STRIDE);
        let sigma_ms = ms(t);
        let th = Thresholds::from_noise(&noise_full, full.width.max(full.height));
        Ok((base, noise_full, sigma_ms, th))
    });
    let (base, noise_full, sigma_ms, th) = match vorab {
        Ok(v) => v,
        Err(e) => {
            j["error"] = json!(e);
            result.error = Some(e);
            return LoupeMeasure { result, json: j };
        }
    };
    j["sigma_estimate_full_ms"] = json!(round2(sigma_ms));
    let gpu_fehler = |result: &mut LoupeResult, j: &mut Value, e: String| {
        j["gpu_error"] = json!(e);
        result.gpu_error = Some(e);
    };
    match gpu.map(|g| guarded(|| gpu_vorab(g, inputs, &base, &noise_full, &th, runs))) {
        None => j["gpu_skipped"] = json!("Software-Adapter, GPU-Werte nicht gemessen"),
        Some(Ok(v)) => {
            result.prefetch_render_ms = Some(v.pre.0);
            result.prefetch_render_denoise_ms = Some(v.pre_dn.0);
            result.zoom_tile_ms = Some(v.tile.0);
            result.zoom_tile_denoise_ms = Some(v.tile_dn.0);
            j["prefetch_render_ms"] = v.pre.1;
            j["prefetch_render_denoise_ms"] = v.pre_dn.1;
            j["zoom_tile_ms"] = v.tile.1;
            j["zoom_tile_denoise_ms"] = v.tile_dn.1;
        }
        Some(Err(e)) => gpu_fehler(&mut result, &mut j, e),
    }
    match guarded(|| cpu_teil(inputs, &base, &noise_full, &th, runs)) {
        Ok(((tile, tile_j), (sharp, sharp_j))) => {
            result.sharpness_tile_ms = Some(tile);
            result.sharpness_ms = Some(sharp);
            j["sharpness_tile_ms"] = tile_j;
            j["sharpness_ms"] = sharp_j;
        }
        Err(e) => {
            j["error"] = json!(e);
            result.error = Some(e);
        }
    }
    if let Some(g) = gpu
        && result.gpu_error.is_none()
    {
        match guarded(|| overlay_series(g, inputs, runs)) {
            Ok((kanten, heat, ov_j)) => {
                result.sharpness_overlay_ms = Some(kanten);
                result.sharpness_overlay_edges_ms = Some(kanten);
                result.sharpness_overlay_heat_ms = Some(heat);
                j["sharpness_overlay"] = ov_j;
            }
            Err(e) => gpu_fehler(&mut result, &mut j, e),
        }
    }
    LoupeMeasure { result, json: j }
}

/// `lumen-bench loupe-overlay DATEI [RUNS]`: nur die Overlay-Serien
/// (Diagnose, Optimierungsrunde Task 16).
pub fn overlay_diag(path: &str, runs: usize) -> std::process::ExitCode {
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("kein GPU-Geraet: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let registry = Arc::new(DecoderRegistry::with_builtin());
    let r = decode(Path::new(path), &registry).and_then(|i| overlay_series(&gpu, &i, runs));
    match r {
        Ok((k, h, _)) => {
            println!("[loupe-overlay] Kanten {k:.2} ms, Heatmap {h:.2} ms");
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("[loupe-overlay] FEHLER {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// VmHWM bzw. VmRSS des Prozesses in MB (Linux; sonst `None`).
fn status_mb(feld: &str) -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let z = s.lines().find(|l| l.starts_with(feld))?;
    let kb: f64 = z.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024.0)
}

/// VmHWM auf VmRSS zuruecksetzen (`clear_refs` 5).
fn hwm_zuruecksetzen() -> bool {
    std::fs::write("/proc/self/clear_refs", "5").is_ok()
}

/// Ein Schritt: Spitze ueber dem Stand davor und was danach bleibt (MB).
fn mem_schritt<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let vor = status_mb("VmRSS:").unwrap_or(0.0);
    hwm_zuruecksetzen();
    let r = f();
    let spitze = status_mb("VmHWM:").unwrap_or(0.0);
    let nach = status_mb("VmRSS:").unwrap_or(0.0);
    println!(
        "[loupe-mem] {name}: Spitze +{:.1} MB, bleibt +{:.1} MB (RSS vor {vor:.1}, Spitze {spitze:.1})",
        spitze - vor,
        nach - vor
    );
    r
}

/// `lumen-bench loupe-mem DATEI`: CPU-Speicher je Quelle der Lupe, jeder
/// Schritt einzeln (Diagnose, Optimierungsrunde N7 Task 16).
pub fn mem_diag(path: &str) -> std::process::ExitCode {
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("kein GPU-Geraet: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let registry = Arc::new(DecoderRegistry::with_builtin());
    println!(
        "[loupe-mem] Start RSS {:.1} MB",
        status_mb("VmRSS:").unwrap_or(0.0)
    );
    let inputs = match mem_schritt("Decode (Datei + LibRaw + Full + Proxy)", || {
        decode(Path::new(path), &registry)
    }) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("[loupe-mem] FEHLER {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let full = &inputs.full;
    let mb = |b: usize| b as f64 / 1_048_576.0;
    println!(
        "[loupe-mem] Groessen: Full {:.1} MB, Proxy {:.1} MB",
        mb(full.data.len() * 2),
        mb(inputs.proxy.data.len() * 2)
    );
    let noise = mem_schritt("estimate_noise(Full, 2)", || estimate_noise(full, 2));
    let map = mem_schritt("Schaerfe measure(Full)", || {
        measure(full, &noise, PROXY_LONG_EDGE)
    });
    mem_schritt("Proxy-Upload (SourceTexture)", || {
        SourceTexture::upload(&gpu, &inputs.proxy).map(|_| ())
    })
    .ok();
    mem_schritt("Schaerfe-Texturen hochladen", || {
        SharpnessTextures::upload(&gpu, &map).map(|_| ())
    })
    .ok();
    let r = rect_at(
        [f64::from(full.width) / 2.0, f64::from(full.height) / 2.0],
        ZOOM_R,
        [full.width, full.height],
    );
    mem_schritt("Zoom-Kachel: upload_window + measure_tile", || {
        let up = SourceTexture::upload_window(&gpu, full, r).map(|_| ());
        let k = measure_tile(full, r, &map.thresholds);
        (up.is_ok(), k.len())
    });
    std::process::ExitCode::SUCCESS
}

/// Seitenfehler des Prozesses (minflt, majflt) aus `/proc/self/stat`.
fn faults() -> (u64, u64) {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    // Feld 2 (comm) kann Leerzeichen enthalten: ab der letzten Klammer zaehlen.
    let rest = s.rsplit_once(')').map_or("", |(_, r)| r);
    let f: Vec<&str> = rest.split_whitespace().collect();
    // rest[0] = Feld 3 (state); minflt = Feld 10, majflt = Feld 12.
    let n = |i: usize| f.get(i).and_then(|v| v.parse().ok()).unwrap_or(0);
    (n(7), n(9))
}

/// CPU des Threads (Feld 39) und deren Takt in MHz, Drossel-Zaehler
/// (Kern + Paket) aller CPUs.
fn cpu_takt() -> (u64, u64, u64) {
    let s = std::fs::read_to_string("/proc/thread-self/stat").unwrap_or_default();
    let rest = s.rsplit_once(')').map_or("", |(_, r)| r);
    let cpu: u64 = rest
        .split_whitespace()
        .nth(36)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let lies = |p: String| {
        std::fs::read_to_string(p)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0)
    };
    let mhz = lies(format!(
        "/sys/devices/system/cpu/cpu{cpu}/cpufreq/scaling_cur_freq"
    )) / 1000;
    let mut drossel = 0;
    for c in 0..64 {
        let b = format!("/sys/devices/system/cpu/cpu{c}/thermal_throttle");
        if !Path::new(&b).exists() {
            break;
        }
        drossel += lies(format!("{b}/core_throttle_count"));
        drossel += lies(format!("{b}/package_throttle_count"));
    }
    (cpu, mhz, drossel)
}

/// Unfreiwillige Kontextwechsel des Prozesses (alle Threads).
fn nonvoluntary() -> u64 {
    let mut sum = 0;
    if let Ok(d) = std::fs::read_dir("/proc/self/task") {
        for t in d.flatten() {
            let s = std::fs::read_to_string(t.path().join("status")).unwrap_or_default();
            for l in s.lines() {
                if let Some(v) = l.strip_prefix("nonvoluntary_ctxt_switches:") {
                    sum += v.trim().parse::<u64>().unwrap_or(0);
                }
            }
        }
    }
    sum
}

/// Ausgewaehlte Zaehler aus `/proc/vmstat` (Kompaktierung, THP).
fn vmstat() -> [u64; 4] {
    let s = std::fs::read_to_string("/proc/vmstat").unwrap_or_default();
    let mut v = [0u64; 4];
    for l in s.lines() {
        let mut it = l.split_whitespace();
        let (Some(k), Some(n)) = (it.next(), it.next()) else {
            continue;
        };
        let i = match k {
            "compact_stall" => 0,
            "thp_fault_alloc" => 1,
            "pgmajfault" => 2,
            "allocstall_normal" => 3,
            _ => continue,
        };
        v[i] = n.parse().unwrap_or(0);
    }
    v
}

/// `lumen-bench upload-trace DATEI [N]`: N Wiederholungen wie
/// `prefetch_render_ms` (Proxy-Upload + Develop `FRAME_EDIT`), je
/// Wiederholung Phasen des Uploads, `poll`, Seitenfehler, Kontextwechsel,
/// Kompaktierung (Diagnose N7 Task 16 Fix-Runde 3, kein Gate).
pub fn upload_trace(path: &str, n: usize) -> std::process::ExitCode {
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("kein GPU-Geraet: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let registry = Arc::new(DecoderRegistry::with_builtin());
    let inputs = match decode(Path::new(path), &registry) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("[upload-trace] FEHLER {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let Ok(base) = base_params() else {
        return std::process::ExitCode::FAILURE;
    };
    let edit = frame_sets::frame_edit(base);
    let dev = Developer::new(&gpu, FORMAT);
    dev.wait_variants();
    let proxy = &inputs.proxy;
    let size = output_size(proxy.width, proxy.height, &edit);
    let (_t, view) = ziel(&gpu, size);
    let Some(mut timer) = GpuTimer::new(&gpu) else {
        return std::process::ExitCode::FAILURE;
    };
    let ms = |ns: u64| ns as f64 / 1e6;
    let mut zeilen = Vec::with_capacity(n);
    for i in 0..n {
        dev.invalidate_caches();
        let (f0, j0) = faults();
        let nv0 = nonvoluntary();
        let vm0 = vmstat();
        let (_, _, dr0) = cpu_takt();
        let t = Instant::now();
        let Ok(src) = SourceTexture::upload(&gpu, proxy) else {
            return std::process::ExitCode::FAILURE;
        };
        let t_up = t.elapsed();
        let (cpu, mhz, dr1) = cpu_takt();
        let ph = lumen_gpu::__last_upload_phases();
        let (f1, _) = faults();
        let tp = Instant::now();
        if wait(&gpu).is_err() {
            return std::process::ExitCode::FAILURE;
        }
        let t_poll = tp.elapsed();
        let (f2, j2) = faults();
        let upload = (t_up + t_poll).as_secs_f64() * 1e3;
        let _ = dev.render_timed(&gpu, &src, &edit, &view, size, &mut timer);
        let _ = wait(&gpu);
        timer.poll_results();
        let g = timer.drain_recorded().last().copied().unwrap_or(f64::NAN);
        drop(src);
        let nv1 = nonvoluntary();
        let vm1 = vmstat();
        zeilen.push((
            i,
            upload,
            [ms(ph[0]), ms(ph[1]), ms(ph[2]), t_poll.as_secs_f64() * 1e3],
            [f1 - f0, f2 - f1, j2 - j0],
            nv1 - nv0,
            [
                vm1[0] - vm0[0],
                vm1[1] - vm0[1],
                vm1[2] - vm0[2],
                vm1[3] - vm0[3],
            ],
            g,
            (cpu, mhz, dr1 - dr0),
        ));
    }
    let mut ups: Vec<f64> = zeilen.iter().map(|z| z.1).collect();
    ups.sort_by(f64::total_cmp);
    let med = ups[ups.len() / 2];
    println!(
        "[upload-trace] n {n}, Upload+poll Median {med:.2} ms, p95 {:.2}, max {:.2}, Umrechnung {}",
        ups[ups.len() * 95 / 100],
        ups[ups.len() - 1],
        if lumen_gpu::__upload_per_f16c() {
            "F16C"
        } else {
            "LUT"
        }
    );
    for z in &zeilen {
        let auffaellig = z.1 > med + 5.0;
        if auffaellig || z.0 < 3 || z.0 % 50 == 0 {
            println!(
                "[upload-trace] {} #{}: upload {:.2} ms = anlegen {:.2} + umrechnen {:.2} + write_texture {:.2} (+ rest) + poll {:.2}; minflt upload {} poll {}, majflt {}; unfreiw. Wechsel {}; compact_stall {} thp_fault_alloc {} pgmajfault {} allocstall {}; GPU {:.2} ms; CPU {} {} MHz, Drossel +{}",
                if auffaellig { "AUSREISSER" } else { "normal" },
                z.0,
                z.1,
                z.2[0],
                z.2[1],
                z.2[2],
                z.2[3],
                z.3[0],
                z.3[1],
                z.3[2],
                z.4,
                z.5[0],
                z.5[1],
                z.5[2],
                z.5[3],
                z.6,
                z.7.0,
                z.7.1,
                z.7.2
            );
        }
    }
    // Mittel der Phasen normal vs. Ausreisser.
    let mittel = |sel: &dyn Fn(f64) -> bool| {
        let v: Vec<_> = zeilen.iter().filter(|z| sel(z.1)).collect();
        let k = v.len().max(1) as f64;
        let mut s = [0.0; 4];
        let mut fl = 0.0;
        for z in &v {
            for (a, b) in s.iter_mut().zip(z.2) {
                *a += b / k;
            }
            fl += (z.3[0] + z.3[1]) as f64 / k;
        }
        (v.len(), s, fl)
    };
    for (name, r) in [
        ("normal", mittel(&|u| u <= med + 5.0)),
        ("ausreisser", mittel(&|u| u > med + 5.0)),
    ] {
        println!(
            "[upload-trace] Mittel {name} ({}): anlegen {:.2}, umrechnen {:.2}, write_texture {:.2}, poll {:.2} ms, minflt {:.0}",
            r.0, r.1[0], r.1[1], r.1[2], r.1[3], r.2
        );
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Abschluss-Review R1 tooling: zaehlt die Overlay-Wiederholung, zeigt
    /// der Block `loupe` die Kanten-Serie der Wiederholung (passend zu den
    /// Werten oben), der Erstversuch bleibt daneben.
    #[test]
    fn overlay_wiederholung_ersetzt_kanten_im_json() {
        let mut j = json!({ "method": "x", "sharpness_overlay": {
            "edges": { "worst_p95_ms": 1.9 },
            "heatmap": { "worst_p95_ms": 1.2 },
        }});
        let retry = json!({
            "edges": { "worst_p95_ms": 1.5 },
            "heatmap": { "worst_p95_ms": 1.1 },
        });
        overlay_retry_in_json(&mut j, &retry);
        let ov = &j["sharpness_overlay"];
        assert_eq!(ov["edges"]["worst_p95_ms"], 1.5);
        assert_eq!(ov["edges_first_attempt"]["worst_p95_ms"], 1.9);
        assert_eq!(ov["edges_retry"], true);
        assert_eq!(ov["heatmap"]["worst_p95_ms"], 1.2);
        // Ohne Overlay-Block (Messung gescheitert) bleibt alles, wie es ist.
        let mut leer = json!({ "error": "x" });
        overlay_retry_in_json(&mut leer, &retry);
        assert_eq!(leer, json!({ "error": "x" }));
    }

    #[test]
    fn deckel_haelt_seitenverhaeltnis() {
        let c = capped(ZOOM_R, CAP_DENOISE_PX);
        assert!(u64::from(c[0]) * u64::from(c[1]) <= CAP_DENOISE_PX);
        assert_eq!(capped(ZOOM_R, u64::MAX), ZOOM_R);
        let r = rect_at([3000.0, 2000.0], ZOOM_R, [6048, 4032]);
        assert_eq!(r, [1080, 920, 3840, 2160]);
    }
}
