//! Bearbeitungen lesen ohne den Schreiber (N7 Task 4, Ruling Preflight
//! C-B1): die Lupe holt Stand, Revision, Edit-Hash und `provisional` ueber
//! `Catalog::read_edit` auf `lumen-catalog-read` und wartet damit nie hinter
//! Import oder Stapel auf dem Writer. Das N6-`load_edit` (Writer, mit
//! Begleitdatei-Signatur) bleibt fuer den Editor.

use rusqlite::{Connection, OptionalExtension};

use lumen_core::edit_state::ImageEditState;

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
