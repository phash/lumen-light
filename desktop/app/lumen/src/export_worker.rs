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
//! ueber den `GpuScheduler`) → `resize_to` → `encode` → `write_new_in`.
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
    DirMode, ExportError, ExportMeta, ExportOptions, MetaMode, Target, encode, resize_to, stem_of,
    target_dir, write_new_in,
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
/// `state` = Stand im Speicher ohne volles Bild (offenes Bild, das vor
/// seinem Vollbild gewechselt wurde, N8 Task 9): gewinnt vor Katalog und
/// Begleitdatei, kein Hinweis; die Begleitdatei wird nicht gelesen (ihr
/// Schreiben kann noch laufen).
#[derive(Clone)]
pub struct ExportItem {
    pub path: PathBuf,
    pub catalog: Option<(Box<ImageEditState>, Option<StoredSidecar>)>,
    pub live: Option<(ImageEditState, Arc<Rgb16Image>, Option<NoiseModel>, RawMeta)>,
    pub state: Option<Box<ImageEditState>>,
}

impl ExportItem {
    /// Lose Datei bzw. Katalogbild ohne Stand.
    pub fn file(path: PathBuf) -> ExportItem {
        ExportItem {
            path,
            catalog: None,
            live: None,
            state: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExportJobId(pub u64);

/// Vorschaubild fuers Veroeffentlichen (N9 Task 14): `state` ist schon der
/// Stand fuer die Vorschau (Basis ohne Edit + Preset), nie der des Editors;
/// `full` = volles Bild des Editors (ohne Kopie), sonst dekodiert der Thread
/// `path` selbst. Kein Schreiben: weder Datei noch Begleitdatei noch Katalog.
#[derive(Clone, Debug)]
pub struct PreviewJob {
    pub path: PathBuf,
    pub state: ImageEditState,
    pub full: Option<(Arc<Rgb16Image>, Option<NoiseModel>)>,
    /// Hoechstgroesse des JPEG (`lumen_export::preview_limit`).
    pub limit: usize,
}

/// Fehler des Vorschaubilds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewError {
    /// Auch 1280 px mit Qualitaet 75 ist zu gross.
    TooBig,
    /// Decode/GPU/Thread; Text fuer den Nutzer.
    Failed(String),
}

/// Fertiges Vorschaubild zum Auftrag `id` (`start_preview`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewDone {
    pub id: u64,
    pub result: Result<Vec<u8>, PreviewError>,
}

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
        /// Startstand kam aus dem Katalog (Hinweistext „Katalogstand“ statt
        /// „Standardeinstellungen“, E14).
        catalog: bool,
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
    /// N11: Datenordner (Ausweichordner der Begleitdateien) ab jetzt; die App
    /// ruft es nach `CatalogEvent::Opened`, wenn der Start ihn zurueckhielt.
    fn set_data_dir(&self, dir: PathBuf) {
        let _ = dir;
    }
    /// N9 Task 14: Vorschaubild rendern und kodieren (vor wartenden
    /// Stapeln, in einem laufenden Stapel nach dem aktuellen Bild); Ergebnis
    /// per `poll_previews`.
    fn start_preview(&self, job: PreviewJob) -> u64;
    fn poll_previews(&self) -> Vec<PreviewDone>;
    /// Wartende Vorschau verwerfen (eine laufende rendert zu Ende, ihr
    /// Ergebnis verwirft die App).
    fn cancel_preview(&self, id: u64);
}

struct Stapel {
    id: ExportJobId,
    items: Vec<ExportItem>,
    opts: ExportOptions,
}

/// Buchfuehrung des laufenden Stapels (fuer den Panik-Fall).
struct Laufend {
    id: ExportJobId,
    paths: Vec<PathBuf>,
    /// Schon gemeldete Bilder (ItemDone/ItemFailed, in Stapel-Reihenfolge).
    reported: usize,
    done: u64,
    failed: u64,
}

