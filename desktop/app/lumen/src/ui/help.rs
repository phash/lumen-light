//! Hilfe-Dialog „Tastenkürzel“ (Spec „Tastenbelegung“): die Tabelle kommt
//! aus `shortcut_table()`, also aus `BINDINGS` (Builder-Ruling 15), nie aus
//! einer zweiten Liste; dazu die reservierten Tasten und der Schalter
//! „Einzeltasten-Kürzel aktiv“ (`settings.toml: single_key_shortcuts`).
//!
//! Modal: Esc schliesst ihn ueber `builtin.escape` (die App nimmt Esc vor
//! egui aus der Eingabe), ein Klick neben die Karte oder „Schließen“ ebenso.

use egui::accesskit::Role;
use egui::{
    Frame, Grid, Id, Margin, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, WidgetInfo,
};
use lumen_core::editor::keys::{RESERVED, shortcut_table};

use super::{a11y, ids};
use crate::commands::CommandBus;
use crate::{strings, theme};

/// Ergebnis eines Frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HelpOutput {
    /// „Schließen“ oder Klick neben die Karte.
    pub close: bool,
    /// Neuer Wert des Einzeltasten-Schalters, wenn er geklickt wurde.
    pub single_keys: Option<bool>,
}

/// Karte eines Dialogs: Rahmen wie die Web-Karte (`bg-stone-900
/// border-stone-700`).
pub(crate) fn card_frame() -> Frame {
    Frame::new()
        .fill(theme::STONE_900)
        .stroke(Stroke::new(1.0, theme::STONE_700))
        .corner_radius(4)
        .inner_margin(Margin::same(16))
}

/// Inhalt eines Dialogs als eigener AccessKit-Knoten (`Role::Dialog`) mit
/// Titel als Label und Test-ID.
pub(crate) fn dialog_body<R>(
    ui: &mut Ui,
    title: &'static str,
    test_id: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), add);
    r.response
        .widget_info(|| WidgetInfo::labeled(Role::Dialog, true, title));
    a11y::set_test_id(ui.ctx(), r.response.id, test_id);
    r.inner
}

/// Knopf „Schließen“ mit Test-ID; `true` beim Klick.
pub(crate) fn close_button(ui: &mut Ui, test_id: &str) -> bool {
    let k = ui.button(strings::DIALOG_CLOSE);
    a11y::set_test_id(ui.ctx(), k.id, test_id);
    k.clicked()
}

/// Zeichnet den Dialog; `single_keys` ist der aktuelle Schalterwert.
pub fn show(ctx: &egui::Context, bus: &CommandBus, single_keys: bool) -> HelpOutput {
    let mut out = HelpOutput::default();
    let hoehe = (ctx.content_rect().height() - 160.0).max(200.0);
    let m = egui::Modal::new(Id::unique("lumen-help"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(560.0);
            dialog_body(ui, strings::HELP_TITLE, ids::HELP_DIALOG, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(RichText::new(strings::HELP_TITLE).color(theme::STONE_200));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        out.close |= close_button(ui, ids::HELP_CLOSE);
                    });
                });
                ui.add_space(8.0);
                let mut an = single_keys;
                let schalter = ui.checkbox(&mut an, strings::HELP_SINGLE_KEYS);
                a11y::set_test_id(ui.ctx(), schalter.id, ids::HELP_SINGLE_KEYS);
                if schalter.changed() {
                    out.single_keys = Some(an);
                }
                ui.add_space(8.0);
                ScrollArea::vertical().max_height(hoehe).show(ui, |ui| {
                    table(ui, bus);
                    ui.add_space(12.0);
                    ui.label(RichText::new(strings::HELP_RESERVED).color(theme::STONE_400));
                    Grid::new("lumen-help-reserved")
                        .num_columns(2)
                        .spacing([16.0, 4.0])
                        .show(ui, |ui| {
                            for (chord, was) in RESERVED {
                                ui.label(RichText::new(chord.label_de()).monospace());
                                ui.label(RichText::new(was).color(theme::STONE_400));
                                ui.end_row();
                            }
                        });
                });
            });
        });
    out.close |= m.should_close();
    out
}

/// Tabelle Taste | Befehl | Wann, eine Zeile je Befehl aus `BINDINGS`.
fn table(ui: &mut Ui, bus: &CommandBus) {
    Grid::new("lumen-help-table")
        .num_columns(3)
        .spacing([16.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            for kopf in [
                strings::HELP_COL_KEYS,
                strings::HELP_COL_COMMAND,
                strings::HELP_COL_CONDITION,
            ] {
                ui.label(RichText::new(kopf).small().color(theme::STONE_400));
            }
            ui.end_row();
            for z in shortcut_table() {
                let titel = bus.get(z.command).map_or(z.command, |c| c.title);
                ui.label(RichText::new(z.keys).monospace().color(theme::STONE_200));
                ui.label(RichText::new(titel).color(theme::STONE_200));
                ui.label(RichText::new(z.condition).small().color(theme::STONE_400));
                ui.end_row();
            }
        });
}
