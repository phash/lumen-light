//! Zeichnen der Oberflaeche. `ui()` zeichnet nur, Arbeit stoesst es nicht an
//! (Spec „Nichts hängt an `ui()`“): Klicks kommen als Befehls-ID zurueck und
//! laufen ueber den Befehlsbus (Task 12).

pub mod a11y;
pub mod ids;

use egui::{Align, Button, Layout, RichText, Sense, Shape, Stroke, Ui, vec2};
use lumen_core::editor::keys::{cmd, shortcut_table};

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

/// Was die Menueleiste zum Freischalten der Eintraege wissen muss.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuEnv {
    pub has_image: bool,
    pub editable: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// Kuerzel eines Befehls aus der Tastenbelegung (Ruling 15), z. B. „Strg+Z“.
pub fn shortcut_label(command: &str) -> Option<String> {
    shortcut_table()
        .into_iter()
        .find(|r| r.command == command)
        .map(|r| r.keys)
}

/// Ein Menueintrag mit Kuerzel; liefert die Befehls-ID beim Klick.
fn entry(ui: &mut Ui, text: &str, command: &'static str, enabled: bool) -> Option<&'static str> {
    let mut b = Button::new(text);
    if let Some(k) = shortcut_label(command) {
        b = b.shortcut_text(k);
    }
    let clicked = ui.add_enabled(enabled, b).clicked();
    if clicked {
        ui.close();
        Some(command)
    } else {
        None
    }
}

/// Inhalt eines Menues; liefert die Befehls-ID des geklickten Eintrags.
pub fn menu_items(ui: &mut Ui, menu: Menu, env: &MenuEnv) -> Option<&'static str> {
    let mut out = None;
    let mut add = |r: Option<&'static str>| out = out.or(r);
    match menu {
        Menu::File => {
            add(entry(ui, strings::MENU_FILE_OPEN, cmd::FILE_OPEN, true));
            ui.separator();
            add(entry(ui, strings::MENU_FILE_QUIT, cmd::FILE_QUIT, true));
        }
        Menu::Edit => {
            add(entry(
                ui,
                strings::MENU_EDIT_UNDO,
                cmd::EDIT_UNDO,
                env.can_undo,
            ));
            add(entry(
                ui,
                strings::MENU_EDIT_REDO,
                cmd::EDIT_REDO,
                env.can_redo,
            ));
            ui.separator();
            add(entry(
                ui,
                strings::MENU_EDIT_RESET_ALL,
                cmd::EDIT_RESET_ALL,
                env.editable,
            ));
        }
        Menu::View => {
            add(entry(
                ui,
                strings::MENU_VIEW_RESET,
                cmd::VIEW_RESET,
                env.has_image,
            ));
            add(entry(
                ui,
                strings::MENU_VIEW_COMPARE,
                cmd::VIEW_COMPARE,
                env.editable,
            ));
        }
        Menu::Plugins => {
            ui.add_enabled(false, Button::new(strings::MENU_PLUGINS_NONE));
        }
        Menu::Help => {
            add(entry(
                ui,
                strings::MENU_HELP_SHORTCUTS,
                cmd::HELP_SHORTCUTS,
                true,
            ));
            add(entry(ui, strings::MENU_HELP_ABOUT, cmd::HELP_ABOUT, true));
        }
    }
    out
}

/// Menueleiste mit allen fuenf Menues; liefert die Befehls-ID des geklickten
/// Eintrags.
pub fn menu_bar(ui: &mut Ui, env: &MenuEnv) -> Option<&'static str> {
    egui::MenuBar::new()
        .ui(ui, |ui| {
            let mut out = None;
            for m in Menu::ALL {
                let r = ui.menu_button(m.label(), |ui| menu_items(ui, m, env));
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
