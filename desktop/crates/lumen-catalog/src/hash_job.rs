//! Hash-Job (Spec N6 „Hash-Job“, A24): Dauer-Thread `lumen-hash-job` fuer
//! alle `hash_state='pending'` auf eingehaengten festen Laufwerken, niedrige
//! Prioritaet, `CpuBudget::hash_workers()` Threads je Buendel, pausiert
//! waehrend Phase 1/2 eines Imports. Aendern sich Groesse oder mtime waehrend
//! des Hashens (oder passen sie schon vorher nicht zur Zeile), wird das
//! Ergebnis verworfen; das Bild bleibt `pending`, bis Neu-Einlesen oder
//! Abgleich die Zeile nachgezogen haben. Wechseldatentraeger und Netz hasht
//! nur, wer das Bild braucht (Editor: `Catalog::take_fingerprint`). Nach
//! jedem gespeicherten Hash schluesselt der Writer die Vorschaubilder um
//! (`rekey_thumbs`, A70).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError};

use lumen_raw::hash::sha256_file;
use lumen_raw::{RawError, TaskCx};
use rusqlite::{Connection, params, params_from_iter};

use crate::events::CatalogEvent;
use crate::ids::{ImageId, JobId, VolumeId};
use crate::jobs::{JobKind, JobProgress, JobSummary, Jobs};
use crate::query::ordner_pfad;
use crate::thumbs::{ThumbCache, ThumbError};
use crate::walk::mtime_ns;
use crate::writer::CatalogCmd;

/// Bilder je Abfrage beim Writer.
const BATCH: usize = 32;

/// Ein Bild zum Hashen (Groesse/mtime laut Katalog).
#[derive(Clone, Debug)]
pub(crate) struct HashItem {
    pub id: ImageId,
    pub path: PathBuf,
    pub size: u64,
    pub mtime_ns: i64,
}

/// Ergebnis eines Bildes.
#[derive(Clone, Debug)]
pub(crate) enum HashOutcome {
    Done([u8; 32]),
    /// E/A-Fehler (ausser „nicht gefunden“): `hash_state='failed'`.
    Failed(String),
    /// Verworfen (geaendert, weg, abgebrochen): bleibt `pending`.
    Deferred,
}

/// Dauer-Thread.
pub(crate) fn run(jobs: &Arc<Jobs>) {
    crate::prio::lower_current_thread();
    while !jobs.stopped() {
        if !jobs.wait_hash_wake() {
            continue;
        }
        // Waehrend eines Imports: Weckruf aufheben, der Import weckt danach.
        if jobs.is_importing() {
            continue;
        }
        session(jobs);
    }
}

/// Ein Durchgang ueber alle wartenden Bilder (Cursor nach ID).
fn session(jobs: &Arc<Jobs>) {
    let mut after = ImageId(0);
    let mut job: Option<(JobId, Arc<AtomicBool>)> = None;
    let mut summary = JobSummary::default();
    let mut done = 0u64;
    loop {
        if jobs.stopped() || jobs.is_importing() {
            if jobs.is_importing() {
                // Spaeter weiter (der Import weckt beim Ende).
                jobs.wake_hash();
            }
            break;
        }
        if job.as_ref().is_some_and(|(_, c)| c.load(Ordering::SeqCst)) {
            summary.cancelled = true;
            break;
        }
        let (tx, rx) = sync_channel(1);
        if jobs
            .writer
            .send(CatalogCmd::PendingHashes {
                after,
                limit: BATCH,
                reply: tx,
            })
            .is_err()
        {
            break;
        }
        let Ok((items, remaining)) = rx.recv() else {
            break;
        };
        let Some(last) = items.last() else {
            break;
        };
        after = last.id;
        let (id, cancel) = job.get_or_insert_with(|| jobs.register()).clone();
        let results = hash_batch(jobs, &items, &cancel);
        let n = results.len() as u64;
        for (item, r) in items.iter().zip(&results) {
            if let HashOutcome::Failed(msg) = r {
                summary.failed += 1;
                summary.push_error(item.path.clone(), msg.clone());
            }
        }
        let store: Vec<(HashItem, HashOutcome)> = items.into_iter().zip(results).collect();
        let (tx, rx) = sync_channel(1);
        if jobs
            .writer
            .send(CatalogCmd::StoreHashes {
                results: store,
                reply: tx,
            })
            .is_err()
        {
            break;
        }
        let _ = rx.recv();
        done += n;
        jobs.sink.send(CatalogEvent::Job(JobProgress {
            job: id,
            kind: JobKind::Hashes,
            label: "Prüfsummen berechnen".to_owned(),
            phase: 3,
            done,
            total: done + remaining,
            failed: summary.failed,
            cancellable: true,
        }));
    }
    if let Some((id, _)) = job {
        jobs.finish(id);
        jobs.sink.send(CatalogEvent::JobDone {
            job: id,
            kind: JobKind::Hashes,
            summary,
        });
    }
}

