//! `lumen-io` (Review r1 APPEDITOR-3/-4): eilige Auftraege vor
//! liegengebliebenen Begleitdateien, Panik je Auftrag abgefangen.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::TempDir;
use lumen::io_worker::{IoJob, IoResult, IoWorker};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::EditorState;
use lumen_sidecar::{Fingerprint, ImageRef, Loaded, SidecarFile};
use serde_json::json;

fn warte_auf(io: &IoWorker, max: Duration, mut ok: impl FnMut(&IoResult) -> bool) -> bool {
    let bis = Instant::now() + max;
    while Instant::now() < bis {
        if let Some(r) = io.recv_timeout(Duration::from_millis(20))
            && ok(&r)
        {
            return true;
        }
    }
    false
}

fn ausstehend(ticket: u64, photo: &Path) -> IoJob {
    ausstehend_mit(ticket, photo, EditorState::new().to_edit_state())
}

fn ausstehend_mit(ticket: u64, photo: &Path, edit_state: ImageEditState) -> IoJob {
    IoJob::WritePending {
        ticket,
        photo: photo.to_path_buf(),
        edit_state,
        known: None,
        own: None,
    }
}

fn stand(e: f64) -> ImageEditState {
    let mut adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    adj["exposure"] = json!(e);
    serde_json::from_value(json!({ "adjustments": adj })).unwrap()
}

fn belichtung(photo: &Path, data: &Path) -> Option<f64> {
    match lumen_sidecar::load(photo, Some(data)) {
        Loaded::Ok { file, .. } => Some(file.edit_state.adjustments.exposure),
        _ => None,
    }
}

fn fifo(p: &Path) {
    let st = std::process::Command::new("mkfifo")
        .arg(p)
        .status()
        .unwrap();
    assert!(st.success());
}

/// APPEDITOR-3: `Load` wartet nicht hinter liegengebliebenen Begleitdateien,
/// deren Foto erst gehasht werden muss (hier: FIFO, das erst spaeter Daten
/// liefert).
#[cfg(unix)]
#[test]
fn load_wartet_nicht_auf_liegengebliebene() {
    let d = TempDir::new("io-vorrang");
    let (f1, f2) = (d.join("a.jpg"), d.join("b.jpg"));
    for f in [&f1, &f2] {
        let st = std::process::Command::new("mkfifo")
            .arg(f)
            .status()
            .unwrap();
        assert!(st.success());
    }
    let io = IoWorker::new(Some(d.join("daten")), Arc::new(|| {})).unwrap();
    io.send(ausstehend(1, &f1));
    io.send(ausstehend(2, &f2));
    io.send(IoJob::Load {
        generation: 7,
        photo: d.join("c.jpg"),
    });
    // Erstes FIFO freigeben: danach muss `Load` vor dem zweiten kommen.
    std::fs::write(&f1, b"x").unwrap();
    let geladen = warte_auf(&io, Duration::from_secs(10), |r| {
        matches!(r, IoResult::Loaded { generation: 7, .. })
    });
    // Zweites FIFO freigeben (sonst haengt der Thread).
    let w = std::thread::spawn(move || std::fs::write(&f2, b"y"));
    assert!(geladen, "Load wartete hinter WritePending");
    let _ = w.join();
}

/// APPEDITOR-4: eine Panik in `lumen-io` beendet den Thread nicht.
#[test]
fn panik_im_auftrag_thread_lebt() {
    let d = TempDir::new("io-panik");
    let io = IoWorker::new(Some(d.join("daten")), Arc::new(|| {})).unwrap();
    assert!(io.send(IoJob::__Panic));
    std::thread::sleep(Duration::from_millis(100));
    assert!(io.send(IoJob::Load {
        generation: 3,
        photo: d.join("a.jpg"),
    }));
    assert!(warte_auf(&io, Duration::from_secs(10), |r| matches!(
        r,
        IoResult::Loaded { generation: 3, .. }
    )));
}

