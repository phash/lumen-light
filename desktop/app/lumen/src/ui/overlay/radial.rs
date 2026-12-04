//! Radial-Overlay (Spec „Masken“ → „Overlays“, Web `RadialMaskOverlay.tsx`):
//! exakt gezeichnete Ellipse (64 Punkte der Quell-Ellipse ueber `inverse`,
//! mit Drehung, bewusste Abweichung vom Web) und drei Griffe
//! `radial-mask-handle-{center,rx,ry}` auf der Ellipse (Entscheidung des
//! Spec-Autors 4); Zentrum 16-px-Punkt, rx/ry 12-px-Punkt, alle 24-px-Treffer.

use egui::{Id, Painter, Response, Ui};
use lumen_core::editor::overlay::{HandleId, OverlayCtx, mask_handles, radial_outline};
use lumen_core::mask::{MaskInstance, RadialMask};

use crate::strings;
use crate::ui::ids;

/// Zentrum (Web `w-4 h-4`).
pub const CENTER_DOT_PX: f32 = 16.0;
/// Radius-Griffe (Web `w-3 h-3`).
pub const RADIUS_DOT_PX: f32 = 12.0;

fn label(h: HandleId) -> Option<(&'static str, &'static str)> {
    match h {
        HandleId::RadialCenter => Some((
            strings::RADIAL_HANDLE_CENTER,
            ids::RADIAL_MASK_HANDLE_CENTER,
        )),
        HandleId::RadialRx => Some((strings::RADIAL_HANDLE_RX, ids::RADIAL_MASK_HANDLE_RX)),
        HandleId::RadialRy => Some((strings::RADIAL_HANDLE_RY, ids::RADIAL_MASK_HANDLE_RY)),
        _ => None,
    }
}

/// Meldet Gruppe `radial-mask-overlay` und die Griffe Zentrum, rx, ry an.
pub(super) fn register(
    ui: &mut Ui,
    ctx: &OverlayCtx,
    m: &MaskInstance,
    widgets: &mut Vec<(HandleId, Response)>,
) {
    let griffe: Vec<_> = mask_handles(ctx, m)
        .into_iter()
        .filter_map(|(h, p)| label(h).map(|(l, id)| (h, p, l, id)))
        .collect();
    super::register_mask(
        ui,
        ctx,
        m,
        (
            strings::RADIAL_OVERLAY_LABEL,
            Id::unique("lumen-radial-mask-overlay"),
            ids::RADIAL_MASK_OVERLAY,
        ),
        &griffe,
        widgets,
    );
}

/// Zeichnet die Ellipse und die Griffe.
pub(super) fn paint(painter: &Painter, ctx: &OverlayCtx, m: &MaskInstance, r: &RadialMask) {
    super::paint_dashed(painter, &radial_outline(ctx, r), true);
    for (h, p) in mask_handles(ctx, m) {
        let d = if h == HandleId::RadialCenter {
            CENTER_DOT_PX
        } else {
            RADIUS_DOT_PX
        };
        super::paint_dot(painter, h, p, d);
    }
}
