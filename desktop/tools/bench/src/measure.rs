//! Messung ueber `open_staged` (der App-Pfad nach F3) und die GPU-Zeit des
//! Develop-Passes ueber `GpuTimer` (`core_p95`).
//!
//! Alle Decode-Zeiten kommen aus `StageEvent::elapsed_ms`, zaehlen also ab
//! vor dem Oeffnen der Datei. `editable_ms` = `Editable`-Ereignis plus
//! Upload des Proxys; nach F3 ist das der volle Decode + `box_downscale`.
//! Ein `half_size`-Decode wird nicht mehr gemessen (nicht der App-Pfad).
//!
//! Die Frame-Messung laeuft zweimal mit je eigenem `GpuTimer`: auf dem Proxy
//! (`core_p95`, Gate) und auf dem Drag-Proxy (`drag_p95`, nur Diagnose,
//! Spec N3 „Drag-Proxy“).
//!
//! N4 (Builder-Ruling 1): die Frame-Sets `FRAME_EDIT` (`edit_p95`) und
//! `heavy` (`heavy_p95`, `heavy_drag_p95`) aus `lumen_gpu::frame_sets` sind
//! harte Gates, je eine eigene Serie mit eigenem `GpuTimer`. Jede Serie
//! nennt die Pipeline-Variante, mit der sie gerendert wurde
//! (`Variant::label`); vor der Messung wartet sie auf alle Varianten
//! (`Developer::wait_variants`), misst also die spezifische.
//!
//! Masken-Wirkungs-Textur (Manuel E2 = A, Task 10): `core`, `drag`, `edit`
//! und `heavy` sind Reglerzuege (`Jitter::Exposure`, Cache-Treffer),
//! `heavy_drag` ist ein Maskenzug (`Jitter::MaskCentre`, Masken-Pass in
//! jedem Frame auf dem Drag-Proxy). Nur Diagnose: `edit_maskpass` und
//! `heavy_maskpass` (Maskenzug auf dem vollen Proxy = erster voller Frame
//! nach einem Zug). Jede N4-Serie nennt `mask_passes` (Masken-Paesse in den
//! gemessenen Frames).
//!
//! N5 (Plan Task 8): Frame-Set `frame_sets::detail` mit dem Rauschmodell
//! `estimate_noise(proxy, 2)`: `detail` (voller Proxy, Reglerzug, Caches
//! warm, Gate `detail_p95`), `denoise_drag` (Entrauschen-Ziehbild
//! `min(960, drag_proxy_long_edge)`, Zug am Luminanz-Regler, Gate
//! `denoise_drag_ms`), `denoise_proxy` (voller Proxy, Zug am Luminanz-Regler,
//! Gate `denoise_proxy_ms`); Diagnose `denoise_pass_proxy`/`denoise_pass_drag`
//! = p50 nur des Vorpasses. Jede Serie nennt `denoise_passes` und
//! `detail_passes`. `editable_ms` enthaelt seit N5 die Proxy-Schaetzung
//! (Ruling 3: die App schaetzt im selben `PrepareJob::Proxy` vor dem Upload).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lumen_core::adjustments::Adjustments;
use lumen_core::mask::MaskShape;
use lumen_gpu::{
    DevelopParams, Developer, Gpu, GpuTimer, SourceTexture, Variant, estimate_noise, frame_sets,
    output_size,
};
use lumen_raw::{
    DecoderRegistry, EmbeddedPreview, OpenOptions, RawSource, Rgb16Image, StageEvent,
    box_downscale, decode_preview_rgba8, drag_proxy_long_edge, open_staged,
};
use serde_json::{Value, json};

/// Lange Kante des Proxys (Spec: max. 2560).
pub const PROXY_LONG_EDGE: u32 = 2560;
const FRAME_RENDERS: usize = 200;
const FRAME_WARMUP: usize = 5;
const PREVIEW_RUNS: usize = 10;
/// Mindestkanten der Vorschau-Messung; `u32::MAX` = groesste Vorschau.
const PREVIEW_EDGES: [u32; 3] = [2560, 1600, u32::MAX];
/// Hoechstens so lange auf eine Stufe warten.
const STAGE_TIMEOUT: Duration = Duration::from_secs(120);
/// Golden-Sets: Quelle der Frame-Einstellungen (`combo-pv2`, `hsl-mix`,
/// `curve-s`).
const SETS_JSON: &str = include_str!("../../../../tests-fixtures/goldens/sets.json");
/// Beschreibung der Frame-Einstellungen fuer das JSON.
pub const FRAME_ADJUSTMENTS: &str =
    "combo-pv2 + vibrance 0.3 + HSL aus hsl-mix + Kurve aus curve-s";
/// Beschreibung von `FRAME_EDIT` fuer das JSON.
pub const FRAME_EDIT_DESC: &str = "Basis + Linse nikon-d7100-dx-wide + 1 Verlauf + 1 Radial";
/// Beschreibung von `heavy` fuer das JSON.
pub const HEAVY_DESC: &str =
    "Basis + Linse nikon-d7100-dx-wide + TCA 0.6/-0.6 + 4 Verlaeufe + 4 Radial";
/// Beschreibung von `frame_sets::detail` fuer das JSON (N5).
pub const DETAIL_DESC: &str = "Basis + highlightRecovery 0.5 + sharpness 0.5 + localContrast 0.4 + noiseReduction 0.4 + noiseReductionColor 0.5 + noiseReductionDetail 0.5, Rauschmodell estimate_noise(proxy, 2)";
/// Lange Kante des Entrauschen-Ziehbilds hoechstens (Ruling 15).
const DENOISE_DRAG_MAX_EDGE: u32 = 960;
/// Schrittweite der Rauschschaetzung im Bench wie in der App (Ruling 3).
const NOISE_STRIDE: u32 = 2;
/// `method`-Text der Datei-Messung.
pub const FILE_METHOD: &str = "open_staged, elapsed_ms ab vor dem Oeffnen; editable = Editable + Rauschschaetzung estimate_noise(proxy, 2) + Upload des Proxys (wie die App im PrepareJob::Proxy); noise_estimate_proxy_ms = Schaetzung allein; Median";

/// Median (bei gerader Anzahl Mittel der beiden mittleren Werte).
pub fn median(v: &[f64]) -> f64 {
    percentile(v, 50.0)
}

