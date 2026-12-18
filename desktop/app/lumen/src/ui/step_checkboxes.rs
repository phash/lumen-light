//! Schritt-Checkboxen (Spec „Presets im Editor (Dialog)“, „Plugin-
//! Nahtstellen“, Web `StepCheckboxes.tsx`): eine Checkbox je Gruppe aus
//! `edit-groups.json`, `crop` und `lens` mit Zusatz „(bildspezifisch)“.
//! Nimmt eine Liste, damit Preset-Dialog und spaeter der Batch-Dialog
//! dieselbe Gruppe zeigen.

use egui::accesskit::Role;
use egui::{RichText, Sense, Ui, UiBuilder, WidgetInfo};
use lumen_core::profile_groups::{GroupKey, GroupSet, groups};

use super::{a11y, ids};
use crate::{strings, theme};

/// Eine Zeile der Schritt-Checkboxen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepItem {
    pub key: GroupKey,
    pub label: String,
    /// Bildspezifisch (Zuschnitt, Objektiv): Zusatz „(bildspezifisch)“.
    pub image_specific: bool,
}

/// Die Zeilen aller Gruppen in der Reihenfolge von `edit-groups.json`.
pub fn builtin_items() -> Vec<StepItem> {
    groups()
        .iter()
        .map(|g| StepItem {
            key: g.key,
            label: g.label.clone(),
            image_specific: matches!(g.key, GroupKey::Crop | GroupKey::Lens),
        })
        .collect()
}

/// Zeichnet die Checkboxen (`step-checkboxes`, je Zeile `step-<key>`) und
/// schaltet die Gruppe in `enabled` um. `true`, wenn sich etwas aenderte.
pub fn step_checkboxes(ui: &mut Ui, items: &[StepItem], enabled: &mut GroupSet) -> bool {
    step_checkboxes_with_focus(ui, items, enabled, false).0
}

/// Wie [`step_checkboxes`]; `focus_first` fordert den Fokus fuer die erste
/// Checkbox an (Panel geoeffnet, Web `ApplyStepPanel`). Zweiter Wert: die
/// erste Checkbox hat den Fokus.
pub fn step_checkboxes_with_focus(
    ui: &mut Ui,
    items: &[StepItem],
    enabled: &mut GroupSet,
    focus_first: bool,
) -> (bool, bool) {
    let mut geaendert = false;
    let mut erste_fokus = false;
    let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (i, it) in items.iter().enumerate() {
            let mut an = enabled.contains(&it.key);
            let text = if it.image_specific {
                format!("{} {}", it.label, strings::STEP_IMAGE_SPECIFIC)
            } else {
                it.label.clone()
            };
            let c = ui.checkbox(&mut an, RichText::new(text).color(theme::STONE_200));
            a11y::set_test_id(ui.ctx(), c.id, &ids::step(it.key));
            if focus_first && i == 0 {
                if c.has_focus() {
                    erste_fokus = true;
                } else {
                    ui.memory_mut(|m| m.request_focus(c.id));
                    ui.ctx().request_repaint();
                }
            }
            if c.changed() {
                geaendert = true;
                if an {
                    enabled.insert(it.key);
                } else {
                    enabled.remove(&it.key);
                }
            }
        }
    });
    r.response
        .widget_info(|| WidgetInfo::labeled(Role::Group, true, ""));
    a11y::set_test_id(ui.ctx(), r.response.id, ids::STEP_CHECKBOXES);
    (geaendert, erste_fokus)
}
