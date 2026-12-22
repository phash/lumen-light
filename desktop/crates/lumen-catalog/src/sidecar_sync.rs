//! Begleitdatei `.lumen` ↔ Katalog (Spec „Begleitdatei `.lumen` und
//! Katalog“). Der Katalog ist zur Laufzeit die Quelle der Bearbeitung, die
//! Begleitdatei die portable Kopie; geschrieben wird sie nur von der App
//! (`lumen-io`), nie vom Katalog.
//!
//! - Import (Phase 2, Pool): `read_for_import` → `classify` (Tabelle „Import
//!   (Phase 2)“); der Writer wendet das Ergebnis mit `apply` an.
//! - Nach dem Hash: `after_hash` (Fingerabdruck der Begleitdatei gegen den
//!   Inhalts-Hash); die Begleitdatei wird dafuer auf `lumen-sidecar` neu
//!   gelesen, nur wenn sie noch dieselben Bytes hat wie bei der Uebernahme.
//! - Externe Aenderung (`check`, spaeter Watcher/Fokus): gemerkte Signatur ≠
//!   Datei → `external_change` (neuerer `savedAt` gewinnt, sonst Katalog →
//!   `pending_writes`); eigene Schreibvorgaenge (`OwnWrites`) zaehlen nicht.
//! - Ausweichordner: `index_fallback` einmal je Import.
//! - Waisen (A19): `.lumen` ohne Foto → Zuordnung ueber den Fingerabdruck zu
//!   einem Bild ohne Bearbeitung mit bekanntem Inhalts-Hash; die Waise wird
//!   nie geloescht.
//!
//! Alle Datei-Lesevorgaenge ausser Phase 2 laufen auf dem Thread
//! `lumen-sidecar` (`run`), nie auf dem Writer oder der UI; dort laeuft auch
//! der XMP-Abgleich (`SidecarTask::CheckXmp`, Task 19, `xmp::check`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, UNIX_EPOCH};

use lumen_core::edit_state::ImageEditState;
use lumen_sidecar::{
    DiskState, Loaded, Location, MAX_SIDECAR_BYTES, beside_path, fallback_path,
    parse_rfc3339_millis,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::ids::ImageId;
use crate::jobs::Jobs;
use crate::own_writes::OwnWrites;
use crate::writer::CatalogCmd;

/// Ergebnis des Lesens einer Begleitdatei beim Import bzw. Abgleich.
/// `Take` traegt den Stand (gross, entsteht einmal je Bild und wird sofort
/// angewandt; ein `Box` waere nur Laerm an jeder Musterstelle, wie
/// `lumen_sidecar::Parsed`).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum ImportSidecar {
    /// Keine Begleitdatei.
    None,
    /// Gelesen, `image.size` = Dateigroesse: uebernehmen. `fingerprint` =
    /// `image.fingerprint` der Datei (Pruefung gegen den Inhalts-Hash).
    Take {
        state: ImageEditState,
        sig: DiskState,
        saved_at: String,
        fingerprint: [u8; 32],
    },
    /// Gelesen, Groesse verschieden: anderes Bild (N3).
    Mismatch,
    /// Aus einer neueren Lumen-Version: nie anfassen.
    Newer,
    /// Kaputt: beim ersten Speichern N3-Regel (`.bak`, dann neu).
    Corrupt,
    /// E/A-Fehler, keine regulaere Datei, zu gross: wie `Newer`.
    Unreadable,
}

impl ImportSidecar {
    /// Wert fuer `images.sidecar_state`.
    fn state_sql(&self) -> &'static str {
        match self {
            ImportSidecar::None => "none",
            ImportSidecar::Take { .. } => "ok",
            ImportSidecar::Mismatch => "mismatch",
            ImportSidecar::Newer => "newer",
            ImportSidecar::Corrupt => "corrupt",
            ImportSidecar::Unreadable => "unreadable",
        }
    }
}

