//! Menueleiste (Spec „Layout“, „Plugin-Nahtstellen“): sieben Menues (N6:
//! „Bibliothek“, N7: „Presets“), die
//! Eintraege kommen aus dem Befehlsbus (`MenuModel`), Klicks liefern die
//! Befehls-ID, die die App ueber `CommandBus::dispatch` ausloest.

use egui::{Button, Ui};
use lumen_core::editor::keys::cmd;

use super::{a11y, ids};
use crate::commands::{CommandBus, CommandEnv};
use crate::strings;

/// Die Menues der Menueleiste (Spec „Layout“, N6 „Bibliothek“).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    File,
    Edit,
    View,
    /// N6: Menue „Bibliothek“ (Spec „Bibliothek: Aufbau“).
    Library,
    /// N7 Task 12: Menue „Presets“ („Presets verwalten …“, Task 13 „Profil
    /// importieren …“, „Als YAML exportieren …“).
    Presets,
    Plugins,
    Help,
}

impl Menu {
    pub const ALL: [Menu; 7] = [
        Menu::File,
        Menu::Edit,
        Menu::View,
        Menu::Library,
        Menu::Presets,
        Menu::Plugins,
        Menu::Help,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Menu::File => strings::MENU_FILE,
            Menu::Edit => strings::MENU_EDIT,
            Menu::View => strings::MENU_VIEW,
            Menu::Library => strings::MENU_LIBRARY,
            Menu::Presets => strings::MENU_PRESETS,
            Menu::Plugins => strings::MENU_PLUGINS,
            Menu::Help => strings::MENU_HELP,
        }
    }

    pub fn test_id(self) -> &'static str {
        match self {
            Menu::File => ids::MENU_FILE,
            Menu::Edit => ids::MENU_EDIT,
            Menu::View => ids::MENU_VIEW,
            Menu::Library => ids::MENU_LIBRARY,
            Menu::Presets => ids::MENU_PRESETS,
            Menu::Plugins => ids::MENU_PLUGINS,
            Menu::Help => ids::MENU_HELP,
        }
    }
}

/// Was nur der Verlauf weiss: ob Rueckgaengig/Wiederherstellen gerade etwas
/// tun. Kommt zur Freischaltung des Befehlsbusses hinzu, ersetzt sie nie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryAvail {
    pub can_undo: bool,
    pub can_redo: bool,
}

/// Ein Menueeintrag, wie er gezeichnet wird.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub id: &'static str,
    pub title: &'static str,
    pub shortcut: Option<String>,
    pub enabled: bool,
    pub separator_before: bool,
    /// Haekchen-Eintrag (`Some(an)`), sonst `None` (N6 Task 19).
    pub checked: Option<bool>,
    /// Test-ID des Eintrags (nur Haekchen-Eintraege, `settings-xmp-write`).
    pub test_id: Option<&'static str>,
    /// Radio-Eintrag (`Some(gewaehlt)`), sonst `None` (N7 Task 7c).
    pub radio: Option<bool>,
    /// Titel des Untermenues, in dem der Eintrag steht (`None` = direkt im
    /// Menue); aufeinanderfolgende Eintraege mit gleichem Titel bilden ein
    /// Untermenue.
    pub submenu: Option<&'static str>,
    /// Ausfuehrlicher Titel als Tooltip und Barrierefreiheits-Beschreibung
    /// (N7 Task 14: „„<Preset>“ auf N Bilder rückgängig machen“).
    pub hover: Option<String>,
}

/// Eintraege in einem Untermenue (Befehl, Titel des Untermenues).
const SUBMENU: [(&str, &str); 3] = [
    (cmd::LOUPE_SHARPNESS_SET_OFF, strings::SHARPNESS_MENU),
    (cmd::LOUPE_SHARPNESS_SET_EDGES, strings::SHARPNESS_MENU),
    (cmd::LOUPE_SHARPNESS_SET_HEATMAP, strings::SHARPNESS_MENU),
];

/// Vor diesen Eintraegen steht eine Trennlinie (nur Optik).
const SEPARATOR_BEFORE: [&str; 5] = [
    cmd::FILE_QUIT,
    cmd::EDIT_RESET_ALL,
    cmd::GEOMETRY_CROP_TOGGLE,
    cmd::LIBRARY_TOGGLE_XMP_WRITE,
    // N7 Task 13: YAML-Import/-Export unter „Presets verwalten …“.
    cmd::PRESETS_IMPORT_YAML,
];

/// Menueleiste aus dem Befehlsbus (Spec „Plugin-Nahtstellen“): Eintraege,
/// Titel und Reihenfolge aus `CommandBus::menu`, Kuerzel aus
/// `CommandBus::shortcut_label`, Freischaltung aus `CommandBus::is_enabled`
/// plus Verlauf. Es gibt keine zweite Liste der Menueeintraege.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuModel {
    menus: [Vec<MenuEntry>; 7],
}

impl MenuModel {
    pub fn new(bus: &CommandBus, env: &CommandEnv, history: HistoryAvail) -> Self {
        let menus = Menu::ALL.map(|m| {
            bus.menu(m.label())
                .into_iter()
                .map(|c| {
                    let verlauf = match c.id {
                        cmd::EDIT_UNDO => history.can_undo,
                        cmd::EDIT_REDO => history.can_redo,
                        _ => true,
                    };
                    MenuEntry {
                        id: c.id,
                        title: c.title,
                        shortcut: bus.shortcut_label(c.id),
                        enabled: verlauf && bus.is_enabled(c.id, env),
                        separator_before: SEPARATOR_BEFORE.contains(&c.id),
                        checked: None,
                        test_id: None,
                        radio: None,
                        submenu: SUBMENU.iter().find(|(id, _)| *id == c.id).map(|(_, t)| *t),
                        hover: None,
                    }
                })
                .collect()
        });
        MenuModel { menus }
    }

