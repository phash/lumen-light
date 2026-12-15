//! Vergleich zweier ausgewaehlter Bilder (Spec N7 „Vergleich“, Port von
//! `library/CompareView.tsx`): Vollbild-Dialog `compare` mit Kopfzeile
//! („Vergleich“, Schliessen) und zwei Bildern nebeneinander, unter
//! `COMPARE_STACK_BELOW_PT` Punkten Fensterbreite untereinander (Web `sm`).
//! Je Bild eine Gruppe `compare-<id>` mit Bild bzw. Platzhalter, Abzeichen
//! „Vorschau veraltet“, Sternen (ohne „Keine Sterne“), Markierung (ohne
//! „Keine“), Farblabel und „Bearbeiten“. Kein Zoom, keine Einzeltasten; die
//! Ansage-Region `library-announce` liegt im Dialog. `show` zeichnet nur und
//! gibt Aktionen an `logic()` zurueck.
//!
//! Das Bild eines Feldes zeichnet `pane_image` aus der Textur seines
//! Render-Platzes (`Loupe(0)` links/oben, `Loupe(1)` rechts/unten), darueber
//! das Schaerfe-Overlay des Platzes (Task 7c, Knopf `compare-sharpness`,
//! Legende `compare-sharpness-legend` bei Heatmap).

use egui::accesskit::Role;
use egui::{Align, Color32, Id, Layout, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use lumen_catalog::ImageId;
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMeta};

use crate::library::meta_controls::{self, PickerState};
use crate::library::tile_widgets::{self, Spec};
use crate::loupe::sharpness::{self, SharpnessView};
use crate::loupe::ui::fit_rect;
use crate::ui::{a11y, announce, ids};
use crate::{strings, theme};

/// Unter dieser Fensterbreite (logische Punkte) stehen die Bilder
/// untereinander (Web-Umbruch `sm` = 640 px).
pub const COMPARE_STACK_BELOW_PT: f32 = 640.0;

/// Hoehe der Kopfzeile.
const HEAD_H: f32 = 32.0;
/// Hoehe der Knoepfe.
const BTN_H: f32 = 24.0;
/// Abstand zwischen den Bildern (Web `gap-2` bzw. `sm:gap-4`).
const GAP_NARROW: f32 = 8.0;
const GAP_WIDE: f32 = 16.0;
/// Hoehe der Leiste unter dem Bild (zwei Zeilen, falls sie umbricht).
const BAR_H: f32 = 56.0;

/// Stehen die Bilder bei dieser Breite untereinander?
pub fn stacked(width: f32) -> bool {
    width < COMPARE_STACK_BELOW_PT
}

/// Ein Bild des Vergleichs (aus `logic()` vorbereitet).
pub struct PaneModel {
    pub id: ImageId,
    pub file_name: String,
    /// Live-Bild bzw. Sofortbild samt Groesse.
    pub image: Option<(egui::TextureId, [u32; 2])>,
    pub stale: bool,
    /// Text von `compare-<id>-placeholder`, wenn kein Bild da ist.
    pub placeholder: String,
    /// Hinweis „Datei fehlt …“ bzw. „Laufwerk nicht verbunden“.
    pub hint: Option<&'static str>,
    /// Meta aus der Zeile; `None` solange die Zeile fehlt.
    pub meta: Option<ImageMeta>,
    /// `compare-<id>-edit` aus; Titel = Grund.
    pub edit_off: Option<&'static str>,
    /// Schaerfe-Overlay ueber dem Live-Bild.
    pub overlay: Option<egui::TextureId>,
}

/// Was der Vergleich zeigt.
pub struct CompareModel<'a> {
    /// Anzeige-Reihenfolge: links bzw. oben zuerst.
    pub panes: [PaneModel; 2],
    pub announce: &'a str,
    /// Fokus auf `compare-close`, bis er dort ist.
    pub focus_close: bool,
    /// Schaerfe-Anzeige (derselbe Zustand wie in der Lupe).
    pub sharpness: SharpnessView,
}

