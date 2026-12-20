//! Dialog „Über Lumen“ (`builtin.help.about`): Name, Version aus
//! Cargo.toml, Lizenz der App, Schriften (OFL) und LibRaw (LGPL-2.1).
//! Modal wie der Hilfe-Dialog, Esc schliesst ihn ueber `builtin.escape`.

use egui::{Id, RichText};

use super::help::{card_frame, close_button, dialog_body};
use super::{a11y, ids};
use crate::{strings, theme};

/// Version der App (Cargo.toml).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Repo der Quellen (AGPL-Angebot); Tag je Release `v<VERSION>`.
pub const SOURCE_REPO: &str = "https://github.com/phash/lumen-light";

/// Ziel des Quellcode-Links: das Tag der laufenden Version.
pub fn source_url() -> String {
    format!("{SOURCE_REPO}/tree/v{VERSION}")
}

/// Ergebnis eines Frames des Dialogs.
#[derive(Debug, Default, Clone, Copy)]
pub struct AboutOutput {
    pub close: bool,
    /// Quellcode-Link angeklickt; die App oeffnet ihn ueber den Browser-Port.
    pub open_source: bool,
}

/// Zeichnet den Dialog.
pub fn show(ctx: &egui::Context) -> AboutOutput {
    let mut out = AboutOutput::default();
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
                let text = [
                    strings::ABOUT_SOURCE_PREFIX,
                    VERSION,
                    strings::ABOUT_SOURCE_SUFFIX,
                ]
                .concat();
                // Kein `Hyperlink`: der oeffnet selbst per `ctx.open_url`.
                let link = ui.add(egui::Link::new(text));
                a11y::set_test_id(ui.ctx(), link.id, ids::ABOUT_SOURCE);
                out.open_source |= link.clicked();
                ui.add_space(12.0);
                out.close |= close_button(ui, ids::ABOUT_CLOSE);
            });
        });
    out.close |= m.should_close();
    out
}
