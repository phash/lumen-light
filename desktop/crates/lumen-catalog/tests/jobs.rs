//! Job-System (Plan N6 Task 8, Spec „Plugin-Nahtstellen“): Fortschritt je
//! Phase, Abbruch, interne Hooks.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::{ActionHook, ImageId, ImportHook, ImportId, JobKind};
use std::path::PathBuf;

#[test]
fn fortschritt_und_abbruch() {
    let t = TempDir::new("fortschritt");
    let root = t.0.join("fotos");
    for i in 0..8 {
        datei(&root.join(format!("{i}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__hold_phase2(true);
    let job = cat.import_folder(root.clone());
    let p1 = job_fortschritt(&cat, &mut rest, job, |p| p.phase == 1);
    assert_eq!(p1.kind, JobKind::Import);
    assert!(p1.cancellable);
    assert!(!p1.label.is_empty());
    let p2 = job_fortschritt(&cat, &mut rest, job, |p| p.phase == 2);
    assert_eq!((p2.done, p2.total, p2.failed), (0, 8, 0));
    cat.cancel(job);
    let (kind, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(kind, JobKind::Import);
    assert!(s.cancelled);
    assert_eq!(s.added, 8);
    cat.__hold_phase2(false);
    // Unbekannter Job: ohne Wirkung.
    cat.cancel(lumen_catalog::JobId(9_999));

    // Ohne Abbruch: Fortschritt bis total, JobDone nicht abgebrochen.
    let job = cat.import_folder(root);
    let (kind, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(kind, JobKind::Rescan);
    assert!(!s.cancelled);
    // Letzter Fortschritt der Phase 2: fertig.
    let letzte = rest
        .iter()
        .rev()
        .find_map(|e| match e {
            CatalogEvent::Job(p) if p.job == job && p.phase == 2 => Some(p.clone()),
            _ => None,
        })
        .expect("Fortschritt Phase 2");
    assert_eq!(letzte.done, letzte.total);
    ohne_fehler(&rest);
    cat.shutdown();
}

struct JedesZweite;

impl ImportHook for JedesZweite {
    fn filter(&self, batch: &mut Vec<PathBuf>) {
        batch.sort();
        let mut i = 0;
        batch.retain(|_| {
            i += 1;
            i % 2 == 1
        });
    }
}

#[derive(Default)]
struct Mitschrift {
    importe: Mutex<Vec<(ImportId, u64)>>,
    meta: Mutex<Vec<ImageId>>,
}

impl ActionHook for Mitschrift {
    fn on_import_done(&self, import: ImportId, count: u64) {
        self.importe.lock().unwrap().push((import, count));
    }

    fn on_meta_changed(&self, ids: &[ImageId]) {
        self.meta.lock().unwrap().extend_from_slice(ids);
    }
}

#[test]
fn hook_filtert() {
    let t = TempDir::new("hook");
    let root = t.0.join("fotos");
    for i in 0..10 {
        datei(&root.join(format!("{i:02}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__hooks().register_import(Arc::new(JedesZweite));
    let mitschrift = Arc::new(Mitschrift::default());
    cat.__hooks().register_action(mitschrift.clone());
    let job = cat.import_folder(root);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 5);
    let namen: Vec<String> = namen_zustand(&t.paths())
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(namen, ["00.jpg", "02.jpg", "04.jpg", "06.jpg", "08.jpg"]);
    assert_eq!(
        *mitschrift.importe.lock().unwrap(),
        [(s.import_id.unwrap(), 5)]
    );
    let ids: Vec<ImageId> = ids_nach_name(&t.paths())
        .into_iter()
        .map(|(_, id)| ImageId(id))
        .collect();
    cat.set_meta(
        ids[..2].to_vec(),
        lumen_core::library::meta::ImageMetaPatch {
            rating: Some(3),
            ..Default::default()
        },
        1,
    );
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::MetaDone { req: 1, .. } => Some(()),
        _ => None,
    });
    assert_eq!(*mitschrift.meta.lock().unwrap(), ids[..2]);
    cat.shutdown();
}
