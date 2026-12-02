//! Interne Ereignisse fuer den spaeteren EventBus (Spec „Plugin-Nahtstellen“,
//! „Ereignisse“): `image-opened` nach `Editable`, `edit-changed` je
//! History-Commit (250 ms gebuendelt), `interaction` mit dem Zeitstempel der
//! letzten interaktiven Aenderung. Der GPU-Scheduler aus N6 liest daraus.
//!
//! In N3 liest noch niemand mit; damit der Kanal ohne Leser nicht waechst,
//! haelt er hoechstens `CAPACITY` Ereignisse (aelteste fallen weg) und fasst
//! direkt aufeinanderfolgende `Interaction`-Ereignisse zusammen.

use std::collections::VecDeque;
use std::path::PathBuf;

use crate::clock::Millis;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppEvent {
    ImageOpened(PathBuf),
    EditChanged,
    Interaction(Millis),
}

/// Hoechstzahl gepufferter Ereignisse.
pub const CAPACITY: usize = 256;

#[derive(Debug, Default)]
pub struct EventBus {
    queue: VecDeque<AppEvent>,
    last_interaction: Option<Millis>,
    interacting: bool,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn emit(&mut self, e: AppEvent) {
        if let AppEvent::Interaction(t) = e {
            self.last_interaction = Some(self.last_interaction.map_or(t, |l| l.max(t)));
            if let Some(AppEvent::Interaction(prev)) = self.queue.back_mut() {
                *prev = (*prev).max(t);
                return;
            }
        }
        if self.queue.len() == CAPACITY {
            self.queue.pop_front();
        }
        self.queue.push_back(e);
    }

    /// Alle gepufferten Ereignisse in Reihenfolge, der Puffer ist danach leer.
    pub fn drain(&mut self) -> Vec<AppEvent> {
        self.queue.drain(..).collect()
    }

    /// Zeitstempel der letzten interaktiven Aenderung (bleibt nach `drain`).
    pub fn last_interaction(&self) -> Option<Millis> {
        self.last_interaction
    }

    /// Eine Overlay-Geste beginnt (`true`) bzw. endet (`false`).
    pub fn set_interacting(&mut self, on: bool) {
        self.interacting = on;
    }

    /// Laeuft gerade eine Overlay-Geste?
    pub fn interacting(&self) -> bool {
        self.interacting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reihenfolge_und_leeren() {
        let mut b = EventBus::new();
        b.emit(AppEvent::ImageOpened(PathBuf::from("a.nef")));
        b.emit(AppEvent::Interaction(10));
        b.emit(AppEvent::EditChanged);
        assert_eq!(
            b.drain(),
            [
                AppEvent::ImageOpened(PathBuf::from("a.nef")),
                AppEvent::Interaction(10),
                AppEvent::EditChanged
            ]
        );
        assert!(b.drain().is_empty());
        assert_eq!(b.last_interaction(), Some(10));
    }

    #[test]
    fn interaktionen_zusammengefasst() {
        let mut b = EventBus::new();
        for t in [1, 5, 3, 9] {
            b.emit(AppEvent::Interaction(t));
        }
        assert_eq!(b.drain(), [AppEvent::Interaction(9)]);
        assert_eq!(b.last_interaction(), Some(9));
    }

    #[test]
    fn interaktions_flag() {
        let mut b = EventBus::new();
        assert!(!b.interacting());
        b.set_interacting(true);
        assert!(b.interacting());
        assert!(b.drain().is_empty(), "das Flag ist kein Ereignis");
        b.set_interacting(false);
        assert!(!b.interacting());
    }

    #[test]
    fn ohne_leser_begrenzt() {
        let mut b = EventBus::new();
        for _ in 0..CAPACITY + 10 {
            b.emit(AppEvent::EditChanged);
        }
        b.emit(AppEvent::ImageOpened(PathBuf::from("z.jpg")));
        let v = b.drain();
        assert_eq!(v.len(), CAPACITY);
        assert_eq!(
            v.last(),
            Some(&AppEvent::ImageOpened(PathBuf::from("z.jpg")))
        );
    }
}
