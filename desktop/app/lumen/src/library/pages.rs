//! Seiten der Bibliothek ohne Bilder (Spec N6 „Start, Katalog öffnen,
//! Migration“, „Fehlerbehandlung“): Laden, Katalog gesperrt / neuer / fremd
//! / Migration gescheitert / anderer Fehler, Dialog „beschädigt“. Nur
//! Zeichnen; die Knoepfe liefern eine `PageAction`, die App fuehrt sie aus.

use std::path::{Path, PathBuf};

use egui::accesskit::Role;
use egui::{Id, Layout, RichText, Ui, WidgetInfo};
use lumen_catalog::OpenError;

use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Was ein Knopf auf einer Seite ausloest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageAction {
    /// „Beenden“ (Katalog gesperrt).
    Quit,
    /// „Letzte Sicherung wiederherstellen“.
    Restore(PathBuf),
    /// „Neuen Katalog anlegen“.
    Recreate,
    /// „Erneut versuchen“ (Lumen-Ordner nicht erreichbar, N11).
    Retry,
    /// „Anderen Ordner wählen …“ (Lumen-Ordner nicht erreichbar, N11).
    ChooseOtherFolder,
}

/// Text mit Test-ID (AccessKit-Name = Text).
fn text(ui: &mut Ui, text: &str, test_id: &str) {
    let r = ui.label(RichText::new(text).color(theme::STONE_200));
    a11y::set_test_id(ui.ctx(), r.id, test_id);
}

/// Mittig gesetzter Inhalt.
fn centered<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(Layout::top_down(egui::Align::Center), |ui| {
        ui.add_space((ui.available_height() * 0.3).max(16.0));
        add(ui)
    })
    .inner
}

/// „Lädt …“ bis zur ersten Antwort des Katalogs.
pub fn loading(ui: &mut Ui) {
    centered(ui, |ui| {
        text(ui, strings::LIBRARY_LOADING, ids::LIBRARY_LOADING)
    });
}

/// Ueberschrift der geoeffneten Bibliothek: Fokusziel wie im Web
/// (`tabIndex={-1}`, Fokus nach dem Entfernen des letzten Bildes), aber kein
/// Tab-Halt.
pub fn heading(ui: &mut Ui) {
    let r = ui.add(egui::Label::new(
        RichText::new(strings::LIBRARY_HEADING)
            .heading()
            .color(theme::STONE_200),
    ));
    let id = crate::library::tile_widgets::widget_id(ids::LIBRARY_HEADING);
    // Nur per `request_focus` erreichbar (kein Sense::FOCUSABLE: kein
    // Tab-Halt); egui behaelt den Fokus auf einer angemeldeten Kennung.
    let f = ui.interact(r.rect, id, egui::Sense::hover());
    // Fokus halten, solange er da ist (sonst gibt egui ihn am Frame-Ende ab);
    // ohne Fokus kein Tab-Halt.
    if ui.memory(|m| m.has_focus(id)) {
        let layer = ui.layer_id();
        ui.memory_mut(|m| m.interested_in_focus(id, layer));
    }
    f.widget_info(|| WidgetInfo::labeled(Role::Label, true, strings::LIBRARY_HEADING));
    ui.ctx()
        .accesskit_node_builder(id, |n| n.set_role(Role::Heading));
    a11y::set_test_id(ui.ctx(), id, ids::LIBRARY_HEADING);
    if f.has_focus() {
        ui.painter()
            .rect_stroke(r.rect, 2, theme::focus_ring(), egui::StrokeKind::Outside);
    }
}

/// Fehlerzeile `library-error` (Rolle Alert), z. B. „Änderung nicht
/// gespeichert: …“.
pub fn error_alert(ui: &mut Ui, text: &str) {
    let r = ui.label(RichText::new(text).color(theme::RED_300));
    a11y::set_test_id(ui.ctx(), r.id, ids::LIBRARY_ERROR);
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_role(egui::accesskit::Role::Alert));
}

/// Platzhalter beim ersten Start (N11): der Katalog oeffnet, sobald der
/// Lumen-Ordner im Onboarding feststeht. Keine Fehlerseite.
pub fn await_folder(ui: &mut Ui) {
    centered(ui, |ui| {
        text(ui, strings::CATALOG_AWAIT_FOLDER, ids::CATALOG_AWAIT_FOLDER)
    });
}

