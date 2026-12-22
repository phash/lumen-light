//! Job-System (Spec N6 „Plugin-Nahtstellen“, „Threads“): Kennungen,
//! Fortschritt, Abbruch, gemeinsamer Pool `lumen-job-N` fuer Phase 2 des
//! Imports mit Vorrang fuer sichtbare Bilder und `CpuBudget`, Pause des
//! Hash-Jobs waehrend eines Imports.
//!
//! Aufbau: `Jobs` (geteilt per `Arc`) haelt die laufenden Jobs (Abbruch-Marke,
//! Teilbaum), die Phase-2-Warteschlange und das Budget. Jeder Import- bzw.
//! Neu-Einlesen-Job hat einen Steuer-Thread (`import.rs`), der Phase 1 selbst
//! macht und Phase 2 in die Warteschlange stellt; die Pool-Threads arbeiten
//! sie ab. Der Hash-Job (`hash_job.rs`) ist ein eigener Dauer-Thread.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use lumen_core::sched::CpuBudget;

use crate::card::{CardId, CardInfo};
use crate::card_import::{CardFile, CardHooks, CardImportPlan, CardReadStats};
use crate::events::{CatalogEvent, Sink};
use crate::hooks::HookRegistry;
use crate::ids::{FolderId, ImageId, ImportId, JobId, VolumeId};
use crate::import::{self, MetaOutcome, Phase2Ctx, Target};
use crate::own_writes::OwnWrites;
use crate::reconcile::ReconcileReq;
use crate::sidecar_sync::SidecarTask;
use crate::thumbs::ThumbScope;
use crate::volumes::{VolumeInfo, VolumeKind};
use crate::watch::{WatchMsg, WatchStats};
use crate::writer::CatalogCmd;
use crate::xmp::{XmpStats, XmpTask};

/// Art eines Hintergrundauftrags (Jobleiste zeigt alle generisch).
/// `Reconcile` umfasst auch das Fortsetzen offener Metadaten (Phase 2) nach
/// dem Oeffnen und beim Einhaengen eines Volumes („Metadaten lesen“).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JobKind {
    Import,
    CardScan,
    CardImport,
    Rescan,
    Thumbs,
    Hashes,
    Xmp,
    Reconcile,
}

/// Fortschritt eines Jobs. `phase` 1 = Durchlaufen (`total` 0 = noch
/// unbekannt), 2 = Metadaten, beim Hash-Job immer 3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobProgress {
    pub job: JobId,
    pub kind: JobKind,
    pub label: String,
    pub phase: u8,
    pub done: u64,
    pub total: u64,
    pub failed: u64,
    pub cancellable: bool,
}

/// Fehlertext einer Panik beim Lesen einer Datei im Pool (CATALOGA-3).
pub(crate) const PANIC_TEXT: &str = "Interner Fehler beim Lesen der Datei.";

/// Fehlertext: noch keine Volume-Liste (Laufwerk nicht erkannt).
pub(crate) const NO_VOLUMES_TEXT: &str = "Das Laufwerk wurde nicht erkannt.";

/// Hoechstens so viele Eintraege in `JobSummary::errors`.
pub const MAX_JOB_ERRORS: usize = 200;

/// Ergebnis eines Jobs. `added` = Bilder, die dieser Import in den Katalog
/// gebracht hat (auch eine Watcher-Zeile ohne Import, A44); `skipped` = schon
/// im Katalog bzw. gesperrte Dateien (Windows); `failed` = nicht lesbar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobSummary {
    pub import_id: Option<ImportId>,
    pub added: u64,
    pub skipped: u64,
    pub failed: u64,
    pub cancelled: bool,
    pub unsupported_names: u64,
    /// Pfad + Grund, hoechstens `MAX_JOB_ERRORS`.
    pub errors: Vec<(PathBuf, String)>,
    /// Weitere Fehler ueber die Liste hinaus.
    pub errors_more: u64,
    /// Kamera-Import: kopiert, obwohl ein Kandidat gleichen Namens und
    /// gleicher Groesse offline war bzw. fehlte und keinen Hash hatte (A59).
    pub dup_unchecked: u64,
    /// Kamera-Import abgebrochen, weil die Karte entfernt wurde.
    pub card_removed: bool,
    /// Kamera-Import abgelehnt: das Ziel liegt auf einer Speicherkarte
    /// (A47, `card::TargetError::OnCard`); nichts wurde angelegt.
    pub target_on_card: bool,
}

impl JobSummary {
    pub(crate) fn push_error(&mut self, path: PathBuf, msg: String) {
        if self.errors.len() < MAX_JOB_ERRORS {
            self.errors.push((path, msg));
        } else {
            self.errors_more += 1;
        }
    }
}

/// Ein laufender Job.
struct Entry {
    cancel: Arc<AtomicBool>,
    /// Teilbaum (Volume + `rel_path`), sobald bekannt; `None` = ganzer
    /// Katalog (Fortsetzen, Hash-Job).
    scope: Option<(VolumeId, String)>,
}

/// Ein Bild fuer Phase 2.
#[derive(Clone, Debug)]
pub(crate) struct MetaItem {
    pub id: ImageId,
    pub path: PathBuf,
    pub kind: VolumeKind,
}

/// Ein eingebettetes Vorschaubild fuer den Pool (`want_1600`,
/// `rebuild_thumbs`); das Ergebnis geht direkt an den Writer.
pub(crate) struct ThumbTask {
    pub id: ImageId,
    pub path: PathBuf,
    pub kind: VolumeKind,
    /// 400 oder 1600.
    pub edge: u32,
    /// Neu-Erzeugen-Job: Kennung, Abbruch, Fertig-Meldung je Bild.
    pub job: Option<(JobId, Arc<AtomicBool>, Sender<()>)>,
}

