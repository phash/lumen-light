//! Schreib-Thread `lumen-catalog-w`: haelt Sperre und Schreibverbindung,
//! oeffnet asynchron (Builder-Ruling 10), fuehrt die Auftraege aus einem
//! `mpsc`-Kanal `CatalogCmd` der Reihe nach aus (FIFO: ein `load_edit` nach
//! `upsert_edit` sieht den neuen Stand), schliesst sauber bei `Shutdown`.
//!
//! Regeln (Plan N6 Task 4):
//! - `set_meta` = eine Transaktion, Statements zu je 500 IDs, setzt
//!   `meta_changed_at`; fehlt eine ID, wird alles zurueckgerollt.
//! - `upsert_edit`: erste Zeile `revision = 1` (nach einer geloeschten
//!   Zeile deren Revision + 1, `edit_revision_floor`), sonst `revision + 1`,
//!   `updated_at`, `provisional = 0`; N7: nur bei passender erwarteter
//!   Revision (`edits::upsert`), sonst `EditConflict`.
//! - Presets (N7 Task 10): Seeding im Startablauf, `create`/`replace_body`/
//!   `delete` je eine Transaktion (`presets`).
//! - Jede erfolgreiche Aenderung meldet `ImagesChanged(ids)`.
//! - `SQLITE_FULL` → `DISK_FULL_TEXT`; `SQLITE_CORRUPT`/`SQLITE_NOTADB` →
//!   einmal `CatalogEvent::Corrupt`, danach kein Schreibversuch mehr (auch
//!   kein `clean_shutdown = 1` und keine Sicherung beim Beenden).
//! - Volumes (Task 5): `lumen-volumes` schickt jede geaenderte Liste; der
//!   Writer gleicht sie mit `volumes` ab (online: Einhaengepunkt, Label,
//!   Art, Karte, `last_seen_at` uebernehmen), meldet `Volumes` und gibt dem
//!   Lese-Thread die Menge der eingehaengten Volumes. Offline setzt nie
//!   `missing`; `missing` darf nur fuer ein eingehaengtes Volume gesetzt
//!   werden (`Writer::volume_online`). Neue Zeilen in `volumes` nur ueber
//!   `Writer::volume_for_path`, das danach neu abgleicht.
//! - Import (Task 8): die Steuer-Threads buendeln selbst (Phase 1 je 256
//!   Zeilen, Phase 2 je 256 Ergebnisse bzw. 50 ms); je Buendel eine
//!   Transaktion. Ein Buendel eines abgebrochenen Jobs wird verworfen (Ordner
//!   inzwischen entfernt, Review Focus 3). Zeilen aus dem Importer per
//!   `upsert_from_importer`, aus dem Watcher per `insert_from_watcher` (A44).
//! - Begleitdatei (Task 9, `sidecar_sync`, `pending`): Phase-2-Ergebnisse
//!   tragen die gelesene `.lumen` (`apply`), nach jedem gespeicherten Hash
//!   wird eine vorlaeufige Bearbeitung geprueft (`Verify` an
//!   `lumen-sidecar`) und eine wartende Waise zugeordnet; `pending_writes`
//!   entstehen bei `upsert_edit` auf einem offline liegenden Volume, bei
//!   `sidecar_failed` und wenn der Katalog gegen eine fremde Aenderung
//!   gewinnt. Neuversuch nach der ersten Volume-Meldung, bei jedem Volume
//!   offline → online und bei `reconcile`.
//! - Vorschaubilder (Task 10, `thumbs`): der Writer haelt die einzige
//!   schreibende Verbindung zu `thumbs.sqlite` (geoeffnet mit der
//!   `catalog_uuid`). Phase-2-Ergebnisse tragen das eingebettete 400er,
//!   Pool-Auftraege (`want_1600`, `rebuild_thumbs`) kommen als
//!   `StoreThumbs`, App-Renders als `StoreRendered`. Gespeichert wird nur,
//!   was zur aktuellen Dateiversion der Zeile passt (`ImageThumbInfo::
//!   matches`), unter der aktuellen Signatur (Inhalts-Hash, sonst Groesse ‖
//!   mtime); ein gueltiges entwickeltes Vorschaubild wird nie durch ein
//!   eingebettetes ersetzt. Nach jedem gespeicherten Hash werden die
//!   Eintraege umgeschluesselt (A70), beim Entfernen geloescht. Fehler der
//!   Cache-Datei sind still (defekt → neu anlegen).
//! - Watcher und Abgleich (Task 18, `reconcile`, `watch`): der Writer gibt
//!   `lumen-watch` nach jeder Aenderung von Volumes oder Wurzeln die Liste
//!   der zu ueberwachenden Wurzeln (`update_watch`), beantwortet die
//!   Abfragen von `lumen-reconcile` (`DirKnown`, `MissingWithHash`) und wendet
//!   dessen Aenderungen an (`ReconcileApply`, `ReconcileInsert`, `Relink`)
//!   sowie Umbenennungen des Watchers (`RenamePath`). Baum-Abgleiche: beim
//!   ersten Volume-Stand und jedem neu eingehaengten Volume (dessen
//!   Wurzeln), `reconcile(Focus)` (Wurzeln ohne gesunden Watcher, hoechstens
//!   alle 60 s), `reconcile(VolumeOnline)`, `reconcile(Rescan)`; Baeume mit
//!   laufendem Import werden ausgelassen.
//! - XMP (Task 19, `xmp`, `pending`): jede Meta-Aenderung legt bei
//!   `xmp_write` einen Auftrag `pending_writes('xmp')` an bzw. startet seine
//!   Entprellung neu (nie auf Karten, A47). Der Writer wartet bis zur
//!   naechsten Faelligkeit (2 s) und reicht faellige Auftraege eingehaengter,
//!   nicht fehlender Bilder an den Pool (`dispatch_xmp`); das Ergebnis
//!   (`XmpDone`) merkt `xmp_name`/`xmp_mtime_ns` bzw. zaehlt nur. Fremd
//!   geaenderte XMP-Dateien liest `lumen-sidecar` (`CheckXmp`), angewandt
//!   werden sie mit `xmp::apply_sync`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, sync_channel};
use std::time::Duration;

use lumen_core::edit_state::ImageEditState;
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::library::sharpness::SharpnessRecord;
use lumen_core::presets::{PresetBody, default_presets};
use lumen_core::profile_groups::GroupSet;
use lumen_core::util::natural::natural_key;
use lumen_sidecar::DiskState;
use rusqlite::types::Value;
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, TransactionBehavior, params, params_from_iter,
};

use crate::batch::{self, BatchDbError, UndoError};
use crate::card_import::{self, Candidate, CardStart};
use crate::db::{self, CatalogLock, CatalogPaths, OpenMode};
use crate::edit_hash::edit_hash;
use crate::edits::{self, EditConflict, EditVersion};
use crate::events::{CatalogEvent, Sink, StoredSidecar};
use crate::hash_job::{self, HashItem, HashOutcome};
use crate::ids::{FolderId, ImageId, ImportId, JobId, VolumeId};
use crate::import::{self, BeginError, ImportStart, MetaOutcome, NewRow, RowsOut};
use crate::jobs::{JobSummary, Jobs, MetaItem};
use crate::pending::{self, ReconcileReason, Scope};
use crate::presets::{
    self, MarketplacePreset, OwnRemote, PresetDbError, PresetId, PresetOrigin, PresetRow,
};
use crate::reader::ReaderCmd;
use crate::reconcile::{self, Apply, DirInfo, ReconcileReq};
use crate::schema::{flag_sql, label_sql};
use crate::sidecar_sync::{self, CheckTarget, HashVerdict, ImportSidecar, SidecarTask};
use crate::thumbs::{
    self, ImageThumbInfo, RenderedThumb, THUMB_EDGE, ThumbCache, ThumbError, ThumbKind,
    ThumbResult, ThumbScope, Validity,
};
use crate::volumes::{VolumeInfo, VolumeKind, VolumeStatus, dedupe_identities, resolve_path};
use crate::watch::{WatchMsg, WatchRoot};
use crate::xmp::{LabelLang, XMP_DEBOUNCE_MS, XmpOutcome, XmpRead, XmpTarget, XmpTask};
use crate::{CORRUPT_TEXT, DISK_FULL_TEXT, MISSING_IMAGE_TEXT, NOT_OPEN_TEXT, OpenError};

/// IDs je Statement.
const CHUNK: usize = 500;

/// Auftraege an den Schreib-Thread.
pub(crate) enum CatalogCmd {
    SetMeta {
        ids: Vec<ImageId>,
        patch: ImageMetaPatch,
        req: u64,
    },
    UpsertEdit {
        id: ImageId,
        state: Box<ImageEditState>,
        at_ms: i64,
        expected: Option<i64>,
        req: u64,
    },
    CreatePreset {
        name: String,
        body: Box<PresetBody>,
        origin: PresetOrigin,
        req: u64,
    },
    ReplacePresetBody {
        id: PresetId,
        body: Box<PresetBody>,
        req: u64,
    },
    DeletePreset {
        id: PresetId,
        req: u64,
    },
    /// N9: Preset aus dem Marketplace anlegen (M7.4).
    AddMarketplacePreset {
        dl: Box<MarketplacePreset>,
        req: u64,
    },
    /// N9: Server-ID eines eigenen Presets setzen/loeschen.
    SetPresetRemote {
        id: PresetId,
        remote: Option<OwnRemote>,
        req: u64,
    },
    LoadEdit {
        id: ImageId,
        req: u64,
    },
    /// N11: Schaerfe-Urteil speichern (`sharp_at` = jetzt).
    SetSharpness {
        id: ImageId,
        rec: SharpnessRecord,
    },
    RemoveImages {
        ids: Vec<ImageId>,
        req: u64,
    },
    RestoreBackup(PathBuf),
    Recreate,
    /// Von `lumen-volumes`: aktuelle Liste aller Einhaengepunkte (nur bei
    /// Aenderung).
    Volumes(Vec<VolumeInfo>),
    /// Testhaken fuer `Writer::volume_for_path` (Import ab Task 8).
    VolumeForPath {
        path: PathBuf,
        reply: SyncSender<Result<Option<(VolumeId, String)>, String>>,
    },
    /// Import beginnen (Task 8): Volume aufloesen, Wurzel bzw.
    /// Neu-Einlesen, Zeile in `imports`; setzt den Teilbaum des Jobs.
    BeginImport {
        root: PathBuf,
        job: JobId,
        reply: SyncSender<Result<ImportStart, BeginError>>,
    },
    /// Unterordner aus Phase 1.
    EnsureFolder {
        volume: VolumeId,
        rel: String,
        parent: FolderId,
        cancel: Arc<AtomicBool>,
        reply: SyncSender<Result<FolderId, String>>,
    },
    /// Buendel aus Phase 1 (`upsert_from_importer`).
    ImportRows {
        import: ImportId,
        rows: Vec<NewRow>,
        cancel: Arc<AtomicBool>,
        reply: SyncSender<Result<RowsOut, String>>,
    },
    /// Ende von Phase 1: „fehlt“ im Teilbaum nachziehen.
    FinishWalk {
        volume: VolumeId,
        root_rel: String,
        seen: Vec<ImageId>,
        unwalked: Vec<String>,
        cancel: Arc<AtomicBool>,
        reply: SyncSender<()>,
    },
    /// `pending`-Bilder fuer Phase 2 (Teilbaum oder alle eingehaengten).
    PendingMeta {
        scope: Option<(VolumeId, String)>,
        reply: SyncSender<Vec<MetaItem>>,
    },
    /// Ergebnisse aus Phase 2 (ein Buendel).
    StoreMeta(Vec<MetaOutcome>),
    /// Import fertig: Zaehler, `finished_at`.
    FinishImport {
        import: ImportId,
        summary: JobSummary,
        reply: SyncSender<()>,
    },
    /// Pfad eines Ordners und ob sein Volume eingehaengt ist.
    FolderPath {
        id: FolderId,
        reply: SyncSender<Option<(PathBuf, bool)>>,
    },
    /// Ordner samt Teilbaum aus dem Katalog nehmen; bricht ueberlappende
    /// Jobs vorher ab.
    RemoveFolder {
        id: FolderId,
        req: u64,
    },
    /// Hash-Job: naechste wartende Bilder nach `after`.
    PendingHashes {
        after: ImageId,
        limit: usize,
        reply: SyncSender<(Vec<HashItem>, u64)>,
    },
    StoreHashes {
        results: Vec<(HashItem, HashOutcome)>,
        reply: SyncSender<()>,
    },
    /// Fingerabdruck aus dem Editor.
    TakeFingerprint {
        id: ImageId,
        size: u64,
        mtime_ns: i64,
        sha: [u8; 32],
    },
    /// Begleitdatei erfolgreich geschrieben (App, `lumen-io`), Stand mit
    /// Revision `revision` (Ruling 10).
    SidecarWritten {
        id: ImageId,
        version: EditVersion,
        sig: DiskState,
        saved_at: String,
    },
    /// N7 Task 11: Batch-Apply.
    ApplyBatch {
        ids: Vec<ImageId>,
        preset: PresetId,
        groups: GroupSet,
        req: u64,
    },
    BatchUndoStatus {
        req: u64,
    },
    SidecarDeleteDone {
        id: ImageId,
        sha256: [u8; 32],
    },
    UndoBatch {
        req: u64,
    },
    /// Begleitdatei konnte nicht geschrieben werden.
    SidecarFailed(ImageId),
    /// Abgleich (Task 9: Neuversuch der `pending_writes`).
    Reconcile(ReconcileReason),
    /// `lumen-sidecar`: Ziele eines Abgleichs.
    SidecarTargets {
        ids: Vec<ImageId>,
        reply: SyncSender<Vec<CheckTarget>>,
    },
    /// `lumen-sidecar`: Ergebnisse eines Abgleichs.
    ApplySidecars(Vec<(ImageId, ImportSidecar)>),
    /// `lumen-sidecar`: Waise gelesen; zuordnen oder bis zum passenden Hash
    /// merken.
    MatchOrphan {
        size: u64,
        path: PathBuf,
        read: Box<ImportSidecar>,
    },
    /// `lumen-sidecar`: Urteil nach dem Hash.
    ApplyVerdict {
        id: ImageId,
        sig_sha: [u8; 32],
        verdict: HashVerdict,
    },
    /// Eingebettete Vorschaubilder aus Pool-Auftraegen (1600er bei Bedarf,
    /// Neu-Erzeugen).
    StoreThumbs(Vec<ThumbResult>),
    /// Vom Editor bzw. Hintergrund-Renderer erzeugtes Vorschaubild.
    StoreRendered {
        id: ImageId,
        thumb: Box<RenderedThumb>,
    },
    /// 1600er gewuenscht (Kachel × dpr >= 480 bzw. N7-Lupe).
    Want1600(ImageId),
    /// Ziele von `rebuild_thumbs`: Bilder ohne Bearbeitung (die mit
    /// Bearbeitung beauftragt der Writer als `Developed`).
    ThumbTargets {
        scope: ThumbScope,
        reply: SyncSender<Vec<MetaItem>>,
    },
    /// 1600er auf hoechstens so viele Bytes raeumen (Grenze gilt danach
    /// auch nach jedem neuen 1600er).
    Evict1600(u64),
    /// Kamera-Import, Scan: je Datei (Name, Groesse) ein Katalog-Treffer?
    /// Dazu, ob das Ziel-Volume Namen faltet (A58).
    CardPresence {
        target: PathBuf,
        files: Vec<(String, u64)>,
        reply: SyncSender<(Vec<bool>, bool)>,
    },
    /// Kamera-Import beginnen: Wurzel `root` (Volume ueber
    /// `volume_for_path`), `imports.kind = 'card'`.
    BeginCardImport {
        root: PathBuf,
        label: String,
        job: JobId,
        reply: SyncSender<Result<CardStart, BeginError>>,
    },
    /// Ordner `rel` unter der Import-Wurzel `top` (samt Kette) anlegen.
    CardFolder {
        volume: VolumeId,
        top: String,
        top_id: FolderId,
        rel: String,
        reply: SyncSender<Result<FolderId, String>>,
    },
    /// Duplikat-Kandidaten aus dem Katalog.
    CardCandidates {
        name: String,
        size: u64,
        reply: SyncSender<Vec<Candidate>>,
    },
    /// Dateinamen aller Katalogzeilen eines Ordners (auch „fehlt“).
    CardDirNames {
        volume: VolumeId,
        rel: String,
        reply: SyncSender<Vec<String>>,
    },
    /// Zeile einer fertigen Kopie (A44).
    CardRow {
        import: ImportId,
        row: NewRow,
        source_name: String,
        captured_at: Option<i64>,
        sha: [u8; 32],
        reply: SyncSender<Result<(ImageId, bool), String>>,
    },
    /// `lumen-reconcile`: bekannter Stand des Ordners an diesem Pfad (bzw.
    /// des naechsten bekannten Vorfahren unter einer Wurzel).
    DirKnown {
        path: PathBuf,
        reply: SyncSender<Option<DirInfo>>,
    },
    /// `lumen-reconcile`: Aenderungen eines Ordners; Antwort = Pfade neu
    /// angelegter Unterordner.
    ReconcileApply {
        apply: Box<Apply>,
        reply: SyncSender<Vec<PathBuf>>,
    },
    /// `lumen-reconcile`: neue Dateien als Watcher-Zeilen; Antwort = Zahl
    /// neuer Zeilen.
    ReconcileInsert {
        rows: Vec<NewRow>,
        reply: SyncSender<u64>,
    },
    /// `lumen-reconcile`: fehlende Bilder mit bekanntem Hash dieser Groessen.
    MissingWithHash {
        sizes: Vec<u64>,
        reply: SyncSender<Vec<(ImageId, u64, [u8; 32])>>,
    },
    /// `lumen-reconcile`: fehlendes Bild auf neuen Pfad umhaengen.
    Relink {
        id: ImageId,
        folder: FolderId,
        name: String,
        size: u64,
        mtime_ns: i64,
        reply: SyncSender<bool>,
    },
    /// `lumen-watch`: Umbenennen/Verschieben mit altem und neuem Pfad.
    RenamePath {
        from: PathBuf,
        to: PathBuf,
        reply: SyncSender<bool>,
    },
    /// `lumen-watch`: Bild zu einem Foto-Pfad.
    ImageByPath {
        path: PathBuf,
        reply: SyncSender<Option<ImageId>>,
    },
    /// Testhaken fuer `insert_from_watcher` (Watcher ab Task 18).
    InsertFromWatcher {
        path: PathBuf,
        reply: SyncSender<Option<ImageId>>,
    },
    /// XMP schreiben an/aus (`import.xmp_write`, A74).
    SetXmpWrite(bool),
    /// Sprache neuer XMP-Labels (`import.xmp_label_names`, A62).
    SetXmpLabelLang(LabelLang),
    /// Ergebnis eines XMP-Schreibauftrags aus dem Pool.
    XmpDone {
        id: ImageId,
        created_at: i64,
        outcome: XmpOutcome,
    },
    /// Ziele eines XMP-Abgleichs (fuer `lumen-sidecar`).
    XmpTargets {
        ids: Vec<ImageId>,
        reply: SyncSender<Vec<XmpTarget>>,
    },
    /// Gelesene fremde XMP-Dateien anwenden (`xmp::apply_sync`).
    ApplyXmp(Vec<(ImageId, XmpRead)>),
    /// Antwortet, sobald alles davor abgearbeitet ist.
    Barrier(SyncSender<()>),
    /// Testhaken: der naechste Schreibvorgang scheitert mit diesem Code.
    InjectFault(ErrorCode),
    /// Testhaken: Schreibtransaktion mit `rows` Zeilen offen halten, bis
    /// `release` getrennt wird; danach zurueckrollen.
    Hold {
        rows: usize,
        ready: SyncSender<()>,
        release: Receiver<()>,
    },
    Shutdown,
}

