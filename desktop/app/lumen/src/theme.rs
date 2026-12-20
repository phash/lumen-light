//! Dunkles Thema mit Bernstein-Akzent (Spec „Layout“, „Thema“).
//!
//! Farben wie im Web (Tailwind stone/amber). Fokusring 2 px Bernstein
//! (Spec „Barrierefreiheit“): egui zeichnet fokussierte Widgets mit den
//! `active`-Farben, daher traegt `active.bg_stroke` den Ring.

use egui::{Color32, CornerRadius, Stroke, Visuals};

/// Hintergrund des Viewports (Web `bg-stone-950`).
pub const STONE_950: Color32 = Color32::from_rgb(0x0c, 0x0a, 0x09);
pub const STONE_900: Color32 = Color32::from_rgb(0x1c, 0x19, 0x17);
pub const STONE_800: Color32 = Color32::from_rgb(0x29, 0x25, 0x24);
pub const STONE_700: Color32 = Color32::from_rgb(0x44, 0x40, 0x3c);
pub const STONE_500: Color32 = Color32::from_rgb(0x78, 0x71, 0x6c);
pub const STONE_400: Color32 = Color32::from_rgb(0xa8, 0xa2, 0x9e);
pub const STONE_200: Color32 = Color32::from_rgb(0xe7, 0xe5, 0xe4);
/// Fehler-Banner (Web `bg-red-950/80`, `border-red-500/60`, `text-red-300`).
pub const RED_950: Color32 = Color32::from_rgb(0x45, 0x0a, 0x0a);
pub const RED_500: Color32 = Color32::from_rgb(0xef, 0x44, 0x44);
pub const RED_300: Color32 = Color32::from_rgb(0xfc, 0xa5, 0xa5);
/// Akzent fuer „nicht auf Standard“ und Fuellungen (Web `amber-500`).
pub const AMBER: Color32 = Color32::from_rgb(0xf5, 0x9e, 0x0b);
/// Schaerfe-Rahmen und -Symbol (N11): Gruen = scharf (`green-400`),
/// Rot = unscharf (`rose-500`); beide klar von Amber (Auswahl) getrennt.
pub const SHARP_OK: Color32 = Color32::from_rgb(0x4a, 0xde, 0x80);
pub const SHARP_BAD: Color32 = Color32::from_rgb(0xf4, 0x3f, 0x5e);
/// Bernstein 200/300 (`#fde68a`, `#fcd34d`): gewaehlte Zeile der
/// Maskenliste (`bg-amber-200/15`, `border-amber-300`, Spec „Maskenliste“).
pub const AMBER_200: Color32 = Color32::from_rgb(0xfd, 0xe6, 0x8a);
pub const AMBER_300: Color32 = Color32::from_rgb(0xfc, 0xd3, 0x4d);
/// Tonkurve wie im Web (`ToneCurvePanel.tsx`): Gitter `#3f3f46`, Diagonale
/// `#52525b`, Kurve und Punkte `#fcd34d`, gezogener Punkt `#fde68a`, Rand
/// `#451a03`.
pub const CURVE_GRID: Color32 = Color32::from_rgb(0x3f, 0x3f, 0x46);
pub const CURVE_DIAGONAL: Color32 = Color32::from_rgb(0x52, 0x52, 0x5b);
pub const CURVE_LINE: Color32 = Color32::from_rgb(0xfc, 0xd3, 0x4d);
pub const CURVE_POINT_ACTIVE: Color32 = Color32::from_rgb(0xfd, 0xe6, 0x8a);
pub const CURVE_POINT_EDGE: Color32 = Color32::from_rgb(0x45, 0x1a, 0x03);

/// Crop-Overlay (Spec „Crop“ → „Overlay“, `CropOverlay.tsx`): Rahmen
/// `#fde68a` 80 %, Drittel-Linien 30 %, Abdunklung Schwarz 50 %
/// (vormultipliziert).
pub const CROP_FRAME: Color32 = Color32::from_rgba_premultiplied(202, 184, 110, 204);
pub const CROP_THIRDS: Color32 = Color32::from_rgba_premultiplied(76, 69, 42, 77);
pub const CROP_DIM: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 128);

/// Masken-Overlays (Spec „Masken“ → „Overlays“): Linie bzw. Ellipse
/// `#fde68a` 70 % (vormultipliziert), 1,5 px, Strich 4 / Luecke 4 px.
pub const MASK_LINE: Color32 = Color32::from_rgba_premultiplied(177, 161, 97, 179);
pub const MASK_LINE_WIDTH: f32 = 1.5;
pub const MASK_DASH_PX: f32 = 4.0;

/// Breite des Fokusrings in logischen Pixeln.
pub const FOCUS_RING_WIDTH: f32 = 2.0;

/// Strich des Fokusrings (auch fuer selbst gezeichnete Widgets).
pub fn focus_ring() -> Stroke {
    Stroke::new(FOCUS_RING_WIDTH, AMBER)
}

/// Visuals der App.
pub fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.panel_fill = STONE_900;
    v.window_fill = STONE_900;
    v.extreme_bg_color = STONE_950;
    v.faint_bg_color = STONE_800;
    v.override_text_color = None;
    v.hyperlink_color = AMBER;
    v.selection.bg_fill = AMBER.linear_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, AMBER);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = STONE_900;
    w.noninteractive.fg_stroke = Stroke::new(1.0, STONE_400);
    w.inactive.bg_fill = STONE_800;
    w.inactive.weak_bg_fill = STONE_800;
    w.inactive.fg_stroke = Stroke::new(1.0, STONE_200);
    w.hovered.bg_fill = STONE_700;
    w.hovered.weak_bg_fill = STONE_700;
    w.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    w.active.bg_fill = STONE_700;
    w.active.weak_bg_fill = STONE_700;
    w.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    w.active.bg_stroke = focus_ring();
    for s in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        s.corner_radius = CornerRadius::same(4);
    }
    v
}

/// Thema auf den Kontext anwenden: immer dunkel, unabhaengig vom System.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals());
}
