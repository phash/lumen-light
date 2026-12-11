//! Hintergrund-Renderer fuer entwickelte Vorschaubilder (N6 Spec
//! „Vorschaubild-Cache“, A16, A42, A52, Ruling 5).
//!
//! `ThumbRenderer` laeuft auf dem Thread `lumen-thumb-gpu` mit einem eigenen
//! `Developer::new_lazy` auf dem **gemeinsamen** Geraet der App
//! (`Gpu::share`). Je Auftrag: `RawSource` (`open_read` auf Wechsel-/Netz-
//! Volumes, A43) → voller Decode mit einem OpenMP-Thread → Rauschmodell auf
//! dem vollen Decode (`estimate_noise(&full, 2)`, unveraendert per
//! `with_noise`, Ruling 5) → `box_downscale` auf die Zielkante → Upload →
//! `render_uncached` mit einem `GpuScheduler::submit_background` je Pass →
//! Readback → CPU-Verkleinerung auf 400. Die Zielkante ist 1600; sagt die
//! Vorhersage fuer einen einzelnen Pass mehr als `MAX_BG_SUBMIT_MS` voraus,
//! sinkt sie auf 1280 → 1024 → 800 (dann ohne 1600er, A52); passt nicht
//! einmal 800 bzw. liegt die Summe ueber `MAX_PREDICTED_JOB_MS` auch bei 800,
//! bleibt das eingebettete Vorschaubild (Fehlertext, Zaehler) — aber nur
//! ohne interaktive Last: unter Last (`GpuScheduler::loaded`) wird so ein
//! Auftrag zurueckgestellt und nach der Last erneut versucht, und unter Last
//! gemessene Paesse fliessen nicht in die Vorhersage (Manuel 2026-12-09, 5A).
//! Ein Vordergrund-Decode des Editors pausiert Decode und Render. Bei
//! Geraeteverlust (`device_lost` bzw. erkannt) haelt der Thread an; die
//! Auftraege bleiben in der Warteschlange (Neubau mit dem N3-Neustart).
//! `lumen-gpu` haengt nicht an `lumen-catalog`: IDs sind `i64`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use lumen_core::adjustments::Adjustments;
use lumen_raw::{
    DecodeMode, DecoderRegistry, Notify, RawSource, Rgb16Image, TaskCx, box_downscale,
};

use crate::denoise::{DENOISE_LEVELS, NoiseModel, estimate_noise};
use crate::detail::detail_cache_size;
use crate::device::{Gpu, SourceTexture};
use crate::error::GpuError;
use crate::masks::pack_masks;
use crate::params::{DevelopParams, denoise_active, detail_active, output_size};
use crate::pipeline::{Developer, PassKind};
use crate::sched::{GpuScheduler, MAX_BG_SUBMIT_MS};

/// Name des Render-Threads.
pub const THUMB_THREAD: &str = "lumen-thumb-gpu";
/// Lange Kante des Renders (1600er-Datei) und des 400er-Vorschaubilds.
pub const THUMB_RENDER_EDGE: u32 = 1600;
pub const THUMB_SMALL_EDGE: u32 = 400;
/// Kleinere Zielkanten, wenn ein Pass bei 1600 das Budget reisst (A52).
pub const REDUCED_EDGES: [u32; 3] = [1280, 1024, 800];
/// Ueber dieser vorhergesagten Summe aller Paesse rendert der Auftrag mit
/// Zielkante 800 (Spec „Fehlerbehandlung“).
pub const MAX_PREDICTED_JOB_MS: f64 = 1500.0;
/// Rauschschaetzung auf dem vollen Decode, Schrittweite 2 (N5 Ruling 3).
pub const THUMB_NOISE_STRIDE: u32 = 2;
/// Vorhergesagte Zeit der Readback-Kopie (klein, Budget-Pruefung).
const KOPIE_MS: f64 = 0.5;
/// Hoechstens so lange wartet der Readback auf das Abbilden.
const READBACK_WARTEN: Duration = Duration::from_secs(5);
/// So oft schaut der Thread nach, ob die Last vorbei ist, solange
/// zurueckgestellte Auftraege warten.
const LAST_PRUEFEN: Duration = Duration::from_millis(50);

/// Fehlertext, wenn auch die kleinste Zielkante zu teuer ist.
pub const ERR_TOO_EXPENSIVE: &str =
    "Vorschaubild zu aufwendig für den Hintergrund, eingebettete Vorschau bleibt.";

