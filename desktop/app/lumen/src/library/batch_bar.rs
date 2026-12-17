//! Stapelleiste (Spec N6 „Bibliothek: Aufbau“, Web `Library.tsx`
//! `batch-meta`): erscheint ab einem ausgewaehlten Bild, Gruppe „Auswahl (n)
//! bewerten“ mit Sternen inkl. `batch-star-0`, Markierung inkl.
//! `batch-unflag`, Farblabel „Farblabel für Auswahl“ (Menue darunter) und
//! „Auswahl aufheben“. Gemischte Werte zeigen nichts gedrueckt. N8: Knopf
//! „Exportieren …“ (`batch-export`, `builtin.file.export`). N7: Knopf
//! „Vergleichen“ (`compare-open`, aus ohne Paar) und Slot „Weitere Aktionen“.

use egui::accesskit::Role;
use egui::{RichText, Ui};
use lumen_catalog::ImageId;
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMetaPatch};

use super::meta_controls::{self, PickerOptions, PickerState};
use super::state::LibraryState;
use super::tile_widgets::{self, Spec};
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Hoehe der Leiste (fest reserviert, damit das Raster nicht springt).
pub const BAR_H: f32 = 30.0;

/// Gemeinsame Werte der Auswahl; `None` = gemischt oder unbekannt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Common {
    pub rating: Option<u8>,
    pub label: Option<Option<ColorLabel>>,
    pub flag: Option<ImageFlag>,
}

/// Gemeinsamer Wert einer Folge (`None` bei Abweichung oder leerer Folge).
fn gemeinsam<T: PartialEq + Copy>(mut it: impl Iterator<Item = Option<T>>) -> Option<T> {
    let erstes = it.next()??;
    for x in it {
        if x != Some(erstes) {
            return None;
        }
    }
    Some(erstes)
}

/// Gemeinsame Werte der ausgewaehlten Bilder (fehlende Zeile = gemischt).
pub fn common<T>(lib: &LibraryState<T>, ids: &[ImageId]) -> Common {
    let meta = || ids.iter().map(|id| lib.rows.peek(*id).map(|r| r.meta));
    Common {
        rating: gemeinsam(meta().map(|m| m.map(|m| m.rating))),
        label: gemeinsam(meta().map(|m| m.map(|m| m.color_label))),
        flag: gemeinsam(meta().map(|m| m.map(|m| m.flag))),
    }
}

/// Was die Leiste ausloest.
#[derive(Clone, Debug, PartialEq)]
pub enum BatchAction {
    Meta(ImageMetaPatch),
    Clear,
    /// „Exportieren …“ (N8).
    Export,
    /// „Vergleichen“ (`compare-open`, N7).
    Compare,
    /// Eintrag „Weitere Aktionen“ (Befehls-ID, N7-Slot).
    Command(&'static str),
    /// „Preset anwenden (n)“ (`batch-apply-open`, N7 Task 14).
    ApplyPreset,
}

/// Knopf `batch-apply-open` „Preset anwenden (n)“ (Web `Library.tsx`); aus
/// ohne Auswahl. `true` beim Klick.
pub fn apply_button(ui: &mut Ui, n: usize) -> bool {
    let k = ui.add_enabled(
        n > 0,
        egui::Button::new(RichText::new(crate::ui::batch_apply::open_label(n)).small()),
    );
    a11y::set_test_id(ui.ctx(), k.id, ids::BATCH_APPLY_OPEN);
    // Fokus-Rueckgabe nach dem Batch-Dialog.
    a11y::serve_focus_wish(ui.ctx(), &k, ids::BATCH_APPLY_OPEN);
    k.clicked() && n > 0
}

/// Zeichnet die Leiste fuer `n` ausgewaehlte Bilder; `pair` = genau zwei
/// in der Ergebnisliste (`compare-open` an).
pub fn show(
    ui: &mut Ui,
    n: usize,
    c: Common,
    picker: &mut PickerState,
    pair: bool,
) -> Option<BatchAction> {
    let mut out = None;
    let caption = format!("{} {n}", strings::BATCH_CAPTION);
    let r = ui.horizontal(|ui| {
        if apply_button(ui, n) {
            out = Some(BatchAction::ApplyPreset);
        }
        ui.add_space(8.0);
        ui.label(RichText::new(caption).small().color(theme::STONE_400));
        let p = ids::BATCH_PREFIX;
        if let Some(v) = meta_controls::star_rating(ui, p, c.rating, true, true) {
            out = Some(BatchAction::Meta(ImageMetaPatch {
                rating: Some(v),
                ..Default::default()
            }));
        }
        ui.add_space(8.0);
        if let Some(f) = meta_controls::flag_buttons(ui, p, c.flag, true, true) {
            out = Some(BatchAction::Meta(ImageMetaPatch {
                flag: Some(f),
                ..Default::default()
            }));
        }
        ui.add_space(8.0);
        if let Some(l) = meta_controls::color_label_picker_opts(
            ui,
            p,
            c.label,
            true,
            picker,
            PickerOptions {
                trigger_label: Some(strings::BATCH_LABEL_TRIGGER),
                menu_below: true,
            },
        ) {
            out = Some(BatchAction::Meta(ImageMetaPatch {
                color_label: Some(l),
                ..Default::default()
            }));
        }
        ui.add_space(8.0);
        let e = ui.button(RichText::new(strings::MENU_FILE_EXPORT).small());
        a11y::set_test_id(ui.ctx(), e.id, ids::BATCH_EXPORT);
        if e.clicked() {
            out = Some(BatchAction::Export);
        }
        ui.add_space(8.0);
        // Vergleichen (`Library.tsx`): Titel je nach Paar, aus ohne Paar.
        let titel = if pair {
            strings::COMPARE_OPEN_TITLE
        } else {
            strings::COMPARE_OPEN_NEED_PAIR
        };
        // Feste Widget-ID (`tile_widgets::widget_id`): Fokus-Rueckgabe nach
        // dem Schliessen des Vergleichs ueber `request_widget_focus`.
        let spec = Spec {
            test_id: ids::COMPARE_OPEN,
            label: strings::COMPARE_OPEN,
            tooltip: Some(titel),
            pressed: None,
            expanded: None,
            focusable: true,
        };
        let v = ui
            .add_enabled_ui(pair, |ui| {
                tile_widgets::text_button(ui, 20.0, strings::COMPARE_OPEN, &spec)
            })
            .inner
            .on_disabled_hover_text(titel);
        ui.ctx()
            .accesskit_node_builder(v.id, |b| b.set_description(titel));
        if v.clicked() && pair {
            out = Some(BatchAction::Compare);
        }
        if let Some(c) = super::more_actions::selection_bar(ui) {
            out = Some(BatchAction::Command(c));
        }
        ui.add_space(8.0);
        let k = ui.button(RichText::new(strings::BATCH_CLEAR).small());
        a11y::set_test_id(ui.ctx(), k.id, ids::BATCH_CLEAR_SELECTION);
        if k.clicked() {
            out = Some(BatchAction::Clear);
        }
    });
    let name = format!(
        "{}{n}{}",
        strings::BATCH_GROUP_PREFIX,
        strings::BATCH_GROUP_SUFFIX
    );
    let id = r.response.id;
    ui.ctx().accesskit_node_builder(id, |b| {
        b.set_role(Role::Group);
        b.set_label(name);
    });
    a11y::set_test_id(ui.ctx(), id, ids::BATCH_META);
    out
}
