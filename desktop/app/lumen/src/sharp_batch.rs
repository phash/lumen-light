//! Schaerfe-Pruefung im Hintergrund (N11, Spec „Schärfe prüfen“): Thread
//! `lumen-sharp-batch` misst die Bilder eines Auftrags streng nacheinander
//! (`lumen_gpu::sharpness::judge_file`: voller Decode ohne mmap,
//! `estimate_noise`, Messung, Urteil) und meldet je Bild `Measured` bzw.
//! `Failed`. Immer nur ein Bild im Speicher, `alloc::trim()` nach jedem
//! Bild. Pause greift nach dem aktuellen Bild (ein laufender Decode wird
//! nicht abgebrochen), Abbruch behaelt die fertigen Urteile (gespeichert hat
//! sie die App schon je Bild).
//!
//! Die App spricht nur ueber [`SharpBatchPort`] (Attrappe in
//! `tests/common/fake_sharp.rs`); Eintraege sind die Kandidaten des Katalogs
//! (`lumen_catalog::SharpCandidate`, Pre-Flight F19). Das Urteil traegt
//! Groesse, mtime und Inhalts-Hash aus dieser Zeile, nie spaeter gelesene
//! Werte.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

use lumen_catalog::{ImageId, SharpCandidate};
use lumen_core::library::sharpness::{SHARPNESS_VERDICT_VERSION, SharpnessRecord};
use lumen_raw::{DecoderRegistry, Notify, TaskCx};

/// Name des Threads.
pub const SHARP_THREAD: &str = "lumen-sharp-batch";

/// Meldung des Threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharpEvent {
    /// Urteil fuer ein Bild (auch „nicht beurteilbar“).
    Measured { id: ImageId, rec: SharpnessRecord },
    /// Nicht messbar (Datei fehlt, Decode-Fehler, Nikon HE …).
    Failed { id: ImageId },
    /// `done` = bearbeitet (gemessen + gescheitert) von `total`.
    Progress { done: u64, total: u64 },
    /// Lauf zu Ende: `done` = gemessen, `failed` = nicht messbar,
    /// `cancelled` = vorzeitig abgebrochen.
    Finished {
        done: u64,
        failed: u64,
        total: u64,
        cancelled: bool,
    },
}

/// Naht App <-> Thread.
pub trait SharpBatchPort: Send {
    /// Startet einen Lauf; waehrend eines Laufs ohne Wirkung.
    fn start(&self, items: Vec<SharpCandidate>);
    /// Bricht den Lauf ab (ein laufender Decode wird abgebrochen).
    fn cancel(&self);
    /// Pause nach dem aktuellen Bild bzw. weiter.
    fn set_paused(&self, on: bool);
    /// Thread-Deckel fuer Decode und Messung ab dem naechsten Bild.
    fn set_max_threads(&self, n: usize);
    fn poll(&self) -> Vec<SharpEvent>;
    /// Laeuft ein Lauf (bis `Finished` erzeugt ist)?
    fn running(&self) -> bool;
}

struct Zustand {
    auftrag: Option<Vec<SharpCandidate>>,
    running: bool,
    paused: bool,
    shutdown: bool,
    events: Vec<SharpEvent>,
    /// Testhaken: nach so vielen Bildern selbst pausieren.
    pause_after: Option<u64>,
}

struct Geteilt {
    z: Mutex<Zustand>,
    cv: Condvar,
    /// Abbruch des laufenden Auftrags (auch fuer den Decode).
    cancel: Arc<AtomicBool>,
    max_threads: AtomicUsize,
    trims: AtomicU64,
    notify: Notify,
}

impl Geteilt {
    fn sperre(&self) -> MutexGuard<'_, Zustand> {
        self.z.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn melde(&self, e: SharpEvent) {
        self.sperre().events.push(e);
        (self.notify)();
    }
}

/// Echter Thread `lumen-sharp-batch`.
pub struct SharpBatch {
    geteilt: Arc<Geteilt>,
    handle: Option<JoinHandle<()>>,
}

impl SharpBatch {
    /// Startet den Thread (wartet ohne Auftrag). Thread-Deckel bis zum
    /// ersten `set_max_threads`: 1.
    pub fn spawn(registry: Arc<DecoderRegistry>, notify: Notify) -> SharpBatch {
        let geteilt = Arc::new(Geteilt {
            z: Mutex::new(Zustand {
                auftrag: None,
                running: false,
                paused: false,
                shutdown: false,
                events: Vec::new(),
                pause_after: None,
            }),
            cv: Condvar::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            max_threads: AtomicUsize::new(1),
            trims: AtomicU64::new(0),
            notify,
        });
        let g = Arc::clone(&geteilt);
        let handle = std::thread::Builder::new()
            .name(SHARP_THREAD.into())
            .spawn(move || lauf(&registry, &g))
            .map_err(|e| eprintln!("lumen: Thread {SHARP_THREAD} nicht gestartet: {e}"))
            .ok();
        SharpBatch { geteilt, handle }
    }

