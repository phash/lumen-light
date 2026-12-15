//! Zeichnen der Lupe (Spec „Lupe“, Layout): Kopfzeile mit Dateiname,
//! Abzeichen, Position und Schliessen; Bildflaeche mit Blaetterknoepfen;
//! Leiste „Bild bewerten“. `show` zeichnet nur und gibt Aktionen zurueck,
//! die `logic()` ausfuehrt.

use egui::accesskit::Role;
use egui::{
    Align, Align2, Color32, FontId, Id, Layout, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMeta};

use crate::library::meta_controls::{self, PickerState};
use crate::library::tile_widgets::{self, Spec};
use crate::ui::{a11y, announce, ids};
use crate::{strings, theme};

use super::{SWIPE_GAP_S, SWIPE_MIN_PX};

/// Hoehe der Kopfzeile.
const HEAD_H: f32 = 32.0;
/// Hoehe der Leiste unten.
const BAR_H: f32 = 64.0;
/// Hoehe der Knoepfe in Kopfzeile und Leiste.
const BTN_H: f32 = 24.0;
/// Kante der Blaetterknoepfe.
const NAV_EDGE: f32 = 40.0;

/// Was die Lupe zeigt (aus `logic()` vorbereitet).
pub struct LoupeModel<'a> {
    /// Dateiname (sichtbar, `loupe-title`).
    pub file_name: String,
    /// „i / n“.
    pub position: String,
    /// Live-Bild bzw. Sofortbild samt Groesse.
    pub image: Option<(egui::TextureId, [u32; 2])>,
    pub stale: bool,
    pub sidecar: Option<&'static str>,
    /// Hinweis „Datei fehlt …“ bzw. „Laufwerk nicht verbunden“.
    pub hint: Option<&'static str>,
    /// Text von `loupe-placeholder`, wenn kein Bild da ist.
    pub placeholder: String,
    pub at_start: bool,
    pub at_end: bool,
    /// Meta des Bildes (aus der Zeile), `None` solange die Zeile fehlt.
    pub meta: Option<ImageMeta>,
    /// `loupe-edit` an; sonst `edit_off` als Titel.
    pub edit_off: Option<&'static str>,
    pub auto_advance: bool,
    pub announce: &'a str,
    pub focus_close: bool,
}

/// Aktion aus dem Frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoupeAction {
    Close,
    Prev,
    Next,
    Edit,
    AutoAdvance(bool),
    Rate(u8),
    Flag(ImageFlag),
    Label(Option<ColorLabel>),
}

/// Ergebnis eines Frames.
#[derive(Default)]
pub struct LoupeOut {
    pub actions: Vec<LoupeAction>,
    /// `loupe-close` hat den Fokus bekommen.
    pub focused: bool,
}

/// Rechteck des Bildes `size`, eingepasst und zentriert in `area`.
pub fn fit_rect(area: Rect, size: [u32; 2]) -> Rect {
    let (w, h) = (size[0].max(1) as f32, size[1].max(1) as f32);
    let s = (area.width() / w).min(area.height() / h);
    Rect::from_center_size(area.center(), vec2(w * s, h * s))
}

/// Knopf mit Text, Name und Test-ID; `off` = AccessKit `disabled`, bleibt
/// aber fokussierbar (Spec „Blätterknöpfe“).
fn nav_button(ui: &mut Ui, rect: Rect, test_id: &str, glyph: &str, name: &str, off: bool) -> bool {
    let spec = Spec {
        test_id,
        label: name,
        tooltip: Some(name),
        pressed: None,
        expanded: None,
        focusable: true,
    };
    let r = tile_widgets::interact(ui, rect, &spec);
    if off {
        ui.ctx()
            .accesskit_node_builder(r.id, egui::accesskit::Node::set_disabled);
    }
    let farbe = match (off, r.hovered()) {
        (true, _) => theme::STONE_700,
        (false, true) => theme::STONE_200,
        (false, false) => theme::STONE_400,
    };
    ui.painter()
        .rect_filled(rect, 4, Color32::from_black_alpha(120));
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(28.0),
        farbe,
    );
    if r.clicked() {
        // Fokus bleibt auf dem Knopf, auch am Rand (Spec „Blätterknöpfe“).
        r.request_focus();
    }
    r.clicked() && !off
}

/// Beschriftung mit Test-ID (Rolle Label).
fn label(ui: &mut Ui, test_id: &str, text: &str, color: Color32) -> egui::Response {
    let r = ui.label(egui::RichText::new(text).color(color));
    a11y::set_test_id(ui.ctx(), r.id, test_id);
    r
}

