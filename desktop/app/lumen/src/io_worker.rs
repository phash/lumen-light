//! Thread `lumen-io` (Spec „Threads und Frame-Schleife“): Ordner auflisten,
//! Begleitdatei lesen und schreiben, strikt der Reihe nach. Die Bilddatei
//! liest `lumen-io` nie (das tut nur `lumen-open`).
//!
//! Ergebnisse gehen ueber einen Kanal zurueck; danach ruft der Thread den
//! Weckruf (`ctx.request_repaint()` in der App, in Tests beliebig).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use lumen_sidecar::{DiskState, Loaded, Location, SidecarFile, SidecarStore, WriteError, Written};

use crate::folder::{FolderList, list_folder};

/// Weckruf nach jedem Ergebnis.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Auftrag an `lumen-io`. `Write` ist gross (der ganze Stand), entsteht
/// aber hoechstens einmal je Autosave; ein `Box` waere nur Laerm.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum IoJob {
    /// Ordner auflisten (`folder::list_folder`).
    List(PathBuf),
    /// Begleitdatei des Fotos suchen und lesen.
    Load { generation: u64, photo: PathBuf },
    /// Begleitdatei schreiben (Task 15). `backup_first`: die vorhandene
    /// Begleitdatei vorher nach `.bak` umbenennen (daneben und eine eigene
    /// im Ausweichordner).
    Write {
        photo: PathBuf,
        file: SidecarFile,
        expected: Option<DiskState>,
        backup_first: bool,
        ticket: u64,
    },
    /// Begleitdatei erneut lesen (Fokus-Rueckkehr, Spec „Konflikt“): wie
    /// `Load`, aber ohne Generation; die App vergleicht den Plattenstand.
    Recheck(PathBuf),
}

/// Ergebnis eines Auftrags.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum IoResult {
    List {
        dir: PathBuf,
        result: io::Result<FolderList>,
    },
    Loaded {
        generation: u64,
        photo: PathBuf,
        loaded: Loaded,
    },
    Written {
        ticket: u64,
        photo: PathBuf,
        result: Result<Written, WriteError>,
    },
    Rechecked {
        photo: PathBuf,
        loaded: Loaded,
    },
}

/// Griff auf den Thread. Faellt er, endet der Thread nach dem letzten
/// Auftrag.
pub struct IoWorker {
    tx: Sender<IoJob>,
    rx: Receiver<IoResult>,
}

fn sichern(sidecar: &Path, store: &SidecarStore) -> io::Result<()> {
    match store.backup(sidecar) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// Vor dem ersten Schreiben („anderes Bild“, „Trotzdem behalten“): die
/// Datei daneben und eine eigene Ausweichdatei nach `.bak`. Danach findet
/// `load` nichts mehr, das Schreiben ist also kein Konflikt.
///
/// Ist der Ordner des Fotos schreibgeschuetzt, scheitert das Umbenennen
/// daneben; dann bleibt die Datei dort unberuehrt (das „alte behalten“ ist
/// damit erfuellt) und `store.write` weicht in den Ausweichordner aus.
fn alte_sichern(photo: &Path, store: &SidecarStore, data_dir: Option<&Path>) -> io::Result<()> {
    match sichern(&lumen_sidecar::beside_path(photo), store) {
        Err(e) if lumen_sidecar::is_readonly_error(&e) => {}
        r => r?,
    }
    // `load` meldet eine Ausweichdatei nur, wenn sie diesem Foto gehoert.
    let ausweich = match lumen_sidecar::load(photo, data_dir) {
        Loaded::Ok { at, .. } | Loaded::Newer { at, .. } | Loaded::Corrupt { at, .. } => {
            at == Location::Fallback
        }
        Loaded::Missing | Loaded::Unreadable { .. } => false,
    };
    if let (true, Some(d), Ok(c)) = (ausweich, data_dir, std::fs::canonicalize(photo)) {
        sichern(&lumen_sidecar::fallback_path(&c, d), store)?;
    }
    Ok(())
}

/// Ein Schreibauftrag (auf `lumen-io`, beim Beenden auch synchron aus
/// `lifecycle::write_pending_sync`): `backup_first` sichert vorher die alte
/// Datei, dann `SidecarStore::write`.
#[allow(clippy::result_large_err)]
pub fn write_sidecar(
    photo: &Path,
    file: &SidecarFile,
    expected: Option<DiskState>,
    backup_first: bool,
    store: &mut SidecarStore,
) -> Result<Written, WriteError> {
    if backup_first {
        let data_dir = store.data_dir().map(Path::to_path_buf);
        alte_sichern(photo, store, data_dir.as_deref())?;
    }
    store.write(photo, file, expected.as_ref())
}

fn ausfuehren(job: IoJob, store: &mut SidecarStore, data_dir: Option<&Path>) -> IoResult {
    match job {
        IoJob::List(dir) => {
            let result = list_folder(&dir);
            IoResult::List { dir, result }
        }
        IoJob::Load { generation, photo } => {
            let loaded = lumen_sidecar::load(&photo, data_dir);
            IoResult::Loaded {
                generation,
                photo,
                loaded,
            }
        }
        IoJob::Write {
            photo,
            file,
            expected,
            backup_first,
            ticket,
        } => {
            let result = write_sidecar(&photo, &file, expected, backup_first, store);
            IoResult::Written {
                ticket,
                photo,
                result,
            }
        }
        IoJob::Recheck(photo) => {
            let loaded = lumen_sidecar::load(&photo, data_dir);
            IoResult::Rechecked { photo, loaded }
        }
    }
}

impl IoWorker {
    /// Startet `lumen-io`; `data_dir` = Datenordner fuer den Ausweichordner.
    pub fn new(data_dir: Option<PathBuf>, waker: Waker) -> io::Result<IoWorker> {
        let (tx, jobs) = channel::<IoJob>();
        let (results, rx) = channel::<IoResult>();
        std::thread::Builder::new()
            .name("lumen-io".to_owned())
            .spawn(move || {
                let mut store = SidecarStore::new(data_dir.clone());
                for job in jobs {
                    let r = ausfuehren(job, &mut store, data_dir.as_deref());
                    if results.send(r).is_err() {
                        break;
                    }
                    waker();
                }
            })?;
        Ok(IoWorker { tx, rx })
    }

    /// Reiht einen Auftrag ein. Ist der Thread weg (Panik), geht der
    /// Auftrag verloren; `false` meldet das.
    pub fn send(&self, job: IoJob) -> bool {
        self.tx.send(job).is_ok()
    }

    /// Naechstes Ergebnis, falls da.
    pub fn try_recv(&self) -> Option<IoResult> {
        self.rx.try_recv().ok()
    }

    /// Naechstes Ergebnis, hoechstens `d` blockierend gewartet (Beenden,
    /// Grafikfehler).
    pub fn recv_timeout(&self, d: std::time::Duration) -> Option<IoResult> {
        self.rx.recv_timeout(d).ok()
    }
}
