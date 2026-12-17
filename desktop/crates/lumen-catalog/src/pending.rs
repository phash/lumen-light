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
//! XMP-Eintraege (`kind = 'xmp'`, Task 19): je Bild bei jeder
//! Meta-Aenderung (nur bei `import.xmp_write`, nie auf Karten-Volumes, A47),
//! `created_at` = letzte Aenderung (Entprellung 2 s). Der Writer reicht
//! faellige Eintraege eingehaengter, nicht fehlender Bilder an den Pool
//! (`xmp::run_write`); offline bleiben sie liegen und laufen, sobald das
//! Volume zurueck ist. Ausschalten loescht alle (A74).

use std::collections::HashSet;
use std::path::PathBuf;

use lumen_core::edit_state::ImageEditState;
use lumen_sidecar::DiskState;
use rusqlite::{Connection, OptionalExtension, params};

use crate::edits::EditVersion;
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
    /// Nur diese Bilder (N7 Task 11: nach Batch und Rueckgaengig).
    Images(HashSet<ImageId>),
}

impl Scope {
    fn covers(&self, id: ImageId, volume: VolumeId, rel: &str) -> bool {
        match self {
            Scope::All => true,
            Scope::Volumes(v) => v.contains(&volume),
            Scope::Subtree(v, top) => *v == volume && under(rel, top),
            Scope::Images(ids) => ids.contains(&id),
        }
    }
}

/// Ein liegengebliebener Begleitdatei-Auftrag: Bild, Foto-Pfad, Katalog-
/// Stand und dessen Version (Revision + `edit_hash`, Ruling 10,
/// `Catalog::sidecar_written`).
pub type PendingSidecar = (ImageId, PathBuf, ImageEditState, EditVersion);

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
/// Eintrag weg, `sidecar_state='ok'` (in der Transaktion des Aufrufers).
/// `true` = Zustand geaendert.
pub(crate) fn written(
    tx: &Connection,
    id: ImageId,
    sig: &DiskState,
    saved_at: &str,
) -> rusqlite::Result<bool> {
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
    clear(tx, id)?;
    let changed = tx
        .prepare_cached(
            "UPDATE images SET sidecar_state = 'ok' WHERE id = ?1 AND sidecar_state <> 'ok'",
        )?
        .execute([id.0])?
        > 0;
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
/// fehlende Fotos) mit Pfad, Katalog-Stand und dessen Revision; zaehlt ihre
/// Versuche hoch.
/// Eintraege, die nie geschrieben werden duerfen (Karte, neuere/unlesbare
/// Datei, keine Bearbeitung mehr), werden entfernt.
pub(crate) fn retry(
    conn: &Connection,
    scope: &Scope,
    online: &dyn Fn(VolumeId) -> bool,
) -> rusqlite::Result<Vec<PendingSidecar>> {
    struct Row {
        id: ImageId,
        volume: VolumeId,
        is_card: bool,
        state: String,
        missing: bool,
        path: PathBuf,
        rel: String,
        json: Option<String>,
        version: Option<(i64, Vec<u8>)>,
    }
    let rows: Vec<Row> = conn
        .prepare_cached(
            "SELECT p.image_id, v.id, v.is_card, i.sidecar_state, i.missing, v.last_mount_path,
                    f.rel_path, i.file_name, e.state_json, e.revision, e.edit_hash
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
                version: match (
                    r.get::<_, Option<i64>>(9)?,
                    r.get::<_, Option<Vec<u8>>>(10)?,
                ) {
                    (Some(rev), Some(hash)) => Some((rev, hash)),
                    _ => None,
                },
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
        let version = row.version.as_ref().and_then(|(rev, hash)| {
            <[u8; 32]>::try_from(hash.as_slice())
                .ok()
                .map(|edit_hash| EditVersion {
                    revision: *rev,
                    edit_hash,
                })
        });
        let Some((state, version)) = state.zip(version).filter(|_| !never) else {
            clear(&tx, row.id)?;
            continue;
        };
        if !scope.covers(row.id, row.volume, &row.rel) || !online(row.volume) || row.missing {
            continue;
        }
        tx.prepare_cached(
            "UPDATE pending_writes SET attempts = attempts + 1 WHERE image_id = ?1 AND kind = 'sidecar'",
        )?
        .execute([row.id.0])?;
        out.push((row.id, row.path, state, version));
    }
    tx.commit()?;
    Ok(out)
}

// ------------------------------------------------------------ Loeschungen (N7 Task 11)
//
// Je Bild eine Vormerkung je Datei (SHA-256): eine spaete Meldung einer
// anderen ueberholten Datei verdraengt die offene Vormerkung der Batch-Datei
// nicht (Abschluss-Review Nachlauf 2 catalog 3).
//
// Entfernen (O2 = a) loescht die Zeilen per Kaskade nicht ersatzlos: der
// Trigger `images_keep_pending_delete` (Migration 002) legt sie nach Ort in
// `removed_pending_deletes` ab, `images_adopt_pending_delete` gibt sie einem
// neu importierten Bild an demselben Ort zurueck (Abschluss-Review Nachlauf
// catalog 3). Wanderte die Datei mit ihrem Ordner (verschoben, umbenannt),
// findet `delete_pending_or_adopt` sie ueber ihre SHA-256. Ohne Bild sendet
// niemand die Loeschung; die Sperre wirkt erst wieder mit dem neuen Bild.
// Nie wieder gefundene Zeilen verfallen beim sauberen Schliessen
// (`expire_removed_deletes`, Nachlauf 2 catalog 1).

/// Vormerkungen entfernter Bilder (`removed_pending_deletes`) verfallen so
/// lange nach dem Entfernen (beim sauberen Schliessen). Danach koennte ein
/// neuer Import des Fotos die rueckgaengig gemachte Batch-Datei wieder
/// uebernehmen; nach 90 Tagen ist das hingenommen.
pub const REMOVED_DELETE_TTL_MS: i64 = 90 * 86_400_000;

/// Vorgemerkte Loeschung einer veralteten Begleitdatei (Rueckgaengig eines
/// Batch, dieselbe Transaktion). Andere Vormerkungen des Bildes bleiben.
pub(crate) fn mark_delete(
    conn: &Connection,
    id: ImageId,
    sha256: &[u8; 32],
    now: i64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO pending_deletes (image_id, sha256, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (image_id, sha256) DO NOTHING",
    )?
    .execute(params![id.0, &sha256[..], now])?;
    Ok(())
}

/// Loeschung erledigt (nur mit genau dieser SHA-256).
pub(crate) fn delete_done(
    conn: &Connection,
    id: ImageId,
    sha256: &[u8; 32],
) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM pending_deletes WHERE image_id = ?1 AND sha256 = ?2")?
        .execute(params![id.0, &sha256[..]])?;
    Ok(())
}

