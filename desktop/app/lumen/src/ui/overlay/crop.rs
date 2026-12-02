//! Crop-Overlay (Spec „Crop“ → „Overlay“, Web `CropOverlay.tsx`): Rahmen aus
//! dem gespeicherten Crop (`crop_frame`), Abdunklung nur ueber dem
//! Bildrechteck, Drittel-Linien, Verschiebeflaeche `crop-move` und acht
//! Griffe `crop-handle-*` in konstanter Bildschirmgroesse (Punkt 12 px,
//! Trefferflaeche 24 px). Rahmen und Griffe duerfen bei Drehung ueber das
//! Bildrechteck hinausragen (Entscheidung des Spec-Autors 25).

use egui::accesskit::Role;
use egui::{
    CornerRadius, CursorIcon, Event, EventFilter, Id, Key, Painter, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use lumen_core::editor::EditorState;
use lumen_core::editor::overlay::{
    DragStart, HANDLE_HIT_PX, HandleId, OverlayCtx, OverlayEdit, crop_frame, crop_handles, drag,
    hit_test, nudge, position_text, position_value,
};
use lumen_core::editor::view;
use lumen_core::mask::PointUv;
use lumen_core::overlay_keys::NudgeKey;
use lumen_core::transform::CropHandle;

use super::OverlayOutput;
use crate::ui::viewport::ViewUi;
use crate::ui::{a11y, ids};
use crate::{input, strings, theme};

/// Sichtbarer Griff-Punkt (Web `w-3 h-3`).
pub const HANDLE_DOT_PX: f32 = 12.0;

fn overlay_id() -> Id {
    Id::unique("lumen-crop-overlay")
}

fn move_id() -> Id {
    Id::unique("lumen-crop-move")
}

fn handle_id(h: CropHandle) -> Id {
    Id::unique(("lumen-crop-handle", h))
}

fn widget_id(h: HandleId) -> Option<Id> {
    match h {
        HandleId::CropMove => Some(move_id()),
        HandleId::Crop(c) => Some(handle_id(c)),
        _ => None,
    }
}

fn label(h: CropHandle) -> &'static str {
    match h {
        CropHandle::Nw => strings::CROP_HANDLE_NW,
        CropHandle::N => strings::CROP_HANDLE_N,
        CropHandle::Ne => strings::CROP_HANDLE_NE,
        CropHandle::E => strings::CROP_HANDLE_E,
        CropHandle::Se => strings::CROP_HANDLE_SE,
        CropHandle::S => strings::CROP_HANDLE_S,
        CropHandle::Sw => strings::CROP_HANDLE_SW,
        CropHandle::W => strings::CROP_HANDLE_W,
    }
}

/// Zeiger je Griff wie im Web (`nwse`/`ns`/`nesw`/`ew`-resize).
fn cursor(h: HandleId, dragged: bool) -> CursorIcon {
    match h {
        HandleId::Crop(CropHandle::Nw | CropHandle::Se) => CursorIcon::ResizeNwSe,
        HandleId::Crop(CropHandle::Ne | CropHandle::Sw) => CursorIcon::ResizeNeSw,
        HandleId::Crop(CropHandle::N | CropHandle::S) => CursorIcon::ResizeVertical,
        HandleId::Crop(CropHandle::E | CropHandle::W) => CursorIcon::ResizeHorizontal,
        _ if dragged => CursorIcon::Grabbing,
        _ => CursorIcon::Grab,
    }
}

fn pos(p: (f64, f64)) -> Pos2 {
    pos2(p.0 as f32, p.1 as f32)
}

fn egui_rect(r: view::Rect) -> Rect {
    Rect::from_min_size(
        pos2(r.min[0] as f32, r.min[1] as f32),
        vec2(r.size[0] as f32, r.size[1] as f32),
    )
}

/// Rahmen auf dem Bildschirm, `None` bei nicht endlicher Geometrie.
fn frame_rect(ctx: &OverlayCtx) -> Option<Rect> {
    let [nw, _, se, _] = crop_frame(ctx);
    let ok = [nw.0, nw.1, se.0, se.1].iter().all(|v| v.is_finite());
    ok.then(|| Rect::from_min_max(pos(nw), pos(se)))
}