/// Fehlerseite fuer ein gescheitertes Oeffnen (nicht „beschädigt“).
/// `folder_error` = Ablehnung eines auf „nicht erreichbar“ gewaehlten
/// Ordners (N11), als `library-error` unter den Knoepfen.
pub fn failure(ui: &mut Ui, err: &OpenError, folder_error: Option<&str>) -> Option<PageAction> {
    centered(ui, |ui| match err {
        OpenError::Locked => {
            text(ui, strings::CATALOG_LOCKED, ids::CATALOG_LOCKED);
            ui.add_space(12.0);
            let k = ui.button(strings::MENU_FILE_QUIT);
            a11y::set_test_id(ui.ctx(), k.id, ids::CATALOG_QUIT);
            k.clicked().then_some(PageAction::Quit)
        }
        OpenError::Newer { .. } => {
            text(ui, strings::CATALOG_NEWER, ids::CATALOG_NEWER);
            None
        }
        OpenError::Foreign => {
            text(ui, strings::CATALOG_FOREIGN, ids::CATALOG_FOREIGN);
            None
        }
        OpenError::Migration { backup, .. } => {
            let t = format!(
                "{}{}",
                strings::CATALOG_MIGRATION_FAILED_PREFIX,
                backup.display()
            );
            text(ui, &t, ids::CATALOG_MIGRATION_FAILED);
            None
        }
        OpenError::Missing { dir } => {
            let a = missing(ui, dir);
            if let Some(e) = folder_error {
                ui.add_space(8.0);
                error_alert(ui, e);
            }
            a
        }
        OpenError::Corrupt { .. } | OpenError::Io(_) | OpenError::Sqlite(_) => {
            let t = format!("{}{err}", strings::CATALOG_OPEN_FAILED_PREFIX);
            text(ui, &t, ids::CATALOG_OPEN_FAILED);
            None
        }
    })
}

/// Seite „Lumen-Ordner nicht erreichbar“ (N11): Pfad, Hinweis und die
/// Knoepfe „Erneut versuchen“, „Anderen Ordner wählen …“, „Beenden“.
fn missing(ui: &mut Ui, dir: &Path) -> Option<PageAction> {
    let r = ui.scope(|ui| {
        ui.heading(RichText::new(strings::CATALOG_MISSING).color(theme::STONE_200));
        ui.add_space(8.0);
        ui.label(RichText::new(dir.display().to_string()).color(theme::STONE_200));
        ui.add_space(4.0);
        ui.label(RichText::new(strings::CATALOG_MISSING_HINT).color(theme::STONE_400));
    });
    let name = format!("{}: {}", strings::CATALOG_MISSING, dir.display());
    r.response
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
    a11y::set_test_id(ui.ctx(), r.response.id, ids::CATALOG_MISSING);
    ui.add_space(12.0);
    let mut out = None;
    ui.horizontal(|ui| {
        let k = ui.button(strings::CATALOG_MISSING_RETRY);
        a11y::set_test_id(ui.ctx(), k.id, ids::CATALOG_MISSING_RETRY);
        if k.clicked() {
            out = Some(PageAction::Retry);
        }
        let k = ui.button(strings::CATALOG_MISSING_CHOOSE);
        a11y::set_test_id(ui.ctx(), k.id, ids::CATALOG_MISSING_CHOOSE);
        if k.clicked() {
            out = Some(PageAction::ChooseOtherFolder);
        }
        let k = ui.button(strings::MENU_FILE_QUIT);
        a11y::set_test_id(ui.ctx(), k.id, ids::CATALOG_QUIT);
        if k.clicked() {
            out = Some(PageAction::Quit);
        }
    });
    out
}

