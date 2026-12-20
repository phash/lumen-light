//! Einfuehrung beim ersten Start (N10, Spec „Onboarding“): modaler Dialog mit
//! drei Seiten. Zeichnet nur; Zustand und Wirkung (Einstellungen, Befehle)
//! liegen in der App. Esc laeuft ueber `builtin.escape` (= Ueberspringen).

use egui::{Id, RichText};

use super::help::{card_frame, dialog_body};
use super::{a11y, ids};
use crate::{strings, theme};

/// Anzahl der Seiten.
pub const PAGES: u8 = 3;

/// Zustand des offenen Dialogs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnboardingState {
    /// Aktuelle Seite, 0..=2.
    pub page: u8,
}

/// Ergebnis eines Frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnboardingOutput {
    None,
    Next,
    Back,
    Skip,
    Finish,
    AddFolder,
    SetUpdate(bool),
}

/// Zeichnet den Dialog; `catalog_path` steht auf Seite 1, `update_check` ist
/// der Wert der Checkbox auf Seite 3.
pub fn show(
    ctx: &egui::Context,
    st: &OnboardingState,
    catalog_path: &str,
    update_check: bool,
) -> OnboardingOutput {
    let mut out = OnboardingOutput::None;
    let page = st.page.min(PAGES - 1);
    egui::Modal::new(Id::unique("lumen-onboarding"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(480.0);
            dialog_body(
                ui,
                strings::ONBOARDING_TITLE,
                ids::ONBOARDING_DIALOG,
                |ui| {
                    ui.heading(RichText::new(strings::ONBOARDING_TITLE).color(theme::STONE_200));
                    let seite = [
                        strings::ONBOARDING_PAGE_PREFIX,
                        &(page + 1).to_string(),
                        strings::ONBOARDING_PAGE_OF,
                        &PAGES.to_string(),
                    ]
                    .concat();
                    ui.label(RichText::new(seite).color(theme::STONE_400));
                    ui.add_space(8.0);
                    match page {
                        0 => page_welcome(ui, catalog_path),
                        1 => page_photos(ui, &mut out),
                        _ => page_update(ui, update_check, &mut out),
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let skip = ui.button(strings::ONBOARDING_SKIP);
                        a11y::set_test_id(ui.ctx(), skip.id, ids::ONBOARDING_SKIP);
                        if skip.clicked() {
                            out = OnboardingOutput::Skip;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if page + 1 < PAGES {
                                let k = ui.button(strings::ONBOARDING_NEXT);
                                a11y::set_test_id(ui.ctx(), k.id, ids::ONBOARDING_NEXT);
                                if k.clicked() {
                                    out = OnboardingOutput::Next;
                                }
                            } else {
                                let k = ui.button(strings::ONBOARDING_FINISH);
                                a11y::set_test_id(ui.ctx(), k.id, ids::ONBOARDING_FINISH);
                                if k.clicked() {
                                    out = OnboardingOutput::Finish;
                                }
                            }
                            if page > 0 {
                                let k = ui.button(strings::ONBOARDING_BACK);
                                a11y::set_test_id(ui.ctx(), k.id, ids::ONBOARDING_BACK);
                                if k.clicked() {
                                    out = OnboardingOutput::Back;
                                }
                            }
                        });
                    });
                },
            );
        });
    out
}

fn text(ui: &mut egui::Ui, t: &str) {
    ui.label(RichText::new(t).color(theme::STONE_200));
}

fn page_welcome(ui: &mut egui::Ui, catalog_path: &str) {
    ui.label(RichText::new(strings::ONBOARDING_P1_HEADING).strong());
    text(ui, strings::ONBOARDING_P1_WHAT);
    ui.add_space(6.0);
    text(ui, strings::ONBOARDING_P1_CATALOG);
    let pfad = ui.label(
        RichText::new(catalog_path)
            .monospace()
            .color(theme::STONE_400),
    );
    a11y::set_test_id(ui.ctx(), pfad.id, ids::ONBOARDING_CATALOG_PATH);
}

fn page_photos(ui: &mut egui::Ui, out: &mut OnboardingOutput) {
    ui.label(RichText::new(strings::ONBOARDING_P2_HEADING).strong());
    text(ui, strings::ONBOARDING_P2_FOLDER_HINT);
    ui.add_space(6.0);
    let k = ui.button(strings::ONBOARDING_ADD_FOLDER);
    a11y::set_test_id(ui.ctx(), k.id, ids::ONBOARDING_ADD_FOLDER);
    if k.clicked() {
        *out = OnboardingOutput::AddFolder;
    }
    ui.add_space(6.0);
    text(ui, strings::ONBOARDING_P2_CARD_HINT);
}

fn page_update(ui: &mut egui::Ui, update_check: bool, out: &mut OnboardingOutput) {
    ui.label(RichText::new(strings::ONBOARDING_P3_HEADING).strong());
    let mut an = update_check;
    let k = ui.checkbox(&mut an, strings::ONBOARDING_UPDATE_CHECK);
    a11y::set_test_id(ui.ctx(), k.id, ids::ONBOARDING_UPDATE_CHECK);
    if k.changed() {
        *out = OnboardingOutput::SetUpdate(an);
    }
    ui.add_space(6.0);
    text(ui, strings::ONBOARDING_P3_PRIVACY);
    ui.add_space(6.0);
    text(ui, strings::ONBOARDING_P3_HELP);
}