/// Tastenname wie `KeyboardEvent.key` (`NudgeKey::key`).
fn arrow_name(k: Key) -> Option<&'static str> {
    Some(match k {
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        _ => return None,
    })
}

/// Meldet Gruppe, Flaeche und Griffe an (Flaeche zuerst, Griffe darueber,
/// Tab-Reihenfolge wie im Web) und wertet Zug, Pfeiltasten und Klick aus.
pub(super) fn interact(
    ui: &mut Ui,
    ctx: &OverlayCtx,
    state: &EditorState,
    view: &mut ViewUi,
    out: &mut OverlayOutput,
) {
    let Some(frame) = frame_rect(ctx) else {
        return;
    };
    let bild = egui_rect(ctx.image);
    let gruppe = ui.interact(frame.union(bild), overlay_id(), Sense::hover());
    gruppe.widget_info(|| WidgetInfo::labeled(Role::Group, true, strings::CROP_OVERLAY_LABEL));
    a11y::set_test_id(ui.ctx(), gruppe.id, ids::CROP_OVERLAY);

    let mut widgets: Vec<(HandleId, Response)> = Vec::with_capacity(9);
    widgets.push((
        HandleId::CropMove,
        ui.interact(frame, move_id(), Sense::click_and_drag()),
    ));
    let treffer = vec2(HANDLE_HIT_PX as f32, HANDLE_HIT_PX as f32);
    for (h, p) in crop_handles(ctx) {
        let HandleId::Crop(c) = h else { continue };
        let r = Rect::from_center_size(pos(p), treffer);
        widgets.push((h, ui.interact(r, handle_id(c), Sense::click_and_drag())));
    }

    // AccessKit: Gruppe mit Web-Label, Rollenbeschreibung, Wertetext.
    for (h, r) in &widgets {
        let (text, rolle, test_id) = match h {
            HandleId::Crop(c) => (label(*c), strings::HANDLE_ROLE, ids::crop_handle(*c)),
            _ => (
                strings::CROP_MOVE_LABEL,
                strings::CROP_MOVE_ROLE,
                ids::CROP_MOVE.to_owned(),
            ),
        };
        r.widget_info(|| WidgetInfo::labeled(Role::Group, true, text));
        let wert = position_value(ctx, *h, None).map(|v| position_text(&v));
        ui.ctx().accesskit_node_builder(r.id, |n| {
            n.set_role_description(rolle.to_owned());
            if let Some(w) = wert {
                n.set_value(w);
            }
        });
        a11y::set_test_id(ui.ctx(), r.id, &test_id);
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(cursor(*h, r.dragged()));
        }
    }

    let ratio = view.aspect;
    // Zug-Beginn: Griff per Treffertest am Druckpunkt (Masken vor Griffen vor
    // Flaeche), sonst das Widget, das egui gewaehlt hat.
    if view.overlay_drag.is_none()
        && let Some((h0, r)) = widgets.iter().find(|(_, r)| r.drag_started())
    {
        let start = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| r.interact_pointer_pos());
        if let Some(p) = start {
            let p = (f64::from(p.x), f64::from(p.y));
            let h = hit_test(ctx, p, None)
                .filter(|h| super::is_crop(*h))
                .unwrap_or(*h0);
            view.overlay_drag = Some((
                h,
                DragStart {
                    pointer: p,
                    crop: state.crop_rect,
                    mask: None,
                },
            ));
        }
    }
    let gezogen = widgets.iter().any(|(_, r)| r.dragged());
    if let Some((h, start)) = view.overlay_drag.as_ref()
        && super::is_crop(*h)
        && gezogen
    {
        out.dragging = true;
        let bewegt = widgets
            .iter()
            .any(|(_, r)| r.drag_started() || r.drag_delta() != egui::Vec2::ZERO);
        if bewegt
            && let Some(p) = ui.input(|i| i.pointer.interact_pos())
            && let Some(e) = drag(ctx, *h, start, (f64::from(p.x), f64::from(p.y)), ratio)
            && e != OverlayEdit::Crop(state.crop_rect)
        {
            out.edits.push(e);
        }
    }

    // Pfeiltasten bei Fokus: schubsen (Taste verbraucht, Sperrfilter).
    let mut crop_jetzt = ctx.crop;
    for (h, r) in &widgets {
        if !r.has_focus() {
            continue;
        }
        out.handle_focused = true;
        input::note_handle_focus(ui.ctx(), r.id);
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                r.id,
                EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
        let tasten: Vec<NudgeKey> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if !modifiers.ctrl && !modifiers.command && !modifiers.alt => {
                        arrow_name(*key).map(|k| NudgeKey {
                            key: k.to_owned(),
                            shift: modifiers.shift,
                        })
                    }
                    _ => None,
                })
                .collect()
        });
        for k in &tasten {
            let c = OverlayCtx {
                crop: crop_jetzt,
                ..*ctx
            };
            if let Some(OverlayEdit::Crop(n)) = nudge(&c, *h, k, ratio, None) {
                crop_jetzt = n;
                out.edits.push(OverlayEdit::Crop(n));
            }
        }
    }

    // Klick ohne Ziehen: Bild-UV fuer die Pipette (auch auf einem Griff).
    for (_, r) in &widgets {
        if r.clicked()
            && let Some(p) = r.interact_pointer_pos()
            && let Some([u, v]) = view::screen_to_uv(ctx.image, [f64::from(p.x), f64::from(p.y)])
        {
            out.click_uv = Some(PointUv { u, v });
        }
    }
}