/// Ein Auftrag an den Hintergrund-Renderer.
#[derive(Debug, Clone, PartialEq)]
pub struct ThumbJob {
    pub image_id: i64,
    pub path: PathBuf,
    /// Datei nur mit `RawSource::open_read` lesen (Wechsel-/Netz-Volume).
    pub no_mmap: bool,
    pub src_sig: [u8; 32],
    /// `None` = `Decoded` mit PV2-Standard (`Adjustments::new_image`).
    pub params: Option<DevelopParams>,
    pub edit_hash: Option<[u8; 32]>,
}

/// Ergebnis eines Auftrags (RGBA8, Zeilen von oben).
#[derive(Debug, Clone, PartialEq)]
pub struct ThumbOutput {
    pub image_id: i64,
    pub src_sig: [u8; 32],
    pub edit_hash: Option<[u8; 32]>,
    /// Render bei Zielkante 1600 (`None` bei kleinerer Zielkante oder
    /// Fehler).
    pub rgba1600: Option<(u32, u32, Vec<u8>)>,
    /// Auf lange Kante 400 verkleinert (bei Fehler leer).
    pub rgba400: (u32, u32, Vec<u8>),
    /// Gesenkte Zielkante (1280, 1024, 800), `None` = 1600.
    pub reduced_edge: Option<u32>,
    pub error: Option<String>,
}

struct Warteschlange {
    jobs: VecDeque<ThumbJob>,
    /// Sichtbare Bilder zuerst, in dieser Reihenfolge.
    prio: Vec<i64>,
    /// Nach Geraeteverlust: nichts mehr anfangen.
    stopped: bool,
    shutdown: bool,
    /// Nur Tests: ns/px je Pass vor jedem Auftrag setzen.
    ns_override: Vec<(PassKind, f64)>,
    /// Nur Tests: Parameter des letzten Renders.
    last_params: Option<DevelopParams>,
    /// Auftraege, fuer die auch 800 zu teuer war (ohne Last).
    too_expensive: u64,
    /// Unter Last zu teure Auftraege: warten, bis die Last vorbei ist
    /// (Manuel 2026-12-09, 5A).
    zurueck: Vec<ThumbJob>,
    /// Nur Tests: ns/px je Pass (`PassKind::ALL`) nach dem letzten Auftrag.
    last_ns: Option<[f64; PassKind::COUNT]>,
    /// Auftrag in Arbeit (ID).
    current: Option<i64>,
}

struct Geteilt {
    q: Mutex<Warteschlange>,
    cv: Condvar,
    /// Bricht einen laufenden Decode beim Beenden ab.
    cancel: Arc<AtomicBool>,
}

impl Geteilt {
    fn sperre(&self) -> MutexGuard<'_, Warteschlange> {
        self.q.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn halt(&self) -> bool {
        let q = self.sperre();
        q.stopped || q.shutdown
    }
}

/// Hintergrund-Renderer, siehe Modulkommentar.
pub struct ThumbRenderer {
    geteilt: Arc<Geteilt>,
    rx: mpsc::Receiver<ThumbOutput>,
    handle: Option<JoinHandle<()>>,
}

impl ThumbRenderer {
    /// Startet `lumen-thumb-gpu`. `gpu` = `share()` des App-`Gpu` (kein
    /// zweiter Device-lost-Callback); `notify` weckt die App nach jedem
    /// Ergebnis.
    pub fn spawn(
        gpu: Gpu,
        sched: Arc<GpuScheduler>,
        registry: Arc<DecoderRegistry>,
        notify: Notify,
    ) -> ThumbRenderer {
        let geteilt = Arc::new(Geteilt {
            q: Mutex::new(Warteschlange {
                jobs: VecDeque::new(),
                prio: Vec::new(),
                stopped: false,
                shutdown: false,
                ns_override: Vec::new(),
                last_params: None,
                too_expensive: 0,
                zurueck: Vec::new(),
                last_ns: None,
                current: None,
            }),
            cv: Condvar::new(),
            cancel: Arc::new(AtomicBool::new(false)),
        });
        let (tx, rx) = mpsc::channel();
        let g = Arc::clone(&geteilt);
        let handle = std::thread::Builder::new()
            .name(THUMB_THREAD.into())
            .spawn(move || lauf(gpu, sched, registry, notify, g, tx))
            .map_err(|e| eprintln!("lumen-gpu: Thread {THUMB_THREAD} nicht gestartet: {e}"))
            .ok();
        ThumbRenderer {
            geteilt,
            rx,
            handle,
        }
    }