/// Perzentil nach naechstem Rang (Nearest-Rank); leere Eingabe ergibt 0.
pub fn percentile(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    if (p - 50.0).abs() < f64::EPSILON && s.len().is_multiple_of(2) {
        let i = s.len() / 2;
        return (s[i - 1] + s[i]) / 2.0;
    }
    let rank = ((p / 100.0) * s.len() as f64).ceil() as usize;
    s[rank.clamp(1, s.len()) - 1]
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

pub fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// Fuehrt `f` aus, faengt Panics ab und liefert Fehler als Text.
pub fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err("Panic".to_string()))
}

/// Zeiten eines Laufs in ms ab vor dem Oeffnen der Datei.
#[derive(Debug, Clone, PartialEq)]
pub struct RunTimes {
    pub preview_ms: Option<f64>,
    /// `Editable`-Ereignis + Rauschschaetzung + Upload.
    pub editable_ms: f64,
    pub full_ms: f64,
    /// Rauschschaetzung auf dem Proxy allein (in `editable_ms` enthalten).
    pub noise_estimate_ms: f64,
}

/// Zeiten, Proxy und Masse des vollen Bildes eines Laufs.
pub type RunOutcome = (RunTimes, Option<Rgb16Image>, Option<(u32, u32)>);

/// Wertet die Stufen eines `open_staged`-Laufs aus. `estimate` schaetzt das
/// Rauschmodell des Proxys, `upload` laedt ihn danach hoch; beide liefern
/// ihre Dauer in ms, beide zaehlen zu `editable_ms` (Reihenfolge wie in der
/// App). Rueckgabe: Zeiten, der Proxy und die Masse des vollen Bildes.
pub fn run_times(
    events: impl IntoIterator<Item = StageEvent>,
    mut estimate: impl FnMut(&Rgb16Image) -> f64,
    mut upload: impl FnMut(&Rgb16Image) -> Result<f64, String>,
) -> Result<RunOutcome, String> {
    let mut preview_ms = None;
    let mut editable = None;
    let mut full = None;
    for ev in events {
        match ev {
            StageEvent::Preview { elapsed_ms, .. } => preview_ms = Some(elapsed_ms),
            StageEvent::Editable {
                proxy, elapsed_ms, ..
            } => {
                let est = estimate(&proxy);
                let up = upload(&proxy).map_err(|e| format!("Upload des Proxys: {e}"))?;
                editable = Some((elapsed_ms + est + up, est, proxy));
            }
            StageEvent::Full {
                image, elapsed_ms, ..
            } => full = Some((elapsed_ms, (image.width, image.height))),
            StageEvent::Failed(e) => return Err(format!("Decode: {e}")),
            // `recv_timeout` liefert sie nicht; Bench misst sie nicht.
            StageEvent::FileSize(_) | StageEvent::Fingerprint(_) => {}
        }
    }
    let (editable_ms, noise_estimate_ms, proxy) = editable.ok_or("Stufe bearbeitbar fehlt")?;
    let (full_ms, dims) = full.ok_or("Stufe voll fehlt")?;
    Ok((
        RunTimes {
            preview_ms,
            editable_ms,
            full_ms,
            noise_estimate_ms,
        },
        Some(proxy),
        Some(dims),
    ))
}

/// Stufen eines `StagedOpen` als Iterator, bis der Kanal zu ist.
struct Stufen(lumen_raw::StagedOpen);

impl Iterator for Stufen {
    type Item = StageEvent;
    fn next(&mut self) -> Option<StageEvent> {
        self.0.recv_timeout(STAGE_TIMEOUT)
    }
}

/// Laedt den Proxy hoch und wartet auf die GPU; ohne GPU 0 ms.
fn upload_ms(gpu: Option<&Gpu>, proxy: &Rgb16Image) -> Result<f64, String> {
    let Some(gpu) = gpu else { return Ok(0.0) };
    let t = Instant::now();
    let tex = SourceTexture::upload(gpu, proxy).map_err(|e| e.to_string())?;
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    drop(tex);
    Ok(ms(t))
}

/// Rauschschaetzung auf dem Proxy wie in der App; Dauer in ms.
fn estimate_ms(proxy: &Rgb16Image) -> f64 {
    let t = Instant::now();
    std::hint::black_box(estimate_noise(proxy, NOISE_STRIDE));
    ms(t)
}

/// Ein Lauf: `open_staged` wie in der App (Proxy 2560, Full an).
fn staged_run(
    path: &str,
    gpu: Option<&Gpu>,
    registry: &Arc<DecoderRegistry>,
) -> Result<RunOutcome, String> {
    let opts = OpenOptions {
        proxy_long_edge: PROXY_LONG_EDGE,
        full: true,
        max_threads: None,
        ..OpenOptions::default()
    };
    let open = open_staged(PathBuf::from(path), opts, Arc::clone(registry));
    run_times(Stufen(open), estimate_ms, |p| upload_ms(gpu, p))
}

/// Mediane einer Datei ueber `runs` Laeufe nach einem Aufwaermlauf.
pub struct FileMeasure {
    pub json: Value,
    pub preview_ms: Option<f64>,
    pub editable_ms: Option<f64>,
    pub full_ms: Option<f64>,
    /// Proxy aus der Datei selbst, fuer die Frame-Messung.
    pub proxy: Option<Rgb16Image>,
}

fn megapixels(w: u32, h: u32) -> f64 {
    f64::from(w) * f64::from(h) / 1e6
}

/// Misst `path` mit `runs` frischen Laeufen (plus einem Aufwaermlauf, der
/// die Datei in den Page-Cache holt). `gpu` = Ziel des Proxy-Uploads.
pub fn measure_file(
    path: &str,
    runs: usize,
    gpu: Option<&Gpu>,
    registry: &Arc<DecoderRegistry>,
) -> FileMeasure {
    let name = file_name(path);
    let fehler = |bytes: u64, msg: String| FileMeasure {
        json: json!({ "name": name, "bytes": bytes, "error": msg }),
        preview_ms: None,
        editable_ms: None,
        full_ms: None,
        proxy: None,
    };
    let bytes = match std::fs::metadata(path) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return fehler(0, "fehlt".to_string());
        }
        Err(e) => return fehler(0, e.to_string()),
    };
    if let Err(e) = guarded(|| staged_run(path, gpu, registry)) {
        return fehler(bytes, format!("Aufwaermlauf: {e}"));
    }
    let mut laeufe = Vec::with_capacity(runs);
    let mut proxy = None;
    let mut dims = None;
    for _ in 0..runs {
        match guarded(|| staged_run(path, gpu, registry)) {
            Ok((t, p, d)) => {
                laeufe.push(t);
                proxy = p;
                dims = d;
            }
            Err(e) => return fehler(bytes, e),
        }
    }
    let pdims = proxy.as_ref().map_or((0, 0), |p| (p.width, p.height));
    let mut m = file_json(
        &name,
        bytes,
        &laeufe,
        pdims,
        dims.unwrap_or((0, 0)),
        gpu.is_some(),
    );
    m.proxy = proxy;
    m
}

