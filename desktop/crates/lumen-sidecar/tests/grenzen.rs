//! Final-Review 3 (Sicherheit): gelesen wird nur eine regulaere Datei bis
//! 4 MiB. FIFO, Geraet oder Symlink neben dem Foto haengen die App nicht auf
//! und werden nie ersetzt; eine zu grosse Datei gilt als nicht lesbar
//! (Spec „nicht lesbar: wie neuere Version, nicht ueberschreiben“).

mod common;

use std::path::PathBuf;
#[cfg(unix)]
use std::time::Duration;

use common::{TempDir, datei};
use lumen_sidecar::{Loaded, Location, SidecarStore, WriteError, beside_path, load, to_bytes};

/// Obergrenze laut `store.rs` (`MAX_SIDECAR_BYTES`).
const GRENZE: usize = 4 * 1024 * 1024;

fn foto(dir: &TempDir) -> PathBuf {
    let p = dir.join("DSC_0001.NEF");
    std::fs::write(&p, b"kein echtes RAW").unwrap();
    p
}

/// Gueltige Begleitdatei, mit Leerzeichen auf `len` Bytes aufgefuellt.
fn aufgefuellt(len: usize) -> Vec<u8> {
    let mut b = to_bytes(&datei("2026-11-30T14:03:12.345Z", 0.5, None));
    assert!(b.len() < len);
    b.resize(len, b' ');
    b
}

fn ist_unlesbar_daneben(l: &Loaded) -> bool {
    matches!(
        l,
        Loaded::Unreadable {
            at: Location::Beside,
            ..
        }
    )
}

#[test]
fn genau_an_der_grenze_lesbar() {
    let dir = TempDir::new("grenze-genau");
    assert_eq!(GRENZE as u64, lumen_sidecar::MAX_SIDECAR_BYTES);
    let photo = foto(&dir);
    std::fs::write(beside_path(&photo), aufgefuellt(GRENZE)).unwrap();
    assert!(matches!(load(&photo, None), Loaded::Ok { .. }));
}

#[test]
fn zu_gross_unlesbar_und_nie_ueberschrieben() {
    let dir = TempDir::new("grenze-zu-gross");
    let photo = foto(&dir);
    let neben = beside_path(&photo);
    let gross = aufgefuellt(GRENZE + 1);
    std::fs::write(&neben, &gross).unwrap();
    let l = load(&photo, None);
    assert!(ist_unlesbar_daneben(&l), "{l:?}");
    let mut store = SidecarStore::new(Some(dir.join("data")));
    let r = store.write(&photo, &datei("2026-11-30T14:04:00.000Z", 0.2, None), None);
    assert!(
        matches!(
            r,
            Err(WriteError::Conflict {
                current: Loaded::Unreadable { .. }
            })
        ),
        "{r:?}"
    );
    assert!(
        std::fs::read(&neben).unwrap() == gross,
        "nicht ueberschrieben"
    );
}

/// `load` auf einem eigenen Thread; `None` = nach 10 s nicht zurueck.
#[cfg(unix)]
fn load_mit_frist(photo: PathBuf) -> Option<Loaded> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(load(&photo, None));
    });
    rx.recv_timeout(Duration::from_secs(10)).ok()
}

#[cfg(unix)]
#[test]
fn fifo_daneben_haengt_nicht() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::FileTypeExt;
    let dir = TempDir::new("grenze-fifo");
    let photo = foto(&dir);
    let neben = beside_path(&photo);
    let c = std::ffi::CString::new(neben.as_os_str().as_bytes()).unwrap();
    // SAFETY: gueltiger, nullterminierter Pfad.
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
    let l = load_mit_frist(photo.clone()).expect("load haengt an einem FIFO");
    assert!(ist_unlesbar_daneben(&l), "{l:?}");
    let mut store = SidecarStore::new(Some(dir.join("data")));
    let (tx, rx) = std::sync::mpsc::channel();
    let p = photo.clone();
    std::thread::spawn(move || {
        let r = store.write(&p, &datei("2026-11-30T14:04:00.000Z", 0.2, None), None);
        let _ = tx.send(matches!(
            r,
            Err(WriteError::Conflict {
                current: Loaded::Unreadable { .. }
            })
        ));
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).ok(),
        Some(true),
        "Schreiben haengt nicht und ersetzt den FIFO nicht"
    );
    assert!(
        std::fs::symlink_metadata(&neben)
            .unwrap()
            .file_type()
            .is_fifo()
    );
}

#[cfg(unix)]
#[test]
fn symlink_daneben_unlesbar_und_ziel_bleibt() {
    let dir = TempDir::new("grenze-symlink");
    let photo = foto(&dir);
    let ziel = dir.join("anderswo.lumen");
    let inhalt = to_bytes(&datei("2026-11-30T14:03:12.345Z", 0.5, None));
    std::fs::write(&ziel, &inhalt).unwrap();
    std::os::unix::fs::symlink(&ziel, beside_path(&photo)).unwrap();
    let l = load_mit_frist(photo.clone()).unwrap();
    assert!(ist_unlesbar_daneben(&l), "{l:?}");
    let mut store = SidecarStore::new(Some(dir.join("data")));
    let r = store.write(&photo, &datei("2026-11-30T14:04:00.000Z", 0.2, None), None);
    assert!(matches!(r, Err(WriteError::Conflict { .. })), "{r:?}");
    assert_eq!(std::fs::read(&ziel).unwrap(), inhalt);
    assert!(
        std::fs::symlink_metadata(beside_path(&photo))
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[cfg(windows)]
#[test]
fn fifo_daneben_haengt_nicht() {
    eprintln!("SKIP fifo_daneben_haengt_nicht (Windows)");
}

#[cfg(windows)]
#[test]
fn symlink_daneben_unlesbar_und_ziel_bleibt() {
    eprintln!("SKIP symlink_daneben_unlesbar_und_ziel_bleibt (Windows)");
}
