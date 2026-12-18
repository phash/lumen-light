//! Lupe (N7): reine Zustandslogik, Port von `frontend/src/library/Loupe.tsx`
//! (Blaettern ohne Umlauf, verlorenes Bild, Auto-Weiter, Zoom-Anker, Ansagen).
//!
//! Die Liste `ids` ist immer das aktuelle (gefilterte, sortierte) Ergebnis der
//! Bibliothek. Aendert sie sich, ruft die App zuerst `on_list_changed`.

use crate::library::meta::{ImageMetaPatch, announce_patch};
use crate::library::zoom::ZoomAnchor;

/// Ansagetexte (aria-live bzw. `editor-announce`), byte-genau wie das Web.
pub mod text {
    /// Vor dem Nachbarn, wenn das gezeigte Bild aus der Liste faellt.
    pub const LOST_PREFIX: &str = "Bild nicht mehr in der Liste – jetzt: ";
    /// Zwischen Aenderungs-Ansage und Ziel bei Auto-Weiter.
    pub const NEXT_INFIX: &str = " – weiter: ";
    /// Zoom 1:1 eingeschaltet.
    pub const ZOOM_ON: &str = "Zoom 1:1";
    /// Zoom verlassen.
    pub const ZOOM_OFF: &str = "Eingepasst";
}

/// Richtung des letzten Blaetterns (Vorab-Laden der Nachbarn).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavDir {
    Forward,
    Backward,
}

/// Ergebnis von `LoupeState::on_list_changed`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListChange {
    /// Das Bild ist noch in der Liste (Index ggf. nachgezogen), keine Ansage.
    Kept,
    /// Das Bild fiel heraus; die Lupe zeigt den Nachbarn an derselben Stelle.
    Moved { announce: String },
    /// Liste leer: die App schliesst die Lupe.
    Empty,
}

/// Zustand der offenen Lupe.
#[derive(Clone, Debug, PartialEq)]
pub struct LoupeState {
    pub current: i64,
    pub index: usize,
    /// `None` = eingepasst, sonst 1:1 mit diesem Anker.
    pub zoom: Option<ZoomAnchor>,
    /// Per Taste geoeffnet (Fokus-Ruecksprung auf die Zeile statt den Knopf).
    pub opened_from_key: bool,
    pub direction: NavDir,
    /// Letzte bekannte Position, falls das Bild aus der Liste faellt.
    last_index: usize,
}

/// „<Datei>, Bild i von n“.
fn where_text(name: &str, index: usize, count: usize) -> String {
    format!("{name}, Bild {} von {count}", index + 1)
}

impl LoupeState {
    /// Oeffnet auf `start`; `None`, wenn `start` nicht im Ergebnis ist.
    pub fn open(ids: &[i64], start: i64, from_key: bool) -> Option<LoupeState> {
        let index = ids.iter().position(|&i| i == start)?;
        Some(LoupeState {
            current: start,
            index,
            zoom: None,
            opened_from_key: from_key,
            direction: NavDir::Forward,
            last_index: index,
        })
    }

    /// Index des aktuellen Bildes in `ids` nachziehen, falls es sich verschoben hat.
    fn sync(&mut self, ids: &[i64]) {
        if ids.get(self.index) != Some(&self.current)
            && let Some(i) = ids.iter().position(|&i| i == self.current)
        {
            self.index = i;
            self.last_index = i;
        }
    }

    /// Blaettert zu `to` (`goTo`). Ausserhalb der Liste oder gleicher Index:
    /// nichts, `None`. Sonst Zoom zurueck, Richtung gemerkt und die Ansage
    /// „<Datei>, Bild i von n“, mit `prefix` als „<prefix> – weiter: …“.
    pub fn go_to(
        &mut self,
        ids: &[i64],
        to: usize,
        prefix: Option<&str>,
        names: &dyn Fn(i64) -> String,
    ) -> Option<String> {
        self.sync(ids);
        let &dest = ids.get(to)?;
        if to == self.index {
            return None;
        }
        self.direction = if to > self.index {
            NavDir::Forward
        } else {
            NavDir::Backward
        };
        self.current = dest;
        self.index = to;
        self.last_index = to;
        self.zoom = None;
        let place = where_text(&names(dest), to, ids.len());
        Some(match prefix {
            Some(p) => format!("{p}{}{place}", text::NEXT_INFIX),
            None => place,
        })
    }

    /// Neues Ergebnis der Bibliothek. Faellt das Bild heraus, bleibt die Lupe
    /// an derselben Stelle (geklemmt auf das Listenende), Zoom zurueck.
    pub fn on_list_changed(&mut self, ids: &[i64], names: &dyn Fn(i64) -> String) -> ListChange {
        if let Some(i) = ids.iter().position(|&i| i == self.current) {
            self.index = i;
            self.last_index = i;
            return ListChange::Kept;
        }
        let Some(last) = ids.len().checked_sub(1) else {
            return ListChange::Empty;
        };
        let index = self.last_index.min(last);
        let Some(&id) = ids.get(index) else {
            return ListChange::Empty;
        };
        self.current = id;
        self.index = index;
        self.last_index = index;
        self.zoom = None;
        ListChange::Moved {
            announce: format!(
                "{}{}",
                text::LOST_PREFIX,
                where_text(&names(id), index, ids.len())
            ),
        }
    }

    /// Nach Bewertung/Label/Markierung (`change`): mit Auto-Weiter und
    /// Nachfolger eine gemeinsame Ansage „<Aenderung> – weiter: …“. Sonst
    /// `None`; die Aenderung selbst sagt dann der Aufrufer an.
    pub fn after_meta(
        &mut self,
        ids: &[i64],
        patch: &ImageMetaPatch,
        auto_advance: bool,
        names: &dyn Fn(i64) -> String,
    ) -> Option<String> {
        if !auto_advance {
            return None;
        }
        self.sync(ids);
        let next = self.index + 1;
        if next >= ids.len() {
            return None;
        }
        let prefix = announce_patch(patch, 1);
        self.go_to(ids, next, Some(&prefix), names)
    }

    /// Zoom an/aus (`setZoomed`): nur ein Wechsel zwischen eingepasst und 1:1
    /// aendert den Zustand und liefert die Ansage; bei gleichem Modus bleibt
    /// auch der Anker (wie das Web).
    pub fn set_zoom(&mut self, z: Option<ZoomAnchor>) -> Option<&'static str> {
        if z.is_none() == self.zoom.is_none() {
            return None;
        }
        self.zoom = z;
        Some(if z.is_some() {
            text::ZOOM_ON
        } else {
            text::ZOOM_OFF
        })
    }

    /// Positionsanzeige „i / n“ (`loupe-position`).
    pub fn position_text(&self, n: usize) -> String {
        format!("{} / {n}", self.index + 1)
    }
}
