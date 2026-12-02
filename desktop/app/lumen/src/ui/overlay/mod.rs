//! Overlays des Editors (N4, Spec „Crop“ → „Overlay“, „Masken“ →
//! „Overlays“): zeichnen und Eingaben an `lumen_core::editor::overlay`
//! weiterleiten. Die Rechnung (Griff-Positionen, Treffertest, Ziehen,
//! Tasten, Wertetexte) ist dort rein und getestet; hier stehen nur egui,
//! AccessKit und die Zeichnung.
//!
//! Zwei Schritte je Frame:
//!
//! 1. `show` direkt nach `viewport::register` (vor der Seitenleiste): meldet
//!    die Griffe als fokussierbare Widgets an (Tab-Reihenfolge Viewport →
//!    Overlay-Griffe → Seitenleiste → Werkzeugleiste, Spec
//!    „Barrierefreiheit“), wertet Zug, Tasten und Klick aus und liefert die
//!    Aenderungen als `OverlayEdit`. Das Bildrechteck kommt dabei aus dem
//!    Viewport-Platz des vorigen Frames (`viewport::image_rect` mit der
//!    aktuellen Ansicht).
//! 2. `paint` aus dem Viewport heraus, nach dem Bild und vor dem
//!    Vergleichsbalken, mit dem Bildrechteck dieses Frames und dem schon
//!    geaenderten Zustand (Rahmen = gespeicherter Crop).

pub mod crop;

use egui::{Painter, Ui};
use lumen_core::editor::overlay::{HandleId, OverlayCtx, OverlayEdit};
use lumen_core::mask::PointUv;

use super::viewport::ViewUi;

/// Was die Overlays in diesem Frame getan haben.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlayOutput {
    /// Aenderungen in Reihenfolge; die App wendet sie an (`set_crop_rect`,
    /// Masken-Aktionen).
    pub edits: Vec<OverlayEdit>,
    /// Ein Overlay-Zug laeuft (Drag-Proxy, `interaction`-Flag).
    pub dragging: bool,
    /// Ein Griff oder die Crop-Flaeche hat den Tastaturfokus.
    pub handle_focused: bool,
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
    state: &lumen_core::editor::EditorState,
    view: &mut ViewUi,
) -> OverlayOutput {
    let mut out = OverlayOutput::default();
    if ctx.crop_mode {
        crop::interact(ui, ctx, state, view, &mut out);
    }
    if !out.dragging {
        view.overlay_drag = None;
    }
    out
}

/// Zeichnet die Overlays (Schritt 2) mit dem Bildrechteck dieses Frames.
pub fn paint(painter: &Painter, ctx: &OverlayCtx) {
    if ctx.crop_mode {
        crop::paint(painter, ctx);
    }
}

/// Gehoert der Griff zum Crop-Overlay?
pub fn is_crop(h: HandleId) -> bool {
    matches!(h, HandleId::Crop(_) | HandleId::CropMove)
}