struct Zustand {
    stapel: VecDeque<Stapel>,
    current: Option<Laufend>,
    /// Der laufende Stapel wurde abgebrochen.
    cancel_current: bool,
    shutdown: bool,
    /// Der Thread ist (nach einer Panik) beendet.
    dead: bool,
    next_id: u64,
    events: Vec<ExportEvent>,
    card_roots: Vec<PathBuf>,
    /// Testhaken: nach so vielen erfolgreichen Schreibversuchen scheitert
    /// jedes weitere Schreiben mit diesem Fehler.
    fail_write: Option<(u32, ExportError)>,
    write_attempts: u32,
    tiles: u64,
    /// Testhaken: Geraeteverlust nach so vielen fertigen Bildern.
    lose_after: Option<u64>,
    /// Testhaken: Panik beim Bild mit diesem Index (je Stapel).
    panic_at: Option<usize>,
    done_total: u64,
    /// Wartende Vorschaubilder (N9 Task 14), Nummer und Auftrag.
    previews: VecDeque<(u64, PreviewJob)>,
    /// Laufendes Vorschaubild (fuer den Panik-Fall).
    preview_current: Option<u64>,
    previews_done: Vec<PreviewDone>,
    next_preview: u64,
}

struct Geteilt {
    z: Mutex<Zustand>,
    cv: Condvar,
    /// Abbruch des laufenden Stapels bzw. Beenden.
    stop: AtomicBool,
    /// Decode des laufenden Stapels abbrechen (`TaskCx`): Abbruch, Beenden,
    /// Platte voll, Geraeteverlust.
    decode_cancel: Arc<AtomicBool>,
    /// Testhaken: Geraeteverlust simuliert.
    sim_lost: AtomicBool,
    notify: Notify,
}

impl Geteilt {
    fn sperre(&self) -> MutexGuard<'_, Zustand> {
        self.z.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ereignis ablegen (zaehlt fuer den laufenden Stapel mit) und die App
    /// wecken.
    fn melden(&self, e: ExportEvent) {
        let mut z = self.sperre();
        if let Some(l) = z.current.as_mut()
            && l.id == e.job()
        {
            match &e {
                ExportEvent::ItemDone { .. } => {
                    l.reported += 1;
                    l.done += 1;
                }
                ExportEvent::ItemFailed { .. } => {
                    l.reported += 1;
                    l.failed += 1;
                }
                _ => {}
            }
        }
        if matches!(e, ExportEvent::ItemDone { .. }) {
            z.done_total += 1;
            if z.lose_after.is_some_and(|n| z.done_total >= n) {
                self.sim_lost.store(true, Ordering::SeqCst);
            }
        }
        z.events.push(e);
        drop(z);
        (self.notify)();
    }
}

/// Alle Bilder scheitern mit `error`, dann `Finished` (ohne Lock-Halter).
fn alle_scheitern(
    events: &mut Vec<ExportEvent>,
    id: ExportJobId,
    paths: impl IntoIterator<Item = PathBuf>,
    done: u64,
    failed: u64,
    error: &ExportError,
) {
    let mut failed = failed;
    for path in paths {
        failed += 1;
        events.push(ExportEvent::ItemFailed {
            job: id,
            path,
            error: error.clone(),
        });
    }
    events.push(ExportEvent::Finished {
        job: id,
        done,
        failed,
        out_dirs: Vec::new(),
        cancelled: false,
    });
}

/// Echter Export-Thread, siehe Modulkommentar.
pub struct ExportWorker {
    geteilt: Arc<Geteilt>,
    handle: Option<JoinHandle<()>>,
    /// Geteilt mit `Umgebung::data_dir` (N11 `set_data_dir`).
    data_dir: Arc<Mutex<Option<PathBuf>>>,
}

/// Was der Thread von aussen braucht.
struct Umgebung {
    gpu: Gpu,
    sched: Arc<GpuScheduler>,
    registry: Arc<DecoderRegistry>,
    budget: CpuBudget,
    /// Ausweichordner der Begleitdateien; `None` bis `set_data_dir` (N11),
    /// wenn der Start ihn zurueckhielt.
    data_dir: Arc<Mutex<Option<PathBuf>>>,
}

