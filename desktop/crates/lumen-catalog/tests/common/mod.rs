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

/// Grenze fuer jedes Warten auf ein Ereignis.
pub const WARTEN: Duration = Duration::from_secs(10);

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