/// Mediane und JSON einer Datei aus ihren Laeufen (ohne Proxy).
fn file_json(
    name: &str,
    bytes: u64,
    laeufe: &[RunTimes],
    (pw, ph): (u32, u32),
    (fw, fh): (u32, u32),
    proxy_upload: bool,
) -> FileMeasure {
    let previews: Vec<f64> = laeufe.iter().filter_map(|t| t.preview_ms).collect();
    // Vorschau nur, wenn jeder Lauf eine hatte.
    let preview_ms =
        (previews.len() == laeufe.len() && !previews.is_empty()).then(|| median(&previews));
    let editable: Vec<f64> = laeufe.iter().map(|t| t.editable_ms).collect();
    let full: Vec<f64> = laeufe.iter().map(|t| t.full_ms).collect();
    let schaetzung: Vec<f64> = laeufe.iter().map(|t| t.noise_estimate_ms).collect();
    let editable_ms = (!editable.is_empty()).then(|| median(&editable));
    let full_ms = (!full.is_empty()).then(|| median(&full));
    let noise_ms = (!schaetzung.is_empty()).then(|| median(&schaetzung));
    FileMeasure {
        json: json!({
            "name": name,
            "bytes": bytes,
            "runs": laeufe.len(),
            "megapixels": round2(megapixels(fw, fh)),
            "full": [fw, fh],
            "proxy": [pw, ph],
            "proxy_megapixels": round2(megapixels(pw, ph)),
            "preview_ms": preview_ms.map(round2),
            "editable_ms": editable_ms.map(round2),
            "full_ms": full_ms.map(round2),
            "noise_estimate_proxy_ms": noise_ms.map(round2),
            "proxy_upload": proxy_upload,
            "method": FILE_METHOD,
        }),
        preview_ms,
        editable_ms,
        full_ms,
        proxy: None,
    }
}

/// Einstellungen des Golden-Sets `id` aus `sets.json`.
pub fn set_adjustments(id: &str) -> Result<Adjustments, String> {
    let sets: Value = serde_json::from_str(SETS_JSON).map_err(|e| e.to_string())?;
    let s = sets
        .as_array()
        .and_then(|a| a.iter().find(|s| s["id"] == id))
        .ok_or_else(|| format!("Set {id} fehlt in sets.json"))?;
    serde_json::from_value(s["adjustments"].clone()).map_err(|e| format!("{id}: {e}"))
}

/// Frame-Einstellungen mit jeder umgesetzten Stufe an: `combo-pv2` +
/// Dynamik 0.3 + HSL-Mischer aus `hsl-mix` + Tonkurve aus `curve-s` (N3:
/// tb-ci erzwingt Stufe 7c mit < 8 ms auf der UHD 630).
pub fn frame_adjustments() -> Result<Adjustments, String> {
    let mut a = set_adjustments("combo-pv2")?;
    a.vibrance = 0.3;
    a.hsl = set_adjustments("hsl-mix")?.hsl;
    a.tone_curve = set_adjustments("curve-s")?.tone_curve;
    Ok(a)
}

/// Ergebnis der Frame-Messung.
pub struct FrameMeasure {
    pub json: Value,
    pub core_p95_ms: Option<f64>,
    /// p95 auf dem Drag-Proxy (eigener `GpuTimer`), nur Diagnose.
    pub drag_p95_ms: Option<f64>,
    /// p95 von `FRAME_EDIT` auf dem Proxy (Gate).
    pub edit_p95_ms: Option<f64>,
    /// p95 von `heavy` auf dem Proxy (Gate, 9,6 ms).
    pub heavy_p95_ms: Option<f64>,
    /// p95 von `heavy` auf dem Drag-Proxy (Gate).
    pub heavy_drag_p95_ms: Option<f64>,
    /// p95 von `FRAME_EDIT` mit Maskenzug auf dem Proxy (nur Diagnose).
    pub edit_maskpass_p95_ms: Option<f64>,
    /// p95 von `heavy` mit Maskenzug auf dem Proxy (nur Diagnose).
    pub heavy_maskpass_p95_ms: Option<f64>,
    /// p95 von `detail` auf dem Proxy, Reglerzug (Gate `detail_p95`).
    pub detail_p95_ms: Option<f64>,
    /// p95 von `detail` auf dem Entrauschen-Ziehbild, Luminanz-Zug (Gate).
    pub denoise_drag_ms: Option<f64>,
    /// p95 von `detail` auf dem Proxy, Luminanz-Zug (Gate).
    pub denoise_proxy_ms: Option<f64>,
    /// p50 nur des Vorpasses auf dem Proxy (nur Diagnose).
    pub denoise_pass_proxy_ms: Option<f64>,
    /// p50 nur des Vorpasses auf dem Entrauschen-Ziehbild (nur Diagnose).
    pub denoise_pass_drag_ms: Option<f64>,
}

/// Was sich je Frame einer Serie aendert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jitter {
    /// Reglerzug: Belichtung um die Basis (Masken-Wirkung aus dem Cache).
    Exposure,
    /// Maskenzug: Mitte der ersten Radialmaske um `((i % 21) - 10) * 1e-5`
    /// (Masken-Pass in jedem Frame).
    MaskCentre,
    /// Zug am Luminanz-Regler: `noise_reduction` um `((i % 21) - 10) * 1e-4`
    /// (Entrauschen-Vorpass und Detail-Cache in jedem Frame).
    NoiseReduction,
}