/// Fehlertext, wenn der Export-Thread abgestuerzt ist (Detail in
/// `export-errors`, daher aus `strings.rs`).
const ERR_THREAD_PANIC: &str = crate::strings::EXPORT_ERR_THREAD_PANIC;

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
                dead: false,
                next_id: 1,
                events: Vec::new(),
                card_roots: Vec::new(),
                fail_write: None,
                write_attempts: 0,
                tiles: 0,
                lose_after: None,
                panic_at: None,
                done_total: 0,
                previews: VecDeque::new(),
                preview_current: None,
                previews_done: Vec::new(),
                next_preview: 1,
            }),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            decode_cancel: Arc::new(AtomicBool::new(false)),
            sim_lost: AtomicBool::new(false),
            notify,
        });
        let g = Arc::clone(&geteilt);
        let data_dir = Arc::new(Mutex::new(data_dir));
        let umgebung = Umgebung {
            gpu,
            sched,
            registry,
            budget,
            data_dir: Arc::clone(&data_dir),
        };
        let handle = std::thread::Builder::new()
            .name(EXPORT_THREAD.into())
            .spawn(move || {
                let _wache = Wache(Arc::clone(&g));
                lauf(umgebung, g);
            })
            .map_err(|e| eprintln!("lumen: Thread {EXPORT_THREAD} nicht gestartet: {e}"))
            .ok();
        if handle.is_none() {
            geteilt.sperre().dead = true;
        }
        ExportWorker {
            geteilt,
            handle,
            data_dir,
        }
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

    /// Nur Tests: das Geraet gilt nach `n` fertigen Bildern als verloren
    /// (wie `Gpu::is_lost`).
    #[doc(hidden)]
    pub fn __lose_device_after(&self, n: u64) {
        let mut z = self.geteilt.sperre();
        z.lose_after = Some(n);
        if z.done_total >= n {
            self.geteilt.sim_lost.store(true, Ordering::SeqCst);
        }
    }

    /// Nur Tests: `lumen-export` geraet beim Bild mit Index `i` in Panik.
    #[doc(hidden)]
    pub fn __panic_at(&self, i: usize) {
        self.geteilt.sperre().panic_at = Some(i);
    }
}

/// Raeumt nach einer Panik von `lumen-export` auf: laufender und wartende
/// Stapel enden mit `Internal`, `running()` wird falsch, spaetere Stapel
/// scheitern sofort.
struct Wache(Arc<Geteilt>);

impl Drop for Wache {
    fn drop(&mut self) {
        let mut z = self.0.sperre();
        z.dead = true;
        if !std::thread::panicking() {
            return;
        }
        let error = ExportError::Internal(ERR_THREAD_PANIC.to_owned());
        let mut events = Vec::new();
        if let Some(l) = z.current.take() {
            let rest = l.paths.into_iter().skip(l.reported);
            alle_scheitern(&mut events, l.id, rest, l.done, l.failed, &error);
        }
        for s in std::mem::take(&mut z.stapel) {
            let paths = s.items.into_iter().map(|i| i.path);
            alle_scheitern(&mut events, s.id, paths, 0, 0, &error);
        }
        z.events.extend(events);
        let offen: Vec<u64> = z
            .preview_current
            .take()
            .into_iter()
            .chain(
                std::mem::take(&mut z.previews)
                    .into_iter()
                    .map(|(id, _)| id),
            )
            .collect();
        for id in offen {
            z.previews_done.push(PreviewDone {
                id,
                result: Err(PreviewError::Failed(ERR_THREAD_PANIC.to_owned())),
            });
        }
        drop(z);
        (self.0.notify)();
    }
}

