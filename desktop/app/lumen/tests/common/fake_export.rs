//! Attrappe des Export-Threads (N8 Task 8): merkt Auftraege und Abbrueche,
//! Ereignisse legt der Test per `push` hinein.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use lumen::export_worker::{ExportBackend, ExportEvent, ExportItem, ExportJobId};
use lumen_export::ExportOptions;

#[derive(Default)]
pub struct FakeExportState {
    /// Gestartete Stapel: (ID, Pfade, Optionen).
    pub started: Vec<(ExportJobId, Vec<PathBuf>, ExportOptions)>,
    /// Gestartete Eintraege (mit `live`/`catalog`).
    pub items: Vec<Vec<ExportItem>>,
    pub cancelled: Vec<ExportJobId>,
    pub card_roots: Vec<PathBuf>,
    pub events: Vec<ExportEvent>,
    /// `running()`; wird mit `start` wahr, der Test setzt es zurueck.
    pub running: bool,
}

/// Geteilter Zustand: der Test behaelt eine Kopie des `Arc`.
#[derive(Clone, Default)]
pub struct FakeExport(pub Arc<Mutex<FakeExportState>>);

impl FakeExport {
    pub fn push(&self, e: ExportEvent) {
        self.0.lock().unwrap().events.push(e);
    }

    pub fn set_running(&self, on: bool) {
        self.0.lock().unwrap().running = on;
    }
}

impl ExportBackend for FakeExport {
    fn start(&self, items: Vec<ExportItem>, opts: ExportOptions) -> ExportJobId {
        let mut s = self.0.lock().unwrap();
        let id = ExportJobId(s.started.len() as u64 + 1);
        s.started
            .push((id, items.iter().map(|i| i.path.clone()).collect(), opts));
        s.items.push(items);
        s.running = true;
        id
    }

    fn cancel(&self, job: ExportJobId) {
        self.0.lock().unwrap().cancelled.push(job);
    }

    fn poll(&self) -> Vec<ExportEvent> {
        std::mem::take(&mut self.0.lock().unwrap().events)
    }

    fn running(&self) -> bool {
        self.0.lock().unwrap().running
    }

    fn set_card_roots(&self, roots: Vec<PathBuf>) {
        self.0.lock().unwrap().card_roots = roots;
    }
}