/// Parameter des Frames `i` einer Serie mit `jitter`.
fn frame_params(base: &DevelopParams, i: usize, jitter: Jitter) -> DevelopParams {
    let d = (i % 21) as f64 - 10.0;
    let mut p = base.clone();
    match jitter {
        Jitter::Exposure => p.adjustments.exposure = base.adjustments.exposure + d / 100.0,
        Jitter::MaskCentre => {
            if let Some(r) = p.masks.iter_mut().find_map(|m| match &mut m.shape {
                MaskShape::Radial(r) => Some(r),
                MaskShape::Linear(_) => None,
            }) {
                r.center.u += d * 1e-5;
            }
        }
        Jitter::NoiseReduction => {
            p.adjustments.noise_reduction = base.adjustments.noise_reduction + d * 1e-4;
        }
    }
    p
}

/// Zeiten einer Frame-Serie auf einer Quelle.
struct FrameTimes {
    p95_ms: Option<f64>,
    wall: Vec<f64>,
    timed: usize,
    timestamps: bool,
    /// Variante des letzten Renders der Serie.
    variant: Variant,
    /// Masken-Paesse in den gemessenen Frames (ohne Aufwaermen).
    mask_passes: u64,
    /// Entrauschen-Vorpaesse in den gemessenen Frames (ohne Aufwaermen).
    denoise_passes: u64,
    /// Detail-Cache-Paesse in den gemessenen Frames (ohne Aufwaermen).
    detail_passes: u64,
}

/// JSON-Block einer gemessenen Serie (N4 `edit`, `heavy`, `heavy_drag`, N5
/// `detail`, `denoise_drag`, `denoise_proxy`): `p95_ms`, `wall_ms_p50`,
/// `timed_frames`, `variant` (`Variant::label`), `mask_passes`,
/// `denoise_passes`, `detail_passes`, `error` = null.
fn series_json(t: &FrameTimes) -> Value {
    json!({
        "p95_ms": t.p95_ms.map(round2),
        "wall_ms_p50": round2(median(&t.wall)),
        "timed_frames": t.timed,
        "variant": t.variant.label(),
        "mask_passes": t.mask_passes,
        "denoise_passes": t.denoise_passes,
        "detail_passes": t.detail_passes,
        "error": null,
    })
}

/// Rendert `FRAME_WARMUP + FRAME_RENDERS` Frames von `img` mit eigenem
/// `GpuTimer` (p95 der letzten 30 Frames) und misst die Wandzeit je Render
/// inkl. `poll(Wait)`. Das Ziel hat `output_size(img, base)`; je Frame
/// aendert sich nur, was `jitter` sagt (`frame_params`).
fn time_frames(
    gpu: &Gpu,
    dev: &Developer,
    img: &Rgb16Image,
    base: &DevelopParams,
    jitter: Jitter,
) -> Result<FrameTimes, String> {
    let src = SourceTexture::upload(gpu, img).map_err(|e| e.to_string())?;
    let size = output_size(img.width, img.height, base);
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench-target"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FRAME_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut timer = GpuTimer::new(gpu);
    let mut wall = Vec::with_capacity(FRAME_RENDERS);
    let mut timed = 0;
    let zaehler = || {
        (
            dev.__mask_passes(),
            dev.__denoise_passes(),
            dev.__detail_passes(),
        )
    };
    let mut paesse_start = zaehler();
    for i in 0..FRAME_WARMUP + FRAME_RENDERS {
        if i == FRAME_WARMUP {
            paesse_start = zaehler();
            if let Some(t) = timer.as_mut() {
                t.invalidate();
            }
        }
        let p = frame_params(base, i, jitter);
        let t = Instant::now();
        match timer.as_mut() {
            Some(timer) => dev.render_timed(gpu, &src, &p, &view, size, timer),
            None => dev.render(gpu, &src, &p, &view, size),
        }
        .map_err(|e| e.to_string())?;
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        let n = timer.as_mut().map_or(0, GpuTimer::poll_results);
        if i >= FRAME_WARMUP {
            wall.push(ms(t));
            timed += n;
        }
    }
    Ok(FrameTimes {
        p95_ms: timer.as_ref().and_then(GpuTimer::core_p95),
        wall,
        timed,
        timestamps: timer.is_some(),
        variant: dev.__last_variant(),
        mask_passes: dev.__mask_passes() - paesse_start.0,
        denoise_passes: dev.__denoise_passes() - paesse_start.1,
        detail_passes: dev.__detail_passes() - paesse_start.2,
    })
}

/// Diagnose: nur der Entrauschen-Vorpass von `img` (`__time_denoise_only`,
/// rechnet immer), `FRAME_WARMUP + FRAME_RENDERS` Frames mit eigenem
/// `GpuTimer`, Luminanz-Zug. Rueckgabe: p50 der letzten 30 Frames.
fn time_denoise_only(
    gpu: &Gpu,
    dev: &Developer,
    img: &Rgb16Image,
    base: &DevelopParams,
) -> Result<Option<f64>, String> {
    let src = SourceTexture::upload(gpu, img).map_err(|e| e.to_string())?;
    let Some(mut timer) = GpuTimer::new(gpu) else {
        return Ok(None);
    };
    for i in 0..FRAME_WARMUP + FRAME_RENDERS {
        if i == FRAME_WARMUP {
            timer.invalidate();
        }
        let p = frame_params(base, i, Jitter::NoiseReduction);
        dev.__time_denoise_only(gpu, &src, &p, &mut timer)
            .map_err(|e| e.to_string())?;
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        timer.poll_results();
    }
    Ok(timer.p50())
}

/// Entrauschen-Serien (`denoise_proxy`, `denoise_drag`, Vorpass-Diagnose)
/// nur auf Hardware messen (Task 11): auf Software-Adaptern rechnet jeder der
/// 4 x 205 Frames den ganzen Vorpass, die Gates sind dort ohnehin SKIP.
fn entrauschen_serien_messen(adapter: &lumen_gpu::AdapterSummary) -> bool {
    !adapter.software && adapter.device_type != wgpu::DeviceType::Cpu
}

/// Platzhalter einer nicht gemessenen Serie (Software-Adapter, Task 11).
const NICHT_GEMESSEN: &str = "Software-Adapter, nicht gemessen";

