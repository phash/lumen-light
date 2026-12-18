//! Batch-Apply eines Presets und Rueckgaengig der letzten Anwendung (N7
//! Task 11, Spec „Batch-Apply“, „lumen-catalog im Detail“, Manuel O3 = b).
//!
//! Synchrone Kernfunktionen in der Transaktion des Aufrufers (Builder-Ruling
//! 9); der Writer `lumen-catalog-w` oeffnet sie mit `BEGIN IMMEDIATE` und
//! rollt bei jedem Fehler zurueck (alles oder nichts, auch `pending_writes`
//! und der Rueckgaengig-Datensatz).
//!
//! - `apply_batch` laedt das Preset per `PresetId` in derselben Transaktion
//!   (Ruling 8), die Basis je Bild ist der vorhandene Edit (auch
//!   `provisional = 1`, ohne PV = PV1), sonst `batch_base_without_edit`
//!   aus den Zeilenspalten (Ruling 16: RAW = `images.format` `raw:*`).
//!   Merge und Pruefung `lumen_core::batch::batch_states` (Server-Paritaet,
//!   kein Klemmen). Geschrieben wird je Bild mit der gelesenen Revision
//!   (`UPDATE … WHERE revision = ?` bzw. `INSERT` ohne Zeile); trifft das
//!   nicht, ist es ein `Conflict`. `edit_hash` = A13, `provisional = 0`,
//!   `sidecar_*` bleiben. Je Bild `pending_writes('sidecar')` (N6-Regeln:
//!   nie Karte, nie `newer`/`unreadable`). Der Rueckgaengig-Datensatz
//!   (`batch_undo` + `batch_undo_items`) ersetzt den alten.
//! - Gueltigkeit des Datensatzes (Ruling 19): fuer jedes Bild `edits`-Zeile
//!   vorhanden und `revision = new_revision`, und `COUNT(batch_undo_items) =
//!   image_count` (Entfernen kaskadiert, `HashVerdict::Drop` loescht die
//!   Zeilen des Bildes). `batch_undo_status` loescht einen ungueltigen
//!   Datensatz, `undo_batch` aendert dann nichts (`Stale`).
//! - `undo_batch`: vorheriger Stand zurueck (`revision + 1`, neues
//!   `pending_writes`), Bild ohne vorherigen Stand: Zeile weg, offenes
//!   `pending_writes('sidecar')` verworfen, die vom Batch geschriebene
//!   `.lumen` (`new_sidecar_sha256`) zum Loeschen gemeldet. Bewertung, Label,
//!   Markierung und XMP bleiben unberuehrt. Ein vorlaeufiger vorheriger
//!   Stand (`prev_prov = 1`) bekommt bei fertigem Inhalts-Hash sofort sein
//!   Urteil aus dem gemerkten Fingerabdruck (`provisional_sidecars`,
//!   Abschluss-Review R2 catalog 2): bestaetigt → `provisional = 0`,
//!   verworfen → wie ohne vorherigen Stand plus `mismatch`.

use std::collections::{HashMap, HashSet};

use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params, params_from_iter};

use lumen_core::adjustments::LEGACY_PROCESS_VERSION;
use lumen_core::batch::{BatchError, batch_states};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::defaults::batch_base_without_edit;
use lumen_core::presets::profile_state;
use lumen_core::profile_groups::GroupSet;

use crate::edit_hash::edit_hash;
use crate::ids::ImageId;
use crate::pending;
use crate::presets::{self, PresetBodyState, PresetId};
use crate::sidecar_sync::{self, HashVerdict};
use crate::{CORRUPT_TEXT, DISK_FULL_TEXT};

/// IDs je Lese-Statement (≤ 500 Parameter, N6-Muster).
const CHUNK: usize = 500;

const BUSY_TEXT: &str = "Katalog ist gerade nicht beschreibbar – bitte erneut versuchen.";
const PRESET_UNAVAILABLE_TEXT: &str = "Das Preset gibt es nicht mehr oder es ist beschädigt.";
const CONFLICT_TEXT: &str = "Ein Zielbild wurde während des Anwendens geändert oder gelöscht.";
const NO_GROUPS_TEXT: &str = "Keine Gruppe ausgewählt.";
const STALE_TEXT: &str =
    "Rückgängig nicht mehr möglich – mindestens ein Bild wurde inzwischen geändert.";

