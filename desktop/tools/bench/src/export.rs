//! N8-Export-Messung (Task 10): `export_ms` (Vorgabe Voll), `export_web_ms`
//! (Vorgabe Web) und `export_bg_core_p95` (Frame-Set von `core_p95` auf dem
//! Hauptthread, waehrend ein Thread einen Stapel exportiert).
//!
//! Ein Export laeuft wie in `app/lumen/src/export_worker.rs`:
//! `RawSource::open_read` und voller Decode, `estimate_noise(voll, 2)`,
//! `ExportRenderer::render` (jede Kachel ueber den `GpuScheduler`),
//! `resize_to`, `encode` (EXIF Kamera und Objektiv, sRGB-ICC), `write_new` in
//! einen Temp-Ordner. Parameter: Frame-Set `detail` auf `FRAME_EDIT` (Linse,
//! 1 Verlauf, 1 Radial) auf den Frame-Reglern des Bench.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use lumen_core::sched::CpuBudget;
use lumen_export::{
    ExportMeta, ExportOptions, Preset, Target, encode, resize_to, stem_of, write_new,
};
use lumen_gpu::sched::SystemSchedClock;
use lumen_gpu::{
    DevelopParams, Developer, EXPORT_NOISE_STRIDE, ExportRenderer, Gpu, GpuScheduler, GpuTimer,
    NoiseModel, SourceTexture, estimate_noise, frame_sets, output_size, p95_nearest_rank,
};
use lumen_raw::{DecodeMode, DecoderRegistry, RawSource, Rgb16Image, TaskCx};
use serde_json::{Value, json};

use crate::measure::{frame_adjustments, guarded, median, round2};

/// Bilder im Stapel unter Last (`export_bg_core_p95`).
pub const BG_STACK: usize = 5;
/// Mindestzahl gemessener Frames unter Last (wie `core_p95`: 200).
pub const BG_MIN_FRAMES: usize = 200;
/// Aufwaerm-Frames vor der Last.
const BG_WARMUP: usize = 5;
/// `interactive_p95` wie in der App: p95 der letzten 120 Frames, alle 30
/// Frames gesetzt (G9).
const BG_WINDOW: usize = 120;
const BG_UPDATE_EVERY: usize = 30;

/// Beschreibung der Export-Parameter im JSON.
pub const EXPORT_SET_DESC: &str = "Frame-Set detail (Lichterrettung 0.5, Schaerfen 0.5, lokaler Kontrast 0.4, Entrauschen 0.4/0.5/0.5) auf FRAME_EDIT (Linse nikon-d7100-dx-wide + 1 Verlauf + 1 Radial) auf den Frame-Reglern; Rauschmodell estimate_noise(voll, 2)";

/// Ergebnis der Export-Messung.
pub struct ExportMeasure {
    pub export_ms: Option<f64>,
    pub export_web_ms: Option<f64>,
    pub export_bg_core_p95_ms: Option<f64>,
    /// Gescheiterte Serie Voll/Web (dann laeuft auch die Last-Messung nicht).
    pub error: Option<String>,
    /// Gescheiterte Last-Messung `export_bg_core_p95` allein.
    pub bg_error: Option<String>,
    pub json: Value,
}

/// Ergebnis einer Last-Messung `export_bg_core_p95` allein (Wiederholung
/// unter `--retry-red-frames`).
pub struct BgMeasure {
    pub p95: Option<f64>,
    pub error: Option<String>,
    pub json: Value,
}

