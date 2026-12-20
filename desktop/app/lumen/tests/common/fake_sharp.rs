//! Attrappe des Schaerfe-Threads `lumen-sharp-batch` (N11 Task 10): merkt
//! Auftraege, Abbrueche, Pause und Thread-Deckel; Ereignisse legt der Test
//! per `push` hinein.

use std::sync::{Arc, Mutex};

use lumen::sharp_batch::{SharpBatchPort, SharpEvent};
use lumen_catalog::SharpCandidate;

#[derive(Default)]
pub struct FakeSharpState {
    /// Gestartete Auftraege.
    pub started: Vec<Vec<SharpCandidate>>,
    pub cancels: usize,
    /// Jeder `set_paused`-Aufruf in Reihenfolge.
    pub paused: Vec<bool>,
    /// Jeder `set_max_threads`-Aufruf in Reihenfolge.
    pub max_threads: Vec<usize>,
    pub events: Vec<SharpEvent>,
    /// `running()`; wird mit `start` wahr, mit `Finished` per `push` falsch.
    pub running: bool,
}

/// Geteilter Zustand: der Test behaelt eine Kopie des `Arc`.
#[derive(Clone, Default)]
pub struct FakeSharp(pub Arc<Mutex<FakeSharpState>>);

impl FakeSharp {
    pub fn push(&self, e: SharpEvent) {
        let mut s = self.0.lock().unwrap();
        if matches!(e, SharpEvent::Finished { .. }) {
            s.running = false;
        }
        s.events.push(e);
    }

    pub fn set_running(&self, on: bool) {
        self.0.lock().unwrap().running = on;
    }

    pub fn started(&self) -> Vec<Vec<SharpCandidate>> {
        self.0.lock().unwrap().started.clone()
    }

    pub fn cancels(&self) -> usize {
        self.0.lock().unwrap().cancels
    }

    /// Letzter `set_paused`-Wert (`None` = nie gesetzt).
    pub fn paused(&self) -> Option<bool> {
        self.0.lock().unwrap().paused.last().copied()
    }

    pub fn paused_calls(&self) -> Vec<bool> {
        self.0.lock().unwrap().paused.clone()
    }

    pub fn max_threads(&self) -> Option<usize> {
        self.0.lock().unwrap().max_threads.last().copied()
    }

    pub fn max_threads_calls(&self) -> Vec<usize> {
        self.0.lock().unwrap().max_threads.clone()
    }
}

impl SharpBatchPort for FakeSharp {
    fn start(&self, items: Vec<SharpCandidate>) {
        let mut s = self.0.lock().unwrap();
        if s.running {
            return;
        }
        s.started.push(items);
        s.running = true;
    }

    fn cancel(&self) {
        self.0.lock().unwrap().cancels += 1;
    }

    fn set_paused(&self, on: bool) {
        self.0.lock().unwrap().paused.push(on);
    }

    fn set_max_threads(&self, n: usize) {
        self.0.lock().unwrap().max_threads.push(n);
    }

    fn poll(&self) -> Vec<SharpEvent> {
        std::mem::take(&mut self.0.lock().unwrap().events)
    }

    fn running(&self) -> bool {
        self.0.lock().unwrap().running
    }
}