/// Ergebnis eines Batch: Anzahl und neue Revision je Bild (Reihenfolge der
/// Eingabe, ohne Doppelte).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchOutcome {
    pub applied: usize,
    pub revisions: Vec<(ImageId, i64)>,
}

/// Fehler eines Batch; nichts geschrieben.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BatchDbError {
    /// Keine Gruppe angehakt.
    NoGroups,
    /// Preset geloescht, beschaedigt (`Damaged`) oder aus neuerer Version
    /// (`Newer`).
    PresetUnavailable,
    /// Ergebnis fuer dieses Bild ungueltig (`reason` = Validierungstext).
    Invalid {
        id: ImageId,
        file_name: String,
        reason: String,
    },
    /// Revision zwischen Laden und Schreiben geaendert oder Bild weg.
    Conflict,
    /// `SQLITE_BUSY`/`SQLITE_LOCKED`.
    Busy,
    /// Sonstiger Fehler (Ursache; `DISK_FULL_TEXT`/`CORRUPT_TEXT` bei voller
    /// Platte bzw. Beschaedigung).
    Db(String),
}

impl BatchDbError {
    /// Text fuer die App (`batch-error`).
    pub fn text(&self) -> String {
        match self {
            BatchDbError::NoGroups => NO_GROUPS_TEXT.to_owned(),
            BatchDbError::PresetUnavailable => PRESET_UNAVAILABLE_TEXT.to_owned(),
            BatchDbError::Invalid {
                file_name, reason, ..
            } => format!("Preset-Daten ungültig für Bild {file_name}: {reason}"),
            BatchDbError::Conflict => CONFLICT_TEXT.to_owned(),
            BatchDbError::Busy | BatchDbError::Db(_) => BUSY_TEXT.to_owned(),
        }
    }
}

impl std::fmt::Display for BatchDbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

impl std::error::Error for BatchDbError {}

/// Abbildung eines SQLite-Fehlers (gemeinsam fuer Batch und Rueckgaengig):
/// `None` = BUSY/LOCKED, sonst die Ursache.
fn sqlite_cause(e: &rusqlite::Error) -> Option<String> {
    match e.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => None,
        Some(ErrorCode::DiskFull) => Some(DISK_FULL_TEXT.to_owned()),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Some(CORRUPT_TEXT.to_owned()),
        _ => Some(e.to_string()),
    }
}

impl From<rusqlite::Error> for BatchDbError {
    fn from(e: rusqlite::Error) -> Self {
        sqlite_cause(&e).map_or(BatchDbError::Busy, BatchDbError::Db)
    }
}

/// Fehler des Rueckgaengig; nichts geaendert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoError {
    /// Kein gueltiger Datensatz (mindestens ein Bild geaendert, entfernt
    /// oder kein Datensatz).
    Stale,
    Busy,
    Db(String),
}

impl UndoError {
    pub fn text(&self) -> String {
        match self {
            UndoError::Stale => STALE_TEXT.to_owned(),
            UndoError::Busy | UndoError::Db(_) => BUSY_TEXT.to_owned(),
        }
    }
}

impl std::fmt::Display for UndoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

impl std::error::Error for UndoError {}

impl From<rusqlite::Error> for UndoError {
    fn from(e: rusqlite::Error) -> Self {
        sqlite_cause(&e).map_or(UndoError::Busy, UndoError::Db)
    }
}

/// Gueltiger Rueckgaengig-Datensatz (Menue-Titel).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchUndoInfo {
    pub preset_name: String,
    pub image_count: usize,
}

/// Ergebnis des Rueckgaengig: Bilder mit wiederhergestelltem Stand, Bilder
/// zurueck auf „kein Edit“ und die vom Batch geschriebenen Begleitdateien,
/// die die App loeschen darf, wenn ihre SHA-256 noch stimmt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UndoOutcome {
    pub restored: Vec<ImageId>,
    pub cleared: Vec<ImageId>,
    pub sidecars_to_delete: Vec<(ImageId, [u8; 32])>,
}

/// Eine gelesene Zielzeile.
struct Target {
    file_name: String,
    is_raw: bool,
    make: Option<String>,
    model: Option<String>,
    focal: Option<f64>,
    /// (state_json, revision, edit_hash, provisional) der vorhandenen
    /// Bearbeitung.
    edit: Option<(String, i64, Vec<u8>, i64)>,
}

fn dedupe(ids: &[ImageId]) -> Vec<ImageId> {
    let mut seen = HashSet::with_capacity(ids.len());
    ids.iter().copied().filter(|i| seen.insert(*i)).collect()
}