/// Ausgabeformat des Entwicklers wie in der App (`Rgba8Unorm`).
const FRAME_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// GPU-Zeit des Develop-Passes auf `proxy`: `core_p95` aus `GpuTimer`
/// (letzte 30 Frames), daneben Wandzeit je Render inkl. `poll(Wait)`.
/// Danach dieselbe Serie auf dem Drag-Proxy (`drag_proxy_long_edge`,
/// `box_downscale` aus dem Proxy) mit eigenem Timer: `drag_p95`, nicht im Gate.
/// Dann die N4-Serien, je mit eigenem Timer: `FRAME_EDIT` auf dem Proxy
/// (`edit_p95`), `heavy` auf dem Proxy (`heavy_p95`) und auf dem Drag-Proxy
/// (`heavy_drag_p95`, Maskenzug). Alle mit der spezifischen Variante.
/// Dann die Diagnose-Serien `edit_maskpass`/`heavy_maskpass`
/// (Maskenzug auf dem Proxy, nicht im Gate). Zuletzt N5: `detail` auf dem
/// Proxy (Reglerzug, `detail_p95`), `denoise_proxy` (Proxy) und
/// `denoise_drag` (Entrauschen-Ziehbild) mit Luminanz-Zug, dann die
/// Vorpass-Diagnose auf beiden Groessen (nur auf Hardware,
/// `entrauschen_serien_messen`). Rauschmodell aus dem Proxy.
pub fn bench_frame(gpu: &Gpu, proxy: &Rgb16Image) -> Result<FrameMeasure, String> {
    let a = frame_adjustments()?;
    let base = DevelopParams::from_adjustments(&a);
    let dev = Developer::new(gpu, FRAME_FORMAT);
    // Spec „Pipeline-Varianten“: gemessen wird die spezifische Variante.
    dev.wait_variants();
    let voll = time_frames(gpu, &dev, proxy, &base, Jitter::Exposure)?;
    let drag_edge = drag_proxy_long_edge(proxy.width.max(proxy.height));
    let drag_img = box_downscale(proxy, drag_edge);
    let drag = time_frames(gpu, &dev, &drag_img, &base, Jitter::Exposure)?;
    let edit_params = frame_sets::frame_edit(base.clone());
    let edit = time_frames(gpu, &dev, proxy, &edit_params, Jitter::Exposure)?;
    let heavy_params = frame_sets::heavy(base.clone());
    let heavy = time_frames(gpu, &dev, proxy, &heavy_params, Jitter::Exposure)?;
    let heavy_drag = time_frames(gpu, &dev, &drag_img, &heavy_params, Jitter::MaskCentre)?;
    let edit_maskpass = time_frames(gpu, &dev, proxy, &edit_params, Jitter::MaskCentre)?;
    let heavy_maskpass = time_frames(gpu, &dev, proxy, &heavy_params, Jitter::MaskCentre)?;
    // N5: Modell wie die App vor `Editable` (Ruling 3).
    let detail_params = frame_sets::detail(base, estimate_noise(proxy, NOISE_STRIDE));
    let detail = time_frames(gpu, &dev, proxy, &detail_params, Jitter::Exposure)?;
    // Entrauschen-Ziehbild (Ruling 15): ist es nicht kleiner als das
    // Ziehbild, rendert die App auf dem Ziehbild.
    let denoise_edge = DENOISE_DRAG_MAX_EDGE.min(drag_edge);
    let denoise_img = box_downscale(proxy, denoise_edge);
    let (denoise_proxy, denoise_drag, pass_proxy, pass_drag) =
        if entrauschen_serien_messen(&gpu.adapter_summary()) {
            (
                Some(time_frames(
                    gpu,
                    &dev,
                    proxy,
                    &detail_params,
                    Jitter::NoiseReduction,
                )?),
                Some(time_frames(
                    gpu,
                    &dev,
                    &denoise_img,
                    &detail_params,
                    Jitter::NoiseReduction,
                )?),
                time_denoise_only(gpu, &dev, proxy, &detail_params)?,
                time_denoise_only(gpu, &dev, &denoise_img, &detail_params)?,
            )
        } else {
            (None, None, None, None)
        };
    let serie_oder_grund = |t: &Option<FrameTimes>| {
        t.as_ref()
            .map_or_else(|| json!({ "skipped": NICHT_GEMESSEN }), series_json)
    };
    let json = json!({
            "proxy": [proxy.width, proxy.height],
            "renders": FRAME_RENDERS,
            "adjustments": FRAME_ADJUSTMENTS,
            "timestamps": voll.timestamps,
            "timed_frames": voll.timed,
            "core_p95_ms": voll.p95_ms.map(round2),
            "gpu_wall_ms_p50": round2(median(&voll.wall)),
            "gpu_wall_ms_p95": round2(percentile(&voll.wall, 95.0)),
            "drag_edge": drag_edge,
            "drag_proxy": [drag_img.width, drag_img.height],
            "drag_timed_frames": drag.timed,
            "drag_p95_ms": drag.p95_ms.map(round2),
            "drag_wall_ms_p50": round2(median(&drag.wall)),
            "variant": voll.variant.label(),
            "drag_variant": drag.variant.label(),
            "edit": series_json(&edit),
            "edit_set": FRAME_EDIT_DESC,
            "heavy": series_json(&heavy),
            "heavy_drag": series_json(&heavy_drag),
            "heavy_set": HEAVY_DESC,
            "edit_maskpass": series_json(&edit_maskpass),
            "heavy_maskpass": series_json(&heavy_maskpass),
            "detail": series_json(&detail),
            "denoise_proxy": serie_oder_grund(&denoise_proxy),
            "denoise_drag": serie_oder_grund(&denoise_drag),
            "detail_set": DETAIL_DESC,
            "denoise_drag_edge": denoise_edge,
            "denoise_drag_proxy": [denoise_img.width, denoise_img.height],
            "denoise_pass_proxy_ms_p50": pass_proxy.map(round2),
            "denoise_pass_drag_ms_p50": pass_drag.map(round2),
            "method": "core_p95: GpuTimer (TIMESTAMP_QUERY um den Develop-Pass), p95 der letzten 30 Frames; gpu_wall: render + submit + device.poll(Wait); drag_*: gleiche Serie auf dem Drag-Proxy mit eigenem GpuTimer, nur Diagnose; edit/heavy/heavy_drag: N4-Frame-Sets mit eigenem GpuTimer (heavy_drag auf dem Drag-Proxy); variant = Pipeline-Variante der Serie; core/drag/edit/heavy: Reglerzug (Belichtung, Masken-Wirkung aus dem Cache), heavy_drag/edit_maskpass/heavy_maskpass: Maskenzug (Mitte der ersten Radialmaske, Masken-Pass je Frame, im Zeitbereich); *_maskpass nur Diagnose; mask_passes = Masken-Paesse in den gemessenen Frames; N5: detail = Frame-Set detail auf dem Proxy, Reglerzug (Belichtung, Entrauschen und Detail-Cache aus dem Cache, Gate detail_p95); denoise_proxy/denoise_drag = detail mit Zug am Luminanz-Regler (noiseReduction um 1e-4, Vorpass + Detail-Cache + Develop je Frame im Zeitbereich) auf dem Proxy bzw. dem Entrauschen-Ziehbild min(960, drag_edge) (Gates denoise_proxy_ms, denoise_drag_ms); denoise_pass_*_ms_p50 = p50 nur des Vorpasses (immer gerechnet, nur Diagnose); denoise_passes/detail_passes = Paesse in den gemessenen Frames; Rauschmodell estimate_noise(proxy, 2)",
            "adapter": adapter_json(gpu),
    });
    Ok(FrameMeasure {
        json,
        core_p95_ms: voll.p95_ms,
        drag_p95_ms: drag.p95_ms,
        edit_p95_ms: edit.p95_ms,
        heavy_p95_ms: heavy.p95_ms,
        heavy_drag_p95_ms: heavy_drag.p95_ms,
        edit_maskpass_p95_ms: edit_maskpass.p95_ms,
        heavy_maskpass_p95_ms: heavy_maskpass.p95_ms,
        detail_p95_ms: detail.p95_ms,
        denoise_drag_ms: denoise_drag.as_ref().and_then(|t| t.p95_ms),
        denoise_proxy_ms: denoise_proxy.as_ref().and_then(|t| t.p95_ms),
        denoise_pass_proxy_ms: pass_proxy,
        denoise_pass_drag_ms: pass_drag,
    })
}

