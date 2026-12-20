//! Rueckfrage vor „Schärfe prüfen“ (N11, Spec „Schärfe prüfen“): Anzahl und
//! geschaetzte Dauer („480 Bilder, etwa 12 Minuten“), „Starten“ (Fokus) und
//! „Abbrechen“; Esc und Klick daneben wie „Abbrechen“.

use egui::accesskit::Role;
use egui::{Id, RichText, Sense, UiBuilder, WidgetInfo};

use super::help::card_frame;
use super::{a11y, ids};
use crate::library::states::format_count_de;
use crate::{strings, theme};

/// Geschaetzte Zeit je Bild (Pre-Flight F10: Z6III p50 1 495 ms auf testbox,
/// auf 100 ms aufgerundet).
pub const SHARP_EST_MS_PER_IMAGE: u64 = 1_500;

/// Geschaetzte Dauer `ms`: unter 30 s „unter einer Minute“, sonst auf
/// Minuten gerundet (mindestens 1) „etwa eine Minute“ / „etwa {m} Minuten“;
/// ab 120 Minuten auf Stunden gerundet „etwa {h} Stunden“.
pub fn duration_text(ms: u64) -> String {
    if ms < 30_000 {
        return strings::SHARP_CONFIRM_UNDER_MINUTE.to_owned();
    }
    let m = ((ms + 30_000) / 60_000).max(1);
    if m == 1 {
        strings::SHARP_CONFIRM_ONE_MINUTE.to_owned()
    } else if m >= 120 {
        let h = (ms + 1_800_000) / 3_600_000;
        format!(
            "{}{h}{}",
            strings::SHARP_CONFIRM_MINUTES_PREFIX,
            strings::SHARP_CONFIRM_HOURS_SUFFIX
        )
    } else {
        format!(
            "{}{m}{}",
            strings::SHARP_CONFIRM_MINUTES_PREFIX,
            strings::SHARP_CONFIRM_MINUTES_SUFFIX
        )
    }
}

/// „480 Bilder, etwa 12 Minuten“ bzw. „1 Bild, unter einer Minute“; Anzahl
/// mit Tausendertrenner wie die Jobleiste („10 000 Bilder“).
pub fn confirm_text(n: usize) -> String {
    let anzahl = if n == 1 {
        strings::SHARP_ONE_IMAGE.to_owned()
    } else {
        format!(
            "{}{}",
            format_count_de(n as u64),
            strings::SHARP_IMAGES_SUFFIX
        )
    };
    let d = (n as u64).saturating_mul(SHARP_EST_MS_PER_IMAGE);
    format!("{anzahl}{}{}", strings::SHARP_CONFIRM_SEP, duration_text(d))
}

/// Antwort in diesem Frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharpConfirmAction {
    Start,
    Cancel,
}

/// Zeichnet die Rueckfrage fuer `n` Bilder. `focus` = Fokus auf „Starten“
/// legen (wird zurueckgesetzt, sobald er sitzt).
pub fn show(ctx: &egui::Context, n: usize, focus: &mut bool) -> Option<SharpConfirmAction> {
    let mut out = None;
    let text = confirm_text(n);
    let m = egui::Modal::new(Id::unique("lumen-sharp-confirm"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(460.0);
            // Dialog-Knoten mit dem Text als Namen (Anzahl und Dauer).
            let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
                ui.heading(RichText::new(strings::SHARP_CONFIRM_TITLE).color(theme::STONE_200));
                ui.add_space(8.0);
                ui.label(RichText::new(text.as_str()).color(theme::STONE_200));
                ui.add_space(4.0);
                ui.label(RichText::new(strings::SHARP_CONFIRM_HINT).color(theme::STONE_400));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let start = ui.button(strings::SHARP_CONFIRM_START);
                    a11y::set_test_id(ui.ctx(), start.id, ids::SHARP_CONFIRM_START);
                    if *focus {
                        if start.has_focus() {
                            *focus = false;
                        } else {
                            start.request_focus();
                        }
                    }
                    let ab = ui.button(strings::SHARP_CONFIRM_CANCEL);
                    a11y::set_test_id(ui.ctx(), ab.id, ids::SHARP_CONFIRM_CANCEL);
                    if start.clicked() {
                        out = Some(SharpConfirmAction::Start);
                    } else if ab.clicked() {
                        out = Some(SharpConfirmAction::Cancel);
                    }
                });
            });
            let name = text.clone();
            r.response
                .widget_info(|| WidgetInfo::labeled(Role::Dialog, true, &name));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::SHARP_CONFIRM);
        });
    if out.is_none() && m.should_close() {
        out = Some(SharpConfirmAction::Cancel);
    }
    out
}
