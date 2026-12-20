//! Thread `lumen-sharp-batch` (N11 Task 10, Spec „Schärfe prüfen“) mit
//! echtem `SharpBatch`: zwei JPEGs 640 x 480 (Schachbrett = scharf, Flaeche =
//! nicht beurteilbar) und eine fehlende Datei; Reihenfolge, Pause nach dem
//! Bild, Abbruch behaelt die fertigen, ein `trim` je Bild.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::TempDir;
use lumen::sharp_batch::{SharpBatch, SharpBatchPort, SharpEvent};
use lumen_catalog::{ImageId, SharpCandidate};
use lumen_core::library::sharpness::{SHARPNESS_VERDICT_VERSION, SharpnessVerdict};
use lumen_raw::DecoderRegistry;

fn jpeg(path: &Path, f: impl Fn(u32, u32) -> u8) {
    let bild = image::RgbImage::from_fn(640, 480, |x, y| {
        let v = f(x, y);
        image::Rgb([v, v, v])
    });
    bild.save_with_format(path, image::ImageFormat::Jpeg)
        .expect("JPEG schreiben");
}

/// Schachbrett, Flaeche, fehlende Datei (IDs 1, 2, 3).
fn kandidaten(dir: &TempDir) -> Vec<SharpCandidate> {
    let brett = dir.join("brett.jpg");
    jpeg(&brett, |x, y| {
        if (x / 32 + y / 32).is_multiple_of(2) {
            40
        } else {
            220
        }
    });
    let flaeche = dir.join("flaeche.jpg");
    jpeg(&flaeche, |_, _| 128);
    let fehlt = dir.join("fehlt.jpg");
    [(1, brett), (2, flaeche), (3, fehlt)]
        .into_iter()
        .map(|(id, path): (i64, PathBuf)| SharpCandidate {
            id: ImageId(id),
            path,
            size: 1000 + id as u64,
            mtime_ns: 77 * id,
            content_sha256: (id == 2).then_some([id as u8; 32]),
            offline: false,
            missing: false,
        })
        .collect()
}

fn batch() -> SharpBatch {
    let b = SharpBatch::spawn(Arc::new(DecoderRegistry::with_builtin()), Arc::new(|| {}));
    b.set_max_threads(2);
    b
}

/// Sammelt Ereignisse, bis `fertig` zutrifft (60 s).
fn sammeln(b: &SharpBatch, ev: &mut Vec<SharpEvent>, fertig: impl Fn(&[SharpEvent]) -> bool) {
    let bis = Instant::now() + Duration::from_secs(60);
    while !fertig(ev) {
        assert!(Instant::now() < bis, "Zeit abgelaufen: {ev:?}");
        std::thread::sleep(Duration::from_millis(5));
        ev.extend(b.poll());
    }
}

fn ist_ende(ev: &[SharpEvent]) -> bool {
    ev.iter().any(|e| matches!(e, SharpEvent::Finished { .. }))
}

fn gemessen(ev: &[SharpEvent]) -> usize {
    ev.iter()
        .filter(|e| matches!(e, SharpEvent::Measured { .. }))
        .count()
}

