//! `pending_writes` fuer Begleitdateien (Spec „Begleitdatei `.lumen` und
//! Katalog“, „Offline-Volume“): Schreibvorgaenge, die die App nicht
//! ausfuehren konnte (Volume offline, Datei gescheitert, Katalog gewinnt
//! gegen eine fremde Aenderung), warten hier auf den Neuversuch.
//!
//! - Nie fuer Bilder auf Karten-Volumes (A47) und nie, wenn die Datei aus
//!   einer neueren Version stammt oder nicht lesbar ist (`sidecar_state`
//!   `newer`/`unreadable`: N3 schreibt dort nie).
//! - Neuversuch (`retry`): beim Start (erste Volume-Meldung nach dem
//!   Oeffnen), wenn ein Volume eingehaengt wird, bei `Catalog::reconcile`
//!   (Fokus, Neu einlesen). Eintraege offline liegender Volumes bleiben
//!   liegen. Ergebnis: `CatalogEvent::PendingWrites`; die App schreibt ueber
//!   `lumen-io` und meldet `sidecar_written` bzw. `sidecar_failed`.
//!
//! XMP-Eintraege (`kind = 'xmp'`) kommen mit Task 19.

use std::path::PathBuf;

use lumen_core::edit_state::ImageEditState;
use lumen_sidecar::DiskState;
use rusqlite::{Connection, OptionalExtension, params};

use crate::ids::{FolderId, ImageId, VolumeId};
use crate::jobs::under;
use crate::query::ordner_pfad;

/// Anlass eines Abgleichs: Neuversuch der `pending_writes` (Task 9), danach
/// Auflisten und Diff (Task 18, `reconcile`, siehe `Catalog::reconcile`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReconcileReason {
    /// Nach dem Oeffnen. Der Katalog macht den Neuversuch selbst nach der
    /// ersten Volume-Meldung; `reconcile(Start)` der App tut daher nichts
    /// (kein doppeltes `PendingWrites`). Vor der ersten Volume-Meldung
    /// beantwortet der Katalog keinen Abgleich (nichts gilt als eingehaengt).
    Start,
    /// Fenster bekommt den Fokus: Neuversuch auf allen eingehaengten
    /// Volumes; Auflisten nur fuer Wurzeln ohne gesunden Watcher, hoechstens
    /// alle 60 s (A29, `reconcile::focus_due`).
    Focus,
    /// Volume wurde eingehaengt (der Katalog macht das selbst bei jedem
    /// Wechsel offline → online).
    VolumeOnline(VolumeId),
    /// Ordner neu einlesen (Teilbaum).
    Rescan(FolderId),
}

/// Welche Eintraege ein Neuversuch betrachtet.
#[derive(Clone, Debug)]
pub(crate) enum Scope {
    All,
    Volumes(Vec<VolumeId>),
    Subtree(VolumeId, String),
}

impl Scope {
    fn covers(&self, volume: VolumeId, rel: &str) -> bool {
        match self {
            Scope::All => true,
            Scope::Volumes(v) => v.contains(&volume),
            Scope::Subtree(v, top) => *v == volume && under(rel, top),
        }
    }
}

/// Darf fuer dieses Bild ein Eintrag entstehen? (`None` = Bild unbekannt.)
fn eligible(conn: &Connection, id: ImageId) -> rusqlite::Result<bool> {
    let row: Option<(bool, String)> = conn
        .prepare_cached(
            "SELECT v.is_card, i.sidecar_state FROM images i
             JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
             WHERE i.id = ?1",
        )?
        .query_row([id.0], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(row.is_some_and(|(card, state)| !card && state != "newer" && state != "unreadable"))
}

/// Eintrag anlegen bzw. Versuche hochzaehlen (wenn erlaubt). `true` =
/// Eintrag vorhanden.
pub(crate) fn mark(conn: &Connection, id: ImageId, now: i64) -> rusqlite::Result<bool> {
    if !eligible(conn, id)? {
        return Ok(false);
    }
    conn.prepare_cached(
        "INSERT INTO pending_writes (image_id, kind, created_at) VALUES (?1, 'sidecar', ?2)
         ON CONFLICT (image_id, kind) DO NOTHING",
    )?
    .execute(params![id.0, now])?;
    Ok(true)
}

/// Schreiben gescheitert (`Catalog::sidecar_failed`): Eintrag anlegen,
/// Versuche zaehlen.
pub(crate) fn failed(conn: &Connection, id: ImageId, now: i64) -> rusqlite::Result<bool> {
    if !eligible(conn, id)? {
        return Ok(false);
    }
    conn.prepare_cached(
        "INSERT INTO pending_writes (image_id, kind, created_at, attempts) VALUES (?1, 'sidecar', ?2, 1)
         ON CONFLICT (image_id, kind) DO UPDATE SET attempts = attempts + 1",
    )?
    .execute(params![id.0, now])?;
    Ok(true)
}

/// Eintrag entfernen.
pub(crate) fn clear(conn: &Connection, id: ImageId) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM pending_writes WHERE image_id = ?1 AND kind = 'sidecar'")?
        .execute([id.0])?;
    Ok(())
}