/// Aktion aus dem Frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CompareAction {
    Close,
    Edit(ImageId),
    Rate(ImageId, u8),
    Flag(ImageId, ImageFlag),
    Label(ImageId, Option<ColorLabel>),
    /// Knopf `compare-sharpness`.
    SharpnessCycle,
}

/// Ergebnis eines Frames.
#[derive(Default)]
pub struct CompareOut {
    pub actions: Vec<CompareAction>,
    /// `compare-close` hat den Fokus bekommen.
    pub focused: bool,
    /// Lange Kante der groessten Bildflaeche in Geraetepixeln (Groesse der
    /// Vorschaubilder aus dem Cache).
    pub pane_px: u32,
}

/// Zeichnet den Vergleich als Vollbild-Modal; kein Schliessen per
/// Hintergrund, Esc laeuft ueber `builtin.escape`.
pub fn show(
    ctx: &egui::Context,
    m: &CompareModel<'_>,
    pickers: &mut [PickerState; 2],
) -> CompareOut {
    let mut out = CompareOut::default();
    let flaeche = ctx.content_rect().shrink(8.0);
    let breit = !stacked(ctx.content_rect().width());
    egui::Modal::new(Id::unique("lumen-compare"))
        .frame(
            egui::Frame::new()
                .fill(theme::STONE_950)
                .inner_margin(egui::Margin::same(8)),
        )
        .show(ctx, |ui| {
            let innen = flaeche.shrink(8.0);
            ui.set_min_size(innen.size());
            ui.set_max_size(innen.size());
            let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
                inhalt(ui, m, pickers, breit, &mut out);
            });
            r.response
                .widget_info(|| WidgetInfo::labeled(Role::Dialog, true, strings::COMPARE_TITLE));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::COMPARE);
            ui.ctx()
                .accesskit_node_builder(r.response.id, egui::accesskit::Node::set_modal);
        });
    out
}

fn inhalt(
    ui: &mut Ui,
    m: &CompareModel<'_>,
    pickers: &mut [PickerState; 2],
    breit: bool,
    out: &mut CompareOut,
) {
    let ganz = ui.max_rect();
    let karte = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
        kopf(ui, ganz.width(), m, out);
        // Zwei Felder: Spalten ab 640 Punkten, sonst Zeilen.
        let rest = Rect::from_min_max(ui.cursor().min, ganz.max);
        let gap = if breit { GAP_WIDE } else { GAP_NARROW };
        let felder = if breit {
            let w = ((rest.width() - gap) / 2.0).max(1.0);
            [
                Rect::from_min_size(rest.min, vec2(w, rest.height())),
                Rect::from_min_size(
                    pos2(rest.min.x + w + gap, rest.min.y),
                    vec2(w, rest.height()),
                ),
            ]
        } else {
            let h = ((rest.height() - gap) / 2.0).max(1.0);
            [
                Rect::from_min_size(rest.min, vec2(rest.width(), h)),
                Rect::from_min_size(
                    pos2(rest.min.x, rest.min.y + h + gap),
                    vec2(rest.width(), h),
                ),
            ]
        };
        let ppp = ui.ctx().pixels_per_point();
        for ((p, rect), picker) in m.panes.iter().zip(felder).zip(pickers.iter_mut()) {
            let bild_h = (rect.height() - BAR_H).max(1.0);
            let lang = rect.width().max(bild_h) * ppp;
            out.pane_px = out.pane_px.max(lang.round() as u32);
            feld(ui, rect, p, picker, out);
        }
        // Legende einmal, unten rechts in der Bildflaeche des zweiten Feldes.
        if m.sharpness == SharpnessView::Heatmap {
            let r = felder[1];
            let bild = Rect::from_min_size(r.min, vec2(r.width(), (r.height() - BAR_H).max(1.0)));
            sharpness::legend(ui, bild, ids::COMPARE_SHARPNESS_LEGEND);
        }
        ui.advance_cursor_after_rect(rest);
        // Ansage-Region im Dialog (Spec „Ansage-Region“).
        announce::show_library(ui, ganz, m.announce);
    });
    karte
        .response
        .widget_info(|| WidgetInfo::labeled(Role::Group, true, ""));
    a11y::set_test_id(ui.ctx(), karte.response.id, ids::COMPARE_DIALOG);
}