/// Fehler eines Schreibvorgangs.
enum WriteError {
    Sqlite(rusqlite::Error),
    /// Fertiger Text fuer die App.
    Text(String),
}

impl From<rusqlite::Error> for WriteError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

/// `SQLITE_CORRUPT` oder `SQLITE_NOTADB`.
pub(crate) fn is_corrupt(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn fault_error(code: ErrorCode) -> rusqlite::Error {
    let raw = match code {
        ErrorCode::DiskFull => rusqlite::ffi::SQLITE_FULL,
        ErrorCode::DatabaseCorrupt => rusqlite::ffi::SQLITE_CORRUPT,
        _ => rusqlite::ffi::SQLITE_ERROR,
    };
    rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(raw), None)
}

pub(crate) struct Writer {
    paths: CatalogPaths,
    /// `MustExist`: fehlender Katalog wird nicht angelegt (N11).
    mode: OpenMode,
    sink: Sink,
    reader: Sender<ReaderCmd>,
    corrupt: Arc<AtomicBool>,
    lock: Option<CatalogLock>,
    conn: Option<Connection>,
    /// Letzter Oeffnungsfehler (fuer Texte und `restore_backup`).
    failed: Option<OpenError>,
    fault: Option<ErrorCode>,
    /// Letzte Liste von `lumen-volumes` (`None` = noch keine Abfrage).
    scanned: Option<Vec<VolumeInfo>>,
    /// Zuletzt gemeldeter Volume-Zustand (`None` = seit dem Oeffnen keiner).
    status: Option<Vec<VolumeStatus>>,
    /// Alte Temp-Dateien des Kamera-Imports schon geloescht (einmal je
    /// Oeffnen).
    tmp_cleaned: bool,
    jobs: Arc<Jobs>,
    /// Vorschaubild-Cache (offen, solange der Katalog offen ist).
    thumbs: Option<ThumbCache>,
    /// `catalog_uuid` des offenen Katalogs (Neuanlage des Caches).
    catalog_uuid: String,
    /// Grenze der 1600er aus `evict_1600`.
    max_1600: Option<u64>,
    /// Letzter Fokus-Abgleich der Baeume (ms UTC, A29).
    last_focus: Option<i64>,
    /// `import.xmp_write` (Standard an, O1 = b; gespiegelt in `Jobs`).
    xmp_write: bool,
    /// Sprache neuer XMP-Labels.
    xmp_lang: LabelLang,
    /// Bilder mit XMP-Auftrag im Pool.
    xmp_in_flight: HashSet<ImageId>,
    /// XMP-Auftraege neu ansehen (nach Meta-Aenderung, Volume-Wechsel,
    /// Ergebnis, Einstellung).
    xmp_dirty: bool,
    /// Naechster faelliger XMP-Auftrag (ms UTC).
    xmp_next_due: Option<i64>,
}

impl Writer {
    pub(crate) fn new(
        paths: CatalogPaths,
        mode: OpenMode,
        sink: Sink,
        reader: Sender<ReaderCmd>,
        corrupt: Arc<AtomicBool>,
        jobs: Arc<Jobs>,
    ) -> Self {
        Self {
            paths,
            mode,
            sink,
            reader,
            corrupt,
            lock: None,
            conn: None,
            failed: None,
            fault: None,
            scanned: None,
            status: None,
            tmp_cleaned: false,
            jobs,
            thumbs: None,
            catalog_uuid: String::new(),
            max_1600: None,
            last_focus: None,
            xmp_write: true,
            xmp_lang: LabelLang::De,
            xmp_in_flight: HashSet::new(),
            xmp_dirty: false,
            xmp_next_due: None,
        }
    }