/// Zeiten eines Exports je Schritt (ms).
#[derive(Debug, Clone, Copy, Default)]
struct Schritte {
    decode: f64,
    noise: f64,
    render: f64,
    resize: f64,
    encode: f64,
    write: f64,
    total: f64,
    bytes: u64,
    out: [u32; 2],
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Decode-Threads wie der Export-Thread der App:
/// `CpuBudget::background_workers`. Die Topologie (physische Kerne) liest
/// nur die App (`catalog_bridge::system_cpu_budget`); hier gilt
/// `available_parallelism` als physisch (testbox ohne SMT: gleich).
fn decode_threads() -> u32 {
    let n = std::thread::available_parallelism().map_or(1, usize::from);
    CpuBudget::new(n, n).background_workers() as u32
}

/// Export-Parameter mit Rauschmodell `noise`.
fn export_params(noise: NoiseModel) -> Result<DevelopParams, String> {
    let base = DevelopParams::from_adjustments(&frame_adjustments()?);
    Ok(frame_sets::detail(frame_sets::frame_edit(base), noise))
}

/// Ein Export von `path` nach `dir` (Vorgabe `preset`); die geschriebene
/// Datei wird danach geloescht (ausserhalb der Zeit).
fn export_once(
    gpu: &Gpu,
    renderer: &ExportRenderer,
    registry: &DecoderRegistry,
    path: &Path,
    preset: Preset,
    dir: &Path,
    rendering: Option<&AtomicBool>,
) -> Result<Schritte, String> {
    let opts: ExportOptions = preset.options(Target::Folder(dir.to_path_buf()));
    let mut s = Schritte::default();
    let t0 = Instant::now();
    let src = RawSource::open_read(path).map_err(|e| format!("Oeffnen: {e}"))?;
    let cx = TaskCx {
        cancel: Arc::new(AtomicBool::new(false)),
        max_threads: Some(decode_threads()),
    };
    let (bild, meta) = registry
        .decode(&src, DecodeMode::Full, &cx)
        .map_err(|e| format!("Decode: {e}"))?;
    drop(src);
    s.decode = ms(t0);
    let t = Instant::now();
    let noise = estimate_noise(&bild, EXPORT_NOISE_STRIDE);
    s.noise = ms(t);
    let params = export_params(noise)?;
    let t = Instant::now();
    if let Some(r) = rendering {
        r.store(true, Ordering::SeqCst);
    }
    let voll = renderer.render(gpu, &bild, &params, &|| false, &mut |_, _| {});
    if let Some(r) = rendering {
        r.store(false, Ordering::SeqCst);
    }
    let voll = voll.map_err(|e| format!("Rendern: {e}"))?;
    s.render = ms(t);
    drop(bild);
    let t = Instant::now();
    let klein = resize_to(&voll, opts.size);
    s.resize = ms(t);
    s.out = [klein.width, klein.height];
    let t = Instant::now();
    let bytes = encode(&klein, opts.format, Some(&ExportMeta::from(&meta)))
        .map_err(|e| format!("Kodieren: {e:?}"))?;
    s.encode = ms(t);
    drop(klein);
    drop(voll);
    let t = Instant::now();
    let datei = write_new(dir, &stem_of(path), opts.format.extension(), &bytes)
        .map_err(|e| format!("Schreiben: {e:?}"))?;
    s.write = ms(t);
    s.total = ms(t0);
    s.bytes = bytes.len() as u64;
    let _ = std::fs::remove_file(&datei);
    Ok(s)
}

/// Mediane je Schritt.
fn schritte_json(laeufe: &[Schritte]) -> Value {
    let m = |f: fn(&Schritte) -> f64| round2(median(&laeufe.iter().map(f).collect::<Vec<_>>()));
    let letzter = laeufe.last().copied().unwrap_or_default();
    json!({
        "runs": laeufe.len(),
        "total_ms": m(|s| s.total),
        "decode_ms": m(|s| s.decode),
        "noise_ms": m(|s| s.noise),
        "render_ms": m(|s| s.render),
        "resize_ms": m(|s| s.resize),
        "encode_ms": m(|s| s.encode),
        "write_ms": m(|s| s.write),
        "total_all_ms": laeufe.iter().map(|s| round2(s.total)).collect::<Vec<_>>(),
        "out": letzter.out,
        "bytes": letzter.bytes,
    })
}

/// `runs` Exporte mit `preset`, Median der Gesamtzeit.
fn serie(
    gpu: &Gpu,
    renderer: &ExportRenderer,
    registry: &DecoderRegistry,
    path: &Path,
    preset: Preset,
    dir: &Path,
    runs: usize,
) -> Result<(f64, Value), String> {
    let mut laeufe = Vec::with_capacity(runs);
    for _ in 0..runs {
        laeufe.push(guarded(|| {
            export_once(gpu, renderer, registry, path, preset, dir, None)
        })?);
    }
    let total = median(&laeufe.iter().map(|s| s.total).collect::<Vec<_>>());
    Ok((total, schritte_json(&laeufe)))
}

/// Temp-Ordner der Messung (wird am Ende geloescht): neu angelegt mit
/// Zufallsnamen und 0700 (`DirBuilder::create` folgt keinem vorab gelegten
/// Symlink und scheitert an jedem vorhandenen Eintrag; Review r1 EB-9).
fn temp_dir() -> Result<PathBuf, String> {
    temp_dir_in(&std::env::temp_dir())
}

fn temp_dir_in(basis: &std::path::Path) -> Result<PathBuf, String> {
    use std::hash::{BuildHasher, Hasher};
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    for i in 0..8u32 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u32(i);
        let d = basis.join(format!(
            "lumen-bench-export-{}-{:016x}",
            std::process::id(),
            h.finish()
        ));
        match b.create(&d) {
            Ok(()) => return Ok(d),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Temp-Ordner {}: {e}", d.display())),
        }
    }
    Err(format!(
        "Temp-Ordner in {}: kein freier Name",
        basis.display()
    ))
}

