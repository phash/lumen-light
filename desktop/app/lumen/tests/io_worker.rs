//! `lumen-io` (Review r1 APPEDITOR-3/-4): eilige Auftraege vor
//! liegengebliebenen Begleitdateien, Panik je Auftrag abgefangen.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::TempDir;
use lumen::io_worker::{IoJob, IoResult, IoWorker};
use lumen_core::editor::EditorState;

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
    IoJob::WritePending {
        ticket,
        photo: photo.to_path_buf(),
        edit_state: EditorState::new().to_edit_state(),
        known: None,
        own: None,
    }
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
