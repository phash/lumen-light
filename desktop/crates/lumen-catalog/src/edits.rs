//! Bearbeitungen lesen ohne den Schreiber (N7 Task 4, Ruling Preflight
//! C-B1): die Lupe holt Stand, Revision, Edit-Hash und `provisional` ueber
//! `Catalog::read_edit` auf `lumen-catalog-read` und wartet damit nie hinter
//! Import oder Stapel auf dem Writer. Das N6-`load_edit` (Writer, mit
//! Begleitdatei-Signatur) bleibt fuer den Editor.
//!
//! N7 Task 10: Schreiben mit Revision. `upsert` schreibt nur, wenn die
//! erwartete Revision stimmt (`None`/`Some(0)` = es darf noch keine Zeile
//! geben), sonst `EditConflict` und nichts geschrieben (Spec „lumen-catalog
//! im Detail“). Writer-interne Stellen ohne Erwartung (`.lumen`-Uebernahme,
//! externe Aenderung „Datei gewinnt“) nutzen `replace_unchecked`; beide
//! zaehlen `revision` hoch (Ruling 19), setzen `edit_hash`, `updated_at`,
//! `provisional = 0` und lassen die `sidecar_*`-Spalten stehen. Wer eine
//! `edits`-Zeile loescht, loescht in derselben Transaktion die
//! `batch_undo_items` des Bildes (Ruling 19).

use rusqlite::{Connection, OptionalExtension, params};

use lumen_core::edit_state::ImageEditState;

use crate::edit_hash::edit_hash;
use crate::ids::ImageId;

/// Eine Zeile aus `edits`.
#[derive(Clone, Debug, PartialEq)]
pub struct EditRow {
    pub state: ImageEditState,
    pub revision: i64,
    pub edit_hash: [u8; 32],
    pub provisional: bool,
}

/// Liest die `edits`-Zeile des Bildes; `None` ohne Zeile. Ein nicht
/// lesbarer Stand oder Hash ist ein Fehler (`FromSqlConversionFailure`).
pub fn load(conn: &Connection, id: ImageId) -> rusqlite::Result<Option<EditRow>> {
    let row: Option<(String, i64, Vec<u8>, bool)> = conn
        .prepare_cached(
            "SELECT state_json, revision, edit_hash, provisional FROM edits WHERE image_id = ?1",
        )?
        .query_row([id.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()?;
    let Some((json, revision, hash, provisional)) = row else {
        return Ok(None);
    };
    let state: ImageEditState = serde_json::from_str(&json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let edit_hash = <[u8; 32]>::try_from(hash.as_slice()).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Blob, Box::new(e))
    })?;
    Ok(Some(EditRow {
        state,
        revision,
        edit_hash,
        provisional,
    }))
}

/// Erwartete Revision passt nicht; `current_revision` 0 = keine Zeile.
#[derive(Debug, PartialEq, Eq)]
pub struct EditConflict {
    pub current_revision: i64,
}

fn state_json(state: &ImageEditState) -> rusqlite::Result<String> {
    serde_json::to_string(state).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Revision der Zeile, 0 ohne Zeile.
pub fn revision(conn: &Connection, id: ImageId) -> rusqlite::Result<i64> {
    Ok(conn
        .prepare_cached("SELECT revision FROM edits WHERE image_id = ?1")?
        .query_row([id.0], |r| r.get(0))
        .optional()?
        .unwrap_or(0))
}

/// Stand, den eine geschriebene Begleitdatei traegt (Ruling 10,
/// `Catalog::sidecar_written`): Revision und `edit_hash` (A13). Bis zum
/// Nachlauf app-data 1 begann eine neue Zeile nach einer geloeschten wieder
/// bei 1 (Abschluss-Review R2 catalog 1); heute setzt sie die Revision fort
/// (`first_revision`), der Hash bleibt als zweite Sicherung.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EditVersion {
    pub revision: i64,
    pub edit_hash: [u8; 32],
}

impl EditVersion {
    /// Version eines Stands mit dieser Revision.
    pub fn of(revision: i64, state: &ImageEditState) -> EditVersion {
        EditVersion {
            revision,
            edit_hash: edit_hash(state),
        }
    }
}

