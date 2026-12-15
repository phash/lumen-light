//! Zeichnen der Lupe (Spec „Lupe“, Layout): Kopfzeile mit Dateiname,
//! Abzeichen, Position und Schliessen; Bildflaeche mit Blaetterknoepfen;
//! Leiste „Bild bewerten“. `show` zeichnet nur und gibt Aktionen zurueck,
//! die `logic()` ausfuehrt. Im 1:1-Zoom (Task 6) zeigt die Bildflaeche das
//! Ausgabebild in physischen Pixeln: darunter das hochskalierte Proxy- bzw.
//! Cache-Bild, darueber die Kachel (`Nearest`, Ecke auf dem physischen
//! Raster); Ziehen verschiebt, ein Klick ohne Ziehen verlaesst den Zoom.

use egui::accesskit::Role;
use egui::{
    Align, Align2, Color32, FontId, Id, Layout, Pos2, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2,
    vec2,
};
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMeta};
use lumen_core::library::zoom::{self as core_zoom, ZoomAnchor, anchor_for_scroll};

use crate::library::meta_controls::{self, PickerState};
use crate::library::tile_widgets::{self, Spec};
use crate::ui::{a11y, announce, ids};
use crate::{strings, theme};

use super::sharpness::{self, SharpnessView};
use super::zoom::{DRAG_THRESHOLD_PX, ZoomDrawn, layout, layout_scroll, scroll_box};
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
    /// Irgendein Bild ist sichtbar (Ruling 15): `loupe-zoom-toggle` an.
    pub can_zoom: bool,
    /// 1:1-Zoom an.
    pub zoom: Option<ZoomModel>,
    /// Schaerfe-Anzeige (Knopf `loupe-sharpness`, Legende bei Heatmap).
    pub sharpness: SharpnessView,
    /// `loupe-sharpness-status` (Messung steht aus bzw. nicht moeglich).
    pub sharpness_status: Option<&'static str>,
    /// Schaerfe-Overlay ueber dem Live-Bild (eingepasst).
    pub overlay: Option<egui::TextureId>,
}

/// Was der Zoom zeigt (aus `logic()` vorbereitet).
pub struct ZoomModel {
    pub anchor: ZoomAnchor,
    /// Ganze Ausgabe in physischen Pixeln.
    pub total: [u32; 2],
    /// Proxy- bzw. Cache-Bild, auf `total` hochskaliert gezeichnet.
    pub base: Option<egui::TextureId>,
    /// Kachel und ihr Rechteck `[x, y, w, h]` in der Ausgabe.
    pub tile: Option<(egui::TextureId, [u32; 4])>,
    /// `loupe-zoom-hint`.
    pub hint: Option<&'static str>,
    /// `loupe-zoom-loading` (Status-Region).
    pub loading: Option<&'static str>,
    /// Schaerfe-Overlay des Basisbildes (verkleinerte Maske).
    pub base_overlay: Option<egui::TextureId>,
    /// Schaerfe-Overlay der Kachel (ueber `tile`).
    pub tile_overlay: Option<egui::TextureId>,
}

/// Aktion aus dem Frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoupeAction {
    Close,
    Prev,
    Next,
    Edit,
    AutoAdvance(bool),
    Rate(u8),
    Flag(ImageFlag),
    Label(Option<ColorLabel>),
    /// Knopf `loupe-zoom-toggle` (wie Taste `Z`).
    ZoomToggle,
    /// Klick ohne Ziehen auf das eingepasste Bild: Zoom mit Anker dort.
    ZoomAt(ZoomAnchor),
    /// Ziehen im Zoom: neuer Anker.
    ZoomPan(ZoomAnchor),
    /// Klick ohne Ziehen im Zoom: eingepasst.
    ZoomOut,
    /// Knopf `loupe-sharpness` (wie Taste `S` ab Task 8).
    SharpnessCycle,
}