/// Frames unter Stapel-Last: alle bzw. nur die, die ganz in einem
/// Render-Abschnitt des Stapels lagen (Decode, Encode und Schreiben haben
/// keine GPU-Konkurrenz).
#[derive(Default)]
struct BgSamples {
    all: Vec<f64>,
    rendering: Vec<f64>,
}

impl BgSamples {
    fn add(&mut self, v: f64, rendering: bool) {
        self.all.push(v);
        if rendering {
            self.rendering.push(v);
        }
    }
}

/// Belichtungszug wie `Jitter::Exposure`.
fn zug(p0: &DevelopParams, i: usize) -> DevelopParams {
    let mut p = p0.clone();
    p.adjustments.exposure = p0.adjustments.exposure + ((i % 21) as f64 - 10.0) / 100.0;
    p
}

/// `export_bg_core_p95`: Frame-Set von `core_p95` (Belichtungszug, Frames
/// direkt hintereinander) auf `proxy`, waehrend ein Thread `BG_STACK`
/// Exporte (Vorgabe Voll) ueber denselben `GpuScheduler` rechnet;
/// `interactive_p95` wie in der App. Gemessen werden alle Frames, solange
/// der Stapel laeuft; weniger als `BG_MIN_FRAMES` = Messfehler.
fn bg_core(
    gpu: &Gpu,
    proxy: &Rgb16Image,
    registry: &Arc<DecoderRegistry>,
    path: &Path,
    dir: &Path,
) -> Result<(Option<f64>, Value), String> {
    let base = DevelopParams::from_adjustments(&frame_adjustments()?);
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let src = SourceTexture::upload(gpu, proxy).map_err(|e| e.to_string())?;
    let size = output_size(proxy.width, proxy.height, &base);
    let ziel = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench-export-bg"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = ziel.create_view(&wgpu::TextureViewDescriptor::default());
    let mut timer = GpuTimer::new(gpu).ok_or("keine Zeitstempel")?;
    let frame = |p: &DevelopParams, timer: &mut GpuTimer| -> Result<(), String> {
        dev.render_timed(gpu, &src, p, &view, size, timer)
            .map_err(|e| e.to_string())?;
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        timer.poll_results();
        Ok(())
    };
    for i in 0..BG_WARMUP {
        frame(&zug(&base, i), &mut timer)?;
    }
    timer.drain_recorded();
    let sched = GpuScheduler::new(Arc::new(SystemSchedClock::new()));
    sched.set_pause_enabled(false);
    let fertig = Arc::new(AtomicBool::new(false));
    let rendert = Arc::new(AtomicBool::new(false));
    let stapel = {
        let rendert = Arc::clone(&rendert);
        let gpu = gpu.share();
        let sched = Arc::clone(&sched);
        let registry = Arc::clone(registry);
        let fertig = Arc::clone(&fertig);
        let path = path.to_path_buf();
        let dir = dir.to_path_buf();
        std::thread::Builder::new()
            .name("bench-export-bg".to_string())
            .spawn(move || {
                let renderer = ExportRenderer::new(&gpu, sched);
                let r: Vec<Result<Schritte, String>> = (0..BG_STACK)
                    .map(|_| {
                        guarded(|| {
                            export_once(
                                &gpu,
                                &renderer,
                                &registry,
                                &path,
                                Preset::Full,
                                &dir,
                                Some(&rendert),
                            )
                        })
                    })
                    .collect();
                fertig.store(true, Ordering::SeqCst);
                r
            })
            .map_err(|e| e.to_string())?
    };
    let mut proben = BgSamples::default();
    let mut fenster = std::collections::VecDeque::new();
    let t0 = Instant::now();
    let mut i = 0usize;
    let mut fehler = None;
    while !fertig.load(Ordering::SeqCst) {
        let vorher = rendert.load(Ordering::SeqCst);
        if let Err(e) = frame(&zug(&base, i), &mut timer) {
            fehler = Some(e);
            break;
        }
        // Frame lag ganz im Rendern des Stapels (GPU-Konkurrenz).
        let unter_last = vorher && rendert.load(Ordering::SeqCst);
        for v in timer.drain_recorded() {
            proben.add(v, unter_last);
            fenster.push_back(v);
            if fenster.len() > BG_WINDOW {
                fenster.pop_front();
            }
        }
        i += 1;
        if i.is_multiple_of(BG_UPDATE_EVERY) {
            let f: Vec<f64> = fenster.iter().copied().collect();
            sched.set_interactive_p95(p95_nearest_rank(&f).unwrap_or(0.0));
        }
    }
    let sekunden = t0.elapsed().as_secs_f64();
    let exporte = stapel
        .join()
        .map_err(|_| "Export-Thread in Panik".to_string())?;
    if let Some(e) = fehler {
        return Err(format!("Frame unter Last: {e}"));
    }
    let ok: Vec<Schritte> = exporte
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .copied()
        .collect();
    if let Some(Err(e)) = exporte.iter().find(|r| r.is_err()) {
        return Err(format!("Export im Stapel: {e}"));
    }
    let kern = &proben.all;
    if kern.len() < BG_MIN_FRAMES {
        return Err(format!(
            "nur {} gemessene Frames unter Last (mindestens {BG_MIN_FRAMES})",
            kern.len()
        ));
    }
    let p95 = p95_nearest_rank(kern);
    Ok((
        p95,
        json!({
            "stack": BG_STACK,
            "preset": "Voll",
            "frames": i,
            "timed_frames": kern.len(),
            "seconds": round2(sekunden),
            "core_p95": p95.map(round2),
            "core_max": kern.iter().copied().reduce(f64::max).map(round2),
            // Nur Frames, waehrend der Stapel-Renderer rendert (Review r1
            // EB-10, berichtet, kein Gate; Entscheidung bei Manuel).
            "rendering_frames": proben.rendering.len(),
            "core_p95_rendering": p95_nearest_rank(&proben.rendering).map(round2),
            "exports": schritte_json(&ok),
        }),
    ))
}

