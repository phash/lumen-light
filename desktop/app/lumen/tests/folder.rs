//! Ordner blaettern (Task 14): natuerliche Sortierung, nur Bilder, kein
//! Umbruch, Position folgt dem Dateinamen.

mod common;

use std::cmp::Ordering;
use std::ffi::OsStr;

use common::TempDir;
use lumen::folder::{NavDir, list_folder, natural_cmp};

fn namen(l: &lumen::folder::FolderList) -> Vec<String> {
    l.entries
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn natuerliche_sortierung() {
    let c = |a: &str, b: &str| natural_cmp(OsStr::new(a), OsStr::new(b));
    assert_eq!(c("DSC_2", "DSC_10"), Ordering::Less);
    assert_eq!(c("DSC_10", "dsc_11"), Ordering::Less);
    assert_eq!(c("DSC_2", "dsc_11"), Ordering::Less);
    assert_eq!(c("dsc_11", "DSC_2"), Ordering::Greater);
    // Gleichstand ohne Gross/Klein: nach Bytes ('A' 0x41 < 'a' 0x61).
    assert_eq!(c("A", "a"), Ordering::Less);
    assert_eq!(c("a", "A"), Ordering::Greater);
    assert_eq!(c("a", "a"), Ordering::Equal);
    // Fuehrende Nullen numerisch gleich, dann nach Bytes.
    assert_eq!(c("img_007", "img_7"), Ordering::Less);
    assert_eq!(c("img_7", "img_08"), Ordering::Less);
    // Sehr lange Zahlen ohne Ueberlauf.
    assert_eq!(
        c("x99999999999999999999999", "x100000000000000000000000"),
        Ordering::Less
    );
    assert_eq!(c("Ärger 01", "Ärger 2"), Ordering::Less);
}

#[test]
fn nur_bilder_ohne_versteckte() {
    let d = TempDir::new("ordner-nur-bilder");
    for n in [
        "b.NEF",
        "a.jpg",
        ".hidden.NEF",
        "a.NEF.lumen",
        ".a.NEF.lumen.1.2.tmp",
        "b.txt",
        "c.TIFF",
        "d.xmp",
    ] {
        std::fs::write(d.join(n), b"x").unwrap();
    }
    std::fs::create_dir(d.join("c.NEF")).unwrap();
    let l = list_folder(d.path()).unwrap();
    assert_eq!(namen(&l), ["a.jpg", "b.NEF", "c.TIFF"]);
    assert_eq!(l.dir, d.path());
    assert!(l.mtime.is_some());
    // Die Temp-Datei ist frisch und bleibt (cleanup_temp loescht erst nach 10 min).
    assert!(d.join(".a.NEF.lumen.1.2.tmp").exists());
}

#[test]
fn kein_umbruch_am_ende() {
    let d = TempDir::new("ordner-umbruch");
    for n in ["a.jpg", "b.jpg", "c.jpg"] {
        std::fs::write(d.join(n), b"x").unwrap();
    }
    let l = list_folder(d.path()).unwrap();
    assert_eq!(l.neighbour(0, NavDir::Prev), None);
    assert_eq!(l.neighbour(0, NavDir::Next), Some(1));
    assert_eq!(l.neighbour(2, NavDir::Next), None);
    assert_eq!(l.neighbour(2, NavDir::Prev), Some(1));
    assert_eq!(l.neighbour(3, NavDir::Prev), None, "ungueltiger Index");
}

#[test]
fn position_folgt_dateinamen() {
    let d = TempDir::new("ordner-position");
    for n in ["b.jpg", "c.jpg"] {
        std::fs::write(d.join(n), b"x").unwrap();
    }
    let l = list_folder(d.path()).unwrap();
    assert_eq!(l.position(OsStr::new("c.jpg")), Some(1));
    std::fs::write(d.join("a.jpg"), b"x").unwrap();
    let l = list_folder(d.path()).unwrap();
    assert_eq!(l.position(OsStr::new("c.jpg")), Some(2));
    assert_eq!(l.position(OsStr::new("fehlt.jpg")), None);
    assert_eq!(l.insertion_point(OsStr::new("bb.jpg")), 2);
}