/// Tabelle „Import (Phase 2)“ der Spec.
pub fn classify(loaded: &Loaded, file_size: u64) -> ImportSidecar {
    match loaded {
        Loaded::Missing => ImportSidecar::None,
        Loaded::Ok { file, disk, .. } if file.image.size == file_size => ImportSidecar::Take {
            state: file.edit_state.clone(),
            sig: *disk,
            saved_at: file.saved_at.clone(),
            fingerprint: file.image.fingerprint.0,
        },
        Loaded::Ok { .. } => ImportSidecar::Mismatch,
        Loaded::Newer { .. } => ImportSidecar::Newer,
        Loaded::Corrupt { .. } => ImportSidecar::Corrupt,
        Loaded::Unreadable { .. } => ImportSidecar::Unreadable,
    }
}

/// Urteil nach dem Hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashVerdict {
    /// Fingerabdruck gleich (oder keiner vorlaeufig): `provisional = 0`.
    Confirm,
    /// Verschieden: Bearbeitung aus dem Katalog entfernen,
    /// `sidecar_state='mismatch'`, Datei unberuehrt.
    Drop,
}

/// `provisional_fp` = Fingerabdruck der uebernommenen Begleitdatei (`None`:
/// nichts vorlaeufig, also nichts zu widerlegen).
pub fn after_hash(provisional_fp: Option<[u8; 32]>, content: [u8; 32]) -> HashVerdict {
    match provisional_fp {
        Some(fp) if fp != content => HashVerdict::Drop,
        _ => HashVerdict::Confirm,
    }
}

/// Wer bei einer externen Aenderung gewinnt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Winner {
    File,
    Catalog,
}

/// Datei-`savedAt` > `edits.updated_at` → Datei, sonst (auch bei
/// unlesbarem `savedAt`) Katalog.
pub fn external_change(file_saved_at: &str, catalog_updated_at_ms: i64) -> Winner {
    match saved_ms(file_saved_at) {
        Some(ms) if ms > catalog_updated_at_ms => Winner::File,
        _ => Winner::Catalog,
    }
}

/// `savedAt` als Millisekunden UTC.
fn saved_ms(s: &str) -> Option<i64> {
    let t = parse_rfc3339_millis(s)?;
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).ok(),
        Err(e) => i64::try_from(e.duration().as_millis()).ok().map(|v| -v),
    }
}

/// mtime einer `DiskState` in Nanosekunden (unbekannt → `None`).
fn mtime_ns(sig: &DiskState) -> Option<i64> {
    let t = sig.mtime?;
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_nanos()).ok(),
        Err(e) => i64::try_from(e.duration().as_nanos()).ok().map(|v| -v),
    }
}

/// Index des Ausweichordners `<data_dir>/sidecars`: `image.path` →
/// Datei. Nur regulaere `*.lumen`-Dateien bis `MAX_SIDECAR_BYTES` mit
/// lesbarem `image.path` (auch aus neueren Versionen; was davon gilt,
/// entscheidet `lumen_sidecar::load`).
pub fn index_fallback(data_dir: &Path) -> HashMap<PathBuf, PathBuf> {
    let mut out = HashMap::new();
    let Ok(rd) = std::fs::read_dir(data_dir.join("sidecars")) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if !e.file_type().is_ok_and(|t| t.is_file())
            || p.extension().and_then(|x| x.to_str()) != Some("lumen")
        {
            continue;
        }
        // Zwischen `readdir` und Lesen gegen FIFO/Symlink getauscht: nie
        // haengen (CATB-5).
        let Some(Ok((bytes, _))) = lumen_sidecar::read_regular(&p, MAX_SIDECAR_BYTES) else {
            continue;
        };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        if let Some(photo) = v.pointer("/image/path").and_then(serde_json::Value::as_str) {
            out.insert(PathBuf::from(photo), p);
        }
    }
    out
}