/// Ergebnis eines Frames.
#[derive(Default)]
pub struct LoupeOut {
    pub actions: Vec<LoupeAction>,
    /// `loupe-close` hat den Fokus bekommen.
    pub focused: bool,
    /// Bildflaeche in physischen Pixeln.
    pub view_px: [u32; 2],
    /// Im Zoom: was gezeichnet wurde.
    pub drawn: Option<ZoomDrawn>,
    /// Schaerfe-Overlay gezeichnet: ueber dem Bild (eingepasst bzw.
    /// Basisbild im Zoom) und ueber der Kachel.
    pub overlay_drawn: [bool; 2],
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
                    zoom_knopf(ui, m, out);
                    if sharpness::button(ui, ids::LOUPE_SHARPNESS, m.sharpness) {
                        out.actions.push(LoupeAction::SharpnessCycle);
                    }
                });
            },
        );
        // Bildflaeche.
        let hoehe = (ui.available_height() - BAR_H).max(40.0);
        let (bereich, _) = ui.allocate_exact_size(vec2(ganz.width(), hoehe), Sense::hover());
        let ppp = ui.ctx().pixels_per_point();
        out.view_px = [
            (bereich.width() * ppp).round().max(1.0) as u32,
            (bereich.height() * ppp).round().max(1.0) as u32,
        ];
        match (&m.zoom, m.image) {
            (Some(z), _) => {
                out.drawn = Some(zoom_flaeche(ui, bereich, ppp, out.view_px, m, z, out));
            }
            (None, Some((tex, size))) => {
                let rect = fit_rect(bereich, size);
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(tex, rect, uv, Color32::WHITE);
                if let Some(ov) = m.overlay {
                    sharpness::paint_overlay(ui, bereich, ov, rect, uv);
                    out.overlay_drawn[0] = true;
                }
                // Klick (ohne Ziehen) zoomt; nicht fokussierbar wie zuvor.
                let r = ui.interact(rect, Id::unique("lumen-loupe-image"), Sense::CLICK);
                let name = m.file_name.clone();
                r.widget_info(move || WidgetInfo::labeled(Role::Image, true, name.as_str()));
                a11y::set_test_id(ui.ctx(), r.id, ids::LOUPE_IMAGE);
                if m.can_zoom
                    && let Some(p) = klick(ui, &r, Id::unique("lumen-loupe-fit-press"))
                {
                    let a = core_zoom::anchor_from_point(
                        core_zoom::Rect {
                            left: f64::from(rect.min.x),
                            top: f64::from(rect.min.y),
                            width: f64::from(rect.width()),
                            height: f64::from(rect.height()),
                        },
                        f64::from(p.x),
                        f64::from(p.y),
                    );
                    out.actions.push(LoupeAction::ZoomAt(a));
                }
            }
            (None, None) => {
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
        // Schaerfe: Status oben links (unter einem Hinweis), Legende unten
        // rechts nur bei Heatmap.
        if let Some(t) = m.sharpness_status {
            let zeile = if m.hint.is_some() || m.zoom.is_some() {
                1.0
            } else {
                0.0
            };
            sharpness::status_label(ui, bereich, ids::LOUPE_SHARPNESS_STATUS, t, zeile);
        }
        if m.sharpness == SharpnessView::Heatmap {
            sharpness::legend(ui, bereich, ids::LOUPE_SHARPNESS_LEGEND);
        }
        if let Some(h) = m.hint.filter(|_| m.zoom.is_none()) {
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
        // Im Zoom verschiebt Ziehen, es blaettert nicht.
        if m.zoom.is_none()
            && let Some(a) = swipe(ui, bereich, swipe_acc)
        {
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

/// Klick ohne Ziehen auf `r` (Weg < `DRAG_THRESHOLD_PX`, |dx| + |dy|):
/// Druckpunkt merken, wenn `r` oben liegt; beim Loslassen auswerten.
fn klick(ui: &Ui, r: &egui::Response, key: Id) -> Option<Pos2> {
    let (gedrueckt, losgelassen, pos) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
            i.pointer.latest_pos(),
        )
    });
    if gedrueckt
        && r.hovered()
        && let Some(p) = pos
    {
        ui.ctx().data_mut(|d| d.insert_temp(key, p));
    }
    if !losgelassen {
        return None;
    }
    let start: Option<Pos2> = ui.ctx().data_mut(|d| d.remove_temp(key));
    let (a, b) = (start?, pos?);
    let d = b - a;
    (d.x.abs() + d.y.abs() < DRAG_THRESHOLD_PX).then_some(a)
}

/// Knopf `loupe-zoom-toggle` („1:1“, `aria-pressed`); ohne Bild aus mit
/// „Keine Vorschau zum Zoomen“ (Titel und Beschreibung).
fn zoom_knopf(ui: &mut Ui, m: &LoupeModel<'_>, out: &mut LoupeOut) {
    let an = m.can_zoom || m.zoom.is_some();
    let titel = if an {
        strings::LOUPE_ZOOM_TITLE
    } else {
        strings::LOUPE_ZOOM_NONE
    };
    let spec = Spec {
        test_id: ids::LOUPE_ZOOM_TOGGLE,
        label: strings::LOUPE_ZOOM,
        tooltip: Some(titel),
        pressed: Some(m.zoom.is_some()),
        expanded: None,
        focusable: true,
    };
    let r = ui
        .add_enabled_ui(an, |ui| {
            tile_widgets::text_button(ui, BTN_H, strings::LOUPE_ZOOM, &spec)
        })
        .inner;
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_description(titel));
    if r.clicked() && an {
        out.actions.push(LoupeAction::ZoomToggle);
    }
}

