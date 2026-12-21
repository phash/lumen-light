//! Watcher und Abgleich (Plan N6 Task 18, Spec „Watcher und Abgleich“,
//! A24, A28, A29, A44, A61): echte notify-Ereignisse auf Temp-Ordnern
//! (Zeitlimit je Warten 10 s), Verschiebe-Erkennung per Inhalts-Hash,
//! inotify-Grenze, Wechseldatentraeger nur per Abgleich, offline ist nie
//! „fehlt“.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::reconcile::focus_due;
use lumen_catalog::{
    Catalog, CatalogPaths, FolderId, ImageId, ReconcileReason, ThumbCache, VolumeKind,
};
use lumen_core::library::meta::{ColorLabel, ImageMetaPatch};
use sha2::{Digest, Sha256};

// ------------------------------------------------------------ Helfer

/// Ordner `fotos` unter dem Temp-Ordner (kanonisch) mit diesen Dateien.
fn wurzel(t: &TempDir, dateien: &[(&str, Vec<u8>)]) -> PathBuf {
    let root = kanonisch(&t.0).join("fotos");
    std::fs::create_dir_all(&root).unwrap();
    for (rel, inhalt) in dateien {
        datei(&root.join(rel), inhalt);
    }
    root
}

/// Import und Warten auf das Ende.
fn importiere(cat: &Catalog, rest: &mut Vec<CatalogEvent>, root: &Path) {
    let job = cat.import_folder(root.to_path_buf());
    job_ende(cat, rest, job);
}

