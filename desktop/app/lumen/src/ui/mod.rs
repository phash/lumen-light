//! Zeichnen der Oberflaeche. `ui()` zeichnet nur, Arbeit stoesst es nicht an
//! (Spec „Nichts hängt an `ui()`“): Klicks kommen als Befehls-ID zurueck und
//! laufen ueber den Befehlsbus (Task 12), auch die Menueleiste entsteht aus
//! ihm (`MenuModel`).

pub mod a11y;
pub mod compare;
pub mod ids;
pub mod viewport;

use egui::{Align, Button, Layout, RichText, Sense, Shape, Stroke, Ui, vec2};
use lumen_core::editor::keys::cmd;

use crate::commands::{CommandBus, CommandEnv};
use crate::{strings, theme};

/// Die fuenf Menues der Menueleiste (Spec „Layout“).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    File,
    Edit,
    View,
    Plugins,
    Help,
}

impl Menu {
    pub const ALL: [Menu; 5] = [
        Menu::File,
        Menu::Edit,
        Menu::View,
        Menu::Plugins,
        Menu::Help,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Menu::File => strings::MENU_FILE,
            Menu::Edit => strings::MENU_EDIT,
            Menu::View => strings::MENU_VIEW,
            Menu::Plugins => strings::MENU_PLUGINS,
            Menu::Help => strings::MENU_HELP,
        }
    }

    pub fn test_id(self) -> &'static str {
        match self {
            Menu::File => ids::MENU_FILE,
            Menu::Edit => ids::MENU_EDIT,
            Menu::View => ids::MENU_VIEW,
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
}

/// Vor diesen Eintraegen steht eine Trennlinie (nur Optik).
const SEPARATOR_BEFORE: [&str; 2] = [cmd::FILE_QUIT, cmd::EDIT_RESET_ALL];

/// Menueleiste aus dem Befehlsbus (Spec „Plugin-Nahtstellen“): Eintraege,
/// Titel und Reihenfolge aus `CommandBus::menu`, Kuerzel aus
/// `CommandBus::shortcut_label`, Freischaltung aus `CommandBus::is_enabled`
/// plus Verlauf. Es gibt keine zweite Liste der Menueeintraege.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuModel {
    menus: [Vec<MenuEntry>; 5],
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
                    }
                })
                .collect()
        });
        MenuModel { menus }
    }

    /// Eintraege eines Menues in Reihenfolge.
    pub fn entries(&self, menu: Menu) -> &[MenuEntry] {
        let i = Menu::ALL.iter().position(|m| *m == menu).unwrap_or(0);
        &self.menus[i]
    }
}

/// Ein Menueeintrag mit Kuerzel; liefert die Befehls-ID beim Klick.
fn entry(ui: &mut Ui, e: &MenuEntry) -> Option<&'static str> {
    let mut b = Button::new(e.title);
    if let Some(k) = &e.shortcut {
        b = b.shortcut_text(k.as_str());
    }
    let clicked = ui.add_enabled(e.enabled, b).clicked();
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
    for e in eintraege {
        if e.separator_before {
            ui.separator();
        }
        out = out.or(entry(ui, e));
    }
    out
}

/// Menueleiste mit allen fuenf Menues; liefert die Befehls-ID des geklickten
/// Eintrags.
pub fn menu_bar(ui: &mut Ui, model: &MenuModel) -> Option<&'static str> {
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

/// Leerzustand (Spec „Layout“): gestrichelte Flaeche, Ablege-Hinweis (nur mit
/// Drag & Drop), Knopf „Datei öffnen …“ und der Kommandozeilen-Hinweis.
/// Liefert `true`, wenn der Knopf geklickt wurde.
pub fn empty_state(ui: &mut Ui, drop_hint: bool) -> bool {
    let rect = ui.available_rect_before_wrap().shrink(32.0);
    let flaeche = egui::Rect::from_center_size(
        rect.center(),
        vec2(rect.width().min(560.0), rect.height().min(280.0)),
    );
    let ecken = [
        flaeche.left_top(),
        flaeche.right_top(),
        flaeche.right_bottom(),
        flaeche.left_bottom(),
        flaeche.left_top(),
    ];
    ui.painter().extend(Shape::dashed_line(
        &ecken,
        Stroke::new(1.0, theme::STONE_700),
        8.0,
        6.0,
    ));
    let mut geklickt = false;
    let mut kind = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(flaeche)
            .layout(Layout::top_down(Align::Center)),
    );
    kind.add_space((flaeche.height() - 110.0).max(0.0) / 2.0);
    if drop_hint {
        kind.label(RichText::new(strings::EMPTY_DROP_HINT).color(theme::STONE_400));
        kind.add_space(8.0);
    }
    let knopf = kind.button(strings::EMPTY_OPEN_FILE);
    a11y::set_test_id(kind.ctx(), knopf.id, ids::EDITOR_OPEN_FILE);
    geklickt |= knopf.clicked();
    kind.add_space(8.0);
    kind.label(
        RichText::new(strings::EMPTY_CLI_HINT)
            .small()
            .color(theme::STONE_500),
    );
    ui.allocate_rect(rect, Sense::hover());
    geklickt
}

/// Ein Werkzeugknopf (Befehl, Texte, Test-ID, Zustand).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolButton {
    pub command: &'static str,
    pub label: &'static str,
    pub tooltip: &'static str,
    pub test_id: &'static str,
    pub enabled: bool,
    /// Umschalter ist an (Vergleich, Pipette).
    pub selected: bool,
}

/// Knopfreihe; liefert den Befehl des geklickten Knopfes. Vorlaeufig bis
/// zur Werkzeugleiste (Task 16b, `ui/toolbar.rs`).
pub fn tool_row(ui: &mut Ui, knoepfe: &[ToolButton]) -> Option<&'static str> {
    ui.horizontal(|ui| {
        let mut out = None;
        for k in knoepfe {
            let r = ui
                .add_enabled(k.enabled, Button::new(k.label).selected(k.selected))
                .on_hover_text(k.tooltip);
            a11y::set_test_id(ui.ctx(), r.id, k.test_id);
            if r.clicked() {
                out = Some(k.command);
            }
        }
        out
    })
    .inner
}
