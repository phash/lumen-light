//! Abgleich als reine Funktionen (Plan N6 Task 18, Spec „Watcher und
//! Abgleich“): `diff` (Verzeichnisliste gegen Katalog-Zeilen),
//! `move_candidates` (Verschiebe-Erkennung ohne Ereignis). `focus_due`
//! prueft `tests/watch.rs`.

use std::path::PathBuf;

use lumen_catalog::ImageId;
use lumen_catalog::reconcile::{Change, KnownRow, ListingEntry, diff, move_candidates};

fn datei(name: &str, size: u64, mtime_ns: i64) -> ListingEntry {
    ListingEntry {
        name: name.to_owned(),
        size,
        mtime_ns,
        is_dir: false,
    }
}

fn ordner(name: &str) -> ListingEntry {
    ListingEntry {
        name: name.to_owned(),
        size: 0,
        mtime_ns: 0,
        is_dir: true,
    }
}

fn zeile(id: i64, name: &str, size: u64, mtime_ns: i64, missing: bool) -> KnownRow {
    KnownRow {
        id: ImageId(id),
        name: name.to_owned(),
        size,
        mtime_ns,
        missing,
        content_sha256: None,
    }
}

#[test]
fn neu_fehlt_zurueck_unveraendert() {
    let liste = vec![
        datei("A.NEF", 10, 1),
        datei("B.NEF", 20, 2),
        datei("NEU.JPG", 30, 3),
    ];
    let bekannt = vec![
        zeile(1, "A.NEF", 10, 1, false),
        zeile(2, "B.NEF", 20, 2, true),
        zeile(3, "WEG.NEF", 40, 4, false),
        zeile(4, "SCHON_WEG.NEF", 50, 5, true),
    ];
    let mut d = diff(&liste, &bekannt, false);
    d.sort_by_key(|c| format!("{c:?}"));
    assert_eq!(
        d,
        vec![
            Change::Missing(ImageId(3)),
            Change::New(datei("NEU.JPG", 30, 3)),
            Change::Returned(ImageId(2)),
        ]
    );
}

#[test]
fn geaendert_nach_groesse_oder_mtime() {
    let liste = vec![datei("A.NEF", 11, 1), datei("B.NEF", 20, 9)];
    let bekannt = vec![
        zeile(1, "A.NEF", 10, 1, false),
        zeile(2, "B.NEF", 20, 2, false),
    ];
    let d = diff(&liste, &bekannt, false);
    assert_eq!(
        d,
        vec![Change::Modified(ImageId(1)), Change::Modified(ImageId(2))]
    );
}

#[test]
fn zurueck_und_geaendert() {
    let liste = vec![datei("A.NEF", 11, 1)];
    let bekannt = vec![zeile(1, "A.NEF", 10, 1, true)];
    let d = diff(&liste, &bekannt, false);
    assert_eq!(
        d,
        vec![Change::Returned(ImageId(1)), Change::Modified(ImageId(1))]
    );
}

#[test]
fn gross_klein_umbenennung_ohne_gross_klein() {
    let liste = vec![datei("dsc_0001.nef", 10, 1)];
    let bekannt = vec![zeile(1, "DSC_0001.NEF", 10, 1, false)];
    let d = diff(&liste, &bekannt, true);
    assert_eq!(
        d,
        vec![Change::RenamedCase {
            id: ImageId(1),
            new_name: "dsc_0001.nef".to_owned(),
        }]
    );
}

#[test]
fn gross_klein_umbenennung_mit_gross_klein() {
    let liste = vec![datei("dsc_0001.nef", 10, 1)];
    let bekannt = vec![zeile(1, "DSC_0001.NEF", 10, 1, false)];
    let mut d = diff(&liste, &bekannt, false);
    d.sort_by_key(|c| format!("{c:?}"));
    assert_eq!(
        d,
        vec![
            Change::Missing(ImageId(1)),
            Change::New(datei("dsc_0001.nef", 10, 1)),
        ]
    );
}

#[test]
fn gleicher_name_auf_case_insensitive_ist_kein_umbenennen() {
    let liste = vec![datei("DSC_0001.NEF", 10, 1)];
    let bekannt = vec![zeile(1, "DSC_0001.NEF", 10, 1, false)];
    assert!(diff(&liste, &bekannt, true).is_empty());
}

#[test]
fn neuer_unterordner() {
    let liste = vec![ordner("2026-12-04"), datei("A.NEF", 10, 1)];
    let bekannt = vec![zeile(1, "A.NEF", 10, 1, false)];
    let d = diff(&liste, &bekannt, false);
    assert_eq!(d, vec![Change::NewDir("2026-12-04".to_owned())]);
}

#[test]
fn versteckte_und_temp_ignoriert() {
    let liste = vec![
        datei(".lumen-tmp-1234-DSC_0001.NEF", 10, 1),
        datei(".versteckt.NEF", 10, 1),
        datei("DSC_0001.NEF.lumen", 1, 1),
        datei("DSC_0001.xmp", 1, 1),
        datei("liesmich.txt", 1, 1),
        ordner(".thumbs"),
    ];
    assert!(diff(&liste, &[], false).is_empty());
    assert!(diff(&liste, &[], true).is_empty());
}

/// N8 I1: der Export-Unterordner (`lumen_export::EXPORT_DIR`) wird nie
/// ein neuer Unterordner im Katalog.
#[test]
fn export_ordner_kein_neuer_unterordner() {
    let liste = vec![
        ordner(lumen_export::EXPORT_DIR),
        ordner("2026-12-04"),
        datei("A.NEF", 10, 1),
    ];
    let bekannt = vec![zeile(1, "A.NEF", 10, 1, false)];
    assert_eq!(
        diff(&liste, &bekannt, false),
        vec![Change::NewDir("2026-12-04".to_owned())]
    );
}

#[test]
fn verschiebe_kandidaten_nur_bei_gleicher_groesse() {
    let neu = vec![
        (PathBuf::from("/f/b/A.NEF"), 100),
        (PathBuf::from("/f/b/B.NEF"), 200),
        (PathBuf::from("/f/b/C.NEF"), 300),
    ];
    let fehlend = vec![
        (ImageId(1), 100, [1u8; 32]),
        (ImageId(2), 100, [2u8; 32]),
        (ImageId(3), 250, [3u8; 32]),
    ];
    let k = move_candidates(&neu, &fehlend);
    assert_eq!(
        k,
        vec![(PathBuf::from("/f/b/A.NEF"), vec![ImageId(1), ImageId(2)])]
    );
}

#[test]
fn verschiebe_kandidaten_ohne_bekannten_hash_leer() {
    // Fehlende Bilder ohne Hash stehen nicht in der Liste (A24): keine
    // Kandidaten, die neue Datei bleibt ein neues Bild.
    let neu = vec![(PathBuf::from("/f/b/A.NEF"), 100)];
    assert!(move_candidates(&neu, &[]).is_empty());
}