/// Wischen auf Touchpad (Scrollen in Punkten, nicht vom Rad) bzw.
/// Touchscreen und Maus (Ziehen auf dem Bild): mindestens 50 px, |dx| >= |dy|,
/// links = weiter. Das Mausrad blaettert nicht.
fn swipe(ui: &Ui, bereich: Rect, acc: &mut ([f32; 2], f64)) -> Option<LoupeAction> {
    let schritt = |d: egui::Vec2| {
        (d.x.abs() >= SWIPE_MIN_PX && d.x.abs() >= d.y.abs()).then_some(if d.x < 0.0 {
            LoupeAction::Next
        } else {
            LoupeAction::Prev
        })
    };
    // Ziehen: Startpunkt beim Druecken auf der Bildflaeche merken (auch ueber
    // Knoepfen und Texten darin), beim Loslassen auswerten.
    let start_id = Id::unique("lumen-loupe-swipe-start");
    let (gedrueckt, losgelassen, pos) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
            i.pointer.latest_pos(),
        )
    });
    if gedrueckt && let Some(p) = pos.filter(|p| bereich.contains(*p)) {
        ui.ctx().data_mut(|d| d.insert_temp(start_id, p));
    }
    if losgelassen {
        let start: Option<egui::Pos2> = ui.ctx().data_mut(|d| d.remove_temp(start_id));
        if let Some(a) = start.zip(pos).map(|(a, b)| b - a).and_then(schritt) {
            return Some(a);
        }
    }
    let (summe, zeit) = ui.input(|i| {
        let mut s = vec2(0.0, 0.0);
        for e in &i.events {
            if let egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta,
                modifiers,
                source,
                ..
            } = e
                && *source != egui::MouseWheelSource::Wheel
                && !modifiers.any()
            {
                s += *delta;
            }
        }
        (s, i.time)
    });
    if summe == vec2(0.0, 0.0) || !ui.rect_contains_pointer(bereich) {
        return None;
    }
    if zeit - acc.1 > SWIPE_GAP_S {
        acc.0 = [0.0, 0.0];
    }
    acc.1 = zeit;
    acc.0 = [acc.0[0] + summe.x, acc.0[1] + summe.y];
    let a = schritt(vec2(acc.0[0], acc.0[1]));
    if a.is_some() {
        // Ein Wischer blaettert einmal: bis zur naechsten Pause sperrt die
        // unendliche y-Summe jede weitere Auswertung.
        acc.0 = [0.0, f32::INFINITY];
    }
    a
}

/// Zeichnet die Lupe als Vollbild-Modal. Kein Klick neben die Karte
/// schliesst sie; Esc laeuft ueber `builtin.escape`.
pub fn show(
    ctx: &egui::Context,
    m: &LoupeModel<'_>,
    picker: &mut PickerState,
    swipe_acc: &mut ([f32; 2], f64),
) -> LoupeOut {
    let mut out = LoupeOut::default();
    let flaeche = ctx.content_rect().shrink(8.0);
    let titel = format!("{}{}", strings::LOUPE_TITLE_PREFIX, m.file_name);
    egui::Modal::new(Id::unique("lumen-loupe"))
        .frame(
            egui::Frame::new()
                .fill(theme::STONE_950)
                .inner_margin(egui::Margin::same(8)),
        )
        .show(ctx, |ui| {
            let innen = flaeche.shrink(8.0);
            ui.set_min_size(innen.size());
            ui.set_max_size(innen.size());
            let t = titel.clone();
            let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
                inhalt(ui, m, picker, swipe_acc, &mut out);
            });
            r.response
                .widget_info(move || WidgetInfo::labeled(Role::Dialog, true, t.as_str()));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::LOUPE);
            ui.ctx()
                .accesskit_node_builder(r.response.id, egui::accesskit::Node::set_modal);
        });
    out
}