/// Kopfzeile: Titel `compare-title`, Schliessen `compare-close`.
fn kopf(ui: &mut Ui, breite: f32, m: &CompareModel<'_>, out: &mut CompareOut) {
    let focus_close = m.focus_close;
    ui.allocate_ui_with_layout(
        vec2(breite, HEAD_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            let t = ui.label(egui::RichText::new(strings::COMPARE_TITLE).color(theme::STONE_200));
            a11y::set_test_id(ui.ctx(), t.id, ids::COMPARE_TITLE);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let spec = Spec {
                    test_id: ids::COMPARE_CLOSE,
                    label: strings::COMPARE_CLOSE,
                    tooltip: Some(strings::COMPARE_CLOSE_TOOLTIP),
                    pressed: None,
                    expanded: None,
                    focusable: true,
                };
                let r = tile_widgets::glyph_button(
                    ui,
                    BTN_H,
                    strings::LOUPE_CLOSE_GLYPH,
                    |h| {
                        if h {
                            theme::STONE_200
                        } else {
                            theme::STONE_400
                        }
                    },
                    &spec,
                );
                if focus_close {
                    if r.has_focus() {
                        out.focused = true;
                    } else {
                        ui.memory_mut(|mem| mem.request_focus(r.id));
                        ui.ctx().request_repaint();
                    }
                }
                if r.clicked() {
                    out.actions.push(CompareAction::Close);
                }
                if sharpness::button(ui, ids::COMPARE_SHARPNESS, m.sharpness) {
                    out.actions.push(CompareAction::SharpnessCycle);
                }
            });
        },
    );
}

/// Ein Feld: Gruppe `compare-<id>` (Name = Dateiname) mit Bildflaeche oben
/// und Leiste (Dateiname, Steuerung) unten.
fn feld(ui: &mut Ui, rect: Rect, p: &PaneModel, picker: &mut PickerState, out: &mut CompareOut) {
    let test_id = ids::compare_pane(p.id);
    let r = ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect)
            .id_salt(("lumen-compare-pane", p.id.0))
            .layout(Layout::top_down(Align::Min))
            .sense(Sense::hover()),
        |kind| feld_inhalt(kind, rect, p, &test_id, picker, out),
    );
    let n = p.file_name.clone();
    r.response
        .widget_info(move || WidgetInfo::labeled(Role::Group, true, n.as_str()));
    a11y::set_test_id(ui.ctx(), r.response.id, &test_id);
}

