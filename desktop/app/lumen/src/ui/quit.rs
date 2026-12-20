//! Dialog beim Beenden, wenn eine Bearbeitung nicht gespeichert werden
//! konnte (Spec „Begleitdatei“: „Bearbeitung von DSC_0001.NEF konnte nicht
//! gespeichert werden.“ mit „Trotzdem beenden“ / „Abbrechen“). Modal wie der
//! Hilfe-Dialog; Esc wirkt wie „Abbrechen“ (ueber `builtin.escape`).

use egui::{Id, RichText};

use super::help::{card_frame, dialog_body};
use super::{a11y, ids};
use crate::{strings, theme};

/// Antwort des Nutzers in diesem Frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    None,
    QuitAnyway,
    Cancel,
}

/// Text des Dialogs fuer `file_name`.
pub fn text(file_name: &str) -> String {
    format!(
        "{}{file_name}{}",
        strings::QUIT_FAILED_PREFIX,
        strings::QUIT_FAILED_SUFFIX
    )
}

/// Zeichnet den Dialog.
pub fn show(ctx: &egui::Context, file_name: &str) -> Answer {
    let mut antwort = Answer::None;
    let m = egui::Modal::new(Id::unique("lumen-quit"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(460.0);
            dialog_body(ui, strings::QUIT_DIALOG_TITLE, ids::QUIT_DIALOG, |ui| {
                ui.label(RichText::new(text(file_name)).color(theme::STONE_200));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let weiter = ui.button(strings::QUIT_ANYWAY);
                    a11y::set_test_id(ui.ctx(), weiter.id, ids::QUIT_ANYWAY);
                    let ab = ui.button(strings::QUIT_CANCEL);
                    a11y::set_test_id(ui.ctx(), ab.id, ids::QUIT_CANCEL);
                    if weiter.clicked() {
                        antwort = Answer::QuitAnyway;
                    } else if ab.clicked() {
                        antwort = Answer::Cancel;
                    }
                });
            });
        });
    // Klick neben den Dialog: wie „Abbrechen“.
    if antwort == Answer::None && m.should_close() {
        antwort = Answer::Cancel;
    }
    antwort
}

/// „Export läuft (5 / 12). Beenden bricht ihn ab.“
pub fn export_text(done: u64, total: u64) -> String {
    format!(
        "{}{done}{}{total}{}",
        strings::EXPORT_QUIT_PREFIX,
        strings::EXPORT_QUIT_SEP,
        strings::EXPORT_QUIT_SUFFIX
    )
}

/// „Schärfe-Prüfung läuft (12 / 480). Beenden bricht sie ab.“
pub fn sharp_text(done: u64, total: u64) -> String {
    format!(
        "{}{done}{}{total}{}",
        strings::SHARP_QUIT_PREFIX,
        strings::SHARP_QUIT_SEP,
        strings::SHARP_QUIT_SUFFIX
    )
}

/// Rueckfrage beim Beenden mit laufendem Export (Spec N8 „Fortschritt,
/// Abbruch, Fehler“) bzw. laufender Schaerfe-Pruefung (N11): „Trotzdem
/// beenden“ bricht beide ab, „Abbrechen“ (auch Esc und Klick daneben)
/// laesst sie weiterlaufen. `export` = (bearbeitet, gesamt) offener Stapel,
/// `sharp` = (bearbeitet, gesamt) der Schaerfe-Pruefung, `publishing` = ein
/// gesendetes Veroeffentlichen wartet auf die Antwort.
pub fn show_export(
    ctx: &egui::Context,
    export: Option<(u64, u64)>,
    sharp: Option<(u64, u64)>,
    publishing: bool,
) -> Answer {
    let mut antwort = Answer::None;
    let m = egui::Modal::new(Id::unique("lumen-export-quit"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(460.0);
            dialog_body(
                ui,
                strings::QUIT_DIALOG_TITLE,
                ids::EXPORT_QUIT_DIALOG,
                |ui| {
                    if let Some((done, total)) = export {
                        ui.label(RichText::new(export_text(done, total)).color(theme::STONE_200));
                    }
                    if let Some((done, total)) = sharp {
                        ui.label(RichText::new(sharp_text(done, total)).color(theme::STONE_200));
                    }
                    if publishing {
                        ui.label(RichText::new(strings::PUBLISH_QUIT).color(theme::STONE_200));
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let weiter = ui.button(strings::QUIT_ANYWAY);
                        a11y::set_test_id(ui.ctx(), weiter.id, ids::EXPORT_QUIT_ANYWAY);
                        let ab = ui.button(strings::QUIT_CANCEL);
                        a11y::set_test_id(ui.ctx(), ab.id, ids::EXPORT_QUIT_CANCEL);
                        if weiter.clicked() {
                            antwort = Answer::QuitAnyway;
                        } else if ab.clicked() {
                            antwort = Answer::Cancel;
                        }
                    });
                },
            );
        });
    if antwort == Answer::None && m.should_close() {
        antwort = Answer::Cancel;
    }
    antwort
}