fn load_targets(conn: &Connection, ids: &[ImageId]) -> rusqlite::Result<HashMap<ImageId, Target>> {
    let mut out = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(CHUNK) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT i.id, i.file_name, i.format, i.make, i.model, i.focal_len,
                    e.state_json, e.revision, e.edit_hash, e.provisional
             FROM images i LEFT JOIN edits e ON e.image_id = i.id WHERE i.id IN ({marks})"
        );
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(
            params_from_iter(chunk.iter().map(|i| Value::Integer(i.0))),
            |r| {
                let format: Option<String> = r.get(2)?;
                let json: Option<String> = r.get(6)?;
                let edit = match json {
                    Some(j) => Some((j, r.get(7)?, r.get(8)?, r.get(9)?)),
                    None => None,
                };
                Ok((
                    ImageId(r.get(0)?),
                    Target {
                        file_name: r.get(1)?,
                        is_raw: format.is_some_and(|f| f.starts_with("raw:")),
                        make: r.get(3)?,
                        model: r.get(4)?,
                        focal: r.get(5)?,
                        edit,
                    },
                ))
            },
        )?;
        for row in rows {
            let (id, t) = row?;
            out.insert(id, t);
        }
    }
    Ok(out)
}

/// Preset in einer Transaktion auf `ids` anwenden (Spec „Batch-Apply“).
/// Bei `Err` muss der Aufrufer zurueckrollen (es kann schon geschrieben
/// worden sein).
pub fn apply_batch(
    tx: &Connection,
    ids: &[ImageId],
    preset: PresetId,
    groups: &GroupSet,
    now: i64,
) -> Result<BatchOutcome, BatchDbError> {
    __apply_batch_with(tx, ids, preset, groups, now, &|_| {})
}

/// `apply_batch` mit Testhaken zwischen Laden und Schreiben (paralleler
/// Schreiber im Test).
#[doc(hidden)]
pub fn __apply_batch_with(
    tx: &Connection,
    ids: &[ImageId],
    preset: PresetId,
    groups: &GroupSet,
    now: i64,
    between: &dyn Fn(&Connection),
) -> Result<BatchOutcome, BatchDbError> {
    if groups.is_empty() {
        return Err(BatchDbError::NoGroups);
    }
    let row = presets::get(tx, preset)?.ok_or(BatchDbError::PresetUnavailable)?;
    let PresetBodyState::Ok(body) = &row.body else {
        return Err(BatchDbError::PresetUnavailable);
    };
    let ids = dedupe(ids);
    if ids.is_empty() {
        return Ok(BatchOutcome {
            applied: 0,
            revisions: Vec::new(),
        });
    }
    let targets = load_targets(tx, &ids)?;
    let mut bases = Vec::with_capacity(ids.len());
    for id in &ids {
        let t = targets.get(id).ok_or(BatchDbError::Conflict)?;
        let base = match &t.edit {
            Some((json, ..)) => {
                let mut s: ImageEditState =
                    serde_json::from_str(json).map_err(|e| BatchDbError::Invalid {
                        id: *id,
                        file_name: t.file_name.clone(),
                        reason: e.to_string(),
                    })?;
                // Gespeicherter Stand ohne PV = vor H1 (`_fill_process_version`).
                s.adjustments
                    .process_version
                    .get_or_insert(LEGACY_PROCESS_VERSION);
                s
            }
            None => {
                batch_base_without_edit(t.is_raw, t.make.as_deref(), t.model.as_deref(), t.focal)
            }
        };
        bases.push(base);
    }
    let states = batch_states(&bases, &profile_state(body), groups).map_err(|e| match e {
        BatchError::NoGroups => BatchDbError::NoGroups,
        BatchError::Invalid { index, reason } => {
            let id = ids[index];
            BatchDbError::Invalid {
                id,
                file_name: targets[&id].file_name.clone(),
                reason,
            }
        }
    })?;
    between(tx);

    tx.execute("DELETE FROM batch_undo_items", [])?;
    tx.execute("DELETE FROM batch_undo", [])?;
    tx.prepare_cached(
        "INSERT INTO batch_undo (id, preset_name, image_count, created_at) VALUES (1, ?1, ?2, ?3)",
    )?
    .execute(params![
        row.name,
        i64::try_from(ids.len()).unwrap_or(i64::MAX),
        now
    ])?;
    let mut revisions = Vec::with_capacity(ids.len());
    for (id, state) in ids.iter().zip(&states) {
        let t = &targets[id];
        let json = serde_json::to_string(state).map_err(|e| BatchDbError::Db(e.to_string()))?;
        let hash = edit_hash(state);
        let new_revision = match &t.edit {
            Some((_, rev, ..)) => {
                let n = tx
                    .prepare_cached(
                        "UPDATE edits SET state_json = ?2, edit_hash = ?3, revision = revision + 1,
                           updated_at = ?4, provisional = 0
                         WHERE image_id = ?1 AND revision = ?5",
                    )?
                    .execute(params![id.0, json, &hash[..], now, rev])?;
                if n != 1 {
                    return Err(BatchDbError::Conflict);
                }
                rev + 1
            }
            None => {
                // Nach einer geloeschten Zeile hinter deren Revision
                // (Abschluss-Review Nachlauf app-data 1).
                let first = crate::edits::first_revision(tx, *id)?;
                let n = tx
                    .prepare_cached(
                        "INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at,
                           provisional) VALUES (?1, ?2, ?3, ?5, ?4, 0)
                         ON CONFLICT (image_id) DO NOTHING",
                    )?
                    .execute(params![id.0, json, &hash[..], now, first])?;
                if n != 1 {
                    return Err(BatchDbError::Conflict);
                }
                first
            }
        };
        pending::mark(tx, *id, now)?;
        let (prev_state, prev_hash, prev_prov) = match &t.edit {
            Some((json, _, hash, prov)) => {
                (Some(json.as_str()), Some(hash.as_slice()), Some(*prov))
            }
            None => (None, None, None),
        };
        tx.prepare_cached(
            "INSERT INTO batch_undo_items (image_id, prev_state, prev_hash, prev_prov, new_revision,
               new_sidecar_sha256) VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
        )?
        .execute(params![id.0, prev_state, prev_hash, prev_prov, new_revision])?;
        revisions.push((*id, new_revision));
    }
    Ok(BatchOutcome {
        applied: ids.len(),
        revisions,
    })
}