/// Phase 2: Begleitdatei eines Fotos lesen. Der Ausweichordner wird nur
/// gelesen, wenn der Index einen Eintrag fuer das Foto hat (sonst kein
/// zusaetzlicher Dateizugriff je Bild). Zweiter Wert: von Lumen selbst
/// geschrieben (`OwnWrites`), siehe `apply_import`.
pub(crate) fn read_for_import(
    photo: &Path,
    file_size: u64,
    data_dir: &Path,
    index: &HashMap<PathBuf, PathBuf>,
    own: &OwnWrites,
) -> (ImportSidecar, bool) {
    let indexed = !index.is_empty()
        && (index.contains_key(photo)
            || std::fs::canonicalize(photo).is_ok_and(|c| index.contains_key(&c)));
    let loaded = lumen_sidecar::load(photo, indexed.then_some(data_dir));
    let own = is_own(photo, &loaded, data_dir, own, crate::writer::now_ms());
    (classify(&loaded, file_size), own)
}

/// Ist die gelesene Datei ein angemeldetes eigenes Schreiben?
fn is_own(photo: &Path, loaded: &Loaded, data_dir: &Path, own: &OwnWrites, now: i64) -> bool {
    found_file(photo, loaded, data_dir)
        .is_some_and(|(path, disk)| own.is_own(&path, disk.len, disk.sha256, now))
}

/// Stand der Datei, die `load` gefunden hat, und ihr Pfad (fuer
/// `OwnWrites`).
fn found_file(photo: &Path, loaded: &Loaded, data_dir: &Path) -> Option<(PathBuf, DiskState)> {
    let (at, disk) = match loaded {
        Loaded::Ok { at, disk, .. }
        | Loaded::Newer { at, disk }
        | Loaded::Corrupt { at, disk, .. } => (*at, *disk),
        Loaded::Missing | Loaded::Unreadable { .. } => return None,
    };
    let path = match at {
        Location::Beside => beside_path(photo),
        Location::Fallback => fallback_path(&std::fs::canonicalize(photo).ok()?, data_dir),
    };
    Some((path, disk))
}

// ------------------------------------------------------ Thread lumen-sidecar

/// Auftraege an `lumen-sidecar`.
pub(crate) enum SidecarTask {
    /// Abgleich Datei ↔ Katalog fuer diese Bilder (externe Aenderung);
    /// `done` meldet, sobald das Ergebnis beim Writer eingereiht ist.
    Check {
        ids: Vec<ImageId>,
        done: Option<SyncSender<()>>,
    },
    /// Nach dem Hash: vorlaeufige Bearbeitung pruefen.
    Verify {
        id: ImageId,
        photo: PathBuf,
        sig_sha: [u8; 32],
        content: [u8; 32],
    },
    /// `.lumen`-Dateien, deren Foto beim Durchlauf fehlen koennte (Waisen).
    Orphans(Vec<PathBuf>),
    /// XMP-Abgleich dieser Bilder (Task 19: Watcher, Abgleich, Testhaken);
    /// `done` wie bei `Check`.
    CheckXmp {
        ids: Vec<ImageId>,
        done: Option<SyncSender<()>>,
    },
}

/// Ziel eines Abgleichs (vom Writer: nur eingehaengte, nicht fehlende
/// Bilder).
#[derive(Clone, Debug)]
pub(crate) struct CheckTarget {
    pub id: ImageId,
    pub photo: PathBuf,
    pub size: u64,
}

/// So oft schaut der Thread nach der Stop-Marke.
const SLICE: Duration = Duration::from_millis(50);

