//! Banner und Anzeigen (Spec „Banner und Anzeigen“): oben mittig gestapelt,
//! hoechstens eins je Art; Kamera oben rechts, Positionszeile oben links,
//! Speicherstatus unten links ueber der Werkzeugleiste (nur bei Fehler).
//!
//! AccessKit: jedes Banner ist eine Live-Region, Fehler `Assertive`, alle
//! anderen und der Speicherstatus `Polite` (Spec „Barrierefreiheit“).

use egui::accesskit::Live;
use egui::{
    Align, Frame, Label, Layout, Margin, Rect, RichText, Spinner, Stroke, Ui, UiBuilder, pos2,
};

use super::{a11y, ids, toolbar};
use crate::session::{Banner, BannerKind};
use crate::{strings, theme};

/// Hoechstbreite eines Banners.
const MAX_WIDTH: f32 = 640.0;
/// Abstand zum Viewport-Rand.
const EDGE: f32 = 12.0;

/// Test-ID des Banner-Textes je Art.
pub fn test_id(k: BannerKind) -> &'static str {
    match k {
        BannerKind::Error | BannerKind::DialogMissing | BannerKind::CatalogWrite => {
            ids::EDITOR_ERROR
        }
        BannerKind::Decoding => ids::EDITOR_DECODING,
        BannerKind::CameraInfo => ids::EDITOR_CAMERA_INFO,
        BannerKind::He => ids::EDITOR_HE_NOTICE,
        BannerKind::Sidecar => ids::EDITOR_SIDECAR_NOTICE,
        BannerKind::Restart => ids::EDITOR_RESTART_NOTICE,
        BannerKind::Software => ids::EDITOR_SOFTWARE_NOTICE,
        BannerKind::CatalogAddFolder => ids::CATALOG_ADD_FOLDER_BANNER,
        BannerKind::VolumeOffline => ids::LIBRARY_BANNER,
        BannerKind::Settings => ids::EDITOR_SETTINGS_NOTICE,
        BannerKind::Suggestion => ids::PRESET_SUGGESTION,
        BannerKind::Conflict => ids::EDITOR_CONFLICT_NOTICE,
        BannerKind::Update => ids::UPDATE_BANNER,
    }
}

/// Fehler-Arten (rot, `Assertive`).
pub fn is_error(k: BannerKind) -> bool {
    matches!(
        k,
        BannerKind::Error | BannerKind::DialogMissing | BannerKind::CatalogWrite
    )
}

/// Live-Region je Art.
pub fn live(k: BannerKind) -> Live {
    if is_error(k) {
        Live::Assertive
    } else {
        Live::Polite
    }
}

/// Was gezeigt wird.
#[derive(Clone, Copy, Debug)]
pub struct BannerView<'a> {
    pub banners: &'a [Banner],
    /// Speicherstatus „Nicht gespeichert …“ zeigen.
    pub save_failed: bool,
    /// Positionszeile; leer = keine.
    pub position: &'a str,
    /// Die Werkzeugleiste ist sichtbar (Speicherstatus liegt darueber).
    pub toolbar: bool,
}

/// Ergebnis eines Frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BannerOutput {
    /// ✕ eines schliessbaren Banners.
    pub dismiss: Option<BannerKind>,
    /// Knopf eines Banners (Befehls-ID).
    pub command: Option<&'static str>,
}

/// Text als Label mit Test-ID und Live-Region.
fn text_node(ui: &mut Ui, text: RichText, test_id: &str, live: Live) {
    let r = ui.add(Label::new(text).wrap());
    a11y::set_test_id(ui.ctx(), r.id, test_id);
    a11y::set_live(ui.ctx(), r.id, live);
}

fn one(ui: &mut Ui, b: &Banner, out: &mut BannerOutput) {
    super::pointer_shield(ui, |ui| one_frame(ui, b, out));
}

