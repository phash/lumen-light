//! Dialoge zu „Lumen-Ordner verschieben …“ (N11 Task 5, Spec
//! „Verschieben“): Rueckfrage mit Groesse und Neustart-Hinweis
//! (`move-confirm`), Fortschritt mit Abbrechen (`move-progress`), Fehler
//! (`move-error`), „bitte warten“ (`move-busy`), waehrend der Zielpruefung
//! „Ziel wird geprüft …“ (`move-progress`) und nach dem Neustart der
//! einmalige Hinweis auf die alten Daten (`move-old-data`). Nur Zeichnen;
//! die App fuehrt die Aktion aus.

use egui::accesskit::Role;
use egui::{Id, RichText, Sense, Ui, UiBuilder, WidgetInfo};
use lumen_catalog::lumen_dir::MoveProgress;

use super::help::card_frame;
use super::{a11y, ids};
use crate::storage::{MoveView, OldDataView, move_confirm_text, move_old_data_text};
use crate::{strings, theme};

/// Knopf im Dialog des Verschiebens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveAction {
    /// „Verschieben“ in der Rueckfrage.
    Confirm,
    /// „Abbrechen“ in der Rueckfrage, „Schließen“ bei Fehler/Warten.
    Close,
    /// „Abbrechen“ waehrend des Kopierens.
    Cancel,
}

/// Knopf im Hinweis auf die alten Daten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldDataAction {
    Delete,
    Close,
}

/// Rahmen mit Rolle Dialog; Name = `label` (ganzer Text, damit die
/// Bedienhilfe Groesse und Hinweis vorliest).
fn body(ui: &mut Ui, label: &str, test_id: &str, add: impl FnOnce(&mut Ui)) {
    let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), add);
    let name = label.to_owned();
    r.response
        .widget_info(|| WidgetInfo::labeled(Role::Dialog, true, &name));
    a11y::set_test_id(ui.ctx(), r.response.id, test_id);
}

fn knopf(ui: &mut Ui, text: &str, test_id: &str, enabled: bool) -> bool {
    let k = ui.add_enabled(enabled, egui::Button::new(text));
    a11y::set_test_id(ui.ctx(), k.id, test_id);
    k.clicked()
}

/// Text der Fortschrittsanzeige.
fn progress_text(p: Option<MoveProgress>, cancelling: bool) -> (String, f32) {
    if cancelling {
        return (strings::MOVE_CANCELLING.to_owned(), 0.0);
    }
    let (text, done, total) = match p {
        None => (strings::MOVE_COPYING, 0, 0),
        Some(MoveProgress::Copying { done, total }) => (strings::MOVE_COPYING, done, total),
        Some(MoveProgress::Verifying { done, total }) => (strings::MOVE_VERIFYING, done, total),
    };
    let anteil = if total == 0 {
        0.0
    } else {
        (done as f64 / total as f64).clamp(0.0, 1.0) as f32
    };
    (text.to_owned(), anteil)
}