/// Export-Messung auf `path`: erst ein Aufwaermlauf (Pipelines, Page-Cache),
/// dann `runs` x Voll, `runs` x Web, dann der Stapel unter Last. Auf
/// Software-Adaptern nicht gemessen (wie die Entrauschen-Serien).
pub fn measure_export(
    gpu: &Gpu,
    path: &str,
    proxy: Option<&Rgb16Image>,
    registry: &Arc<DecoderRegistry>,
    runs: usize,
) -> ExportMeasure {
    let fehler = |e: String| ExportMeasure {
        export_ms: None,
        export_web_ms: None,
        export_bg_core_p95_ms: None,
        json: json!({ "error": e }),
        error: Some(e),
        bg_error: None,
    };
    let a = gpu.adapter_summary();
    if a.software || a.device_type == wgpu::DeviceType::Cpu {
        return ExportMeasure {
            export_ms: None,
            export_web_ms: None,
            export_bg_core_p95_ms: None,
            error: None,
            bg_error: None,
            json: json!({ "skipped": "Software-Adapter, nicht gemessen" }),
        };
    }
    let Some(proxy) = proxy else {
        return fehler("kein Proxy fuer export_bg_core_p95".to_string());
    };
    let dir = match temp_dir() {
        Ok(d) => d,
        Err(e) => return fehler(e),
    };
    let r = (|| -> Result<ExportMeasure, String> {
        let path = Path::new(path);
        let sched = GpuScheduler::new(Arc::new(SystemSchedClock::new()));
        sched.set_pause_enabled(false);
        let renderer = ExportRenderer::new(gpu, sched);
        // Aufwaermen: Pipelines dieses Renderers, Page-Cache der Datei. Der
        // Renderer im Stapel-Thread von `bg_core` ist ein eigener und baut
        // seine Pipelines erst unter Last (der Treiber-Cache hilft; sonst
        // faellt das nur gegen den Export aus, nie gegen die Frames).
        let warm =
            guarded(|| export_once(gpu, &renderer, registry, path, Preset::Full, &dir, None))?;
        let (voll, voll_json) = serie(gpu, &renderer, registry, path, Preset::Full, &dir, runs)?;
        let (web, web_json) = serie(gpu, &renderer, registry, path, Preset::Web, &dir, runs)?;
        drop(renderer);
        let (bg, bg_error, bg_json) = match bg_core(gpu, proxy, registry, path, &dir) {
            Ok((p, j)) => (p, None, j),
            Err(e) => (None, Some(e.clone()), json!({ "error": e })),
        };
        Ok(ExportMeasure {
            export_ms: Some(voll),
            export_web_ms: Some(web),
            export_bg_core_p95_ms: bg,
            error: None,
            bg_error,
            json: json!({
                "set": EXPORT_SET_DESC,
                "decode_threads": decode_threads(),
                "warmup_total_ms": round2(warm.total),
                "export_ms": round2(voll),
                "export_web_ms": round2(web),
                "export_bg_core_p95": bg.map(round2),
                "full": voll_json,
                "web": web_json,
                "bg": bg_json,
                "method": "export_ms/export_web_ms: Median ueber runs, je RawSource::open_read + voller Decode (Threads wie CpuBudget::background_workers) + estimate_noise(voll, 2) + ExportRenderer::render (GpuScheduler ohne Vordergrund) + resize_to + encode (EXIF, ICC) + write_new in einen Temp-Ordner; Aufwaermlauf Voll vorher; export_bg_core_p95: Frame-Set core_p95 (Belichtungszug, GpuTimer) auf dem Proxy, solange ein Thread 5 x Voll ueber denselben GpuScheduler exportiert, interactive_p95 alle 30 Frames aus den letzten 120",
            }),
        })
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r.unwrap_or_else(fehler)
}

/// Nur die Last-Messung `export_bg_core_p95` (Wiederholung unter
/// `--retry-red-frames`, Fixrunde Task 10): eigener Temp-Ordner, die Serien
/// Voll/Web laufen nicht noch einmal.
pub fn measure_export_bg(
    gpu: &Gpu,
    path: &str,
    proxy: Option<&Rgb16Image>,
    registry: &Arc<DecoderRegistry>,
) -> BgMeasure {
    let fehler = |e: String| BgMeasure {
        p95: None,
        json: json!({ "error": e }),
        error: Some(e),
    };
    let Some(proxy) = proxy else {
        return fehler("kein Proxy fuer export_bg_core_p95".to_string());
    };
    let dir = match temp_dir() {
        Ok(d) => d,
        Err(e) => return fehler(e),
    };
    let r = guarded(|| bg_core(gpu, proxy, registry, Path::new(path), &dir));
    let _ = std::fs::remove_dir_all(&dir);
    match r {
        Ok((p95, json)) => BgMeasure {
            p95,
            error: None,
            json,
        },
        Err(e) => fehler(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EB-10: Frames ausserhalb des Renderns zaehlen nicht in die
    /// Render-Reihe.
    #[test]
    fn nur_render_frames_in_render_reihe() {
        let mut p = BgSamples::default();
        p.add(1.0, false);
        p.add(9.0, true);
        p.add(2.0, false);
        p.add(8.0, true);
        assert_eq!(p.all, [1.0, 9.0, 2.0, 8.0]);
        assert_eq!(p.rendering, [9.0, 8.0]);
    }

    /// EB-9: jeder Temp-Ordner ist neu, eigener Name, nur fuer den Nutzer.
    #[test]
    fn temp_ordner_neu_und_privat() {
        let basis = std::env::temp_dir();
        let a = temp_dir_in(&basis).unwrap();
        let b = temp_dir_in(&basis).unwrap();
        assert_ne!(a, b);
        assert!(a.is_dir() && b.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(&a).unwrap().permissions().mode();
            assert_eq!(m & 0o777, 0o700);
        }
        std::fs::remove_dir(&a).unwrap();
        std::fs::remove_dir(&b).unwrap();
    }
}