fn one_frame(ui: &mut Ui, b: &Banner, out: &mut BannerOutput) {
    let fehler = is_error(b.kind);
    let (fill, rand, farbe) = if fehler {
        (
            theme::RED_950.gamma_multiply(0.85),
            theme::RED_500,
            theme::RED_300,
        )
    } else {
        (
            theme::STONE_900.gamma_multiply(0.9),
            theme::STONE_700,
            theme::STONE_200,
        )
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, rand))
        .corner_radius(4)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            // Nie breiter als der Viewport (Mindestfenster mit Seitenleiste:
            // 640 px); passen die Knoepfe nicht neben den Text, brechen sie
            // in die naechste Zeile um.
            ui.set_max_width(MAX_WIDTH.min(ui.available_width()));
            ui.horizontal_wrapped(|ui| {
                if b.kind == BannerKind::Decoding {
                    ui.add(Spinner::new().size(14.0).color(theme::AMBER));
                }
                text_node(
                    ui,
                    RichText::new(&b.text).color(farbe),
                    test_id(b.kind),
                    live(b.kind),
                );
                for a in &b.actions {
                    let k = ui.button(a.label);
                    a11y::set_test_id(ui.ctx(), k.id, a.test_id);
                    if k.clicked() {
                        out.command = out.command.or(Some(a.command));
                    }
                }
                if b.closable {
                    // Smart-Suggestion: eigener Name und eigene Test-ID
                    // (`EditorBanners.tsx:72`).
                    let name = if b.kind == BannerKind::Suggestion {
                        strings::SUGGESTION_DISMISS
                    } else {
                        strings::BANNER_DISMISS_LABEL
                    };
                    let k = ui
                        .add(egui::Button::new(strings::BANNER_DISMISS).frame(false))
                        .on_hover_text(name);
                    k.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, name)
                    });
                    if fehler {
                        a11y::set_test_id(ui.ctx(), k.id, ids::EDITOR_ERROR_DISMISS);
                    } else if b.kind == BannerKind::Suggestion {
                        a11y::set_test_id(ui.ctx(), k.id, ids::PRESET_SUGGESTION_DISMISS);
                    }
                    if k.clicked() {
                        out.dismiss = Some(b.kind);
                    }
                }
            });
        });
}

/// Zeichnet Banner, Kamera, Positionszeile und Speicherstatus in `area`
/// (Viewport). Spaeter gezeichnet als das Bild: die Knoepfe bekommen den
/// Klick vor dem Viewport.
pub fn show(ui: &mut Ui, area: Rect, v: &BannerView<'_>) -> BannerOutput {
    let mut out = BannerOutput::default();
    let innen = area.shrink(EDGE);
    if !innen.is_positive() {
        return out;
    }
    // Oben mittig: alle Banner ausser Kamera.
    let mut mitte = ui.new_child(
        UiBuilder::new()
            .max_rect(innen)
            .layout(Layout::top_down(Align::Center)),
    );
    mitte.spacing_mut().item_spacing.y = 6.0;
    for b in v
        .banners
        .iter()
        .filter(|b| b.kind != BannerKind::CameraInfo)
    {
        one(&mut mitte, b, &mut out);
    }
    // Oben rechts: Kamera.
    if let Some(b) = v.banners.iter().find(|b| b.kind == BannerKind::CameraInfo) {
        let mut rechts = ui.new_child(
            UiBuilder::new()
                .max_rect(innen)
                .layout(Layout::right_to_left(Align::Min)),
        );
        text_node(
            &mut rechts,
            RichText::new(&b.text).small().color(theme::STONE_400),
            test_id(b.kind),
            live(b.kind),
        );
    }
    // Oben links: Positionszeile.
    if !v.position.is_empty() {
        let mut links = ui.new_child(
            UiBuilder::new()
                .max_rect(innen)
                .layout(Layout::left_to_right(Align::Min)),
        );
        let r = links.label(RichText::new(v.position).small().color(theme::STONE_400));
        a11y::set_test_id(links.ctx(), r.id, ids::EDITOR_FOLDER_POSITION);
    }
    // Unten links ueber der Werkzeugleiste: Speicherstatus nur bei Fehler.
    if v.save_failed {
        let unten = if v.toolbar {
            area.bottom() - toolbar::MARGIN - toolbar::HEIGHT - 8.0
        } else {
            innen.bottom()
        };
        let feld = Rect::from_min_max(
            pos2(area.left() + toolbar::MARGIN, innen.top()),
            pos2(innen.right(), unten.max(innen.top())),
        );
        let mut status = ui.new_child(
            UiBuilder::new()
                .max_rect(feld)
                .layout(Layout::bottom_up(Align::Min)),
        );
        super::pointer_shield(&mut status, |ui| {
            Frame::new()
                .fill(theme::STONE_900.gamma_multiply(0.9))
                .stroke(Stroke::new(1.0, theme::RED_500))
                .corner_radius(4)
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    text_node(
                        ui,
                        RichText::new(strings::AUTOSAVE_FAILED)
                            .small()
                            .color(theme::RED_300),
                        ids::AUTOSAVE_STATUS,
                        Live::Polite,
                    );
                });
        });
    }
    out
}

/// Ein Hinweis der Bibliothek (N6, `library-banner`) unten mittig in `area`
/// (ueber dem Raster gezeichnet).
pub fn show_library(ui: &mut Ui, area: Rect, b: &Banner) -> BannerOutput {
    let mut out = BannerOutput::default();
    let innen = area.shrink(EDGE);
    if !innen.is_positive() {
        return out;
    }
    // Unten mittig: verdeckt nie die erste Rasterzeile (Kacheln bleiben
    // klickbar, waehrend der Hinweis steht).
    let mut unten = ui.new_child(
        UiBuilder::new()
            .max_rect(innen)
            .layout(Layout::bottom_up(Align::Center)),
    );
    one(&mut unten, b, &mut out);
    out
}