    /// Macht den Eintrag `id` zum Haekchen-Eintrag mit Zustand `on` und
    /// Test-ID `test_id` (der Zustand kommt aus den Einstellungen, nicht aus
    /// dem Befehlsbus).
    pub fn with_checked(mut self, id: &str, on: bool, test_id: &'static str) -> Self {
        for e in self.menus.iter_mut().flatten().filter(|e| e.id == id) {
            e.checked = Some(on);
            e.test_id = Some(test_id);
        }
        self
    }

    /// Haekchen-Eintrag ohne eigene Test-ID (Umschalter, dessen Test-ID
    /// schon ein anderes Bedienelement traegt, z. B. Auto-Weiter).
    pub fn with_toggle(mut self, id: &str, on: bool) -> Self {
        for e in self.menus.iter_mut().flatten().filter(|e| e.id == id) {
            e.checked = Some(on);
        }
        self
    }

    /// Macht den Eintrag `id` zum Radio-Eintrag, `on` = gewaehlt (Zustand
    /// der App, nicht des Befehlsbusses).
    pub fn with_radio(mut self, id: &str, on: bool) -> Self {
        for e in self.menus.iter_mut().flatten().filter(|e| e.id == id) {
            e.radio = Some(on);
        }
        self
    }

    /// Ausfuehrlicher Titel des Eintrags `id` (Tooltip, Beschreibung).
    pub fn with_hover(mut self, id: &str, text: Option<String>) -> Self {
        for e in self.menus.iter_mut().flatten().filter(|e| e.id == id) {
            e.hover.clone_from(&text);
        }
        self
    }

    /// Eintraege eines Menues in Reihenfolge.
    pub fn entries(&self, menu: Menu) -> &[MenuEntry] {
        let i = Menu::ALL.iter().position(|m| *m == menu).unwrap_or(0);
        &self.menus[i]
    }
}

/// Ein Menueeintrag mit Kuerzel; liefert die Befehls-ID beim Klick.
fn entry(ui: &mut Ui, e: &MenuEntry) -> Option<&'static str> {
    if let Some(on) = e.radio {
        let r = ui.add_enabled(e.enabled, egui::RadioButton::new(on, e.title));
        if r.clicked() {
            ui.close();
            return Some(e.id);
        }
        return None;
    }
    if let Some(on) = e.checked {
        // Haekchen: Klick schaltet ueber den Befehl, nicht ueber `on`.
        let mut v = on;
        let r = ui.add_enabled(e.enabled, egui::Checkbox::new(&mut v, e.title));
        if let Some(t) = e.test_id {
            a11y::set_test_id(ui.ctx(), r.id, t);
        }
        if r.clicked() {
            ui.close();
            return Some(e.id);
        }
        return None;
    }
    let mut b = Button::new(e.title);
    if let Some(k) = &e.shortcut {
        b = b.shortcut_text(k.as_str());
    }
    let mut r = ui.add_enabled(e.enabled, b);
    if let Some(h) = &e.hover {
        ui.ctx()
            .accesskit_node_builder(r.id, |n| n.set_description(h.clone()));
        r = r
            .on_hover_text(h.as_str())
            .on_disabled_hover_text(h.as_str());
    }
    let clicked = r.clicked();
    if clicked {
        ui.close();
        Some(e.id)
    } else {
        None
    }
}

/// Inhalt eines Menues; liefert die Befehls-ID des geklickten Eintrags. Ein
/// leeres Menue (N3: Plugins) zeigt den deaktivierten Hinweis.
pub fn menu_items(ui: &mut Ui, menu: Menu, model: &MenuModel) -> Option<&'static str> {
    let eintraege = model.entries(menu);
    if eintraege.is_empty() {
        ui.add_enabled(false, Button::new(strings::MENU_PLUGINS_NONE));
        return None;
    }
    let mut out = None;
    let mut k = 0;
    while let Some(e) = eintraege.get(k) {
        if e.separator_before {
            ui.separator();
        }
        let Some(titel) = e.submenu else {
            out = out.or(entry(ui, e));
            k += 1;
            continue;
        };
        // Untermenue aus allen folgenden Eintraegen mit gleichem Titel.
        let n = eintraege[k..]
            .iter()
            .take_while(|x| x.submenu == Some(titel))
            .count();
        let gruppe = &eintraege[k..k + n];
        let r = ui.menu_button(titel, |ui| {
            let mut o = None;
            for x in gruppe {
                o = o.or(entry(ui, x));
            }
            o
        });
        out = out.or(r.inner.flatten());
        k += n;
    }
    out
}

/// Menueleiste mit allen Menues; liefert die Befehls-ID des geklickten
/// Eintrags.
pub fn show(ui: &mut Ui, model: &MenuModel) -> Option<&'static str> {
    egui::MenuBar::new()
        .ui(ui, |ui| {
            let mut out = None;
            for m in Menu::ALL {
                let r = ui.menu_button(m.label(), |ui| menu_items(ui, m, model));
                a11y::set_test_id(ui.ctx(), r.response.id, m.test_id());
                out = out.or(r.inner.flatten());
            }
            out
        })
        .inner
}