/// Zeichnet Abdunklung (nur ueber dem Bildrechteck), Rahmen, Drittel,
/// Griffe und den Fokusring.
pub(super) fn paint(painter: &Painter, ctx: &OverlayCtx) {
    let Some(frame) = frame_rect(ctx) else {
        return;
    };
    let bild = egui_rect(ctx.image);
    // Abdunklung: Bildrechteck ohne Rahmen, in vier Streifen.
    let innen = frame.intersect(bild);
    let streifen = if innen.is_positive() {
        [
            Rect::from_min_max(bild.min, pos2(bild.max.x, innen.min.y)),
            Rect::from_min_max(pos2(bild.min.x, innen.max.y), bild.max),
            Rect::from_min_max(
                pos2(bild.min.x, innen.min.y),
                pos2(innen.min.x, innen.max.y),
            ),
            Rect::from_min_max(
                pos2(innen.max.x, innen.min.y),
                pos2(bild.max.x, innen.max.y),
            ),
        ]
    } else {
        [bild, Rect::NOTHING, Rect::NOTHING, Rect::NOTHING]
    };
    for s in streifen {
        if s.is_positive() {
            painter.rect_filled(s, CornerRadius::ZERO, theme::CROP_DIM);
        }
    }
    // Drittel-Linien und Rahmen (1 px).
    let drittel = Stroke::new(1.0, theme::CROP_THIRDS);
    for i in [1.0_f32, 2.0] {
        let x = frame.min.x + frame.width() * i / 3.0;
        let y = frame.min.y + frame.height() * i / 3.0;
        painter.line_segment([pos2(x, frame.min.y), pos2(x, frame.max.y)], drittel);
        painter.line_segment([pos2(frame.min.x, y), pos2(frame.max.x, y)], drittel);
    }
    painter.rect_stroke(
        frame,
        CornerRadius::ZERO,
        Stroke::new(1.0, theme::CROP_FRAME),
        StrokeKind::Inside,
    );
    let fokus = painter.ctx().memory(|m| m.focused());
    if fokus == widget_id(HandleId::CropMove) {
        painter.rect_stroke(
            frame,
            CornerRadius::ZERO,
            theme::focus_ring(),
            StrokeKind::Outside,
        );
    }
    let punkt = vec2(HANDLE_DOT_PX, HANDLE_DOT_PX);
    for (h, p) in crop_handles(ctx) {
        let r = Rect::from_center_size(pos(p), punkt);
        painter.rect_filled(r, CornerRadius::same(2), theme::AMBER_200);
        painter.rect_stroke(
            r,
            CornerRadius::same(2),
            Stroke::new(1.0, theme::STONE_900),
            StrokeKind::Inside,
        );
        if fokus.is_some() && fokus == widget_id(h) {
            painter.rect_stroke(
                r.expand(3.0),
                CornerRadius::same(4),
                theme::focus_ring(),
                StrokeKind::Outside,
            );
        }
    }
}