#[test]
fn misst_der_reihe_nach() {
    let dir = TempDir::new("sharp-batch-reihe");
    let items = kandidaten(&dir);
    let b = batch();
    assert!(!b.running());
    b.start(items.clone());
    assert!(b.running());
    let mut ev = Vec::new();
    sammeln(&b, &mut ev, ist_ende);
    let kern: Vec<&SharpEvent> = ev
        .iter()
        .filter(|e| !matches!(e, SharpEvent::Progress { .. }))
        .collect();
    assert_eq!(kern.len(), 4, "{ev:?}");
    for (e, (it, urteil)) in kern.iter().zip(
        items
            .iter()
            .zip([SharpnessVerdict::Sharp, SharpnessVerdict::Unknown]),
    ) {
        match e {
            SharpEvent::Measured { id, rec } => {
                assert_eq!(*id, it.id);
                assert_eq!(rec.verdict, urteil, "{id:?}");
                assert_eq!(rec.version, SHARPNESS_VERDICT_VERSION);
                assert_eq!(rec.size, it.size);
                assert_eq!(rec.mtime_ns, it.mtime_ns);
                assert_eq!(rec.sha256, it.content_sha256);
            }
            e => panic!("erwartet Measured: {e:?}"),
        }
    }
    assert_eq!(*kern[2], SharpEvent::Failed { id: ImageId(3) });
    assert_eq!(
        *kern[3],
        SharpEvent::Finished {
            done: 2,
            failed: 1,
            total: 3,
            cancelled: false
        }
    );
    // Fortschritt je Bild, zuletzt 3/3.
    let fortschritt: Vec<(u64, u64)> = ev
        .iter()
        .filter_map(|e| match e {
            SharpEvent::Progress { done, total } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    assert_eq!(fortschritt, [(1, 3), (2, 3), (3, 3)]);
    assert!(!b.running());
    // Ein Auftrag zugleich: neuer Lauf erst nach dem Ende, dann wieder ok.
    b.start(items[..1].to_vec());
    let mut ev = Vec::new();
    sammeln(&b, &mut ev, ist_ende);
    assert_eq!(gemessen(&ev), 1);
}

#[test]
fn start_waehrend_lauf_ignoriert() {
    let dir = TempDir::new("sharp-batch-doppelt");
    let items = kandidaten(&dir);
    let b = batch();
    b.set_paused(true);
    b.start(items[..1].to_vec());
    b.start(items.clone());
    b.set_paused(false);
    let mut ev = Vec::new();
    sammeln(&b, &mut ev, ist_ende);
    std::thread::sleep(Duration::from_millis(100));
    ev.extend(b.poll());
    assert_eq!(gemessen(&ev), 1, "{ev:?}");
    let enden = ev
        .iter()
        .filter(|e| matches!(e, SharpEvent::Finished { .. }))
        .count();
    assert_eq!(enden, 1, "{ev:?}");
}

#[test]
fn pause_haelt_nach_bild() {
    let dir = TempDir::new("sharp-batch-pause");
    let items = kandidaten(&dir);
    let b = batch();
    b.set_paused(true);
    b.start(items);
    std::thread::sleep(Duration::from_millis(300));
    let ev = b.poll();
    assert!(
        !ev.iter().any(|e| matches!(e, SharpEvent::Measured { .. })),
        "pausiert gemessen: {ev:?}"
    );
    assert!(b.running());
    b.set_paused(false);
    let mut ev = ev;
    sammeln(&b, &mut ev, ist_ende);
    assert!(ev.contains(&SharpEvent::Finished {
        done: 2,
        failed: 1,
        total: 3,
        cancelled: false
    }));
}

#[test]
fn abbruch_behaelt_fertige() {
    let dir = TempDir::new("sharp-batch-abbruch");
    let items = kandidaten(&dir);
    let b = batch();
    // Pause genau nach dem ersten Bild, dann abbrechen.
    b.__pause_after(1);
    b.start(items);
    let mut ev = Vec::new();
    sammeln(&b, &mut ev, |e| {
        e.iter()
            .any(|e| matches!(e, SharpEvent::Progress { done: 1, .. }))
    });
    b.cancel();
    sammeln(&b, &mut ev, ist_ende);
    assert_eq!(gemessen(&ev), 1, "{ev:?}");
    assert!(
        ev.contains(&SharpEvent::Finished {
            done: 1,
            failed: 0,
            total: 3,
            cancelled: true
        }),
        "{ev:?}"
    );
    assert!(!b.running());
}

/// Pre-Flight F13: der Thread zaehlt seine eigenen `trim`-Aufrufe, genau
/// einer je gemessenem Bild (nicht der prozessweite Zaehler).
#[test]
fn trim_je_bild() {
    let dir = TempDir::new("sharp-batch-trim");
    let items = kandidaten(&dir);
    let b = batch();
    assert_eq!(b.__trims(), 0);
    b.start(items[..2].to_vec());
    let mut ev = Vec::new();
    sammeln(&b, &mut ev, ist_ende);
    assert_eq!(gemessen(&ev), 2);
    assert_eq!(b.__trims(), 2);
}