/// Ist die Datei mit dieser SHA-256 zum Loeschen vorgemerkt? Dann darf der
/// Abgleich sie nicht uebernehmen.
pub(crate) fn delete_pending(
    conn: &Connection,
    id: ImageId,
    sha256: &[u8; 32],
) -> rusqlite::Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM pending_deletes WHERE image_id = ?1 AND sha256 = ?2")?
        .query_row(params![id.0, &sha256[..]], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Wie `delete_pending`; sonst eine Vormerkung eines entfernten Bildes mit
/// genau dieser SHA-256 (Datei wanderte mit ihrem Ordner) diesem Bild
/// geben (Abschluss-Review Nachlauf 2 catalog 1). `true` = gesperrt.
pub(crate) fn delete_pending_or_adopt(
    conn: &Connection,
    id: ImageId,
    sha256: &[u8; 32],
) -> rusqlite::Result<bool> {
    if delete_pending(conn, id, sha256)? {
        return Ok(true);
    }
    let n = conn
        .prepare_cached(
            "INSERT INTO pending_deletes (image_id, sha256, created_at)
             SELECT ?1, sha256, min(created_at) FROM removed_pending_deletes WHERE sha256 = ?2
             GROUP BY sha256",
        )?
        .execute(params![id.0, &sha256[..]])?;
    if n == 0 {
        return Ok(false);
    }
    conn.prepare_cached("DELETE FROM removed_pending_deletes WHERE sha256 = ?1")?
        .execute([&sha256[..]])?;
    Ok(true)
}

/// Vormerkungen entfernter Bilder, die vor `REMOVED_DELETE_TTL_MS` entfernt
/// wurden, verwerfen (beim sauberen Schliessen). Liefert die Zahl.
pub(crate) fn expire_removed_deletes(conn: &Connection, now: i64) -> rusqlite::Result<usize> {
    conn.prepare_cached("DELETE FROM removed_pending_deletes WHERE removed_at <= ?1")?
        .execute([now.saturating_sub(REMOVED_DELETE_TTL_MS)])
}

/// Ein Loesch-Auftrag: Bild, Foto-Pfad, SHA-256, Karten-Volume.
pub type PendingDelete = (ImageId, PathBuf, [u8; 32], bool);

/// Vorgemerkte Loeschungen im Bereich auf eingehaengten Volumes.
pub(crate) fn retry_deletes(
    conn: &Connection,
    scope: &Scope,
    online: &dyn Fn(VolumeId) -> bool,
) -> rusqlite::Result<Vec<PendingDelete>> {
    let mut st = conn.prepare_cached(
        "SELECT d.image_id, v.id, v.is_card, v.last_mount_path, f.rel_path, i.file_name, d.sha256
         FROM pending_deletes d JOIN images i ON i.id = d.image_id
         JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
         ORDER BY d.image_id, d.sha256",
    )?;
    let rows = st.query_map([], |r| {
        let mount: String = r.get(3)?;
        let rel: String = r.get(4)?;
        let name: String = r.get(5)?;
        let mut path = ordner_pfad(&mount, &rel);
        path.push(name);
        let sha: Vec<u8> = r.get(6)?;
        Ok((
            ImageId(r.get(0)?),
            VolumeId(r.get(1)?),
            r.get::<_, bool>(2)?,
            rel,
            path,
            sha,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, volume, card, rel, path, sha) = row?;
        let Ok(sha) = <[u8; 32]>::try_from(sha.as_slice()) else {
            continue;
        };
        if scope.covers(id, volume, &rel) && online(volume) {
            out.push((id, path, sha, card));
        }
    }
    Ok(out)
}

/// Pfad und Karten-Flag eines Bildes.
pub(crate) fn image_place(
    conn: &Connection,
    id: ImageId,
) -> rusqlite::Result<Option<(PathBuf, bool)>> {
    conn.prepare_cached(
        "SELECT v.last_mount_path, f.rel_path, i.file_name, v.is_card FROM images i
         JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id WHERE i.id = ?1",
    )?
    .query_row([id.0], |r| {
        let mount: String = r.get(0)?;
        let rel: String = r.get(1)?;
        let name: String = r.get(2)?;
        let mut p = ordner_pfad(&mount, &rel);
        p.push(name);
        Ok((p, r.get::<_, bool>(3)?))
    })
    .optional()
}

// ------------------------------------------------------------ XMP (Task 19)

/// XMP-Auftrag fuer diese Bilder anlegen bzw. die Entprellung neu starten
/// (`created_at = now`); nie fuer Bilder auf Karten-Volumes (A47).
/// Neue Aenderung = neuer Auftrag: der Versuchszaehler beginnt von vorn
/// (CATB-8).
pub(crate) fn mark_xmp(conn: &Connection, ids: &[ImageId], now: i64) -> rusqlite::Result<()> {
    let mut st = conn.prepare_cached(
        "INSERT INTO pending_writes (image_id, kind, created_at)
         SELECT i.id, 'xmp', ?2 FROM images i
         JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
         WHERE i.id = ?1 AND v.is_card = 0
         ON CONFLICT (image_id, kind) DO UPDATE SET created_at = excluded.created_at,
           attempts = 0",
    )?;
    for id in ids {
        st.execute(params![id.0, now])?;
    }
    Ok(())
}

/// Alle XMP-Auftraege verwerfen (Einstellung aus, A74).
pub(crate) fn clear_all_xmp(conn: &Connection) -> rusqlite::Result<usize> {
    conn.prepare_cached("DELETE FROM pending_writes WHERE kind = 'xmp'")?
        .execute([])
}

/// Auftrag erledigt bzw. verworfen — nur, wenn seit dem Einreihen keine
/// neuere Aenderung kam (`created_at` unveraendert).
pub(crate) fn xmp_done(conn: &Connection, id: ImageId, created_at: i64) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "DELETE FROM pending_writes WHERE image_id = ?1 AND kind = 'xmp' AND created_at = ?2",
    )?
    .execute(params![id.0, created_at])?;
    Ok(())
}

/// Voruebergehend gescheitert: spaeter erneut (Entprellung ab jetzt), nach
/// `XMP_MAX_ATTEMPTS` Versuchen verworfen. `true` = verworfen.
pub(crate) fn xmp_retry_later(
    conn: &Connection,
    id: ImageId,
    created_at: i64,
    now: i64,
) -> rusqlite::Result<bool> {
    let attempts: Option<i64> = conn
        .prepare_cached(
            "SELECT attempts FROM pending_writes
             WHERE image_id = ?1 AND kind = 'xmp' AND created_at = ?2",
        )?
        .query_row(params![id.0, created_at], |r| r.get(0))
        .optional()?;
    match attempts {
        Some(a) if a >= crate::xmp::XMP_MAX_ATTEMPTS => {
            xmp_done(conn, id, created_at)?;
            Ok(true)
        }
        Some(_) => {
            conn.prepare_cached(
                "UPDATE pending_writes SET created_at = ?3
                 WHERE image_id = ?1 AND kind = 'xmp' AND created_at = ?2",
            )?
            .execute(params![id.0, created_at, now])?;
            Ok(false)
        }
        None => Ok(false),
    }
}

/// Ein XMP-Auftrag mit allem, was der Writer zum Einreihen braucht.
#[derive(Clone, Debug)]
pub(crate) struct XmpEntry {
    pub id: ImageId,
    pub created_at: i64,
    pub volume: VolumeId,
    pub is_card: bool,
    pub missing: bool,
    pub photo: PathBuf,
    pub rating: u8,
    pub flag: String,
    pub label: Option<String>,
}

/// Alle XMP-Auftraege.
pub(crate) fn xmp_entries(conn: &Connection) -> rusqlite::Result<Vec<XmpEntry>> {
    conn.prepare_cached(
        "SELECT p.image_id, p.created_at, v.id, v.is_card, i.missing, v.last_mount_path,
                f.rel_path, i.file_name, i.rating, i.flag, i.color_label
         FROM pending_writes p JOIN images i ON i.id = p.image_id
         JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
         WHERE p.kind = 'xmp' ORDER BY p.created_at, p.image_id",
    )?
    .query_map([], |r| {
        let mount: String = r.get(5)?;
        let rel: String = r.get(6)?;
        let name: String = r.get(7)?;
        let mut photo = ordner_pfad(&mount, &rel);
        photo.push(name);
        let rating: i64 = r.get(8)?;
        Ok(XmpEntry {
            id: ImageId(r.get(0)?),
            created_at: r.get(1)?,
            volume: VolumeId(r.get(2)?),
            is_card: r.get(3)?,
            missing: r.get(4)?,
            photo,
            rating: u8::try_from(rating.clamp(0, 5)).unwrap_or(0),
            flag: r.get(9)?,
            label: r.get(10)?,
        })
    })?
    .collect()
}

/// Versuch zaehlen (beim Einreihen).
pub(crate) fn xmp_attempt(conn: &Connection, id: ImageId) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE pending_writes SET attempts = attempts + 1 WHERE image_id = ?1 AND kind = 'xmp'",
    )?
    .execute([id.0])?;
    Ok(())
}