/// R2-APPEDITOR-1: eine liegengebliebene Begleitdatei des Katalogs laeuft
/// vor jedem eiligen Auftrag fuer dasselbe Foto (Reihenfolge je Foto wie
/// FIFO). Sonst ueberholt `Load` sie, der Autosave schreibt den neuen Stand
/// und danach ueberschreibt der alte Katalog-Stand ihn.
#[cfg(unix)]
#[test]
fn liegengebliebene_ueberholt_autosave_nicht() {
    let d = TempDir::new("io-reihenfolge");
    let daten = d.join("daten");
    let (y1, y2) = (d.join("y1.jpg"), d.join("y2.jpg"));
    fifo(&y1);
    fifo(&y2);
    let x = d.join("x.jpg");
    std::fs::write(&x, b"foto x").unwrap();
    let io = IoWorker::new(Some(daten.clone()), Arc::new(|| {})).unwrap();
    io.send(ausstehend(1, &y1));
    io.send(ausstehend(2, &y2));
    io.send(ausstehend_mit(3, &x, stand(0.2)));
    io.send(IoJob::Load {
        generation: 9,
        photo: x.clone(),
    });
    std::fs::write(&y1, b"a").unwrap();
    let mut expected = None;
    let geladen = warte_auf(&io, Duration::from_secs(10), |r| match r {
        IoResult::Loaded {
            generation: 9,
            loaded,
            ..
        } => {
            if let Loaded::Ok { disk, .. } = loaded {
                expected = Some(*disk);
            }
            true
        }
        _ => false,
    });
    assert!(geladen, "kein Load-Ergebnis");
    // Autosave mit dem neueren Stand (Belichtung 0,9) auf dem geladenen Stand.
    let size = std::fs::metadata(&x).unwrap().len();
    let file = SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-12-13T10:00:00.000Z".into(),
        image: ImageRef::for_photo(&x, size, Fingerprint([7; 32]), None),
        edit_state: stand(0.9),
    };
    io.send(IoJob::Write {
        photo: x.clone(),
        file,
        expected,
        backup_first: false,
        fallback_only: false,
        ticket: 5,
    });
    let w = std::thread::spawn(move || std::fs::write(&y2, b"b"));
    let geschrieben = warte_auf(&io, Duration::from_secs(10), |r| {
        matches!(
            r,
            IoResult::Written {
                ticket: 5,
                result: Ok(_),
                ..
            }
        )
    });
    let _ = w.join();
    assert!(geschrieben, "Autosave nicht geschrieben");
    // Alles Restliche abarbeiten lassen.
    let _ = warte_auf(&io, Duration::from_secs(2), |_| false);
    assert_eq!(belichtung(&x, &daten), Some(0.9));
}

/// R2-APPEDITOR-5: ist `lumen-io` weg, liefert `send` sofort ein
/// Fehlerergebnis (kein still verlorener Autosave).
#[test]
fn toter_thread_liefert_fehlerergebnis() {
    let d = TempDir::new("io-tot");
    let io = IoWorker::new(Some(d.join("daten")), Arc::new(|| {})).unwrap();
    io.__stop_thread();
    let x = d.join("x.jpg");
    let file = SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-12-13T10:00:00.000Z".into(),
        image: ImageRef::for_photo(&x, 1, Fingerprint([1; 32]), None),
        edit_state: stand(0.1),
    };
    assert!(!io.send(IoJob::Write {
        photo: x.clone(),
        file,
        expected: None,
        backup_first: false,
        fallback_only: false,
        ticket: 5,
    }));
    match io.try_recv() {
        Some(IoResult::Written {
            ticket: 5,
            result: Err(lumen_sidecar::WriteError::Io(_)),
            ..
        }) => {}
        r => panic!("unerwartet: {r:?}"),
    }
    assert!(!x.exists());
}

/// N11: ohne Datenordner gestartet scheitert das reine Ausweich-Schreiben;
/// nach `SetDataDir` landet es im Ausweichordner.
#[test]
fn datenordner_spaeter_gesetzt() {
    let d = TempDir::new("io-set-data-dir");
    let daten = d.join("daten");
    let x = d.join("x.jpg");
    std::fs::write(&x, b"foto x").unwrap();
    let size = std::fs::metadata(&x).unwrap().len();
    let datei = || SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-12-20T10:00:00.000Z".into(),
        image: ImageRef::for_photo(&x, size, Fingerprint([7; 32]), None),
        edit_state: stand(0.4),
    };
    let schreiben = |ticket| IoJob::Write {
        photo: x.clone(),
        file: datei(),
        expected: None,
        backup_first: false,
        fallback_only: true,
        ticket,
    };
    let io = IoWorker::new(None, Arc::new(|| {})).unwrap();
    io.send(schreiben(1));
    let mut erst = None;
    assert!(warte_auf(&io, Duration::from_secs(10), |r| match r {
        IoResult::Written {
            ticket: 1, result, ..
        } => {
            erst = Some(result.is_ok());
            true
        }
        _ => false,
    }));
    assert_eq!(erst, Some(false), "ohne Datenordner geschrieben");
    assert!(!daten.exists());
    io.send(IoJob::SetDataDir(daten.clone()));
    io.send(schreiben(2));
    assert!(warte_auf(&io, Duration::from_secs(10), |r| matches!(
        r,
        IoResult::Written {
            ticket: 2,
            result: Ok(_),
            ..
        }
    )));
    assert_eq!(belichtung(&x, &daten), Some(0.4));
}
