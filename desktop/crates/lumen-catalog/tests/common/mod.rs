//! Gemeinsame Helfer der Thread-Tests (`meta.rs`, `edits.rs`,
//! `catalog_threads.rs`): Temp-Ordner, Katalog oeffnen und auf Ereignisse
//! warten, Testzeilen direkt per SQL (der Import kommt in Task 8).

#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use lumen_catalog::db::CatalogPaths;
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::{Catalog, ImageId, Notify};
use lumen_core::adjustments::Adjustments;
use lumen_core::edit_state::ImageEditState;
use lumen_core::util::natural::natural_key;
use rusqlite::{Connection, params};

/// Grenze fuer jedes Warten auf ein Ereignis. Nur eine Obergrenze gegen
/// Haenger: in der Windows-VM (DX12-WARP, testbox mit fremden VMs) standen
/// die Katalog-Threads einzeln laenger als 10 s (Task 22, Lauf 3/3b, jedes
/// Mal andere Tests), darum dort 60 s wie die Frist der Renderer-Auftraege.
#[cfg(not(windows))]
pub const WARTEN: Duration = Duration::from_secs(10);
#[cfg(windows)]
pub const WARTEN: Duration = Duration::from_secs(60);

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "lumen-catalog-t-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    pub fn paths(&self) -> CatalogPaths {
        CatalogPaths {
            data_dir: self.0.join("data"),
            cache_dir: self.0.join("cache"),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Notify, das seine Aufrufe zaehlt.
pub fn zaehl_notify() -> (Notify, Arc<AtomicUsize>) {
    let n = Arc::new(AtomicUsize::new(0));
    let m = Arc::clone(&n);
    (
        Arc::new(move || {
            m.fetch_add(1, Ordering::SeqCst);
        }),
        n,
    )
}

pub fn still() -> Notify {
    Arc::new(|| {})
}

/// Sucht zuerst in `rest` (frueher eingetroffen), dann pollt es, bis `pick`
/// ein Ereignis annimmt; das angenommene Ereignis verlaesst `rest`, alle
/// anderen landen dort. Panik nach `WARTEN`.
pub fn warte<T>(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    mut pick: impl FnMut(&CatalogEvent) -> Option<T>,
) -> T {
    if let Some((i, t)) = rest
        .iter()
        .enumerate()
        .find_map(|(i, e)| pick(e).map(|t| (i, t)))
    {
        rest.remove(i);
        return t;
    }
    let ende = Instant::now() + WARTEN;
    loop {
        let mut gefunden = None;
        for ev in cat.poll() {
            if gefunden.is_none()
                && let Some(t) = pick(&ev)
            {
                gefunden = Some(t);
                continue;
            }
            rest.push(ev);
        }
        if let Some(t) = gefunden {
            return t;
        }
        assert!(
            Instant::now() < ende,
            "Ereignis kam nicht; bisher: {rest:?}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Oeffnet den Katalog und wartet auf `Opened`.
pub fn oeffnen(paths: &CatalogPaths) -> Catalog {
    let cat = Catalog::open(paths.clone(), still());
    let mut rest = Vec::new();
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Opened(_) => Some(()),
        CatalogEvent::OpenFailed(err) => panic!("OpenFailed: {err:?}"),
        _ => None,
    });
    cat
}

/// Zweite Verbindung fuer Testdaten und Pruefungen (WAL, parallel zum
/// Katalog-Writer).
pub fn direkt(paths: &CatalogPaths) -> Connection {
    let c = Connection::open(paths.catalog()).unwrap();
    c.busy_timeout(Duration::from_secs(5)).unwrap();
    c.pragma_update(None, "foreign_keys", "ON").unwrap();
    c
}

/// Ein Volume, ein Ordner, `n` Bilder `DSC_<i>.NEF`.
pub fn bilder(conn: &Connection, n: usize) -> Vec<ImageId> {
    let tx = conn.unchecked_transaction().unwrap();
    tx.execute(
        "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
         VALUES ('fixed', 'path:/fotos', '/fotos', 0)",
        [],
    )
    .unwrap();
    let v = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO folders (volume_id, rel_path, is_root) VALUES (?1, '2026', 1)",
        [v],
    )
    .unwrap();
    let f = tx.last_insert_rowid();
    let mut ids = Vec::with_capacity(n);
    {
        let mut st = tx
            .prepare(
                "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
                   imported_at) VALUES (?1, ?2, ?3, 1000, 0, ?4, 0)",
            )
            .unwrap();
        for i in 0..n {
            let name = format!("DSC_{i:05}.NEF");
            st.execute(params![f, name, natural_key(&name), i as i64])
                .unwrap();
            ids.push(ImageId(tx.last_insert_rowid()));
        }
    }
    tx.commit().unwrap();
    ids
}

/// Bearbeitungsstand mit gegebener Belichtung.
pub fn stand(exposure: f64) -> ImageEditState {
    let mut adjustments = Adjustments::new_image();
    adjustments.exposure = exposure;
    ImageEditState {
        adjustments,
        masks: Vec::new(),
        crop: None,
        straighten_angle: 0.0,
        lens_correction: None,
        lens_profile_id: None,
        manual_lens_override: false,
    }
}