    /// Stellt einen Auftrag ein; ein wartender (auch zurueckgestellter)
    /// Auftrag desselben Bildes wird ersetzt (neuester Stand gewinnt).
    pub fn enqueue(&self, job: ThumbJob) {
        let mut q = self.geteilt.sperre();
        q.zurueck.retain(|j| j.image_id != job.image_id);
        match q.jobs.iter_mut().find(|j| j.image_id == job.image_id) {
            Some(alt) => *alt = job,
            None => q.jobs.push_back(job),
        }
        drop(q);
        self.geteilt.cv.notify_all();
    }

    /// Sichtbare Bilder zuerst (in dieser Reihenfolge); ersetzt die
    /// vorige Liste.
    pub fn prioritize(&self, ids: &[i64]) {
        self.geteilt.sperre().prio = ids.to_vec();
    }

    /// Naechstes fertiges Ergebnis (nicht blockierend).
    pub fn try_recv(&self) -> Option<ThumbOutput> {
        self.rx.try_recv().ok()
    }

    /// Geraet verloren: der Thread faengt nichts mehr an, die Auftraege
    /// bleiben (Neubau mit dem N3-Neustart).
    pub fn device_lost(&self) {
        self.geteilt.sperre().stopped = true;
        self.geteilt.cv.notify_all();
    }

    /// Wartende Auftraege (IDs in Reihenfolge, ohne den laufenden).
    pub fn queued(&self) -> Vec<i64> {
        self.geteilt
            .sperre()
            .jobs
            .iter()
            .map(|j| j.image_id)
            .collect()
    }

    /// Laeuft gerade ein Auftrag (ID)?
    pub fn current(&self) -> Option<i64> {
        self.geteilt.sperre().current
    }

    /// Auftraege, fuer die auch Zielkante 800 zu teuer war (eingebettete
    /// Vorschau blieb).
    pub fn too_expensive(&self) -> u64 {
        self.geteilt.sperre().too_expensive
    }

    /// Unter Last zurueckgestellte Auftraege (IDs), siehe Modulkommentar.
    pub fn deferred(&self) -> Vec<i64> {
        self.geteilt
            .sperre()
            .zurueck
            .iter()
            .map(|j| j.image_id)
            .collect()
    }

    /// Nur Tests: ns/px eines Passes im `Developer` des Threads nach dem
    /// letzten Auftrag (`None` vor dem ersten).
    #[doc(hidden)]
    pub fn __ns_per_px(&self, pass: PassKind) -> Option<f64> {
        let i = PassKind::ALL.iter().position(|p| *p == pass)?;
        self.geteilt.sperre().last_ns.map(|t| t[i])
    }

    /// Nur Tests: setzt vor jedem Auftrag die ns/px dieses Passes im
    /// `Developer` des Threads (z. B. kuenstlich hoch).
    #[doc(hidden)]
    pub fn __set_pass_ns_per_px(&self, pass: PassKind, ns: f64) {
        let mut q = self.geteilt.sperre();
        q.ns_override.retain(|(p, _)| *p != pass);
        q.ns_override.push((pass, ns));
    }

    /// Nur Tests: Parameter des letzten Renders (inkl. Rauschmodell).
    #[doc(hidden)]
    pub fn __last_params(&self) -> Option<DevelopParams> {
        self.geteilt.sperre().last_params.clone()
    }
}

