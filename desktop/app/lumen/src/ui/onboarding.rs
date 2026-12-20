//! Einfuehrung beim ersten Start (N10, Spec „Onboarding“): modaler Dialog mit
//! drei Seiten, N11 davor die Seite „Lumen-Ordner“ (nur mit `folder_step`,
//! d. h. Start mit `AwaitFolder`). Zeichnet nur; Zustand und Wirkung
//! (Einstellungen, Befehle, Ordnerpruefung) liegen in der App. Esc laeuft
//! ueber `builtin.escape` (= Ueberspringen).

use egui::{Id, RichText};

use super::help::{card_frame, dialog_body};
use super::{a11y, ids};
use crate::{strings, theme};

/// Anzahl der Seiten (Seite 0 = Lumen-Ordner, nur mit `folder_step`).
pub const PAGES: u8 = 4;

/// Zustand des offenen Dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnboardingState {
    /// Aktuelle Seite, 0..PAGES (0 = Lumen-Ordner, 1 = Willkommen, 2 = Fotos,
    /// 3 = Neue Versionen).
    pub page: u8,
    /// Mit Seite „Lumen-Ordner“ (Start mit `AwaitFolder`).
    pub folder_step: bool,
}

impl OnboardingState {
    /// Erste Seite: mit `folder_step` die Ordnerseite, sonst „Willkommen“.
    pub fn new(folder_step: bool) -> Self {
        Self {
            page: if folder_step { 0 } else { 1 },
            folder_step,
        }
    }

    /// Erste gezeigte Seite.
    pub fn first(&self) -> u8 {
        if self.folder_step { 0 } else { 1 }
    }

    /// Zahl der gezeigten Seiten (nur gezeigte zaehlen).
    pub fn shown(&self) -> u8 {
        PAGES - self.first()
    }

    /// Nummer der aktuellen Seite unter den gezeigten, ab 1.
    pub fn number(&self) -> u8 {
        self.page.clamp(self.first(), PAGES - 1) - self.first() + 1
    }
}

impl Default for OnboardingState {
    fn default() -> Self {
        Self::new(false)
    }
}

/// Inhalt der Seite „Lumen-Ordner“.
#[derive(Clone, Copy, Debug, Default)]
pub struct FolderView<'a> {
    /// Gewaehlter Ordner bzw. der Vorschlag.
    pub path: &'a str,
    /// Ablehnung (`onboarding-folder-error`).
    pub error: Option<&'a str>,
    /// Hinweis „Lumen braucht diese Platte bei jedem Start.“
    pub removable: bool,
    /// Frage „Vorhandenen Lumen-Katalog verwenden?“; „Weiter“ heisst dann
    /// „Ja, verwenden“.
    pub adopt: bool,
    /// Pruefung laeuft: „Weiter“ aus.
    pub checking: bool,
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
    /// „Anderen Ordner wählen …“ (Seite „Lumen-Ordner“).
    ChooseFolder,
    /// „Weiter“ auf der Seite „Lumen-Ordner“: gewaehlten Ordner bzw.
    /// Vorschlag uebernehmen.
    UseFolder,
}

/// Zeichnet den Dialog; `folder` fuellt die Seite „Lumen-Ordner“,
/// `catalog_path` steht auf „Willkommen“, `update_check` ist der Wert der
/// Checkbox auf „Neue Versionen“.
pub fn show(
    ctx: &egui::Context,
    st: &OnboardingState,
    folder: &FolderView<'_>,
    catalog_path: &str,
    update_check: bool,
) -> OnboardingOutput {
    let mut out = OnboardingOutput::None;
    let page = st.page.clamp(st.first(), PAGES - 1);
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
                        &st.number().to_string(),
                        strings::ONBOARDING_PAGE_OF,
                        &st.shown().to_string(),
                    ]
                    .concat();
                    ui.label(RichText::new(seite).color(theme::STONE_400));
                    ui.add_space(8.0);
                    match page {
                        0 => page_folder(ui, folder, &mut out),
                        1 => page_welcome(ui, catalog_path),
                        2 => page_photos(ui, &mut out),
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
                            if page == 0 {
                                let text = if folder.adopt {
                                    strings::FOLDER_ADOPT_YES
                                } else {
                                    strings::ONBOARDING_NEXT
                                };
                                let an = !folder.checking && folder.error.is_none();
                                let k = ui.add_enabled(an, egui::Button::new(text));
                                a11y::set_test_id(ui.ctx(), k.id, ids::ONBOARDING_NEXT);
                                if k.clicked() {
                                    out = OnboardingOutput::UseFolder;
                                }
                            } else if page + 1 < PAGES {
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
                            // Zurueck nie auf die Ordnerseite: der Ordner steht
                            // nach „Weiter“ fest (Katalog offen).
                            if page > 1 {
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

fn page_folder(ui: &mut egui::Ui, f: &FolderView<'_>, out: &mut OnboardingOutput) {
    ui.label(RichText::new(strings::ONBOARDING_P0_HEADING).strong());
    text(ui, strings::ONBOARDING_P0_HINT);
    ui.add_space(6.0);
    let pfad = ui.label(RichText::new(f.path).monospace().color(theme::STONE_400));
    a11y::set_test_id(ui.ctx(), pfad.id, ids::ONBOARDING_FOLDER_PATH);
    ui.add_space(6.0);
    let k = ui.add_enabled(!f.checking, egui::Button::new(strings::FOLDER_CHOOSE));
    a11y::set_test_id(ui.ctx(), k.id, ids::ONBOARDING_FOLDER_CHOOSE);
    if k.clicked() {
        *out = OnboardingOutput::ChooseFolder;
    }
    if f.checking {
        ui.label(RichText::new(strings::FOLDER_CHECKING).color(theme::STONE_400));
    }
    if let Some(e) = f.error {
        let r = ui.label(RichText::new(e).color(theme::RED_300));
        a11y::set_test_id(ui.ctx(), r.id, ids::ONBOARDING_FOLDER_ERROR);
        ui.ctx()
            .accesskit_node_builder(r.id, |n| n.set_role(egui::accesskit::Role::Alert));
    }
    if f.adopt {
        let r = ui.label(RichText::new(strings::FOLDER_ADOPT).strong());
        a11y::set_test_id(ui.ctx(), r.id, ids::ONBOARDING_FOLDER_ADOPT);
    }
    if f.removable {
        text(ui, strings::FOLDER_REMOVABLE_HINT);
    }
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