/// Bildflaeche im Zoom: Ziehen verschiebt (ab `DRAG_THRESHOLD_PX`), ein
/// Klick ohne Ziehen verlaesst den Zoom. Bild und Kachel liegen mit ihrer
/// linken oberen Ecke auf dem physischen Raster, die Kachel in Groesse
/// Pixel / `ppp` (echtes 1:1, Manuel O2 = a).
fn zoom_flaeche(
    ui: &mut Ui,
    bereich: Rect,
    ppp: f32,
    view: [u32; 2],
    m: &LoupeModel<'_>,
    z: &ZoomModel,
    out: &mut LoupeOut,
) -> ZoomDrawn {
    let r = ui.interact(
        bereich,
        Id::unique("lumen-loupe-zoom"),
        Sense::CLICK | Sense::DRAG,
    );
    r.widget_info(|| WidgetInfo::labeled(Role::ScrollView, true, ""));
    a11y::set_test_id(ui.ctx(), r.id, ids::LOUPE_ZOOM_VIEWPORT);
    let total = z.total;
    let basis = layout(z.anchor, total, view);
    let mut scroll = basis.scroll;
    // Ziehen: Start (Punkt, Verschiebung), ab der Schwelle gilt es als Ziehen.
    let key = Id::unique("lumen-loupe-zoom-drag");
    let (gedrueckt, unten, losgelassen, pos) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer.latest_pos(),
        )
    });
    if gedrueckt
        && r.hovered()
        && let Some(p) = pos
    {
        ui.ctx()
            .data_mut(|d| d.insert_temp(key, (p, basis.scroll, false)));
    }
    let zug: Option<(Pos2, [f64; 2], bool)> = ui.ctx().data(|d| d.get_temp(key));
    if let Some((start, s0, mut zieht)) = zug {
        if let Some(p) = pos {
            let d = p - start;
            if d.x.abs() + d.y.abs() >= DRAG_THRESHOLD_PX {
                zieht = true;
            }
            if zieht {
                let neu = layout_scroll(
                    [s0[0] - f64::from(d.x * ppp), s0[1] - f64::from(d.y * ppp)],
                    total,
                    view,
                );
                scroll = neu.scroll;
                if scroll != basis.scroll {
                    let b = scroll_box(total, view);
                    out.actions.push(LoupeAction::ZoomPan(anchor_for_scroll(
                        scroll[0], scroll[1], b,
                    )));
                }
            }
        }
        if losgelassen || !unten {
            ui.ctx()
                .data_mut(|d| d.remove_temp::<(Pos2, [f64; 2], bool)>(key));
            if losgelassen && !zieht {
                out.actions.push(LoupeAction::ZoomOut);
            }
        } else {
            ui.ctx()
                .data_mut(|d| d.insert_temp(key, (start, s0, zieht)));
        }
    }
    let lage = layout_scroll(scroll, total, view);
    // Ecke der Flaeche auf dem physischen Raster, Versatz in ganzen Pixeln.
    let ox = f64::from((bereich.min.x * ppp).round()) + lage.offset[0];
    let oy = f64::from((bereich.min.y * ppp).round()) + lage.offset[1];
    let pt = |v: f64| (v / f64::from(ppp)) as f32;
    let bild = Rect::from_min_size(
        pos2(pt(ox), pt(oy)),
        vec2(pt(f64::from(total[0])), pt(f64::from(total[1]))),
    );
    let painter = ui.painter_at(bereich);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if let Some(tex) = z.base {
        painter.image(tex, bild, uv, Color32::WHITE);
    }
    let kachel = z.tile.map(|(tex, t)| {
        let k = Rect::from_min_size(
            pos2(pt(ox + f64::from(t[0])), pt(oy + f64::from(t[1]))),
            vec2(pt(f64::from(t[2])), pt(f64::from(t[3]))),
        );
        painter.image(tex, k, uv, Color32::WHITE);
        k
    });
    // Schaerfe-Overlay: Basis-Overlay (verkleinerte Maske) um die Kachel
    // herum, ueber der Kachel deren eigenes (sonst doppelte Deckkraft);
    // ohne Kachel-Overlay das Basis-Overlay ganz (nie keins).
    let kachel_ov = z.tile_overlay.zip(kachel);
    if let Some(ov) = z.base_overlay {
        match kachel_ov {
            Some((_, k)) => {
                for r in streifen_um(bild, k) {
                    let uv_r = Rect::from_min_max(
                        pos2(
                            (r.min.x - bild.min.x) / bild.width(),
                            (r.min.y - bild.min.y) / bild.height(),
                        ),
                        pos2(
                            (r.max.x - bild.min.x) / bild.width(),
                            (r.max.y - bild.min.y) / bild.height(),
                        ),
                    );
                    painter.image(ov, r, uv_r, Color32::WHITE);
                }
            }
            None => {
                painter.image(ov, bild, uv, Color32::WHITE);
            }
        }
        out.overlay_drawn[0] = true;
    }
    if let Some((ov, k)) = kachel_ov {
        painter.image(ov, k, uv, Color32::WHITE);
        out.overlay_drawn[1] = true;
    }
    let sichtbar = bild.intersect(bereich);
    if sichtbar.is_positive() {
        let b = ui.interact(
            sichtbar,
            Id::unique("lumen-loupe-zoom-image"),
            Sense::hover(),
        );
        let name = m.file_name.clone();
        b.widget_info(move || WidgetInfo::labeled(Role::Image, true, name.as_str()));
        a11y::set_test_id(ui.ctx(), b.id, ids::LOUPE_ZOOM_IMAGE);
    }
    // Hinweis bzw. Status oben links.
    if z.hint.is_some() || z.loading.is_some() {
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
                if let Some(h) = z.hint {
                    label(ui, ids::LOUPE_ZOOM_HINT, h, theme::AMBER_300);
                }
                if let Some(t) = z.loading {
                    let r = label(ui, ids::LOUPE_ZOOM_LOADING, t, theme::STONE_200);
                    a11y::set_live(ui.ctx(), r.id, egui::accesskit::Live::Polite);
                }
            });
    }
    ZoomDrawn {
        ppp,
        viewport: bereich,
        image: bild,
        base: z.base.is_some(),
        tile: kachel,
    }
}

/// Bis zu vier Streifen von `bild` ausserhalb von `k` (oben, unten, links,
/// rechts), ohne leere.
fn streifen_um(bild: Rect, k: Rect) -> Vec<Rect> {
    let k = k.intersect(bild);
    if !k.is_positive() {
        return vec![bild];
    }
    [
        Rect::from_min_max(bild.min, pos2(bild.max.x, k.min.y)),
        Rect::from_min_max(pos2(bild.min.x, k.max.y), bild.max),
        Rect::from_min_max(pos2(bild.min.x, k.min.y), pos2(k.min.x, k.max.y)),
        Rect::from_min_max(pos2(k.max.x, k.min.y), pos2(bild.max.x, k.max.y)),
    ]
    .into_iter()
    .filter(|r| r.is_positive())
    .collect()
}