/// Rueckfrage „Neuen, leeren Katalog anlegen?“ (N11, „Anderen Ordner
/// wählen …“ mit leerem oder neuem Ordner): `Some(true)` = Anlegen,
/// `Some(false)` = Abbrechen. `removable` zeigt den Hinweis zur Platte.
pub fn new_catalog_dialog(ctx: &egui::Context, dir: &Path, removable: bool) -> Option<bool> {
    let mut out = None;
    egui::Modal::new(Id::unique("lumen-catalog-new"))
        .frame(crate::ui::help::card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(480.0);
            ui.heading(RichText::new(strings::FOLDER_NEW_CATALOG).color(theme::STONE_200));
            ui.add_space(8.0);
            ui.label(RichText::new(dir.display().to_string()).color(theme::STONE_200));
            if removable {
                ui.add_space(4.0);
                ui.label(RichText::new(strings::FOLDER_REMOVABLE_HINT).color(theme::STONE_400));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let k = ui.button(strings::FOLDER_NEW_CATALOG_YES);
                a11y::set_test_id(ui.ctx(), k.id, ids::CATALOG_NEW_CONFIRM);
                if k.clicked() {
                    out = Some(true);
                }
                let k = ui.button(strings::FOLDER_NEW_CATALOG_NO);
                a11y::set_test_id(ui.ctx(), k.id, ids::CATALOG_NEW_CANCEL);
                if k.clicked() {
                    out = Some(false);
                }
            });
        });
    out
}

/// Dialog `catalog-corrupt` (beim Oeffnen oder im Betrieb): „Letzte
/// Sicherung wiederherstellen“ nur mit Sicherung, „Neuen Katalog anlegen“
/// immer. Schliesst nur ueber eine Wahl.
pub fn corrupt_dialog(ctx: &egui::Context, backup: Option<&Path>) -> Option<PageAction> {
    let mut out = None;
    egui::Modal::new(Id::unique("lumen-catalog-corrupt"))
        .frame(crate::ui::help::card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(480.0);
            let r = ui.scope(|ui| {
                ui.heading(RichText::new(strings::CATALOG_CORRUPT).color(theme::STONE_200));
                ui.add_space(8.0);
                ui.label(RichText::new(strings::CATALOG_CORRUPT_HINT).color(theme::STONE_400));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if let Some(b) = backup {
                        let k = ui.button(strings::CATALOG_RESTORE_BACKUP);
                        a11y::set_test_id(ui.ctx(), k.id, ids::CATALOG_RESTORE_BACKUP);
                        if k.clicked() {
                            out = Some(PageAction::Restore(b.to_path_buf()));
                        }
                    }
                    let k = ui.button(strings::CATALOG_RECREATE);
                    a11y::set_test_id(ui.ctx(), k.id, ids::CATALOG_RECREATE);
                    if k.clicked() {
                        out = Some(PageAction::Recreate);
                    }
                });
            });
            r.response
                .widget_info(|| WidgetInfo::labeled(Role::Dialog, true, strings::CATALOG_CORRUPT));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::CATALOG_CORRUPT);
        });
    out
}

/// Umschalter Bibliothek/Editor (`view-library`/`view-editor`, Rolle Tab,
/// `aria-selected`); `editor_enabled = false` ohne geoeffnetes Bild.
/// Liefert die angeklickte Ansicht. `overlay` = Lupe oder Vergleich offen
/// (N11 Task 7): dann ist auch der gewaehlte Reiter klickbar (schliesst die
/// Ebene).
pub fn view_tabs(
    ui: &mut Ui,
    view: crate::view::View,
    editor_enabled: bool,
    marketplace: bool,
    overlay: bool,
) -> Option<crate::view::View> {
    use crate::view::View;
    let mut out = None;
    ui.horizontal(|ui| {
        for (v, titel, id, an) in [
            (
                View::Library,
                strings::VIEW_TAB_LIBRARY,
                ids::VIEW_LIBRARY,
                true,
            ),
            (
                View::Editor,
                strings::VIEW_TAB_EDITOR,
                ids::VIEW_EDITOR,
                editor_enabled,
            ),
            (
                View::Marketplace,
                strings::VIEW_TAB_MARKETPLACE,
                ids::MARKETPLACE_OPEN,
                marketplace,
            ),
        ] {
            // Ohne Netz (Tests, Diagnose) kein Marketplace-Reiter.
            if v == View::Marketplace && !marketplace {
                continue;
            }
            let gewaehlt = view == v;
            let r = ui.add_enabled(an, egui::Button::selectable(gewaehlt, titel));
            ui.ctx().accesskit_node_builder(r.id, |n| {
                n.set_role(Role::Tab);
                n.set_selected(gewaehlt);
                n.set_author_id(id.to_owned());
            });
            if r.clicked() && (!gewaehlt || overlay) {
                out = Some(v);
            }
        }
    });
    out
}
