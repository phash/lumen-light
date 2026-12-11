//! Hash-Job (Plan N6 Task 8, Spec „Hash-Job“, A24): SHA-256 wie
//! `sha256_file`, Aenderung waehrend des Hashens verwirft, Pause waehrend eines
//! Imports, Wechseldatentraeger nicht automatisch, Fingerabdruck aus dem
//! Editor.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::*;
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::{ImageId, JobKind, VolumeKind};
use lumen_raw::TaskCx;
use lumen_raw::hash::sha256_file;

fn hash_von(paths: &lumen_catalog::CatalogPaths, name: &str) -> (String, Option<Vec<u8>>) {
    direkt(paths)
        .query_row(
            "SELECT hash_state, content_sha256 FROM images WHERE file_name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

fn alle_gehasht(paths: &lumen_catalog::CatalogPaths, n: i64) -> bool {
    wert::<i64>(
        paths,
        "SELECT count(*) FROM images WHERE hash_state = 'done'",
    ) == n
}

#[test]
fn hash_gleich_sha256_file() {
    let t = TempDir::new("hash");
    let root = t.0.join("fotos");
    datei(&root.join("a.jpg"), &jpeg());
    datei(&root.join("b.png"), &png());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.clone());
    job_ende(&cat, &mut rest, job);
    warte_db(&cat, &mut rest, || alle_gehasht(&t.paths(), 2));
    for name in ["a.jpg", "b.png"] {
        let erwartet = sha256_file(&root.join(name), &TaskCx::default()).unwrap();
        let (state, sha) = hash_von(&t.paths(), name);
        assert_eq!(state, "done");
        assert_eq!(sha.as_deref(), Some(&erwartet[..]), "{name}");
    }
    // Der Hash-Job meldet sich wie jeder Job.
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::JobDone {
            kind: JobKind::Hashes,
            ..
        } => Some(()),
        _ => None,
    });
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn aenderung_waehrend_hash_verwirft() {
    let t = TempDir::new("hash-aenderung");
    let root = t.0.join("fotos");
    let pfad = root.join("a.jpg");
    datei(&pfad, &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let einmal = Arc::new(AtomicBool::new(true));
    let e = Arc::clone(&einmal);
    cat.__on_hash(Some(Box::new(move |p: &std::path::Path| {
        if e.swap(false, Ordering::SeqCst) {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(p).unwrap();
            f.write_all(b"angehaengt").unwrap();
            f.sync_all().unwrap();
        }
    })));
    let job = cat.import_folder(root.clone());
    job_ende(&cat, &mut rest, job);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::JobDone {
            kind: JobKind::Hashes,
            ..
        } => Some(()),
        _ => None,
    });
    assert!(!einmal.load(Ordering::SeqCst), "Haken lief");
    let (state, sha) = hash_von(&t.paths(), "a.jpg");
    assert_eq!((state.as_str(), sha), ("pending", None), "verworfen");

    // Spaeter neu: Neu-Einlesen uebernimmt Groesse/mtime, dann passt der Hash.
    let wurzel: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
    let job = cat.rescan_folder(lumen_catalog::FolderId(wurzel));
    job_ende(&cat, &mut rest, job);
    warte_db(&cat, &mut rest, || alle_gehasht(&t.paths(), 1));
    let erwartet = sha256_file(&pfad, &TaskCx::default()).unwrap();
    assert_eq!(
        hash_von(&t.paths(), "a.jpg").1.as_deref(),
        Some(&erwartet[..])
    );
    cat.shutdown();
}

#[test]
fn pausiert_waehrend_import() {
    let t = TempDir::new("hash-pause");
    let root = t.0.join("fotos");
    for i in 0..6 {
        datei(&root.join(format!("{i}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__hold_phase2(true);
    let job = cat.import_folder(root);
    job_fortschritt(&cat, &mut rest, job, |p| p.phase == 2);
    std::thread::sleep(Duration::from_millis(400));
    let gehasht: i64 = wert(
        &t.paths(),
        "SELECT count(*) FROM images WHERE hash_state != 'pending'",
    );
    assert_eq!(gehasht, 0, "kein Hash waehrend Phase 2");
    assert!(
        !rest.iter().any(|e| matches!(
            e,
            CatalogEvent::Job(p) if p.kind == JobKind::Hashes
        )),
        "{rest:?}"
    );
    cat.__hold_phase2(false);
    job_ende(&cat, &mut rest, job);
    warte_db(&cat, &mut rest, || alle_gehasht(&t.paths(), 6));
    cat.shutdown();
}

#[test]
fn wechseldatentraeger_nicht_automatisch() {
    let t = TempDir::new("hash-removable");
    let fest = t.0.join("fotos");
    let stick = t.0.join("stick");
    datei(&fest.join("a.jpg"), &jpeg());
    datei(&stick.join("b.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &stick, VolumeKind::Removable)],
    );
    let j1 = cat.import_folder(stick);
    job_ende(&cat, &mut rest, j1);
    let j2 = cat.import_folder(fest);
    job_ende(&cat, &mut rest, j2);
    warte_db(&cat, &mut rest, || {
        hash_von(&t.paths(), "a.jpg").0 == "done"
    });
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::JobDone {
            kind: JobKind::Hashes,
            ..
        } => Some(()),
        _ => None,
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(hash_von(&t.paths(), "b.jpg"), ("pending".to_owned(), None));
    cat.shutdown();
}

#[test]
fn fingerprint_aus_editor() {
    let t = TempDir::new("hash-editor");
    let stick = t.0.join("stick");
    let pfad = stick.join("b.jpg");
    datei(&pfad, &jpeg());
    let (cat, _fake, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &stick, VolumeKind::Removable)],
    );
    let job = cat.import_folder(stick);
    job_ende(&cat, &mut rest, job);
    let (id, size, mtime): (i64, i64, i64) = direkt(&t.paths())
        .query_row("SELECT id, size, mtime_ns FROM images", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    let sha = sha256_file(&pfad, &TaskCx::default()).unwrap();
    // Groesse/mtime passen nicht: nichts uebernommen.
    cat.take_fingerprint(ImageId(id), size as u64, mtime + 1, [7; 32]);
    cat.__writer_barrier();
    assert_eq!(hash_von(&t.paths(), "b.jpg"), ("pending".to_owned(), None));
    cat.take_fingerprint(ImageId(id), size as u64, mtime, sha);
    cat.__writer_barrier();
    assert_eq!(
        hash_von(&t.paths(), "b.jpg"),
        ("done".to_owned(), Some(sha.to_vec()))
    );
    ohne_fehler(&rest);
    cat.shutdown();
}