/// Ziele eines XMP-Abgleichs: eingehaengt (laut `online`), nicht fehlend.
pub(crate) fn xmp_targets(
    conn: &Connection,
    ids: &[ImageId],
    online: &dyn Fn(VolumeId) -> bool,
) -> rusqlite::Result<Vec<crate::xmp::XmpTarget>> {
    let mut st = conn.prepare_cached(
        "SELECT v.id, v.last_mount_path, f.rel_path, i.file_name, i.xmp_name, i.xmp_mtime_ns
         FROM images i JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
         WHERE i.id = ?1 AND i.missing = 0",
    )?;
    let mut out = Vec::new();
    for id in ids {
        let row = st
            .query_row([id.0], |r| {
                let mount: String = r.get(1)?;
                let rel: String = r.get(2)?;
                let name: String = r.get(3)?;
                let xn: Option<String> = r.get(4)?;
                let xm: Option<i64> = r.get(5)?;
                let mut photo = ordner_pfad(&mount, &rel);
                photo.push(name);
                Ok((
                    VolumeId(r.get(0)?),
                    crate::xmp::XmpTarget {
                        id: *id,
                        photo,
                        known: xn.zip(xm),
                    },
                ))
            })
            .optional()?;
        if let Some((v, t)) = row
            && online(v)
        {
            out.push(t);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn katalog(name: &str) -> (std::path::PathBuf, Connection) {
        let d = std::env::temp_dir().join(format!("lumen-pending-u-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let paths = crate::db::CatalogPaths {
            data_dir: d.join("data"),
            cache_dir: d.join("cache"),
        };
        let (conn, _) = crate::db::open_db(&paths, 0).unwrap();
        conn.execute_batch(
            "INSERT INTO volumes (id, kind, identity, last_mount_path, last_seen_at)
               VALUES (1, 'fixed', 'path:/', '/', 0);
             INSERT INTO folders (id, volume_id, rel_path) VALUES (1, 1, '');
             INSERT INTO images (id, folder_id, file_name, name_key, size, mtime_ns, sort_time,
               imported_at) VALUES (1, 1, 'A.NEF', x'41', 1, 0, 0, 0);",
        )
        .unwrap();
        (d, conn)
    }

    /// CATB-8: eine neue Aenderung setzt den Versuchszaehler zurueck; ein
    /// spaeterer voruebergehender Fehler verwirft den Auftrag nicht sofort.
    #[test]
    fn neue_aenderung_setzt_versuche_zurueck() {
        let (d, conn) = katalog("versuche");
        let id = ImageId(1);
        mark_xmp(&conn, &[id], 10).unwrap();
        for _ in 0..crate::xmp::XMP_MAX_ATTEMPTS {
            xmp_attempt(&conn, id).unwrap();
        }
        mark_xmp(&conn, &[id], 20).unwrap();
        xmp_attempt(&conn, id).unwrap();
        assert!(!xmp_retry_later(&conn, id, 20, 30).unwrap());
        let n: i64 = conn
            .query_row(
                "SELECT count(*) FROM pending_writes WHERE kind = 'xmp'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
        drop(conn);
        let _ = std::fs::remove_dir_all(d);
    }
}
