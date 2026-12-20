//! Attrappe des `NetPort` (N9 Task 12, Muster `FakeCatalog`): zeichnet die
//! Auftraege auf, der Test schiebt die Antworten selbst nach.
#![allow(dead_code)]

use std::sync::{Arc, Mutex, MutexGuard};

use lumen::net_bridge::NetPort;
use lumen_net::{NetEvent, NetRequest};

#[derive(Default)]
struct Inner {
    sent: Vec<(u64, NetRequest)>,
    events: Vec<NetEvent>,
    next_id: u64,
    /// Auftraege unter dieser Nummer sind abgebrochen.
    cancelled_below: u64,
    cancels: usize,
    server: Option<String>,
}

#[derive(Clone, Default)]
pub struct FakeNet(Arc<Mutex<Inner>>);

impl FakeNet {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn port(&self) -> Box<dyn NetPort> {
        Box::new(self.clone())
    }

    /// Alle Auftraege mit Nummer.
    pub fn sent(&self) -> Vec<(u64, NetRequest)> {
        self.lock().sent.clone()
    }

    /// Nur die Auftraege (ohne Vorschaubilder, die die App von selbst holt).
    pub fn sent_ohne_vorschau(&self) -> Vec<(u64, NetRequest)> {
        self.sent()
            .into_iter()
            .filter(|(_, r)| !matches!(r, NetRequest::Preview { .. }))
            .collect()
    }

    /// Nummer des letzten Auftrags, der `f` erfuellt.
    pub fn letzte(&self, f: impl Fn(&NetRequest) -> bool) -> Option<(u64, NetRequest)> {
        self.sent().into_iter().rev().find(|(_, r)| f(r))
    }

    /// Antwort fuer `poll` (nur, wenn der Auftrag nicht abgebrochen ist).
    pub fn push(&self, e: NetEvent) {
        self.lock().events.push(e);
    }

    /// Laeuft der Auftrag `id` noch im Netz-Thread? Wie `lumen-net`: abgebrochen
    /// sind kleinere Nummern ausser Konto-Befehlen (`NetRequest::survives_cancel`).
    pub fn laeuft(&self, id: u64) -> bool {
        let g = self.lock();
        g.sent
            .iter()
            .find(|(i, _)| *i == id)
            .is_some_and(|(_, r)| id >= g.cancelled_below || r.survives_cancel())
    }

    pub fn cancels(&self) -> usize {
        self.lock().cancels
    }

    pub fn server(&self) -> Option<String> {
        self.lock().server.clone()
    }
}

impl NetPort for FakeNet {
    fn send(&mut self, r: NetRequest) -> u64 {
        let mut g = self.lock();
        g.next_id += 1;
        let id = g.next_id;
        g.sent.push((id, r));
        id
    }

    fn poll(&mut self) -> Vec<NetEvent> {
        let mut g = self.lock();
        let grenze = g.cancelled_below;
        std::mem::take(&mut g.events)
            .into_iter()
            .filter(|e| {
                // Wie `lumen-net`: Antworten des Update-Abrufs ueberleben `cancel_all`.
                matches!(e, NetEvent::Releases { .. })
                    || e.request_id().is_none_or(|id| id >= grenze)
            })
            .collect()
    }

    fn cancel_all(&mut self) {
        let mut g = self.lock();
        g.cancelled_below = g.next_id + 1;
        g.cancels += 1;
    }

    fn set_server(&mut self, server: &str) {
        self.lock().server = Some(server.to_owned());
    }
}
