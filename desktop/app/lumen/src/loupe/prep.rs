//! Hochladen fuer die Lupe (N7 Ruling 4): Thread `lumen-loupe-prep` fuehrt
//! `PrepareJob`s fuer einen Render-Platz aus (Proxy der Lupe, Neuaufbau des
//! Editors nach der Lupe, Zoom-Kachel `PrepareJob::Tile` samt Kachel-Maske,
//! sigma auf `Full`); die Schaerfemessung `PrepareJob::Sharpness` (Task 7c)
//! laeuft auf dem eigenen Thread `lumen-loupe-sharp`. `logic()` installiert ein Ergebnis nur, wenn Platz-Belegung
//! und Generation noch passen. Das Ergebnis traegt die Art des Auftrags,
//! damit ein Fehler der Messung nicht als GPU-Fehler zaehlt.

use std::sync::Arc;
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

/// Threads und Kanaele: `lumen-loupe-prep` (Proxy, Kachel, sigma, Editor)
/// und `lumen-loupe-sharp` nur fuer die Schaerfemessung (Spec „Leistung“:
/// die Messung verzoegert weder Sofortbild noch Live-Bild; ein laufender
/// Messauftrag haelt keinen Upload auf).
pub struct LoupePrep<P> {
    tx: Option<Sender<LoupePrepJob>>,
    tx_sharp: Option<Sender<LoupePrepJob>>,
    rx: Receiver<LoupePrepResult<P>>,
    threads: Vec<JoinHandle<()>>,
}

fn arbeiter<P: Send + 'static>(
    name: &str,
    preparer: Preparer<P>,
    results: Sender<LoupePrepResult<P>>,
    waker: Waker,
) -> Option<(Sender<LoupePrepJob>, JoinHandle<()>)> {
    let (tx, jobs) = channel::<LoupePrepJob>();
    let thread = std::thread::Builder::new()
        .name(name.to_owned())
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
    match thread {
        Ok(h) => Some((tx, h)),
        Err(e) => {
            eprintln!("{name}: {e}");
            None
        }
    }
}

impl<P: Send + 'static> LoupePrep<P> {
    pub fn new(preparer: Preparer<P>, waker: Waker) -> LoupePrep<P> {
        let (results, rx) = channel::<LoupePrepResult<P>>();
        let mut threads = Vec::new();
        let tx = arbeiter(
            "lumen-loupe-prep",
            Arc::clone(&preparer),
            results.clone(),
            Arc::clone(&waker),
        )
        .map(|(tx, h)| {
            threads.push(h);
            tx
        });
        let tx_sharp = arbeiter("lumen-loupe-sharp", preparer, results, waker).map(|(tx, h)| {
            threads.push(h);
            tx
        });
        LoupePrep {
            tx,
            tx_sharp,
            rx,
            threads,
        }
    }

    /// Auftrag stellen (Messung auf `lumen-loupe-sharp`, alles andere auf
    /// `lumen-loupe-prep`); ohne Thread kommt das Ergebnis sofort als Fehler.
    pub fn send(&self, j: LoupePrepJob) -> Result<(), RenderError> {
        let (tx, name) = if j.job.kind() == PreparedKind::Sharpness {
            (&self.tx_sharp, "lumen-loupe-sharp")
        } else {
            (&self.tx, "lumen-loupe-prep")
        };
        match tx {
            Some(tx) => tx.send(j).map_err(|_| RenderError::gpu(name)),
            None => Err(RenderError::gpu(name)),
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
        self.tx_sharp = None;
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}
