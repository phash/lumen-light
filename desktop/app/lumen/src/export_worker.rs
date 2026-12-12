//! Export-Thread `lumen-export` (N8 Task 8, Spec „Fortschritt, Abbruch,
//! Fehler“ und „Quelle und Edit-State“).
//!
//! Export ist ein App-Job (E6): der Katalog bleibt GPU-frei. Die App reicht
//! je Stapel fertige `ExportItem`s (Pfad, Katalogstand bzw. der Stand aus dem
//! Editor) und die Optionen herein; Ergebnisse kommen als `ExportEvent` ueber
//! `poll()` (nur aus `logic()`).
//!
//! Ablauf je Bild: Karte/Offline pruefen → voller Decode auf
//! `lumen-export-decode` (Editor-Bild: dessen `Rgb16Image`) → Startzustand
//! mit Begleitdatei (`start_state`, dieselbe Regel wie der Editor, E14) →
//! `params_for_state` (Rauschmodell schaetzt `ExportRenderer` auf der ganzen
//! Quelle, `estimate_noise(voll, 2)`) → `ExportRenderer::render` (jeder Pass
//! ueber den `GpuScheduler`) → `resize_to` → `encode` → `write_new`.
//!
//! Hoechstens 2 Bilder in der Pipeline: der Decode-Thread dekodiert das
//! naechste Bild, waehrend `lumen-export` das aktuelle rendert, und gibt es
//! ueber einen Kanal ohne Puffer ab (Rendezvous). Stapel laufen FIFO. Platte
//! voll bricht den Rest des Stapels ab (alle weiteren Bilder bekommen
//! `DiskFull`, ohne versucht zu werden). Nie wird auf eine erkannte Karte
//! geschrieben (`set_card_roots`, N6 A47).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;

use lumen_catalog::events::StoredSidecar;
use lumen_core::edit_state::ImageEditState;
use lumen_core::sched::CpuBudget;
use lumen_export::{
    ExportError, ExportMeta, ExportOptions, MetaMode, encode, resize_to, stem_of, target_dir,
    write_new,
};
use lumen_gpu::{ExportRenderer, Gpu, GpuError, GpuScheduler, NoiseModel};
use lumen_raw::{
    DecodeMode, DecoderRegistry, Notify, RawMeta, RawSource, Rgb16Image, TaskCx, detect_format,
    refine_format,
};

use crate::params::params_for_state;
use crate::start_state::{StartHint, default_state_for, start_state};

/// Name des Steuer- und GPU-Threads.
pub const EXPORT_THREAD: &str = "lumen-export";
/// Name des Decode-Threads (ein Bild voraus).
pub const EXPORT_DECODE_THREAD: &str = "lumen-export-decode";

/// Ein Bild eines Stapels. `catalog` = Stand aus dem Katalog
/// (`CatalogEvent::Edit`) mit der dort gemerkten Signatur der Begleitdatei
/// (Abweichung zum Plan: `StoredSidecar` statt `DiskState`, Task 7);
/// `live` = Bild ist im Editor offen: dessen Stand im Speicher, volles Bild,
/// volles Rauschmodell (falls schon da) und Metadaten.
#[derive(Clone)]
pub struct ExportItem {
    pub path: PathBuf,
    pub catalog: Option<(Box<ImageEditState>, Option<StoredSidecar>)>,
    pub live: Option<(ImageEditState, Arc<Rgb16Image>, Option<NoiseModel>, RawMeta)>,
}