/// Wartet, bis der Watcher `root` ueberwacht.
fn warte_ueberwacht(cat: &Catalog, rest: &mut Vec<CatalogEvent>, root: &Path) {
    let ende = Instant::now() + WARTEN;
    while !cat.__watched_roots().iter().any(|p| p == root) {
        rest.extend(cat.poll());
        assert!(
            Instant::now() < ende,
            "Wurzel nicht ueberwacht: {:?}",
            cat.__watched_roots()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Bild-ID nach Dateiname.
fn id_von(paths: &CatalogPaths, name: &str) -> Option<i64> {
    direkt(paths)
        .query_row("SELECT id FROM images WHERE file_name = ?1", [name], |r| {
            r.get(0)
        })
        .ok()
}

fn spalte<T: rusqlite::types::FromSql>(paths: &CatalogPaths, id: i64, sql_spalte: &str) -> T {
    direkt(paths)
        .query_row(
            &format!("SELECT {sql_spalte} FROM images WHERE id = ?1"),
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

fn anzahl(paths: &CatalogPaths) -> i64 {
    wert(paths, "SELECT count(*) FROM images")
}

/// Ordner-ID nach `rel_path`-Endung.
fn ordner_id(paths: &CatalogPaths, rel_ende: &str) -> FolderId {
    let rels: Vec<(i64, String)> = {
        let c = direkt(paths);
        let mut st = c.prepare("SELECT id, rel_path FROM folders").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let (id, _) = rels
        .iter()
        .find(|(_, r)| r.ends_with(rel_ende))
        .unwrap_or_else(|| panic!("Ordner {rel_ende} fehlt: {rels:?}"));
    FolderId(*id)
}

/// Kurz warten und dabei Ereignisse einsammeln (fuer „passiert nicht“).
fn ruhe(cat: &Catalog, rest: &mut Vec<CatalogEvent>, ms: u64) {
    let ende = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < ende {
        rest.extend(cat.poll());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn moved(rest: &[CatalogEvent]) -> Vec<u64> {
    rest.iter()
        .filter_map(|e| match e {
            CatalogEvent::Moved { count } => Some(*count),
            _ => None,
        })
        .collect()
}

/// JPEG mit anderem Inhalt gleicher Groesse (Byte im COM-Segment).
fn jpeg_variante(salz: u8) -> Vec<u8> {
    let basis = jpeg();
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xFE, 0x00, 0x03, salz];
    out.extend(&basis[2..]);
    out
}

// ------------------------------------------------------------ Watcher

#[test]
fn erzeugen_erscheint() {
    let t = TempDir::new("w-erzeugen");
    let root = wurzel(&t, &[("A.JPG", jpeg())]);
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    datei(&root.join("B.JPG"), &jpeg_variante(1));
    datei(&root.join("sub/C.JPG"), &jpeg_variante(2));
    let p = t.paths();
    warte_db(&cat, &mut rest, || {
        id_von(&p, "B.JPG").is_some() && id_von(&p, "C.JPG").is_some()
    });
    warte(&cat, &mut rest, |e| {
        matches!(e, CatalogEvent::ImagesAdded).then_some(())
    });
    // Neue Zeilen laufen durch Phase 2 (Metadaten).
    warte_db(&cat, &mut rest, || {
        namen_zustand(&p).iter().all(|(_, m)| m == "done")
    });
    assert_eq!(anzahl(&p), 3);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn loeschen_fehlt() {
    let t = TempDir::new("w-loeschen");
    let root = wurzel(&t, &[("A.JPG", jpeg()), ("B.JPG", jpeg_variante(1))]);
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    std::fs::remove_file(root.join("A.JPG")).unwrap();
    warte_db(&cat, &mut rest, || spalte::<bool>(&p, a, "missing"));
    let b = id_von(&p, "B.JPG").unwrap();
    assert!(!spalte::<bool>(&p, b, "missing"));
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn umbenennen_behaelt_id_meta_edit() {
    let t = TempDir::new("w-umbenennen");
    let root = wurzel(&t, &[("A.JPG", jpeg())]);
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    cat.set_meta(
        vec![ImageId(a)],
        ImageMetaPatch {
            rating: Some(4),
            ..ImageMetaPatch::default()
        },
        1,
    );
    cat.upsert_edit(ImageId(a), &stand(0.5), jetzt_ms(), None, 2);
    cat.__writer_barrier();
    std::fs::rename(root.join("A.JPG"), root.join("C.JPG")).unwrap();
    warte_db(&cat, &mut rest, || id_von(&p, "C.JPG") == Some(a));
    assert_eq!(anzahl(&p), 1);
    assert_eq!(spalte::<i64>(&p, a, "rating"), 4);
    assert!(!spalte::<bool>(&p, a, "missing"));
    let edits: i64 = wert(&p, "SELECT count(*) FROM edits");
    assert_eq!(edits, 1);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn ordner_umbenennen_teilbaum() {
    let t = TempDir::new("w-ordner");
    let root = wurzel(
        &t,
        &[("sub/A.JPG", jpeg()), ("sub/tief/B.JPG", jpeg_variante(1))],
    );
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    let b = id_von(&p, "B.JPG").unwrap();
    let sub = ordner_id(&p, "fotos/sub");
    let tief = ordner_id(&p, "fotos/sub/tief");
    std::fs::rename(root.join("sub"), root.join("neu")).unwrap();
    warte_db(&cat, &mut rest, || {
        let rel: String = direkt(&p)
            .query_row(
                "SELECT rel_path FROM folders WHERE id = ?1",
                [tief.0],
                |r| r.get(0),
            )
            .unwrap_or_default();
        rel.ends_with("fotos/neu/tief")
    });
    let rel_sub: String = direkt(&p)
        .query_row("SELECT rel_path FROM folders WHERE id = ?1", [sub.0], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(rel_sub.ends_with("fotos/neu"), "{rel_sub}");
    assert_eq!(anzahl(&p), 2);
    assert_eq!(spalte::<i64>(&p, a, "folder_id"), sub.0);
    assert_eq!(spalte::<i64>(&p, b, "folder_id"), tief.0);
    assert!(!spalte::<bool>(&p, a, "missing"));
    assert!(!spalte::<bool>(&p, b, "missing"));
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn ordner_raus_und_zurueck_kehrt_wieder() {
    // Review Task 18: Ordner aus der Wurzel verschoben (Bilder fehlen) und
    // zurueck -> gleiche IDs, nichts fehlt, keine neuen Zeilen. Die
    // Ordnerzeile besteht noch, das Ereignis allein darf nicht nur den
    // Elternordner lesen.
    let t = TempDir::new("w-raus-zurueck");
    let root = wurzel(
        &t,
        &[("sub/A.JPG", jpeg()), ("sub/tief/B.JPG", jpeg_variante(1))],
    );
    let aussen = kanonisch(&t.0).join("aussen");
    std::fs::create_dir_all(&aussen).unwrap();
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    let b = id_von(&p, "B.JPG").unwrap();
    std::fs::rename(root.join("sub"), aussen.join("sub")).unwrap();
    warte_db(&cat, &mut rest, || {
        spalte::<bool>(&p, a, "missing") && spalte::<bool>(&p, b, "missing")
    });
    std::fs::rename(aussen.join("sub"), root.join("sub")).unwrap();
    warte_db(&cat, &mut rest, || {
        !spalte::<bool>(&p, a, "missing") && !spalte::<bool>(&p, b, "missing")
    });
    assert_eq!(id_von(&p, "A.JPG"), Some(a));
    assert_eq!(id_von(&p, "B.JPG"), Some(b));
    assert_eq!(anzahl(&p), 2, "keine neue Zeile");
    let fehlt: i64 = wert(&p, "SELECT count(*) FROM images WHERE missing = 1");
    assert_eq!(fehlt, 0);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn ordner_umbenennen_auf_alten_namen() {
    // Review Task 18: Umbenennen auf einen Namen mit veralteter Ordnerzeile
    // (`rename_folder` scheitert) -> Ziel wird gelesen, das Bild per Hash
    // umgehaengt (gleiche ID, keine neue Zeile).
    let t = TempDir::new("w-alter-name");
    let root = wurzel(
        &t,
        &[("alt/X.JPG", jpeg_variante(1)), ("sub/A.JPG", jpeg())],
    );
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    let x = id_von(&p, "X.JPG").unwrap();
    let alt = ordner_id(&p, "fotos/alt");
    warte_db(&cat, &mut rest, || {
        spalte::<String>(&p, a, "hash_state") == "done"
    });
    // Ordner `alt` verschwindet, seine Zeile bleibt (X fehlt).
    std::fs::remove_dir_all(root.join("alt")).unwrap();
    warte_db(&cat, &mut rest, || spalte::<bool>(&p, x, "missing"));
    std::fs::rename(root.join("sub"), root.join("alt")).unwrap();
    warte_db(&cat, &mut rest, || {
        spalte::<i64>(&p, a, "folder_id") == alt.0 && !spalte::<bool>(&p, a, "missing")
    });
    assert_eq!(id_von(&p, "A.JPG"), Some(a));
    assert_eq!(anzahl(&p), 2, "keine neue Zeile");
    assert!(spalte::<bool>(&p, x, "missing"));
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn verschieben_ohne_ereignis_per_hash() {
    let t = TempDir::new("w-verschieben");
    let root = wurzel(&t, &[("a/A.JPG", jpeg()), ("b/X.JPG", jpeg_variante(1))]);
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    // Hash bekannt (festes Volume: Hash-Job automatisch).
    warte_db(&cat, &mut rest, || {
        spalte::<String>(&p, a, "hash_state") == "done"
    });
    cat.__watch_enabled(false);
    warte_db(&cat, &mut rest, || cat.__watched_roots().is_empty());
    std::fs::rename(root.join("a/A.JPG"), root.join("b/A2.JPG")).unwrap();
    cat.reconcile(ReconcileReason::Rescan(ordner_id(&p, "fotos")));
    let n = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Moved { count } => Some(*count),
        _ => None,
    });
    assert_eq!(n, 1);
    assert_eq!(id_von(&p, "A2.JPG"), Some(a));
    assert_eq!(
        spalte::<i64>(&p, a, "folder_id"),
        ordner_id(&p, "fotos/b").0
    );
    assert!(!spalte::<bool>(&p, a, "missing"));
    assert_eq!(anzahl(&p), 2, "keine neue Zeile");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn fehlend_ohne_hash_bleibt_fehlt() {
    // Wechseldatentraeger: kein automatischer Hash (A24), kein Watcher.
    let t = TempDir::new("w-ohne-hash");
    let stick = kanonisch(&t.0).join("stick");
    std::fs::create_dir_all(&stick).unwrap();
    let root = stick.join("fotos");
    datei(&root.join("a/A.JPG"), &jpeg());
    std::fs::create_dir_all(root.join("b")).unwrap();
    let (cat, _f, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &stick, VolumeKind::Removable)],
    );
    importiere(&cat, &mut rest, &root);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    assert_eq!(spalte::<String>(&p, a, "hash_state"), "pending");
    std::fs::rename(root.join("a/A.JPG"), root.join("b/A2.JPG")).unwrap();
    cat.reconcile(ReconcileReason::Rescan(ordner_id(&p, "fotos")));
    warte_db(&cat, &mut rest, || id_von(&p, "A2.JPG").is_some());
    warte_db(&cat, &mut rest, || spalte::<bool>(&p, a, "missing"));
    assert_ne!(id_von(&p, "A2.JPG"), Some(a));
    assert_eq!(anzahl(&p), 2);
    ruhe(&cat, &mut rest, 300);
    assert!(moved(&rest).is_empty(), "{rest:?}");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn ueberlauf_rescan() {
    let t = TempDir::new("w-ueberlauf");
    let root = wurzel(&t, &[("A.JPG", jpeg()), ("sub/B.JPG", jpeg_variante(1))]);
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    let p = t.paths();
    let b = id_von(&p, "B.JPG").unwrap();
    // Ereignisse verloren: Watcher aus, Aenderungen, dann ein Rescan-Ereignis.
    cat.__watch_enabled(false);
    warte_db(&cat, &mut rest, || cat.__watched_roots().is_empty());
    std::fs::remove_file(root.join("sub/B.JPG")).unwrap();
    datei(&root.join("sub/tiefer/C.JPG"), &jpeg_variante(2));
    ruhe(&cat, &mut rest, 1200);
    assert!(!spalte::<bool>(&p, b, "missing"), "Watcher war aus");
    cat.__watch_inject_rescan(root.clone());
    warte_db(&cat, &mut rest, || {
        spalte::<bool>(&p, b, "missing") && id_von(&p, "C.JPG").is_some()
    });
    ohne_fehler(&rest);
    cat.shutdown();
}

/// N8 I1: Exporte neben dem Original (`<ordner>/Export/`) werden weder vom
/// Watcher noch vom Abgleich (Rescan) zu Katalogzeilen.
#[test]
fn export_ordner_nie_im_katalog() {
    let t = TempDir::new("w-export");
    let ex = lumen_export::EXPORT_DIR;
    let root = wurzel(&t, &[("A.JPG", jpeg()), ("sub/B.JPG", jpeg_variante(1))]);
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    let p = t.paths();
    datei(&root.join(format!("{ex}/A.jpg")), &jpeg_variante(2));
    datei(&root.join(format!("sub/{ex}/B.jpg")), &jpeg_variante(3));
    datei(
        &root.join(format!("sub/{ex}/tiefer/E.jpg")),
        &jpeg_variante(4),
    );
    // Kontrolle: eine normale neue Datei erscheint.
    datei(&root.join("C.JPG"), &jpeg_variante(5));
    warte_db(&cat, &mut rest, || id_von(&p, "C.JPG").is_some());
    ruhe(&cat, &mut rest, 1500);
    assert_eq!(anzahl(&p), 3, "{:?}", namen_zustand(&p));
    // Abgleich des ganzen Baums (Ueberlauf) ebenso.
    cat.__watch_enabled(false);
    warte_db(&cat, &mut rest, || cat.__watched_roots().is_empty());
    datei(&root.join(format!("{ex}/F.jpg")), &jpeg_variante(6));
    datei(&root.join("sub/D.JPG"), &jpeg_variante(7));
    cat.__watch_inject_rescan(root.clone());
    warte_db(&cat, &mut rest, || id_von(&p, "D.JPG").is_some());
    ruhe(&cat, &mut rest, 300);
    assert_eq!(anzahl(&p), 4, "{:?}", namen_zustand(&p));
    let export_ordner: i64 = wert(
        &p,
        &format!("SELECT count(*) FROM folders WHERE rel_path LIKE '%{ex}%'"),
    );
    assert_eq!(export_ordner, 0);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Final-Review storage-1: liegt der Lumen-Ordner (Daten + Cache) in einer
/// importierten Wurzel, kommen seine Dateien (Vorschaubilder `*.jpg`,
/// Ausweich-Begleitdateien) weder per Import noch per Watcher noch per
/// Abgleich in den Katalog.
#[test]
fn lumen_ordner_nie_im_katalog() {
    let t = TempDir::new("w-lumen-ordner");
    let p = t.paths();
    let root = kanonisch(&t.0);
    datei(&root.join("fotos/A.JPG"), &jpeg());
    // Vor dem Import: Dateien, die wie Fotos aussehen, im Lumen-Ordner.
    datei(&p.data_dir.join("sidecars/x.jpg"), &jpeg_variante(1));
    datei(
        &p.cache_dir.join("thumbs/ab/cd/1-s-1600.jpg"),
        &jpeg_variante(2),
    );
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    assert_eq!(anzahl(&p), 1, "{:?}", namen_zustand(&p));
    warte_ueberwacht(&cat, &mut rest, &root);
    // Watcher: neue Dateien im Lumen-Ordner zaehlen nicht, die Kontrolle schon.
    datei(
        &p.cache_dir.join("thumbs/ef/01/2-s-1600.jpg"),
        &jpeg_variante(3),
    );
    datei(&p.data_dir.join("sidecars/y.jpg"), &jpeg_variante(4));
    datei(&p.data_dir.join("neu/z.jpg"), &jpeg_variante(5));
    datei(&root.join("fotos/C.JPG"), &jpeg_variante(6));
    warte_db(&cat, &mut rest, || id_von(&p, "C.JPG").is_some());
    ruhe(&cat, &mut rest, 1500);
    assert_eq!(anzahl(&p), 2, "{:?}", namen_zustand(&p));
    // Abgleich des ganzen Baums ebenso.
    cat.__watch_enabled(false);
    warte_db(&cat, &mut rest, || cat.__watched_roots().is_empty());
    datei(
        &p.cache_dir.join("thumbs/ff/02/3-s-1600.jpg"),
        &jpeg_variante(7),
    );
    datei(&root.join("fotos/D.JPG"), &jpeg_variante(8));
    cat.__watch_inject_rescan(root.clone());
    warte_db(&cat, &mut rest, || id_von(&p, "D.JPG").is_some());
    ruhe(&cat, &mut rest, 300);
    assert_eq!(anzahl(&p), 3, "{:?}", namen_zustand(&p));
    for d in ["data", "cache"] {
        let n: i64 = wert(
            &p,
            &format!(
                "SELECT count(*) FROM folders WHERE rel_path LIKE '%/{d}' \
                 OR rel_path LIKE '%/{d}/%' OR rel_path = '{d}'"
            ),
        );
        assert_eq!(n, 0, "Ordner {d} im Katalog");
    }
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn eigene_schreibvorgaenge_ignoriert() {
    let t = TempDir::new("w-eigen");
    let root = wurzel(&t, &[("A.JPG", jpeg())]);
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    ruhe(&cat, &mut rest, 1200);
    let vorher = cat.__watch_stats();
    let own = cat.own_writes();
    for (name, inhalt) in [
        ("A.JPG.lumen", b"{\"lumenSidecar\":1}".as_slice()),
        ("A.xmp", b"<x:xmpmeta/>".as_slice()),
    ] {
        let sha: [u8; 32] = Sha256::digest(inhalt).into();
        own.announce(root.join(name), inhalt.len() as u64, sha, jetzt_ms());
        std::fs::write(root.join(name), inhalt).unwrap();
    }
    let ende = Instant::now() + WARTEN;
    while cat.__watch_stats().own_hits < vorher.own_hits + 2 {
        rest.extend(cat.poll());
        assert!(Instant::now() < ende, "{:?}", cat.__watch_stats());
        std::thread::sleep(Duration::from_millis(10));
    }
    ruhe(&cat, &mut rest, 300);
    let nachher = cat.__watch_stats();
    assert_eq!(nachher.reconcile_requests, vorher.reconcile_requests);
    assert_eq!(nachher.sidecar_checks, vorher.sidecar_checks);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[cfg(target_os = "linux")]
#[test]
fn inotify_grenze_banner() {
    let t = TempDir::new("w-grenze");
    let root = wurzel(&t, &[("A.JPG", jpeg())]);
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    cat.__watch_fail_limit(true);
    importiere(&cat, &mut rest, &root);
    warte(&cat, &mut rest, |e| {
        matches!(e, CatalogEvent::WatchLimit).then_some(())
    });
    assert!(cat.__watched_roots().is_empty());
    // Rueckfall Fokus-Abgleich.
    datei(&root.join("B.JPG"), &jpeg_variante(1));
    let p = t.paths();
    ruhe(&cat, &mut rest, 1200);
    assert!(id_von(&p, "B.JPG").is_none(), "keine Ueberwachung");
    cat.reconcile(ReconcileReason::Focus);
    warte_db(&cat, &mut rest, || id_von(&p, "B.JPG").is_some());
    ohne_fehler(&rest);
    cat.shutdown();
}

#[cfg(windows)]
#[test]
fn inotify_grenze_banner() {
    eprintln!("SKIP inotify_grenze_banner (Windows)");
}

#[test]
fn wechseldatentraeger_nicht_ueberwacht() {
    let t = TempDir::new("w-wechsel");
    let stick = kanonisch(&t.0).join("stick");
    let root = stick.join("fotos");
    datei(&root.join("A.JPG"), &jpeg());
    let (cat, _f, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &stick, VolumeKind::Removable)],
    );
    importiere(&cat, &mut rest, &root);
    let p = t.paths();
    ruhe(&cat, &mut rest, 300);
    assert!(cat.__watched_roots().is_empty());
    datei(&root.join("B.JPG"), &jpeg_variante(1));
    ruhe(&cat, &mut rest, 1200);
    assert!(id_von(&p, "B.JPG").is_none(), "nicht ueberwacht");
    cat.reconcile(ReconcileReason::Focus);
    warte_db(&cat, &mut rest, || id_von(&p, "B.JPG").is_some());
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn offline_ist_nicht_fehlt_auch_im_abgleich() {
    let t = TempDir::new("w-offline");
    let platte = kanonisch(&t.0).join("platte");
    let root = platte.join("fotos");
    datei(&root.join("A.JPG"), &jpeg());
    let basis = volume("uuid:test:/", &t.0, VolumeKind::Fixed);
    let extra = volume("uuid:platte:/", &platte, VolumeKind::Fixed);
    let (cat, fake, mut rest) = katalog(&t, vec![extra]);
    importiere(&cat, &mut rest, &root);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    let folder = ordner_id(&p, "fotos");
    fake.set(vec![basis]);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(v) if v.iter().any(|s| !s.online) => Some(()),
        _ => None,
    });
    std::fs::remove_file(root.join("A.JPG")).unwrap();
    cat.reconcile(ReconcileReason::Focus);
    cat.reconcile(ReconcileReason::Rescan(folder));
    ruhe(&cat, &mut rest, 1500);
    cat.__writer_barrier();
    assert!(!spalte::<bool>(&p, a, "missing"), "offline ist nicht fehlt");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn fokus_hoechstens_alle_60s() {
    assert!(focus_due(None, 0));
    assert!(!focus_due(Some(0), 59_999));
    assert!(focus_due(Some(0), 60_000));
    assert!(!focus_due(Some(1_000), 60_999));
    assert!(focus_due(Some(1_000), 61_000));
}

#[test]
fn inhalt_geaendert_behaelt_bewertung_und_edit() {
    let t = TempDir::new("w-inhalt");
    let root = wurzel(&t, &[("A.JPG", jpeg())]);
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    importiere(&cat, &mut rest, &root);
    warte_ueberwacht(&cat, &mut rest, &root);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    warte_db(&cat, &mut rest, || {
        spalte::<String>(&p, a, "meta_state") == "done"
            && spalte::<String>(&p, a, "hash_state") == "done"
    });
    let leser = ThumbCache::open_reader(&p.thumbs_db()).unwrap();
    warte_db(&cat, &mut rest, || leser.get(ImageId(a), 400).is_some());
    let alt = leser.get(ImageId(a), 400).unwrap().src_sig;
    assert_eq!(spalte::<String>(&p, a, "format"), "jpeg");
    cat.set_meta(
        vec![ImageId(a)],
        ImageMetaPatch {
            rating: Some(4),
            color_label: Some(Some(ColorLabel::Red)),
            ..ImageMetaPatch::default()
        },
        1,
    );
    cat.upsert_edit(ImageId(a), &stand(0.7), jetzt_ms(), None, 2);
    cat.__writer_barrier();
    // Anderer Inhalt unter demselben Namen (PNG-Bytes: andere Metadaten).
    std::fs::write(root.join("A.JPG"), png()).unwrap();
    warte_db(&cat, &mut rest, || {
        spalte::<String>(&p, a, "format") == "png"
            && spalte::<String>(&p, a, "meta_state") == "done"
    });
    warte_db(&cat, &mut rest, || {
        leser.get(ImageId(a), 400).is_some_and(|e| e.src_sig != alt)
    });
    assert_eq!(spalte::<i64>(&p, a, "rating"), 4);
    assert_eq!(spalte::<String>(&p, a, "color_label"), "red");
    assert_eq!(id_von(&p, "A.JPG"), Some(a));
    let edits: i64 = wert(&p, "SELECT count(*) FROM edits WHERE image_id IS NOT NULL");
    assert_eq!(edits, 1);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn kamera_import_und_watcher_gleiches_ziel() {
    use lumen_catalog::card_import::CardImportPlan;
    use lumen_catalog::volumes::FakeVolumes;
    let t = TempDir::new("w-karte");
    let basis = kanonisch(&t.0);
    let karte = basis.join("karte");
    let dcim = karte.join("DCIM/100NIKON");
    for i in 0..5u8 {
        datei(&dcim.join(format!("DSC_000{i}.JPG")), &jpeg_variante(i));
    }
    let ziel = basis.join("fotos");
    std::fs::create_dir_all(&ziel).unwrap();
    let fake = FakeVolumes::new(vec![volume("uuid:test:/", &t.0, VolumeKind::Fixed)]);
    let cat = Catalog::__with_card_roots(
        t.paths(),
        still(),
        Box::new(fake.clone()),
        vec![karte.clone()],
    );
    let mut rest = Vec::new();
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Opened(_) => Some(()),
        CatalogEvent::OpenFailed(err) => panic!("OpenFailed: {err:?}"),
        _ => None,
    });
    let card = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::CardDetected(c) => Some(c.id.clone()),
        _ => None,
    });
    // Ziel ist schon eine ueberwachte Katalog-Wurzel.
    importiere(&cat, &mut rest, &ziel);
    warte_ueberwacht(&cat, &mut rest, &ziel);
    let scan_job = cat.card_scan(card.clone(), ziel.clone());
    let scan = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::CardScan { job, result } if *job == scan_job => Some((**result).clone()),
        _ => None,
    });
    job_ende(&cat, &mut rest, scan_job);
    let job = cat.card_import(CardImportPlan {
        card,
        target_root: ziel.clone(),
        dates: scan.groups.iter().map(|g| g.date).collect(),
    });
    let (_, summary) = job_ende(&cat, &mut rest, job);
    assert_eq!(summary.added, 5);
    // Watcher-Ereignisse der Kopien abwarten (Entprellung 750 ms).
    ruhe(&cat, &mut rest, 2000);
    cat.__writer_barrier();
    let p = t.paths();
    let c = direkt(&p);
    let mut st = c
        .prepare("SELECT file_name, source_name, import_id FROM images ORDER BY file_name")
        .unwrap();
    let z: Vec<(String, Option<String>, Option<i64>)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(z.len(), 5, "{z:?}");
    for (name, quelle, import) in &z {
        assert!(!name.starts_with(".lumen-tmp-"), "{name}");
        assert_eq!(quelle.as_deref(), Some(name.as_str()));
        assert_eq!(*import, summary.import_id.map(|i| i.0));
    }
    ohne_fehler(&rest);
    cat.shutdown();
}

/// CATB-2: ein ausgehaengtes Volume hinterlaesst einen leeren Ordner am
/// Einhaengepunkt; solange der Volume-Stand noch „eingehaengt“ sagt, setzt
/// der Abgleich trotzdem kein „fehlt“ (anderes `st_dev` = nicht mehr
/// eingehaengt). Gegenprobe mit echtem `st_dev`: wirklich geloescht = fehlt.
// Geraetenummer-Pruefung gibt es nur unter Unix: unter Windows
// verschwindet ein ausgehaengtes Laufwerk samt Pfad.
#[cfg(windows)]
#[test]
fn leerer_einhaengepunkt_ist_nicht_fehlt() {
    eprintln!("SKIP leerer_einhaengepunkt_ist_nicht_fehlt (Windows)");
}

#[cfg(unix)]
#[test]
fn leerer_einhaengepunkt_ist_nicht_fehlt() {
    let t = TempDir::new("w-leerer-mount");
    // Import-Wurzel = Einhaengepunkt: nach dem Aushaengen bleibt dort ein
    // leerer, lesbarer Ordner.
    let platte = kanonisch(&t.0).join("nas");
    datei(&platte.join("A.JPG"), &jpeg());
    datei(&platte.join("unter/B.JPG"), &jpeg_variante(2));
    let extra = volume("uuid:nas:/", &platte, VolumeKind::Network);
    let (cat, _fake, mut rest) = katalog(&t, vec![extra]);
    importiere(&cat, &mut rest, &platte);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    let b = id_von(&p, "B.JPG").unwrap();
    let folder = FolderId(spalte::<i64>(&p, a, "folder_id"));
    // Aushaengen: Inhalt weg, leerer Einhaengepunkt bleibt, Volume-Stand
    // noch „eingehaengt“, anderes `st_dev`.
    let weg = kanonisch(&t.0).join("woanders");
    std::fs::rename(&platte, &weg).unwrap();
    std::fs::create_dir_all(&platte).unwrap();
    cat.__fake_mount_dev(platte.clone(), Some(u64::MAX - 7));
    cat.reconcile(ReconcileReason::Focus);
    cat.reconcile(ReconcileReason::Rescan(folder));
    ruhe(&cat, &mut rest, 1500);
    cat.__writer_barrier();
    assert!(
        !spalte::<bool>(&p, a, "missing"),
        "leerer Einhaengepunkt ist nicht fehlt"
    );
    assert!(!spalte::<bool>(&p, b, "missing"), "Teilbaum ebenso");
    // Gegenprobe: gleiches Dateisystem, Dateien wirklich weg = fehlt.
    cat.__fake_mount_dev(platte.clone(), None);
    cat.reconcile(ReconcileReason::Rescan(folder));
    warte_db(&cat, &mut rest, || spalte::<bool>(&p, a, "missing"));
    cat.shutdown();
}

/// Haken nach dem Lesen von `ordner` (einmal): meldet sich und wartet auf
/// das Weiter des Tests (hoechstens 20 s, dann geht es von selbst weiter).
fn halt_nach_liste(
    cat: &Catalog,
    ordner: PathBuf,
) -> (
    std::sync::mpsc::Receiver<()>,
    std::sync::mpsc::SyncSender<()>,
) {
    let (an_tx, an_rx) = std::sync::mpsc::sync_channel(1);
    let (los_tx, los_rx) = std::sync::mpsc::sync_channel::<()>(1);
    let los_rx = std::sync::Mutex::new(los_rx);
    let einmal = std::sync::atomic::AtomicBool::new(false);
    cat.__after_reconcile_list(Some(std::sync::Arc::new(move |p: &Path| {
        if p != ordner || einmal.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let _ = an_tx.send(());
        let _ = los_rx.lock().unwrap().recv_timeout(Duration::from_secs(20));
    })));
    (an_rx, los_tx)
}

/// R2-CATALOGB-7: aushaengen zwischen dem Lesen des Ordners und dem Apply
/// im Writer: der Writer prueft die Geraetenummer selbst und setzt kein
/// „fehlt“ (rot ohne die Pruefung in `Writer::reconcile_apply`).
// Geraetenummer-Pruefung gibt es nur unter Unix: unter Windows
// verschwindet ein ausgehaengtes Laufwerk samt Pfad.
#[cfg(windows)]
#[test]
fn aushaengen_zwischen_liste_und_apply_nicht_fehlt() {
    eprintln!("SKIP aushaengen_zwischen_liste_und_apply_nicht_fehlt (Windows)");
}

#[cfg(unix)]
#[test]
fn aushaengen_zwischen_liste_und_apply_nicht_fehlt() {
    let t = TempDir::new("w-aushaengen-apply");
    let platte = kanonisch(&t.0).join("nas");
    datei(&platte.join("A.JPG"), &jpeg());
    let extra = volume("uuid:nas:/", &platte, VolumeKind::Network);
    let (cat, _fake, mut rest) = katalog(&t, vec![extra]);
    importiere(&cat, &mut rest, &platte);
    cat.__watch_enabled(false);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    let folder = FolderId(spalte::<i64>(&p, a, "folder_id"));
    let (an, los) = halt_nach_liste(&cat, platte.clone());
    // Leerer Ordner, noch dasselbe Dateisystem: die Pruefung vor dem Lesen
    // laesst den Abgleich durch.
    let weg = kanonisch(&t.0).join("woanders");
    std::fs::rename(&platte, &weg).unwrap();
    std::fs::create_dir_all(&platte).unwrap();
    cat.reconcile(ReconcileReason::Rescan(folder));
    an.recv_timeout(WARTEN)
        .expect("Abgleich liest den Ordner nicht");
    // Jetzt ausgehaengt (andere Geraetenummer am Einhaengepunkt).
    cat.__fake_mount_dev(platte.clone(), Some(u64::MAX - 7));
    los.send(()).unwrap();
    ruhe(&cat, &mut rest, 500);
    cat.__writer_barrier();
    assert!(
        !spalte::<bool>(&p, a, "missing"),
        "ausgehaengt ist nicht fehlt"
    );
    cat.__after_reconcile_list(None);
    cat.shutdown();
}

/// R2-CATALOGB-2: der Volume-Scan nach dem Aushaengen raeumt den
/// Einhaengepunkt, bevor der Writer die neue Volume-Liste kennt; ein schon
/// wartendes Apply setzt trotzdem kein „fehlt“.
#[test]
fn aushaengen_vor_apply_nicht_fehlt() {
    let t = TempDir::new("w-aushaengen-scan");
    let platte = kanonisch(&t.0).join("nas");
    datei(&platte.join("A.JPG"), &jpeg());
    let extra = volume("uuid:nas:/", &platte, VolumeKind::Network);
    let (cat, fake, mut rest) = katalog(&t, vec![extra]);
    importiere(&cat, &mut rest, &platte);
    cat.__watch_enabled(false);
    let p = t.paths();
    let a = id_von(&p, "A.JPG").unwrap();
    let folder = FolderId(spalte::<i64>(&p, a, "folder_id"));
    let (an, los) = halt_nach_liste(&cat, platte.clone());
    let weg = kanonisch(&t.0).join("woanders");
    std::fs::rename(&platte, &weg).unwrap();
    std::fs::create_dir_all(&platte).unwrap();
    cat.reconcile(ReconcileReason::Rescan(folder));
    an.recv_timeout(WARTEN)
        .expect("Abgleich liest den Ordner nicht");
    // Writer festhalten: das Apply wartet hinter dem Halt, die neue
    // Volume-Liste dahinter.
    let halt = cat.__hold_write(0);
    los.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    fake.set(vec![volume("uuid:test:/", &t.0, VolumeKind::Fixed)]);
    std::thread::sleep(Duration::from_millis(500));
    drop(halt);
    ruhe(&cat, &mut rest, 500);
    cat.__writer_barrier();
    assert!(
        !spalte::<bool>(&p, a, "missing"),
        "ausgehaengt ist nicht fehlt"
    );
    cat.__after_reconcile_list(None);
    cat.shutdown();
}