/// Arbeit eines Pool-Threads.
enum Work {
    /// Bild und ob es sichtbar ist (Vorrang).
    Meta(Queued, bool),
    Thumb(ThumbTask),
    Xmp(XmpTask),
}

/// Ergebnis eines Bildes fuer einen Phase-2-Job; `vorrang` = sichtbares
/// Bild, sofort schreiben statt im 50-ms-Buendel (Manuel 2026-12-09, 1A).
/// Die Marke reist mit dem Ergebnis: ein gemeinsamer Zaehler im Pool ordnete
/// sie dem Job zu, der zuerst irgendein Ergebnis empfing (zwei Abonnenten
/// desselben Bildes oder ein paralleler Job), nicht dem sichtbaren Bild.
pub(crate) struct Phase2Result {
    pub(crate) outcome: MetaOutcome,
    pub(crate) vorrang: bool,
}

/// Ein Job, der auf das Ergebnis eines Bildes wartet.
struct Sub {
    job: JobId,
    cancel: Arc<AtomicBool>,
    tx: Sender<Phase2Result>,
}

/// Ein Bild in der Warteschlange und alle Jobs, die es wollen.
struct Queued {
    item: MetaItem,
    subs: Vec<Sub>,
}

/// Phase-2-Warteschlange: Reihenfolge des Einstellens, sichtbare Bilder
/// (`prioritize`) zuerst; jedes Bild hoechstens einmal (wollen es mehrere
/// Jobs, bekommt jeder das Ergebnis).
#[derive(Default)]
struct MetaQueue {
    seq: u64,
    items: BTreeMap<u64, Queued>,
    by_id: HashMap<ImageId, u64>,
    prio: VecDeque<ImageId>,
    /// Vorschaubild-Auftraege; erst wenn keine Metadaten warten.
    thumbs: VecDeque<ThumbTask>,
    /// XMP-Schreibauftraege (Task 19): klein und vom Nutzer ausgeloest,
    /// darum vor allen anderen.
    xmp: VecDeque<XmpTask>,
}

