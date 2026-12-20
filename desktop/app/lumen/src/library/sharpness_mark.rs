//! Schaerfe-Urteil an Kachel und Zeile (N11, Spec „Schärfe prüfen“,
//! „Anzeige“): doppelter Rahmen innen (zwei 2-px-Striche, 2 px Abstand) in
//! Gruen/Rot und ein gezeichnetes Symbol oben rechts (Haken bzw. Kreuz als
//! Pfad, AccessKit-Bild „scharf“/„unscharf“), damit das Urteil auch ohne
//! Farbsehen lesbar ist. Nur `Sharp`/`Unsharp`; ungeprueft und „nicht
//! beurteilbar“ (`Unknown`) bekommen nichts.
//!
//! Abgrenzung (Pre-Flight F14): der Farblabel-Balken (4 px am unteren
//! Bildrand) liegt nie unter dem Rahmen; hat die Kachel ein Label, endet der
//! Rahmen 2 px ueber dem Balken. Auswahl (Amber) und Fokusring bleiben auf
//! der ganzen Kachel.

use egui::accesskit::Role;
use egui::epaint::PathShape;
use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use lumen_core::library::sharpness::SharpnessState;

use super::tile;
use crate::{strings, theme};

/// Staerke eines Rahmenstrichs.
pub const STROKE: f32 = 2.0;
/// Abstand der Aussenkanten beider Striche (Strich 2 px + Luecke 2 px).
pub const INSET: f32 = 4.0;
/// Hoehe des Farblabel-Balkens am unteren Bildrand.
pub const LABEL_BAR_H: f32 = 4.0;
/// Luecke zwischen Rahmen und Farblabel-Balken.
pub const LABEL_GAP: f32 = 2.0;
/// Kantenlaenge des Symbols.
pub const ICON: f32 = 14.0;
/// Abstand des Symbols vom rechten und oberen Bildrand.
pub const ICON_MARGIN: f32 = 6.0;
/// Abzeichen enden so weit vor dem rechten Bildrand (Platz fuer das Symbol).
pub const BADGE_RIGHT: f32 = 24.0;

/// Farbe des Urteils (`None` = kein Rahmen, kein Symbol).
pub fn color(s: SharpnessState) -> Option<Color32> {
    match s {
        SharpnessState::Sharp => Some(theme::SHARP_OK),
        SharpnessState::Unsharp => Some(theme::SHARP_BAD),
        SharpnessState::Unchecked | SharpnessState::Unknown => None,
    }
}

/// AccessKit-Text des Urteils („scharf“/„unscharf“), sonst `None`.
pub fn description(s: SharpnessState) -> Option<&'static str> {
    match s {
        SharpnessState::Sharp => Some(strings::SHARPNESS_SHARP),
        SharpnessState::Unsharp => Some(strings::SHARPNESS_UNSHARP),
        SharpnessState::Unchecked | SharpnessState::Unknown => None,
    }
}

/// Farblabel-Balken am unteren Rand des Bildes.
pub fn label_bar_rect(bild: Rect) -> Rect {
    Rect::from_min_max(pos2(bild.min.x, bild.max.y - LABEL_BAR_H), bild.max)
}

/// Aussenkante des Rahmens: das Bild, mit Label bis 2 px ueber dem Balken.
pub fn frame_rect(bild: Rect, label_bar: bool) -> Rect {
    if label_bar {
        Rect::from_min_max(
            bild.min,
            pos2(bild.max.x, bild.max.y - LABEL_BAR_H - LABEL_GAP),
        )
    } else {
        bild
    }
}

/// Aussenkanten beider Striche (aussen, innen), je `STROKE` breit nach innen.
pub fn frame_strokes(frame: Rect) -> [Rect; 2] {
    [frame, frame.shrink(INSET)]
}

/// Ecke rechts oben des Symbols im Bild.
pub fn icon_corner(bild: Rect) -> Pos2 {
    bild.right_top() + vec2(-ICON_MARGIN, ICON_MARGIN)
}

/// Rechteck des Symbols im Bild.
pub fn icon_rect(bild: Rect) -> Rect {
    corner_rect(icon_corner(bild))
}

fn corner_rect(corner: Pos2) -> Rect {
    Rect::from_min_size(pos2(corner.x - ICON, corner.y), vec2(ICON, ICON))
}

/// Anker (rechts oben) der Markierungsfahne: mit Symbol links daneben.
pub fn flag_anchor(bild: Rect, icon: bool) -> Pos2 {
    bild.right_top()
        + if icon {
            vec2(-26.0, 6.0)
        } else {
            vec2(-8.0, 6.0)
        }
}

/// Rechte Grenze der Abzeichen im Bild.
pub fn badge_max_x(bild: Rect) -> f32 {
    bild.max.x - BADGE_RIGHT
}

/// Doppelter Rahmen innen in der Farbe des Urteils (nur `Sharp`/`Unsharp`).
pub fn paint_frame(p: &Painter, rect: Rect, s: SharpnessState) {
    let Some(c) = color(s) else {
        return;
    };
    for r in frame_strokes(rect) {
        p.rect_stroke(r, 0, Stroke::new(STROKE, c), StrokeKind::Inside);
    }
}

/// Symbol (14 x 14, dunkler Kreis, Haken bzw. Kreuz in der Rahmenfarbe) mit
/// rechter oberer Ecke `corner`; AccessKit-Bild mit Name „scharf“/„unscharf“.
pub fn paint_icon(ui: &mut Ui, corner: Pos2, s: SharpnessState, test_id: &str) {
    let (Some(c), Some(name)) = (color(s), description(s)) else {
        return;
    };
    let r = corner_rect(corner);
    let p = ui.painter();
    p.circle_filled(r.center(), ICON / 2.0, theme::STONE_950);
    let st = Stroke::new(2.0, c);
    let at = |x: f32, y: f32| pos2(r.min.x + x, r.min.y + y);
    if s == SharpnessState::Sharp {
        p.add(PathShape::line(
            vec![at(3.5, 7.5), at(6.0, 10.0), at(10.5, 4.5)],
            st,
        ));
    } else {
        p.line_segment([at(4.0, 4.0), at(10.0, 10.0)], st);
        p.line_segment([at(10.0, 4.0), at(4.0, 10.0)], st);
    }
    tile::node(ui, r, Role::Image, name, test_id);
}
