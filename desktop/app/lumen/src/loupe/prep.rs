//! Hochladen fuer die Lupe (N7 Ruling 4): Thread `lumen-loupe-prep` fuehrt
//! `PrepareJob`s fuer einen Render-Platz aus (Proxy der Lupe, Neuaufbau des
//! Editors nach der Lupe, Zoom-Kachel `PrepareJob::Tile` samt Kachel-Maske,
//! sigma auf `Full`); die Schaerfemessung `PrepareJob::Sharpness` (Task 7c)
//! laeuft auf dem eigenen Thread `lumen-loupe-sharp`. `logic()` installiert ein Ergebnis nur, wenn Platz-Belegung
//! und Generation noch passen. Das Ergebnis traegt die Art des Auftrags,
//! damit ein Fehler der Messung nicht als GPU-Fehler zaehlt.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use crate::io_worker::Waker;
use crate::render::{PrepareJob, PreparedKind, Preparer, RenderError, RenderSlot};
use crate::strings;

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
    /// Gestellte, noch nicht fertige Auftraege je Thread (`prep`, `sharp`;
    /// Diagnose Speicher, Optimierungsrunde N7 Task 16).
    pending: [Arc<AtomicUsize>; 2],
    /// Generationen, deren Auftraege noch gebraucht werden (Fensterbilder,
    /// Kachel); ein Auftrag einer anderen Generation wird uebersprungen, ohne
    /// zu laufen und ohne Ergebnis (Abschluss-Review R1). Der Editor-Neuaufbau
    /// (`RenderSlot::Editor`) laeuft immer.
    live: Live,
}

/// Gemeinsame Menge der lebenden Generationen.
type Live = Arc<Mutex<HashSet<u64>>>;

fn lebt(live: &Live, j: &LoupePrepJob) -> bool {
    j.slot == RenderSlot::Editor
        || live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&j.generation)
}

fn arbeiter<P: Send + 'static>(
    name: &str,
    preparer: Preparer<P>,
    results: Sender<LoupePrepResult<P>>,
    waker: Waker,
    pending: Arc<AtomicUsize>,
    live: Live,
) -> Option<(Sender<LoupePrepJob>, JoinHandle<()>)> {
    let (tx, jobs) = channel::<LoupePrepJob>();
    let thread = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            for j in jobs {
                // Veraltet (Bild hat Lupe bzw. Fenster verlassen): nicht
                // rechnen, das `Arc<Full>` sofort frei.
                if !lebt(&live, &j) {
                    pending.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let kind = j.job.kind();
                // Eine Panik im Preparer beendet den Thread nicht und laesst
                // das Bild nicht ewig „unterwegs“: sie kommt als Fehler
                // zurueck (wie `lumen-io`, Abschluss-Review R1).
                let r = catch_unwind(AssertUnwindSafe(|| preparer(j.job)))
                    .unwrap_or_else(|_| Err(RenderError::gpu(strings::ERR_WORKER_PANIC_PREP)));
                pending.fetch_sub(1, Ordering::Relaxed);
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
        let pending = [Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0))];
        let live: Live = Arc::default();
        let tx = arbeiter(
            "lumen-loupe-prep",
            Arc::clone(&preparer),
            results.clone(),
            Arc::clone(&waker),
            Arc::clone(&pending[0]),
            Arc::clone(&live),
        )
        .map(|(tx, h)| {
            threads.push(h);
            tx
        });
        let tx_sharp = arbeiter(
            "lumen-loupe-sharp",
            preparer,
            results,
            waker,
            Arc::clone(&pending[1]),
            Arc::clone(&live),
        )
        .map(|(tx, h)| {
            threads.push(h);
            tx
        });
        LoupePrep {
            tx,
            tx_sharp,
            rx,
            threads,
            pending,
            live,
        }
    }

    /// Nur noch Auftraege der Generationen behalten, fuer die `keep` gilt
    /// (Fensterbilder und Kachel von Lupe bzw. Vergleich); wartende
    /// Auftraege anderer Generationen laufen nicht mehr.
    pub fn retain_live(&self, keep: impl Fn(u64) -> bool) {
        self.live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|g| keep(*g));
    }

    /// Gestellte, noch nicht fertige Auftraege (`lumen-loupe-prep`,
    /// `lumen-loupe-sharp`).
    pub fn pending(&self) -> [usize; 2] {
        self.pending.each_ref().map(|p| p.load(Ordering::Relaxed))
    }

    /// Auftrag stellen (Messung auf `lumen-loupe-sharp`, alles andere auf
    /// `lumen-loupe-prep`); ohne Thread kommt das Ergebnis sofort als Fehler.
    pub fn send(&self, j: LoupePrepJob) -> Result<(), RenderError> {
        let (tx, name, zaehler) = if j.job.kind() == PreparedKind::Sharpness {
            (&self.tx_sharp, "lumen-loupe-sharp", &self.pending[1])
        } else {
            (&self.tx, "lumen-loupe-prep", &self.pending[0])
        };
        let Some(tx) = tx else {
            return Err(RenderError::gpu(name));
        };
        if j.slot != RenderSlot::Editor {
            self.live
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(j.generation);
        }
        zaehler.fetch_add(1, Ordering::Relaxed);
        tx.send(j).map_err(|_| {
            zaehler.fetch_sub(1, Ordering::Relaxed);
            RenderError::gpu(name)
        })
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