/// Hasht ein Buendel mit `hash_workers()` Threads.
fn hash_batch(jobs: &Jobs, items: &[HashItem], cancel: &Arc<AtomicBool>) -> Vec<HashOutcome> {
    let workers = jobs.budget().hash_workers().clamp(1, items.len().max(1));
    let next = Mutex::new(0usize);
    let out: Mutex<Vec<Option<HashOutcome>>> = Mutex::new(vec![None; items.len()]);
    let hook = jobs.on_hash();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                crate::prio::lower_current_thread();
                loop {
                    let i = {
                        let mut n = next.lock().unwrap_or_else(PoisonError::into_inner);
                        let i = *n;
                        *n += 1;
                        i
                    };
                    let Some(item) = items.get(i) else {
                        return;
                    };
                    let r = if cancel.load(Ordering::SeqCst) || jobs.stopped() {
                        HashOutcome::Deferred
                    } else {
                        hash_one(item, cancel, hook.as_deref())
                    };
                    out.lock().unwrap_or_else(PoisonError::into_inner)[i] = Some(r);
                }
            });
        }
    });
    out.into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .into_iter()
        .map(|r| r.unwrap_or(HashOutcome::Deferred))
        .collect()
}

/// Groesse und mtime jetzt.
fn stat(path: &Path) -> std::io::Result<(u64, i64)> {
    let m = std::fs::metadata(path)?;
    Ok((m.len(), mtime_ns(&m)))
}

pub(crate) fn hash_one(
    item: &HashItem,
    cancel: &Arc<AtomicBool>,
    hook: Option<&(dyn Fn(&Path) + Send + Sync)>,
) -> HashOutcome {
    let vorher = match stat(&item.path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return HashOutcome::Deferred,
        Err(e) => return HashOutcome::Failed(format!("Datei nicht lesbar: {e}")),
    };
    if vorher != (item.size, item.mtime_ns) {
        return HashOutcome::Deferred;
    }
    if let Some(f) = hook {
        f(&item.path);
    }
    let cx = TaskCx {
        cancel: Arc::clone(cancel),
        max_threads: Some(1),
    };
    let sha = match sha256_file(&item.path, &cx) {
        Ok(h) => h,
        Err(RawError::Cancelled) => return HashOutcome::Deferred,
        Err(RawError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return HashOutcome::Deferred;
        }
        Err(e) => return HashOutcome::Failed(e.to_string()),
    };
    match stat(&item.path) {
        Ok(nachher) if nachher == vorher => HashOutcome::Done(sha),
        _ => HashOutcome::Deferred,
    }
}

// ------------------------------------------------------- SQL (Writer)

