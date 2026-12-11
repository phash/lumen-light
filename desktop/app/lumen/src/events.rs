//! Interne Ereignisse fuer den spaeteren EventBus (Spec „Plugin-Nahtstellen“,
//! „Ereignisse“): `image-opened` nach `Editable`, `edit-changed` je
//! History-Commit (250 ms gebuendelt), `interaction` mit dem Zeitstempel der
//! letzten interaktiven Aenderung. Der GPU-Scheduler aus N6 liest daraus.
//!
//! In N3 liest noch niemand mit; damit der Kanal ohne Leser nicht waechst,
//! haelt er hoechstens `CAPACITY` Ereignisse (aelteste fallen weg) und fasst
//! direkt aufeinanderfolgende `Interaction`-Ereignisse zusammen.
//!
//! N6 (A38, Spec „Plugin-Nahtstellen“): Bild-Ereignisse tragen
//! `OpenedImage { id, path }` (lose Dateien `id = None`); dazu
//! `SelectionChanged` (100 ms entprellt, `selection_changed` + `tick`) und
//! `ImportDone` (nur aus `CatalogEvent::JobDone` mit Art Import/Kamera-Import
//! und `import_id`).

use std::collections::VecDeque;
use std::path::PathBuf;

use lumen_catalog::ImageId;

use crate::clock::Millis;

/// Entprellzeit von `SelectionChanged`.
pub const SELECTION_DEBOUNCE_MS: Millis = 100;

/// Bild eines Ereignisses (nicht `ImageRef`: kollidiert mit
/// `lumen_sidecar::ImageRef`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedImage {
    /// Katalog-ID; `None` bei losen Dateien.
    pub id: Option<ImageId>,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppEvent {
    ImageOpened(OpenedImage),
    /// Je History-Commit (250 ms gebuendelt).
    EditChanged(OpenedImage),
    SelectionChanged {
        count: usize,
        ids: Vec<ImageId>,
    },
    ImportDone {
        count: u64,
    },
    Interaction(Millis),
}

/// Hoechstzahl gepufferter Ereignisse.
pub const CAPACITY: usize = 256;

#[derive(Debug, Default)]
pub struct EventBus {
    queue: VecDeque<AppEvent>,
    last_interaction: Option<Millis>,
    interacting: bool,
    /// Entprellte Auswahl: Stand und Faelligkeit.
    selection: Option<(AppEvent, Millis)>,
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

    /// Auswahl geaendert: `SelectionChanged` geht erst
    /// `SELECTION_DEBOUNCE_MS` nach der letzten Aenderung raus (`tick`).
    pub fn selection_changed(&mut self, count: usize, ids: Vec<ImageId>, now: Millis) {
        self.selection = Some((
            AppEvent::SelectionChanged { count, ids },
            now.saturating_add(SELECTION_DEBOUNCE_MS),
        ));
    }

    /// Faellige entprellte Ereignisse einreihen (aus `logic()`).
    pub fn tick(&mut self, now: Millis) {
        if let Some((_, due)) = &self.selection
            && now >= *due
            && let Some((e, _)) = self.selection.take()
        {
            self.emit(e);
        }
    }

    /// Naechste Frist eines entprellten Ereignisses.
    pub fn next_deadline(&self) -> Option<Millis> {
        self.selection.as_ref().map(|(_, due)| *due)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bild(p: &str) -> OpenedImage {
        OpenedImage {
            id: None,
            path: PathBuf::from(p),
        }
    }

    #[test]
    fn auswahl_entprellt_100ms() {
        let mut b = EventBus::new();
        b.selection_changed(1, vec![ImageId(1)], 1_000);
        b.tick(1_050);
        b.selection_changed(2, vec![ImageId(1), ImageId(2)], 1_050);
        assert_eq!(b.next_deadline(), Some(1_150));
        b.tick(1_149);
        assert!(b.drain().is_empty(), "vor Ablauf gesendet");
        b.tick(1_150);
        assert_eq!(
            b.drain(),
            [AppEvent::SelectionChanged {
                count: 2,
                ids: vec![ImageId(1), ImageId(2)]
            }]
        );
        b.tick(5_000);
        assert!(b.drain().is_empty());
        assert_eq!(b.next_deadline(), None);
    }

    #[test]
    fn reihenfolge_und_leeren() {
        let mut b = EventBus::new();
        b.emit(AppEvent::ImageOpened(bild("a.nef")));
        b.emit(AppEvent::Interaction(10));
        b.emit(AppEvent::EditChanged(bild("a.nef")));
        assert_eq!(
            b.drain(),
            [
                AppEvent::ImageOpened(bild("a.nef")),
                AppEvent::Interaction(10),
                AppEvent::EditChanged(bild("a.nef"))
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
            b.emit(AppEvent::EditChanged(bild("y.jpg")));
        }
        b.emit(AppEvent::ImageOpened(bild("z.jpg")));
        let v = b.drain();
        assert_eq!(v.len(), CAPACITY);
        assert_eq!(v.last(), Some(&AppEvent::ImageOpened(bild("z.jpg"))));
    }
}
