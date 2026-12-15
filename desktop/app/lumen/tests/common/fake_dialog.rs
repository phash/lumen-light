//! `FakeDialog`: `FileDialogPort` fuer kittests (N7 Task 13). Liefert die mit
//! `naechste_*` eingelegten Antworten der Reihe nach (sonst „abgebrochen“)
//! und zeichnet Startordner und Dateinamen-Vorschlaege auf. Kein echter
//! rfd-Dialog.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use lumen::app::{DialogMissing, FileDialogPort};

type Antwort = Result<Option<PathBuf>, DialogMissing>;

#[derive(Default)]
struct Inner {
    picks: VecDeque<Antwort>,
    saves: VecDeque<Antwort>,
    /// Startordner je `pick_profile`.
    pick_starts: Vec<Option<PathBuf>>,
    /// (Startordner, Dateiname) je `save_profile`.
    save_calls: Vec<(Option<PathBuf>, String)>,
}

/// Geteilter Griff: die App haelt eine Kopie als `Box<dyn FileDialogPort>`.
#[derive(Clone, Default)]
pub struct FakeDialog {
    inner: Arc<Mutex<Inner>>,
}

impl FakeDialog {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    /// Antwort fuer das naechste `pick_profile`.
    pub fn naechste_wahl(&self, a: Antwort) {
        self.lock().picks.push_back(a);
    }

    /// Antwort fuer das naechste `save_profile`.
    pub fn naechstes_ziel(&self, a: Antwort) {
        self.lock().saves.push_back(a);
    }

    pub fn pick_starts(&self) -> Vec<Option<PathBuf>> {
        self.lock().pick_starts.clone()
    }

    pub fn save_calls(&self) -> Vec<(Option<PathBuf>, String)> {
        self.lock().save_calls.clone()
    }

    pub fn port(&self) -> Box<dyn FileDialogPort> {
        Box::new(self.clone())
    }
}

impl FileDialogPort for FakeDialog {
    fn pick(&self, _start: Option<PathBuf>) -> Antwort {
        Ok(None)
    }

    fn pick_profile(&self, start: Option<PathBuf>) -> Antwort {
        let mut g = self.lock();
        g.pick_starts.push(start);
        g.picks.pop_front().unwrap_or(Ok(None))
    }

    fn save_profile(&self, start: Option<PathBuf>, default_name: &str) -> Antwort {
        let mut g = self.lock();
        g.save_calls.push((start, default_name.to_owned()));
        g.saves.pop_front().unwrap_or(Ok(None))
    }
}