/// Zeichnet den Dialog zu `view`; liefert den geklickten Knopf.
pub fn show(ctx: &egui::Context, view: &MoveView) -> Option<MoveAction> {
    let mut out = None;
    // Eigene Id je Dialogart: ein frisch gezeigter Dialog uebernimmt nicht
    // Groesse und Zustand des vorigen.
    let id = match view {
        MoveView::Checking => "lumen-move-checking",
        MoveView::Busy => "lumen-move-busy",
        MoveView::Error(_) => "lumen-move-error",
        MoveView::Confirm { .. } => "lumen-move-confirm",
        MoveView::Running { .. } => "lumen-move-running",
    };
    egui::Modal::new(Id::unique(id))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(480.0);
            match view {
                MoveView::Checking => body(ui, strings::MOVE_CHECKING, ids::MOVE_PROGRESS, |ui| {
                    ui.label(RichText::new(strings::MOVE_CHECKING).color(theme::STONE_200));
                    ui.add_space(12.0);
                    if knopf(ui, strings::MOVE_CANCEL, ids::MOVE_CANCEL, true) {
                        out = Some(MoveAction::Cancel);
                    }
                }),
                MoveView::Busy => body(ui, strings::MOVE_BUSY, ids::MOVE_BUSY, |ui| {
                    ui.label(RichText::new(strings::MOVE_BUSY).color(theme::STONE_200));
                    ui.add_space(12.0);
                    if knopf(ui, strings::MOVE_CLOSE, ids::MOVE_CLOSE, true) {
                        out = Some(MoveAction::Close);
                    }
                }),
                MoveView::Error(text) => body(ui, text, ids::MOVE_ERROR, |ui| {
                    ui.heading(RichText::new(strings::MOVE_ERROR_TITLE).color(theme::STONE_200));
                    ui.add_space(8.0);
                    ui.label(RichText::new(text.as_str()).color(theme::STONE_200));
                    ui.add_space(12.0);
                    if knopf(ui, strings::MOVE_CLOSE, ids::MOVE_CLOSE, true) {
                        out = Some(MoveAction::Close);
                    }
                }),
                MoveView::Confirm {
                    target,
                    bytes,
                    removable,
                } => {
                    let text = move_confirm_text(target, *bytes);
                    body(ui, &text, ids::MOVE_CONFIRM, |ui| {
                        ui.heading(
                            RichText::new(strings::MOVE_CONFIRM_TITLE).color(theme::STONE_200),
                        );
                        ui.add_space(8.0);
                        ui.label(RichText::new(text.as_str()).color(theme::STONE_200));
                        if *removable {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(strings::FOLDER_REMOVABLE_HINT)
                                    .color(theme::STONE_400),
                            );
                        }
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if knopf(ui, strings::MOVE_CONFIRM_YES, ids::MOVE_CONFIRM_YES, true) {
                                out = Some(MoveAction::Confirm);
                            }
                            if knopf(ui, strings::MOVE_CONFIRM_NO, ids::MOVE_CONFIRM_NO, true) {
                                out = Some(MoveAction::Close);
                            }
                        });
                    });
                }
                MoveView::Running {
                    progress,
                    cancelling,
                } => {
                    let (text, anteil) = progress_text(*progress, *cancelling);
                    body(ui, &text, ids::MOVE_PROGRESS, |ui| {
                        ui.label(RichText::new(text.as_str()).color(theme::STONE_200));
                        ui.add_space(8.0);
                        ui.add(egui::ProgressBar::new(anteil).show_percentage());
                        ui.add_space(12.0);
                        if knopf(ui, strings::MOVE_CANCEL, ids::MOVE_CANCEL, !*cancelling) {
                            out = Some(MoveAction::Cancel);
                        }
                    });
                }
            }
        });
    out
}

/// Hinweis „Die alten Katalogdaten liegen noch unter … (… GB).“ mit „Alte
/// Daten löschen“ und „Schließen“ (waehrend des Loeschens aus).
pub fn show_old_data(ctx: &egui::Context, view: &OldDataView) -> Option<OldDataAction> {
    let mut out = None;
    let text = move_old_data_text(&view.paths.data_dir, view.bytes);
    egui::Modal::new(Id::unique("lumen-move-old-data"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(480.0);
            body(ui, &text, ids::MOVE_OLD_DATA, |ui| {
                ui.label(RichText::new(text.as_str()).color(theme::STONE_200));
                if view.deleting {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(strings::MOVE_OLD_DATA_DELETING).color(theme::STONE_400),
                    );
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let an = !view.deleting;
                    if knopf(
                        ui,
                        strings::MOVE_OLD_DATA_DELETE,
                        ids::MOVE_OLD_DATA_DELETE,
                        an,
                    ) {
                        out = Some(OldDataAction::Delete);
                    }
                    if knopf(
                        ui,
                        strings::MOVE_OLD_DATA_CLOSE,
                        ids::MOVE_OLD_DATA_CLOSE,
                        an,
                    ) {
                        out = Some(OldDataAction::Close);
                    }
                });
            });
        });
    out
}