impl ExportBackend for ExportWorker {
    fn start(&self, items: Vec<ExportItem>, opts: ExportOptions) -> ExportJobId {
        let mut z = self.geteilt.sperre();
        let id = ExportJobId(z.next_id);
        z.next_id += 1;
        if z.dead {
            // Thread weg (Panik): jedes Bild scheitert sofort.
            let error = ExportError::Internal(ERR_THREAD_PANIC.to_owned());
            let paths = items.into_iter().map(|i| i.path);
            alle_scheitern(&mut z.events, id, paths, 0, 0, &error);
            drop(z);
            (self.geteilt.notify)();
            return id;
        }
        z.stapel.push_back(Stapel { id, items, opts });
        drop(z);
        self.geteilt.cv.notify_all();
        id
    }

    fn cancel(&self, job: ExportJobId) {
        let mut z = self.geteilt.sperre();
        if z.current.as_ref().is_some_and(|l| l.id == job) {
            z.cancel_current = true;
            self.geteilt.stop.store(true, Ordering::SeqCst);
            self.geteilt.decode_cancel.store(true, Ordering::SeqCst);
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
            drop(z);
            (self.geteilt.notify)();
        }
    }

    fn poll(&self) -> Vec<ExportEvent> {
        std::mem::take(&mut self.geteilt.sperre().events)
    }

    fn running(&self) -> bool {
        let z = self.geteilt.sperre();
        !z.dead && (z.current.is_some() || !z.stapel.is_empty())
    }

    fn set_card_roots(&self, roots: Vec<PathBuf>) {
        self.geteilt.sperre().card_roots = roots;
    }

    fn set_data_dir(&self, dir: PathBuf) {
        *self
            .data_dir
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(dir);
    }

    fn start_preview(&self, job: PreviewJob) -> u64 {
        let mut z = self.geteilt.sperre();
        let id = z.next_preview;
        z.next_preview += 1;
        if z.dead {
            z.previews_done.push(PreviewDone {
                id,
                result: Err(PreviewError::Failed(ERR_THREAD_PANIC.to_owned())),
            });
            drop(z);
            (self.geteilt.notify)();
            return id;
        }
        z.previews.push_back((id, job));
        drop(z);
        self.geteilt.cv.notify_all();
        id
    }

    fn poll_previews(&self) -> Vec<PreviewDone> {
        std::mem::take(&mut self.geteilt.sperre().previews_done)
    }

