//! Verlaufs-Overlay (Spec „Masken“ → „Overlays“, Web
//! `LinearMaskOverlay.tsx`): gestrichelte Linie p1 → p2 und zwei Griffe
//! `linear-mask-handle-p1/p2` (16-px-Punkt, 24-px-Treffer, konstante
//! Bildschirmgroesse). Positionen aus `overlay::mask_handles`.

use egui::{Id, Painter, Response, Ui};
use lumen_core::editor::overlay::{HandleId, OverlayCtx, mask_handles};
use lumen_core::mask::MaskInstance;

use crate::strings;
use crate::ui::ids;

/// Griff-Punkt (Web `w-4 h-4`).
pub const HANDLE_DOT_PX: f32 = 16.0;

fn label(h: HandleId) -> Option<(&'static str, &'static str)> {
    match h {
        HandleId::LinearP1 => Some((strings::LINEAR_HANDLE_P1, ids::LINEAR_MASK_HANDLE_P1)),
        HandleId::LinearP2 => Some((strings::LINEAR_HANDLE_P2, ids::LINEAR_MASK_HANDLE_P2)),
        _ => None,
    }
}

/// Meldet Gruppe `linear-mask-overlay` und die Griffe p1, p2 an.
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
            strings::LINEAR_OVERLAY_LABEL,
            Id::unique("lumen-linear-mask-overlay"),
            ids::LINEAR_MASK_OVERLAY,
        ),
        &griffe,
        widgets,
    );
}

/// Zeichnet die gestrichelte Linie und die Griffe.
pub(super) fn paint(painter: &Painter, ctx: &OverlayCtx, m: &MaskInstance) {
    let griffe = mask_handles(ctx, m);
    if griffe.len() == 2 {
        super::paint_dashed(painter, &[griffe[0].1, griffe[1].1], false);
    }
    for (h, p) in griffe {
        super::paint_dot(painter, h, p, HANDLE_DOT_PX);
    }
}
