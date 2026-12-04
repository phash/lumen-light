//! Overlays des Editors (N4, Spec „Crop“ → „Overlay“, „Masken“ →
//! „Overlays“): zeichnen und Eingaben an `lumen_core::editor::overlay`
//! weiterleiten. Die Rechnung (Griff-Positionen, Treffertest, Ziehen,
//! Tasten, Wertetexte) ist dort rein und getestet; hier stehen nur egui,
//! AccessKit und die Zeichnung.
//!
//! Zwei Schritte je Frame:
//!
//! 1. `show` direkt nach `viewport::register` (vor der Seitenleiste): meldet
//!    die Griffe als fokussierbare Widgets an, erst Crop (im Crop-Modus),
//!    dann die gewaehlte Maske (Tab-Reihenfolge Viewport → Overlay-Griffe in
//!    Zeichenreihenfolge → Seitenleiste → Werkzeugleiste, Spec
//!    „Barrierefreiheit“), wertet Zug, Tasten und Klick fuer alle Overlays
//!    gemeinsam aus und liefert die Aenderungen als `OverlayEdit`. Das
//!    Bildrechteck kommt dabei aus dem Viewport-Platz des vorigen Frames
//!    (`viewport::image_rect` mit der aktuellen Ansicht).
//! 2. `paint` aus dem Viewport heraus, nach dem Bild und vor dem
//!    Vergleichsbalken, mit dem Bildrechteck dieses Frames und dem schon
//!    geaenderten Zustand (Rahmen = gespeicherter Crop). Masken liegen ueber
//!    dem Crop (Web `EditorOverlayCanvas.tsx:136-164`).

pub mod crop;
pub mod linear;
pub mod radial;

use egui::accesskit::Role;
use egui::{Event, EventFilter, Key, Painter, Response, Ui, WidgetInfo};
use lumen_core::editor::overlay::{
    DragStart, HandleId, OverlayCtx, OverlayEdit, drag, hit_test, nudge,
};
use lumen_core::editor::{EditorState, LinearPoint, view};
use lumen_core::mask::{MaskInstance, MaskShape, PointUv, clamp_radius, clamp_uv};
use lumen_core::overlay_keys::NudgeKey;

use super::a11y;
use super::viewport::ViewUi;
use crate::input;

/// Was die Overlays in diesem Frame getan haben.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlayOutput {
    /// Aenderungen in Reihenfolge; die App wendet sie an (`set_crop_rect`,
    /// Masken-Aktionen auf die genannte ID).
    pub edits: Vec<OverlayEdit>,
    /// Ein Overlay-Zug laeuft (Drag-Proxy, `interaction`-Flag).
    pub dragging: bool,
    /// Ein Griff oder die Crop-Flaeche hat den Tastaturfokus.
    pub handle_focused: bool,
    /// Der fokussierte Griff gehoert zum Crop-Overlay (Griff oder Flaeche).
    pub crop_focused: bool,
    /// Pfeiltasten haben in diesem Frame geschubst (auch gehaltene Taste):
    /// die App rendert wie beim Ziehen in den Drag-Proxy.
    pub nudged: bool,
    /// Klick ohne Ziehen auf einem Griff oder der Flaeche: Bild-UV (fuer die
    /// WB-Pipette, Entscheidung des Spec-Autors 26), `None` ausserhalb des
    /// Bildes.
    pub click_uv: Option<PointUv>,
}

/// Meldet die Overlays an und wertet ihre Eingaben aus (Schritt 1, siehe
/// Modulkopf). Ohne passendes Overlay endet ein laufender Zug
/// (`ViewUi::overlay_drag`).
pub fn show(
    ui: &mut Ui,
    ctx: &OverlayCtx,
    state: &EditorState,
    view: &mut ViewUi,
) -> OverlayOutput {
    let mut out = OverlayOutput::default();
    let gewaehlt = state.selected_mask();
    let mut widgets: Vec<(HandleId, Response)> = Vec::with_capacity(12);
    if ctx.crop_mode {
        crop::register(ui, ctx, &mut widgets);
    }
    if let Some(m) = gewaehlt {
        match &m.shape {
            MaskShape::Linear(_) => linear::register(ui, ctx, m, &mut widgets),
            MaskShape::Radial(_) => radial::register(ui, ctx, m, &mut widgets),
        }
    }
    interact(ui, ctx, state, gewaehlt, view, &widgets, &mut out);
    if !out.dragging {
        view.overlay_drag = None;
    }
    out
}

/// Zeichnet die Overlays (Schritt 2) mit dem Bildrechteck dieses Frames:
/// Crop (im Crop-Modus), darueber die gewaehlte Maske.
pub fn paint(painter: &Painter, ctx: &OverlayCtx, selected: Option<&MaskInstance>) {
    if ctx.crop_mode {
        crop::paint(painter, ctx);
    }
    if let Some(m) = selected {
        match &m.shape {
            MaskShape::Linear(_) => linear::paint(painter, ctx, m),
            MaskShape::Radial(r) => radial::paint(painter, ctx, m, r),
        }
    }
}

