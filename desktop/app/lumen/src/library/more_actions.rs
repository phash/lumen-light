//! Slot „Weitere Aktionen“ (Spec N7 „Plugin-Nahtstellen“): Auswahlleiste und
//! Kontextmenü der Kachel bzw. Zeile bekommen einen Menüpunkt für
//! Bibliotheksaktionen aus Plugins (`[[contributes.library-action]]`). Bis
//! N11 gibt es keine Einträge; dann zeichnet der Slot nichts (kein Knoten,
//! kein leeres Kontextmenü).

use egui::{Response, Ui};

use crate::strings;
use crate::ui::a11y;

/// Wo der Slot steht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Auswahlleiste (`batch-meta`).
    SelectionBar,
    /// Kontextmenü der Kachel bzw. Zeile.
    TileMenu,
}

/// Eine Bibliotheksaktion: Befehls-ID (ueber den `CommandBus`) und Titel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibraryAction {
    pub command: &'static str,
    pub title: &'static str,
}

/// Aktionen des Slots (N7: leer, Plugins tragen ab N11 ein).
pub fn entries(_place: Place) -> &'static [LibraryAction] {
    &[]
}

/// Menüeinträge; Ergebnis = gewaehlte Befehls-ID.
fn menu(ui: &mut Ui, list: &[LibraryAction]) -> Option<&'static str> {
    let mut out = None;
    for a in list {
        if ui.button(a.title).clicked() {
            out = Some(a.command);
            ui.close();
        }
    }
    out
}

/// Slot in der Auswahlleiste: Menüknopf „Weitere Aktionen“, ohne Einträge
/// nichts.
pub fn selection_bar(ui: &mut Ui) -> Option<&'static str> {
    let list = entries(Place::SelectionBar);
    if list.is_empty() {
        return None;
    }
    let r = ui.menu_button(strings::MORE_ACTIONS, |ui| menu(ui, list));
    a11y::set_group(ui.ctx(), r.response.id, strings::MORE_ACTIONS);
    r.inner.flatten()
}

/// Slot im Kontextmenü der Kachel bzw. Zeile (Rechtsklick auf `r`); ohne
/// Einträge kein Kontextmenü.
pub fn tile_menu(r: &Response) -> Option<&'static str> {
    let list = entries(Place::TileMenu);
    if list.is_empty() {
        return None;
    }
    let mut out = None;
    r.context_menu(|ui| {
        ui.label(strings::MORE_ACTIONS);
        out = menu(ui, list);
    });
    out
}