fn feld_inhalt(
    kind: &mut Ui,
    rect: Rect,
    p: &PaneModel,
    prefix: &str,
    picker: &mut PickerState,
    out: &mut CompareOut,
) {
    kind.painter()
        .rect_stroke(rect, 0, (1.0, theme::STONE_800), egui::StrokeKind::Inside);
    let bild = Rect::from_min_max(
        rect.min,
        pos2(rect.max.x, (rect.max.y - BAR_H).max(rect.min.y)),
    );
    kind.painter()
        .rect_filled(bild.shrink(1.0), 0, Color32::from_black_alpha(100));
    pane_image(kind, bild.shrink(8.0), p);
    // Abzeichen und Hinweis oben links.
    if p.stale || p.hint.is_some() {
        let mut oben = kind.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    bild.left_top() + vec2(8.0, 8.0),
                    vec2((bild.width() - 16.0).max(1.0), 24.0),
                ))
                .layout(Layout::left_to_right(Align::Center)),
        );
        if p.stale {
            let r = oben.label(egui::RichText::new(strings::BADGE_STALE).color(theme::AMBER_300));
            a11y::set_test_id(oben.ctx(), r.id, &ids::compare_stale(p.id));
            r.on_hover_text(strings::LOUPE_STALE_TITLE);
        }
        if let Some(h) = p.hint {
            oben.label(egui::RichText::new(h).color(theme::AMBER_300));
        }
    }
    // Leiste: Dateiname, Sterne, Markierung, Label, Bearbeiten.
    let leiste = Rect::from_min_max(
        pos2(rect.min.x + 12.0, bild.max.y + 4.0),
        rect.max - vec2(12.0, 4.0),
    );
    let mut unten = kind.new_child(
        UiBuilder::new()
            .max_rect(leiste)
            .layout(Layout::left_to_right(Align::Center).with_main_wrap(true)),
    );
    unten.label(egui::RichText::new(&p.file_name).color(theme::STONE_200));
    unten.add_space(12.0);
    let meta = p.meta.unwrap_or_default();
    if let Some(v) = meta_controls::star_rating(&mut unten, prefix, Some(meta.rating), false, true)
    {
        out.actions.push(CompareAction::Rate(p.id, v));
    }
    unten.add_space(12.0);
    if let Some(f) = meta_controls::flag_buttons(&mut unten, prefix, Some(meta.flag), false, true) {
        out.actions.push(CompareAction::Flag(p.id, f));
    }
    unten.add_space(12.0);
    if let Some(l) =
        meta_controls::color_label_picker(&mut unten, prefix, Some(meta.color_label), true, picker)
    {
        out.actions.push(CompareAction::Label(p.id, l));
    }
    unten.add_space(12.0);
    let edit_id = ids::compare_edit(p.id);
    let name = format!(
        "{}{}{}",
        strings::QUOTE_OPEN,
        p.file_name,
        strings::IMAGE_EDIT_NAME_SUFFIX
    );
    let spec = Spec {
        test_id: &edit_id,
        label: &name,
        tooltip: p.edit_off,
        pressed: None,
        expanded: None,
        focusable: true,
    };
    let an = p.edit_off.is_none();
    let r = unten
        .add_enabled_ui(an, |ui| {
            tile_widgets::text_button(ui, BTN_H, strings::IMAGE_EDIT_COMPACT, &spec)
        })
        .inner;
    if r.clicked() && an {
        out.actions.push(CompareAction::Edit(p.id));
    }
}

/// Bild des Feldes, eingepasst und zentriert (egui skaliert die
/// Proxy-Ausgabe), darueber das Schaerfe-Overlay des Platzes; ohne Bild der
/// Platzhalter.
fn pane_image(ui: &mut Ui, area: Rect, p: &PaneModel) {
    match p.image {
        Some((tex, size)) => {
            let rect = fit_rect(area, size);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(tex, rect, uv, Color32::WHITE);
            if let Some(ov) = p.overlay {
                sharpness::paint_overlay(ui, area, ov, rect, uv);
            }
            let r = ui.interact(
                rect,
                Id::unique(("lumen-compare-image", p.id.0)),
                Sense::hover(),
            );
            let name = p.file_name.clone();
            r.widget_info(move || WidgetInfo::labeled(Role::Image, true, name.as_str()));
            a11y::set_test_id(ui.ctx(), r.id, &ids::compare_image(p.id));
        }
        None => {
            let mut kind = ui.new_child(
                UiBuilder::new()
                    .max_rect(area)
                    .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
            );
            let r = kind.label(egui::RichText::new(&p.placeholder).color(theme::STONE_400));
            a11y::set_test_id(kind.ctx(), r.id, &ids::compare_placeholder(p.id));
        }
    }
}