/// Gehoert der Griff zum Crop-Overlay?
pub fn is_crop(h: HandleId) -> bool {
    matches!(h, HandleId::Crop(_) | HandleId::CropMove)
}

/// AccessKit eines Griffs: `Role::Group` mit Web-Label, Rollenbeschreibung,
/// Wertetext der Position und Test-ID.
pub(super) fn describe(
    ui: &Ui,
    r: &Response,
    label: &str,
    rolle: &str,
    wert: Option<String>,
    test_id: &str,
) {
    r.widget_info(|| WidgetInfo::labeled(Role::Group, true, label));
    ui.ctx().accesskit_node_builder(r.id, |n| {
        n.set_role_description(rolle.to_owned());
        if let Some(w) = wert {
            n.set_value(w);
        }
    });
    a11y::set_test_id(ui.ctx(), r.id, test_id);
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

/// Aendert die Aenderung den Zustand nicht (gleiche Klemmung wie die
/// Aktionen)? Dann entsteht kein Verlaufsschritt.
fn unveraendert(state: &EditorState, e: &OverlayEdit) -> bool {
    match e {
        OverlayEdit::Crop(r) => *r == state.crop_rect,
        OverlayEdit::LinearPoint { id, .. }
        | OverlayEdit::RadialCenter { id, .. }
        | OverlayEdit::RadialRadii { id, .. } => {
            state.masks.iter().find(|m| &m.id == id).is_none_or(|m| {
                let mut n = m.clone();
                anwenden(&mut n, e);
                n == *m
            })
        }
    }
}

/// Wendet eine Masken-Aenderung auf eine Kopie an (wie `set_linear_mask_point`,
/// `set_radial_mask_center`, `set_radial_mask_radii`); fuer mehrere Tasten im
/// selben Frame.
fn anwenden(m: &mut MaskInstance, e: &OverlayEdit) {
    match (&mut m.shape, e) {
        (MaskShape::Linear(l), OverlayEdit::LinearPoint { which, uv, .. }) => match which {
            LinearPoint::P1 => l.p1 = clamp_uv(*uv),
            LinearPoint::P2 => l.p2 = clamp_uv(*uv),
        },
        (MaskShape::Radial(r), OverlayEdit::RadialCenter { uv, .. }) => r.center = clamp_uv(*uv),
        (MaskShape::Radial(r), OverlayEdit::RadialRadii { rx, ry, .. }) => {
            r.rx = clamp_radius(*rx);
            r.ry = clamp_radius(*ry);
        }
        _ => {}
    }
}

/// Zug, Pfeiltasten und Klick aller angemeldeten Griffe.
fn interact(
    ui: &mut Ui,
    ctx: &OverlayCtx,
    state: &EditorState,
    gewaehlt: Option<&MaskInstance>,
    view: &mut ViewUi,
    widgets: &[(HandleId, Response)],
    out: &mut OverlayOutput,
) {
    let ratio = view.aspect;
    // Zug-Beginn: Griff per Treffertest am Druckpunkt (Masken vor Griffen vor
    // Flaeche), nur unter den angemeldeten Griffen; sonst das Widget, das
    // egui gewaehlt hat.
    if view.overlay_drag.is_none()
        && let Some((h0, r)) = widgets.iter().find(|(_, r)| r.drag_started())
    {
        let start = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| r.interact_pointer_pos());
        if let Some(p) = start {
            let p = (f64::from(p.x), f64::from(p.y));
            let h = hit_test(ctx, p, gewaehlt)
                .filter(|h| widgets.iter().any(|(w, _)| w == h))
                .unwrap_or(*h0);
            view.overlay_drag = Some((
                h,
                DragStart {
                    pointer: p,
                    crop: state.crop_rect,
                    mask: gewaehlt.cloned(),
                },
            ));
        }
    }
    let gezogen = widgets.iter().any(|(_, r)| r.dragged());
    if let Some((h, start)) = view.overlay_drag.as_ref()
        && gezogen
    {
        out.dragging = true;
        let bewegt = widgets
            .iter()
            .any(|(_, r)| r.drag_started() || r.drag_delta() != egui::Vec2::ZERO);
        if bewegt
            && let Some(p) = ui.input(|i| i.pointer.interact_pos())
            && let Some(e) = drag(ctx, *h, start, (f64::from(p.x), f64::from(p.y)), ratio)
            && !unveraendert(state, &e)
        {
            out.edits.push(e);
        }
    }

    // Pfeiltasten bei Fokus: schubsen (Taste verbraucht, Sperrfilter). Mehrere
    // Tasten im selben Frame rechnen auf dem schon geschubsten Stand weiter.
    let mut crop_jetzt = ctx.crop;
    let mut maske_jetzt = gewaehlt.cloned();
    for (h, r) in widgets {
        if !r.has_focus() {
            continue;
        }
        out.handle_focused = true;
        out.crop_focused |= is_crop(*h);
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
            match nudge(&c, *h, k, ratio, maske_jetzt.as_ref()) {
                Some(OverlayEdit::Crop(n)) => {
                    crop_jetzt = n;
                    out.edits.push(OverlayEdit::Crop(n));
                    out.nudged = true;
                }
                Some(e) => {
                    if let Some(m) = maske_jetzt.as_mut() {
                        anwenden(m, &e);
                    }
                    out.edits.push(e);
                    out.nudged = true;
                }
                None => {}
            }
        }
    }

    // Klick ohne Ziehen: Bild-UV fuer die Pipette (auch auf einem Griff).
    for (_, r) in widgets {
        if r.clicked()
            && let Some(p) = r.interact_pointer_pos()
            && let Some([u, v]) = view::screen_to_uv(ctx.image, [f64::from(p.x), f64::from(p.y)])
        {
            out.click_uv = Some(PointUv { u, v });
        }
    }
}

