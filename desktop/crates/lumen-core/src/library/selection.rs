//! Auswahl der Bibliothek (Spec N6 „Auswahl und Stapelleiste“, O3 = b).
//!
//! Web-Paritaet: Menge von Bild-IDs, Umschalten per Checkbox/Leertaste,
//! nach jeder Neuabfrage auf die sichtbaren IDs beschnitten
//! (`pages/Library.tsx:131-135`). Erweiterungen (Manuel 2026-12-05): Strg+A
//! (`select_all`), Umschalt+Klick/Pfeil (`range` vom Anker), Esc (`clear`).
//! Der Anker ist die zuletzt aktiv gesetzte Kachel; ihn setzt die App
//! (`set_anchor`), Bereichs- und Alles-Auswahl lassen ihn unberuehrt.

use std::collections::BTreeSet;

/// Ausgewaehlte Bild-IDs plus Bereichsanker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    ids: BTreeSet<i64>,
    anchor: Option<i64>,
}

impl Selection {
    /// Schaltet die Auswahl eines Bildes um (Checkbox, Leertaste, Strg+Klick).
    pub fn toggle(&mut self, id: i64) {
        if !self.ids.remove(&id) {
            self.ids.insert(id);
        }
    }

    /// Setzt den Bereichsanker (zuletzt aktiv gesetzte Kachel).
    pub fn set_anchor(&mut self, id: i64) {
        self.anchor = Some(id);
    }

    pub fn anchor(&self) -> Option<i64> {
        self.anchor
    }

    /// Bereich Anker…`to` in `order`-Reihenfolge (beide Richtungen),
    /// ersetzt die Auswahl. Ohne Anker in `order` nur `to`.
    pub fn range(&mut self, order: &[i64], to: i64) {
        let von = self.anchor.and_then(|a| order.iter().position(|&x| x == a));
        let bis = order.iter().position(|&x| x == to);
        self.ids = match (von, bis) {
            (Some(a), Some(b)) => order[a.min(b)..=a.max(b)].iter().copied().collect(),
            _ => BTreeSet::from([to]),
        };
    }

    /// Alle sichtbaren Bilder der aktuellen Abfrage (inkl. Sticky-IDs).
    pub fn select_all(&mut self, order: &[i64]) {
        self.ids = order.iter().copied().collect();
    }

    /// Hebt die Auswahl auf; der Anker (aktive Kachel) bleibt.
    pub fn clear(&mut self) {
        self.ids.clear();
    }

    /// Beschneidet auf die sichtbaren IDs; der Anker bleibt nur, wenn er
    /// sichtbar ist.
    pub fn prune(&mut self, visible: &[i64]) {
        let sichtbar: BTreeSet<i64> = visible.iter().copied().collect();
        self.ids.retain(|id| sichtbar.contains(id));
        if self.anchor.is_some_and(|a| !sichtbar.contains(&a)) {
            self.anchor = None;
        }
    }

    pub fn contains(&self, id: i64) -> bool {
        self.ids.contains(&id)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// IDs aufsteigend.
    pub fn ids(&self) -> Vec<i64> {
        self.ids.iter().copied().collect()
    }
}

/// Ansage nach Bereichs- und Alles-Auswahl: „1 Bild ausgewählt“ /
/// „n Bilder ausgewählt“.
pub fn selection_announce(n: usize) -> String {
    if n == 1 {
        "1 Bild ausgewählt".to_owned()
    } else {
        format!("{n} Bilder ausgewählt")
    }
}
