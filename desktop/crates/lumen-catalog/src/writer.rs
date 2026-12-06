//! Schreib-Thread `lumen-catalog-w`: haelt Sperre und Schreibverbindung,
//! oeffnet asynchron (Builder-Ruling 10), fuehrt die Auftraege aus einem
//! `mpsc`-Kanal `CatalogCmd` der Reihe nach aus (FIFO: ein `load_edit` nach
//! `upsert_edit` sieht den neuen Stand), schliesst sauber bei `Shutdown`.
//!
//! Regeln (Plan N6 Task 4):
//! - `set_meta` = eine Transaktion, Statements zu je 500 IDs, setzt
//!   `meta_changed_at`; fehlt eine ID, wird alles zurueckgerollt.
//! - `upsert_edit`: erste Zeile `revision = 1`, sonst `revision + 1`,
//!   `updated_at`, `provisional = 0`.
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

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, sync_channel};

use lumen_core::edit_state::ImageEditState;
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::util::natural::natural_key;
use lumen_sidecar::DiskState;
use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params, params_from_iter};

use crate::db::{self, CatalogLock, CatalogPaths};
use crate::edit_hash::edit_hash;
use crate::events::{CatalogEvent, Sink};
use crate::hash_job::{self, HashItem, HashOutcome};
use crate::ids::{FolderId, ImageId, ImportId, JobId, VolumeId};
use crate::import::{self, BeginError, ImportStart, MetaOutcome, NewRow, RowsOut};
use crate::jobs::{JobSummary, Jobs, MetaItem};
use crate::pending::{self, ReconcileReason, Scope};
use crate::reader::ReaderCmd;
use crate::schema::{flag_sql, label_sql};
use crate::sidecar_sync::{self, CheckTarget, HashVerdict, ImportSidecar, SidecarTask};
use crate::volumes::{VolumeInfo, VolumeKind, VolumeStatus, dedupe_identities, resolve_path};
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
        req: u64,
    },
    LoadEdit {
        id: ImageId,
        req: u64,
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
    /// Begleitdatei erfolgreich geschrieben (App, `lumen-io`).
    SidecarWritten {
        id: ImageId,
        sig: DiskState,
        saved_at: String,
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
    /// Testhaken fuer `insert_from_watcher` (Watcher ab Task 18).
    InsertFromWatcher {
        path: PathBuf,
        reply: SyncSender<Option<ImageId>>,
    },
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
    jobs: Arc<Jobs>,
}

impl Writer {
    pub(crate) fn new(
        paths: CatalogPaths,
        sink: Sink,
        reader: Sender<ReaderCmd>,
        corrupt: Arc<AtomicBool>,
        jobs: Arc<Jobs>,
    ) -> Self {
        Self {
            paths,
            sink,
            reader,
            corrupt,
            lock: None,
            conn: None,
            failed: None,
            fault: None,
            scanned: None,
            status: None,
            jobs,
        }
    }

    pub(crate) fn run(mut self, rx: Receiver<CatalogCmd>) {
        self.open();
        while let Ok(cmd) = rx.recv() {
            if !self.handle(cmd) {
                break;
            }
        }
        self.shutdown();
    }

    /// Sperre holen (falls noch nicht), `open_db`, Ergebnis melden.
    fn open(&mut self) {
        if self.lock.is_none() {
            match CatalogLock::acquire(&self.paths.lock()) {
                Ok(l) => self.lock = Some(l),
                Err(e) => return self.open_failed(e),
            }
        }
        match db::open_db(&self.paths, now_ms()) {
            Ok((conn, info)) => {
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
                match self.write(|c, f| set_meta(c, f, &ids, &patch)) {
                    Ok(changed) => {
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
                    let revision = upsert_edit(&tx, f, id, &state, &hash, at_ms)?;
                    if offline {
                        pending::mark(&tx, id, now_ms())?;
                    }
                    tx.commit()?;
                    Ok(revision)
                }) {
                    Ok(revision) => {
                        self.sink.send(CatalogEvent::EditStored {
                            req,
                            id,
                            revision,
                            edit_hash: hash,
                        });
                        self.sink.send(CatalogEvent::ImagesChanged(vec![id]));
                    }
                    Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
                }
            }
            CatalogCmd::LoadEdit { id, req } => self.load_edit(id, req),
            CatalogCmd::RemoveImages { ids, req } => {
                let ids = dedupe(ids);
                match self.write(|c, f| remove_images(c, f, &ids)) {
                    Ok(removed) => {
                        self.sink.send(CatalogEvent::MetaDone {
                            req,
                            result: Ok(()),
                        });
                        if !removed.is_empty() {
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
                self.reset_file(|paths, now| db::restore_backup(paths, &backup, now));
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
                    Ok(import::store_meta(c, &outcomes, now_ms())?)
                }) {
                    Ok(changed) if !changed.is_empty() => {
                        self.sink.send(CatalogEvent::ImagesChanged(changed));
                    }
                    Ok(_) => {}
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
            CatalogCmd::SidecarWritten { id, sig, saved_at } => {
                match self.write(|c, f| {
                    check_fault(f)?;
                    Ok(pending::written(c, id, &sig, &saved_at)?)
                }) {
                    Ok(true) => self.sink.send(CatalogEvent::ImagesChanged(vec![id])),
                    Ok(false) => {}
                    Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
                }
            }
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
                }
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
                    for (id, read) in &reads {
                        if sidecar_sync::apply(&tx, *id, read, false, now)? {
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
            CatalogCmd::InsertFromWatcher { path, reply } => {
                let _ = reply.send(self.insert_from_watcher(&path));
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
        let (state, revision) = match result {
            Ok(v) => v,
            Err(msg) => {
                self.sink.send(CatalogEvent::Error(msg));
                (None, 0)
            }
        };
        self.sink.send(CatalogEvent::Edit {
            req,
            id,
            state,
            revision,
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
            self.sink.send(CatalogEvent::Error(e.to_string()));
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
            if !newly.is_empty() {
                self.retry_pending(&Scope::Volumes(newly));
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
                Ok(import::begin_import(c, volume, &rel, &source, now_ms())?)
            })
            .map_err(BeginError::Text)?;
        self.jobs.set_scope(job, volume, &rel);
        let _ = self.reader.send(ReaderCmd::Folders);
        Ok(start)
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
                    self.sink.send(CatalogEvent::ImagesRemoved(removed));
                }
                let _ = self.reader.send(ReaderCmd::Folders);
                let _ = self.reader.send(ReaderCmd::Counts);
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
        let sig = self
            .conn
            .as_ref()
            .and_then(|c| sidecar_sync::provisional_sig(c, id).ok().flatten());
        if let Some(sig_sha) = sig {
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
            Ok(sidecar_sync::apply(c, id, read, true, now)?)
        }) {
            Ok(true) => self.sink.send(CatalogEvent::ImagesChanged(vec![id])),
            Ok(false) => {}
            Err(msg) => self.sink.send(CatalogEvent::Error(msg)),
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

fn upsert_edit(
    conn: &Connection,
    fault: Option<ErrorCode>,
    id: ImageId,
    state: &ImageEditState,
    hash: &[u8; 32],
    at_ms: i64,
) -> Result<i64, WriteError> {
    let json = serde_json::to_string(state)
        .map_err(|e| WriteError::Text(format!("Bearbeitung nicht lesbar: {e}")))?;
    check_fault(fault)?;
    let revision = conn
        .prepare_cached(
            "INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at, provisional)
             VALUES (?1, ?2, ?3, 1, ?4, 0)
             ON CONFLICT (image_id) DO UPDATE SET
               state_json = excluded.state_json,
               edit_hash = excluded.edit_hash,
               revision = edits.revision + 1,
               updated_at = excluded.updated_at,
               provisional = 0
             RETURNING revision",
        )?
        .query_row(params![id.0, json, &hash[..], at_ms], |r| r.get(0))?;
    Ok(revision)
}

/// Stand und Revision; keine Zeile → `(None, 0)`.
fn read_edit(
    conn: &Connection,
    id: ImageId,
) -> Result<(Option<Box<ImageEditState>>, i64), WriteError> {
    let row: Option<(String, i64)> = conn
        .prepare_cached("SELECT state_json, revision FROM edits WHERE image_id = ?1")?
        .query_row([id.0], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    match row {
        None => Ok((None, 0)),
        Some((json, revision)) => serde_json::from_str(&json)
            .map(|s| (Some(Box::new(s)), revision))
            .map_err(|e| WriteError::Text(format!("Bearbeitung im Katalog nicht lesbar: {e}"))),
    }
}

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
