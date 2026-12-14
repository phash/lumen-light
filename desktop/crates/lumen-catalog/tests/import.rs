//! Referenz-Import in drei Phasen (Plan N6 Task 8, Spec „Referenz-Import“,
//! Review Focus 2 und 3): Platzhalter, Metadaten/Format, Wurzeln, Abbruch,
//! Entfernen waehrend des Imports, Importer vor Watcher, Vorrang, Ende-Summe,
//! Platte voll, unlesbare Dateien, Quellen-Zaehler.

mod common;

use std::path::PathBuf;

use common::*;
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::walk::{Candidate, is_candidate};
use lumen_catalog::{DISK_FULL_TEXT, FolderId, ImageId, JobKind, VolumeKind};
use lumen_core::sched::CpuBudget;

fn zufall(n: usize, mut x: u64) -> Vec<u8> {
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// Kaputtes JPEG: Kennung passt, Kopf nicht lesbar → `read_meta` scheitert.
fn kaputtes_jpeg() -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0];
    v.extend([0u8; 12]);
    v
}

fn bild_ids(paths: &lumen_catalog::CatalogPaths) -> Vec<i64> {
    ids_nach_name(paths).into_iter().map(|(_, id)| id).collect()
}

#[test]
fn kandidaten_regeln() {
    assert_eq!(is_candidate("DSC_0001.NEF", false), Candidate::Image);
    assert_eq!(is_candidate("a.JpEg", false), Candidate::Image);
    assert_eq!(
        is_candidate("DSC_0001.NEF.lumen", false),
        Candidate::Sidecar
    );
    assert_eq!(is_candidate("DSC_0001.xmp", false), Candidate::Xmp);
    assert_eq!(is_candidate("DSC_0001.NEF.XMP", false), Candidate::Xmp);
    assert_eq!(is_candidate("notiz.txt", false), Candidate::Skip);
    assert_eq!(is_candidate(".versteckt.jpg", false), Candidate::Skip);
    assert_eq!(
        is_candidate(".lumen-tmp-0123456789abcdef-a.jpg", false),
        Candidate::Skip
    );
    assert_eq!(is_candidate("system.jpg", true), Candidate::Skip);
    assert_eq!(is_candidate("ohne_endung", false), Candidate::Skip);
}

#[test]
fn phase1_platzhalter() {
    let t = TempDir::new("phase1");
    let root = t.0.join("fotos");
    datei(&root.join("a/DSC_0001.NEF"), b"II*\0\x08\0\0\0");
    datei(&root.join("a/b.jpg"), &jpeg());
    datei(&root.join("sub/e.PNG"), &png());
    datei(&root.join("notiz.txt"), b"x");
    datei(&root.join(".versteckt/x.jpg"), &jpeg());
    datei(&root.join(".y.jpg"), &jpeg());
    datei(&root.join(".lumen-tmp-x"), b"x");
    datei(&root.join(".lumen-tmp-0123456789abcdef-z.jpg"), &jpeg());
    datei(&root.join("a/DSC_0001.NEF.lumen"), b"x");
    datei(&root.join("a/DSC_0001.xmp"), b"x");
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__hold_phase2(true);
    let job = cat.import_folder(root.clone());
    warte(&cat, &mut rest, |e| {
        matches!(e, CatalogEvent::ImagesAdded).then_some(())
    });
    assert_eq!(
        namen_zustand(&t.paths()),
        [
            ("DSC_0001.NEF".to_owned(), "pending".to_owned()),
            ("b.jpg".to_owned(), "pending".to_owned()),
            ("e.PNG".to_owned(), "pending".to_owned()),
        ]
    );
    let p = job_fortschritt(&cat, &mut rest, job, |p| p.phase == 2);
    assert_eq!((p.kind, p.total), (JobKind::Import, 3));
    // Ordner: Wurzel, a, sub (versteckte nicht).
    let n: i64 = wert(&t.paths(), "SELECT count(*) FROM folders");
    assert_eq!(n, 3);
    let wurzeln: i64 = wert(&t.paths(), "SELECT count(*) FROM folders WHERE is_root = 1");
    assert_eq!(wurzeln, 1);
    cat.__hold_phase2(false);
    let (kind, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(kind, JobKind::Import);
    assert_eq!((s.added, s.skipped, s.cancelled), (3, 0, false));
    assert!(s.import_id.is_some());
    ohne_fehler(&rest);
    cat.shutdown();
}

#[cfg(unix)]
#[test]
fn nicht_utf8_uebersprungen() {
    use std::os::unix::ffi::OsStrExt;
    let t = TempDir::new("utf8");
    let root = t.0.join("fotos");
    datei(&root.join("ok.jpg"), &jpeg());
    datei(&root.join(std::ffi::OsStr::from_bytes(b"\xff.nef")), b"x");
    datei(&root.join(std::ffi::OsStr::from_bytes(b"\xfe.txt")), b"x");
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!((s.added, s.unsupported_names), (1, 1));
    let n: i64 = wert(&t.paths(), "SELECT count(*) FROM images");
    assert_eq!(n, 1);
    cat.shutdown();
}

#[cfg(windows)]
#[test]
fn nicht_utf8_uebersprungen() {
    eprintln!("SKIP nicht_utf8_uebersprungen (Windows)");
}

#[cfg(unix)]
#[test]
fn symlink_schleife_nicht_verfolgt() {
    let t = TempDir::new("schleife");
    let root = t.0.join("fotos");
    datei(&root.join("a/img.jpg"), &jpeg());
    std::os::unix::fs::symlink(&root, root.join("a/schleife")).unwrap();
    std::os::unix::fs::symlink(root.join("a/img.jpg"), root.join("link.jpg")).unwrap();
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 1);
    let n: i64 = wert(&t.paths(), "SELECT count(*) FROM folders");
    assert_eq!(n, 2, "Wurzel und a, kein Ordner hinter dem Link");
    cat.shutdown();
}