fn inhalt(
    ui: &mut Ui,
    m: &LoupeModel<'_>,
    picker: &mut PickerState,
    swipe_acc: &mut ([f32; 2], f64),
    out: &mut LoupeOut,
) {
    let ganz = ui.max_rect();
    let karte = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
        // Kopfzeile.
        ui.allocate_ui_with_layout(
            vec2(ganz.width(), HEAD_H),
            Layout::left_to_right(Align::Center),
            |ui| {
                label(ui, ids::LOUPE_TITLE, &m.file_name, theme::STONE_200);
                if m.stale {
                    let r = label(ui, ids::LOUPE_STALE, strings::BADGE_STALE, theme::AMBER_300);
                    r.on_hover_text(strings::LOUPE_STALE_TITLE);
                }
                if let Some(s) = m.sidecar {
                    label(ui, ids::LOUPE_SIDECAR, s, theme::AMBER_300);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let spec = Spec {
                        test_id: ids::LOUPE_CLOSE,
                        label: strings::LOUPE_CLOSE,
                        tooltip: Some(strings::LOUPE_CLOSE),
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
                    if m.focus_close {
                        if r.has_focus() {
                            out.focused = true;
                        } else {
                            ui.memory_mut(|mem| mem.request_focus(r.id));
                            ui.ctx().request_repaint();
                        }
                    }
                    if r.clicked() {
                        out.actions.push(LoupeAction::Close);
                    }
                    label(ui, ids::LOUPE_POSITION, &m.position, theme::STONE_400);
                });
            },
        );
        // Bildflaeche.
        let hoehe = (ui.available_height() - BAR_H).max(40.0);
        let (bereich, _) = ui.allocate_exact_size(vec2(ganz.width(), hoehe), Sense::hover());
        match m.image {
            Some((tex, size)) => {
                let rect = fit_rect(bereich, size);
                ui.painter().image(
                    tex,
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                let r = ui.interact(rect, Id::unique("lumen-loupe-image"), Sense::hover());
                let name = m.file_name.clone();
                r.widget_info(move || WidgetInfo::labeled(Role::Image, true, name.as_str()));
                a11y::set_test_id(ui.ctx(), r.id, ids::LOUPE_IMAGE);
            }
            None => {
                let mut kind = ui.new_child(
                    UiBuilder::new()
                        .max_rect(bereich)
                        .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                );
                label(
                    &mut kind,
                    ids::LOUPE_PLACEHOLDER,
                    &m.placeholder,
                    theme::STONE_400,
                );
            }
        }
        if let Some(h) = m.hint {
            let mut kind = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(
                        bereich.left_top() + vec2(8.0, 8.0),
                        vec2(bereich.width() - 16.0, 24.0),
                    ))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            egui::Frame::new()
                .fill(theme::STONE_900)
                .inner_margin(egui::Margin::symmetric(6, 2))
                .show(&mut kind, |ui| {
                    ui.label(egui::RichText::new(h).color(theme::AMBER_300));
                });
        }
        let mitte = bereich.center().y;
        let links = Rect::from_center_size(
            pos2(bereich.left() + NAV_EDGE / 2.0 + 4.0, mitte),
            vec2(NAV_EDGE, NAV_EDGE * 1.5),
        );
        let rechts = Rect::from_center_size(
            pos2(bereich.right() - NAV_EDGE / 2.0 - 4.0, mitte),
            vec2(NAV_EDGE, NAV_EDGE * 1.5),
        );
        if nav_button(
            ui,
            links,
            ids::LOUPE_PREV,
            strings::LOUPE_PREV_GLYPH,
            strings::LOUPE_PREV,
            m.at_start,
        ) {
            out.actions.push(LoupeAction::Prev);
        }
        if nav_button(
            ui,
            rechts,
            ids::LOUPE_NEXT,
            strings::LOUPE_NEXT_GLYPH,
            strings::LOUPE_NEXT,
            m.at_end,
        ) {
            out.actions.push(LoupeAction::Next);
        }
        if let Some(a) = swipe(ui, bereich, swipe_acc) {
            out.actions.push(a);
        }
        // Leiste „Bild bewerten“.
        let leiste = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
            ui.horizontal(|ui| {
                let meta = m.meta.unwrap_or_default();
                if let Some(v) =
                    meta_controls::star_rating(ui, ids::LOUPE_PREFIX, Some(meta.rating), true, true)
                {
                    out.actions.push(LoupeAction::Rate(v));
                }
                ui.add_space(12.0);
                if let Some(f) =
                    meta_controls::flag_buttons(ui, ids::LOUPE_PREFIX, Some(meta.flag), true, true)
                {
                    out.actions.push(LoupeAction::Flag(f));
                }
                ui.add_space(12.0);
                if let Some(l) = meta_controls::color_label_picker(
                    ui,
                    ids::LOUPE_PREFIX,
                    Some(meta.color_label),
                    true,
                    picker,
                ) {
                    out.actions.push(LoupeAction::Label(l));
                }
                ui.add_space(12.0);
                let spec = Spec {
                    test_id: ids::LOUPE_EDIT,
                    label: strings::IMAGE_EDIT_FULL,
                    tooltip: m.edit_off,
                    pressed: None,
                    expanded: None,
                    focusable: true,
                };
                let an = m.edit_off.is_none();
                let r = ui
                    .add_enabled_ui(an, |ui| {
                        tile_widgets::text_button(ui, BTN_H, strings::IMAGE_EDIT_FULL, &spec)
                    })
                    .inner;
                if r.clicked() && an {
                    out.actions.push(LoupeAction::Edit);
                }
            });
            let mut an = m.auto_advance;
            let r = ui.checkbox(&mut an, strings::LOUPE_AUTO_ADVANCE);
            a11y::set_test_id(ui.ctx(), r.id, ids::LOUPE_AUTO_ADVANCE);
            if r.changed() {
                out.actions.push(LoupeAction::AutoAdvance(an));
            }
        });
        a11y::set_group(ui.ctx(), leiste.response.id, strings::LOUPE_RATE_GROUP);
        // Ansage-Region im Dialog (Spec „Ansage-Region“).
        announce::show_library(ui, ganz, m.announce);
    });
    karte
        .response
        .widget_info(|| WidgetInfo::labeled(Role::Group, true, ""));
    a11y::set_test_id(ui.ctx(), karte.response.id, ids::LOUPE_DIALOG);
}