pub(crate) fn run(jobs: &Jobs, rx: &Receiver<SidecarTask>) {
    crate::prio::lower_current_thread();
    loop {
        if jobs.stopped() {
            return;
        }
        match rx.recv_timeout(SLICE) {
            Ok(task) => handle(jobs, task),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn handle(jobs: &Jobs, task: SidecarTask) {
    match task {
        SidecarTask::Check { ids, done } => {
            check(jobs, ids);
            if let Some(d) = done {
                let _ = d.send(());
            }
        }
        SidecarTask::Verify {
            id,
            photo,
            sig_sha,
            content,
        } => {
            // Nur dieselben Bytes wie bei der Uebernahme zaehlen; eine
            // inzwischen geaenderte Datei behandelt der naechste Abgleich.
            if let Loaded::Ok { file, disk, .. } =
                lumen_sidecar::load(&photo, Some(jobs.data_dir.as_path()))
                && disk.sha256 == sig_sha
            {
                let verdict = after_hash(Some(file.image.fingerprint.0), content);
                let _ = jobs.writer.send(CatalogCmd::ApplyVerdict {
                    id,
                    sig_sha,
                    verdict,
                });
            }
        }
        SidecarTask::Orphans(paths) => {
            for p in paths {
                orphan(jobs, &p);
            }
        }
        SidecarTask::CheckXmp { ids, done } => {
            check_xmp(jobs, ids);
            if let Some(d) = done {
                let _ = d.send(());
            }
        }
    }
}

/// XMP-Abgleich: Ziele vom Writer, geaenderte fremde Dateien lesen, Ergebnis
/// an den Writer (`ApplyXmp`).
fn check_xmp(jobs: &Jobs, ids: Vec<ImageId>) {
    let Some(targets) = crate::import::ask(jobs, |reply| CatalogCmd::XmpTargets { ids, reply })
    else {
        return;
    };
    let reads = crate::xmp::check(targets, &jobs.own, &jobs.xmp_stats);
    if !reads.is_empty() {
        let _ = jobs.writer.send(CatalogCmd::ApplyXmp(reads));
    }
}

fn check(jobs: &Jobs, ids: Vec<ImageId>) {
    let Some(targets) = crate::import::ask(jobs, |reply| CatalogCmd::SidecarTargets { ids, reply })
    else {
        return;
    };
    let now = crate::writer::now_ms();
    let mut out = Vec::with_capacity(targets.len());
    for t in targets {
        let loaded = lumen_sidecar::load(&t.photo, Some(jobs.data_dir.as_path()));
        if is_own(&t.photo, &loaded, &jobs.data_dir, &jobs.own, now) {
            continue;
        }
        out.push((t.id, classify(&loaded, t.size)));
    }
    if !out.is_empty() {
        let _ = jobs.writer.send(CatalogCmd::ApplySidecars(out));
    }
}

/// Foto einer Begleitdatei: Pfad ohne `.lumen`.
fn photo_of(sidecar: &Path) -> Option<PathBuf> {
    let name = sidecar.file_name()?.to_str()?;
    let stem = name.strip_suffix(".lumen")?;
    (!stem.is_empty()).then(|| sidecar.with_file_name(stem))
}

fn orphan(jobs: &Jobs, sidecar: &Path) {
    let Some(photo) = photo_of(sidecar) else {
        return;
    };
    if std::fs::symlink_metadata(&photo).is_ok() {
        return;
    }
    // Ohne Datenordner: nur die Datei neben dem (fehlenden) Foto.
    let Loaded::Ok { file, disk, .. } = lumen_sidecar::load(&photo, None) else {
        return;
    };
    let read = ImportSidecar::Take {
        fingerprint: file.image.fingerprint.0,
        state: file.edit_state,
        sig: disk,
        saved_at: file.saved_at,
    };
    let _ = jobs.writer.send(CatalogCmd::MatchOrphan {
        size: file.image.size,
        path: sidecar.to_path_buf(),
        read: Box::new(read),
    });
}

// ------------------------------------------------------- SQL (Writer)

/// Zustand eines Bildes fuer `apply`.
struct Current {
    is_card: bool,
    content: Option<[u8; 32]>,
    /// Bearbeitung: `updated_at`, `sidecar_sha256`.
    edit: Option<(i64, Option<Vec<u8>>)>,
}

fn current(conn: &Connection, id: ImageId) -> rusqlite::Result<Option<Current>> {
    conn.prepare_cached(
        "SELECT v.is_card, CASE WHEN i.hash_state = 'done' THEN i.content_sha256 END,
                e.image_id IS NOT NULL, e.updated_at, e.sidecar_sha256
         FROM images i JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
         LEFT JOIN edits e ON e.image_id = i.id WHERE i.id = ?1",
    )?
    .query_row([id.0], |r| {
        let content: Option<Vec<u8>> = r.get(1)?;
        let has_edit: bool = r.get(2)?;
        Ok(Current {
            is_card: r.get(0)?,
            content: content.and_then(|c| <[u8; 32]>::try_from(c.as_slice()).ok()),
            edit: if has_edit {
                Some((r.get(3)?, r.get(4)?))
            } else {
                None
            },
        })
    })
    .optional()
}

/// `sidecar_state` setzen; `true` = geaendert.
fn set_state(conn: &Connection, id: ImageId, state: &str) -> rusqlite::Result<bool> {
    Ok(conn
        .prepare_cached(
            "UPDATE images SET sidecar_state = ?2 WHERE id = ?1 AND sidecar_state <> ?2",
        )?
        .execute(params![id.0, state])?
        > 0)
}

/// Gelesene Begleitdatei anwenden (Import Phase 2, Abgleich, Waise).
/// `orphan`: nur uebernehmen, wenn das Bild keine Bearbeitung hat; der
/// Zustand des Bildes bleibt dann unberuehrt (die Waise gehoert nicht zu
/// seinem Dateinamen). Liefert, ob sich Bearbeitung oder Zustand geaendert
/// haben. Ist die Datei zum Loeschen vorgemerkt (auch eben uebernommen von
/// einem entfernten Bild), kommt das Bild nach `locked` (nicht bei Waisen):
/// der Writer meldet das Loeschen dann sofort statt erst beim naechsten
/// Start (Abschluss-Review Nachlauf 2 catalog 2).
pub(crate) fn apply(
    conn: &Connection,
    id: ImageId,
    read: &ImportSidecar,
    orphan: bool,
    now: i64,
    locked: &mut Vec<ImageId>,
) -> rusqlite::Result<bool> {
    let Some(cur) = current(conn, id)? else {
        return Ok(false);
    };
    let ImportSidecar::Take {
        state,
        sig,
        saved_at,
        fingerprint,
    } = read
    else {
        return if orphan {
            Ok(false)
        } else {
            set_state(conn, id, read.state_sql())
        };
    };
    if orphan && cur.edit.is_some() {
        return Ok(false);
    }
    // Nach Rueckgaengig zum Loeschen vorgemerkte eigene Batch-Datei: nie
    // uebernehmen (N7 Task 11, Fix-Runde 1). Eine Waise liegt nicht neben
    // dem Foto dieses Bildes: keine Vormerkung uebernehmen, nichts melden.
    if orphan {
        if crate::pending::delete_pending(conn, id, &sig.sha256)? {
            return Ok(false);
        }
    } else if crate::pending::delete_pending_or_adopt(conn, id, &sig.sha256)? {
        locked.push(id);
        return Ok(false);
    }
    // Inhalts-Hash schon bekannt: sofort pruefen (kein vorlaeufiger Stand).
    let provisional = match cur.content {
        Some(c) => {
            if after_hash(Some(*fingerprint), c) == HashVerdict::Drop {
                return if orphan {
                    Ok(false)
                } else {
                    set_state(conn, id, "mismatch")
                };
            }
            false
        }
        None => true,
    };
    let state_changed = if orphan {
        false
    } else {
        set_state(conn, id, "ok")?
    };
    let len = i64::try_from(sig.len).unwrap_or(i64::MAX);
    let mtime = mtime_ns(sig);
    let at = saved_ms(saved_at).unwrap_or(now);
    // Stand ersetzen (Revision + 1, neue Zeile 1, Ruling 19), dann
    // `provisional` und die Signatur der uebernommenen Datei.
    let take = |conn: &Connection| -> rusqlite::Result<()> {
        crate::edits::replace_unchecked(conn, id, state, at)?;
        conn.prepare_cached(
            "UPDATE edits SET provisional = ?2, sidecar_saved_at = ?3, sidecar_len = ?4,
               sidecar_mtime_ns = ?5, sidecar_sha256 = ?6
             WHERE image_id = ?1",
        )?
        .execute(params![
            id.0,
            provisional,
            saved_at,
            len,
            mtime,
            &sig.sha256[..]
        ])?;
        if provisional {
            remember_provisional(conn, id, &sig.sha256, fingerprint)?;
        } else {
            forget_provisional(conn, id)?;
        }
        Ok(())
    };
    match &cur.edit {
        None => {
            take(conn)?;
            Ok(true)
        }
        // Dieselbe Datei wie zuletzt gelesen/geschrieben: nichts zu tun.
        Some((_, Some(known))) if known.as_slice() == sig.sha256 => Ok(state_changed),
        Some((updated_at, _)) => match external_change(saved_at, *updated_at) {
            Winner::File => {
                take(conn)?;
                // Der Katalog-Stand ist ueberholt: kein Neuschreiben mehr.
                crate::pending::clear(conn, id)?;
                Ok(true)
            }
            Winner::Catalog => {
                if !cur.is_card {
                    crate::pending::mark(conn, id, now)?;
                }
                Ok(state_changed)
            }
        },
    }
}

/// Begleitdatei aus Phase 2 anwenden. Eigenes Schreiben (`own`: Bearbeitung
/// waehrend des Imports) ist keine Fremdaenderung und laesst das Bild
/// unberuehrt, solange der Katalog die Bearbeitung hat. Hat er keine (Bild
/// entfernt und gleich wieder importiert), wird die Datei uebernommen.
pub(crate) fn apply_import(
    conn: &Connection,
    id: ImageId,
    read: &ImportSidecar,
    own: bool,
    now: i64,
    locked: &mut Vec<ImageId>,
) -> rusqlite::Result<bool> {
    if own && current(conn, id)?.is_some_and(|c| c.edit.is_some()) {
        return Ok(false);
    }
    apply(conn, id, read, false, now, locked)
}

/// Urteil nach dem Hash anwenden, nur wenn die Bearbeitung noch vorlaeufig
/// aus genau dieser Datei stammt. `true` = geaendert.
pub(crate) fn apply_verdict(
    conn: &Connection,
    id: ImageId,
    sig_sha: &[u8; 32],
    verdict: HashVerdict,
) -> rusqlite::Result<bool> {
    match verdict {
        HashVerdict::Confirm => {
            let n = conn
                .prepare_cached(
                    "UPDATE edits SET provisional = 0
                     WHERE image_id = ?1 AND provisional = 1 AND sidecar_sha256 = ?2",
                )?
                .execute(params![id.0, &sig_sha[..]])?;
            if n > 0 {
                forget_provisional(conn, id)?;
            }
            Ok(n > 0)
        }
        HashVerdict::Drop => {
            let n = conn
                .prepare_cached(
                    "DELETE FROM edits WHERE image_id = ?1 AND provisional = 1 AND sidecar_sha256 = ?2",
                )?
                .execute(params![id.0, &sig_sha[..]])?;
            if n == 0 {
                return Ok(false);
            }
            dropped(conn, id)?;
            Ok(true)
        }
    }
}

/// Folgen von `HashVerdict::Drop`, nachdem die `edits`-Zeile geloescht ist.
/// Ruling 19: ein Rueckgaengig-Datensatz mit diesem Bild wird ungueltig
/// (Anzahlpruefung), auch wenn spaeter wieder eine Zeile entsteht (deren
/// Revision setzt seit Nachlauf app-data 1 ohnehin fort); Neuversuch und
/// gemerkter Fingerabdruck entfallen, `sidecar_state = 'mismatch'`.
pub(crate) fn dropped(conn: &Connection, id: ImageId) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM batch_undo_items WHERE image_id = ?1")?
        .execute([id.0])?;
    crate::pending::clear(conn, id)?;
    forget_provisional(conn, id)?;
    set_state(conn, id, "mismatch")?;
    Ok(())
}

// ------------------------------------------------------------ Gemerkter Fingerabdruck

// Abschluss-Review R2 catalog 2: der Fingerabdruck einer vorlaeufig
// uebernommenen `.lumen` steht nur in der Datei. Ein Batch ueberschreibt sie
// (und setzt `provisional = 0`); stellt Rueckgaengig den vorlaeufigen Stand
// wieder her, waere das Urteil sonst verloren und der Neuversuch schriebe
// den Stand mit dem Fingerabdruck dieses Fotos. Darum merkt der Katalog ihn
// in `provisional_sidecars` (eine Zeile je Bild, die der letzten
// vorlaeufigen Uebernahme).

fn remember_provisional(
    conn: &Connection,
    id: ImageId,
    sig_sha: &[u8; 32],
    fingerprint: &[u8; 32],
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO provisional_sidecars (image_id, sidecar_sha256, fingerprint) VALUES (?1, ?2, ?3)
         ON CONFLICT (image_id) DO UPDATE SET sidecar_sha256 = excluded.sidecar_sha256,
           fingerprint = excluded.fingerprint",
    )?
    .execute(params![id.0, &sig_sha[..], &fingerprint[..]])?;
    Ok(())
}

/// Gemerkten Fingerabdruck vergessen (Urteil gefallen bzw. Stand geprueft).
pub(crate) fn forget_provisional(conn: &Connection, id: ImageId) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM provisional_sidecars WHERE image_id = ?1")?
        .execute([id.0])?;
    Ok(())
}