impl ExportItem {
    /// Lose Datei bzw. Katalogbild ohne Stand.
    pub fn file(path: PathBuf) -> ExportItem {
        ExportItem {
            path,
            catalog: None,
            live: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExportJobId(pub u64);

/// Stand eines Stapels: `done` = exportiert, `failed` = gescheitert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportProgress {
    pub job: ExportJobId,
    pub done: u64,
    pub total: u64,
    pub failed: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExportEvent {
    Progress(ExportProgress),
    ItemDone {
        job: ExportJobId,
        path: PathBuf,
        out: PathBuf,
        hint: StartHint,
    },
    ItemFailed {
        job: ExportJobId,
        path: PathBuf,
        error: ExportError,
    },
    Finished {
        job: ExportJobId,
        done: u64,
        failed: u64,
        out_dirs: Vec<PathBuf>,
        cancelled: bool,
    },
}

impl ExportEvent {
    pub fn job(&self) -> ExportJobId {
        match self {
            ExportEvent::Progress(p) => p.job,
            ExportEvent::ItemDone { job, .. }
            | ExportEvent::ItemFailed { job, .. }
            | ExportEvent::Finished { job, .. } => *job,
        }
    }
}

/// Export aus Sicht der App (`ExportWorker`, in Tests `FakeExport`).
pub trait ExportBackend: Send {
    /// Stellt einen Stapel ein (FIFO hinter laufenden Stapeln).
    fn start(&self, items: Vec<ExportItem>, opts: ExportOptions) -> ExportJobId;
    /// Bricht einen Stapel ab (wartend: sofort `Finished { cancelled }`,
    /// laufend: das aktuelle Bild wird verworfen).
    fn cancel(&self, job: ExportJobId);
    fn poll(&self) -> Vec<ExportEvent>;
    /// Laeuft oder wartet ein Stapel?
    fn running(&self) -> bool;
    /// Wurzeln der erkannten Karten (N6); darunter wird nie geschrieben.
    /// Abweichung zum Plan: eigener Aufruf, die Karten kennt nur die App.
    fn set_card_roots(&self, roots: Vec<PathBuf>) {
        let _ = roots;
    }
}

struct Stapel {
    id: ExportJobId,
    items: Vec<ExportItem>,
    opts: ExportOptions,
}

struct Zustand {
    stapel: VecDeque<Stapel>,
    current: Option<ExportJobId>,
    /// Der laufende Stapel wurde abgebrochen.
    cancel_current: bool,
    shutdown: bool,
    next_id: u64,
    events: Vec<ExportEvent>,
    card_roots: Vec<PathBuf>,
    /// Testhaken: nach so vielen erfolgreichen Schreibversuchen scheitert
    /// jedes weitere Schreiben mit diesem Fehler.
    fail_write: Option<(u32, ExportError)>,
    write_attempts: u32,
    tiles: u64,
}

struct Geteilt {
    z: Mutex<Zustand>,
    cv: Condvar,
    /// Abbruch des laufenden Stapels (auch Decode, `TaskCx`) bzw. Beenden.
    stop: Arc<AtomicBool>,
}

impl Geteilt {
    fn sperre(&self) -> MutexGuard<'_, Zustand> {
        self.z.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Echter Export-Thread, siehe Modulkommentar.
pub struct ExportWorker {
    geteilt: Arc<Geteilt>,
    handle: Option<JoinHandle<()>>,
}

/// Was der Thread von aussen braucht.
struct Umgebung {
    gpu: Gpu,
    sched: Arc<GpuScheduler>,
    registry: Arc<DecoderRegistry>,
    budget: CpuBudget,
    data_dir: Option<PathBuf>,
    notify: Notify,
}

impl ExportWorker {
    /// Startet `lumen-export`. `gpu` = `share()` des App-`Gpu`, `sched` =
    /// derselbe Scheduler wie der Vorschaubild-Renderer, `budget` begrenzt
    /// die Decode-Threads, `data_dir` = Ausweichordner der Begleitdateien
    /// (Abweichung zum Plan: noetig fuer `lumen_sidecar::load`), `notify`
    /// weckt die App nach jedem Ereignis.
    pub fn spawn(
        gpu: Gpu,
        sched: Arc<GpuScheduler>,
        registry: Arc<DecoderRegistry>,
        budget: CpuBudget,
        data_dir: Option<PathBuf>,
        notify: Notify,
    ) -> ExportWorker {
        let geteilt = Arc::new(Geteilt {
            z: Mutex::new(Zustand {
                stapel: VecDeque::new(),
                current: None,
                cancel_current: false,
                shutdown: false,
                next_id: 1,
                events: Vec::new(),
                card_roots: Vec::new(),
                fail_write: None,
                write_attempts: 0,
                tiles: 0,
            }),
            cv: Condvar::new(),
            stop: Arc::new(AtomicBool::new(false)),
        });
        let g = Arc::clone(&geteilt);
        let umgebung = Umgebung {
            gpu,
            sched,
            registry,
            budget,
            data_dir,
            notify,
        };
        let handle = std::thread::Builder::new()
            .name(EXPORT_THREAD.into())
            .spawn(move || lauf(umgebung, g))
            .map_err(|e| eprintln!("lumen: Thread {EXPORT_THREAD} nicht gestartet: {e}"))
            .ok();
        ExportWorker { geteilt, handle }
    }

    /// Nur Tests: nach `ok` erfolgreichen Schreibversuchen scheitert jedes
    /// weitere Schreiben mit `error` (z. B. `DiskFull`).
    #[doc(hidden)]
    pub fn __fail_write(&self, ok: u32, error: ExportError) {
        let mut z = self.geteilt.sperre();
        z.fail_write = Some((ok, error));
        z.write_attempts = 0;
    }

    /// Nur Tests: Schreibversuche seit dem Start (bzw. `__fail_write`).
    #[doc(hidden)]
    pub fn __write_attempts(&self) -> u32 {
        self.geteilt.sperre().write_attempts
    }

    /// Nur Tests: fertig gerenderte Kacheln seit dem Start.
    #[doc(hidden)]
    pub fn __tiles(&self) -> u64 {
        self.geteilt.sperre().tiles
    }
}

impl ExportBackend for ExportWorker {
    fn start(&self, items: Vec<ExportItem>, opts: ExportOptions) -> ExportJobId {
        let mut z = self.geteilt.sperre();
        let id = ExportJobId(z.next_id);
        z.next_id += 1;
        z.stapel.push_back(Stapel { id, items, opts });
        drop(z);
        self.geteilt.cv.notify_all();
        id
    }

    fn cancel(&self, job: ExportJobId) {
        let mut z = self.geteilt.sperre();
        if z.current == Some(job) {
            z.cancel_current = true;
            self.geteilt.stop.store(true, Ordering::SeqCst);
            return;
        }
        let vorher = z.stapel.len();
        z.stapel.retain(|s| s.id != job);
        if z.stapel.len() != vorher {
            z.events.push(ExportEvent::Finished {
                job,
                done: 0,
                failed: 0,
                out_dirs: Vec::new(),
                cancelled: true,
            });
        }
    }

    fn poll(&self) -> Vec<ExportEvent> {
        std::mem::take(&mut self.geteilt.sperre().events)
    }

    fn running(&self) -> bool {
        let z = self.geteilt.sperre();
        z.current.is_some() || !z.stapel.is_empty()
    }

    fn set_card_roots(&self, roots: Vec<PathBuf>) {
        self.geteilt.sperre().card_roots = roots;
    }
}

impl Drop for ExportWorker {
    fn drop(&mut self) {
        {
            let mut z = self.geteilt.sperre();
            z.shutdown = true;
            z.stapel.clear();
        }
        self.geteilt.stop.store(true, Ordering::SeqCst);
        self.geteilt.cv.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn lauf(u: Umgebung, g: Arc<Geteilt>) {
    let renderer = ExportRenderer::new(&u.gpu, Arc::clone(&u.sched));
    loop {
        let (stapel, card_roots) = {
            let mut z = g.sperre();
            loop {
                if z.shutdown {
                    return;
                }
                if let Some(s) = z.stapel.pop_front() {
                    z.current = Some(s.id);
                    z.cancel_current = false;
                    g.stop.store(false, Ordering::SeqCst);
                    break (s, z.card_roots.clone());
                }
                z = g.cv.wait(z).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let ende = stapel_ausfuehren(&u, &g, &renderer, &stapel, &card_roots);
        let mut z = g.sperre();
        z.current = None;
        let cancelled = z.cancel_current || z.shutdown;
        z.cancel_current = false;
        z.events.push(ExportEvent::Finished {
            job: stapel.id,
            done: ende.done,
            failed: ende.failed,
            out_dirs: ende.out_dirs,
            cancelled,
        });
        drop(z);
        (u.notify)();
    }
}

struct Ende {
    done: u64,
    failed: u64,
    out_dirs: Vec<PathBuf>,
}

/// Ein dekodiertes, fuer den Render vorbereitetes Bild.
struct Vorbereitet {
    bild: Arc<Rgb16Image>,
    meta: RawMeta,
    state: ImageEditState,
    noise: Option<NoiseModel>,
    hint: StartHint,
    dir: PathBuf,
}

fn melden(g: &Geteilt, u: &Umgebung, e: ExportEvent) {
    g.sperre().events.push(e);
    (u.notify)();
}

fn stapel_ausfuehren(
    u: &Umgebung,
    g: &Geteilt,
    renderer: &ExportRenderer,
    stapel: &Stapel,
    card_roots: &[PathBuf],
) -> Ende {
    let job = stapel.id;
    let total = stapel.items.len() as u64;
    let mut ende = Ende {
        done: 0,
        failed: 0,
        out_dirs: Vec::new(),
    };
    let fortschritt = |ende: &Ende| {
        ExportEvent::Progress(ExportProgress {
            job,
            done: ende.done,
            total,
            failed: ende.failed,
        })
    };
    melden(g, u, fortschritt(&ende));
    let stop = || g.stop.load(Ordering::SeqCst) || u.gpu.is_lost();
    // Platte voll: der Rest wird nicht mehr versucht.
    let abbruch = AtomicBool::new(false);
    let decode_stop = || stop() || abbruch.load(Ordering::SeqCst);
    std::thread::scope(|s| {
        let (tx, rx) = mpsc::sync_channel::<(usize, Result<Vorbereitet, ExportError>)>(0);
        let decoder = std::thread::Builder::new()
            .name(EXPORT_DECODE_THREAD.into())
            .spawn_scoped(s, || {
                for (i, item) in stapel.items.iter().enumerate() {
                    if decode_stop() {
                        break;
                    }
                    let r = vorbereiten(u, g, item, &stapel.opts, card_roots, &decode_stop);
                    if tx.send((i, r)).is_err() {
                        break;
                    }
                }
                drop(tx);
            });
        if let Err(e) = decoder {
            eprintln!("lumen: Thread {EXPORT_DECODE_THREAD} nicht gestartet: {e}");
            return;
        }
        let mut letzter = None;
        for (i, r) in rx {
            letzter = Some(i);
            if stop() {
                break;
            }
            let item = &stapel.items[i];
            let ergebnis = r.and_then(|v| {
                let hint = v.hint;
                bild_exportieren(u, g, renderer, item, v, &stapel.opts, &stop)
                    .map(|out| (out, hint))
            });
            match ergebnis {
                Ok((out, hint)) => {
                    ende.done += 1;
                    if let Some(d) = out.parent()
                        && !ende.out_dirs.iter().any(|x| x == d)
                    {
                        ende.out_dirs.push(d.to_path_buf());
                    }
                    melden(
                        g,
                        u,
                        ExportEvent::ItemDone {
                            job,
                            path: item.path.clone(),
                            out,
                            hint,
                        },
                    );
                }
                // Abbruch: das laufende Bild wird verworfen, ohne Fehler.
                Err(ExportError::Cancelled) if stop() => break,
                Err(error) => {
                    ende.failed += 1;
                    let voll = error == ExportError::DiskFull;
                    melden(
                        g,
                        u,
                        ExportEvent::ItemFailed {
                            job,
                            path: item.path.clone(),
                            error,
                        },
                    );
                    if voll {
                        abbruch.store(true, Ordering::SeqCst);
                        melden(g, u, fortschritt(&ende));
                        break;
                    }
                }
            }
            melden(g, u, fortschritt(&ende));
        }
        // Platte voll: alle weiteren Bilder scheitern ungeprueft mit
        // `DiskFull` (Spec: „alle weiteren wuerden auch scheitern“).
        if abbruch.load(Ordering::SeqCst)
            && !stop()
            && let Some(i) = letzter
        {
            for item in &stapel.items[i + 1..] {
                ende.failed += 1;
                melden(
                    g,
                    u,
                    ExportEvent::ItemFailed {
                        job,
                        path: item.path.clone(),
                        error: ExportError::DiskFull,
                    },
                );
            }
            melden(g, u, fortschritt(&ende));
        }
    });
    ende
}

/// Liegt `dir` unter einer erkannten Kartenwurzel?
fn auf_karte(dir: &Path, card_roots: &[PathBuf]) -> bool {
    let kanon = std::fs::canonicalize(dir).ok();
    card_roots.iter().any(|root| {
        dir.starts_with(root)
            || std::fs::canonicalize(root)
                .ok()
                .zip(kanon.as_ref())
                .is_some_and(|(r, d)| d.starts_with(r))
    })
}

/// Pruefen, dekodieren und Startzustand bestimmen (Decode-Thread).
fn vorbereiten(
    u: &Umgebung,
    g: &Geteilt,
    item: &ExportItem,
    opts: &ExportOptions,
    card_roots: &[PathBuf],
    stop: &dyn Fn() -> bool,
) -> Result<Vorbereitet, ExportError> {
    let dir = target_dir(&item.path, &opts.target);
    // Nie auf eine Karte schreiben (N6 A47, E15); `Export/` neben einem
    // Original auf der Karte liegt selbst auf der Karte.
    if auf_karte(&dir, card_roots) {
        return Err(ExportError::OnCard);
    }
    if let Some((state, bild, noise, meta)) = &item.live {
        return Ok(Vorbereitet {
            bild: Arc::clone(bild),
            meta: meta.clone(),
            state: state.clone(),
            noise: *noise,
            hint: StartHint::None,
            dir,
        });
    }
    // Ordner weg = Laufwerk ausgehaengt (offline, nie „fehlt“).
    if !item.path.parent().is_some_and(Path::is_dir) {
        return Err(ExportError::Offline);
    }
    if !u.sched.wait_decode_allowed(stop) {
        return Err(ExportError::Cancelled);
    }
    // Ohne mmap (Wechsel-/Netz-Volumes, A43): `read_all` liest ohnehin ganz.
    let src = RawSource::open_read(&item.path).map_err(|e| match e {
        lumen_raw::RawError::Io(k) if k.kind() == std::io::ErrorKind::NotFound => {
            ExportError::Io(std::io::ErrorKind::NotFound)
        }
        e => ExportError::Decode(e.to_string()),
    })?;
    let format = detect_format(src.head(), &src.ext()).map(|f| refine_format(f, &src));
    let file_size = std::fs::metadata(&item.path).ok().map(|m| m.len());
    let cx = TaskCx {
        cancel: Arc::clone(&g.stop),
        max_threads: Some(u.budget.background_workers().max(1) as u32),
    };
    let (bild, meta) = match u.registry.decode(&src, DecodeMode::Full, &cx) {
        Ok(r) => r,
        Err(_) if stop() => return Err(ExportError::Cancelled),
        Err(e) => return Err(ExportError::Decode(e.to_string())),
    };
    drop(src);
    let sidecar = lumen_sidecar::load(&item.path, u.data_dir.as_deref());
    let (state, sig) = match &item.catalog {
        Some((s, sig)) => (Some(s.as_ref()), sig.as_ref()),
        None => (None, None),
    };
    let (state, hint) = start_state(
        state,
        sig,
        Some(&sidecar),
        file_size,
        default_state_for(format, Some(&meta)),
    );
    Ok(Vorbereitet {
        bild: Arc::new(bild),
        meta,
        state,
        noise: None,
        hint,
        dir,
    })
}

/// Rendern, verkleinern, kodieren, schreiben (Thread `lumen-export`).
fn bild_exportieren(
    u: &Umgebung,
    g: &Geteilt,
    renderer: &ExportRenderer,
    item: &ExportItem,
    v: Vorbereitet,
    opts: &ExportOptions,
    stop: &dyn Fn() -> bool,
) -> Result<PathBuf, ExportError> {
    // Fehlt bei aktivem Entrauschen das Modell, schaetzt `render` es auf der
    // ganzen Quelle (`estimate_noise(voll, 2)`, N8 Task 1).
    let params = params_for_state(&v.state, v.noise);
    let voll = renderer
        .render(&u.gpu, &v.bild, &params, stop, &mut |_, _| {
            g.sperre().tiles += 1;
        })
        .map_err(|e| match e {
            GpuError::Cancelled => ExportError::Cancelled,
            e => ExportError::Gpu(e.to_string()),
        })?;
    drop(v.bild);
    let bild = resize_to(&voll, opts.size);
    let meta = match opts.meta {
        MetaMode::CameraLens => Some(ExportMeta::from(&v.meta)),
        MetaMode::None => None,
    };
    let bytes = encode(&bild, opts.format, meta.as_ref())?;
    drop(bild);
    drop(voll);
    if stop() {
        return Err(ExportError::Cancelled);
    }
    {
        let mut z = g.sperre();
        z.write_attempts += 1;
        if let Some((ok, e)) = &z.fail_write
            && z.write_attempts > *ok
        {
            return Err(e.clone());
        }
    }
    write_new(
        &v.dir,
        &stem_of(&item.path),
        opts.format.extension(),
        &bytes,
    )
}

/// Stand eines Stapels aus Sicht der App (Jobleiste, Fehlerliste und
/// Beenden-Rueckfrage zeichnet Task 9).
#[derive(Clone, Debug, PartialEq)]
pub struct ExportJob {
    pub progress: ExportProgress,
    /// Gescheiterte Bilder mit Grund.
    pub failures: Vec<(PathBuf, ExportError)>,
    /// Exportierte Bilder mit Hinweis (z. B. Begleitdatei neuer).
    pub notes: Vec<(PathBuf, StartHint)>,
    /// Zielordner der fertigen Dateien („Ordner öffnen“).
    pub out_dirs: Vec<PathBuf>,
    pub finished: bool,
    pub cancelled: bool,
}

impl ExportJob {
    fn new(job: ExportJobId, total: u64) -> ExportJob {
        ExportJob {
            progress: ExportProgress {
                job,
                done: 0,
                total,
                failed: 0,
            },
            failures: Vec::new(),
            notes: Vec::new(),
            out_dirs: Vec::new(),
            finished: false,
            cancelled: false,
        }
    }
}

/// Alle Stapel dieser Sitzung in Startreihenfolge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportJobs {
    jobs: Vec<ExportJob>,
}

impl ExportJobs {
    pub fn started(&mut self, job: ExportJobId, total: u64) {
        self.jobs.push(ExportJob::new(job, total));
    }

    pub fn on_event(&mut self, e: ExportEvent) {
        let Some(j) = self.jobs.iter_mut().find(|j| j.progress.job == e.job()) else {
            return;
        };
        match e {
            ExportEvent::Progress(p) => j.progress = p,
            ExportEvent::ItemDone { path, hint, .. } => {
                if hint != StartHint::None {
                    j.notes.push((path, hint));
                }
            }
            ExportEvent::ItemFailed { path, error, .. } => j.failures.push((path, error)),
            ExportEvent::Finished {
                done,
                failed,
                out_dirs,
                cancelled,
                ..
            } => {
                j.progress.done = done;
                j.progress.failed = failed;
                j.out_dirs = out_dirs;
                j.finished = true;
                j.cancelled = cancelled;
            }
        }
    }

    pub fn jobs(&self) -> &[ExportJob] {
        &self.jobs
    }

    pub fn get(&self, job: ExportJobId) -> Option<&ExportJob> {
        self.jobs.iter().find(|j| j.progress.job == job)
    }

    /// Meldung eines fertigen Stapels geschlossen.
    pub fn dismiss(&mut self, job: ExportJobId) {
        self.jobs.retain(|j| j.progress.job != job || !j.finished);
    }

    /// Nicht fertige Stapel.
    pub fn open(&self) -> impl Iterator<Item = &ExportJob> {
        self.jobs.iter().filter(|j| !j.finished)
    }

    /// Fuer die Beenden-Rueckfrage: (bearbeitet, gesamt) ueber alle offenen
    /// Stapel; `None` = keiner offen.
    pub fn open_progress(&self) -> Option<(u64, u64)> {
        let mut any = false;
        let (mut d, mut t) = (0, 0);
        for j in self.open() {
            any = true;
            d += j.progress.done + j.progress.failed;
            t += j.progress.total;
        }
        any.then_some((d, t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_sammeln_fehler_hinweise_und_ende() {
        let mut js = ExportJobs::default();
        let id = ExportJobId(1);
        js.started(id, 3);
        assert_eq!(js.open_progress(), Some((0, 3)));
        js.on_event(ExportEvent::ItemDone {
            job: id,
            path: "a".into(),
            out: "o/a.jpg".into(),
            hint: StartHint::SidecarNewer,
        });
        js.on_event(ExportEvent::ItemFailed {
            job: id,
            path: "b".into(),
            error: ExportError::Offline,
        });
        js.on_event(ExportEvent::Progress(ExportProgress {
            job: id,
            done: 1,
            total: 3,
            failed: 1,
        }));
        assert_eq!(js.open_progress(), Some((2, 3)));
        // Fremder Stapel wird ignoriert.
        js.on_event(ExportEvent::ItemFailed {
            job: ExportJobId(9),
            path: "x".into(),
            error: ExportError::Offline,
        });
        js.on_event(ExportEvent::Finished {
            job: id,
            done: 2,
            failed: 1,
            out_dirs: vec!["o".into()],
            cancelled: false,
        });
        let j = js.get(id).unwrap();
        assert!(j.finished);
        assert_eq!(j.notes, vec![(PathBuf::from("a"), StartHint::SidecarNewer)]);
        assert_eq!(j.failures, vec![(PathBuf::from("b"), ExportError::Offline)]);
        assert_eq!(js.open_progress(), None);
        js.dismiss(id);
        assert!(js.jobs().is_empty());
    }
}
