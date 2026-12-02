//! Vergleichs-Split (Spec „Vergleichs-Split (Vorher/Nachher)“): links
//! `out_before` mit UV `[0, split]`, rechts das Nachher-Ziel mit UV
//! `[split, 1]` (zwei `painter.image`, kein Ueberzeichnen), Beschriftungen,
//! Trennbalken mit Griff als fokussierbarer Slider (AccessKit wie
//! `CompareSplitOverlay.tsx:107-122`).

use egui::accesskit::{Orientation, Role};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, EventFilter, FontId, Id, Key, Painter, Rect, Sense,
    Stroke, StrokeKind, TextureId, Ui, WidgetInfo, pos2, vec2,
};
use lumen_core::editor::view::{split_from_x, split_key};
use lumen_core::overlay_keys::NudgeKey;

use super::{a11y, ids};
use crate::{strings, theme};

/// Breite des Trennbalkens.
pub const BAR_WIDTH: f32 = 4.0;
/// Trefferflaeche links und rechts des Balkens.
pub const BAR_HIT: f32 = 12.0;
/// Griff (Breite, Hoehe).
pub const GRIP: [f32; 2] = [20.0, 48.0];
/// Beschriftung „Vorher“ nur oberhalb, „Nachher“ nur unterhalb dieser Grenze.
pub const LABEL_HIDE: f64 = 0.05;

/// Was der Split in diesem Frame getan hat.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CompareOutput {
    /// Der Balken hat den Tastaturfokus (sperrt Einzeltasten wie ein Regler).
    pub bar_focused: bool,
    /// Der Balken wird gezogen.
    pub dragging: bool,
}

/// Tastenname wie im Web (`NudgeKey::key`).
fn key_name(k: Key) -> Option<&'static str> {
    Some(match k {
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::Home => "Home",
        Key::End => "End",
        _ => return None,
    })
}

/// Zeichnet beide Haelften und den Balken. `clip` = Viewport, `img` =
/// angezeigtes Bildrechteck, `textures` = (Vorher, Nachher), `tint` =
/// Abdunkelung; `ebene` zeichnet die Overlay-Ebene zwischen den Haelften
/// und Beschriftungen/Balken.
pub fn show(
    ui: &mut Ui,
    clip: Rect,
    img: Rect,
    split: &mut f64,
    textures: (TextureId, TextureId),
    tint: Color32,
    ebene: &mut dyn FnMut(&Painter),
) -> CompareOutput {
    let (before, after) = textures;
    let mut out = CompareOutput::default();
    let sichtbar = img.intersect(clip);
    if !sichtbar.is_positive() {
        return out;
    }
    let overlay = ui.interact(
        sichtbar,
        Id::unique("lumen-compare-overlay"),
        Sense::hover(),
    );
    overlay.widget_info(|| egui::WidgetInfo::labeled(Role::Group, true, strings::TOOLBAR_COMPARE));
    a11y::set_test_id(ui.ctx(), overlay.id, ids::COMPARE_OVERLAY);

    // Balken zuerst bedienen, gezeichnet wird mit dem neuen Wert.
    let x0 = img.min.x + img.width() * (*split as f32);
    let treffer = Rect::from_min_max(
        pos2(x0 - BAR_HIT, sichtbar.min.y),
        pos2(x0 + BAR_HIT, sichtbar.max.y),
    );
    let id = Id::unique("lumen-compare-bar");
    let r = ui.interact(treffer, id, Sense::click_and_drag());
    let kern = crate::ui::viewport::to_core(img);
    if r.dragged()
        && let Some(p) = r.interact_pointer_pos()
    {
        *split = split_from_x(kern, f64::from(p.x));
        out.dragging = true;
    }
    if r.has_focus() {
        out.bar_focused = true;
        crate::input::note_slider_focus(ui.ctx(), id);
        // Pfeile bewegen den Balken, nicht den Fokus.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            )
        });
        let tasten: Vec<NudgeKey> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => key_name(*key).map(|k| NudgeKey {
                        key: k.to_owned(),
                        shift: modifiers.shift,
                    }),
                    _ => None,
                })
                .collect()
        });
        for k in &tasten {
            if let Some(s) = split_key(*split, k) {
                *split = s;
            }
        }
    }
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let wert = (*split * 100.0).round();
    r.widget_info(|| WidgetInfo::slider(true, wert, strings::COMPARE_BAR_LABEL));
    ui.ctx().accesskit_node_builder(r.id, |n| {
        n.set_min_numeric_value(0.0);
        n.set_max_numeric_value(100.0);
        n.set_orientation(Orientation::Horizontal);
        n.set_value(format!("{wert}{}", strings::COMPARE_BAR_VALUE_SUFFIX));
    });
    a11y::set_test_id(ui.ctx(), r.id, ids::COMPARE_BAR);

    // Zeichnen.
    let s = *split as f32;
    let x = img.min.x + img.width() * s;
    let painter = ui.painter_at(clip);
    let links = Rect::from_min_max(img.min, pos2(x, img.max.y));
    let rechts = Rect::from_min_max(pos2(x, img.min.y), img.max);
    let uv = |a: f32, b: f32| Rect::from_min_max(pos2(a, 0.0), pos2(b, 1.0));
    if s > 0.0 {
        painter.image(before, links, uv(0.0, s), tint);
    }
    if s < 1.0 {
        painter.image(after, rechts, uv(s, 1.0), tint);
    }
    ebene(&painter);
    let schrift = FontId::proportional(12.0);
    let oben = sichtbar.min.y + 8.0;
    if *split > LABEL_HIDE {
        painter.text(
            pos2(img.min.x.max(clip.min.x) + 8.0, oben),
            Align2::LEFT_TOP,
            strings::COMPARE_BEFORE,
            schrift.clone(),
            theme::STONE_200,
        );
    }
    if *split < 1.0 - LABEL_HIDE {
        painter.text(
            pos2(img.max.x.min(clip.max.x) - 8.0, oben),
            Align2::RIGHT_TOP,
            strings::COMPARE_AFTER,
            schrift,
            theme::STONE_200,
        );
    }
    let balken = Rect::from_min_max(
        pos2(x - BAR_WIDTH / 2.0, sichtbar.min.y),
        pos2(x + BAR_WIDTH / 2.0, sichtbar.max.y),
    );
    painter.rect_filled(balken, CornerRadius::ZERO, theme::STONE_200);
    let griff = Rect::from_center_size(pos2(x, sichtbar.center().y), vec2(GRIP[0], GRIP[1]));
    painter.rect_filled(griff, CornerRadius::same(4), theme::STONE_200);
    painter.rect_stroke(
        griff,
        CornerRadius::same(4),
        Stroke::new(1.0, theme::STONE_700),
        StrokeKind::Inside,
    );
    if r.has_focus() {
        painter.rect_stroke(
            griff.expand(3.0),
            CornerRadius::same(6),
            Stroke::new(theme::FOCUS_RING_WIDTH, theme::AMBER),
            StrokeKind::Outside,
        );
    }
    out
}