    /// Nur Tests: `alloc::trim()`-Aufrufe dieses Threads (je Bild einer,
    /// Pre-Flight F13; nicht der prozessweite Zaehler).
    #[doc(hidden)]
    pub fn __trims(&self) -> u64 {
        self.geteilt.trims.load(Ordering::SeqCst)
    }

    /// Nur Tests: nach `n` bearbeiteten Bildern selbst pausieren (wie
    /// `set_paused(true)` genau zwischen zwei Bildern).
    #[doc(hidden)]
    pub fn __pause_after(&self, n: u64) {
        self.geteilt.sperre().pause_after = Some(n);
    }
}

impl SharpBatchPort for SharpBatch {
    fn start(&self, items: Vec<SharpCandidate>) {
        let mut z = self.geteilt.sperre();
        if z.running || self.handle.is_none() {
            return;
        }
        self.geteilt.cancel.store(false, Ordering::SeqCst);
        z.running = true;
        z.auftrag = Some(items);
        self.geteilt.cv.notify_all();
    }

    fn cancel(&self) {
        let z = self.geteilt.sperre();
        if z.running {
            self.geteilt.cancel.store(true, Ordering::SeqCst);
        }
        drop(z);
        self.geteilt.cv.notify_all();
    }

    fn set_paused(&self, on: bool) {
        self.geteilt.sperre().paused = on;
        self.geteilt.cv.notify_all();
    }

    fn set_max_threads(&self, n: usize) {
        self.geteilt.max_threads.store(n.max(1), Ordering::SeqCst);
    }

    fn poll(&self) -> Vec<SharpEvent> {
        std::mem::take(&mut self.geteilt.sperre().events)
    }

    fn running(&self) -> bool {
        self.geteilt.sperre().running
    }
}

impl Drop for SharpBatch {
    fn drop(&mut self) {
        self.geteilt.sperre().shutdown = true;
        self.geteilt.cancel.store(true, Ordering::SeqCst);
        self.geteilt.cv.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Schleife des Threads: auf einen Auftrag warten, ihn abarbeiten.
fn lauf(registry: &DecoderRegistry, g: &Geteilt) {
    loop {
        let items = {
            let mut z = g.sperre();
            loop {
                if z.shutdown {
                    return;
                }
                if let Some(a) = z.auftrag.take() {
                    break a;
                }
                z = g.cv.wait(z).unwrap_or_else(|e| e.into_inner());
            }
        };
        let ende = auftrag(registry, g, &items);
        let mut z = g.sperre();
        z.events.push(ende);
        z.running = false;
        drop(z);
        (g.notify)();
    }
}

/// Wartet, solange pausiert ist. `false` = abgebrochen bzw. Ende.
fn warte_pause(g: &Geteilt) -> bool {
    let mut z = g.sperre();
    loop {
        if z.shutdown || g.cancel.load(Ordering::SeqCst) {
            return false;
        }
        if !z.paused {
            return true;
        }
        z = g.cv.wait(z).unwrap_or_else(|e| e.into_inner());
    }
}

/// Ein Auftrag; Ergebnis = `Finished`.
fn auftrag(registry: &DecoderRegistry, g: &Geteilt, items: &[SharpCandidate]) -> SharpEvent {
    let total = items.len() as u64;
    let (mut done, mut failed) = (0u64, 0u64);
    for it in items {
        if !warte_pause(g) {
            return SharpEvent::Finished {
                done,
                failed,
                total,
                cancelled: true,
            };
        }
        // Beide Deckel (Decode und Messung) aus demselben Wert.
        let n = g.max_threads.load(Ordering::SeqCst).max(1);
        let cx = TaskCx {
            cancel: Arc::clone(&g.cancel),
            max_threads: Some(u32::try_from(n).unwrap_or(u32::MAX)),
        };
        let r = lumen_gpu::sharpness::judge_file(registry, &it.path, &cx, n);
        lumen_raw::alloc::trim();
        g.trims.fetch_add(1, Ordering::SeqCst);
        match r {
            Ok(j) => {
                done += 1;
                g.melde(SharpEvent::Measured {
                    id: it.id,
                    rec: SharpnessRecord {
                        verdict: j.verdict,
                        version: SHARPNESS_VERDICT_VERSION,
                        size: it.size,
                        mtime_ns: it.mtime_ns,
                        sha256: it.content_sha256,
                    },
                });
            }
            // Abgebrochen: das Bild zaehlt weder als gemessen noch als
            // gescheitert.
            Err(_) if g.cancel.load(Ordering::SeqCst) => {
                return SharpEvent::Finished {
                    done,
                    failed,
                    total,
                    cancelled: true,
                };
            }
            Err(_) => {
                failed += 1;
                g.melde(SharpEvent::Failed { id: it.id });
            }
        }
        g.melde(SharpEvent::Progress {
            done: done + failed,
            total,
        });
        let mut z = g.sperre();
        if z.pause_after == Some(done + failed) {
            z.pause_after = None;
            z.paused = true;
        }
    }
    SharpEvent::Finished {
        done,
        failed,
        total,
        cancelled: false,
    }
}