#[cfg(windows)]
#[test]
fn symlink_schleife_nicht_verfolgt() {
    eprintln!("SKIP symlink_schleife_nicht_verfolgt (Windows)");
}

/// Symbolischer Link `link` → `ziel` (unter Windows braucht das Rechte, dort
/// laufen nur die uebrigen Wege).
#[cfg(unix)]
fn verweis_auf(ziel: &std::path::Path, link: &std::path::Path) -> Option<PathBuf> {
    std::os::unix::fs::symlink(ziel, link).unwrap();
    Some(link.to_path_buf())
}

#[cfg(not(unix))]
fn verweis_auf(_ziel: &std::path::Path, _link: &std::path::Path) -> Option<PathBuf> {
    None
}

#[test]
fn import_ueber_symlink_keine_doppelten() {
    let t = TempDir::new("zwei-pfade");
    let root = t.0.join("fotos");
    datei(&root.join("sub/x.jpg"), &jpeg());
    datei(&root.join("y.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.clone());
    let (kind, s) = job_ende(&cat, &mut rest, job);
    assert_eq!((kind, s.added), (JobKind::Import, 2));
    let vorher = ids_nach_name(&t.paths());
    let ordner: i64 = wert(&t.paths(), "SELECT count(*) FROM folders");

    let wege: Vec<PathBuf> = [
        PathBuf::from(format!("{}/./fotos", t.0.display())),
        PathBuf::from(format!("{}/", root.display())),
        root.join("sub").join(".."),
    ]
    .into_iter()
    .chain(verweis_auf(&root, &t.0.join("verweis")))
    .collect();
    for weg in wege {
        let job = cat.import_folder(weg.clone());
        let (kind, s) = job_ende(&cat, &mut rest, job);
        assert_eq!(kind, JobKind::Rescan, "{weg:?}");
        assert_eq!(s.added, 0, "{weg:?}");
        assert!(
            rest.iter().all(|e| match e {
                CatalogEvent::Job(p) if p.job == job => p.kind == JobKind::Rescan,
                _ => true,
            }),
            "{weg:?}: {rest:?}"
        );
        assert_eq!(ids_nach_name(&t.paths()), vorher, "{weg:?}");
        let n: i64 = wert(&t.paths(), "SELECT count(*) FROM folders");
        assert_eq!(n, ordner, "{weg:?}");
    }
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn phase2_metadaten_und_format() {
    let t = TempDir::new("phase2");
    let root = t.0.join("fotos");
    datei(&root.join("echt.jpg"), &jpeg());
    datei(&root.join("verkleidet.nef"), &jpeg());
    datei(
        &root.join("zufall.nef"),
        &zufall(4096, 0x9E37_79B9_7F4A_7C15),
    );
    datei(&root.join("bild.png"), &png());
    let raw = lumen_raw::testutil::fixture("Nikon_D7100.NEF");
    if raw.is_none() {
        assert!(
            !lumen_raw::testutil::require_fixtures(),
            "Nikon_D7100.NEF fehlt"
        );
    }
    if let Some(nef) = &raw {
        std::fs::copy(nef, root.join("d7100.NEF")).unwrap();
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.failed, 0, "{:?}", s.errors);
    let c = direkt(&t.paths());
    let zeile = |name: &str| -> (String, String, Option<i64>, Option<i64>) {
        c.query_row(
            "SELECT format, meta_state, width, height FROM images WHERE file_name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
    };
    for (name, format) in [
        ("echt.jpg", "jpeg"),
        ("verkleidet.nef", "jpeg"),
        ("bild.png", "png"),
    ] {
        let (f, m, w, h) = zeile(name);
        assert_eq!((f.as_str(), m.as_str()), (format, "done"), "{name}");
        assert!(
            w.is_some_and(|w| w > 0) && h.is_some_and(|h| h > 0),
            "{name}"
        );
    }
    let (f, m, _, _) = zeile("zufall.nef");
    assert_eq!((f.as_str(), m.as_str()), ("unknown", "done"));
    if raw.is_some() {
        let (f, m, w, _) = zeile("d7100.NEF");
        assert_eq!((f.as_str(), m.as_str()), ("raw:nef", "done"));
        assert!(w.is_some());
        let (make, model, cap, sort): (String, String, Option<i64>, i64) = c
            .query_row(
                "SELECT make, model, captured_at, sort_time FROM images WHERE file_name = 'd7100.NEF'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert!(make.to_uppercase().contains("NIKON"), "{make}");
        assert!(model.contains("D7100"), "{model}");
        assert_eq!(cap, Some(sort), "sort_time = captured_at");
        eprintln!("phase2_metadaten_und_format: RAW geprueft (1 Datei)");
    }
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn elternordner_wird_wurzel() {
    let t = TempDir::new("eltern");
    let root = t.0.join("fotos");
    datei(&root.join("2026/a.jpg"), &jpeg());
    datei(&root.join("b.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.join("2026"));
    job_ende(&cat, &mut rest, job);
    let a_vorher: i64 = wert(
        &t.paths(),
        "SELECT id FROM images WHERE file_name = 'a.jpg'",
    );
    let alt: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
    let job = cat.import_folder(root);
    let (kind, s) = job_ende(&cat, &mut rest, job);
    assert_eq!((kind, s.added), (JobKind::Import, 1));
    let a_nachher: i64 = wert(
        &t.paths(),
        "SELECT id FROM images WHERE file_name = 'a.jpg'",
    );
    assert_eq!(a_vorher, a_nachher, "Bild behaelt seine ID");
    let (is_root, parent): (bool, Option<i64>) = direkt(&t.paths())
        .query_row(
            "SELECT is_root, parent_id FROM folders WHERE id = ?1",
            [alt],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(!is_root, "alte Wurzel ist Unterordner");
    let neu: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
    assert_eq!(parent, Some(neu));
    let wurzeln: i64 = wert(&t.paths(), "SELECT count(*) FROM folders WHERE is_root = 1");
    assert_eq!(wurzeln, 1);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Elternordner wird Wurzel, der Durchlauf erreicht die alte Wurzel aber nie
/// (Abbruch davor): sie haengt trotzdem unter der neuen Wurzel.
#[test]
fn alte_wurzel_eingehaengt_trotz_abbruch() {
    let t = TempDir::new("eltern-abbruch");
    let root = t.0.join("fotos");
    datei(&root.join("zz/a.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.join("zz"));
    job_ende(&cat, &mut rest, job);
    let alt: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
    // Mehr als ein Buendel vor `zz` (sortierter Durchlauf).
    for i in 0..300 {
        datei(&root.join(format!("a{i:03}.jpg")), b"");
    }
    cat.__writer_barrier();
    rest.clear();
    cat.__hold_phase1(true);
    let job = cat.import_folder(root);
    warte(&cat, &mut rest, |e| {
        matches!(e, CatalogEvent::ImagesAdded).then_some(())
    });
    cat.cancel(job);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert!(s.cancelled);
    cat.__hold_phase1(false);
    let neu: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
    assert_ne!(neu, alt);
    let (is_root, parent): (bool, Option<i64>) = direkt(&t.paths())
        .query_row(
            "SELECT is_root, parent_id FROM folders WHERE id = ?1",
            [alt],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((is_root, parent), (false, Some(neu)), "alte Wurzel im Baum");
    let ohne_eltern: i64 = wert(
        &t.paths(),
        "SELECT count(*) FROM folders WHERE is_root = 0 AND parent_id IS NULL",
    );
    assert_eq!(ohne_eltern, 0);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Versteckter Ordner war eigene Wurzel, dann kommt der Elternordner dazu:
/// der Durchlauf betritt ihn nicht, er haengt trotzdem im Baum, und seine
/// Bilder werden nie als „fehlt“ markiert.
#[test]
fn versteckte_alte_wurzel_nicht_fehlend() {
    let t = TempDir::new("eltern-versteckt");
    let root = t.0.join("fotos");
    datei(&root.join(".versteckt/a.jpg"), &jpeg());
    datei(&root.join("b.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.join(".versteckt"));
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 1);
    let alt: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
    for runde in 0..2 {
        let job = cat.import_folder(root.clone());
        let (kind, _) = job_ende(&cat, &mut rest, job);
        let erwartet = if runde == 0 {
            JobKind::Import
        } else {
            JobKind::Rescan
        };
        assert_eq!(kind, erwartet);
        let neu: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
        let parent: Option<i64> = direkt(&t.paths())
            .query_row("SELECT parent_id FROM folders WHERE id = ?1", [alt], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(parent, Some(neu), "Runde {runde}");
        let fehlt: i64 = wert(&t.paths(), "SELECT count(*) FROM images WHERE missing = 1");
        assert_eq!(fehlt, 0, "Runde {runde}");
    }
    ohne_fehler(&rest);
    cat.shutdown();
}

/// N8 I1: Exporte neben dem Original (`<ordner>/Export/`) kommen nie in den
/// Katalog; eine Wurzel, die selbst so heisst, wird normal importiert.
#[test]
fn export_unterordner_nicht_importiert() {
    let t = TempDir::new("export-ordner");
    let root = t.0.join("fotos");
    let ex = lumen_export::EXPORT_DIR;
    datei(&root.join("a/b.jpg"), &jpeg());
    datei(&root.join(format!("a/{ex}/b.jpg")), &jpeg());
    datei(&root.join(format!("{ex}/c.jpg")), &jpeg());
    datei(&root.join(format!("{ex}/tiefer/d.jpg")), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.clone());
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 1);
    assert_eq!(
        namen_zustand(&t.paths())
            .into_iter()
            .map(|(n, _)| n)
            .collect::<Vec<_>>(),
        vec!["b.jpg".to_owned()]
    );
    // Ordner: Wurzel und a, kein Export.
    let n: i64 = wert(&t.paths(), "SELECT count(*) FROM folders");
    assert_eq!(n, 2);
    // Eine Wurzel, die selbst so heisst, ist ein normaler Import.
    let root2 = t.0.join(ex);
    datei(&root2.join("x.jpg"), &jpeg());
    let job = cat.import_folder(root2);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 1);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn wiederholung_idempotent() {
    let t = TempDir::new("idempotent");
    let root = t.0.join("fotos");
    for i in 0..5 {
        datei(&root.join(format!("x/{i}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.clone());
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 5);
    let vorher = ids_nach_name(&t.paths());
    let zustand = namen_zustand(&t.paths());
    for _ in 0..2 {
        let job = cat.import_folder(root.clone());
        let (kind, s) = job_ende(&cat, &mut rest, job);
        assert_eq!(
            (kind, s.added, s.skipped, s.failed),
            (JobKind::Rescan, 0, 5, 0)
        );
        assert_eq!(ids_nach_name(&t.paths()), vorher);
        assert_eq!(namen_zustand(&t.paths()), zustand);
    }
    let imports: i64 = wert(&t.paths(), "SELECT count(*) FROM imports WHERE added > 0");
    assert_eq!(imports, 1);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn abbruch_und_fortsetzen() {
    let t = TempDir::new("abbruch");
    let root = t.0.join("fotos");
    for i in 0..10 {
        datei(&root.join(format!("{i:02}.jpg")), &jpeg());
    }
    let (cat, fake, mut rest) = katalog(&t, Vec::new());
    cat.__hold_phase1(true);
    let job = cat.import_folder(root);
    warte(&cat, &mut rest, |e| {
        matches!(e, CatalogEvent::ImagesAdded).then_some(())
    });
    cat.cancel(job);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert!(s.cancelled);
    let cancelled: i64 = wert(&t.paths(), "SELECT cancelled FROM imports");
    assert_eq!(cancelled, 1);
    let zustand = namen_zustand(&t.paths());
    assert_eq!(zustand.len(), 10, "Zeilen bleiben");
    assert!(zustand.iter().all(|(_, m)| m == "pending"));
    cat.shutdown();

    // Neuer Start: Phase 2 laeuft fuer die pending-Zeilen weiter (Phase 3
    // ebenso, auf dem festen Volume).
    let cat = lumen_catalog::Catalog::new_with_volumes(t.paths(), still(), Box::new(fake));
    let mut rest = Vec::new();
    warte_db(&cat, &mut rest, || {
        namen_zustand(&t.paths()).iter().all(|(_, m)| m == "done")
    });
    warte_db(&cat, &mut rest, || {
        wert::<i64>(
            &t.paths(),
            "SELECT count(*) FROM images WHERE hash_state = 'done'",
        ) == 10
    });
    // Das Fortsetzen ist kein Import: keine Ende-Ansage, kein ImportDone.
    let (kind, s) = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::JobDone { kind, summary, .. } if *kind != JobKind::Hashes => {
            Some((*kind, summary.clone()))
        }
        _ => None,
    });
    assert_eq!((kind, s.import_id), (JobKind::Reconcile, None));
    let als_import = rest.iter().any(|e| {
        matches!(e, CatalogEvent::Job(p) if p.kind == JobKind::Import)
            || matches!(
                e,
                CatalogEvent::JobDone {
                    kind: JobKind::Import,
                    ..
                }
            )
    });
    assert!(!als_import, "{rest:?}");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn entfernen_waehrend_import() {
    let t = TempDir::new("entfernen");
    let root = t.0.join("fotos");
    for i in 0..20 {
        datei(&root.join(format!("s/{i:02}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__hold_phase2(true);
    let job = cat.import_folder(root);
    job_fortschritt(&cat, &mut rest, job, |p| p.phase == 2);
    let wurzel: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
    cat.remove_folder(FolderId(wurzel), 77);
    let ok = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::MetaDone { req: 77, result } => Some(result.clone()),
        _ => None,
    });
    assert_eq!(ok, Ok(()));
    cat.__hold_phase2(false);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert!(s.cancelled);
    cat.__writer_barrier();
    std::thread::sleep(std::time::Duration::from_millis(100));
    cat.__writer_barrier();
    let n: i64 = wert(&t.paths(), "SELECT count(*) FROM images");
    assert_eq!(n, 0);
    let f: i64 = wert(&t.paths(), "SELECT count(*) FROM folders");
    assert_eq!(f, 0);
    let removed = rest
        .iter()
        .any(|e| matches!(e, CatalogEvent::ImagesRemoved(ids) if ids.len() == 20));
    assert!(removed, "{rest:?}");
    rest.extend(cat.poll());
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn importer_vor_watcher() {
    let t = TempDir::new("watcher");
    let root = t.0.join("fotos");
    datei(&root.join("a.jpg"), &jpeg());
    datei(&root.join("b.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let id = cat
        .__insert_from_watcher(kanonisch(&root.join("a.jpg")))
        .expect("Watcher-Zeile");
    // Zweimal: DO NOTHING.
    assert_eq!(
        cat.__insert_from_watcher(kanonisch(&root.join("a.jpg"))),
        Some(id)
    );
    let import: Option<i64> = wert(&t.paths(), "SELECT import_id FROM images");
    assert_eq!(import, None);
    let job = cat.import_folder(root);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 2, "added zaehlt der Importer");
    let c = direkt(&t.paths());
    let (n, imp, meta): (i64, Option<i64>, String) = c
        .query_row(
            "SELECT (SELECT count(*) FROM images WHERE file_name = 'a.jpg'), import_id, meta_state
             FROM images WHERE id = ?1",
            [id.0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(imp, s.import_id.map(|i| i.0));
    assert_eq!(meta, "done", "Importer-Metadaten");
    let added: i64 = wert(&t.paths(), "SELECT added FROM imports");
    assert_eq!(added, 2);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn vorrang_sichtbare() {
    let t = TempDir::new("vorrang");
    let root = t.0.join("fotos");
    for i in 0..12 {
        datei(&root.join(format!("{i:02}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.set_cpu(CpuBudget::new(1, 1));
    cat.__hold_phase2(true);
    let job = cat.import_folder(root);
    job_fortschritt(&cat, &mut rest, job, |p| p.phase == 2);
    let ids = bild_ids(&t.paths());
    let sichtbar: Vec<ImageId> = ids[9..].iter().rev().map(|&i| ImageId(i)).collect();
    cat.prioritize(sichtbar.clone());
    cat.__hold_phase2(false);
    job_ende(&cat, &mut rest, job);
    let reihe = cat.__phase2_order();
    // Jedes Bild mindestens einmal; laeuft die Wiederaufnahme des Start-
    // Abgleichs erst nach Phase 1 (Windows-VM unter Last: 14 statt 12),
    // bearbeitet sie dieselben Bilder ein zweites Mal (wie
    // `sichtbare_sofort_geschrieben`).
    let verschieden: std::collections::HashSet<ImageId> = reihe.iter().copied().collect();
    assert_eq!(verschieden.len(), 12, "{reihe:?}");
    assert!(reihe.len() >= 12, "{reihe:?}");
    assert_eq!(reihe[..3], sichtbar[..], "{reihe:?}");
    let erledigt: i64 = wert(
        &t.paths(),
        &format!(
            "SELECT count(*) FROM images WHERE meta_state = 'done' AND id IN ({}, {}, {})",
            sichtbar[0].0, sichtbar[1].0, sichtbar[2].0
        ),
    );
    assert_eq!(erledigt, 3);
    cat.shutdown();
}

/// Manuel 2026-12-09 (1A): die Sichtbaren-Liste kommt oft, bevor Phase 2
/// ihre Bilder einstellt (erster Bildschirm nach dem Start, Wiederaufnahme
/// liest erst die `pending`-Zeilen). Ein Pool-Thread, der in der Zwischenzeit
/// nachschaut, darf sie nicht verwerfen.
#[test]
fn vorrang_vor_dem_einstellen() {
    let t = TempDir::new("vorrang-frueh");
    let root = t.0.join("fotos");
    for i in 0..12 {
        datei(&root.join(format!("{i:02}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.set_cpu(CpuBudget::new(1, 1));
    cat.__hold_phase1(true);
    // Der Pool nimmt nichts, bevor die Liste da ist: in der Windows-VM
    // stellte eine Wiederaufnahme die `pending`-Zeilen schon waehrend
    // Phase 1 ein, und der Pool las 1 und 2 vor `prioritize`.
    cat.__hold_phase2(true);
    let job = cat.import_folder(root);
    let t0 = std::time::Instant::now();
    let ids = loop {
        let ids = bild_ids(&t.paths());
        if ids.len() == 12 {
            break ids;
        }
        assert!(t0.elapsed() < std::time::Duration::from_secs(10), "Phase 1");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let sichtbar: Vec<ImageId> = ids[9..].iter().rev().map(|&i| ImageId(i)).collect();
    cat.prioritize(sichtbar.clone());
    cat.__hold_phase2(false);
    // Der Pool schaut alle 50 ms in die (meist noch leere) Warteschlange.
    std::thread::sleep(std::time::Duration::from_millis(200));
    cat.__hold_phase1(false);
    job_ende(&cat, &mut rest, job);
    let reihe = cat.__phase2_order();
    assert_eq!(reihe.len(), 12);
    assert_eq!(reihe[..3], sichtbar[..], "{reihe:?}");
    cat.shutdown();
}

/// Manuel 2026-12-09 (1A): ein sichtbares Bild wartet nicht auf das
/// 50-ms-Buendel von Phase 2, sein Ergebnis geht sofort an den Writer.
#[test]
fn sichtbare_sofort_geschrieben() {
    let t = TempDir::new("vorrang-sofort");
    let root = t.0.join("fotos");
    for i in 0..12 {
        datei(&root.join(format!("{i:02}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.set_cpu(CpuBudget::new(1, 1));
    cat.__hold_phase2(true);
    let job = cat.import_folder(root);
    job_fortschritt(&cat, &mut rest, job, |p| p.phase == 2);
    let ids = bild_ids(&t.paths());
    let sichtbar: Vec<ImageId> = ids[9..].iter().rev().map(|&i| ImageId(i)).collect();
    cat.prioritize(sichtbar);
    cat.__hold_phase2(false);
    job_ende(&cat, &mut rest, job);
    let b = cat.__phase2_bundles();
    // Mindestens die 12 des Imports; laeuft die Wiederaufnahme des Start-
    // Abgleichs erst nach Phase 1 (Windows-VM unter Last: [1, 1, 1, 9, 12]),
    // abonniert sie dieselben Bilder und schreibt ein eigenes Buendel.
    assert!(b.iter().sum::<usize>() >= 12, "{b:?}");
    assert_eq!(b[..3], [1, 1, 1], "je sichtbares Bild ein Buendel: {b:?}");
    cat.shutdown();
}

#[test]
fn ende_summary() {
    let t = TempDir::new("summe");
    let root = t.0.join("fotos");
    for i in 0..205 {
        datei(&root.join(format!("kaputt/{i:03}.jpg")), &kaputtes_jpeg());
    }
    for i in 0..7 {
        datei(&root.join(format!("gut/{i}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.clone());
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(
        (s.added, s.skipped, s.failed, s.cancelled),
        (212, 0, 205, false)
    );
    assert_eq!(s.errors.len(), 200);
    assert_eq!(s.errors_more, 5);
    assert!(
        s.errors
            .iter()
            .all(|(p, msg)| p.starts_with(kanonisch(&root)) && !msg.is_empty())
    );
    let failed: i64 = wert(
        &t.paths(),
        "SELECT count(*) FROM images WHERE meta_state = 'failed'",
    );
    assert_eq!(failed, 205);
    let (added, f, fin): (i64, i64, Option<i64>) = direkt(&t.paths())
        .query_row("SELECT added, failed, finished_at FROM imports", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((added, f), (212, 205));
    assert!(fin.is_some());
    cat.shutdown();
}

#[test]
fn platte_voll_bricht_import_ab() {
    let t = TempDir::new("voll");
    let root = t.0.join("fotos");
    for i in 0..300 {
        datei(&root.join(format!("{i:03}.jpg")), b"x");
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__hold_phase1(true);
    let job = cat.import_folder(root);
    warte(&cat, &mut rest, |e| {
        matches!(e, CatalogEvent::ImagesAdded).then_some(())
    });
    cat.__inject_sqlite_full();
    cat.__hold_phase1(false);
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert!(s.cancelled);
    assert!(
        s.errors.iter().any(|(_, msg)| msg == DISK_FULL_TEXT),
        "{:?}",
        s.errors
    );
    let n: i64 = wert(&t.paths(), "SELECT count(*) FROM images");
    assert_eq!(n, 256, "erstes Buendel bleibt");
    let cancelled: i64 = wert(&t.paths(), "SELECT cancelled FROM imports");
    assert_eq!(cancelled, 1);
    cat.shutdown();
}

#[cfg(unix)]
#[test]
fn unlesbare_datei_failed() {
    use std::os::unix::fs::PermissionsExt;
    let t = TempDir::new("unlesbar");
    let root = t.0.join("fotos");
    let gesperrt = root.join("gesperrt.jpg");
    datei(&gesperrt, &jpeg());
    datei(&root.join("ok.jpg"), &jpeg());
    std::fs::set_permissions(&gesperrt, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&gesperrt).is_ok() {
        eprintln!("SKIP unlesbare_datei_failed (root)");
        return;
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.clone());
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!((s.added, s.failed), (2, 1));
    assert_eq!(s.errors.len(), 1);
    assert_eq!(s.errors[0].0, kanonisch(&root).join("gesperrt.jpg"));
    assert_eq!(
        namen_zustand(&t.paths()),
        [
            ("gesperrt.jpg".to_owned(), "failed".to_owned()),
            ("ok.jpg".to_owned(), "done".to_owned()),
        ]
    );
    std::fs::set_permissions(&gesperrt, std::fs::Permissions::from_mode(0o644)).unwrap();
    cat.shutdown();
}

#[cfg(windows)]
#[test]
fn unlesbare_datei_failed() {
    eprintln!("SKIP unlesbare_datei_failed (Windows)");
}

#[test]
fn quellen_zaehler() {
    let t = TempDir::new("zaehler");
    let root = t.0.join("fotos");
    for i in 0..4 {
        datei(&root.join(format!("{i}.jpg")), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.clone());
    let (_, s) = job_ende(&cat, &mut rest, job);
    let import = s.import_id.expect("import_id");
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SourceCounts {
            all: 4,
            last_import: Some((i, 4)),
            missing: 0,
        } if *i == import => Some(()),
        _ => None,
    });
    std::fs::remove_file(root.join("2.jpg")).unwrap();
    let wurzel: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
    let job = cat.rescan_folder(FolderId(wurzel));
    let (kind, _) = job_ende(&cat, &mut rest, job);
    assert_eq!(kind, JobKind::Rescan);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SourceCounts {
            all: 4, missing: 1, ..
        } => Some(()),
        _ => None,
    });
    let fehlt: String = wert(&t.paths(), "SELECT file_name FROM images WHERE missing = 1");
    assert_eq!(fehlt, "2.jpg");
    // Datei wieder da: missing = 0.
    datei(&root.join("2.jpg"), &jpeg());
    let job = cat.rescan_folder(FolderId(wurzel));
    job_ende(&cat, &mut rest, job);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SourceCounts {
            all: 4, missing: 0, ..
        } => Some(()),
        _ => None,
    });
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn wechseldatentraeger_liest_ohne_mmap() {
    // A43: Phase 2 liest auf Removable mit open_read; Ergebnis gleich.
    let t = TempDir::new("removable");
    let karte = t.0.join("stick");
    datei(&karte.join("DCIM/a.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &karte, VolumeKind::Removable)],
    );
    let job = cat.import_folder(karte.join("DCIM"));
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!((s.added, s.failed), (1, 0));
    let (m, kind): (String, String) = direkt(&t.paths())
        .query_row(
            "SELECT i.meta_state, v.kind FROM images i JOIN folders f ON f.id = i.folder_id
             JOIN volumes v ON v.id = f.volume_id",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((m.as_str(), kind.as_str()), ("done", "removable"));
    cat.shutdown();
}

/// CATALOGA-8: scheitert `stat` einer Bilddatei mit einem anderen Fehler als
/// „gibt es nicht“ (hier `EACCES`: Ordner ohne x-Recht), wird sie beim
/// Neu-Einlesen nicht als fehlend markiert.
#[cfg(unix)]
#[test]
fn stat_fehler_nicht_fehlt() {
    use std::os::unix::fs::PermissionsExt;
    let t = TempDir::new("stat-fehler");
    let root = t.0.join("fotos");
    let sub = root.join("sub");
    datei(&sub.join("a.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root.clone());
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.added, 1, "{s:?}");
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o444)).unwrap();
    // Root sieht alles: dann prueft der Test nichts.
    let gesperrt = std::fs::metadata(sub.join("a.jpg")).is_err();
    let job = cat.import_folder(root);
    let (_, s) = job_ende(&cat, &mut rest, job);
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !gesperrt {
        eprintln!("SKIP stat_fehler_nicht_fehlt (laeuft als root)");
        return;
    }
    assert_eq!(s.failed, 1, "{s:?}");
    let fehlt: i64 = wert(&t.paths(), "SELECT count(*) FROM images WHERE missing = 1");
    assert_eq!(fehlt, 0);
    cat.shutdown();
}