pub fn adapter_json(gpu: &Gpu) -> Value {
    let i = &gpu.adapter_info;
    json!({
        "name": i.name,
        "backend": format!("{:?}", i.backend),
        "device_type": format!("{:?}", i.device_type),
        "driver": i.driver,
        "driver_info": i.driver_info,
    })
}

/// Misst `runs` Laeufe von `f`, liefert Median in ms und das letzte Ergebnis.
fn time_runs<T>(runs: usize, mut f: impl FnMut() -> Result<T, String>) -> Result<(f64, T), String> {
    let mut times = Vec::with_capacity(runs);
    let mut last = None;
    for _ in 0..runs {
        let t = Instant::now();
        let r = guarded(&mut f)?;
        times.push(ms(t));
        last = Some(r);
    }
    last.map(|r| (median(&times), r))
        .ok_or_else(|| "runs=0".to_string())
}

/// Oeffnen + Vorschau waehlen und kopieren (Stufe 1 ohne Dekodieren).
fn extract_preview(path: &str, min_long_edge: u32) -> Result<EmbeddedPreview, String> {
    let src = RawSource::open(Path::new(path)).map_err(|e| e.to_string())?;
    DecoderRegistry::with_builtin()
        .embedded_preview(&src, min_long_edge)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "keine Vorschau".to_string())
}