    fn cancel_preview(&self, id: u64) {
        self.geteilt.sperre().previews.retain(|(i, _)| *i != id);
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
        self.geteilt.decode_cancel.store(true, Ordering::SeqCst);
        self.geteilt.cv.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Naechste Arbeit des Threads: Vorschaubilder vor wartenden Stapeln.
enum Arbeit {
    Vorschau(u64, Box<PreviewJob>),
    Stapel(Stapel, Vec<PathBuf>),
}

fn lauf(u: Umgebung, g: Arc<Geteilt>) {
    let renderer = ExportRenderer::new(&u.gpu, Arc::clone(&u.sched));
    loop {
        let arbeit = {
            let mut z = g.sperre();
            loop {
                if z.shutdown {
                    return;
                }
                if let Some((id, job)) = z.previews.pop_front() {
                    z.preview_current = Some(id);
                    break Arbeit::Vorschau(id, Box::new(job));
                }
                if let Some(s) = z.stapel.pop_front() {
                    z.current = Some(Laufend {
                        id: s.id,
                        paths: s.items.iter().map(|i| i.path.clone()).collect(),
                        reported: 0,
                        done: 0,
                        failed: 0,
                    });
                    z.cancel_current = false;
                    g.stop.store(false, Ordering::SeqCst);
                    g.decode_cancel.store(false, Ordering::SeqCst);
                    break Arbeit::Stapel(s, z.card_roots.clone());
                }
                z = g.cv.wait(z).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let (stapel, card_roots) = match arbeit {
            Arbeit::Vorschau(id, job) => {
                vorschau_einzeln(&u, &g, &renderer, id, *job);
                continue;
            }
            Arbeit::Stapel(s, roots) => (s, roots),
        };
        let out_dirs = stapel_ausfuehren(&u, &g, &renderer, &stapel, &card_roots);
        let mut z = g.sperre();
        let l = z.current.take();
        let cancelled = z.cancel_current || z.shutdown;
        z.cancel_current = false;
        let (done, failed) = l.map_or((0, 0), |l| (l.done, l.failed));
        z.events.push(ExportEvent::Finished {
            job: stapel.id,
            done,
            failed,
            out_dirs,
            cancelled,
        });
        drop(z);
        (g.notify)();
    }
}

/// Ein dekodiertes, fuer den Render vorbereitetes Bild.
struct Vorbereitet {
    bild: Arc<Rgb16Image>,
    meta: RawMeta,
    state: ImageEditState,
    noise: Option<NoiseModel>,
    hint: StartHint,
    /// Startstand aus dem Katalog.
    catalog: bool,
    dir: PathBuf,
}

/// Grund bei Geraeteverlust (echt oder Testhaken).
fn geraet_weg(u: &Umgebung, g: &Geteilt) -> Option<ExportError> {
    if g.sim_lost.load(Ordering::SeqCst) {
        return Some(ExportError::Gpu(
            GpuError::DeviceLost("simuliert".into()).to_string(),
        ));
    }
    u.gpu
        .lost_reason()
        .map(|r| ExportError::Gpu(GpuError::DeviceLost(r).to_string()))
}

/// Fuehrt einen Stapel aus; liefert die Zielordner der fertigen Dateien.
/// Zaehler stehen in `Zustand::current` (`Geteilt::melden`).
///
/// Geraeteverlust ist ein Fehler, kein Abbruch: das betroffene und alle
/// weiteren Bilder scheitern mit `Gpu` (spaetere Stapel ebenso). Die App
/// startet nach einem Geraeteverlust ohnehin neu (N3), der Worker baut
/// kein neues Geraet.
fn stapel_ausfuehren(
    u: &Umgebung,
    g: &Geteilt,
    renderer: &ExportRenderer,
    stapel: &Stapel,
    card_roots: &[PathBuf],
) -> Vec<PathBuf> {
    let job = stapel.id;
    let total = stapel.items.len() as u64;
    let fortschritt = || {
        let z = g.sperre();
        let (done, failed) = z.current.as_ref().map_or((0, 0), |l| (l.done, l.failed));
        ExportEvent::Progress(ExportProgress {
            job,
            done,
            total,
            failed,
        })
    };
    g.melden(fortschritt());
    let mut out_dirs: Vec<PathBuf> = Vec::new();
    // Abbruch durch den Nutzer bzw. Beenden.
    let stop = || g.stop.load(Ordering::SeqCst);
    let decode_stop = || g.decode_cancel.load(Ordering::SeqCst);
    // Rest des Stapels scheitert mit diesem Grund (Platte voll,
    // Geraeteverlust), ab diesem Index.
    let mut rest: Option<(usize, ExportError)> = None;
    if let Some(e) = geraet_weg(u, g) {
        rest = Some((0, e));
    }
    if rest.is_none() {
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
                rest = Some((0, ExportError::Internal(e.to_string())));
                return;
            }
            for (i, r) in rx {
                if stop() {
                    break;
                }
                if g.sperre().panic_at == Some(i) {
                    panic!("Testhaken: Panik bei Bild {i}");
                }
                if let Some(e) = geraet_weg(u, g) {
                    rest = Some((i, e));
                    break;
                }
                let item = &stapel.items[i];
                let ergebnis = r.and_then(|v| {
                    let (hint, catalog) = (v.hint, v.catalog);
                    bild_exportieren(u, g, renderer, item, v, &stapel.opts, &stop)
                        .map(|out| (out, hint, catalog))
                });
                match ergebnis {
                    Ok((out, hint, catalog)) => {
                        if let Some(d) = out.parent()
                            && !out_dirs.iter().any(|x| x == d)
                        {
                            out_dirs.push(d.to_path_buf());
                        }
                        g.melden(ExportEvent::ItemDone {
                            job,
                            path: item.path.clone(),
                            out,
                            hint,
                            catalog,
                        });
                    }
                    // Abbruch: das laufende Bild wird verworfen, ohne Fehler.
                    Err(ExportError::Cancelled) if stop() => break,
                    // Geraet waehrend des Bildes verloren: dieses und der Rest.
                    Err(_) if geraet_weg(u, g).is_some() => {
                        rest = geraet_weg(u, g).map(|e| (i, e));
                        break;
                    }
                    Err(ExportError::DiskFull) => {
                        rest = Some((i, ExportError::DiskFull));
                        break;
                    }
                    Err(error) => {
                        g.melden(ExportEvent::ItemFailed {
                            job,
                            path: item.path.clone(),
                            error,
                        });
                    }
                }
                g.melden(fortschritt());
                // Wartende Vorschaubilder (Task 14) zwischen zwei Bildern,
                // nicht erst nach dem ganzen Stapel.
                vorschauen_bedienen(u, g, renderer);
            }
            // Laufenden Decode beenden (Platte voll, Geraeteverlust); der
            // Decode-Thread sieht danach den geschlossenen Kanal.
            if rest.is_some() {
                g.decode_cancel.store(true, Ordering::SeqCst);
            }
        });
    }
    // Platte voll bzw. Geraeteverlust: alle weiteren Bilder scheitern
    // ungeprueft mit demselben Grund (Spec: „alle weiteren wuerden auch
    // scheitern“).
    if let Some((ab, error)) = rest
        && !stop()
    {
        for item in &stapel.items[ab..] {
            g.melden(ExportEvent::ItemFailed {
                job,
                path: item.path.clone(),
                error: error.clone(),
            });
        }
        g.melden(fortschritt());
    }
    out_dirs
}

/// Kanonischer Pfad ueber den naechsten existierenden Vorfahren: `Export/`
/// neben dem Original gibt es vor dem ersten Export noch nicht, der Ordner
/// des Originals aber schon (Symlinks aufgeloest). `None`, wenn kein
/// Vorfahr existiert.
fn kanonisch_ueber_vorfahr(dir: &Path) -> Option<PathBuf> {
    let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
    let mut cur = dir;
    loop {
        if let Ok(k) = std::fs::canonicalize(cur) {
            return Some(rest.iter().rev().fold(k, |p, c| p.join(c)));
        }
        rest.push(cur.file_name()?);
        cur = cur.parent()?;
    }
}

/// Liegt `dir` unter einer erkannten Kartenwurzel? Lexikalisch und
/// kanonisch (Symlink bzw. andere Schreibweise unter Windows), verglichen
/// wie `own_writes::same_key` (N6 A47).
fn auf_karte(dir: &Path, card_roots: &[PathBuf]) -> bool {
    use lumen_catalog::own_writes::same_key;
    let kanon = kanonisch_ueber_vorfahr(dir).map(|d| same_key(&d));
    let lexikalisch = same_key(dir);
    card_roots.iter().any(|root| {
        lexikalisch.starts_with(same_key(root))
            || std::fs::canonicalize(root)
                .ok()
                .map(|r| same_key(&r))
                .zip(kanon.as_ref())
                .is_some_and(|(r, d)| d.starts_with(r))
    })
}

/// „Neben dem Original“: Ordner des Originals und das Original selbst
/// bestehen. Der Ordner allein genuegt nicht: liegt das Original direkt in
/// der Wurzel eines festen Mountpunkts, besteht nach dem Abziehen der leere
/// Mountpunkt weiter, und `Export/` laege auf der Systemplatte (Review r2
/// EXPORTBENCH-2).
fn original_da(path: &Path) -> bool {
    path.parent().is_some_and(Path::is_dir) && std::fs::symlink_metadata(path).is_ok()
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
    // Fester Ordner fehlt (Laufwerk abgezogen): nie still anlegen, sonst
    // landen die Dateien unter dem leeren Mountpunkt (Review Minor 7).
    if matches!(opts.target, Target::Folder(_)) && !dir.is_dir() {
        return Err(ExportError::TargetMissing(dir));
    }
    // „Neben dem Original“: Ordner des Originals weg = ausgehaengt, auch
    // fuer ein im Editor offenes Bild (Review r1 EB-2; `write_new_in`
    // prueft beim Schreiben noch einmal, das Laufwerk kann waehrend Decode
    // und Rendern abgezogen werden).
    if matches!(opts.target, Target::BesideOriginal) && !original_da(&item.path) {
        return Err(ExportError::Offline);
    }
    if let Some((state, bild, noise, meta)) = &item.live {
        return Ok(Vorbereitet {
            bild: Arc::clone(bild),
            meta: meta.clone(),
            state: state.clone(),
            noise: *noise,
            hint: StartHint::None,
            catalog: false,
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
        cancel: Arc::clone(&g.decode_cancel),
        max_threads: Some(u.budget.background_workers().max(1) as u32),
    };
    let (bild, meta) = match u.registry.decode(&src, DecodeMode::Full, &cx) {
        Ok(r) => r,
        Err(_) if stop() => return Err(ExportError::Cancelled),
        Err(e) => return Err(ExportError::Decode(e.to_string())),
    };
    drop(src);
    if let Some(state) = &item.state {
        return Ok(Vorbereitet {
            bild: Arc::new(bild),
            meta,
            state: state.as_ref().clone(),
            noise: None,
            hint: StartHint::None,
            catalog: false,
            dir,
        });
    }
    let data_dir = u
        .data_dir
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let sidecar = lumen_sidecar::load(&item.path, data_dir.as_deref());
    let (state, sig) = match &item.catalog {
        Some((s, sig)) => (Some(s.as_ref()), sig.as_ref()),
        None => (None, None),
    };
    let catalog = state.is_some();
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
        catalog,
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
    let mode = match opts.target {
        Target::BesideOriginal => DirMode::Create,
        Target::Folder(_) => DirMode::MustExist,
    };
    // Laufwerk waehrend Decode/Rendern abgezogen (EXPORTBENCH-2).
    if mode == DirMode::Create && !original_da(&item.path) {
        return Err(ExportError::Offline);
    }
    write_new_in(
        &v.dir,
        &stem_of(&item.path),
        opts.format.extension(),
        &bytes,
        mode,
    )
}

/// Ein Vorschaubild ausfuehren und melden. Abbruch nur beim Beenden (ein
/// Abbruch des Stapels trifft die Vorschau nicht).
fn vorschau_einzeln(
    u: &Umgebung,
    g: &Geteilt,
    renderer: &ExportRenderer,
    id: u64,
    job: PreviewJob,
) {
    let stop = || g.sperre().shutdown;
    let result = vorschau(u, g, renderer, job, &stop);
    let mut z = g.sperre();
    z.preview_current = None;
    z.previews_done.push(PreviewDone { id, result });
    drop(z);
    (g.notify)();
}

/// Alle wartenden Vorschaubilder ausfuehren (zwischen zwei Stapelbildern).
fn vorschauen_bedienen(u: &Umgebung, g: &Geteilt, renderer: &ExportRenderer) {
    loop {
        let next = {
            let mut z = g.sperre();
            let n = z.previews.pop_front();
            if let Some((id, _)) = &n {
                z.preview_current = Some(*id);
            }
            n
        };
        match next {
            Some((id, job)) => vorschau_einzeln(u, g, renderer, id, job),
            None => break,
        }
    }
}

/// Vorschaubild fuers Veroeffentlichen (N9 Task 14): volles Bild des
/// Editors oder eigener Decode, Rendern ueber denselben `ExportRenderer`
/// (Hintergrund-Submits am `GpuScheduler`), dann Stufen-JPEG. Schreibt
/// nichts.
fn vorschau(
    u: &Umgebung,
    g: &Geteilt,
    renderer: &ExportRenderer,
    job: PreviewJob,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>, PreviewError> {
    if let Some(e) = geraet_weg(u, g) {
        return Err(PreviewError::Failed(e.to_string()));
    }
    let (bild, noise) = match job.full {
        Some((bild, noise)) => (bild, noise),
        None => {
            if !u.sched.wait_decode_allowed(stop) {
                return Err(PreviewError::Failed(ExportError::Cancelled.to_string()));
            }
            let src = RawSource::open_read(&job.path).map_err(|e| {
                PreviewError::Failed(ExportError::Decode(e.to_string()).to_string())
            })?;
            // Eigener Abbruch-Schalter: der Stapel darf diesen Decode nicht
            // beenden (er kann zwischen zwei Stapelbildern laufen).
            let cx = TaskCx {
                cancel: Arc::new(AtomicBool::new(false)),
                max_threads: Some(u.budget.background_workers().max(1) as u32),
            };
            let (bild, _) = u
                .registry
                .decode(&src, DecodeMode::Full, &cx)
                .map_err(|e| {
                    PreviewError::Failed(ExportError::Decode(e.to_string()).to_string())
                })?;
            (Arc::new(bild), None)
        }
    };
    crate::marketplace::preview_render::render_and_encode(
        &u.gpu, renderer, &bild, &job.state, noise, job.limit, stop,
    )
}

/// Hinweis zu einem exportierten Bild (E14).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportNote {
    pub path: PathBuf,
    pub hint: StartHint,
    /// Startstand aus dem Katalog (sonst Begleitdatei bzw. Standard).
    pub catalog: bool,
}

/// Stand eines Stapels aus Sicht der App (Jobleiste, Fehlerliste und
/// Beenden-Rueckfrage zeichnet Task 9).
#[derive(Clone, Debug, PartialEq)]
pub struct ExportJob {
    pub progress: ExportProgress,
    /// Gescheiterte Bilder mit Grund.
    pub failures: Vec<(PathBuf, ExportError)>,
    /// Exportierte Bilder mit Hinweis (z. B. Begleitdatei neuer).
    pub notes: Vec<ExportNote>,
    /// Zielordner der fertigen Dateien („Ordner oeffnen“).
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
            ExportEvent::ItemDone {
                path,
                hint,
                catalog,
                ..
            } => {
                if hint != StartHint::None {
                    j.notes.push(ExportNote {
                        path,
                        hint,
                        catalog,
                    });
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

    /// Original ueber einen Symlink auf die Karte erreicht: `Export/` gibt es
    /// noch nicht, trotzdem gilt das Ziel als Karte (N8 Review Minor 3).
    #[cfg(unix)]
    #[test]
    fn karte_ueber_symlink_erkannt() {
        let basis = std::env::temp_dir().join(format!("lumen-n8-karte-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&basis);
        let karte = basis.join("NIKON");
        std::fs::create_dir_all(karte.join("DCIM")).unwrap();
        std::fs::write(karte.join("DCIM/a.jpg"), b"x").unwrap();
        let link = basis.join("karte-link");
        std::os::unix::fs::symlink(&karte, &link).unwrap();
        let original = link.join("DCIM/a.jpg");
        let ziel = target_dir(&original, &lumen_export::Target::BesideOriginal);
        assert!(!ziel.exists());
        assert!(auf_karte(&ziel, std::slice::from_ref(&karte)));
        // Ordner neben der Karte: kein Treffer.
        let fremd = basis.join("fotos/Export");
        std::fs::create_dir_all(basis.join("fotos")).unwrap();
        assert!(!auf_karte(&fremd, std::slice::from_ref(&karte)));
        std::fs::remove_dir_all(&basis).unwrap();
    }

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
            catalog: true,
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
        assert_eq!(
            j.notes,
            vec![ExportNote {
                path: PathBuf::from("a"),
                hint: StartHint::SidecarNewer,
                catalog: true,
            }]
        );
        assert_eq!(j.failures, vec![(PathBuf::from("b"), ExportError::Offline)]);
        assert_eq!(js.open_progress(), None);
        js.dismiss(id);
        assert!(js.jobs().is_empty());
    }
}
