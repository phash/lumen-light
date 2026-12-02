//! Seitenleiste rechts (Spec „Layout“, „Seitenleiste“): 320 logische px fest,
//! Histogramm als fester Kopf (zeichnet die App davor), darunter in einer
//! eigenen Bildlaufflaeche die Sektionen aus `PanelDesc` (Kopfzeile plus
//! `DeclarativePanel`) und „Alles zurücksetzen“. Eine geschlossene Sektion
//! zeichnet ihren Inhalt nicht. Ohne bearbeitbares Bild sind Inhalt und
//! „Alles zurücksetzen“ deaktiviert; bei HE auch die Kopfzeilen, und oben
//! steht „Dieses Bild kann nicht bearbeitet werden.“
//!
//! N4 (Spec „Seitenleiste“): Sektionen mit `shown = false` fallen ganz weg,
//! `Bare` zeichnet eine Ueberschrift ohne Klickflaeche und immer den Inhalt.
//! Die Maskenliste steht als Einschub direkt vor dem Lokal-Panel, auch wenn
//! es ausgeblendet ist.

use egui::{Id, RichText, ScrollArea, Ui, vec2};
use lumen_core::editor::keys::cmd;

use super::mask_list::{self, MaskListAction, MaskListView};
use super::panels::{DeclarativePanel, PanelHost, PanelOutput, localized, section_header};
use super::{a11y, ids};
use crate::builtin_panels::{PanelCache, SectionChrome, panel_id};
use crate::{strings, theme};

/// Breite in logischen Pixeln.
pub const WIDTH: f32 = 320.0;
/// Innenabstand.
pub const MARGIN: i8 = 12;

/// Was die Seitenleiste zeigt.
pub struct SidebarView<'a> {
    pub panels: &'a PanelCache,
    /// Offen je Panel, in Reihenfolge von `panels.views()` (fuer `Bare`
    /// ohne Bedeutung).
    pub open: &'a [bool],
    /// Maskenliste; `None` bei 0 Masken.
    pub mask_list: Option<MaskListView>,
    /// HE-Bild: Hinweis oben.
    pub he: bool,
    /// Bearbeitbares Bild offen.
    pub enabled: bool,
}

/// Ergebnis der Seitenleiste in diesem Frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SidebarOutput {
    /// ID des Panels, dessen Kopfzeile geklickt wurde.
    pub toggled: Option<String>,
    pub panel: PanelOutput,
    /// Auswahl oder Loeschen in der Maskenliste.
    pub mask_action: Option<MaskListAction>,
}

/// Zeichnet alles unter dem Histogramm.
pub fn show(ui: &mut Ui, view: &SidebarView<'_>, host: &mut dyn PanelHost) -> SidebarOutput {
    let mut out = SidebarOutput::default();
    if view.he {
        ui.add_space(8.0);
        ui.label(
            RichText::new(strings::NOT_EDITABLE)
                .size(12.0)
                .color(theme::STONE_400),
        );
    }
    ui.add_space(8.0);
    ScrollArea::vertical()
        .id_salt("lumen-sidebar-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Kopfzeilen sind nur bei HE gesperrt (ohne Bild laesst sich die
            // Seitenleiste ordnen); Inhalt und „Alles zurücksetzen“ nur mit
            // bearbeitbarem Bild.
            ui.add_enabled_ui(!view.he, |ui| {
                for ((desc, sv), &open) in view.panels.views().zip(view.open) {
                    if desc.id == panel_id::MASKS_LOCAL
                        && let Some(ml) = &view.mask_list
                        && let Some(a) = ui
                            .add_enabled_ui(view.enabled, |ui| mask_list::show(ui, ml))
                            .inner
                    {
                        out.mask_action = Some(a);
                    }
                    if !sv.shown {
                        continue;
                    }
                    let offen = match sv.chrome {
                        SectionChrome::Collapsible => {
                            let kopf = section_header(
                                ui,
                                Id::unique(("lumen-section", desc.id.as_str())),
                                localized(&desc.title),
                                open,
                                ids::section_toggle(&desc.id),
                            );
                            if kopf.clicked() {
                                out.toggled = Some(desc.id.clone());
                            }
                            open
                        }
                        SectionChrome::Bare => {
                            ui.label(
                                RichText::new(localized(&desc.title))
                                    .italics()
                                    .size(13.0)
                                    .color(theme::STONE_200),
                            );
                            true
                        }
                    };
                    if offen {
                        let o = ui
                            .add_enabled_ui(view.enabled, |ui| {
                                if let Some(t) = sv.container_test_id {
                                    a11y::set_test_id(ui.ctx(), ui.unique_id(), t);
                                    a11y::set_group(
                                        ui.ctx(),
                                        ui.unique_id(),
                                        localized(&desc.title),
                                    );
                                }
                                ui.add_space(4.0);
                                let o = DeclarativePanel::show(ui, desc, host);
                                ui.add_space(8.0);
                                o
                            })
                            .inner;
                        out.panel.merge(o);
                    }
                }
                ui.add_space(12.0);
                let knopf = ui.add_enabled(
                    view.enabled,
                    egui::Button::new(
                        RichText::new(strings::RESET_ALL.to_uppercase())
                            .size(10.0)
                            .color(theme::STONE_400),
                    )
                    .min_size(vec2(ui.available_width(), 28.0)),
                );
                let an = ui.is_enabled();
                knopf.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::accesskit::Role::Button, an, strings::RESET_ALL)
                });
                a11y::set_test_id(ui.ctx(), knopf.id, ids::EDITOR_RESET_ALL);
                if knopf.clicked() {
                    host.run(cmd::EDIT_RESET_ALL);
                }
            });
        });
    out
}