/// Erfolgreich geschrieben (`Catalog::sidecar_written`): Signatur merken,
/// Eintrag weg, `sidecar_state='ok'`. `true` = Zustand geaendert.
pub(crate) fn written(
    conn: &Connection,
    id: ImageId,
    sig: &DiskState,
    saved_at: &str,
) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let mtime = sig.mtime.and_then(|t| {
        t.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_nanos()).ok())
    });
    tx.prepare_cached(
        "UPDATE edits SET sidecar_saved_at = ?2, sidecar_len = ?3, sidecar_mtime_ns = ?4,
           sidecar_sha256 = ?5 WHERE image_id = ?1",
    )?
    .execute(params![
        id.0,
        saved_at,
        i64::try_from(sig.len).unwrap_or(i64::MAX),
        mtime,
        &sig.sha256[..]
    ])?;
    clear(&tx, id)?;
    let changed = tx
        .prepare_cached(
            "UPDATE images SET sidecar_state = 'ok' WHERE id = ?1 AND sidecar_state <> 'ok'",
        )?
        .execute([id.0])?
        > 0;
    tx.commit()?;
    Ok(changed)
}

/// Volume eines Bildes.
pub(crate) fn image_volume(conn: &Connection, id: ImageId) -> rusqlite::Result<Option<VolumeId>> {
    conn.prepare_cached(
        "SELECT f.volume_id FROM images i JOIN folders f ON f.id = i.folder_id WHERE i.id = ?1",
    )?
    .query_row([id.0], |r| Ok(VolumeId(r.get(0)?)))
    .optional()
}

/// Absoluter Pfad eines Bildes (letzter Einhaengepunkt).
pub(crate) fn image_path(conn: &Connection, id: ImageId) -> rusqlite::Result<Option<PathBuf>> {
    conn.prepare_cached(
        "SELECT v.last_mount_path, f.rel_path, i.file_name FROM images i
         JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id WHERE i.id = ?1",
    )?
    .query_row([id.0], |r| {
        let mount: String = r.get(0)?;
        let rel: String = r.get(1)?;
        let name: String = r.get(2)?;
        let mut p = ordner_pfad(&mount, &rel);
        p.push(name);
        Ok(p)
    })
    .optional()
}

/// Neuversuch: Eintraege im Bereich auf eingehaengten Volumes (ohne
/// fehlende Fotos) mit Pfad und Katalog-Stand; zaehlt ihre Versuche hoch.
/// Eintraege, die nie geschrieben werden duerfen (Karte, neuere/unlesbare
/// Datei, keine Bearbeitung mehr), werden entfernt.
pub(crate) fn retry(
    conn: &Connection,
    scope: &Scope,
    online: &dyn Fn(VolumeId) -> bool,
) -> rusqlite::Result<Vec<(ImageId, PathBuf, ImageEditState)>> {
    struct Row {
        id: ImageId,
        volume: VolumeId,
        is_card: bool,
        state: String,
        missing: bool,
        path: PathBuf,
        rel: String,
        json: Option<String>,
    }
    let rows: Vec<Row> = conn
        .prepare_cached(
            "SELECT p.image_id, v.id, v.is_card, i.sidecar_state, i.missing, v.last_mount_path,
                    f.rel_path, i.file_name, e.state_json
             FROM pending_writes p JOIN images i ON i.id = p.image_id
             JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
             LEFT JOIN edits e ON e.image_id = p.image_id
             WHERE p.kind = 'sidecar' ORDER BY p.image_id",
        )?
        .query_map([], |r| {
            let mount: String = r.get(5)?;
            let rel: String = r.get(6)?;
            let name: String = r.get(7)?;
            let mut path = ordner_pfad(&mount, &rel);
            path.push(name);
            Ok(Row {
                id: ImageId(r.get(0)?),
                volume: VolumeId(r.get(1)?),
                is_card: r.get(2)?,
                state: r.get(3)?,
                missing: r.get(4)?,
                path,
                rel,
                json: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let tx = conn.unchecked_transaction()?;
    let mut out = Vec::new();
    for row in rows {
        let state: Option<ImageEditState> = row
            .json
            .as_deref()
            .and_then(|j| serde_json::from_str(j).ok());
        let never = row.is_card || row.state == "newer" || row.state == "unreadable";
        let Some(state) = state.filter(|_| !never) else {
            clear(&tx, row.id)?;
            continue;
        };
        if !scope.covers(row.volume, &row.rel) || !online(row.volume) || row.missing {
            continue;
        }
        tx.prepare_cached(
            "UPDATE pending_writes SET attempts = attempts + 1 WHERE image_id = ?1 AND kind = 'sidecar'",
        )?
        .execute([row.id.0])?;
        out.push((row.id, row.path, state));
    }
    tx.commit()?;
    Ok(out)
}
