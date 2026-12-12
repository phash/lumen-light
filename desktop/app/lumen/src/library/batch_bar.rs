//! Stapelleiste (Spec N6 „Bibliothek: Aufbau“, Web `Library.tsx`
//! `batch-meta`): erscheint ab einem ausgewaehlten Bild, Gruppe „Auswahl (n)
//! bewerten“ mit Sternen inkl. `batch-star-0`, Markierung inkl.
//! `batch-unflag`, Farblabel „Farblabel für Auswahl“ (Menue darunter) und
//! „Auswahl aufheben“. Gemischte Werte zeigen nichts gedrueckt. N8: Knopf
//! „Exportieren …“ (`batch-export`, `builtin.file.export`).

use egui::accesskit::Role;
use egui::{RichText, Ui};
use lumen_catalog::ImageId;
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMetaPatch};

use super::meta_controls::{self, PickerOptions, PickerState};
use super::state::LibraryState;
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
}

/// Zeichnet die Leiste fuer `n` ausgewaehlte Bilder.
pub fn show(ui: &mut Ui, n: usize, c: Common, picker: &mut PickerState) -> Option<BatchAction> {
    let mut out = None;
    let caption = format!("{} {n}", strings::BATCH_CAPTION);
    let r = ui.horizontal(|ui| {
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
