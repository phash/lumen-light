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

/// Zwei Jobs wollen dieselben Bilder in Phase 2: der zweite zaehlt sie mit
/// und meldet sein Ende erst, wenn sie fertig sind.
#[test]
fn geteilte_bilder_zaehlen_fuer_beide_jobs() {
    let t = TempDir::new("geteilt");
    let root = t.0.join("fotos");
    for i in 0..6 {
        datei(&root.join(format!("{i}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__hold_phase2(true);
    let a = cat.import_folder(root.clone());
    job_fortschritt(&cat, &mut rest, a, |p| p.phase == 2);
    let b = cat.import_folder(root);
    let p = job_fortschritt(&cat, &mut rest, b, |p| p.phase == 2);
    assert_eq!(p.total, 6, "Bilder des ersten Jobs zaehlen mit");
    cat.__hold_phase2(false);
    let (kind, s) = job_ende(&cat, &mut rest, b);
    assert_eq!(kind, JobKind::Rescan);
    assert!(!s.cancelled);
    let offen: i64 = wert(
        &t.paths(),
        "SELECT count(*) FROM images WHERE meta_state <> 'done'",
    );
    assert_eq!(offen, 0, "Ende erst nach allen Bildern");
    job_ende(&cat, &mut rest, a);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Abbruch des einen Jobs nimmt dem anderen die geteilten Bilder nicht weg.
#[test]
fn abbruch_eines_geteilten_jobs() {
    let t = TempDir::new("geteilt-abbruch");
    let root = t.0.join("fotos");
    for i in 0..6 {
        datei(&root.join(format!("{i}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__hold_phase2(true);
    let a = cat.import_folder(root.clone());
    job_fortschritt(&cat, &mut rest, a, |p| p.phase == 2);
    let b = cat.import_folder(root);
    job_fortschritt(&cat, &mut rest, b, |p| p.phase == 2);
    cat.cancel(a);
    let (_, s) = job_ende(&cat, &mut rest, a);
    assert!(s.cancelled);
    cat.__hold_phase2(false);
    let (_, s) = job_ende(&cat, &mut rest, b);
    assert!(!s.cancelled);
    let offen: i64 = wert(
        &t.paths(),
        "SELECT count(*) FROM images WHERE meta_state <> 'done'",
    );
    assert_eq!(offen, 0);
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

/// Decoder, der fuer `IIU\0`-Dateien beim Metadaten-Lesen panikt.
struct Panikmacher;

impl lumen_raw::Decoder for Panikmacher {
    fn id(&self) -> &str {
        "panik"
    }
    fn probe(&self, head: &[u8], _ext: &str) -> lumen_raw::Claim {
        if head.starts_with(b"IIU\0") {
            lumen_raw::Claim::Primary
        } else {
            lumen_raw::Claim::No
        }
    }
    fn embedded_preview(
        &self,
        _src: &lumen_raw::RawSource,
        _min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, lumen_raw::RawError> {
        panic!("Testpanik Vorschau");
    }
    fn read_meta(
        &self,
        _src: &lumen_raw::RawSource,
        _cx: &lumen_raw::TaskCx,
    ) -> Result<lumen_raw::RawMeta, lumen_raw::RawError> {
        panic!("Testpanik Metadaten");
    }
    fn decode(
        &self,
        _src: &lumen_raw::RawSource,
        _mode: lumen_raw::DecodeMode,
        _cx: &lumen_raw::TaskCx,
        _out: &mut dyn lumen_raw::ImageSink,
    ) -> Result<lumen_raw::RawMeta, lumen_raw::RawError> {
        panic!("Testpanik Decode");
    }
}

/// CATALOGA-3: eine Panik beim Lesen einer Datei beendet keinen Pool-Thread;
/// mit nur einem Hintergrund-Worker laeuft der Import trotzdem zu Ende.
#[test]
fn pool_ueberlebt_panik() {
    let t = TempDir::new("pool-panik");
    let root = t.0.join("fotos");
    datei(&root.join("a.jpg"), &jpeg());
    let mut kaputt = b"IIU\0".to_vec();
    kaputt.resize(4096, 0);
    datei(&root.join("b.rw2"), &kaputt);
    datei(&root.join("c.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let mut reg = lumen_raw::DecoderRegistry::empty();
    reg.register(Arc::new(Panikmacher), 0);
    reg.register(Arc::new(lumen_raw::ImageDecoder), 0);
    cat.__set_decoders(reg);
    cat.set_cpu(lumen_core::sched::CpuBudget::new(1, 1));
    let job = cat.import_folder(root.clone());
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 3, "{s:?}");
    assert_eq!(s.failed, 1, "{s:?}");
    let fertig: i64 = wert(
        &t.paths(),
        "SELECT count(*) FROM images WHERE meta_state = 'done'",
    );
    assert_eq!(fertig, 2);
    // Der Pool lebt weiter: ein zweiter Import laeuft ebenfalls durch.
    datei(&root.join("d.jpg"), &jpeg());
    let job = cat.import_folder(root);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 1, "{s:?}");
    cat.shutdown();
}