fn blob32(b: Option<Vec<u8>>) -> Option<[u8; 32]> {
    b.and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
}

/// Urteil aus dem gemerkten Fingerabdruck und dem fertigen Inhalts-Hash;
/// `None`, solange der Hash fehlt oder nichts gemerkt ist.
pub(crate) fn stored_verdict(
    conn: &Connection,
    id: ImageId,
) -> rusqlite::Result<Option<HashVerdict>> {
    let row = conn
        .prepare_cached(
            "SELECT i.content_sha256, p.fingerprint FROM images i
             JOIN provisional_sidecars p ON p.image_id = i.id
             WHERE i.id = ?1 AND i.hash_state = 'done'",
        )?
        .query_row([id.0], |r| Ok(blob32(r.get(0)?).zip(blob32(r.get(1)?))))
        .optional()?;
    Ok(row
        .flatten()
        .map(|(content, fp)| after_hash(Some(fp), content)))
}

/// Nach dem Hash (Writer): vorlaeufige Bearbeitung mit gemerktem
/// Fingerabdruck sofort beurteilen, ohne die Datei zu lesen (sie kann
/// inzwischen Lumens eigene sein: Batch, Rueckgaengig, Neuversuch).
/// `None` = nichts vorlaeufig oder nichts gemerkt (dann `Verify` wie N6),
/// sonst ob sich etwas geaendert hat. Bei `Drop` wird eine von Lumen
/// geschriebene Datei (Signatur ≠ uebernommene Datei) zum Loeschen
/// vorgemerkt: sie traegt den Fingerabdruck dieses Fotos, der Abgleich
/// uebernaehme sie sonst; die fremde Datei selbst bleibt unberuehrt.
pub(crate) fn judge_provisional(
    conn: &Connection,
    id: ImageId,
    now: i64,
) -> rusqlite::Result<Option<bool>> {
    let row: Option<Option<Vec<u8>>> = conn
        .prepare_cached("SELECT sidecar_sha256 FROM edits WHERE image_id = ?1 AND provisional = 1")?
        .query_row([id.0], |r| r.get(0))
        .optional()?;
    let Some(sig) = row else {
        return Ok(None);
    };
    let taken: Option<Vec<u8>> = conn
        .prepare_cached("SELECT sidecar_sha256 FROM provisional_sidecars WHERE image_id = ?1")?
        .query_row([id.0], |r| r.get(0))
        .optional()?;
    let Some(taken) = blob32(taken) else {
        return Ok(None);
    };
    let Some(verdict) = stored_verdict(conn, id)? else {
        return Ok(None);
    };
    match verdict {
        HashVerdict::Confirm => {
            conn.prepare_cached(
                "UPDATE edits SET provisional = 0 WHERE image_id = ?1 AND provisional = 1",
            )?
            .execute([id.0])?;
            forget_provisional(conn, id)?;
        }
        HashVerdict::Drop => {
            if let Some(own) = blob32(sig).filter(|s| *s != taken) {
                crate::pending::mark_delete(conn, id, &own, now)?;
            }
            conn.prepare_cached("DELETE FROM edits WHERE image_id = ?1")?
                .execute([id.0])?;
            dropped(conn, id)?;
        }
    }
    Ok(Some(true))
}