/// Ein Eintrag aus `batch_undo_items`.
struct UndoItem {
    id: ImageId,
    prev_state: Option<String>,
    prev_hash: Option<Vec<u8>>,
    prev_prov: Option<i64>,
    new_sidecar_sha256: Option<Vec<u8>>,
}

/// Datensatz lesen und pruefen: `Some` nur, wenn er gueltig ist.
fn valid_record(conn: &Connection) -> rusqlite::Result<Option<(BatchUndoInfo, Vec<UndoItem>)>> {
    let head: Option<(String, i64)> = conn
        .prepare_cached("SELECT preset_name, image_count FROM batch_undo WHERE id = 1")?
        .query_row([], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((preset_name, count)) = head else {
        return Ok(None);
    };
    // (Item, Revision der edits-Zeile oder None, erwartete Revision)
    let rows: Vec<(UndoItem, Option<i64>, i64)> = conn
        .prepare_cached(
            "SELECT u.image_id, u.prev_state, u.prev_hash, u.prev_prov, u.new_sidecar_sha256,
                    e.revision, u.new_revision
             FROM batch_undo_items u LEFT JOIN edits e ON e.image_id = u.image_id
             ORDER BY u.image_id",
        )?
        .query_map([], |r| {
            Ok((
                UndoItem {
                    id: ImageId(r.get(0)?),
                    prev_state: r.get(1)?,
                    prev_hash: r.get(2)?,
                    prev_prov: r.get(3)?,
                    new_sidecar_sha256: r.get(4)?,
                },
                r.get(5)?,
                r.get(6)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let ok = i64::try_from(rows.len()).is_ok_and(|n| n == count)
        && rows.iter().all(|(_, rev, new)| *rev == Some(*new));
    if !ok {
        return Ok(None);
    }
    Ok(Some((
        BatchUndoInfo {
            preset_name,
            image_count: rows.len(),
        },
        rows.into_iter().map(|(i, ..)| i).collect(),
    )))
}

fn delete_record(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM batch_undo_items", [])?;
    conn.execute("DELETE FROM batch_undo", [])?;
    Ok(())
}

/// Status des Rueckgaengig-Datensatzes (Writer, Ruling 18/19): gueltig →
/// `Some`, sonst `None`; ein ungueltiger Datensatz wird in derselben
/// Transaktion geloescht.
pub fn batch_undo_status(tx: &Connection) -> rusqlite::Result<Option<BatchUndoInfo>> {
    match valid_record(tx)? {
        Some((info, _)) => Ok(Some(info)),
        None => {
            delete_record(tx)?;
            Ok(None)
        }
    }
}

/// Letzte Preset-Anwendung rueckgaengig machen (Spec „Rückgängig der
/// letzten Preset-Anwendung“). Ungueltig bzw. kein Datensatz → `Stale`,
/// nichts geaendert. Bei `Err` rollt der Aufrufer zurueck.
pub fn undo_batch(tx: &Connection, now: i64) -> Result<UndoOutcome, UndoError> {
    let Some((_, items)) = valid_record(tx)? else {
        return Err(UndoError::Stale);
    };
    let mut out = UndoOutcome::default();
    for item in items {
        // Vorlaeufiger Stand (Abschluss-Review R2 catalog 2): ist der
        // Inhalts-Hash inzwischen fertig, ist das Urteil faellig, sonst ginge
        // es verloren (der Hash meldet sich nicht noch einmal). Gemerkter
        // Fingerabdruck → bestaetigt (`provisional = 0`) bzw. verworfen
        // (wie ohne vorherigen Stand, dazu `mismatch`). Ohne Hash bleibt er
        // vorlaeufig; `after_hash` urteilt spaeter.
        let verdict = match item.prev_prov {
            Some(1) => sidecar_sync::stored_verdict(tx, item.id)?,
            _ => None,
        };
        match (item.prev_state, verdict) {
            (Some(_), Some(HashVerdict::Drop)) => {
                clear_item(
                    tx,
                    item.id,
                    item.new_sidecar_sha256.as_deref(),
                    now,
                    &mut out,
                )?;
                sidecar_sync::dropped(tx, item.id)?;
            }
            (Some(prev), verdict) => {
                let prov = match verdict {
                    Some(HashVerdict::Confirm) => {
                        sidecar_sync::forget_provisional(tx, item.id)?;
                        0
                    }
                    _ => item.prev_prov.unwrap_or(0),
                };
                let n = tx
                    .prepare_cached(
                        "UPDATE edits SET state_json = ?2, edit_hash = ?3, provisional = ?4,
                           revision = revision + 1, updated_at = ?5
                         WHERE image_id = ?1",
                    )?
                    .execute(params![item.id.0, prev, item.prev_hash, prov, now])?;
                if n != 1 {
                    return Err(UndoError::Stale);
                }
                pending::mark(tx, item.id, now)?;
                out.restored.push(item.id);
            }
            (None, _) => {
                clear_item(
                    tx,
                    item.id,
                    item.new_sidecar_sha256.as_deref(),
                    now,
                    &mut out,
                )?;
            }
        }
    }
    // Ruling 19: wer `edits`-Zeilen loescht, loescht die `batch_undo_items`
    // des Bildes; hier faellt ohnehin der ganze Datensatz.
    delete_record(tx)?;
    Ok(out)
}

/// Bild zurueck auf „kein Edit“: Zeile weg, offenes `pending_writes`
/// verworfen, die vom Batch geschriebene `.lumen` (`new_sidecar_sha256`)
/// dauerhaft zum Loeschen vorgemerkt (Review Fix-Runde 1: die App loescht
/// spaeter, auch nach einem Absturz).
fn clear_item(
    tx: &Connection,
    id: ImageId,
    new_sidecar_sha256: Option<&[u8]>,
    now: i64,
    out: &mut UndoOutcome,
) -> rusqlite::Result<()> {
    tx.prepare_cached("DELETE FROM edits WHERE image_id = ?1")?
        .execute([id.0])?;
    pending::clear(tx, id)?;
    if let Some(sha) = new_sidecar_sha256.and_then(|s| <[u8; 32]>::try_from(s).ok()) {
        pending::mark_delete(tx, id, &sha, now)?;
        out.sidecars_to_delete.push((id, sha));
    }
    out.cleared.push(id);
    Ok(())
}

/// Begleitdatei geschrieben (Ruling 10b): passt `revision` zu einem Bild des
/// Datensatzes, merkt `new_sidecar_sha256` die geschriebene Datei.
pub(crate) fn note_sidecar(
    tx: &Connection,
    id: ImageId,
    revision: i64,
    sha256: &[u8; 32],
) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "UPDATE batch_undo_items SET new_sidecar_sha256 = ?3
         WHERE image_id = ?1 AND new_revision = ?2",
    )?
    .execute(params![id.0, revision, &sha256[..]])?;
    Ok(())
}
