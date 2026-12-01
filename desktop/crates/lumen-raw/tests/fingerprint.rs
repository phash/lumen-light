//! Fingerabdruck und Dateigroesse aus `open_staged`: SHA-256 ueber die
//! `read_all()`-Kopie, die Datei wird nur einmal gelesen.

#[path = "common/wecker.rs"]
mod wecker;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use image::{ImageFormat, Rgb, RgbImage};
use lumen_raw::{
    __open_staged_source, DecoderRegistry, OpenOptions, RawSource, StageEvent, open_staged,
    testutil,
};
use sha2::Digest;
use wecker::{Wecker, art, bis_ende};

const STUFE_MAX: Duration = Duration::from_secs(120);

fn registry() -> Arc<DecoderRegistry> {
    Arc::new(DecoderRegistry::with_builtin())
}

fn temp_jpeg(name: &str) -> PathBuf {
    let img = RgbImage::from_fn(320, 200, |x, y| Rgb([(x % 256) as u8, (y % 256) as u8, 77]));
    let path = std::env::temp_dir().join(format!("lumen-fp-{}-{name}", std::process::id()));
    img.save_with_format(&path, ImageFormat::Jpeg)
        .expect("JPEG schreiben");
    path
}

fn opts(w: &Wecker, fingerprint: bool) -> OpenOptions {
    OpenOptions {
        notify: Some(w.notify()),
        fingerprint,
        ..OpenOptions::default()
    }
}

fn groesse(ev: &[StageEvent]) -> Option<u64> {
    ev.iter().find_map(|e| match e {
        StageEvent::FileSize(n) => Some(*n),
        _ => None,
    })
}

fn hash(ev: &[StageEvent]) -> Option<[u8; 32]> {
    ev.iter().find_map(|e| match e {
        StageEvent::Fingerprint(h) => Some(*h),
        _ => None,
    })
}

/// Prueft Groesse und Hash gegen die Datei auf der Platte.
fn pruefen(path: &Path) {
    let w = Wecker::default();
    let open = open_staged(path.to_owned(), opts(&w, true), registry());
    let ev = bis_ende(&open, &w, STUFE_MAX);
    let arten: Vec<_> = ev.iter().map(art).collect();
    assert!(!arten.contains(&"Failed"), "{arten:?}");
    let bytes = std::fs::read(path).expect("lesbar");
    let soll: [u8; 32] = sha2::Sha256::digest(&bytes).into();
    let len = std::fs::metadata(path).expect("metadata").len();
    assert_eq!(groesse(&ev), Some(len), "{}", path.display());
    assert_eq!(hash(&ev), Some(soll), "{}", path.display());
}

#[test]
fn fingerabdruck_wie_sha256() {
    let mut checked = 0;
    if let Some(nef) = testutil::fixture("Nikon_D7100.NEF") {
        pruefen(&nef);
        checked += 1;
    } else {
        assert!(!testutil::require_fixtures(), "Nikon_D7100.NEF fehlt");
    }
    let jpg = temp_jpeg("sha.jpg");
    pruefen(&jpg);
    std::fs::remove_file(&jpg).ok();
    checked += 1;
    eprintln!("Fingerabdruck: {checked} Dateien");
    if testutil::require_fixtures() {
        assert_eq!(checked, 2, "geprueft");
    }
}

#[test]
fn datei_nur_einmal_gelesen() {
    let Some(nef) = testutil::fixture("Nikon_D7100.NEF") else {
        assert!(!testutil::require_fixtures(), "Nikon_D7100.NEF fehlt");
        return;
    };
    let src = RawSource::open(&nef).expect("oeffnen");
    assert_eq!(src.__disk_reads(), 0);
    let w = Wecker::default();
    let o = OpenOptions {
        full: true,
        ..opts(&w, true)
    };
    let (open, src) = __open_staged_source(src, o, registry());
    let ev = bis_ende(&open, &w, STUFE_MAX);
    let arten: Vec<_> = ev.iter().map(art).collect();
    for soll in ["Preview", "FileSize", "Fingerprint", "Editable", "Full"] {
        assert!(arten.contains(&soll), "{soll} fehlt: {arten:?}");
    }
    assert_eq!(src.__disk_reads(), 1, "Datei mehrfach gelesen");
}

#[test]
fn ohne_flag_kein_fingerabdruck() {
    let jpg = temp_jpeg("ohne.jpg");
    let w = Wecker::default();
    let open = open_staged(jpg.clone(), opts(&w, false), registry());
    let ev = bis_ende(&open, &w, STUFE_MAX);
    let len = std::fs::metadata(&jpg).expect("metadata").len();
    std::fs::remove_file(&jpg).ok();
    let arten: Vec<_> = ev.iter().map(art).collect();
    assert_eq!(arten, ["FileSize", "Editable", "Full"]);
    assert_eq!(groesse(&ev), Some(len));
    assert_eq!(hash(&ev), None);
}