/// Signatur der vorlaeufigen Bearbeitung (fuer `Verify` nach dem Hash).
pub(crate) fn provisional_sig(
    conn: &Connection,
    id: ImageId,
) -> rusqlite::Result<Option<[u8; 32]>> {
    let sig: Option<Option<Vec<u8>>> = conn
        .prepare_cached("SELECT sidecar_sha256 FROM edits WHERE image_id = ?1 AND provisional = 1")?
        .query_row([id.0], |r| r.get(0))
        .optional()?;
    Ok(sig
        .flatten()
        .and_then(|s| <[u8; 32]>::try_from(s.as_slice()).ok()))
}

/// Bild ohne Bearbeitung mit diesem Inhalts-Hash und dieser Groesse (Waise).
pub(crate) fn orphan_target(
    conn: &Connection,
    fp: &[u8; 32],
    size: u64,
) -> rusqlite::Result<Option<ImageId>> {
    conn.prepare_cached(
        "SELECT i.id FROM images i WHERE i.content_sha256 = ?1 AND i.hash_state = 'done'
           AND i.size = ?2 AND i.missing = 0
           AND NOT EXISTS (SELECT 1 FROM edits e WHERE e.image_id = i.id)
         ORDER BY i.id LIMIT 1",
    )?
    .query_row(
        params![&fp[..], i64::try_from(size).unwrap_or(i64::MAX)],
        |r| Ok(ImageId(r.get(0)?)),
    )
    .optional()
}