/// Stufe 1 je Mindestkante: Extraktion, Dekodieren zu RGBA8 und beides zusammen.
pub fn bench_preview(path: &str) -> Value {
    let name = file_name(path);
    let mut out = Vec::new();
    for min in PREVIEW_EDGES {
        let edge = if min == u32::MAX {
            json!("groesste")
        } else {
            json!(min)
        };
        let r = (|| -> Result<Value, String> {
            let (extract, p) = time_runs(PREVIEW_RUNS, || extract_preview(path, min))?;
            let (dec, (w, h, _)) = time_runs(PREVIEW_RUNS, || {
                decode_preview_rgba8(&p).map_err(|e| e.to_string())
            })?;
            let (total, _) = time_runs(PREVIEW_RUNS, || {
                let p = extract_preview(path, min)?;
                decode_preview_rgba8(&p).map_err(|e| e.to_string())
            })?;
            Ok(json!({
                "min_long_edge": edge,
                "jpeg": [p.width, p.height],
                "orientation": p.orientation,
                "rgba": [w, h],
                "jpeg_bytes": p.jpeg.len(),
                "extract_ms": round2(extract),
                "decode_ms": round2(dec),
                "total_ms": round2(total),
            }))
        })();
        out.push(r.unwrap_or_else(|e| json!({ "min_long_edge": edge, "error": e })));
    }
    json!({ "name": name, "runs": PREVIEW_RUNS, "previews": out })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_gpu::estimate_noise;
    use lumen_raw::{RawError, RawMeta};

    fn bild(w: u32, h: u32) -> Rgb16Image {
        Rgb16Image {
            width: w,
            height: h,
            data: vec![0; (w * h * 3) as usize],
        }
    }

    #[test]
    fn bearbeitbar_aus_editable_ereignis() {
        let events = vec![
            StageEvent::Preview {
                width: 4,
                height: 2,
                rgba: vec![0; 32],
                elapsed_ms: 90.0,
            },
            StageEvent::Editable {
                proxy: bild(4, 2),
                meta: RawMeta::default(),
                format: None,
                elapsed_ms: 1000.0,
            },
            StageEvent::Full {
                image: bild(8, 4),
                meta: RawMeta::default(),
                elapsed_ms: 1001.0,
            },
        ];
        let mut hochgeladen = Vec::new();
        let mut geschaetzt = Vec::new();
        let (t, proxy, voll) = run_times(
            events,
            |p| {
                geschaetzt.push((p.width, p.height));
                3.0
            },
            |p| {
                hochgeladen.push((p.width, p.height));
                Ok(5.0)
            },
        )
        .unwrap();
        // editable = Editable-Ereignis + Schaetzung + Upload des Proxys (N5
        // Ruling 3), nie aus `half_ms`.
        assert_eq!(
            t,
            RunTimes {
                preview_ms: Some(90.0),
                editable_ms: 1008.0,
                full_ms: 1001.0,
                noise_estimate_ms: 3.0,
            }
        );
        assert_eq!(hochgeladen, vec![(4, 2)]);
        assert_eq!(geschaetzt, vec![(4, 2)]);
        assert_eq!(proxy.map(|p| (p.width, p.height)), Some((4, 2)));
        assert_eq!(voll, Some((8, 4)));
    }

    #[test]
    fn fehler_und_fehlende_stufen() {
        let fehler = run_times(
            vec![StageEvent::Failed(RawError::Unsupported {
                detail: "x".to_string(),
            })],
            |_| 0.0,
            |_| Ok(1.0),
        );
        assert!(fehler.unwrap_err().starts_with("Decode: "));
        // Kanal zu ohne Full -> Fehler, nicht still 0 ms.
        let ohne_full = run_times(
            vec![StageEvent::Editable {
                proxy: bild(2, 2),
                meta: RawMeta::default(),
                format: None,
                elapsed_ms: 10.0,
            }],
            |_| 0.0,
            |_| Ok(1.0),
        );
        assert!(ohne_full.unwrap_err().contains("voll"));
        let upload = run_times(
            vec![StageEvent::Editable {
                proxy: bild(2, 2),
                meta: RawMeta::default(),
                format: None,
                elapsed_ms: 10.0,
            }],
            |_| 0.0,
            |_| Err("kaputt".to_string()),
        );
        assert!(upload.unwrap_err().contains("kaputt"));
    }

    #[test]
    fn median_ungerade_und_gerade() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), 2.5);
        assert_eq!(median(&[]), 0.0);
    }

    #[test]
    fn perzentil_nearest_rank() {
        let v: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(percentile(&v, 95.0), 95.0);
        assert_eq!(percentile(&v, 100.0), 100.0);
        assert_eq!(percentile(&[7.0], 95.0), 7.0);
    }

    #[test]
    fn frame_mit_allen_n2_stufen() {
        let a = frame_adjustments().unwrap();
        assert_eq!((a.exposure, a.contrast, a.highlights), (0.7, 0.3, -0.6));
        assert_eq!((a.shadows, a.temperature), (0.4, 0.2));
        assert_eq!(a.vibrance, 0.3);
        let hsl = a.hsl.expect("HSL-Mischer an");
        assert_eq!(hsl.hue.red, 0.5);
        assert_eq!(hsl.saturation.blue, -0.8);
        assert_eq!(hsl.luminance.green, 0.4);
        // Seit N5 Task 9 kann das WGSL jede Stufe; das Frame-Set misst
        // ohne Entrauschen (das misst das Set `detail`).
        assert!(!lumen_gpu::denoise_active(&a));
    }

    #[test]
    fn frame_set_hat_kurve() {
        let a = frame_adjustments().unwrap();
        let kurve = set_adjustments("curve-s").unwrap().tone_curve;
        assert!(kurve.is_some(), "curve-s ohne Kurve");
        assert_eq!(a.tone_curve, kurve);
        assert_eq!(a.hsl, set_adjustments("hsl-mix").unwrap().hsl);
        assert_eq!(a.vibrance, 0.3);
        assert!(FRAME_ADJUSTMENTS.ends_with("+ Kurve aus curve-s"));
    }

    fn uhd630_ergebnis() -> crate::gate::BenchResult {
        crate::gate::BenchResult {
            preview_ms: Some(100.0),
            editable_ms: Some(400.0),
            full_ms: Some(1200.0),
            core_p95_ms: Some(5.0),
            timestamps: true,
            frame_error: None,
            drag_p95_ms: Some(50.0),
            edit_p95_ms: Some(6.0),
            heavy_p95_ms: Some(7.0),
            heavy_drag_p95_ms: Some(4.0),
            edit_maskpass_p95_ms: None,
            heavy_maskpass_p95_ms: None,
            detail_p95_ms: Some(8.0),
            denoise_drag_ms: Some(13.0),
            denoise_proxy_ms: Some(90.0),
            denoise_pass_proxy_ms: None,
            denoise_pass_drag_ms: None,
            export_ms: None,
            export_web_ms: None,
            export_bg_core_p95_ms: None,
            export_error: None,
            export_bg_error: None,
            loupe: Default::default(),
            adapter: lumen_gpu::AdapterSummary {
                name: "Intel(R) UHD Graphics 630 (CFL GT2)".to_string(),
                device_type: wgpu::DeviceType::IntegratedGpu,
                backend: wgpu::Backend::Vulkan,
                software: false,
            },
        }
    }

    #[test]
    fn entrauschen_serien_nur_auf_hardware() {
        // Task 11: auf WARP/lavapipe rechnet jeder Frame der Entrauschen-Serien
        // den ganzen Vorpass (205 Frames je Serie); die Gates SKIPpen dort ohnehin.
        let mut a = uhd630_ergebnis().adapter;
        assert!(entrauschen_serien_messen(&a));
        a.software = true;
        assert!(!entrauschen_serien_messen(&a));
        a.software = false;
        a.device_type = wgpu::DeviceType::Cpu;
        assert!(!entrauschen_serien_messen(&a));
    }

    #[test]
    fn drag_messung_nicht_im_gate() {
        use crate::gate::{GateProfile, check_gate};
        let rep = check_gate(&uhd630_ergebnis(), &GateProfile::Testbox.limits());
        assert!(rep.failures.is_empty(), "{:?}", rep.failures);
        assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    }

    #[test]
    fn heavy_drag_ist_im_gate() {
        use crate::gate::{GateProfile, check_gate};
        let mut r = uhd630_ergebnis();
        r.heavy_drag_p95_ms = Some(50.0);
        let rep = check_gate(&r, &GateProfile::Testbox.limits());
        assert_eq!(rep.failures.len(), 1, "{:?}", rep.failures);
        assert!(
            rep.failures[0].starts_with("FEHLER heavy_drag_p95"),
            "{}",
            rep.failures[0]
        );
    }

    #[test]
    fn serie_nennt_variante() {
        // Seit Task 2 traegt jede N4-Serie ihre Pipeline-Variante.
        let t = FrameTimes {
            p95_ms: Some(7.456),
            wall: vec![8.0, 9.0, 10.0],
            timed: 30,
            timestamps: true,
            variant: Variant::UBER,
            mask_passes: 3,
            denoise_passes: 4,
            detail_passes: 5,
        };
        let b = series_json(&t);
        assert_eq!(b["variant"], "develop-m1-t1-l1-d1");
        assert_eq!(b["p95_ms"], 7.46);
        assert_eq!(b["wall_ms_p50"], 9.0);
        assert_eq!(b["timed_frames"], 30);
        assert_eq!(b["mask_passes"], 3);
        assert_eq!(b["denoise_passes"], 4);
        assert_eq!(b["detail_passes"], 5);
        assert!(b["error"].is_null(), "{b}");
        let ohne = series_json(&FrameTimes {
            p95_ms: None,
            variant: Variant::PLAIN,
            ..t
        });
        assert!(ohne["p95_ms"].is_null());
        assert_eq!(ohne["variant"], "develop-m0-t0-l0");
    }

    /// Ein Geraet je Testprozess (wie `common::golden::gpu_fuer_test`).
    fn gpu_fuer_test() -> &'static Gpu {
        static GPU: std::sync::OnceLock<Gpu> = std::sync::OnceLock::new();
        GPU.get_or_init(|| Gpu::headless().expect("GPU fuer den Test noetig"))
    }

    /// Kleiner Verlauf: die Zaehlung der Masken-Paesse haengt nicht von der
    /// Groesse ab.
    fn verlauf(w: u32, h: u32) -> Rgb16Image {
        let mut data = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                data.push((x * 65535 / (w - 1)) as u16);
                data.push((y * 65535 / (h - 1)) as u16);
                data.push(((x + y) * 65535 / (w + h - 2)) as u16);
            }
        }
        Rgb16Image {
            width: w,
            height: h,
            data,
        }
    }

    fn serie(params: &DevelopParams, jitter: Jitter) -> Value {
        let gpu = gpu_fuer_test();
        let dev = Developer::new(gpu, FRAME_FORMAT);
        dev.wait_variants();
        let t = time_frames(gpu, &dev, &verlauf(160, 106), params, jitter).expect("Serie");
        series_json(&t)
    }

    fn basis() -> DevelopParams {
        DevelopParams::from_adjustments(&frame_adjustments().unwrap())
    }

    #[test]
    fn edit_und_heavy_treffen_cache() {
        // Reglerzug: die Masken-Wirkung kommt aus dem Cache.
        for (name, p) in [
            ("edit", frame_sets::frame_edit(basis())),
            ("heavy", frame_sets::heavy(basis())),
        ] {
            let b = serie(&p, Jitter::Exposure);
            let n = b["mask_passes"].as_u64().expect("mask_passes");
            assert!(n <= 1, "{name}: {n} Masken-Paesse");
        }
    }

    #[test]
    fn heavy_drag_ist_maskenzug() {
        // Maskenzug: in jedem gemessenen Frame ein Masken-Pass.
        let b = serie(&frame_sets::heavy(basis()), Jitter::MaskCentre);
        assert_eq!(b["mask_passes"], FRAME_RENDERS as u64, "{b}");
    }

    #[test]
    fn maskpass_serien_nicht_im_gate() {
        use crate::gate::{GateProfile, check_gate};
        let mut r = uhd630_ergebnis();
        r.edit_maskpass_p95_ms = Some(50.0);
        r.heavy_maskpass_p95_ms = Some(50.0);
        let rep = check_gate(&r, &GateProfile::Testbox.limits());
        assert!(rep.failures.is_empty(), "{:?}", rep.failures);
    }

    fn detail_basis() -> DevelopParams {
        let img = verlauf(160, 106);
        frame_sets::detail(basis(), estimate_noise(&img, 2))
    }

    #[test]
    fn detail_trifft_caches() {
        // Reglerzug (Belichtung): Entrauschen und Detail-Cache aus dem Cache.
        let b = serie(&detail_basis(), Jitter::Exposure);
        let d = b["denoise_passes"].as_u64().expect("denoise_passes");
        let c = b["detail_passes"].as_u64().expect("detail_passes");
        assert!(d <= 1, "{d} Entrauschen-Vorpaesse: {b}");
        assert!(c <= 1, "{c} Detail-Paesse: {b}");
    }

    #[test]
    fn denoise_serien_rechnen_je_frame() {
        // Zug am Luminanz-Regler: in jedem gemessenen Frame ein Vorpass.
        let b = serie(&detail_basis(), Jitter::NoiseReduction);
        assert_eq!(b["denoise_passes"], FRAME_RENDERS as u64, "{b}");
        assert_eq!(b["detail_passes"], FRAME_RENDERS as u64, "{b}");
        let p = detail_basis();
        let werte: Vec<f64> = (0..42)
            .map(|i| {
                frame_params(&p, i, Jitter::NoiseReduction)
                    .adjustments
                    .noise_reduction
            })
            .collect();
        assert!((werte[10] - 0.4).abs() < 1e-12, "{}", werte[10]);
        assert!(
            (werte[0] - (0.4 - 10.0 * 1e-4)).abs() < 1e-12,
            "{}",
            werte[0]
        );
        assert!(
            (werte[20] - (0.4 + 10.0 * 1e-4)).abs() < 1e-12,
            "{}",
            werte[20]
        );
        assert!(werte.windows(2).all(|w| w[0] != w[1]), "{werte:?}");
    }

    #[test]
    fn pass_diagnose_nicht_im_gate() {
        use crate::gate::{GateProfile, check_gate};
        let mut r = uhd630_ergebnis();
        r.denoise_pass_proxy_ms = Some(500.0);
        r.denoise_pass_drag_ms = Some(500.0);
        let rep = check_gate(&r, &GateProfile::Testbox.limits());
        assert!(rep.failures.is_empty(), "{:?}", rep.failures);
        assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    }

    #[test]
    fn editable_enthaelt_schaetzung() {
        let laeufe = [
            RunTimes {
                preview_ms: Some(100.0),
                editable_ms: 1620.0,
                full_ms: 1700.0,
                noise_estimate_ms: 17.0,
            },
            RunTimes {
                preview_ms: Some(110.0),
                editable_ms: 1640.0,
                full_ms: 1710.0,
                noise_estimate_ms: 15.0,
            },
            RunTimes {
                preview_ms: Some(105.0),
                editable_ms: 1630.0,
                full_ms: 1705.0,
                noise_estimate_ms: 16.0,
            },
        ];
        let m = file_json("x.NEF", 10, &laeufe, (2560, 1706), (6048, 4032), true);
        let method = m.json["method"].as_str().expect("method");
        assert!(method.contains("estimate_noise(proxy, 2)"), "{method}");
        assert_eq!(m.json["noise_estimate_proxy_ms"], 16.0);
        assert_eq!(m.editable_ms, Some(1630.0));
        assert_eq!(m.json["editable_ms"], 1630.0);
    }

    #[test]
    fn fehlende_datei_meldet_fehlt() {
        let reg = Arc::new(DecoderRegistry::with_builtin());
        let m = measure_file("/nicht/da/Nikon_Z6III_lossless.NEF", 1, None, &reg);
        assert_eq!(m.json["error"], "fehlt");
        assert!(m.proxy.is_none() && m.editable_ms.is_none());
    }
}
