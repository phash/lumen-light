//! Kleine Steuerelemente fuer Kacheln, Listenzeilen und Stapelleiste (Spec N6
//! „Raster“, A64): egui-`Button`s stehen immer in der Tab-Reihenfolge, im
//! Raster darf das nur die aktive Kachel. Diese Widgets tragen deshalb
//! `Sense::FOCUSABLE` nur bei `focusable = true`, sonst nur `Sense::CLICK`
//! (Web `tabIndex={tabbable ? 0 : -1}`). AccessKit: Rolle Knopf, Name,
//! `toggled` fuer `aria-pressed`, `expanded` fuer `aria-expanded`, Test-ID als
//! `author_id`. Die Kennung haengt nur an der Test-ID (eindeutig, `ui_ids`),
//! damit Fokus und Fokus-Rueckgabe ueber Frames stabil bleiben.

use egui::accesskit::{Role, Toggled};
use egui::{
    Align2, Color32, FontId, Id, Rect, Response, Sense, StrokeKind, Ui, Vec2, WidgetInfo, vec2,
};

use crate::theme;
use crate::ui::a11y;

/// Sense eines Kachel-Widgets (A64).
pub fn sense(focusable: bool) -> Sense {
    if focusable {
        Sense::CLICK | Sense::FOCUSABLE
    } else {
        Sense::CLICK
    }
}

/// Stabile egui-Kennung zu einer Test-ID.
pub fn widget_id(test_id: &str) -> Id {
    Id::unique(("lumen-tile-widget", test_id))
}

/// Beschreibung eines Knopfs.
#[derive(Clone, Copy, Debug)]
pub struct Spec<'a> {
    pub test_id: &'a str,
    /// AccessKit-Name (`aria-label` bzw. sichtbarer Text).
    pub label: &'a str,
    /// Tooltip (`title`).
    pub tooltip: Option<&'a str>,
    /// `aria-pressed`; `None` = kein Umschaltknopf.
    pub pressed: Option<bool>,
    /// `aria-expanded`; `None` = kein Ausloeser.
    pub expanded: Option<bool>,
    pub focusable: bool,
}

/// Interaktion auf `rect` mit AccessKit-Angaben und Fokusring.
pub fn interact(ui: &mut Ui, rect: Rect, spec: &Spec<'_>) -> Response {
    let id = widget_id(spec.test_id);
    let mut r = ui.interact(rect, id, sense(spec.focusable));
    let an = ui.is_enabled();
    let label = spec.label.to_owned();
    r.widget_info(move || WidgetInfo::labeled(Role::Button, an, label.as_str()));
    let (pressed, expanded) = (spec.pressed, spec.expanded);
    ui.ctx().accesskit_node_builder(id, |n| {
        if let Some(p) = pressed {
            n.set_toggled(if p { Toggled::True } else { Toggled::False });
        }
        if let Some(e) = expanded {
            n.set_expanded(e);
        }
    });
    a11y::set_test_id(ui.ctx(), id, spec.test_id);
    if let Some(t) = spec.tooltip {
        r = r.on_hover_text(t);
    }
    if r.has_focus() {
        ui.painter()
            .rect_stroke(rect, 2, theme::focus_ring(), StrokeKind::Inside);
    }
    r
}

/// Knopf fester Groesse; `paint` zeichnet den Inhalt (`hovered` fuer die
/// Hover-Farbe).
pub fn button(
    ui: &mut Ui,
    size: Vec2,
    spec: &Spec<'_>,
    paint: impl FnOnce(&egui::Painter, Rect, bool),
) -> Response {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let r = interact(ui, rect, spec);
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect, r.hovered());
    }
    r
}

/// Quadratischer Knopf mit einem Zeichen (★ ☆ ⚑ ✖).
pub fn glyph_button(
    ui: &mut Ui,
    edge: f32,
    glyph: &str,
    color: impl FnOnce(bool) -> Color32,
    spec: &Spec<'_>,
) -> Response {
    button(ui, vec2(edge, edge), spec, |p, rect, hovered| {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            glyph,
            FontId::proportional(edge * 0.66),
            color(hovered),
        );
    })
}

/// Knopf mit kleinem Text (`text-xs`), Name = Text.
pub fn text_button(ui: &mut Ui, height: f32, text: &str, spec: &Spec<'_>) -> Response {
    let font = FontId::proportional(12.0);
    let breite = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), theme::STONE_400)
        .size()
        .x
        + 8.0;
    button(ui, vec2(breite, height), spec, |p, rect, hovered| {
        let farbe = if hovered {
            theme::STONE_200
        } else {
            theme::STONE_400
        };
        p.text(rect.center(), Align2::CENTER_CENTER, text, font, farbe);
    })
}
