//! Kopf, Leer-, Lade- und Fehlerzustaende der Bibliothek (Spec N6
//! „Bibliothek: Aufbau“, „Leer-, Lade- und Fehlerzustände“): Ueberschrift mit
//! Zaehler und `library-shortcuts-open`, `library-empty`,
//! `library-filter-empty`, `library-source-empty`, Ladefehler mit
//! `library-retry`, `import-hidden-notice`. Nur Zeichnen; Knoepfe liefern
//! eine `StateAction`, die App fuehrt sie aus.

use egui::accesskit::Role;
use egui::{RichText, Ui, WidgetInfo};

use super::pages;
use super::tile_widgets::{self, Spec};
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Was ein Knopf der Zustaende bzw. des Kopfs ausloest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateAction {
    /// „Ordner hinzufügen …“ (`library-empty-add-folder`).
    AddFolder,
    /// „Von Karte importieren …“ (`library-empty-card`).
    CardImport,
    /// „Filter zurücksetzen“ (`library-filter-empty-reset`).
    ResetFilter,
    /// „Erneut versuchen“ (`library-retry`).
    Retry,
    /// „Tastenkürzel“ (`library-shortcuts-open`).
    Shortcuts,
    /// Quellenleiste ein-/ausblenden (`library-sources-toggle`).
    ToggleSources,
}

/// Zahl mit Leerzeichen als Tausendertrenner wie die Spec-Skizzen
/// („10 412“, „1 000“).
pub fn format_count_de(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Zaehler neben der Ueberschrift: „10 412 Bilder“ bzw. „1 Bild“, bei aktivem
/// Filter „37 von 10 412“.
pub fn count_text(filtered: usize, total: usize, filter_active: bool) -> String {
    if filter_active {
        format!(
            "{}{}{}",
            format_count_de(filtered as u64),
            strings::COUNT_OF,
            format_count_de(total as u64)
        )
    } else if total == 1 {
        strings::COUNT_ONE.to_owned()
    } else {
        format!("{}{}", format_count_de(total as u64), strings::COUNT_SUFFIX)
    }
}

/// „1 importiertes Bild ist …“ / „n importierte Bilder sind …“.
pub fn hidden_notice_text(n: usize) -> String {
    if n == 1 {
        strings::HIDDEN_NOTICE_ONE.to_owned()
    } else {
        format!(
            "{}{}",
            format_count_de(n as u64),
            strings::HIDDEN_NOTICE_SUFFIX
        )
    }
}

/// Knopf mit Text (egui-Button, immer Tab-Halt) und Test-ID.
fn knopf(ui: &mut Ui, text: &str, test_id: &str, enabled: bool) -> bool {
    let k = ui.add_enabled(enabled, egui::Button::new(text));
    a11y::set_test_id(ui.ctx(), k.id, test_id);
    k.clicked()
}

/// Text mit Test-ID (Name = Text), optional als Status.
fn text(ui: &mut Ui, t: &str, test_id: &str, status: bool) {
    let r = ui.label(RichText::new(t).color(theme::STONE_400));
    a11y::set_test_id(ui.ctx(), r.id, test_id);
    if status {
        ui.ctx()
            .accesskit_node_builder(r.id, |n| n.set_role(Role::Status));
    }
}

/// Kopfzeile: Quellen-Umschalter, Ueberschrift, Zaehler (nur geladen) und
/// „Tastenkürzel“.
pub fn head(ui: &mut Ui, count: Option<String>, sources_open: bool) -> Option<StateAction> {
    let mut out = None;
    ui.horizontal(|ui| {
        let r = tile_widgets::text_button(
            ui,
            22.0,
            strings::SOURCES_TITLE,
            &Spec {
                test_id: ids::LIBRARY_SOURCES_TOGGLE,
                label: strings::SOURCES_TOGGLE,
                tooltip: Some(strings::SOURCES_TOGGLE),
                pressed: None,
                expanded: Some(sources_open),
                focusable: true,
            },
        );
        if r.clicked() {
            out = Some(StateAction::ToggleSources);
        }
        ui.add_space(8.0);
        pages::heading(ui);
        if let Some(c) = count {
            ui.label(RichText::new(c).color(theme::STONE_400));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let text = [strings::SHORTCUTS_KEY, strings::SHORTCUTS_OPEN].join("  ");
            let k = ui.button(RichText::new(text).small().color(theme::STONE_400));
            k.widget_info(|| WidgetInfo::labeled(Role::Button, true, strings::SHORTCUTS_OPEN));
            a11y::set_test_id(ui.ctx(), k.id, ids::LIBRARY_SHORTCUTS_OPEN);
            if k.clicked() {
                out = Some(StateAction::Shortcuts);
            }
        });
    });
    out
}