/// Naechste wartende Bilder nach `after` auf den Volumes `fixed_online`
/// (feste, eingehaengte), dazu die Zahl der danach noch wartenden.
pub(crate) fn pending_hashes(
    conn: &Connection,
    fixed_online: &[VolumeId],
    after: ImageId,
    limit: usize,
) -> rusqlite::Result<(Vec<HashItem>, u64)> {
    if fixed_online.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let marks = vec!["?"; fixed_online.len()].join(", ");
    let from = format!(
        "FROM images i JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
         WHERE i.hash_state = 'pending' AND i.missing = 0 AND i.id > ? AND v.id IN ({marks})"
    );
    let args = || std::iter::once(after.0).chain(fixed_online.iter().map(|v| v.0));
    let mut st = conn.prepare_cached(&format!(
        "SELECT i.id, v.last_mount_path, f.rel_path, i.file_name, i.size, i.mtime_ns {from}
         ORDER BY i.id LIMIT {limit}"
    ))?;
    let items: Vec<HashItem> = st
        .query_map(params_from_iter(args()), |r| {
            let mount: String = r.get(1)?;
            let rel: String = r.get(2)?;
            let name: String = r.get(3)?;
            let size: i64 = r.get(4)?;
            let mut path = ordner_pfad(&mount, &rel);
            path.push(name);
            Ok(HashItem {
                id: ImageId(r.get(0)?),
                path,
                size: u64::try_from(size).unwrap_or(0),
                mtime_ns: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let last = items.last().map_or(after, |i| i.id);
    let remaining: i64 = conn
        .prepare_cached(&format!("SELECT count(*) {from}"))?
        .query_row(
            params_from_iter(std::iter::once(last.0).chain(fixed_online.iter().map(|v| v.0))),
            |r| r.get(0),
        )?;
    Ok((items, u64::try_from(remaining).unwrap_or(0)))
}

/// Hash uebernehmen, nur wenn Groesse und mtime der Zeile noch passen.
/// Liefert die geaenderten IDs.
pub(crate) fn store_hashes(
    conn: &Connection,
    results: &[(HashItem, HashOutcome)],
) -> rusqlite::Result<Vec<ImageId>> {
    let tx = conn.unchecked_transaction()?;
    let mut changed = Vec::new();
    for (item, r) in results {
        let size = i64::try_from(item.size).unwrap_or(i64::MAX);
        let n = match r {
            HashOutcome::Done(sha) => tx
                .prepare_cached(
                    "UPDATE images SET content_sha256 = ?4, hash_state = 'done'
                     WHERE id = ?1 AND size = ?2 AND mtime_ns = ?3",
                )?
                .execute(params![item.id.0, size, item.mtime_ns, &sha[..]])?,
            HashOutcome::Failed(_) => tx
                .prepare_cached(
                    "UPDATE images SET hash_state = 'failed'
                     WHERE id = ?1 AND size = ?2 AND mtime_ns = ?3",
                )?
                .execute(params![item.id.0, size, item.mtime_ns])?,
            HashOutcome::Deferred => 0,
        };
        if n > 0 {
            changed.push(item.id);
        }
    }
    tx.commit()?;
    Ok(changed)
}

/// Fingerabdruck aus dem Editor (Task 16), nur wenn Groesse/mtime passen.
pub(crate) fn take_fingerprint(
    conn: &Connection,
    id: ImageId,
    size: u64,
    mtime_ns: i64,
    sha: &[u8; 32],
) -> rusqlite::Result<bool> {
    let size = i64::try_from(size).unwrap_or(i64::MAX);
    let n = conn
        .prepare_cached(
            "UPDATE images SET content_sha256 = ?4, hash_state = 'done'
             WHERE id = ?1 AND size = ?2 AND mtime_ns = ?3",
        )?
        .execute(params![id.0, size, mtime_ns, &sha[..]])?;
    Ok(n > 0)
}

/// Nach gespeichertem Inhalts-Hash (Hash-Job, `take_fingerprint`, spaeter
/// Kamera-Import): Vorschaubilder derselben Dateiversion (Signatur Groesse ‖
/// mtime der Zeile) bekommen den Hash als Schluessel (A70). Kein
/// Neu-Erzeugen; Eintraege einer frueheren Dateiversion bleiben veraltet.
pub(crate) fn rekey_thumbs(
    conn: &Connection,
    cache: &ThumbCache,
    id: ImageId,
    sha: [u8; 32],
) -> Result<usize, ThumbError> {
    let Some(info) = crate::thumbs::image_info(conn, id)? else {
        return Ok(0);
    };
    cache.rekey_from(id, info.stat_sig(), sha)
}