/// Revision und `edit_hash` der Zeile; `None` ohne Zeile.
pub fn version(conn: &Connection, id: ImageId) -> rusqlite::Result<Option<EditVersion>> {
    let row: Option<(i64, Vec<u8>)> = conn
        .prepare_cached("SELECT revision, edit_hash FROM edits WHERE image_id = ?1")?
        .query_row([id.0], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((revision, hash)) = row else {
        return Ok(None);
    };
    let edit_hash = <[u8; 32]>::try_from(hash.as_slice()).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Blob, Box::new(e))
    })?;
    Ok(Some(EditVersion {
        revision,
        edit_hash,
    }))
}

/// Revision einer neuen Zeile: 1, nach einer geloeschten Zeile deren
/// Revision + 1 (`edit_revision_floor`, Abschluss-Review Nachlauf app-data 1:
/// Revisionen je Bild bleiben monoton, keine Wiederholung nach Rueckgaengig).
/// Ein Katalog von einem frueheren Stand dieses Branches (Schema 2 ohne
/// die Tabelle) beginnt wie bisher bei 1, statt jedes Speichern scheitern
/// zu lassen.
pub(crate) fn first_revision(conn: &Connection, id: ImageId) -> rusqlite::Result<i64> {
    let mut stmt =
        match conn.prepare_cached("SELECT revision FROM edit_revision_floor WHERE image_id = ?1") {
            Ok(s) => s,
            Err(rusqlite::Error::SqliteFailure(_, Some(m))) if m.starts_with("no such table") => {
                return Ok(1);
            }
            Err(e) => return Err(e),
        };
    let floor: Option<i64> = stmt.query_row([id.0], |r| r.get(0)).optional()?;
    Ok(floor.unwrap_or(0) + 1)
}

/// Speichern mit erwarteter Revision (in der Transaktion des Aufrufers):
/// passt sie (`None` bzw. `Some(0)` = keine Zeile), wird geschrieben und die
/// neue Revision geliefert (neue Zeile `first_revision`, sonst + 1); sonst
/// `Err(EditConflict)` ohne Schreiben. Aeusseres `Err` = SQLite.
pub fn upsert(
    tx: &Connection,
    id: ImageId,
    state: &ImageEditState,
    at: i64,
    expected: Option<i64>,
) -> rusqlite::Result<Result<i64, EditConflict>> {
    let current = revision(tx, id)?;
    if expected.unwrap_or(0) != current {
        return Ok(Err(EditConflict {
            current_revision: current,
        }));
    }
    let json = state_json(state)?;
    let hash = edit_hash(state);
    if current == 0 {
        let first = first_revision(tx, id)?;
        tx.prepare_cached(
            "INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at, provisional)
             VALUES (?1, ?2, ?3, ?5, ?4, 0)",
        )?
        .execute(params![id.0, json, &hash[..], at, first])?;
        return Ok(Ok(first));
    }
    let n = tx
        .prepare_cached(
            "UPDATE edits SET state_json = ?2, edit_hash = ?3, revision = revision + 1,
               updated_at = ?4, provisional = 0
             WHERE image_id = ?1 AND revision = ?5",
        )?
        .execute(params![id.0, json, &hash[..], at, current])?;
    debug_assert_eq!(n, 1);
    Ok(Ok(current + 1))
}

/// Ersetzen ohne Erwartung (Writer-intern): neue Zeile mit
/// `first_revision`, sonst + 1. Liefert die neue Revision.
pub fn replace_unchecked(
    tx: &Connection,
    id: ImageId,
    state: &ImageEditState,
    at: i64,
) -> rusqlite::Result<i64> {
    let json = state_json(state)?;
    let hash = edit_hash(state);
    let first = first_revision(tx, id)?;
    tx.prepare_cached(
        "INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at, provisional)
         VALUES (?1, ?2, ?3, ?5, ?4, 0)
         ON CONFLICT (image_id) DO UPDATE SET
           state_json = excluded.state_json,
           edit_hash = excluded.edit_hash,
           revision = edits.revision + 1,
           updated_at = excluded.updated_at,
           provisional = 0
         RETURNING revision",
    )?
    .query_row(params![id.0, json, &hash[..], at, first], |r| r.get(0))
}