/// Was der Bereich unter den Leisten zeigt, wenn die Abfrage keine Bilder
/// liefert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyKind {
    /// Katalog leer (`library-empty`).
    Catalog,
    /// Filter aktiv, 0 Treffer (`library-filter-empty`).
    Filter,
    /// Quelle leer ohne Filter (`library-source-empty`).
    Source,
}

/// Welcher Leerzustand gilt (`None` = Bilder da oder noch nicht geladen
/// bzw. Ladefehler).
pub fn empty_kind(
    loaded: bool,
    load_failed: bool,
    n_ids: usize,
    filter_active: bool,
    source_all: bool,
    catalog_total: u64,
) -> Option<EmptyKind> {
    if !loaded || load_failed || n_ids > 0 {
        return None;
    }
    Some(if filter_active {
        EmptyKind::Filter
    } else if source_all && catalog_total == 0 {
        EmptyKind::Catalog
    } else {
        EmptyKind::Source
    })
}

/// Zeichnet einen Leerzustand.
pub fn empty(ui: &mut Ui, kind: EmptyKind, has_card: bool) -> Option<StateAction> {
    let mut out = None;
    ui.add_space(16.0);
    match kind {
        EmptyKind::Catalog => {
            let r = ui.vertical(|ui| {
                ui.label(RichText::new(strings::LIBRARY_EMPTY).color(theme::STONE_400));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if knopf(
                        ui,
                        strings::IMPORT_FOLDER_OPEN,
                        ids::LIBRARY_EMPTY_ADD_FOLDER,
                        true,
                    ) {
                        out = Some(StateAction::AddFolder);
                    }
                    if has_card
                        && knopf(ui, strings::CARD_IMPORT_OPEN, ids::LIBRARY_EMPTY_CARD, true)
                    {
                        out = Some(StateAction::CardImport);
                    }
                });
            });
            container(
                ui,
                r.response.id,
                strings::LIBRARY_EMPTY,
                ids::LIBRARY_EMPTY,
            );
        }
        EmptyKind::Filter => {
            let r = ui.vertical(|ui| {
                ui.label(RichText::new(strings::LIBRARY_FILTER_EMPTY).color(theme::STONE_400));
                ui.add_space(8.0);
                if knopf(
                    ui,
                    strings::FILTER_RESET,
                    ids::LIBRARY_FILTER_EMPTY_RESET,
                    true,
                ) {
                    out = Some(StateAction::ResetFilter);
                }
            });
            container(
                ui,
                r.response.id,
                strings::LIBRARY_FILTER_EMPTY,
                ids::LIBRARY_FILTER_EMPTY,
            );
        }
        EmptyKind::Source => text(
            ui,
            strings::LIBRARY_SOURCE_EMPTY,
            ids::LIBRARY_SOURCE_EMPTY,
            false,
        ),
    }
    out
}

/// Behaelter-Knoten mit Name und Test-ID.
fn container(ui: &Ui, id: egui::Id, name: &'static str, test_id: &str) {
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_role(Role::Group);
        n.set_label(name);
    });
    a11y::set_test_id(ui.ctx(), id, test_id);
}

/// Fehlerzeile `library-error` (Rolle Alert), bei Ladefehler mit
/// „Erneut versuchen“.
pub fn error(ui: &mut Ui, msg: &str, retry: bool) -> Option<StateAction> {
    let mut out = None;
    ui.horizontal(|ui| {
        pages::error_alert(ui, msg);
        if retry && knopf(ui, strings::LIBRARY_RETRY, ids::LIBRARY_RETRY, true) {
            out = Some(StateAction::Retry);
        }
    });
    out
}

/// Banner `watch-limit` (Rolle Status): nicht alle Ordner ueberwacht.
pub fn watch_limit(ui: &mut Ui) {
    egui::Frame::NONE
        .fill(theme::STONE_900)
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            text(ui, strings::WATCH_LIMIT, ids::WATCH_LIMIT, true);
        });
}

/// Hinweis `import-hidden-notice` (Rolle Status).
pub fn hidden_notice(ui: &mut Ui, n: usize) {
    text(ui, &hidden_notice_text(n), ids::IMPORT_HIDDEN_NOTICE, true);
}
