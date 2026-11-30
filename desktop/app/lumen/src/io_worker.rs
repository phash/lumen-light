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

use lumen_sidecar::{DiskState, Loaded, SidecarFile, SidecarStore, WriteError, Written};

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
    /// Begleitdatei daneben vorher nach `.bak` umbenennen.
    Write {
        photo: PathBuf,
        file: SidecarFile,
        expected: Option<DiskState>,
        backup_first: bool,
        ticket: u64,
    },
    /// Aktueller Stand der Begleitdatei (Fokus-Rueckkehr, Task 15).
    DiskState(PathBuf),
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
    DiskState {
        photo: PathBuf,
        state: Option<DiskState>,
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
            let gesichert = if backup_first {
                sichern(&lumen_sidecar::beside_path(&photo), store)
            } else {
                Ok(())
            };
            let result = match gesichert {
                Ok(()) => store.write(&photo, &file, expected.as_ref()),
                Err(e) => Err(WriteError::Io(e)),
            };
            IoResult::Written {
                ticket,
                photo,
                result,
            }
        }
        IoJob::DiskState(photo) => {
            let state = store.disk_state(&photo);
            IoResult::DiskState { photo, state }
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
}
