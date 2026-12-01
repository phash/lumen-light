//! Dialog „Über Lumen“ (`builtin.help.about`): Name, Version aus
//! Cargo.toml, Lizenz der App, Schriften (OFL) und LibRaw (LGPL-2.1).
//! Modal wie der Hilfe-Dialog, Esc schliesst ihn ueber `builtin.escape`.

use egui::{Id, RichText};

use super::help::{card_frame, close_button, dialog_body};
use super::ids;
use crate::{strings, theme};

/// Version der App (Cargo.toml).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Zeichnet den Dialog; `true`, wenn er geschlossen werden soll.
pub fn show(ctx: &egui::Context) -> bool {
    let mut zu = false;
    let m = egui::Modal::new(Id::unique("lumen-about"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(460.0);
            dialog_body(ui, strings::ABOUT_TITLE, ids::ABOUT_DIALOG, |ui| {
                ui.heading(RichText::new(strings::APP_NAME).color(theme::STONE_200));
                let version = [strings::ABOUT_VERSION_PREFIX, VERSION].concat();
                ui.label(RichText::new(version).color(theme::STONE_400));
                ui.add_space(8.0);
                for t in [
                    strings::ABOUT_TAGLINE,
                    strings::ABOUT_LICENSE,
                    strings::ABOUT_LIBRAW,
                    strings::ABOUT_FONTS,
                ] {
                    ui.label(RichText::new(t).color(theme::STONE_200));
                }
                ui.add_space(12.0);
                zu |= close_button(ui, ids::ABOUT_CLOSE);
            });
        });
    zu || m.should_close()
}
