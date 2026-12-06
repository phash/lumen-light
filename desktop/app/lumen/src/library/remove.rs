//! Entfernen aus dem Katalog (O2 = a, A55): nur Katalogzeilen, Dateien,
//! `.lumen` und `.xmp` bleiben. Bestaetigung je Kachel/Zeile
//! (`image-delete-confirm-{id}`/`image-delete-cancel-{id}`, Web
//! `ImageActions.tsx`), Fokus danach wie Web `Library.tsx` (naechstes Bild,
//! sonst voriges, sonst `library-heading`), Stapel-Dialog „n Bilder aus dem
//! Katalog entfernen?“ und Ordner-Dialog „Ordner „Fotos“ mit … entfernen?“.

use egui::accesskit::Role;
use egui::{Id, RichText, WidgetInfo};
use lumen_catalog::ImageId;

use super::states::format_count_de;
use crate::ui::help::card_frame;
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Fokusziel nach dem Entfernen von `removed` aus `order` (Reihenfolge vor
/// dem Entfernen): naechstes, sonst voriges Bild; `None` = Ueberschrift.
pub fn focus_after_remove(order: &[ImageId], removed: ImageId) -> Option<ImageId> {
    let i = order.iter().position(|x| *x == removed)?;
    order
        .get(i + 1)
        .or_else(|| i.checked_sub(1).and_then(|j| order.get(j)))
        .copied()
}

/// Test-ID des Fokusziels nach dem Entfernen.
pub fn focus_target_after_remove(order: &[ImageId], removed: ImageId) -> String {
    focus_after_remove(order, removed)
        .map_or_else(|| ids::LIBRARY_HEADING.to_owned(), ids::image_delete)
}

/// „1 Bild aus dem Katalog entfernen?“ / „12 Bilder …“.
pub fn remove_selected_text(n: usize) -> String {
    if n == 1 {
        strings::REMOVE_SELECTED_ONE.to_owned()
    } else {
        format!(
            "{}{}",
            format_count_de(n as u64),
            strings::REMOVE_SELECTED_SUFFIX
        )
    }
}

/// Ansage nach dem Entfernen.
pub fn removed_text(n: usize) -> String {
    if n == 1 {
        strings::REMOVED_ONE.to_owned()
    } else {
        format!("{}{}", format_count_de(n as u64), strings::REMOVED_SUFFIX)
    }
}

/// Bestaetigungsdialog: `Some(true)` = entfernen, `Some(false)` = abbrechen.
/// Der Bestaetigen-Knopf bekommt beim ersten Frame den Fokus.
pub fn confirm_dialog(
    ctx: &egui::Context,
    salt: &str,
    text: &str,
    hint: Option<&str>,
    ids: (Option<&str>, &str, &str),
) -> Option<bool> {
    let (dialog_id, confirm_id, cancel_id) = ids;
    let mut out = None;
    let m = egui::Modal::new(Id::unique(("lumen-remove-dialog", salt.to_owned())))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(480.0);
            let r = ui.scope(|ui| {
                ui.label(RichText::new(text).color(theme::STONE_200));
                if let Some(h) = hint {
                    ui.label(RichText::new(h).small().color(theme::STONE_400));
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let ok = ui.button(strings::REMOVE_CONFIRM);
                    a11y::set_test_id(ui.ctx(), ok.id, confirm_id);
                    let erster = ui.memory(|m| m.focused().is_none());
                    if erster {
                        ok.request_focus();
                    }
                    if ok.clicked() {
                        out = Some(true);
                    }
                    let ab = ui.button(strings::REMOVE_CANCEL);
                    a11y::set_test_id(ui.ctx(), ab.id, cancel_id);
                    if ab.clicked() {
                        out = Some(false);
                    }
                });
            });
            let t = text.to_owned();
            r.response
                .widget_info(move || WidgetInfo::labeled(Role::AlertDialog, true, t.as_str()));
            if let Some(d) = dialog_id {
                a11y::set_test_id(ui.ctx(), r.response.id, d);
            }
        });
    if out.is_none() && m.should_close() {
        out = Some(false);
    }
    out
}
