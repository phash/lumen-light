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

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, sync_channel};

use lumen_core::edit_state::ImageEditState;
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::util::natural::natural_key;
use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params, params_from_iter};

use crate::db::{self, CatalogLock, CatalogPaths};
use crate::edit_hash::edit_hash;
use crate::events::{CatalogEvent, Sink};
use crate::ids::ImageId;
use crate::reader::ReaderCmd;
use crate::schema::{flag_sql, label_sql};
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

fn now_ms() -> i64 {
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
}

impl Writer {
    pub(crate) fn new(
        paths: CatalogPaths,
        sink: Sink,
        reader: Sender<ReaderCmd>,
        corrupt: Arc<AtomicBool>,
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
                let _ = self.reader.send(ReaderCmd::Folders);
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
                match self.write(|c, f| upsert_edit(c, f, id, &state, &hash, at_ms)) {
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

fn check_fault(fault: Option<ErrorCode>) -> rusqlite::Result<()> {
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