impl MetaQueue {
    /// Naechstes Bild; `true` = aus der Sichtbaren-Liste (sofort schreiben).
    /// Sichtbare IDs, die (noch) nicht warten, bleiben vorgemerkt: die Liste
    /// kommt beim Start oft, bevor die Wiederaufnahme ihre Bilder einstellt
    /// (Manuel 2026-12-09, 1A; frueher verwarf ein leerer Blick sie).
    fn pop(&mut self) -> Option<(Queued, bool)> {
        let treffer = self.prio.iter().position(|id| self.by_id.contains_key(id));
        if let Some(i) = treffer
            && let Some(id) = self.prio.remove(i)
            && let Some(seq) = self.by_id.remove(&id)
            && let Some(q) = self.items.remove(&seq)
        {
            return Some((q, true));
        }
        let (_, q) = self.items.pop_first()?;
        self.by_id.remove(&q.item.id);
        self.prio.retain(|id| *id != q.item.id);
        Some((q, false))
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Pool-Groesse: hoechstens `background_workers()` = 4 arbeiten je nach
/// Budget.
const POOL_THREADS: usize = 4;
/// So oft schauen wartende Threads nach Stop-/Halte-Marken.
const SLICE: Duration = Duration::from_millis(50);

/// Testhaken des Hash-Jobs (laeuft vor dem Hashen einer Datei).
pub(crate) type HashHook = Arc<dyn Fn(&Path) + Send + Sync>;

/// Gemeinsamer Zustand aller Jobs.
pub(crate) struct Jobs {
    next: AtomicU64,
    entries: Mutex<HashMap<JobId, Entry>>,
    budget: Mutex<CpuBudget>,
    queue: Mutex<MetaQueue>,
    queue_cv: Condvar,
    /// Laufende Phasen 1/2 (Importe, Fortsetzen; spaeter Kamera-Import): der
    /// Hash-Job pausiert, solange > 0.
    importing: AtomicUsize,
    /// Hash-Job wecken (`true` = neue Arbeit moeglich).
    hash_wake: Mutex<bool>,
    hash_cv: Condvar,
    stop: AtomicBool,
    /// Ein Fortsetzen-Job laeuft.
    resuming: AtomicBool,
    /// Testhaken: Groessen der geschriebenen Phase-2-Buendel.
    bundles: Mutex<Vec<usize>>,
    /// Waehrend ein Fortsetzen-Job lief, kam neue Arbeit (Abgleich): danach
    /// noch einmal.
    resume_again: AtomicBool,
    threads: Mutex<Vec<JoinHandle<()>>>,
    pub(crate) writer: Sender<CatalogCmd>,
    pub(crate) sink: Sink,
    pub(crate) hooks: Arc<HookRegistry>,
    pub(crate) phase2: Arc<Phase2Ctx>,
    // Testhaken.
    hold1: AtomicBool,
    hold2: AtomicBool,
    order: Mutex<Vec<ImageId>>,
    on_hash: Mutex<Option<HashHook>>,
    /// Datenordner (Ausweichordner der Begleitdateien).
    pub(crate) data_dir: PathBuf,
    /// Eigene Lumen-Ordner (Daten- und Cache-Wurzel, `walk::own_keys`):
    /// Import, Watcher und Abgleich betreten sie nie (Final-Review storage-1).
    pub(crate) own_dirs: Vec<PathBuf>,
    /// Angemeldete eigene Schreibvorgaenge (A61).
    pub(crate) own: Arc<OwnWrites>,
    /// Waisen ohne passenden Hash: Fingerabdruck → `.lumen` (nur fuer diese
    /// Sitzung; der naechste Import/Abgleich findet sie wieder).
    orphans: Mutex<HashMap<[u8; 32], PathBuf>>,
    /// Auftraege an `lumen-sidecar`.
    sidecar_tx: Mutex<Option<Sender<SidecarTask>>>,
    /// Erkannte Karten (`lumen-volumes` aktualisiert die Liste vor jedem
    /// `CardDetected`/`CardGone`).
    pub(crate) cards: Arc<Mutex<Vec<CardInfo>>>,
    /// `LUMEN_CARD_ROOTS` bzw. `__with_card_roots` (Schreibsperre A47).
    pub(crate) card_override: Mutex<Option<Vec<PathBuf>>>,
    /// Letzte Volume-Liste von `lumen-volumes` (`None` = noch keine), fuer
    /// die Schreibsperre auf Karten-Volumes (A47).
    pub(crate) card_vols: Arc<Mutex<Option<Vec<VolumeInfo>>>>,
    /// Geraetenummer je Einhaengepunkt beim letzten Volume-Scan (Linux aus
    /// mountinfo, ohne Dateizugriff): ein leerer Einhaengepunkt nach dem
    /// Aushaengen hat eine andere (CATB-2).
    pub(crate) mount_devs: Arc<Mutex<HashMap<PathBuf, u64>>>,
    /// Testhaken: aktuelle Geraetenummer eines Einhaengepunkts vortaeuschen.
    mount_dev_fake: Mutex<HashMap<PathBuf, u64>>,
    /// Testhaken: `RestoreBackup` scheitert beim letzten Umbenennen.
    pub(crate) restore_fail_final: AtomicBool,
    /// Testhaken: laeuft im Abgleich direkt nach dem Lesen eines Ordners.
    #[allow(clippy::type_complexity)]
    pub(crate) after_reconcile_list: Mutex<Option<Arc<dyn Fn(&Path) + Send + Sync>>>,
    /// Letzter Karten-Scan je Karte (Ziel, Dateien): der Kamera-Import liest
    /// die Koepfe nicht erneut.
    pub(crate) last_scan: Mutex<HashMap<CardId, (PathBuf, Vec<CardFile>)>>,
    /// Kamera-Import-Wurzel (`set_photo_root`, Kamera-Import); gehoert zu
    /// den Ordnern, deren alte Temp-Dateien beim Start geloescht werden.
    pub(crate) photo_root: Mutex<Option<PathBuf>>,
    /// Testhaken des Kamera-Imports.
    pub(crate) card_hooks: Mutex<CardHooks>,
    /// Zaehler der Kartenzugriffe beim Kopieren (Testhaken).
    pub(crate) card_reads: Mutex<CardReadStats>,
    /// Aufrufe des Umschluesselns nach einem Hash (Testhaken, A70).
    pub(crate) rekeys: AtomicUsize,
    /// Auftraege an `lumen-reconcile` (Task 18).
    reconcile_tx: Mutex<Option<Sender<ReconcileReq>>>,
    /// Nachrichten an `lumen-watch`.
    watch_tx: Mutex<Option<Sender<WatchMsg>>>,
    /// Wurzeln mit gesundem Watcher (der Fokus-Abgleich laesst sie aus, A29).
    watch_healthy: Mutex<HashSet<FolderId>>,
    /// Ueberwachte Pfade (Testhaken).
    watched: Mutex<Vec<PathBuf>>,
    /// Zaehler des Watchers (Testhaken).
    watch_stats: Mutex<WatchStats>,
    /// Testhaken: Hinzufuegen einer Ueberwachung scheitert mit der Grenze.
    watch_fail_limit: AtomicBool,
    /// Dauer des letzten Hinzufuegens von Ueberwachungen in ms (-1 = keins).
    watch_start_ms: AtomicI64,
    /// `import.xmp_write` (Standard an, O1 = b); ein Pool-Auftrag schreibt
    /// nicht mehr, sobald sie faellt (A74).
    pub(crate) xmp_write: AtomicBool,
    /// Zaehler des XMP-Abgleichs und -Schreibens.
    pub(crate) xmp_stats: Mutex<XmpStats>,
}

impl Jobs {
    pub(crate) fn new(
        writer: Sender<CatalogCmd>,
        sink: Sink,
        hooks: Arc<HookRegistry>,
        data_dir: PathBuf,
        cache_dir: &Path,
        own: Arc<OwnWrites>,
    ) -> Self {
        let own_dirs = crate::walk::own_keys(&[&data_dir, cache_dir]);
        let n = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        Self {
            next: AtomicU64::new(1),
            entries: Mutex::new(HashMap::new()),
            budget: Mutex::new(CpuBudget::new(n, n)),
            queue: Mutex::new(MetaQueue::default()),
            queue_cv: Condvar::new(),
            importing: AtomicUsize::new(0),
            hash_wake: Mutex::new(false),
            hash_cv: Condvar::new(),
            stop: AtomicBool::new(false),
            resuming: AtomicBool::new(false),
            bundles: Mutex::new(Vec::new()),
            resume_again: AtomicBool::new(false),
            threads: Mutex::new(Vec::new()),
            writer,
            sink,
            hooks,
            phase2: Arc::new(Phase2Ctx::new(data_dir.clone(), Arc::clone(&own))),
            hold1: AtomicBool::new(false),
            hold2: AtomicBool::new(false),
            order: Mutex::new(Vec::new()),
            on_hash: Mutex::new(None),
            data_dir,
            own_dirs,
            own,
            orphans: Mutex::new(HashMap::new()),
            sidecar_tx: Mutex::new(None),
            cards: Arc::new(Mutex::new(Vec::new())),
            card_override: Mutex::new(None),
            card_vols: Arc::new(Mutex::new(None)),
            mount_devs: Arc::new(Mutex::new(HashMap::new())),
            mount_dev_fake: Mutex::new(HashMap::new()),
            restore_fail_final: AtomicBool::new(false),
            after_reconcile_list: Mutex::new(None),
            last_scan: Mutex::new(HashMap::new()),
            photo_root: Mutex::new(None),
            card_hooks: Mutex::new(CardHooks::default()),
            card_reads: Mutex::new(CardReadStats::default()),
            rekeys: AtomicUsize::new(0),
            reconcile_tx: Mutex::new(None),
            watch_tx: Mutex::new(None),
            watch_healthy: Mutex::new(HashSet::new()),
            watched: Mutex::new(Vec::new()),
            watch_stats: Mutex::new(WatchStats::default()),
            watch_fail_limit: AtomicBool::new(false),
            watch_start_ms: AtomicI64::new(-1),
            xmp_write: AtomicBool::new(true),
            xmp_stats: Mutex::new(XmpStats::default()),
        }
    }

    pub(crate) fn card_hooks_mut(&self) -> std::sync::MutexGuard<'_, CardHooks> {
        lock(&self.card_hooks)
    }

    /// Wurzeln, unter denen nie geschrieben wird (`card::guard_roots`);
    /// `None` = noch keine Volume-Liste.
    pub(crate) fn guard_roots(&self) -> Option<Vec<PathBuf>> {
        let vols = lock(&self.card_vols).clone()?;
        let over = lock(&self.card_override).clone();
        Some(crate::card::guard_roots(
            over.as_deref(),
            &lock(&self.cards),
            &vols,
        ))
    }

    /// Schreibsperre fuer Kamera-Import-Ziele (A47, CATALOGA-1): `Err` mit
    /// `TARGET_ON_CARD_TEXT`, wenn `path` auf einer Karte liegt. Wartet
    /// hoechstens `wait` auf die erste Volume-Liste; ohne sie wird
    /// abgelehnt (unbekannt ist nicht „sicher“).
    pub(crate) fn check_target(&self, path: &Path, wait: Duration) -> Result<(), String> {
        let end = std::time::Instant::now() + wait;
        let roots = loop {
            if let Some(r) = self.guard_roots() {
                break r;
            }
            if std::time::Instant::now() >= end || self.stop.load(Ordering::SeqCst) {
                return Err(NO_VOLUMES_TEXT.to_owned());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        if crate::card::on_card(path, &roots) {
            Err(crate::card::TARGET_ON_CARD_TEXT.to_owned())
        } else {
            Ok(())
        }
    }

    /// Geraetenummer des Einhaengepunkts beim letzten Volume-Scan (`None` =
    /// keine: Windows, noch kein Scan, Netz-Volume ausserhalb Linux, nicht
    /// mehr gelistet).
    pub(crate) fn mount_record(&self, mount: &Path) -> Option<u64> {
        lock(&self.mount_devs).get(mount).copied()
    }

    /// Ist am Einhaengepunkt noch dasselbe Dateisystem wie beim Merken von
    /// `expected` (`mount_record`)? Ein ausgehaengtes Volume hinterlaesst
    /// oft einen leeren Ordner (fstab/autofs), der „eingehaengt“ aussieht,
    /// bis der naechste Scan kommt: dort nie „fehlt“ setzen (Anti-Ziel
    /// „offline, nie fehlt“, CATB-2). Nie ein `stat` (haengender `hard`-
    /// NFS-Mount, R2-CATALOGB-1): Linux liest mountinfo. Gibt es schon eine
    /// Volume-Liste, muss der Einhaengepunkt darin noch stehen (ein Scan
    /// nach dem Aushaengen raeumt ihn, bevor der Writer den neuen Stand
    /// kennt, R2-CATALOGB-2). Ohne Volume-Liste und ohne `expected`: `true`.
    pub(crate) fn mount_intact(&self, mount: &Path, expected: Option<u64>) -> bool {
        let listed = lock(&self.card_vols)
            .as_ref()
            .is_none_or(|v| v.iter().any(|v| v.mount_path == mount));
        if !listed {
            return false;
        }
        let Some(rec) = expected else {
            return true;
        };
        let now = lock(&self.mount_dev_fake)
            .get(mount)
            .copied()
            .or_else(|| crate::volumes::mount_dev_now(mount));
        now == Some(rec)
    }

    pub(crate) fn fake_mount_dev(&self, mount: PathBuf, dev: Option<u64>) {
        let mut m = lock(&self.mount_dev_fake);
        match dev {
            Some(d) => {
                m.insert(mount, d);
            }
            None => {
                m.remove(&mount);
            }
        }
    }

    /// Erkannte Karte mit dieser Kennung.
    pub(crate) fn card(&self, id: &CardId) -> Option<CardInfo> {
        lock(&self.cards).iter().find(|c| &c.id == id).cloned()
    }

    /// Pool-Threads und Hash-Job starten.
    pub(crate) fn start(self: &Arc<Self>) {
        for i in 0..POOL_THREADS {
            let jobs = Arc::clone(self);
            self.spawn(format!("lumen-job-{i}"), move || jobs.worker(i));
        }
        let jobs = Arc::clone(self);
        self.spawn("lumen-hash-job".to_owned(), move || {
            crate::hash_job::run(&jobs);
        });
        let (tx, rx) = channel();
        let jobs = Arc::clone(self);
        if self.spawn("lumen-sidecar".to_owned(), move || {
            crate::sidecar_sync::run(&jobs, &rx);
        }) {
            *lock(&self.sidecar_tx) = Some(tx);
        }
        let (tx, rx) = channel();
        let jobs = Arc::clone(self);
        if self.spawn("lumen-reconcile".to_owned(), move || {
            crate::reconcile::run(&jobs, &rx);
        }) {
            *lock(&self.reconcile_tx) = Some(tx);
        }
        let (tx, rx) = channel();
        let jobs = Arc::clone(self);
        let tx2 = tx.clone();
        if self.spawn("lumen-watch".to_owned(), move || {
            crate::watch::run(&jobs, &rx, &tx2);
        }) {
            *lock(&self.watch_tx) = Some(tx);
        }
    }

    /// Abgleichsauftrag an `lumen-reconcile` (nach `shutdown`: verworfen).
    pub(crate) fn reconcile(&self, req: ReconcileReq) {
        if let Some(tx) = lock(&self.reconcile_tx).as_ref() {
            let _ = tx.send(req);
        }
    }

    /// Nachricht an `lumen-watch` (nach `shutdown`: verworfen).
    pub(crate) fn watch(&self, msg: WatchMsg) {
        if let Some(tx) = lock(&self.watch_tx).as_ref() {
            let _ = tx.send(msg);
        }
    }

    /// Stand des Watchers (von `lumen-watch`).
    pub(crate) fn set_watch_state(&self, healthy: HashSet<FolderId>, paths: Vec<PathBuf>) {
        *lock(&self.watch_healthy) = healthy;
        *lock(&self.watched) = paths;
    }

    /// Wurzeln mit gesundem Watcher.
    pub(crate) fn watch_healthy(&self) -> HashSet<FolderId> {
        lock(&self.watch_healthy).clone()
    }

    pub(crate) fn watched(&self) -> Vec<PathBuf> {
        lock(&self.watched).clone()
    }

    pub(crate) fn note_watch(&self, f: impl FnOnce(&mut WatchStats)) {
        f(&mut lock(&self.watch_stats));
    }

    pub(crate) fn watch_stats(&self) -> WatchStats {
        *lock(&self.watch_stats)
    }

    pub(crate) fn set_watch_fail_limit(&self, on: bool) {
        self.watch_fail_limit.store(on, Ordering::SeqCst);
    }

    pub(crate) fn watch_fail_limit(&self) -> bool {
        self.watch_fail_limit.load(Ordering::SeqCst)
    }

    pub(crate) fn set_watch_start_ms(&self, ms: i64) {
        self.watch_start_ms.store(ms, Ordering::SeqCst);
    }

    pub(crate) fn watch_start_ms(&self) -> Option<i64> {
        let v = self.watch_start_ms.load(Ordering::SeqCst);
        (v >= 0).then_some(v)
    }

    /// Auftrag an `lumen-sidecar` (nach `shutdown`: verworfen).
    pub(crate) fn sidecar(&self, task: SidecarTask) {
        if let Some(tx) = lock(&self.sidecar_tx).as_ref() {
            let _ = tx.send(task);
        }
    }

    /// Waise merken, bis ein Inhalts-Hash passt.
    pub(crate) fn remember_orphan(&self, fingerprint: [u8; 32], path: PathBuf) {
        lock(&self.orphans).insert(fingerprint, path);
    }

    /// Gemerkte Waise zu diesem Inhalts-Hash (verlaesst die Liste).
    pub(crate) fn take_orphan(&self, sha: &[u8; 32]) -> Option<PathBuf> {
        lock(&self.orphans).remove(sha)
    }

    /// Thread starten und merken (nicht nach `stop`). `false` = nicht
    /// gestartet.
    fn spawn(&self, name: String, f: impl FnOnce() + Send + 'static) -> bool {
        let mut threads = lock(&self.threads);
        if self.stopped() {
            return false;
        }
        match std::thread::Builder::new().name(name).spawn(f) {
            Ok(h) => {
                threads.retain(|h| !h.is_finished());
                threads.push(h);
                true
            }
            Err(e) => {
                self.sink
                    .send(CatalogEvent::Error(format!("Job-Thread: {e}")));
                false
            }
        }
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Alle Jobs abbrechen, Threads beenden und auf sie warten.
    pub(crate) fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        for e in lock(&self.entries).values() {
            e.cancel.store(true, Ordering::SeqCst);
        }
        {
            let _q = lock(&self.queue);
            self.queue_cv.notify_all();
        }
        {
            let _w = lock(&self.hash_wake);
            self.hash_cv.notify_all();
        }
        lock(&self.sidecar_tx).take();
        lock(&self.reconcile_tx).take();
        lock(&self.watch_tx).take();
        let threads = std::mem::take(&mut *lock(&self.threads));
        for h in threads {
            let _ = h.join();
        }
    }

    /// Neuer Job; liefert Kennung und Abbruch-Marke.
    pub(crate) fn register(&self) -> (JobId, Arc<AtomicBool>) {
        let id = JobId(self.next.fetch_add(1, Ordering::Relaxed));
        let cancel = Arc::new(AtomicBool::new(self.stopped()));
        lock(&self.entries).insert(
            id,
            Entry {
                cancel: Arc::clone(&cancel),
                scope: None,
            },
        );
        (id, cancel)
    }

    pub(crate) fn finish(&self, job: JobId) {
        lock(&self.entries).remove(&job);
    }

    /// Teilbaum eines Jobs (vom Writer beim Beginn des Imports gesetzt).
    pub(crate) fn set_scope(&self, job: JobId, volume: VolumeId, rel: &str) {
        if let Some(e) = lock(&self.entries).get_mut(&job) {
            e.scope = Some((volume, rel.to_owned()));
        }
    }

    pub(crate) fn cancel(&self, job: JobId) {
        if let Some(e) = lock(&self.entries).get(&job) {
            e.cancel.store(true, Ordering::SeqCst);
        }
        self.drop_queued(job);
    }

    /// Bricht alle Jobs ab, deren Teilbaum sich mit `rel` auf `volume`
    /// ueberschneidet (Ordner entfernen, Review Focus 3).
    pub(crate) fn cancel_overlapping(&self, volume: VolumeId, rel: &str) {
        let hit: Vec<JobId> = lock(&self.entries)
            .iter()
            .filter(|(_, e)| {
                e.scope
                    .as_ref()
                    .is_some_and(|(v, r)| *v == volume && (under(r, rel) || under(rel, r)))
            })
            .map(|(id, e)| {
                e.cancel.store(true, Ordering::SeqCst);
                *id
            })
            .collect();
        for job in hit {
            self.drop_queued(job);
        }
    }

    /// Laeuft ein Job, dessen Teilbaum sich mit `rel` auf `volume`
    /// ueberschneidet (Import/Neu-Einlesen)? Der Abgleich laesst solche
    /// Baeume aus, der Durchlauf des Jobs deckt sie ab.
    pub(crate) fn overlaps(&self, volume: VolumeId, rel: &str) -> bool {
        lock(&self.entries).values().any(|e| {
            e.scope
                .as_ref()
                .is_some_and(|(v, r)| *v == volume && (under(r, rel) || under(rel, r)))
        })
    }

    /// Nimmt `job` aus allen wartenden Bildern; Bilder ohne weiteren Job
    /// verlassen die Warteschlange.
    fn drop_queued(&self, job: JobId) {
        let mut q = lock(&self.queue);
        let mut gone = Vec::new();
        for (s, it) in &mut q.items {
            it.subs.retain(|sub| sub.job != job);
            if it.subs.is_empty() {
                gone.push(*s);
            }
        }
        for s in gone {
            if let Some(it) = q.items.remove(&s) {
                q.by_id.remove(&it.item.id);
            }
        }
        q.thumbs
            .retain(|t| t.job.as_ref().is_none_or(|(j, _, _)| *j != job));
    }

    /// Vorschaubild-Auftrag in den Pool; `front` = vor allen anderen
    /// (interaktiv: 1600er fuer eine sichtbare Kachel).
    pub(crate) fn enqueue_thumb(&self, task: ThumbTask, front: bool) {
        let mut q = lock(&self.queue);
        if front {
            q.thumbs.push_front(task);
        } else {
            q.thumbs.push_back(task);
        }
        self.queue_cv.notify_all();
    }

    /// XMP-Schreibauftrag in den Pool (vor allen anderen).
    pub(crate) fn enqueue_xmp(&self, task: XmpTask) {
        let mut q = lock(&self.queue);
        q.xmp.push_back(task);
        self.queue_cv.notify_all();
    }

    /// Zaehler aendern.
    pub(crate) fn note_xmp(&self, f: impl FnOnce(&mut XmpStats)) {
        f(&mut lock(&self.xmp_stats));
    }

    pub(crate) fn xmp_stats(&self) -> XmpStats {
        *lock(&self.xmp_stats)
    }

    pub(crate) fn set_budget(&self, b: CpuBudget) {
        *lock(&self.budget) = b;
        {
            let _q = lock(&self.queue);
            self.queue_cv.notify_all();
        }
        self.wake_hash();
    }

    pub(crate) fn budget(&self) -> CpuBudget {
        *lock(&self.budget)
    }

    /// Testhaken: ein Phase-2-Buendel dieser Groesse wurde geschrieben.
    pub(crate) fn note_bundle(&self, n: usize) {
        lock(&self.bundles).push(n);
    }

    pub(crate) fn phase2_bundles(&self) -> Vec<usize> {
        lock(&self.bundles).clone()
    }

    /// Sichtbare Bilder zuerst (ersetzt die vorige Liste).
    pub(crate) fn prioritize(&self, visible: Vec<ImageId>) {
        let mut q = lock(&self.queue);
        q.prio = visible.into();
        self.queue_cv.notify_all();
    }

    /// Stellt Bilder in Phase 2 ein; Ergebnisse gehen an `tx`. Wartet ein
    /// Bild schon fuer einen anderen Job, haengt sich dieser Job an (kein
    /// zweites Lesen). Liefert die Zahl der Bilder, deren Ergebnis an `tx`
    /// kommt.
    pub(crate) fn enqueue(
        &self,
        job: JobId,
        cancel: &Arc<AtomicBool>,
        items: Vec<MetaItem>,
        tx: &Sender<Phase2Result>,
    ) -> u64 {
        let mut q = lock(&self.queue);
        let mut n = 0;
        for item in items {
            let sub = Sub {
                job,
                cancel: Arc::clone(cancel),
                tx: tx.clone(),
            };
            if let Some(&seq) = q.by_id.get(&item.id) {
                if let Some(it) = q.items.get_mut(&seq)
                    && !it.subs.iter().any(|s| s.job == job)
                {
                    it.subs.push(sub);
                    n += 1;
                }
                continue;
            }
            q.seq += 1;
            let seq = q.seq;
            q.by_id.insert(item.id, seq);
            q.items.insert(
                seq,
                Queued {
                    item,
                    subs: vec![sub],
                },
            );
            n += 1;
        }
        self.queue_cv.notify_all();
        n
    }

    /// Pool-Thread `index`: arbeitet nur, solange `index <
    /// background_workers()`.
    fn worker(&self, index: usize) {
        crate::prio::lower_current_thread();
        loop {
            let work = {
                let mut q = lock(&self.queue);
                loop {
                    if self.stopped() {
                        return;
                    }
                    if !self.hold2.load(Ordering::SeqCst)
                        && index < self.budget().background_workers()
                    {
                        if let Some(t) = q.xmp.pop_front() {
                            break Work::Xmp(t);
                        }
                        if let Some((job, vorrang)) = q.pop() {
                            break Work::Meta(job, vorrang);
                        }
                        if let Some(t) = q.thumbs.pop_front() {
                            break Work::Thumb(t);
                        }
                    }
                    q = self
                        .queue_cv
                        .wait_timeout(q, SLICE)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            };
            let (mut job, vorrang) = match work {
                Work::Meta(job, vorrang) => (job, vorrang),
                Work::Thumb(t) => {
                    self.thumb_work(&t);
                    continue;
                }
                Work::Xmp(t) => {
                    // Panik beim Lesen/Schreiben fremder Dateien beendet nie
                    // den Pool-Thread (CATALOGA-3).
                    let outcome = catch_unwind(AssertUnwindSafe(|| {
                        crate::xmp::run_write(&t, &self.own, &self.xmp_write)
                    }))
                    .unwrap_or(crate::xmp::XmpOutcome::Unexpected);
                    let _ = self.writer.send(CatalogCmd::XmpDone {
                        id: t.id,
                        created_at: t.created_at,
                        outcome,
                    });
                    continue;
                }
            };
            job.subs.retain(|s| !s.cancel.load(Ordering::SeqCst));
            let Some(first) = job.subs.first() else {
                continue;
            };
            lock(&self.order).push(job.item.id);
            // Abbruch-Marke: die des ersten Jobs; ein Abbruch liefert
            // `Skipped`, die Zeile bleibt `pending` fuer den naechsten Lauf.
            let cancel = if job.subs.len() == 1 {
                Arc::clone(&first.cancel)
            } else {
                Arc::new(AtomicBool::new(false))
            };
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                import::process_item(&self.phase2, &job.item, &cancel)
            }))
            .unwrap_or_else(|_| MetaOutcome::Failed {
                id: job.item.id,
                path: job.item.path.clone(),
                format: None,
                msg: PANIC_TEXT.to_owned(),
            });
            // Jeder Abonnent bekommt die Vorrang-Marke mit seinem Ergebnis.
            for s in &job.subs {
                let _ = s.tx.send(Phase2Result {
                    outcome: outcome.clone(),
                    vorrang,
                });
            }
        }
    }

    /// Ein Vorschaubild-Auftrag: eingebettete Vorschau lesen, kodieren, an
    /// den Writer; danach (auch abgebrochen) die Fertig-Meldung.
    fn thumb_work(&self, t: &ThumbTask) {
        let cancel = t.job.as_ref().map_or_else(
            || Arc::new(AtomicBool::new(false)),
            |(_, c, _)| Arc::clone(c),
        );
        if !cancel.load(Ordering::SeqCst)
            && let Ok(Some(r)) = catch_unwind(AssertUnwindSafe(|| {
                import::process_thumb(&self.phase2, t, &cancel)
            }))
        {
            let _ = self.writer.send(CatalogCmd::StoreThumbs(vec![r]));
        }
        if let Some((_, _, done)) = &t.job {
            let _ = done.send(());
        }
    }

    // ------------------------------------------------------------ Starten

    /// „Vorschaubilder neu erzeugen“ in einem eigenen Steuer-Thread.
    pub(crate) fn spawn_rebuild(self: &Arc<Self>, scope: ThumbScope) -> JobId {
        let (job, cancel) = self.register();
        let jobs = Arc::clone(self);
        let c = Arc::clone(&cancel);
        if !self.spawn(format!("lumen-thumbs-{}", job.0), move || {
            import::run_rebuild(&jobs, job, &c, scope);
        }) {
            self.finish(job);
            self.sink.send(CatalogEvent::JobDone {
                job,
                kind: JobKind::Thumbs,
                summary: JobSummary {
                    cancelled: true,
                    ..JobSummary::default()
                },
            });
        }
        job
    }

    /// Import bzw. Neu-Einlesen in einem eigenen Steuer-Thread.
    pub(crate) fn spawn_import(self: &Arc<Self>, target: Target, kind: JobKind) -> JobId {
        let (job, cancel) = self.register();
        let jobs = Arc::clone(self);
        let c = Arc::clone(&cancel);
        let t = target.clone();
        if !self.spawn(format!("lumen-import-{}", job.0), move || {
            import::run_import(&jobs, job, &c, t, kind);
        }) {
            self.finish(job);
            let mut summary = JobSummary {
                cancelled: true,
                ..JobSummary::default()
            };
            if let Target::Path(p) = target {
                summary.push_error(p, "Der Import konnte nicht starten.".to_owned());
            }
            self.sink.send(CatalogEvent::JobDone { job, kind, summary });
        }
        job
    }

    /// Phase 2 fuer alle `pending`-Zeilen eingehaengter Volumes (nach dem
    /// Oeffnen und wenn ein Volume eingehaengt wird). Laeuft hoechstens
    /// einmal gleichzeitig.
    /// Kommt der Aufruf, waehrend einer laeuft (Abgleich mit neuen bzw.
    /// geaenderten Zeilen), laeuft danach ein weiterer Durchgang.
    pub(crate) fn spawn_resume(self: &Arc<Self>) {
        if self.resuming.swap(true, Ordering::SeqCst) {
            self.resume_again.store(true, Ordering::SeqCst);
            return;
        }
        let jobs = Arc::clone(self);
        if !self.spawn("lumen-import-resume".to_owned(), move || {
            loop {
                jobs.resume_again.store(false, Ordering::SeqCst);
                import::run_resume(&jobs);
                if jobs.stopped() || !jobs.resume_again.load(Ordering::SeqCst) {
                    break;
                }
            }
            jobs.resuming.store(false, Ordering::SeqCst);
            // Zwischen der letzten Pruefung und dem Zuruecksetzen angefragt.
            if jobs.resume_again.swap(false, Ordering::SeqCst) {
                jobs.spawn_resume();
            }
        }) {
            self.resuming.store(false, Ordering::SeqCst);
        }
    }

    /// Karten-Scan (Dialogdaten) in einem eigenen Thread `lumen-card-scan`.
    pub(crate) fn spawn_card_scan(self: &Arc<Self>, card: CardId, target: PathBuf) -> JobId {
        let (job, cancel) = self.register();
        let jobs = Arc::clone(self);
        let c = Arc::clone(&cancel);
        if !self.spawn("lumen-card-scan".to_owned(), move || {
            crate::card_import::run_scan(&jobs, job, &c, &card, &target);
        }) {
            self.finish(job);
            self.sink.send(CatalogEvent::JobDone {
                job,
                kind: JobKind::CardScan,
                summary: JobSummary {
                    cancelled: true,
                    ..JobSummary::default()
                },
            });
        }
        job
    }

    /// Kamera-Import in einem eigenen Thread `lumen-card-copy` (daneben
    /// `lumen-card-hash`).
    pub(crate) fn spawn_card_import(self: &Arc<Self>, plan: CardImportPlan) -> JobId {
        let (job, cancel) = self.register();
        let jobs = Arc::clone(self);
        let c = Arc::clone(&cancel);
        if !self.spawn("lumen-card-copy".to_owned(), move || {
            crate::card_import::run_import(&jobs, job, &c, plan);
        }) {
            self.finish(job);
            self.sink.send(CatalogEvent::JobDone {
                job,
                kind: JobKind::CardImport,
                summary: JobSummary {
                    cancelled: true,
                    ..JobSummary::default()
                },
            });
        }
        job
    }

    /// Beliebige kurze Hintergrundarbeit (freier Platz, Fotos-Wurzel,
    /// Temp-Aufraeumen) auf einem eigenen Thread.
    pub(crate) fn spawn_task(&self, name: &str, f: impl FnOnce() + Send + 'static) {
        self.spawn(name.to_owned(), f);
    }

    // ------------------------------------------------------- Hash-Pause

    /// Phase 1/2 beginnt: Hash-Job pausiert, bis die Marke faellt.
    pub(crate) fn importing(self: &Arc<Self>) -> ImportingGuard {
        self.importing.fetch_add(1, Ordering::SeqCst);
        ImportingGuard(Arc::clone(self))
    }

    pub(crate) fn is_importing(&self) -> bool {
        self.importing.load(Ordering::SeqCst) > 0
    }

    /// Hash-Job wecken (neue oder geaenderte Zeilen, Volume eingehaengt).
    pub(crate) fn wake_hash(&self) {
        *lock(&self.hash_wake) = true;
        self.hash_cv.notify_all();
    }

    /// Hash-Job: wartet hoechstens `SLICE` auf einen Weckruf; `true` = es
    /// gab einen (Marke zurueckgesetzt).
    pub(crate) fn wait_hash_wake(&self) -> bool {
        let mut w = lock(&self.hash_wake);
        if !*w {
            w = self
                .hash_cv
                .wait_timeout(w, SLICE)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        std::mem::replace(&mut *w, false)
    }

    // ------------------------------------------------------------ Testhaken

    pub(crate) fn set_hold1(&self, on: bool) {
        self.hold1.store(on, Ordering::SeqCst);
    }

    /// Phase 1: nach jedem geschriebenen Buendel warten, solange gehalten.
    pub(crate) fn wait_hold1(&self, cancel: &AtomicBool) {
        while self.hold1.load(Ordering::SeqCst) && !cancel.load(Ordering::SeqCst) && !self.stopped()
        {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(crate) fn set_hold2(&self, on: bool) {
        self.hold2.store(on, Ordering::SeqCst);
        let _q = lock(&self.queue);
        self.queue_cv.notify_all();
    }

    pub(crate) fn phase2_order(&self) -> Vec<ImageId> {
        lock(&self.order).clone()
    }

    pub(crate) fn set_on_hash(&self, f: Option<HashHook>) {
        *lock(&self.on_hash) = f;
    }

    pub(crate) fn on_hash(&self) -> Option<HashHook> {
        lock(&self.on_hash).clone()
    }
}

/// Haelt den Hash-Job an, solange sie lebt.
pub(crate) struct ImportingGuard(Arc<Jobs>);

impl Drop for ImportingGuard {
    fn drop(&mut self) {
        self.0.importing.fetch_sub(1, Ordering::SeqCst);
        self.0.wake_hash();
    }
}

/// `rel` liegt in `top` (gleich oder darunter; `''` = ganze Wurzel).
pub(crate) fn under(rel: &str, top: &str) -> bool {
    top.is_empty()
        || rel == top
        || (rel.len() > top.len() && rel.starts_with(top) && rel.as_bytes()[top.len()] == b'/')
}

#[cfg(test)]
mod tests {
    use super::{ImageId, MetaItem, MetaQueue, Queued, VolumeKind, under};

    fn rein(q: &mut MetaQueue, id: i64) {
        q.seq += 1;
        let seq = q.seq;
        q.by_id.insert(ImageId(id), seq);
        q.items.insert(
            seq,
            Queued {
                item: MetaItem {
                    id: ImageId(id),
                    path: std::path::PathBuf::from(format!("{id}.jpg")),
                    kind: VolumeKind::Fixed,
                },
                subs: Vec::new(),
            },
        );
    }

    /// Manuel 2026-12-09 (1A): sichtbare IDs, die (noch) nicht in der
    /// Warteschlange stehen, bleiben vorgemerkt; Vorrang-Bilder werden als
    /// solche gemeldet (sofort schreiben).
    #[test]
    fn vorrang_bleibt_vorgemerkt() {
        let mut q = MetaQueue {
            prio: vec![ImageId(5), ImageId(9), ImageId(3)].into(),
            ..MetaQueue::default()
        };
        assert!(q.pop().is_none());
        for id in 1..=6 {
            rein(&mut q, id);
        }
        let reihe: Vec<(i64, bool)> = std::iter::from_fn(|| q.pop())
            .map(|(it, vorrang)| (it.item.id.0, vorrang))
            .collect();
        assert_eq!(
            reihe,
            vec![
                (5, true),
                (3, true),
                (1, false),
                (2, false),
                (4, false),
                (6, false)
            ]
        );
        // 9 kam nie: bleibt vorgemerkt, bis eine neue Liste kommt.
        assert_eq!(q.prio, vec![ImageId(9)]);
        rein(&mut q, 9);
        assert_eq!(q.pop().map(|(it, v)| (it.item.id.0, v)), Some((9, true)));
    }

    #[test]
    fn teilbaum() {
        assert!(under("a/b", "a"));
        assert!(under("a", "a"));
        assert!(under("a", ""));
        assert!(!under("ab", "a"));
        assert!(!under("a", "a/b"));
    }
}