/// Ziele eines Abgleichs: eingehaengt (laut `online`), nicht fehlend.
pub(crate) fn check_targets(
    conn: &Connection,
    ids: &[ImageId],
    online: &dyn Fn(crate::ids::VolumeId) -> bool,
) -> rusqlite::Result<Vec<CheckTarget>> {
    let mut st = conn.prepare_cached(
        "SELECT v.id, v.last_mount_path, f.rel_path, i.file_name, i.size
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
                let size: i64 = r.get(4)?;
                let mut photo = crate::query::ordner_pfad(&mount, &rel);
                photo.push(name);
                Ok((
                    crate::ids::VolumeId(r.get(0)?),
                    CheckTarget {
                        id: *id,
                        photo,
                        size: u64::try_from(size).unwrap_or(0),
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

    #[test]
    fn foto_einer_begleitdatei() {
        assert_eq!(
            photo_of(Path::new("/a/DSC_1.NEF.lumen")),
            Some(PathBuf::from("/a/DSC_1.NEF"))
        );
        assert_eq!(photo_of(Path::new("/a/.lumen")), None);
        assert_eq!(photo_of(Path::new("/a/x.xmp")), None);
    }

    #[test]
    fn savedat_millis() {
        assert_eq!(saved_ms("1970-01-01T00:00:01.500Z"), Some(1500));
        assert_eq!(saved_ms("Unsinn"), None);
    }
}
