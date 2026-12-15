//! Hochladen fuer die Lupe (N7 Ruling 4): Thread `lumen-loupe-prep` fuehrt
//! `PrepareJob`s fuer einen Render-Platz aus (Proxy der Lupe, Neuaufbau des
//! Editors nach der Lupe, Zoom-Kachel `PrepareJob::Tile` samt Kachel-Maske,
//! sigma auf `Full`, danach die Schaerfemessung `PrepareJob::Sharpness`,
//! Task 7c). `logic()` installiert ein Ergebnis nur, wenn Platz-Belegung
//! und Generation noch passen. Das Ergebnis traegt die Art des Auftrags,
//! damit ein Fehler der Messung nicht als GPU-Fehler zaehlt.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use crate::io_worker::Waker;
use crate::render::{PrepareJob, PreparedKind, Preparer, RenderError, RenderSlot};

/// Auftrag an `lumen-loupe-prep`.
#[derive(Debug, Clone, PartialEq)]
pub struct LoupePrepJob {
    pub slot: RenderSlot,
    pub generation: u64,
    pub job: PrepareJob,
}

/// Ergebnis: Platz, Generation, Art des Auftrags, aufbereitetes Bild.
pub type LoupePrepResult<P> = (RenderSlot, u64, PreparedKind, Result<P, RenderError>);

/// Thread und Kanaele.
pub struct LoupePrep<P> {
    tx: Option<Sender<LoupePrepJob>>,
    rx: Receiver<LoupePrepResult<P>>,
    thread: Option<JoinHandle<()>>,
}

impl<P: Send + 'static> LoupePrep<P> {
    pub fn new(preparer: Preparer<P>, waker: Waker) -> LoupePrep<P> {
        let (tx, jobs) = channel::<LoupePrepJob>();
        let (results, rx) = channel::<LoupePrepResult<P>>();
        let thread = std::thread::Builder::new()
            .name("lumen-loupe-prep".to_owned())
            .spawn(move || {
                for j in jobs {
                    let kind = j.job.kind();
                    let r = preparer(j.job);
                    if results.send((j.slot, j.generation, kind, r)).is_err() {
                        return;
                    }
                    waker();
                }
            });
        let thread = match thread {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("lumen-loupe-prep: {e}");
                None
            }
        };
        LoupePrep {
            tx: Some(tx),
            rx,
            thread,
        }
    }

    /// Auftrag stellen; ohne Thread kommt das Ergebnis sofort als Fehler.
    pub fn send(&self, j: LoupePrepJob) -> Result<(), RenderError> {
        match &self.tx {
            Some(tx) if self.thread.is_some() => {
                tx.send(j).map_err(|_| RenderError::gpu("lumen-loupe-prep"))
            }
            _ => Err(RenderError::gpu("lumen-loupe-prep")),
        }
    }

    /// Fertige Ergebnisse (nur `logic()`).
    pub fn poll(&self) -> Vec<LoupePrepResult<P>> {
        self.rx.try_iter().collect()
    }
}

impl<P> Drop for LoupePrep<P> {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}