pub fn jetzt_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

// ------------------------------------------------------------ Import (Task 8)

use std::path::Path;

use lumen_catalog::volumes::FakeVolumes;
use lumen_catalog::{JobId, JobKind, JobProgress, JobSummary, VolumeInfo, VolumeKind};

/// Kanonischer Pfad (Temp-Ordner koennen hinter einem Symlink liegen; die
/// Volume-Aufloesung arbeitet auf kanonischen Pfaden).
pub fn kanonisch(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap()
}

/// Volume mit Einhaengepunkt `mount` (kanonisch).
pub fn volume(identity: &str, mount: &Path, kind: VolumeKind) -> VolumeInfo {
    VolumeInfo {
        identity: identity.to_owned(),
        kind,
        is_card: false,
        case_insensitive: false,
        label: None,
        mount_path: kanonisch(mount),
    }
}

/// Katalog mit Testquelle: ein festes Volume am Temp-Ordner (plus `extra`).
/// Wartet auf `Opened` und die erste Volume-Meldung.
pub fn katalog(t: &TempDir, extra: Vec<VolumeInfo>) -> (Catalog, FakeVolumes, Vec<CatalogEvent>) {
    let mut vols = vec![volume("uuid:test:/", &t.0, VolumeKind::Fixed)];
    vols.extend(extra);
    let fake = FakeVolumes::new(vols);
    let cat = Catalog::new_with_volumes(t.paths(), still(), Box::new(fake.clone()));
    let mut rest = Vec::new();
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Opened(_) => Some(()),
        CatalogEvent::OpenFailed(err) => panic!("OpenFailed: {err:?}"),
        _ => None,
    });
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(_) => Some(()),
        _ => None,
    });
    (cat, fake, rest)
}

/// Wartet auf `JobDone` dieses Jobs.
pub fn job_ende(cat: &Catalog, rest: &mut Vec<CatalogEvent>, job: JobId) -> (JobKind, JobSummary) {
    warte(cat, rest, |e| match e {
        CatalogEvent::JobDone {
            job: j,
            kind,
            summary,
        } if *j == job => Some((*kind, summary.clone())),
        _ => None,
    })
}

/// Wartet auf einen Fortschritt dieses Jobs, den `ok` annimmt.
pub fn job_fortschritt(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    job: JobId,
    ok: impl Fn(&JobProgress) -> bool,
) -> JobProgress {
    warte(cat, rest, |e| match e {
        CatalogEvent::Job(p) if p.job == job && ok(p) => Some(p.clone()),
        _ => None,
    })
}

/// Datei mit Inhalt anlegen (Ordner dazu).
pub fn datei(p: &Path, inhalt: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, inhalt).unwrap();
}

/// Echtes kleines JPEG aus `tests-fixtures/test-samples`.
pub fn jpeg() -> Vec<u8> {
    std::fs::read(lumen_raw::testutil::repo_path(
        "tests-fixtures/test-samples/gradient.jpg",
    ))
    .unwrap()
}

/// Echtes kleines PNG aus `tests-fixtures/test-samples`.
pub fn png() -> Vec<u8> {
    std::fs::read(lumen_raw::testutil::repo_path(
        "tests-fixtures/test-samples/gradient.png",
    ))
    .unwrap()
}

/// Ein Wert aus der Katalog-Datei.
pub fn wert<T: rusqlite::types::FromSql>(paths: &CatalogPaths, sql: &str) -> T {
    direkt(paths).query_row(sql, [], |r| r.get(0)).unwrap()
}

/// `(file_name, meta_state)` aller Bilder nach Name.
pub fn namen_zustand(paths: &CatalogPaths) -> Vec<(String, String)> {
    let c = direkt(paths);
    let mut st = c
        .prepare("SELECT file_name, meta_state FROM images ORDER BY file_name")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Alle Bild-IDs nach Name.
pub fn ids_nach_name(paths: &CatalogPaths) -> Vec<(String, i64)> {
    let c = direkt(paths);
    let mut st = c
        .prepare("SELECT file_name, id FROM images ORDER BY file_name")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Wartet (pollend, sammelt Ereignisse), bis `ok` auf der Katalog-Datei gilt.
pub fn warte_db(cat: &Catalog, rest: &mut Vec<CatalogEvent>, ok: impl Fn() -> bool) {
    let ende = Instant::now() + WARTEN;
    while !ok() {
        rest.extend(cat.poll());
        assert!(Instant::now() < ende, "Zustand kam nicht; bisher: {rest:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Keine `Error`-Ereignisse.
pub fn ohne_fehler(rest: &[CatalogEvent]) {
    let fehler: Vec<_> = rest
        .iter()
        .filter(|e| matches!(e, CatalogEvent::Error(_) | CatalogEvent::Corrupt))
        .collect();
    assert!(fehler.is_empty(), "{fehler:?}");
}