/// Fokusierter Griff (fuer den Fokusring beim Zeichnen).
pub(super) fn focused(painter: &Painter) -> Option<egui::Id> {
    painter.ctx().memory(|m| m.focused())
}

/// Widget-ID eines Maskengriffs (je Griff-Art, nicht je Maske: der Fokus
/// bleibt beim Wechsel der Auswahl auf dem gleichen Griff).
pub(super) fn mask_handle_id(h: HandleId) -> egui::Id {
    egui::Id::unique(("lumen-mask-handle", h))
}

/// Meldet die Overlay-Gruppe einer Maske (ueber dem Bildrechteck, nur
/// Hover, kein Klick) und ihre Griffe an. `griffe` = (Griff, Position,
/// Label, Test-ID) in Zeichenreihenfolge.
pub(super) fn register_mask(
    ui: &mut Ui,
    ctx: &OverlayCtx,
    m: &MaskInstance,
    gruppe: (&'static str, egui::Id, &'static str),
    griffe: &[(HandleId, (f64, f64), &'static str, &'static str)],
    widgets: &mut Vec<(HandleId, Response)>,
) {
    use lumen_core::editor::overlay::{HANDLE_HIT_PX, position_text, position_value};
    let (gruppe_label, gruppe_id, gruppe_test_id) = gruppe;
    let g = ui.interact(crop::egui_rect(ctx.image), gruppe_id, egui::Sense::hover());
    g.widget_info(|| WidgetInfo::labeled(Role::Group, true, gruppe_label));
    a11y::set_test_id(ui.ctx(), g.id, gruppe_test_id);
    let treffer = egui::vec2(HANDLE_HIT_PX as f32, HANDLE_HIT_PX as f32);
    for &(h, p, label, test_id) in griffe {
        let rect = egui::Rect::from_center_size(crop::pos(p), treffer);
        let r = ui.interact(rect, mask_handle_id(h), egui::Sense::click_and_drag());
        let wert = position_value(ctx, h, Some(m)).map(|v| position_text(&v));
        describe(ui, &r, label, crate::strings::HANDLE_ROLE, wert, test_id);
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(mask_cursor(h, r.dragged()));
        }
        widgets.push((h, r));
    }
}

/// Zeiger wie im Web: rx `ew-resize`, ry `ns-resize`, sonst `grab`.
fn mask_cursor(h: HandleId, dragged: bool) -> egui::CursorIcon {
    match h {
        HandleId::RadialRx => egui::CursorIcon::ResizeHorizontal,
        HandleId::RadialRy => egui::CursorIcon::ResizeVertical,
        _ if dragged => egui::CursorIcon::Grabbing,
        _ => egui::CursorIcon::Grab,
    }
}

/// Runder Griff-Punkt (Web `rounded-full bg-amber-200 border-2
/// border-stone-900`) in konstanter Bildschirmgroesse, mit Fokusring.
pub(super) fn paint_dot(painter: &Painter, h: HandleId, p: (f64, f64), durchmesser: f32) {
    use crate::theme;
    let c = crop::pos(p);
    let r = durchmesser / 2.0;
    painter.circle_filled(c, r, theme::AMBER_200);
    painter.circle_stroke(c, r - 1.0, egui::Stroke::new(2.0, theme::STONE_900));
    if focused(painter) == Some(mask_handle_id(h)) {
        painter.circle_stroke(
            c,
            r + 3.0 + theme::FOCUS_RING_WIDTH / 2.0,
            theme::focus_ring(),
        );
    }
}

/// Gestrichelter, offener oder geschlossener Linienzug im Overlay-Stil.
pub(super) fn paint_dashed(painter: &Painter, punkte: &[(f64, f64)], geschlossen: bool) {
    use crate::theme;
    if punkte.len() < 2 {
        return;
    }
    let mut pfad: Vec<egui::Pos2> = punkte.iter().map(|p| crop::pos(*p)).collect();
    if geschlossen {
        pfad.push(pfad[0]);
    }
    painter.extend(egui::Shape::dashed_line(
        &pfad,
        egui::Stroke::new(theme::MASK_LINE_WIDTH, theme::MASK_LINE),
        theme::MASK_DASH_PX,
        theme::MASK_DASH_PX,
    ));
}