impl Drop for ThumbRenderer {
    fn drop(&mut self) {
        self.geteilt.sperre().shutdown = true;
        self.geteilt.cancel.store(true, Ordering::Relaxed);
        self.geteilt.cv.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Naechster Auftrag: zuerst nach `prio`, sonst der aelteste.
fn naechster(q: &mut Warteschlange) -> Option<ThumbJob> {
    let i = q
        .prio
        .iter()
        .find_map(|id| q.jobs.iter().position(|j| j.image_id == *id))
        .unwrap_or(0);
    q.jobs.remove(i)
}

/// Ausgang eines Auftrags.
enum Ausgang {
    Fertig(ThumbOutput),
    /// Geraet verloren oder Abbruch: Auftrag zurueck in die Warteschlange.
    Zurueck,
    /// Unter Last zu teuer: zurueckgestellt bis nach der Last (5A).
    Zurueckgestellt,
}

fn lauf(
    gpu: Gpu,
    sched: Arc<GpuScheduler>,
    registry: Arc<DecoderRegistry>,
    notify: Notify,
    g: Arc<Geteilt>,
    tx: mpsc::Sender<ThumbOutput>,
) {
    let dev = Developer::new_lazy(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    loop {
        let job = {
            let mut q = g.sperre();
            loop {
                if q.shutdown {
                    return;
                }
                // Last vorbei: zurueckgestellte Auftraege wieder vorn
                // einreihen (in ihrer Reihenfolge).
                if !q.stopped && !q.zurueck.is_empty() && !sched.loaded() {
                    let alt = std::mem::take(&mut q.zurueck);
                    for j in alt.into_iter().rev() {
                        q.jobs.push_front(j);
                    }
                }
                if !q.stopped
                    && let Some(j) = naechster(&mut q)
                {
                    q.current = Some(j.image_id);
                    for (p, ns) in &q.ns_override {
                        dev.__set_pass_ns_per_px(*p, *ns);
                    }
                    break j;
                }
                q = if q.zurueck.is_empty() {
                    g.cv.wait(q).unwrap_or_else(PoisonError::into_inner)
                } else {
                    g.cv.wait_timeout(q, LAST_PRUEFEN)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                };
            }
        };
        let ausgang = if sched.wait_decode_allowed(&|| g.halt()) {
            auftrag(&gpu, &dev, &sched, &registry, &g, &job)
        } else {
            Ausgang::Zurueck
        };
        let mut q = g.sperre();
        q.current = None;
        q.last_ns = Some(PassKind::ALL.map(|p| dev.predict_pass_ms(p, 1_000_000)));
        match ausgang {
            Ausgang::Zurueck => {
                if gpu.is_lost() {
                    q.stopped = true;
                }
                q.jobs.push_front(job);
            }
            Ausgang::Zurueckgestellt => {
                // Ein neuerer Auftrag desselben Bildes gewinnt.
                if !q.jobs.iter().any(|j| j.image_id == job.image_id) {
                    q.zurueck.push(job);
                }
            }
            Ausgang::Fertig(out) => {
                drop(q);
                if tx.send(out).is_err() {
                    return;
                }
                notify();
            }
        }
    }
}

/// Fehlerergebnis (eingebettete Vorschau bleibt).
fn fehler(job: &ThumbJob, text: String) -> Ausgang {
    Ausgang::Fertig(ThumbOutput {
        image_id: job.image_id,
        src_sig: job.src_sig,
        edit_hash: job.edit_hash,
        rgba1600: None,
        rgba400: (0, 0, Vec::new()),
        reduced_edge: None,
        error: Some(text),
    })
}

fn auftrag(
    gpu: &Gpu,
    dev: &Developer,
    sched: &GpuScheduler,
    registry: &DecoderRegistry,
    g: &Geteilt,
    job: &ThumbJob,
) -> Ausgang {
    if gpu.is_lost() {
        return Ausgang::Zurueck;
    }
    let src = if job.no_mmap {
        RawSource::open_read(&job.path)
    } else {
        RawSource::open(&job.path)
    };
    let src = match src {
        Ok(s) => s,
        Err(e) => return fehler(job, e.to_string()),
    };
    let cx = TaskCx {
        cancel: Arc::clone(&g.cancel),
        max_threads: Some(1),
    };
    let full = match registry.decode(&src, DecodeMode::Full, &cx) {
        Ok((img, _meta)) => img,
        Err(_) if g.halt() => return Ausgang::Zurueck,
        Err(e) => return fehler(job, e.to_string()),
    };
    drop(src);
    let mut params = job
        .params
        .clone()
        .unwrap_or_else(|| DevelopParams::from_adjustments(&Adjustments::new_image()))
        .with_bypass(false);
    if denoise_active(&params.adjustments) {
        // Ruling 5: Modell des vollen Decodes, unveraendert (der Developer
        // skaliert es selbst auf die Zielkante).
        params = params.with_noise(Some(estimate_noise(&full, THUMB_NOISE_STRIDE)));
    }
    let Some(kante) = zielkante(dev, &params, full.width, full.height) else {
        if sched.loaded() {
            return Ausgang::Zurueckgestellt;
        }
        g.sperre().too_expensive += 1;
        return fehler(job, ERR_TOO_EXPENSIVE.to_owned());
    };
    let quelle = box_downscale(&full, kante);
    drop(full);
    g.sperre().last_params = Some(params.clone());
    // Beenden (`Drop`) oder Geraeteverlust beenden auch das Warten auf das
    // Scheduler-Tor, sonst haengt `Drop` bei dauerhaft geschlossenem Tor.
    let stop = || g.halt() || gpu.is_lost();
    match rendern(gpu, dev, sched, &quelle, &params, &stop) {
        Ok((w, h, rgba)) => {
            let rgba400 = rgba8_auf_kante(w, h, &rgba, THUMB_SMALL_EDGE);
            let voll = kante == THUMB_RENDER_EDGE;
            Ausgang::Fertig(ThumbOutput {
                image_id: job.image_id,
                src_sig: job.src_sig,
                edit_hash: job.edit_hash,
                rgba1600: voll.then_some((w, h, rgba)),
                rgba400,
                reduced_edge: (!voll).then_some(kante),
                error: None,
            })
        }
        Err(_) if gpu.is_lost() || g.halt() => Ausgang::Zurueck,
        Err(e) => fehler(job, e.to_string()),
    }
}

/// Zielgroesse wie `box_downscale` (lange Kante `edge`, nie groesser).
fn kanten_groesse(w: u32, h: u32, edge: u32) -> [u32; 2] {
    let lang = w.max(h);
    if lang <= edge {
        return [w, h];
    }
    let s = f64::from(edge) / f64::from(lang);
    [
        (f64::from(w) * s).round().max(1.0) as u32,
        (f64::from(h) * s).round().max(1.0) as u32,
    ]
}

/// Vorhergesagte Zeiten aller Paesse (ms) fuer Quelle `src` und `params`.
fn vorhersage(dev: &Developer, params: &DevelopParams, src: [u32; 2]) -> Vec<f64> {
    let src_px = u64::from(src[0]) * u64::from(src[1]);
    let ziel = output_size(src[0], src[1], params);
    let ziel_px = u64::from(ziel[0]) * u64::from(ziel[1]);
    let mut v = Vec::with_capacity(2 * DENOISE_LEVELS + 3);
    if !params.bypass && denoise_active(&params.adjustments) && params.noise.is_some() {
        for _ in 0..DENOISE_LEVELS {
            v.push(dev.predict_pass_ms(PassKind::DenoiseH, src_px));
            v.push(dev.predict_pass_ms(PassKind::DenoiseV, src_px));
        }
        v.push(dev.predict_pass_ms(PassKind::DenoiseCompose, src_px));
    }
    if !params.bypass && detail_active(&params.adjustments) {
        let [w, h] = detail_cache_size(src);
        v.push(dev.predict_pass_ms(PassKind::DetailCache, u64::from(w) * u64::from(h)));
    }
    let c = pack_masks(&params.masks).counts;
    if c[0] + c[1] + c[2] > 0 {
        v.push(dev.predict_pass_ms(PassKind::MaskEffect, ziel_px));
    }
    v.push(dev.predict_pass_ms(PassKind::Develop, ziel_px));
    v
}

/// Zielkante nach A52: 1600, sonst 1280 → 1024 → 800, sobald kein
/// einzelner Pass ueber `MAX_BG_SUBMIT_MS` liegt; liegt die Summe dann ueber
/// `MAX_PREDICTED_JOB_MS`, 800. `None` = auch 800 zu teuer.
fn zielkante(dev: &Developer, params: &DevelopParams, w: u32, h: u32) -> Option<u32> {
    let passt = |kante: u32| {
        let v = vorhersage(dev, params, kanten_groesse(w, h, kante));
        let max = v.iter().copied().fold(0.0, f64::max);
        (max <= MAX_BG_SUBMIT_MS).then(|| v.iter().sum::<f64>())
    };
    let klein = REDUCED_EDGES[REDUCED_EDGES.len() - 1];
    for kante in std::iter::once(THUMB_RENDER_EDGE).chain(REDUCED_EDGES) {
        if let Some(summe) = passt(kante) {
            if summe > MAX_PREDICTED_JOB_MS && kante != klein {
                return passt(klein).map(|_| klein);
            }
            return Some(kante);
        }
    }
    None
}

/// Upload, `render_uncached` ueber den Scheduler, Readback ueber den
/// Scheduler. Rueckgabe: Breite, Hoehe, RGBA8.
fn rendern(
    gpu: &Gpu,
    dev: &Developer,
    sched: &GpuScheduler,
    quelle: &Rgb16Image,
    params: &DevelopParams,
    stop: &dyn Fn() -> bool,
) -> Result<(u32, u32, Vec<u8>), GpuError> {
    let src = SourceTexture::upload(gpu, quelle)?;
    let ziel = output_size(src.width, src.height, params);
    let mut erster_fehler: Option<GpuError> = None;
    let tex = dev.render_uncached(gpu, &src, params, ziel, &mut |cmd, vorhergesagt| {
        if erster_fehler.is_some() {
            return None;
        }
        let belastet = sched.loaded();
        match sched.submit_background_or_stop(&gpu.device, &gpu.queue, cmd, vorhergesagt, stop) {
            // Nur unbelastete Paesse in die Vorhersage (5A): unter Last
            // enthaelt die Wandzeit das Warten hinter den Editor-Frames.
            Ok(ms) => (!belastet && !sched.loaded()).then_some(ms),
            Err(e) => {
                erster_fehler = Some(e);
                None
            }
        }
    })?;
    if let Some(e) = erster_fehler {
        return Err(e);
    }
    let rgba = lies_rgba8(gpu, sched, &tex, stop)?;
    Ok((ziel[0], ziel[1], rgba))
}

/// Kopiert `tex` (RGBA8) ueber den Scheduler in einen Puffer und liest ihn
/// auf diesem Thread (nie auf dem UI-Thread).
fn lies_rgba8(
    gpu: &Gpu,
    sched: &GpuScheduler,
    tex: &wgpu::Texture,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>, GpuError> {
    let (w, h) = (tex.width(), tex.height());
    let row = w * 4;
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("thumb-readback"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("thumb-readback"),
        });
    encoder.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        tex.size(),
    );
    sched.submit_background_or_stop(&gpu.device, &gpu.queue, encoder.finish(), KOPIE_MS, stop)?;
    let slice = buffer.slice(..);
    let (stx, srx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = stx.send(r);
    });
    let poll = gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(READBACK_WARTEN),
    });
    crate::pipeline::__warte_auf_abbildung(poll, &srx, READBACK_WARTEN)
        .map_err(|e| gpu.check_lost().err().unwrap_or(e))?;
    let mapped = slice
        .get_mapped_range()
        .map_err(|e| GpuError::Readback(format!("Puffer nicht lesbar: {e}")))?;
    let mut out = Vec::with_capacity((row * h) as usize);
    for y in 0..h as usize {
        let start = y * padded as usize;
        out.extend_from_slice(&mapped[start..start + row as usize]);
    }
    drop(mapped);
    buffer.unmap();
    Ok(out)
}