    pub(crate) fn run(mut self, rx: Receiver<CatalogCmd>) {
        self.open();
        loop {
            // Faellig ist faellig, auch wenn der Kanal nie leer wird (grosser
            // Import): sonst verhungern XMP-Auftraege (CATB-7).
            if self.xmp_next_due.is_some_and(|d| d <= now_ms()) {
                self.xmp_dirty = true;
            }
            if self.xmp_dirty {
                self.dispatch_xmp();
            }
            // Ohne faelligen XMP-Auftrag blockierend warten, sonst bis zur
            // Faelligkeit (Entprellung 2 s, Task 19).
            let cmd = match self.xmp_next_due {
                None => match rx.recv() {
                    Ok(c) => c,
                    Err(_) => break,
                },
                Some(due) => {
                    let wait = u64::try_from((due - now_ms()).clamp(0, 60_000)).unwrap_or(0);
                    match rx.recv_timeout(Duration::from_millis(wait)) {
                        Ok(c) => c,
                        Err(RecvTimeoutError::Timeout) => {
                            self.xmp_dirty = true;
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            };
            if !self.handle(cmd) {
                break;
            }
        }
        self.shutdown();
    }

    /// Sperre holen (falls noch nicht), `open_db`, Ergebnis melden.
    fn open(&mut self) {
        // N11: ohne Katalogdatei nichts anlegen (keine Sperre, kein Ordner).
        // `reset_file` (Wiederherstellen/Neu anlegen) braucht eine Sperre und
        // laeuft deshalb nie in diesem Zweig.
        if self.lock.is_none()
            && self.mode == OpenMode::MustExist
            && !self.paths.catalog().is_file()
        {
            return self.open_failed(OpenError::Missing {
                dir: self.paths.data_dir.clone(),
            });
        }
        // Ebenso fuer den Cache: fehlt der Ordner darueber (Cache aus
        // `[storage] dir` auf einer nicht eingehaengten Platte, Daten aus der
        // Umgebung), entstuende `thumbs.sqlite` sonst auf dem leeren
        // Einhaengepunkt (Final-Review storage-3).
        if self.lock.is_none()
            && self.mode == OpenMode::MustExist
            && let Some(oben) = self.paths.cache_dir.parent()
            && !oben.as_os_str().is_empty()
            && !oben.is_dir()
        {
            return self.open_failed(OpenError::Missing {
                dir: oben.to_path_buf(),
            });
        }
        if self.lock.is_none() {
            match CatalogLock::acquire(&self.paths.lock()) {
                Ok(l) => self.lock = Some(l),
                Err(e) => return self.open_failed(e),
            }
        }
        match db::open_db(&self.paths, now_ms()) {
            Ok((conn, info)) => {
                // Default-Presets nachtragen (N7, Spec C3): nach der
                // Migration, vor `Opened` und vor dem Lese-Thread, also vor
                // der ersten Preset-Abfrage. Scheitert es, bleibt der Katalog
                // offen; der naechste Start versucht es erneut.
                if let Err(e) = seed_presets(&conn) {
                    self.sink.send(CatalogEvent::Error(format!(
                        "Standard-Presets nicht angelegt: {e}"
                    )));
                }
                self.catalog_uuid.clone_from(&info.catalog_uuid);
                self.thumbs = Some(ThumbCache::open(
                    &self.paths.thumbs_db(),
                    &self.catalog_uuid,
                ));
                self.conn = Some(conn);
                self.failed = None;
                self.corrupt.store(false, Ordering::SeqCst);
                self.sink.send(CatalogEvent::Opened(info));
                let _ = self.reader.send(ReaderCmd::Open(self.paths.clone()));
                self.status = None;
                if self.scanned.is_some() {
                    self.apply_volumes();
                } else {
                    let _ = self.reader.send(ReaderCmd::Folders);
                }
                let _ = self.reader.send(ReaderCmd::Counts);
            }
            Err(e) => self.open_failed(e),
        }
    }

    fn open_failed(&mut self, e: OpenError) {
        self.failed = Some(e.clone());
        let _ = self.reader.send(ReaderCmd::Failed(e.to_string()));
        self.sink.send(CatalogEvent::OpenFailed(e));
    }

    /// Lese-Verbindung schliessen und auf die Quittung warten (Windows kann
    /// offene Dateien nicht umbenennen).
    fn close_reader(&self) {
        let (ack, done) = sync_channel(1);
        if self.reader.send(ReaderCmd::Close(ack)).is_ok() {
            let _ = done.recv();
        }
    }

    /// `false` = Thread beenden.
    fn handle(&mut self, cmd: CatalogCmd) -> bool {
        match cmd {
            CatalogCmd::Shutdown => return false,
            CatalogCmd::SetMeta { ids, patch, req } => {
                let ids = dedupe(ids);
                let xmp = self.xmp_write;
                match self.write(|c, f| {
                    let changed = set_meta(c, f, &ids, &patch)?;
                    if changed && xmp {
                        // Entprellt 2 s nach der letzten Aenderung (Task 19);
                        // nie auf Karten (A47, in `mark_xmp`).
                        pending::mark_xmp(c, &ids, now_ms())?;
                    }
                    Ok(changed)
                }) {
                    Ok(changed) => {
                        if changed && xmp {
                            self.xmp_dirty = true;
                        }
                        self.sink.send(CatalogEvent::MetaDone {
                            req,
                            result: Ok(()),
                        });
                        if changed {
                            self.jobs.hooks.meta_changed(&ids);
                            self.sink.send(CatalogEvent::ImagesChanged(ids));
                        }
                    }
                    Err(msg) => self.sink.send(CatalogEvent::MetaDone {
                        req,
                        result: Err(msg),
                    }),
                }
            }
            CatalogCmd::UpsertEdit {
                id,
                state,
                at_ms,
                expected,
                req,
            } => {
                let hash = edit_hash(&state);
                // Volume offline: die App kann die Begleitdatei nicht
                // schreiben, der Neuversuch kommt beim Einhaengen.
                let offline = self
                    .conn
                    .as_ref()
                    .and_then(|c| pending::image_volume(c, id).ok().flatten())
                    .is_some_and(|v| !self.volume_online(v));
                match self.write(|c, f| {
                    let tx = c.unchecked_transaction()?;
                    check_fault(f)?;
                    let r = edits::upsert(&tx, id, &state, at_ms, expected)?;
                    if r.is_ok() {
                        if offline {
                            pending::mark(&tx, id, now_ms())?;
                        }
                        tx.commit()?;
                    }
                    Ok(r)
                }) {
                    Ok(Ok(revision)) => {
                        self.sink.send(CatalogEvent::EditStored {
                            req,
                            id,
                            revision,
                            edit_hash: hash,
                        });
                        self.sink.send(CatalogEvent::ImagesChanged(vec![id]));
                    }
                    Ok(Err(EditConflict { current_revision })) => {
                        self.sink.send(CatalogEvent::EditConflict {
                            req,
                            id,
                            current_revision,
                        });
                    }
                    Err(msg) => {
                        self.sink.send(CatalogEvent::Error(msg.clone()));
                        self.sink.send(CatalogEvent::EditFailed { req, id, msg });
                    }
                }
            }
            CatalogCmd::CreatePreset {
                name,
                body,
                origin,
                req,
            } => {
                let r = self.preset_write(|c| {
                    let id = presets::create(c, &name, &body, origin, now_ms())?;
                    Ok(id)
                });
                self.preset_answer(req, r, |preset| CatalogEvent::PresetCreated { req, preset });
            }
            CatalogCmd::ReplacePresetBody { id, body, req } => {
                let r = self.preset_write(|c| {
                    presets::replace_body(c, id, &body, now_ms())?;
                    Ok(id)
                });
                self.preset_answer(req, r, |preset| CatalogEvent::PresetChanged { req, preset });
            }
            CatalogCmd::DeletePreset { id, req } => {
                match self.preset_write(|c| presets::delete(c, id, now_ms())) {
                    Ok(()) => self.sink.send(CatalogEvent::PresetDeleted { req, id }),
                    Err(err) => self.sink.send(CatalogEvent::PresetFailed { req, err }),
                }
            }
            CatalogCmd::AddMarketplacePreset { dl, req } => {
                // Eine BEGIN-IMMEDIATE-Transaktion je Anlage (M7.4):
                // Dublettenpruefung und Einfuegen ohne Luecke.
                let result = self
                    .preset_write_with(TransactionBehavior::Immediate, |c| {
                        presets::add_marketplace(c, &dl, now_ms())
                    })
                    .map_err(|e| e.text().to_owned());
                self.sink
                    .send(CatalogEvent::MarketplacePresetAdded { req, result });
            }
            CatalogCmd::SetPresetRemote { id, remote, req } => {
                let r = self.preset_write(|c| {
                    presets::set_remote(c, id, remote.as_ref())?;
                    Ok(id)
                });
                self.preset_answer(req, r, |preset| CatalogEvent::PresetChanged { req, preset });
            }
            CatalogCmd::LoadEdit { id, req } => self.load_edit(id, req),
            CatalogCmd::SetSharpness { id, rec } => match self.write(|c, f| {
                check_fault(f)?;
                set_sharpness(c, id, &rec, now_ms())
            }) {
                Ok(true) => self.sink.send(CatalogEvent::ImagesChanged(vec![id])),
                // Bild inzwischen entfernt: nichts geaendert.
                Ok(false) => {}
                Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
            },
            CatalogCmd::RemoveImages { ids, req } => {
                let ids = dedupe(ids);
                match self.write(|c, f| remove_images(c, f, &ids)) {
                    Ok(removed) => {
                        self.sink.send(CatalogEvent::MetaDone {
                            req,
                            result: Ok(()),
                        });
                        if !removed.is_empty() {
                            self.thumb_op(|c| c.remove(&removed));
                            self.sink.send(CatalogEvent::ImagesRemoved(removed));
                            let _ = self.reader.send(ReaderCmd::Folders);
                            let _ = self.reader.send(ReaderCmd::Counts);
                        }
                    }
                    Err(msg) => self.sink.send(CatalogEvent::MetaDone {
                        req,
                        result: Err(msg),
                    }),
                }
            }
            CatalogCmd::RestoreBackup(backup) => {
                if self.jobs.restore_fail_final.swap(false, Ordering::SeqCst) {
                    self.reset_file(|paths, now| {
                        db::__restore_backup_fail_final_no_rollback(paths, &backup, now)
                    });
                } else {
                    self.reset_file(|paths, now| db::restore_backup(paths, &backup, now));
                }
            }
            CatalogCmd::Recreate => self.reset_file(db::quarantine_and_recreate),
            CatalogCmd::Volumes(vols) => {
                self.scanned = Some(vols);
                self.apply_volumes();
            }
            CatalogCmd::VolumeForPath { path, reply } => {
                let _ = reply.send(self.volume_for_path(&path));
            }
            CatalogCmd::BeginImport { root, job, reply } => {
                let _ = reply.send(self.begin_import(&root, job));
            }
            CatalogCmd::CardPresence {
                target,
                files,
                reply,
            } => {
                let ci = self
                    .scanned
                    .as_deref()
                    .and_then(|v| resolve_path(&target, v))
                    .map_or(cfg!(windows), |(info, _)| info.case_insensitive);
                let found = match &self.conn {
                    Some(c) => card_import::presence(c, &files).unwrap_or_default(),
                    None => Vec::new(),
                };
                let _ = reply.send((found, ci));
            }
            CatalogCmd::BeginCardImport {
                root,
                label,
                job,
                reply,
            } => {
                let _ = reply.send(self.begin_card_import(&root, &label, job));
            }
            CatalogCmd::CardFolder {
                volume,
                top,
                top_id,
                rel,
                reply,
            } => {
                let r = self.write(|c, f| {
                    check_fault(f)?;
                    Ok(import::link_chain(c, volume, &top, top_id, &rel)?)
                });
                if r.is_ok() {
                    let _ = self.reader.send(ReaderCmd::Folders);
                }
                let _ = reply.send(r);
            }
            CatalogCmd::CardCandidates { name, size, reply } => {
                let online: HashSet<VolumeId> = self
                    .status
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .filter(|s| s.online)
                    .map(|s| s.id)
                    .collect();
                let out = match &self.conn {
                    Some(c) => card_import::candidates(c, &name, size, &|v| online.contains(&v))
                        .unwrap_or_default(),
                    None => Vec::new(),
                };
                let _ = reply.send(out);
            }
            CatalogCmd::CardDirNames { volume, rel, reply } => {
                let out = match &self.conn {
                    Some(c) => card_import::dir_names(c, volume, &rel).unwrap_or_default(),
                    None => Vec::new(),
                };
                let _ = reply.send(out);
            }
            CatalogCmd::CardRow {
                import,
                row,
                source_name,
                captured_at,
                sha,
                reply,
            } => {
                let r = self.write(|c, f| {
                    check_fault(f)?;
                    Ok(card_import::card_row(
                        c,
                        import,
                        &row,
                        &source_name,
                        captured_at,
                        &sha,
                        now_ms(),
                    )?)
                });
                if let Ok((id, added)) = &r {
                    if *added {
                        self.sink.send(CatalogEvent::ImagesAdded);
                        let _ = self.reader.send(ReaderCmd::Counts);
                    } else {
                        self.sink.send(CatalogEvent::ImagesChanged(vec![*id]));
                    }
                }
                let _ = reply.send(r);
            }
            CatalogCmd::EnsureFolder {
                volume,
                rel,
                parent,
                cancel,
                reply,
            } => {
                let r = if cancel.load(Ordering::SeqCst) {
                    Err(String::new())
                } else {
                    self.write(|c, f| {
                        check_fault(f)?;
                        Ok(import::ensure_folder(c, volume, &rel, Some(parent))?)
                    })
                };
                let _ = reply.send(r);
            }
            CatalogCmd::ImportRows {
                import,
                rows,
                cancel,
                reply,
            } => {
                let _ = reply.send(self.import_rows(import, &rows, &cancel));
            }
            CatalogCmd::FinishWalk {
                volume,
                root_rel,
                seen,
                unwalked,
                cancel,
                reply,
            } => {
                if !cancel.load(Ordering::SeqCst) && self.volume_online(volume) {
                    match self.write(|c, f| {
                        check_fault(f)?;
                        Ok(import::finish_walk(c, volume, &root_rel, &seen, &unwalked)?)
                    }) {
                        Ok(changed) if !changed.is_empty() => {
                            self.sink.send(CatalogEvent::ImagesChanged(changed));
                            let _ = self.reader.send(ReaderCmd::Counts);
                        }
                        Ok(_) => {}
                        Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
                    }
                }
                let _ = reply.send(());
            }
            CatalogCmd::PendingMeta { scope, reply } => {
                let items = match &self.conn {
                    Some(conn) if !self.corrupt.load(Ordering::SeqCst) => {
                        let online = |v: VolumeId| self.volume_online(v);
                        import::pending_meta(conn, scope.as_ref(), &online).unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                let _ = reply.send(items);
            }
            CatalogCmd::StoreMeta(outcomes) => {
                match self.write(|c, f| {
                    check_fault(f)?;
                    let mut locked = Vec::new();
                    let changed = import::store_meta(c, &outcomes, now_ms(), &mut locked)?;
                    Ok((changed, locked))
                }) {
                    Ok((changed, locked)) => {
                        if !changed.is_empty() {
                            self.sink.send(CatalogEvent::ImagesChanged(changed));
                        }
                        self.send_locked_deletes(locked);
                        let thumbs = outcomes
                            .into_iter()
                            .filter_map(|o| match o {
                                MetaOutcome::Done(m) => m.thumb,
                                _ => None,
                            })
                            .collect();
                        self.store_thumbs(thumbs);
                    }
                    Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
                }
            }
            CatalogCmd::FinishImport {
                import,
                summary,
                reply,
            } => {
                if let Err(msg) = self.write(|c, f| {
                    check_fault(f)?;
                    Ok(import::finish_import(c, import, &summary, now_ms())?)
                }) {
                    self.sink.send(CatalogEvent::Error(msg));
                }
                let _ = self.reader.send(ReaderCmd::Folders);
                let _ = self.reader.send(ReaderCmd::Counts);
                let _ = reply.send(());
            }
            CatalogCmd::FolderPath { id, reply } => {
                let r = self
                    .conn
                    .as_ref()
                    .and_then(|c| import::folder_path(c, id).ok().flatten())
                    .map(|(p, v)| (p, self.volume_online(v)));
                let _ = reply.send(r);
            }
            CatalogCmd::RemoveFolder { id, req } => self.remove_folder(id, req),
            CatalogCmd::PendingHashes {
                after,
                limit,
                reply,
            } => {
                let fixed: Vec<VolumeId> = self
                    .status
                    .iter()
                    .flatten()
                    .filter(|s| s.online && s.kind.auto_hash())
                    .map(|s| s.id)
                    .collect();
                let r = match &self.conn {
                    Some(conn) if !self.corrupt.load(Ordering::SeqCst) => {
                        hash_job::pending_hashes(conn, &fixed, after, limit).unwrap_or_default()
                    }
                    _ => (Vec::new(), 0),
                };
                let _ = reply.send(r);
            }
            CatalogCmd::StoreHashes { results, reply } => {
                match self.write(|c, f| {
                    check_fault(f)?;
                    Ok(hash_job::store_hashes(c, &results)?)
                }) {
                    Ok(changed) => {
                        for (item, r) in &results {
                            if let hash_job::HashOutcome::Done(sha) = r
                                && changed.contains(&item.id)
                            {
                                self.after_hash(item.id, &item.path, *sha);
                            }
                        }
                    }
                    Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
                }
                let _ = reply.send(());
            }
            CatalogCmd::TakeFingerprint {
                id,
                size,
                mtime_ns,
                sha,
            } => {
                match self.write(|c, f| {
                    check_fault(f)?;
                    Ok(hash_job::take_fingerprint(c, id, size, mtime_ns, &sha)?)
                }) {
                    Ok(true) => {
                        let path = self
                            .conn
                            .as_ref()
                            .and_then(|c| pending::image_path(c, id).ok().flatten());
                        if let Some(p) = path {
                            self.after_hash(id, &p, sha);
                        }
                    }
                    Ok(false) => {}
                    Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
                }
            }
            CatalogCmd::SidecarWritten {
                id,
                version,
                sig,
                saved_at,
            } => self.sidecar_written(id, version, &sig, &saved_at),
            CatalogCmd::ApplyBatch {
                ids,
                preset,
                groups,
                req,
            } => self.apply_batch(&ids, preset, &groups, req),
            CatalogCmd::BatchUndoStatus { req } => self.batch_undo_status(req),
            CatalogCmd::SidecarDeleteDone { id, sha256 } => {
                if let Err(msg) = self.write(|c, f| {
                    check_fault(f)?;
                    Ok(pending::delete_done(c, id, &sha256)?)
                }) {
                    self.sink.send(CatalogEvent::Error(msg));
                }
            }
            CatalogCmd::UndoBatch { req } => self.undo_batch(req),
            CatalogCmd::SidecarFailed(id) => {
                if let Err(msg) = self.write(|c, f| {
                    check_fault(f)?;
                    Ok(pending::failed(c, id, now_ms())?)
                }) {
                    self.sink.send(CatalogEvent::Error(msg));
                }
            }
            CatalogCmd::Reconcile(reason) => {
                // Start-Neuversuch gehoert dem Katalog selbst (erste
                // Volume-Meldung nach dem Oeffnen, `apply_volumes`): `Start`
                // von der App waere doppelt und tut nichts.
                let scope = match reason {
                    ReconcileReason::Start => None,
                    ReconcileReason::Focus => Some(Scope::All),
                    ReconcileReason::VolumeOnline(v) => Some(Scope::Volumes(vec![v])),
                    ReconcileReason::Rescan(folder) => self
                        .conn
                        .as_ref()
                        .and_then(|c| import::folder_place(c, folder).ok().flatten())
                        .map(|(v, rel)| Scope::Subtree(v, rel)),
                };
                if let Some(scope) = scope {
                    self.retry_pending(&scope);
                    self.xmp_dirty = true;
                }
                self.reconcile_trees(reason);
            }
            CatalogCmd::DirKnown { path, reply } => {
                let _ = reply.send(self.dir_known(&path));
            }
            CatalogCmd::ReconcileApply { apply, reply } => {
                let _ = reply.send(self.reconcile_apply(&apply));
            }
            CatalogCmd::ReconcileInsert { rows, reply } => {
                let _ = reply.send(self.reconcile_insert(&rows));
            }
            CatalogCmd::MissingWithHash { sizes, reply } => {
                let found = match &self.conn {
                    Some(c) if !self.corrupt.load(Ordering::SeqCst) => {
                        reconcile::missing_with_hash(c, &sizes).unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                let _ = reply.send(found);
            }
            CatalogCmd::Relink {
                id,
                folder,
                name,
                size,
                mtime_ns,
                reply,
            } => {
                let ok = match self.write(|c, f| {
                    check_fault(f)?;
                    Ok(reconcile::relink(c, id, folder, &name, size, mtime_ns)?)
                }) {
                    Ok(ok) => ok,
                    Err(msg) => {
                        self.sink.send(CatalogEvent::Error(msg));
                        false
                    }
                };
                if ok {
                    self.sink.send(CatalogEvent::ImagesChanged(vec![id]));
                    let _ = self.reader.send(ReaderCmd::Folders);
                    let _ = self.reader.send(ReaderCmd::Counts);
                }
                let _ = reply.send(ok);
            }
            CatalogCmd::RenamePath { from, to, reply } => {
                let _ = reply.send(self.rename_path(&from, &to));
            }
            CatalogCmd::ImageByPath { path, reply } => {
                let id = self.volume_lookup(&path).and_then(|(v, rel, _)| {
                    let name = rel.rsplit('/').next()?.to_owned();
                    reconcile::image_at(self.conn.as_ref()?, v, reconcile::parent_rel(&rel), &name)
                        .ok()
                        .flatten()
                });
                let _ = reply.send(id);
            }
            CatalogCmd::SidecarTargets { ids, reply } => {
                let targets = match &self.conn {
                    Some(conn) if !self.corrupt.load(Ordering::SeqCst) => {
                        let online = |v: VolumeId| self.volume_online(v);
                        sidecar_sync::check_targets(conn, &ids, &online).unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                let _ = reply.send(targets);
            }
            CatalogCmd::ApplySidecars(reads) => {
                let now = now_ms();
                match self.write(|c, f| {
                    check_fault(f)?;
                    let tx = c.unchecked_transaction()?;
                    let mut changed = Vec::new();
                    let mut locked = Vec::new();
                    for (id, read) in &reads {
                        if sidecar_sync::apply(&tx, *id, read, false, now, &mut locked)? {
                            changed.push(*id);
                        }
                    }
                    tx.commit()?;
                    Ok((changed, locked))
                }) {
                    Ok((changed, locked)) => {
                        if !changed.is_empty() {
                            self.want_developed(&changed);
                            self.sink.send(CatalogEvent::ImagesChanged(changed));
                        }
                        self.send_locked_deletes(locked);
                    }
                    Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
                }
            }
            CatalogCmd::MatchOrphan { size, path, read } => self.match_orphan(size, path, &read),
            CatalogCmd::ApplyVerdict {
                id,
                sig_sha,
                verdict,
            } => match self.write(|c, f| {
                check_fault(f)?;
                let tx = c.unchecked_transaction()?;
                let changed = sidecar_sync::apply_verdict(&tx, id, &sig_sha, verdict)?;
                tx.commit()?;
                Ok(changed)
            }) {
                Ok(true) => self.sink.send(CatalogEvent::ImagesChanged(vec![id])),
                Ok(false) => {}
                Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
            },
            CatalogCmd::StoreThumbs(results) => self.store_thumbs(results),
            CatalogCmd::StoreRendered { id, thumb } => self.store_rendered(id, *thumb),
            CatalogCmd::Want1600(id) => self.want_1600(id),
            CatalogCmd::ThumbTargets { scope, reply } => {
                let _ = reply.send(self.thumb_targets(scope));
            }
            CatalogCmd::Evict1600(max) => {
                self.max_1600 = Some(max);
                self.thumb_op(|c| c.evict_1600(max));
            }
            CatalogCmd::InsertFromWatcher { path, reply } => {
                let _ = reply.send(self.insert_from_watcher(&path));
            }
            CatalogCmd::SetXmpWrite(on) => self.set_xmp_write(on),
            CatalogCmd::SetXmpLabelLang(lang) => self.xmp_lang = lang,
            CatalogCmd::XmpDone {
                id,
                created_at,
                outcome,
            } => self.xmp_done(id, created_at, outcome),
            CatalogCmd::XmpTargets { ids, reply } => {
                let targets = match &self.conn {
                    Some(conn) if !self.corrupt.load(Ordering::SeqCst) => {
                        let online = |v: VolumeId| self.volume_is_online(v);
                        pending::xmp_targets(conn, &ids, &online).unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                let _ = reply.send(targets);
            }
            CatalogCmd::ApplyXmp(reads) => {
                match self.write(|c, f| {
                    check_fault(f)?;
                    let tx = c.unchecked_transaction()?;
                    let mut changed = Vec::new();
                    for (id, read) in &reads {
                        if crate::xmp::apply_sync(&tx, *id, read)? {
                            changed.push(*id);
                        }
                    }
                    tx.commit()?;
                    Ok(changed)
                }) {
                    Ok(changed) if !changed.is_empty() => {
                        self.sink.send(CatalogEvent::ImagesChanged(changed));
                    }
                    Ok(_) => {}
                    Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
                }
            }
            CatalogCmd::Barrier(reply) => {
                let _ = reply.send(());
            }
            CatalogCmd::InjectFault(code) => self.fault = Some(code),
            CatalogCmd::Hold {
                rows,
                ready,
                release,
            } => self.hold(rows, &ready, &release),
        }
        true
    }

    /// Schreibvorgang mit Fehlerabbildung. `f` bekommt die Verbindung und
    /// einen einmaligen Testfehler.
    fn write<T>(
        &mut self,
        op: impl FnOnce(&Connection, Option<ErrorCode>) -> Result<T, WriteError>,
    ) -> Result<T, String> {
        if self.corrupt.load(Ordering::SeqCst) {
            return Err(CORRUPT_TEXT.to_owned());
        }
        let fault = if self.conn.is_some() {
            self.fault.take()
        } else {
            None
        };
        let Some(conn) = &self.conn else {
            return Err(self.not_open_text());
        };
        match op(conn, fault) {
            Ok(t) => Ok(t),
            Err(WriteError::Text(t)) => Err(t),
            Err(WriteError::Sqlite(e)) => Err(self.sqlite_text(&e)),
        }
    }

    /// Preset-Schreibvorgang in einer Transaktion (Commit nur bei Erfolg)
    /// mit Abbildung auf `PresetDbError` (N7 Task 10); nach Laufzeit-
    /// Beschaedigung (`corrupt`) wird nichts mehr versucht.
    fn preset_write<T>(
        &mut self,
        op: impl FnOnce(&Connection) -> Result<T, PresetDbError>,
    ) -> Result<T, PresetDbError> {
        self.preset_write_with(TransactionBehavior::Deferred, op)
    }

    /// Wie `preset_write`, mit waehlbarem Transaktionsbeginn (N9:
    /// `Immediate` fuer die Marketplace-Anlage).
    fn preset_write_with<T>(
        &mut self,
        behavior: TransactionBehavior,
        op: impl FnOnce(&Connection) -> Result<T, PresetDbError>,
    ) -> Result<T, PresetDbError> {
        if self.corrupt.load(Ordering::SeqCst) {
            return Err(PresetDbError::Db(CORRUPT_TEXT.to_owned()));
        }
        let fault = if self.conn.is_some() {
            self.fault.take()
        } else {
            None
        };
        let Some(conn) = &self.conn else {
            return Err(PresetDbError::Db(self.not_open_text()));
        };
        let run = || -> Result<T, PresetDbError> {
            let tx = rusqlite::Transaction::new_unchecked(conn, behavior)?;
            check_fault(fault)?;
            let t = op(&tx)?;
            tx.commit()?;
            Ok(t)
        };
        run()
    }

    /// Antwort mit der geschriebenen Zeile bzw. `PresetFailed`.
    fn preset_answer(
        &mut self,
        req: u64,
        r: Result<PresetId, PresetDbError>,
        ok: impl FnOnce(PresetRow) -> CatalogEvent,
    ) {
        let row = r.and_then(|id| {
            let conn = self
                .conn
                .as_ref()
                .ok_or_else(|| PresetDbError::Db(NOT_OPEN_TEXT.to_owned()))?;
            presets::get(conn, id)?.ok_or(PresetDbError::NotFound)
        });
        match row {
            Ok(preset) => self.sink.send(ok(preset)),
            Err(err) => self.sink.send(CatalogEvent::PresetFailed { req, err }),
        }
    }

    fn not_open_text(&self) -> String {
        match &self.failed {
            Some(OpenError::Corrupt { .. }) => CORRUPT_TEXT.to_owned(),
            _ => NOT_OPEN_TEXT.to_owned(),
        }
    }

    fn sqlite_text(&self, e: &rusqlite::Error) -> String {
        if e.sqlite_error_code() == Some(ErrorCode::DiskFull) {
            return DISK_FULL_TEXT.to_owned();
        }
        if is_corrupt(e) {
            if !self.corrupt.swap(true, Ordering::SeqCst) {
                self.sink.send(CatalogEvent::Corrupt);
            }
            return CORRUPT_TEXT.to_owned();
        }
        e.to_string()
    }

    /// Liest auch bei Laufzeit-Beschaedigung (nur Schreiben ist gesperrt).
    /// Scheitert das Lesen: `Error`, dann `Edit` ohne Stand.
    fn load_edit(&mut self, id: ImageId, req: u64) {
        let result = match &self.conn {
            None => Err(self.not_open_text()),
            Some(conn) => match read_edit(conn, id) {
                Ok(v) => Ok(v),
                Err(WriteError::Text(t)) => Err(t),
                Err(WriteError::Sqlite(e)) => Err(self.sqlite_text(&e)),
            },
        };
        let (state, revision, sidecar) = match result {
            Ok(v) => v,
            Err(msg) => {
                self.sink.send(CatalogEvent::Error(msg));
                (None, 0, None)
            }
        };
        self.sink.send(CatalogEvent::Edit {
            req,
            id,
            state,
            revision,
            sidecar,
        });
    }

    /// Wiederherstellen bzw. neu anlegen: nur nach `OpenFailed(Corrupt)` oder
    /// Laufzeit-`Corrupt`. Verbindungen schliessen (ohne „sauber beendet“),
    /// Datei tauschen, erneut oeffnen.
    fn reset_file(&mut self, op: impl FnOnce(&CatalogPaths, i64) -> Result<(), OpenError>) {
        let allowed = self.corrupt.load(Ordering::SeqCst)
            || matches!(self.failed, Some(OpenError::Corrupt { .. }));
        if !allowed || self.lock.is_none() {
            self.sink.send(CatalogEvent::Error(
                "Wiederherstellen ist nur bei beschädigtem Katalog möglich.".to_owned(),
            ));
            return;
        }
        self.close_reader();
        drop(self.conn.take());
        if let Err(e) = op(&self.paths, now_ms()) {
            // Nicht neu oeffnen: lag die Hauptdatei nicht mehr an ihrem
            // Platz, entstuende still ein leerer Katalog (CATALOGA-5).
            // Die Fehlerseite bleibt mit Sicherung und Neu-Anlegen.
            self.sink.send(CatalogEvent::Error(e.to_string()));
            self.open_failed(OpenError::Corrupt {
                backup: crate::db::latest_backup(&self.paths),
            });
            return;
        }
        self.open();
    }

    /// Ist das Volume laut letzter Meldung eingehaengt? Vor der ersten
    /// Abfrage gilt jedes als eingehaengt. Nur dann darf `missing` gesetzt
    /// werden (Spec „Fehlt“, ab Task 8/18).
    pub(crate) fn volume_online(&self, id: VolumeId) -> bool {
        self.status
            .as_ref()
            .is_none_or(|st| st.iter().any(|s| s.id == id && s.online))
    }

    /// Volume-Zeile und `rel_path` eines kanonischen Pfades: Aufloesung gegen
    /// die letzte Volume-Liste (`resolve_path`), vorhandene Zeile per
    /// Identitaet, sonst neu angelegt. `Ok(None)` = noch keine Abfrage oder
    /// Pfad auf keinem eingehaengten Volume.
    ///
    /// Vertrag (Tasks 8, 17, 18): Zeilen in `volumes` legt nur diese Funktion
    /// an. Nach jedem Anlegen laeuft `apply_volumes`, damit Lese-Thread
    /// (`Online`), `Volumes`-Ereignis und `volume_online` das neue Volume
    /// sofort als eingehaengt kennen; sonst waeren seine Bilder bis zur
    /// naechsten Einhaenge-Aenderung „offline“ und `missing` nie setzbar.
    pub(crate) fn volume_for_path(
        &mut self,
        path: &Path,
    ) -> Result<Option<(VolumeId, String)>, String> {
        let Some((info, rel)) = self
            .scanned
            .as_deref()
            .and_then(|vols| resolve_path(path, vols))
        else {
            return Ok(None);
        };
        let (id, inserted) = self.write(|c, f| {
            check_fault(f)?;
            Ok(ensure_volume_row(c, &info, now_ms())?)
        })?;
        if inserted {
            self.apply_volumes();
        }
        Ok(Some((id, rel)))
    }

    /// Letzte Volume-Liste mit der Tabelle `volumes` abgleichen, Aenderungen
    /// schreiben, bei geaendertem Zustand `Volumes` melden und dem Lese-Thread
    /// die eingehaengten Volumes (+ neuen Ordnerbaum) geben. Schreibt nicht
    /// ueber `write` (verbraucht keinen Testfehler) und nie bei Beschaedigung.
    fn apply_volumes(&mut self) {
        let (Some(scanned), Some(conn)) = (&self.scanned, &self.conn) else {
            return;
        };
        let live = dedupe_identities(scanned);
        let rows = match volume_rows(conn) {
            Ok(r) => r,
            Err(e) => {
                let msg = self.sqlite_text(&e);
                self.sink.send(CatalogEvent::Error(msg));
                return;
            }
        };
        let was_online: HashSet<VolumeId> = self
            .status
            .iter()
            .flatten()
            .filter(|s| s.online)
            .map(|s| s.id)
            .collect();
        let mut updates: Vec<(VolumeId, Option<&VolumeInfo>)> = Vec::new();
        let mut status = Vec::with_capacity(rows.len());
        for row in &rows {
            match live.iter().find(|v| v.identity == row.identity) {
                Some(v) => {
                    let same = row.mount == v.mount_path
                        && row.label == v.label
                        && row.kind == Some(v.kind)
                        && row.is_card == v.is_card
                        && row.case_insensitive == v.case_insensitive;
                    if !same || !was_online.contains(&row.id) {
                        updates.push((row.id, Some(v)));
                    }
                    status.push(VolumeStatus {
                        id: row.id,
                        label: v.label.clone(),
                        online: true,
                        mount_path: v.mount_path.clone(),
                        kind: v.kind,
                        is_card: v.is_card,
                    });
                }
                None => {
                    if was_online.contains(&row.id) {
                        updates.push((row.id, None));
                    }
                    status.push(VolumeStatus {
                        id: row.id,
                        label: row.label.clone(),
                        online: false,
                        mount_path: row.mount.clone(),
                        kind: row.kind.unwrap_or(VolumeKind::Fixed),
                        is_card: row.is_card,
                    });
                }
            }
        }
        if !updates.is_empty()
            && !self.corrupt.load(Ordering::SeqCst)
            && let Err(e) = update_volumes(conn, &updates, now_ms())
        {
            let msg = self.sqlite_text(&e);
            self.sink.send(CatalogEvent::Error(msg));
        }
        if self.status.as_ref() != Some(&status) {
            let online = status.iter().filter(|s| s.online).map(|s| s.id).collect();
            let _ = self.reader.send(ReaderCmd::Online(online));
            let _ = self.reader.send(ReaderCmd::Folders);
            self.sink.send(CatalogEvent::Volumes(status.clone()));
            // Neu eingehaengt (beim ersten Stand nach dem Oeffnen: alle
            // eingehaengten = Start): liegengebliebene Schreibvorgaenge.
            let newly: Vec<VolumeId> = status
                .iter()
                .filter(|s| s.online && !was_online.contains(&s.id))
                .map(|s| s.id)
                .collect();
            self.status = Some(status);
            // Volume da bzw. weg: liegengebliebene XMP-Auftraege neu ansehen.
            self.xmp_dirty = true;
            self.clean_tmp_once();
            self.update_watch();
            if !newly.is_empty() {
                self.retry_pending(&Scope::Volumes(newly.clone()));
                // Start bzw. Volume da: Wurzeln dieser Volumes abgleichen
                // (Aenderungen, waehrend Lumen zu bzw. das Volume weg war).
                self.submit_trees(|r| newly.contains(&r.volume));
            }
            // Eingehaengte Volumes: liegengebliebene Phasen 2/3 fortsetzen.
            self.jobs.spawn_resume();
            self.jobs.wake_hash();
        }
    }

    /// `BeginImport`: Volume aufloesen (`volume_for_path`), Wurzel bzw.
    /// Neu-Einlesen in einer Transaktion, Teilbaum des Jobs setzen.
    fn begin_import(&mut self, root: &Path, job: JobId) -> Result<ImportStart, BeginError> {
        if self.scanned.is_none() && self.conn.is_some() {
            return Err(BeginError::NoVolumes);
        }
        let (volume, rel) = match self.volume_for_path(root) {
            Ok(Some(v)) => v,
            Ok(None) => {
                return Err(BeginError::Text(
                    "Der Ordner liegt auf keinem eingehängten Laufwerk.".to_owned(),
                ));
            }
            Err(msg) => return Err(BeginError::Text(msg)),
        };
        let source = path_text(root);
        let start = self
            .write(|c, f| {
                check_fault(f)?;
                Ok(import::begin_import(
                    c,
                    volume,
                    &rel,
                    &source,
                    "reference",
                    now_ms(),
                )?)
            })
            .map_err(BeginError::Text)?;
        self.jobs.set_scope(job, volume, &rel);
        let _ = self.reader.send(ReaderCmd::Folders);
        self.update_watch();
        Ok(start)
    }

    /// `BeginCardImport`: wie `begin_import`, Zeile `imports.kind = 'card'`
    /// mit der Kartenbezeichnung als Quelle.
    fn begin_card_import(
        &mut self,
        root: &Path,
        label: &str,
        job: JobId,
    ) -> Result<CardStart, BeginError> {
        if self.scanned.is_none() && self.conn.is_some() {
            return Err(BeginError::NoVolumes);
        }
        // Nie auf eine Karte schreiben (A47): gegen die Volume-Liste des
        // Writers, Karten und Pfadliste, bevor eine Zeile entsteht.
        let vols = self.scanned.as_deref().unwrap_or_default();
        let on_card_volume = resolve_path(root, vols).is_some_and(|(info, _)| info.is_card);
        let over = self
            .jobs
            .card_override
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let cards = self
            .jobs
            .cards
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let roots = crate::card::guard_roots(over.as_deref(), &cards, vols);
        if on_card_volume || crate::card::on_card(root, &roots) {
            return Err(BeginError::Text(
                crate::card::TARGET_ON_CARD_TEXT.to_owned(),
            ));
        }
        let (volume, rel) = match self.volume_for_path(root) {
            Ok(Some(v)) => v,
            Ok(None) => {
                return Err(BeginError::Text(
                    "Der Zielordner liegt auf keinem eingehängten Laufwerk.".to_owned(),
                ));
            }
            Err(msg) => return Err(BeginError::Text(msg)),
        };
        let (start, flags) = self
            .write(|c, f| {
                check_fault(f)?;
                let start = import::begin_import(c, volume, &rel, label, "card", now_ms())?;
                Ok((start, card_import::volume_flags(c, volume)?))
            })
            .map_err(BeginError::Text)?;
        self.jobs.set_scope(job, volume, &rel);
        let _ = self.reader.send(ReaderCmd::Folders);
        self.update_watch();
        let (case_insensitive, kind) = flags.unwrap_or((cfg!(windows), VolumeKind::Fixed));
        Ok(CardStart {
            start,
            case_insensitive,
            kind,
        })
    }

    /// Erster Volume-Stand nach dem Oeffnen: alte `.lumen-tmp-*` (A26) und
    /// alte Temp-Dateien von `.lumen`/XMP (`.<name>.xmp.<pid>.<n>.tmp`, A62)
    /// in den Ordnern eingehaengter Nicht-Karten-Volumes loeschen, auf einem
    /// eigenen Thread.
    fn clean_tmp_once(&mut self) {
        if self.tmp_cleaned {
            return;
        }
        self.tmp_cleaned = true;
        let online: HashSet<VolumeId> = self
            .status
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter(|s| s.online)
            .map(|s| s.id)
            .collect();
        let Some(conn) = &self.conn else {
            return;
        };
        let mut dirs: Vec<PathBuf> = card_import::tmp_dirs(conn)
            .unwrap_or_default()
            .into_iter()
            .filter(|(v, _)| online.contains(v))
            .map(|(_, p)| p)
            .collect();
        if let Some(r) = self
            .jobs
            .photo_root
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            dirs.push(r);
        }
        self.jobs.spawn_task("lumen-tmp-clean", move || {
            let now = std::time::SystemTime::now();
            card_import::clean_tmp(&dirs, now);
            // Liegengebliebene Temp-Dateien von `.lumen`/XMP (A62, nur
            // Katalog-Ordner).
            for d in &dirs {
                lumen_sidecar::cleanup_temp(d, now);
            }
        });
    }

    /// `ImportRows`: verworfen, wenn der Job inzwischen abgebrochen ist
    /// (Ordner entfernt); `ImagesAdded` je Buendel mit neuen Zeilen (die App
    /// fragt hoechstens alle 500 ms neu ab).
    fn import_rows(
        &mut self,
        import: ImportId,
        rows: &[NewRow],
        cancel: &AtomicBool,
    ) -> Result<RowsOut, String> {
        if cancel.load(Ordering::SeqCst) {
            return Err(String::new());
        }
        let out = self.write(|c, f| {
            check_fault(f)?;
            Ok(import::import_rows(c, import, rows, now_ms())?)
        })?;
        if out.added > 0 {
            self.sink.send(CatalogEvent::ImagesAdded);
            let _ = self.reader.send(ReaderCmd::Folders);
            let _ = self.reader.send(ReaderCmd::Counts);
        }
        Ok(out)
    }

    /// `RemoveFolder`: Jobs des Teilbaums abbrechen, dann in einer
    /// Transaktion entfernen → `MetaDone`, `ImagesRemoved`, `Folders`,
    /// Zaehler.
    fn remove_folder(&mut self, id: FolderId, req: u64) {
        let place = match &self.conn {
            Some(c) => import::folder_place(c, id).map_err(|e| self.sqlite_text(&e)),
            None => Err(self.not_open_text()),
        };
        let result = match place {
            Ok(None) => Ok(Vec::new()),
            Ok(Some((volume, rel))) => {
                self.jobs.cancel_overlapping(volume, &rel);
                self.write(|c, f| {
                    check_fault(f)?;
                    Ok(import::remove_folder(c, volume, &rel)?)
                })
            }
            Err(msg) => Err(msg),
        };
        match result {
            Ok(removed) => {
                self.sink.send(CatalogEvent::MetaDone {
                    req,
                    result: Ok(()),
                });
                if !removed.is_empty() {
                    self.thumb_op(|c| c.remove(&removed));
                    self.sink.send(CatalogEvent::ImagesRemoved(removed));
                }
                let _ = self.reader.send(ReaderCmd::Folders);
                let _ = self.reader.send(ReaderCmd::Counts);
                self.update_watch();
            }
            Err(msg) => self.sink.send(CatalogEvent::MetaDone {
                req,
                result: Err(msg),
            }),
        }
    }

    /// Testhaken `InsertFromWatcher`: Ordnerzeile des Elternordners finden
    /// oder anlegen, dann `insert_from_watcher` (A44).
    fn insert_from_watcher(&mut self, path: &Path) -> Option<ImageId> {
        let name = path.file_name()?.to_str()?.to_owned();
        let meta = std::fs::metadata(path).ok()?;
        let (volume, rel) = self.volume_for_path(path.parent()?).ok()??;
        let mtime_ns = crate::walk::mtime_ns(&meta);
        let row_size = meta.len();
        self.write(|c, f| {
            check_fault(f)?;
            let folder = match c
                .prepare_cached("SELECT id FROM folders WHERE volume_id = ?1 AND rel_path = ?2")?
                .query_row(params![volume.0, rel], |r| r.get(0))
                .optional()?
            {
                Some(id) => FolderId(id),
                None => import::ensure_folder(c, volume, &rel, None)?,
            };
            let row = NewRow {
                folder,
                name,
                size: row_size,
                mtime_ns,
                sort_time: import::sort_time_from_mtime(mtime_ns),
            };
            Ok(import::insert_from_watcher(c, &row, now_ms())?)
        })
        .ok()
    }

    /// Nach einem gespeicherten Inhalts-Hash: vorlaeufige Bearbeitung pruefen
    /// lassen (`lumen-sidecar` liest die Begleitdatei), wartende Waise mit
    /// diesem Fingerabdruck erneut zuordnen.
    fn after_hash(&mut self, id: ImageId, photo: &Path, sha: [u8; 32]) {
        // Vorschaubilder derselben Dateiversion umschluesseln (A70): kein
        // Neu-Erzeugen, kein `ThumbStored`.
        let rekeyed = match (&self.conn, &self.thumbs) {
            (Some(conn), Some(cache)) => {
                self.jobs
                    .rekeys
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                hash_job::rekey_thumbs(conn, cache, id, sha)
            }
            _ => Ok(0),
        };
        if let Err(e) = rekeyed {
            self.thumb_failed(&e);
        }
        let sig = self
            .conn
            .as_ref()
            .and_then(|c| sidecar_sync::provisional_sig(c, id).ok().flatten());
        // Gemerkter Fingerabdruck (Abschluss-Review R2 catalog 2): Urteil
        // sofort, ohne die Datei zu lesen; sonst `Verify` wie N6. Erst lesend
        // pruefen, damit nur dieser Fall einen Schreibvorgang kostet.
        let stored = sig.is_some()
            && self
                .conn
                .as_ref()
                .is_some_and(|c| matches!(sidecar_sync::stored_verdict(c, id), Ok(Some(_))));
        let judged = stored && self.judge_provisional(id);
        if let Some(sig_sha) = sig.filter(|_| !judged) {
            self.jobs.sidecar(SidecarTask::Verify {
                id,
                photo: photo.to_path_buf(),
                sig_sha,
                content: sha,
            });
        }
        if let Some(orphan) = self.jobs.take_orphan(&sha) {
            self.jobs.sidecar(SidecarTask::Orphans(vec![orphan]));
        }
    }

    /// Vorlaeufige Bearbeitung mit gemerktem Fingerabdruck beurteilen
    /// (`sidecar_sync::judge_provisional`); `false` = nichts gemerkt, die
    /// Datei muss `Verify` pruefen. Eine vorgemerkte Loeschung (Lumens eigene
    /// Datei des verworfenen Stands) geht gleich als `SidecarObsolete` raus.
    fn judge_provisional(&mut self, id: ImageId) -> bool {
        let r = self.write(|c, f| {
            check_fault(f)?;
            let tx = c.unchecked_transaction()?;
            let r = sidecar_sync::judge_provisional(&tx, id, now_ms())?;
            tx.commit()?;
            Ok(r)
        });
        match r {
            Ok(Some(changed)) => {
                if changed {
                    self.sink.send(CatalogEvent::ImagesChanged(vec![id]));
                    self.retry_pending(&Scope::Images(HashSet::from([id])));
                }
                true
            }
            Ok(None) => false,
            Err(msg) => {
                self.sink.send(CatalogEvent::Error(msg));
                true
            }
        }
    }

    /// Waise: Bild ohne Bearbeitung mit passendem Hash → uebernehmen; sonst
    /// merken, bis ein Hash passt (`after_hash`). Beides auf dem Writer, damit
    /// kein Hash zwischen Suche und Merken durchrutscht.
    fn match_orphan(&mut self, size: u64, path: PathBuf, read: &ImportSidecar) {
        let ImportSidecar::Take { fingerprint, .. } = read else {
            return;
        };
        let target = match &self.conn {
            Some(c) => sidecar_sync::orphan_target(c, fingerprint, size)
                .ok()
                .flatten(),
            None => return,
        };
        let Some(id) = target else {
            self.jobs.remember_orphan(*fingerprint, path);
            return;
        };
        let now = now_ms();
        match self.write(|c, f| {
            check_fault(f)?;
            // Stand und Signatur in einer Transaktion (zwei Statements).
            let tx = c.unchecked_transaction()?;
            // Waise: keine Vormerkung uebernehmen, nichts zu melden.
            let changed = sidecar_sync::apply(&tx, id, read, true, now, &mut Vec::new())?;
            tx.commit()?;
            Ok(changed)
        }) {
            Ok(true) => {
                self.want_developed(&[id]);
                self.sink.send(CatalogEvent::ImagesChanged(vec![id]));
            }
            Ok(false) => {}
            Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
        }
    }

    /// Ruling 10: `sidecar_written(id, version, …)`. Passen Revision und
    /// `edit_hash` (Abschluss-Review R2 catalog 1): Signatur stempeln, Neuversuch erledigt, SHA-256 im
    /// Rueckgaengig-Datensatz merken. Sonst nichts stempeln; gibt es die
    /// Zeile noch (neuere Revision), bleibt bzw. entsteht ein Neuversuch; in
    /// jedem Fall `SidecarObsolete` (die App loescht die Datei nur bei
    /// gleicher SHA-256) und eine dauerhafte Vormerkung in `pending_deletes`
    /// (Abschluss-Review Nachlauf catalog 1).
    fn sidecar_written(
        &mut self,
        id: ImageId,
        version: EditVersion,
        sig: &DiskState,
        saved_at: &str,
    ) {
        enum Ergebnis {
            Gestempelt(bool),
            Veraltet(Option<(PathBuf, bool)>),
        }
        let r = self.write(|c, f| {
            check_fault(f)?;
            let tx = c.unchecked_transaction()?;
            let aktuell = edits::version(&tx, id)?;
            // Revision und Hash (Abschluss-Review R2 catalog 1): die spaete
            // Meldung einer alten Datei darf einen neuen Stand nicht
            // stempeln (sonst entfiele dessen Neuversuch). Seit Nachlauf
            // app-data 1 setzt eine neue Zeile die Revision fort; der Hash
            // bleibt als zweite Sicherung.
            let e = if aktuell == Some(version) {
                let changed = pending::written(&tx, id, sig, saved_at)?;
                batch::note_sidecar(&tx, id, version.revision, &sig.sha256)?;
                Ergebnis::Gestempelt(changed)
            } else {
                let place = pending::image_place(&tx, id)?;
                if aktuell.is_some() {
                    pending::mark(&tx, id, now_ms())?;
                }
                if place.is_some() {
                    // Die Datei traegt einen ueberholten Stand (Rueckgaengig
                    // bzw. neuere Revision waehrend des Schreibens): Loeschen
                    // dauerhaft vormerken, auch wenn es noch einen Stand gibt
                    // (Abschluss-Review Nachlauf catalog 1), sonst holt der
                    // Abgleich sie nach einem Absturz zurueck (ihr `savedAt`
                    // kann juenger sein als der Katalog-Stand).
                    // Bild entfernt (N7 Task 14): nichts vorzumerken, die
                    // Zeile fuer den Fremdschluessel fehlt; kein Fehler.
                    pending::mark_delete(&tx, id, &sig.sha256, now_ms())?;
                }
                Ergebnis::Veraltet(place)
            };
            tx.commit()?;
            Ok(e)
        });
        match r {
            Ok(Ergebnis::Gestempelt(true)) => self.sink.send(CatalogEvent::ImagesChanged(vec![id])),
            Ok(Ergebnis::Gestempelt(false)) => {}
            Ok(Ergebnis::Veraltet(place)) => {
                if let Some((photo, on_card)) = place {
                    self.sink.send(CatalogEvent::SidecarObsolete {
                        id,
                        photo,
                        sha256: sig.sha256,
                        on_card,
                    });
                }
            }
            Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
        }
    }

    /// Batch-Schreibvorgang in einer `BEGIN IMMEDIATE`-Transaktion (Commit
    /// nur bei Erfolg); `CORRUPT_TEXT` setzt die Laufzeit-Beschaedigung.
    fn batch_tx<T, E>(
        &mut self,
        not_open: impl FnOnce(String) -> E,
        op: impl FnOnce(&Connection) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<rusqlite::Error>,
    {
        if self.corrupt.load(Ordering::SeqCst) {
            return Err(not_open(CORRUPT_TEXT.to_owned()));
        }
        let fault = if self.conn.is_some() {
            self.fault.take()
        } else {
            None
        };
        let Some(conn) = &self.conn else {
            return Err(not_open(self.not_open_text()));
        };
        let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        check_fault(fault)?;
        let t = op(&tx)?;
        tx.commit()?;
        Ok(t)
    }

    /// Text eines Batch-Fehlers: bei Beschaedigung einmal `Corrupt`.
    fn batch_corrupt(&self, text: &str) {
        if text == CORRUPT_TEXT && !self.corrupt.swap(true, Ordering::SeqCst) {
            self.sink.send(CatalogEvent::Corrupt);
        }
    }

    fn apply_batch(&mut self, ids: &[ImageId], preset: PresetId, groups: &GroupSet, req: u64) {
        let r = self.batch_tx(BatchDbError::Db, |tx| {
            batch::apply_batch(tx, ids, preset, groups, now_ms())
        });
        match r {
            Ok(outcome) => {
                let changed: Vec<ImageId> = outcome.revisions.iter().map(|(i, _)| *i).collect();
                self.sink.send(CatalogEvent::BatchApplied { req, outcome });
                if !changed.is_empty() {
                    self.sink.send(CatalogEvent::ImagesChanged(changed.clone()));
                    self.retry_pending(&Scope::Images(changed.into_iter().collect()));
                }
            }
            Err(err) => {
                if let BatchDbError::Db(t) = &err {
                    self.batch_corrupt(t);
                }
                self.sink.send(CatalogEvent::BatchFailed { req, err });
            }
        }
    }

    fn batch_undo_status(&mut self, req: u64) {
        let r = self.batch_tx(UndoError::Db, |tx| {
            batch::batch_undo_status(tx).map_err(UndoError::from)
        });
        match r {
            Ok(info) => self.sink.send(CatalogEvent::BatchUndoStatus { req, info }),
            Err(e) => {
                if let UndoError::Db(t) = &e {
                    self.batch_corrupt(t);
                }
                self.sink.send(CatalogEvent::Error(e.text()));
                self.sink
                    .send(CatalogEvent::BatchUndoStatus { req, info: None });
            }
        }
    }

    fn undo_batch(&mut self, req: u64) {
        let r = self.batch_tx(UndoError::Db, |tx| batch::undo_batch(tx, now_ms()));
        match r {
            Ok(out) => {
                let mut ids: Vec<ImageId> =
                    out.restored.iter().chain(&out.cleared).copied().collect();
                ids.sort();
                self.sink
                    .send(CatalogEvent::BatchUndone { req, n: ids.len() });
                if !ids.is_empty() {
                    self.sink.send(CatalogEvent::ImagesChanged(ids.clone()));
                    // Neue Begleitdateien der wiederhergestellten Bilder und
                    // die vorgemerkten Loeschungen (`pending_deletes`).
                    self.retry_pending(&Scope::Images(ids.into_iter().collect()));
                }
            }
            Err(err) => {
                if let UndoError::Db(t) = &err {
                    self.batch_corrupt(t);
                }
                self.sink.send(CatalogEvent::BatchUndoFailed { req, err });
            }
        }
    }

    /// Neuversuch der `pending_writes` im Bereich → `PendingWrites` (nur
    /// wenn es etwas zu schreiben gibt). Ohne Volume-Stand (vor der ersten
    /// Meldung nach dem Oeffnen) gilt nichts als eingehaengt: kein
    /// Neuversuch, die erste Meldung holt ihn fuer alle eingehaengten nach.
    fn retry_pending(&self, scope: &Scope) {
        let Some(status) = &self.status else {
            return;
        };
        let online: HashSet<VolumeId> = status.iter().filter(|s| s.online).map(|s| s.id).collect();
        let is_online = move |v: VolumeId| online.contains(&v);
        // Wie `apply_volumes` nicht ueber `write`: verbraucht keinen
        // Testfehler, nie bei Beschaedigung.
        let Some(conn) = &self.conn else {
            return;
        };
        if self.corrupt.load(Ordering::SeqCst) {
            return;
        }
        match pending::retry(conn, scope, &is_online) {
            Ok(sidecar) if !sidecar.is_empty() => {
                self.sink.send(CatalogEvent::PendingWrites { sidecar });
            }
            Ok(_) => {}
            Err(e) => {
                let msg = self.sqlite_text(&e);
                self.sink.send(CatalogEvent::Error(msg));
            }
        }
        self.retry_deletes(scope);
    }

    /// Import bzw. Abgleich trafen eine zum Loeschen vorgemerkte
    /// Begleitdatei (auch eine eben von einem entfernten Bild uebernommene
    /// Vormerkung): das Loeschen sofort melden, nicht erst beim naechsten
    /// Start (Abschluss-Review Nachlauf 2 catalog 2). Doppelte Meldungen
    /// sind harmlos (die App loescht nur bei gleicher SHA-256).
    fn send_locked_deletes(&self, ids: Vec<ImageId>) {
        if !ids.is_empty() {
            self.retry_deletes(&Scope::Images(ids.into_iter().collect()));
        }
    }

    /// Vorgemerkte Loeschungen im Bereich auf eingehaengten Volumes →
    /// `SidecarObsolete` (wie `retry_pending`: ohne Volume-Stand nichts).
    fn retry_deletes(&self, scope: &Scope) {
        let Some(status) = &self.status else {
            return;
        };
        let online: HashSet<VolumeId> = status.iter().filter(|s| s.online).map(|s| s.id).collect();
        let is_online = move |v: VolumeId| online.contains(&v);
        let Some(conn) = &self.conn else {
            return;
        };
        if self.corrupt.load(Ordering::SeqCst) {
            return;
        }
        match pending::retry_deletes(conn, scope, &is_online) {
            Ok(list) => {
                for (id, photo, sha256, on_card) in list {
                    self.sink.send(CatalogEvent::SidecarObsolete {
                        id,
                        photo,
                        sha256,
                        on_card,
                    });
                }
            }
            Err(e) => {
                let msg = self.sqlite_text(&e);
                self.sink.send(CatalogEvent::Error(msg));
            }
        }
    }

    // ------------------------------------------------------------ XMP

    /// `import.xmp_write`: aus verwirft alle offenen Auftraege (laufende
    /// Pool-Auftraege schreiben nicht mehr), an schreibt nichts rueckwirkend
    /// (A74).
    fn set_xmp_write(&mut self, on: bool) {
        self.xmp_write = on;
        self.jobs.xmp_write.store(on, Ordering::SeqCst);
        if !on {
            self.xmp_next_due = None;
            if let Err(msg) = self.write(|c, _| Ok(pending::clear_all_xmp(c)?)) {
                self.sink.send(CatalogEvent::Error(msg));
            }
        }
    }

    /// Ergebnis eines XMP-Schreibauftrags (nur Zaehler, nie ein Fehler an
    /// die App: XMP gehoert neben das Foto, kein Ausweichordner).
    fn xmp_done(&mut self, id: ImageId, created_at: i64, outcome: XmpOutcome) {
        self.xmp_in_flight.remove(&id);
        self.xmp_dirty = true;
        let now = now_ms();
        let r = self.write(|c, _| {
            match &outcome {
                XmpOutcome::Written { name, mtime_ns } => {
                    c.prepare_cached(
                        "UPDATE images SET xmp_name = ?2, xmp_mtime_ns = ?3 WHERE id = ?1",
                    )?
                    .execute(params![id.0, name, mtime_ns])?;
                    pending::xmp_done(c, id, created_at)?;
                }
                XmpOutcome::NotOwner | XmpOutcome::Unexpected | XmpOutcome::Unwritable => {
                    pending::xmp_done(c, id, created_at)?;
                }
                XmpOutcome::Retry => {
                    if pending::xmp_retry_later(c, id, created_at, now)? {
                        return Ok(true);
                    }
                }
                XmpOutcome::Cancelled => {}
            }
            Ok(false)
        });
        let gave_up = match r {
            Ok(g) => g,
            Err(msg) => {
                self.sink.send(CatalogEvent::Error(msg));
                false
            }
        };
        self.jobs.note_xmp(|s| match outcome {
            XmpOutcome::Written { .. } => s.written += 1,
            XmpOutcome::NotOwner => s.not_owner += 1,
            XmpOutcome::Unexpected => s.unexpected += 1,
            XmpOutcome::Unwritable => s.unwritable += 1,
            XmpOutcome::Retry if gave_up => s.unwritable += 1,
            XmpOutcome::Retry | XmpOutcome::Cancelled => {}
        });
    }

    /// Faellige XMP-Auftraege eingehaengter, nicht fehlender Bilder an den
    /// Pool; merkt die naechste Faelligkeit. Wie `retry_pending` ohne
    /// Volume-Stand nichts, nie bei Beschaedigung.
    fn dispatch_xmp(&mut self) {
        self.xmp_dirty = false;
        self.xmp_next_due = None;
        if !self.xmp_write || self.corrupt.load(Ordering::SeqCst) {
            return;
        }
        let (Some(conn), Some(status)) = (&self.conn, &self.status) else {
            return;
        };
        let online: HashSet<VolumeId> = status.iter().filter(|s| s.online).map(|s| s.id).collect();
        let now = now_ms();
        let in_flight = &self.xmp_in_flight;
        let picked = (|| -> rusqlite::Result<(Vec<pending::XmpEntry>, Option<i64>)> {
            let mut next: Option<i64> = None;
            let mut start = Vec::new();
            for e in pending::xmp_entries(conn)? {
                if e.is_card {
                    pending::xmp_done(conn, e.id, e.created_at)?;
                    continue;
                }
                if in_flight.contains(&e.id) || e.missing || !online.contains(&e.volume) {
                    continue;
                }
                let due = e.created_at.saturating_add(XMP_DEBOUNCE_MS);
                // Uhr zurueckgestellt (created_at weit in der Zukunft): faellig.
                let clock_back = e.created_at > now.saturating_add(XMP_DEBOUNCE_MS);
                if due > now && !clock_back {
                    next = Some(next.map_or(due, |n| n.min(due)));
                    continue;
                }
                pending::xmp_attempt(conn, e.id)?;
                start.push(e);
            }
            Ok((start, next))
        })();
        let (start, next) = match picked {
            Ok(p) => p,
            Err(e) => {
                let msg = self.sqlite_text(&e);
                self.sink.send(CatalogEvent::Error(msg));
                return;
            }
        };
        for e in start {
            self.xmp_in_flight.insert(e.id);
            self.jobs.enqueue_xmp(XmpTask {
                id: e.id,
                created_at: e.created_at,
                photo: e.photo,
                rating: e.rating,
                flag: crate::schema::flag_from_sql(&e.flag).unwrap_or_default(),
                label: crate::schema::label_from_sql(e.label.as_deref()).flatten(),
                lang: self.xmp_lang,
            });
        }
        self.xmp_next_due = next;
    }

    // ------------------------------------------------- Watcher und Abgleich

    /// Laut letzter Meldung eingehaengt (vor der ersten Meldung: keins).
    fn volume_is_online(&self, id: VolumeId) -> bool {
        self.status
            .as_ref()
            .is_some_and(|st| st.iter().any(|s| s.id == id && s.online))
    }

    /// Volume-Zeile (ohne Anlegen), `rel_path` und `case_insensitive` eines
    /// Pfades.
    fn volume_lookup(&self, path: &Path) -> Option<(VolumeId, String, bool)> {
        let (info, rel) = resolve_path(path, self.scanned.as_deref()?)?;
        let conn = self.conn.as_ref()?;
        let (id, ci): (i64, bool) = conn
            .prepare_cached("SELECT id, case_insensitive FROM volumes WHERE identity = ?1")
            .ok()?
            .query_row([&info.identity], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .ok()??;
        Some((VolumeId(id), rel, ci))
    }

    /// Alle Wurzel-Ordner mit Volume-Angaben.
    fn root_rows(&self) -> Vec<RootRow> {
        let Some(conn) = &self.conn else {
            return Vec::new();
        };
        let rows = conn
            .prepare_cached(
                "SELECT f.id, f.volume_id, f.rel_path, v.last_mount_path, v.kind, v.is_card
                 FROM folders f JOIN volumes v ON v.id = f.volume_id WHERE f.is_root = 1
                 ORDER BY f.id",
            )
            .and_then(|mut st| {
                st.query_map([], |r| {
                    let mount: String = r.get(3)?;
                    let rel: String = r.get(2)?;
                    let kind: String = r.get(4)?;
                    Ok(RootRow {
                        folder: FolderId(r.get(0)?),
                        volume: VolumeId(r.get(1)?),
                        path: crate::query::ordner_pfad(&mount, &rel),
                        rel,
                        kind: VolumeKind::from_sql(&kind).unwrap_or(VolumeKind::Network),
                        is_card: r.get(5)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            });
        rows.unwrap_or_default()
    }

    /// Liste der zu ueberwachenden Wurzeln an `lumen-watch`: eingehaengte
    /// `fixed`-Volumes, keine Karten.
    fn update_watch(&self) {
        if self.status.is_none() || self.corrupt.load(Ordering::SeqCst) {
            return;
        }
        let want = self
            .root_rows()
            .into_iter()
            .filter(|r| {
                r.kind == VolumeKind::Fixed && !r.is_card && self.volume_is_online(r.volume)
            })
            .map(|r| WatchRoot {
                folder: r.folder,
                path: r.path,
            })
            .collect();
        self.jobs.watch(WatchMsg::Roots(want));
    }

    /// Baum-Abgleich der Wurzeln, die `pick` waehlt (eingehaengt, ohne
    /// laufenden Import im selben Teilbaum).
    fn submit_trees(&self, pick: impl Fn(&RootRow) -> bool) {
        let trees: Vec<PathBuf> = self
            .root_rows()
            .into_iter()
            .filter(|r| {
                self.volume_is_online(r.volume) && pick(r) && !self.jobs.overlaps(r.volume, &r.rel)
            })
            .map(|r| r.path)
            .collect();
        if !trees.is_empty() {
            self.jobs.reconcile(ReconcileReq::Trees(trees));
        }
    }

    /// Auflisten + Diff zu `reconcile(reason)` (der `pending_writes`-Teil
    /// laeuft davor). `Start` gehoert dem Katalog selbst (erster
    /// Volume-Stand), Fokus nur fuer Wurzeln ohne gesunden Watcher und
    /// hoechstens alle 60 s (A29).
    fn reconcile_trees(&mut self, reason: ReconcileReason) {
        if self.status.is_none() {
            return;
        }
        match reason {
            ReconcileReason::Start => {}
            ReconcileReason::Focus => {
                let now = now_ms();
                if !reconcile::focus_due(self.last_focus, now) {
                    return;
                }
                self.last_focus = Some(now);
                let healthy = self.jobs.watch_healthy();
                self.submit_trees(|r| !healthy.contains(&r.folder));
            }
            ReconcileReason::VolumeOnline(v) => self.submit_trees(|r| r.volume == v),
            ReconcileReason::Rescan(folder) => {
                let place = self
                    .conn
                    .as_ref()
                    .and_then(|c| import::folder_path(c, folder).ok().flatten());
                let rel = self
                    .conn
                    .as_ref()
                    .and_then(|c| import::folder_place(c, folder).ok().flatten());
                if let (Some((path, volume)), Some((_, rel))) = (place, rel)
                    && self.volume_is_online(volume)
                    && !self.jobs.overlaps(volume, &rel)
                {
                    self.jobs.reconcile(ReconcileReq::Trees(vec![path]));
                }
            }
        }
    }

    /// `DirKnown`: Ordner am Pfad bzw. naechster bekannter Vorfahr unter
    /// einer Wurzel; `None` ausserhalb aller Wurzeln.
    fn dir_known(&self, path: &Path) -> Option<DirInfo> {
        if self.corrupt.load(Ordering::SeqCst) {
            return None;
        }
        let conn = self.conn.as_ref()?;
        let (volume, rel, ci) = self.volume_lookup(path)?;
        let mut cur = rel;
        let folder = loop {
            if let Some(f) = import::find_folder(conn, volume, &cur).ok()?
                && import::covering_root(conn, volume, &cur).ok()?.is_some()
            {
                break f;
            }
            if cur.is_empty() {
                return None;
            }
            cur = reconcile::parent_rel(&cur).to_owned();
        };
        let (rows, children) = reconcile::dir_rows(conn, folder).ok()?;
        let (dir, _) = import::folder_path(conn, folder).ok()??;
        let mount = self
            .status
            .iter()
            .flatten()
            .find(|s| s.id == volume)
            .map(|s| s.mount_path.clone())
            .unwrap_or_default();
        Some(DirInfo {
            folder,
            volume,
            rel: cur,
            path: dir,
            mount,
            online: self.volume_is_online(volume),
            case_insensitive: ci,
            rows,
            children,
        })
    }

    /// `ReconcileApply`: Aenderungen schreiben, melden; liefert die Pfade
    /// neu angelegter Unterordner.
    fn reconcile_apply(&mut self, a: &Apply) -> Vec<PathBuf> {
        let (Some(folder), Some(volume)) = (a.folder, a.volume) else {
            return Vec::new();
        };
        let mount = self
            .status
            .iter()
            .flatten()
            .find(|s| s.id == volume)
            .map(|s| s.mount_path.clone());
        // Nur mountinfo bzw. Speicher, nie ein `stat` auf dem einzigen
        // Schreib-Thread (R2-CATALOGB-1).
        let online = self.volume_is_online(volume)
            && mount
                .as_deref()
                .is_none_or(|m| self.jobs.mount_intact(m, a.mount_dev));
        let base = self
            .conn
            .as_ref()
            .and_then(|c| import::folder_path(c, folder).ok().flatten())
            .map(|(p, _)| p);
        match self.write(|c, f| {
            check_fault(f)?;
            Ok(reconcile::apply(c, a, online)?)
        }) {
            Ok((changed, created)) => {
                if !changed.is_empty() {
                    self.sink.send(CatalogEvent::ImagesChanged(changed));
                    let _ = self.reader.send(ReaderCmd::Counts);
                }
                if !created.is_empty() || !a.missing.is_empty() || !a.vanished.is_empty() {
                    let _ = self.reader.send(ReaderCmd::Folders);
                }
                let Some(base) = base else {
                    return Vec::new();
                };
                created
                    .iter()
                    .filter_map(|rel| rel.rsplit('/').next())
                    .map(|name| base.join(name))
                    .collect()
            }
            Err(msg) => {
                self.sink.send(CatalogEvent::Error(msg));
                Vec::new()
            }
        }
    }

    /// `ReconcileInsert`: Watcher-Zeilen (A44) → `ImagesAdded`.
    fn reconcile_insert(&mut self, rows: &[NewRow]) -> u64 {
        match self.write(|c, f| {
            check_fault(f)?;
            Ok(reconcile::insert_new(c, rows, now_ms())?)
        }) {
            Ok(n) => {
                if n > 0 {
                    self.sink.send(CatalogEvent::ImagesAdded);
                    let _ = self.reader.send(ReaderCmd::Folders);
                    let _ = self.reader.send(ReaderCmd::Counts);
                }
                n
            }
            Err(msg) => {
                self.sink.send(CatalogEvent::Error(msg));
                0
            }
        }
    }

    /// `RenamePath`: Bild bzw. Ordner-Teilbaum umhaengen. `false` = nicht
    /// zustaendig (der Watcher gleicht dann beide Ordner ab).
    fn rename_path(&mut self, from: &Path, to: &Path) -> bool {
        let (Some((vf, rel_from, _)), Some((vt, rel_to, _))) =
            (self.volume_lookup(from), self.volume_lookup(to))
        else {
            return false;
        };
        if vf != vt || rel_from.is_empty() || rel_to.is_empty() {
            return false;
        }
        enum Done {
            Image(ImageId),
            Folder(Vec<ImageId>),
        }
        let name = |rel: &str| rel.rsplit('/').next().unwrap_or(rel).to_owned();
        let result = self.write(|c, f| {
            check_fault(f)?;
            if let Some(id) = reconcile::rename_image(
                c,
                vf,
                reconcile::parent_rel(&rel_from),
                &name(&rel_from),
                reconcile::parent_rel(&rel_to),
                &name(&rel_to),
            )? {
                return Ok(Some(Done::Image(id)));
            }
            Ok(reconcile::rename_folder(c, vf, &rel_from, &rel_to)?.map(Done::Folder))
        });
        match result {
            Ok(Some(Done::Image(id))) => {
                self.sink.send(CatalogEvent::ImagesChanged(vec![id]));
                let _ = self.reader.send(ReaderCmd::Folders);
                let _ = self.reader.send(ReaderCmd::Counts);
                true
            }
            Ok(Some(Done::Folder(ids))) => {
                if !ids.is_empty() {
                    self.sink.send(CatalogEvent::ImagesChanged(ids));
                }
                let _ = self.reader.send(ReaderCmd::Folders);
                true
            }
            Ok(None) => false,
            Err(msg) => {
                self.sink.send(CatalogEvent::Error(msg));
                false
            }
        }
    }

    // ------------------------------------------------------ Vorschaubilder

    /// Vorgang auf dem Cache; Fehler still (defekt → neu anlegen).
    fn thumb_op<T>(&mut self, op: impl FnOnce(&ThumbCache) -> Result<T, ThumbError>) -> Option<T> {
        let r = op(self.thumbs.as_ref()?);
        match r {
            Ok(t) => Some(t),
            Err(e) => {
                self.thumb_failed(&e);
                None
            }
        }
    }

    fn thumb_failed(&mut self, e: &ThumbError) {
        if e.is_corrupt() && self.thumbs.is_some() {
            self.thumbs = Some(ThumbCache::recreate(
                &self.paths.thumbs_db(),
                &self.catalog_uuid,
            ));
        } else {
            eprintln!("lumen-catalog: {e}");
        }
    }

    fn thumb_info(&self, id: ImageId) -> Option<ImageThumbInfo> {
        thumbs::image_info(self.conn.as_ref()?, id).ok().flatten()
    }

    /// Bild erreichbar (Volume eingehaengt, Datei nicht „fehlt“)?
    fn reachable(&self, info: &ImageThumbInfo) -> bool {
        !info.missing && self.volume_online(info.volume)
    }

    /// `ThumbWanted` an die App (nur fuer erreichbare Bilder; `Developed`
    /// nur mit lesbarer Bearbeitung).
    fn emit_wanted(&self, id: ImageId, kind: ThumbKind, info: &ImageThumbInfo) {
        if !self.reachable(info) {
            return;
        }
        let edit = match kind {
            ThumbKind::Developed => {
                let Some((json, _)) = &info.edit else {
                    return;
                };
                let Ok(state) = serde_json::from_str::<ImageEditState>(json) else {
                    return;
                };
                Some(Box::new(state))
            }
            ThumbKind::Embedded | ThumbKind::Decoded => None,
        };
        self.sink.send(CatalogEvent::ThumbWanted {
            id,
            kind,
            path: info.path.clone(),
            no_mmap: info.no_mmap(),
            src_sig: info.cur_sig(),
            edit,
        });
    }

    /// Bilder mit Bearbeitung ohne gueltiges entwickeltes 400er: `Developed`
    /// beauftragen (aus `.lumen` uebernommen, extern geaendert, Datei neu).
    fn want_developed(&self, ids: &[ImageId]) {
        for &id in ids {
            let Some(info) = self.thumb_info(id) else {
                continue;
            };
            if info.edit.is_none() {
                continue;
            }
            let ok = self
                .thumbs
                .as_ref()
                .and_then(|c| c.get(id, THUMB_EDGE))
                .is_some_and(|e| {
                    e.kind == ThumbKind::Developed
                        && thumbs::validity(&e, info.cur_sig(), info.edit_hash()) == Validity::Valid
                });
            if !ok {
                self.emit_wanted(id, ThumbKind::Developed, &info);
            }
        }
    }

    /// Eingebettete Vorschaubilder speichern (Phase 2, Pool): nur fuer die
    /// Dateiversion der Zeile, ein gueltiges entwickeltes bleibt; danach
    /// `ThumbStored`, `decoded`- bzw. `developed`-Auftraege.
    fn store_thumbs(&mut self, results: Vec<ThumbResult>) {
        if results.is_empty() {
            return;
        }
        let mut todo = Vec::with_capacity(results.len());
        for r in results {
            if let Some(info) = self.thumb_info(r.id)
                && r.src_sig == info.stat_sig()
            {
                todo.push((r, info));
            }
        }
        let dir = self.paths.thumbs_dir();
        // Je Ergebnis: gespeichert bzw. ein gueltiges `decoded` behalten;
        // 1600er ohne brauchbare Vorschau → `decoded`-Auftrag.
        let (stored, decoded_kept, decoded_1600) = self
            .thumb_op(|c| {
                let tx = c.conn().unchecked_transaction()?;
                let mut stored = Vec::new();
                let mut decoded_kept = HashSet::new();
                let mut decoded_1600 = Vec::new();
                for (r, info) in &todo {
                    if r.edge != THUMB_EDGE {
                        // Nie ein 1600er unter dem 400er (Vorschau fehlt
                        // oder < 400): der Render liefert beide Groessen.
                        let lang_400 = c.get(r.id, THUMB_EDGE).map_or(0, |e| e.w.max(e.h));
                        let brauchbar = r
                            .image
                            .as_ref()
                            .is_some_and(|(w, h, _)| !r.want_decoded && *w.max(h) >= lang_400);
                        if !brauchbar {
                            decoded_1600.push(r.id);
                            continue;
                        }
                    }
                    let Some((w, h, jpeg)) = &r.image else {
                        continue;
                    };
                    let sig = info.cur_sig();
                    // Entwickelt bleibt immer; derselbe Erzeuger fuer dieselbe
                    // Dateiversion wird nicht ersetzt (doppeltes Phase 2,
                    // nach dem Umschluesseln), ausser beim Neu-Erzeugen.
                    let keep = c.get(r.id, r.edge).and_then(|e| {
                        let same = e.src_sig == sig && e.gen_version == thumbs::GEN_VERSION;
                        let k = (e.kind == ThumbKind::Developed && e.src_sig == sig)
                            || (same && !r.force && e.kind != ThumbKind::Developed);
                        k.then_some(e.kind)
                    });
                    match keep {
                        Some(ThumbKind::Decoded) => {
                            decoded_kept.insert(r.id);
                            continue;
                        }
                        Some(_) => continue,
                        None => {}
                    }
                    if r.edge == THUMB_EDGE {
                        c.put_400(r.id, ThumbKind::Embedded, sig, None, *w, *h, jpeg.clone())?;
                    } else {
                        c.put_1600(r.id, ThumbKind::Embedded, sig, None, *w, *h, jpeg, &dir)?;
                    }
                    stored.push((r.id, r.edge));
                }
                tx.commit()?;
                Ok((stored, decoded_kept, decoded_1600))
            })
            .unwrap_or_default();
        if stored.iter().any(|(_, e)| *e != THUMB_EDGE)
            && let Some(max) = self.max_1600
        {
            self.thumb_op(|c| c.evict_1600(max));
        }
        for (id, _) in stored {
            self.sink.send(CatalogEvent::ThumbStored(id));
        }
        let mut developed = Vec::new();
        for (r, info) in &todo {
            if r.edge != THUMB_EDGE {
                if info.edit.is_none() && decoded_1600.contains(&r.id) {
                    self.emit_wanted(r.id, ThumbKind::Decoded, info);
                }
                continue;
            }
            if info.edit.is_some() {
                developed.push(r.id);
            } else if r.want_decoded && !decoded_kept.contains(&r.id) {
                self.emit_wanted(r.id, ThumbKind::Decoded, info);
            }
        }
        self.want_developed(&developed);
    }

    /// Vorschaubild aus Editor/Renderer: verworfen (und neu beauftragt),
    /// wenn die Signatur nicht mehr zur Dateiversion der Zeile passt. Bild
    /// mit Bearbeitung: nur `Developed` mit aktuellem `edit_hash`, sonst
    /// verworfen und (falls kein gueltiges entwickeltes da ist) `Developed`
    /// beauftragt; ohne Bearbeitung ersetzt nichts ein gueltiges
    /// entwickeltes (spaete Renders, Review Task 10).
    fn store_rendered(&mut self, id: ImageId, t: RenderedThumb) {
        let Some(info) = self.thumb_info(id) else {
            return;
        };
        if !info.matches(t.src_sig) {
            let kind = if info.edit.is_some() {
                ThumbKind::Developed
            } else {
                t.kind
            };
            self.emit_wanted(id, kind, &info);
            return;
        }
        let cur_edit = info.edit_hash();
        if t.edit_hash != cur_edit || (info.edit.is_some() && t.kind != ThumbKind::Developed) {
            self.want_developed(&[id]);
            return;
        }
        let sig = info.cur_sig();
        let dir = self.paths.thumbs_dir();
        // Gueltiges entwickeltes dieser Groesse bleibt gegen andere Arten.
        let behalten = |c: &ThumbCache, size: u32| {
            t.kind != ThumbKind::Developed
                && c.get(id, size).is_some_and(|e| {
                    e.kind == ThumbKind::Developed
                        && thumbs::validity(&e, sig, cur_edit) == Validity::Valid
                })
        };
        let stored = self.thumb_op(|c| {
            let mut stored = (false, false);
            if !behalten(c, THUMB_EDGE) {
                c.put_400(id, t.kind, sig, t.edit_hash, t.w400, t.h400, t.jpeg400)?;
                stored.0 = true;
            }
            if let Some((w, h, j)) = &t.jpeg1600
                && !behalten(c, thumbs::THUMB_PREVIEW_EDGE)
            {
                c.put_1600(id, t.kind, sig, t.edit_hash, *w, *h, j, &dir)?;
                stored.1 = true;
            }
            Ok(stored)
        });
        if let Some((s400, s1600)) = stored {
            if s1600 && let Some(max) = self.max_1600 {
                self.thumb_op(|c| c.evict_1600(max));
            }
            if s400 || s1600 {
                self.sink.send(CatalogEvent::ThumbStored(id));
            }
        }
    }

    /// 1600er bei Bedarf: gueltiger Eintrag → nur `last_used_at` (+
    /// `ThumbStored`); Bild mit Bearbeitung → `Developed`-Auftrag (der Render
    /// liefert die 1600er mit); sonst Pool-Auftrag aus der eingebetteten
    /// Vorschau (vor allen anderen).
    fn want_1600(&mut self, id: ImageId) {
        let Some(info) = self.thumb_info(id) else {
            return;
        };
        if !self.reachable(&info) {
            return;
        }
        let valid = self
            .thumbs
            .as_ref()
            .and_then(|c| c.get(id, thumbs::THUMB_PREVIEW_EDGE))
            .is_some_and(|e| {
                (info.edit.is_none() || e.kind == ThumbKind::Developed)
                    && thumbs::validity(&e, info.cur_sig(), info.edit_hash()) == Validity::Valid
            });
        if valid {
            let now = now_ms();
            self.thumb_op(|c| c.touch(id, thumbs::THUMB_PREVIEW_EDGE, now));
            self.sink.send(CatalogEvent::ThumbStored(id));
        } else if info.edit.is_some() {
            self.emit_wanted(id, ThumbKind::Developed, &info);
        } else if self
            .thumbs
            .as_ref()
            .and_then(|c| c.get(id, THUMB_EDGE))
            .is_some_and(|e| {
                e.kind == ThumbKind::Decoded
                    && thumbs::validity(&e, info.cur_sig(), None) == Validity::Valid
            })
        {
            // Keine brauchbare Vorschau (der 400er ist schon voll
            // dekodiert): der Render liefert den 1600er mit.
            self.emit_wanted(id, ThumbKind::Decoded, &info);
        } else {
            self.jobs.enqueue_thumb(
                crate::jobs::ThumbTask {
                    id,
                    path: info.path,
                    kind: info.kind,
                    edge: thumbs::THUMB_PREVIEW_EDGE,
                    job: None,
                },
                true,
            );
        }
    }

    /// Ziele von `rebuild_thumbs`: erreichbare Bilder ohne Bearbeitung; die
    /// mit Bearbeitung gehen sofort als `Developed`-Auftrag an die App.
    fn thumb_targets(&self, scope: ThumbScope) -> Vec<MetaItem> {
        let Some(conn) = &self.conn else {
            return Vec::new();
        };
        let ids = match scope {
            ThumbScope::Images(ids) => dedupe(ids),
            ThumbScope::Query(q) => crate::query::run_query(conn, &q, &[])
                .map(|r| r.0)
                .unwrap_or_default(),
        };
        let mut out = Vec::new();
        for id in ids {
            let Some(info) = self.thumb_info(id) else {
                continue;
            };
            if !self.reachable(&info) {
                continue;
            }
            if info.edit.is_some() {
                self.emit_wanted(id, ThumbKind::Developed, &info);
            } else {
                out.push(MetaItem {
                    id,
                    path: info.path,
                    kind: info.kind,
                });
            }
        }
        out
    }

    fn hold(&mut self, rows: usize, ready: &SyncSender<()>, release: &Receiver<()>) {
        let Some(conn) = &self.conn else {
            let _ = ready.send(());
            return;
        };
        let result = fill_hold(conn, rows);
        let _ = ready.send(());
        match result {
            // Warten, bis der Testhaken losgelassen wird; dann zurueckrollen.
            Ok(tx) => {
                let _ = release.recv();
                drop(tx);
            }
            Err(e) => self.sink.send(CatalogEvent::Error(e.to_string())),
        }
    }

    /// Lese-Verbindung zu, Schreibverbindung sauber schliessen (nicht bei
    /// Beschaedigung), Sperre frei.
    fn shutdown(&mut self) {
        self.close_reader();
        let _ = self.reader.send(ReaderCmd::Shutdown);
        if let Some(conn) = self.conn.take() {
            if self.corrupt.load(Ordering::SeqCst) {
                drop(conn);
            } else {
                db::close(conn, &self.paths, now_ms());
            }
        }
        self.lock = None;
    }
}

/// Eine Zeile aus `volumes`.
struct VolumeRow {
    id: VolumeId,
    identity: String,
    /// `None` = unbekannter Text in der Spalte (dann als `Fixed` gemeldet
    /// und beim naechsten Online-Abgleich ueberschrieben).
    kind: Option<VolumeKind>,
    is_card: bool,
    case_insensitive: bool,
    label: Option<String>,
    mount: PathBuf,
}

fn volume_rows(conn: &Connection) -> rusqlite::Result<Vec<VolumeRow>> {
    let mut st = conn.prepare_cached(
        "SELECT id, identity, kind, is_card, case_insensitive, label, last_mount_path
         FROM volumes ORDER BY id",
    )?;
    let rows = st.query_map([], |r| {
        let kind: String = r.get(2)?;
        let mount: String = r.get(6)?;
        Ok(VolumeRow {
            id: VolumeId(r.get(0)?),
            identity: r.get(1)?,
            kind: VolumeKind::from_sql(&kind),
            is_card: r.get(3)?,
            case_insensitive: r.get(4)?,
            label: r.get(5)?,
            mount: PathBuf::from(mount),
        })
    })?;
    rows.collect()
}

/// Online (`Some`): Einhaengepunkt, Label, Art, Karte, Gross/Klein und
/// `last_seen_at`; gerade offline (`None`): nur `last_seen_at`. Eine
/// Transaktion.
fn update_volumes(
    conn: &Connection,
    updates: &[(VolumeId, Option<&VolumeInfo>)],
    now: i64,
) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (id, v) in updates {
        match v {
            Some(v) => {
                tx.prepare_cached(
                    "UPDATE volumes SET last_mount_path = ?2, label = ?3, kind = ?4,
                       is_card = ?5, case_insensitive = ?6, last_seen_at = ?7 WHERE id = ?1",
                )?
                .execute(params![
                    id.0,
                    path_text(&v.mount_path),
                    v.label,
                    v.kind.as_sql(),
                    v.is_card,
                    v.case_insensitive,
                    now
                ])?;
            }
            None => {
                tx.prepare_cached("UPDATE volumes SET last_seen_at = ?2 WHERE id = ?1")?
                    .execute(params![id.0, now])?;
            }
        }
    }
    tx.commit()
}

/// Zeile einer Identitaet finden oder anlegen; `true` = neu angelegt.
fn ensure_volume_row(
    conn: &Connection,
    v: &VolumeInfo,
    now: i64,
) -> rusqlite::Result<(VolumeId, bool)> {
    let found: Option<i64> = conn
        .prepare_cached("SELECT id FROM volumes WHERE identity = ?1")?
        .query_row([&v.identity], |r| r.get(0))
        .optional()?;
    if let Some(id) = found {
        return Ok((VolumeId(id), false));
    }
    conn.prepare_cached(
        "INSERT INTO volumes (kind, identity, is_card, case_insensitive, label,
           last_mount_path, last_seen_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        v.kind.as_sql(),
        v.identity,
        v.is_card,
        v.case_insensitive,
        v.label,
        path_text(&v.mount_path),
        now
    ])?;
    Ok((VolumeId(conn.last_insert_rowid()), true))
}

/// Pfad als Text fuer `last_mount_path` (nicht-UTF-8 verlustbehaftet; die
/// Identitaet haengt nicht daran).
fn path_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Testhaken `Hold`: Volume, Ordner und `rows` Bilder in einer offenen
/// Transaktion.
fn fill_hold(conn: &Connection, rows: usize) -> rusqlite::Result<rusqlite::Transaction<'_>> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
         VALUES ('fixed', 'path:/__hold', '/__hold', 0)",
        [],
    )?;
    let v = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO folders (volume_id, rel_path) VALUES (?1, '')",
        [v],
    )?;
    let f = tx.last_insert_rowid();
    {
        let mut st = tx.prepare(
            "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns,
               sort_time, imported_at) VALUES (?1, ?2, ?3, 0, 0, 0, 0)",
        )?;
        for i in 0..rows {
            let name = format!("hold_{i}.jpg");
            st.execute(params![f, name, natural_key(&name)])?;
        }
    }
    Ok(tx)
}

/// Doppelte IDs entfernen, Reihenfolge behalten.
fn dedupe(ids: Vec<ImageId>) -> Vec<ImageId> {
    let mut seen = HashSet::with_capacity(ids.len());
    ids.into_iter().filter(|i| seen.insert(*i)).collect()
}

/// N11: Urteil in die `sharp_*`-Spalten (Migration 004); Bewertung, Label,
/// Markierung, XMP und Begleitdatei bleiben unberuehrt. `false` = Bild gibt
/// es nicht (mehr).
fn set_sharpness(
    conn: &Connection,
    id: ImageId,
    rec: &SharpnessRecord,
    at_ms: i64,
) -> Result<bool, WriteError> {
    let size = i64::try_from(rec.size)
        .map_err(|_| WriteError::Text(format!("Dateigroesse {} zu gross", rec.size)))?;
    let n = conn
        .prepare_cached(
            "UPDATE images SET sharp_verdict = ?1, sharp_version = ?2, sharp_size = ?3,
               sharp_mtime_ns = ?4, sharp_sha256 = ?5, sharp_at = ?6
             WHERE id = ?7",
        )?
        .execute(params![
            rec.verdict.wire_name(),
            rec.version,
            size,
            rec.mtime_ns,
            rec.sha256.as_ref().map(|h| h.as_slice()),
            at_ms,
            id.0,
        ])?;
    Ok(n > 0)
}

pub(crate) fn check_fault(fault: Option<ErrorCode>) -> rusqlite::Result<()> {
    match fault {
        Some(code) => Err(fault_error(code)),
        None => Ok(()),
    }
}

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

/// `Ok(false)` = leerer Patch, nichts geschrieben.
fn set_meta(
    conn: &Connection,
    fault: Option<ErrorCode>,
    ids: &[ImageId],
    patch: &ImageMetaPatch,
) -> Result<bool, WriteError> {
    let mut sets = Vec::new();
    let mut values = Vec::new();
    if let Some(r) = patch.rating {
        sets.push("rating = ?");
        values.push(Value::Integer(i64::from(r)));
    }
    if let Some(l) = patch.color_label {
        sets.push("color_label = ?");
        values.push(label_sql(l).map_or(Value::Null, |s| Value::Text(s.to_owned())));
    }
    if let Some(f) = patch.flag {
        sets.push("flag = ?");
        values.push(Value::Text(flag_sql(f).to_owned()));
    }
    if sets.is_empty() || ids.is_empty() {
        return Ok(false);
    }
    sets.push("meta_changed_at = ?");
    values.push(Value::Integer(now_ms()));

    let tx = conn.unchecked_transaction()?;
    check_fault(fault)?;
    let mut updated = 0;
    for chunk in ids.chunks(CHUNK) {
        let sql = format!(
            "UPDATE images SET {} WHERE id IN ({})",
            sets.join(", "),
            placeholders(chunk.len())
        );
        let params = values
            .iter()
            .cloned()
            .chain(chunk.iter().map(|i| Value::Integer(i.0)));
        updated += tx.prepare_cached(&sql)?.execute(params_from_iter(params))?;
    }
    if updated != ids.len() {
        // Rollback beim Fallenlassen von `tx`.
        return Err(WriteError::Text(MISSING_IMAGE_TEXT.to_owned()));
    }
    tx.commit()?;
    Ok(true)
}

/// `presets::seed_defaults` mit den eingebetteten Defaults in einer
/// Transaktion.
fn seed_presets(conn: &Connection) -> rusqlite::Result<u32> {
    let tx = conn.unchecked_transaction()?;
    let n = presets::seed_defaults(&tx, default_presets(), now_ms())?;
    tx.commit()?;
    Ok(n)
}

/// Stand und Revision; keine Zeile → `(None, 0)`.
fn read_edit(conn: &Connection, id: ImageId) -> Result<LoadedEdit, WriteError> {
    type Row = (
        String,
        i64,
        Option<String>,
        Option<i64>,
        Option<i64>,
        Option<Vec<u8>>,
    );
    let row: Option<Row> = conn
        .prepare_cached(
            "SELECT state_json, revision, sidecar_saved_at, sidecar_len, sidecar_mtime_ns,
               sidecar_sha256 FROM edits WHERE image_id = ?1",
        )?
        .query_row([id.0], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .optional()?;
    let Some((json, revision, saved_at, len, mtime_ns, sha)) = row else {
        return Ok((None, 0, None));
    };
    let state: ImageEditState = serde_json::from_str(&json)
        .map_err(|e| WriteError::Text(format!("Bearbeitung im Katalog nicht lesbar: {e}")))?;
    // Signatur nur vollstaendig (Laenge + 32-Byte-Hash), sonst keine.
    let sidecar = match (len.and_then(|l| u64::try_from(l).ok()), sha) {
        (Some(len), Some(sha)) => {
            <[u8; 32]>::try_from(sha.as_slice())
                .ok()
                .map(|sha256| StoredSidecar {
                    saved_at,
                    len,
                    mtime_ns,
                    sha256,
                })
        }
        _ => None,
    };
    Ok((Some(Box::new(state)), revision, sidecar))
}

/// Antwort von `read_edit`: Stand, Revision (0 = keine Zeile), gemerkte
/// Begleitdatei-Signatur.
type LoadedEdit = (Option<Box<ImageEditState>>, i64, Option<StoredSidecar>);

/// Entfernt nur aus dem Katalog (O2 = a); liefert die IDs, die es gab.
fn remove_images(
    conn: &Connection,
    fault: Option<ErrorCode>,
    ids: &[ImageId],
) -> Result<Vec<ImageId>, WriteError> {
    let tx = conn.unchecked_transaction()?;
    check_fault(fault)?;
    let mut removed = Vec::new();
    for chunk in ids.chunks(CHUNK) {
        let sql = format!(
            "DELETE FROM images WHERE id IN ({}) RETURNING id",
            placeholders(chunk.len())
        );
        let mut st = tx.prepare_cached(&sql)?;
        let rows = st.query_map(params_from_iter(chunk.iter().map(|i| i.0)), |r| r.get(0))?;
        for id in rows {
            removed.push(ImageId(id?));
        }
    }
    tx.commit()?;
    // Reihenfolge der Anfrage.
    let set: HashSet<ImageId> = removed.into_iter().collect();
    Ok(ids.iter().copied().filter(|i| set.contains(i)).collect())
}

/// Wurzel-Ordner mit Volume-Angaben (Watcher, Baum-Abgleich).
struct RootRow {
    folder: FolderId,
    volume: VolumeId,
    rel: String,
    path: PathBuf,
    kind: VolumeKind,
    is_card: bool,
}