/// RGBA8 per Flaechen-Box (`box_downscale` ueber 16 bit) auf lange Kante
/// `edge` verkleinern, nie vergroessern; Alpha wird 255.
pub fn rgba8_auf_kante(w: u32, h: u32, rgba: &[u8], edge: u32) -> (u32, u32, Vec<u8>) {
    let n = w as usize * h as usize;
    if n == 0 || rgba.len() < n * 4 {
        return (0, 0, Vec::new());
    }
    if w.max(h) <= edge {
        return (w, h, rgba[..n * 4].to_vec());
    }
    let mut data = Vec::with_capacity(n * 3);
    for px in rgba.as_chunks::<4>().0.iter().take(n) {
        data.extend([px[0], px[1], px[2]].map(|c| u16::from(c) * 257));
    }
    let klein = box_downscale(
        &Rgb16Image {
            width: w,
            height: h,
            data,
        },
        edge,
    );
    let mut out = Vec::with_capacity(klein.data.len() / 3 * 4);
    for px in klein.data.as_chunks::<3>().0 {
        out.extend(px.map(|c| ((u32::from(c) + 128) / 257) as u8));
        out.push(255);
    }
    (klein.width, klein.height, out)
}

/// Rauschmodell, das der Hintergrund-Renderer fuer `full` nutzt (Tests).
pub fn thumb_noise(full: &Rgb16Image) -> NoiseModel {
    estimate_noise(full, THUMB_NOISE_STRIDE)
}
