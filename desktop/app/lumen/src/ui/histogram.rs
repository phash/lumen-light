//! Histogramm als fester Kopf der Seitenleiste (Spec „Histogramm“,
//! `Histogram.tsx`): 80 px hoch, volle Breite, gefuellte R/G/B-Flaechen mit
//! Deckkraft 0,35, additiv gemischt (vormultiplizierte Farbe mit Alpha 0 =
//! additiv in egui, Annaeherung an `mix-blend-mode: screen`). Normiert auf
//! das Maximum ueber alle drei Kanaele (mindestens 1). Ohne Klassen bleibt
//! die Flaeche leer.

use egui::accesskit::Role;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use lumen_core::histogram::HistogramBins;

use super::{a11y, ids};
use crate::{strings, theme};

/// Hoehe der Flaeche.
pub const HEIGHT: f32 = 80.0;
/// Fuellfarben R, G, B (#ef4444, #22c55e, #3b82f6).
pub const FILLS: [Color32; 3] = [
    Color32::from_rgb(0xef, 0x44, 0x44),
    Color32::from_rgb(0x22, 0xc5, 0x5e),
    Color32::from_rgb(0x3b, 0x82, 0xf6),
];
/// Deckkraft je Kanal.
pub const OPACITY: f32 = 0.35;

/// Additive Fuellfarbe eines Kanals (vormultipliziert, Alpha 0).
pub fn additive(c: Color32) -> Color32 {
    let f = |v: u8| (f32::from(v) * OPACITY).round() as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), 0)
}

/// Flaeche unter dem Linienzug eines Kanals als Dreiecksstreifen.
pub fn channel_mesh(rect: Rect, bins: &[u32], max: f32, color: Color32) -> Mesh {
    let mut m = Mesh::default();
    if bins.len() < 2 {
        return m;
    }
    let n = (bins.len() - 1) as f32;
    // Wie das SVG: 38 von 40 Einheiten Hoehe fuer das Maximum.
    let skala = rect.height() * 38.0 / 40.0;
    for (i, &v) in bins.iter().enumerate() {
        let x = rect.left() + rect.width() * i as f32 / n;
        let y = rect.bottom() - (v as f32 / max) * skala;
        m.vertices.push(Vertex {
            pos: pos2(x, y),
            uv: WHITE_UV,
            color,
        });
        m.vertices.push(Vertex {
            pos: pos2(x, rect.bottom()),
            uv: WHITE_UV,
            color,
        });
        if i > 0 {
            let b = (2 * i) as u32;
            m.add_triangle(b - 2, b - 1, b);
            m.add_triangle(b - 1, b + 1, b);
        }
    }
    m
}

/// Maximum ueber alle drei Kanaele, mindestens 1.
pub fn norm_max(b: &HistogramBins) -> u32 {
    b.r.iter()
        .chain(&b.g)
        .chain(&b.b)
        .copied()
        .max()
        .unwrap_or(0)
        .max(1)
}

/// Zeichnet das Histogramm (`bins = None`: leere Flaeche).
pub fn show(ui: &mut Ui, bins: Option<&HistogramBins>) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2, theme::STONE_950);
    if let Some(b) = bins {
        let max = norm_max(b) as f32;
        for (kanal, farbe) in [&b.r, &b.g, &b.b].into_iter().zip(FILLS) {
            p.add(channel_mesh(rect, kanal, max, additive(farbe)));
        }
    }
    p.rect_stroke(
        rect,
        2,
        Stroke::new(1.0, theme::STONE_800),
        StrokeKind::Inside,
    );
    r.widget_info(|| WidgetInfo::labeled(Role::Image, true, strings::HISTOGRAM_LABEL));
    a11y::set_test_id(ui.ctx(), r.id, ids::HISTOGRAM);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normierung_ueber_alle_kanaele() {
        let b = HistogramBins {
            r: vec![1, 2],
            g: vec![7, 0],
            b: vec![3, 3],
            max: 7,
        };
        assert_eq!(norm_max(&b), 7);
        let leer = HistogramBins {
            r: vec![0; 4],
            g: vec![0; 4],
            b: vec![0; 4],
            max: 0,
        };
        assert_eq!(norm_max(&leer), 1);
    }

    #[test]
    fn flaeche_vom_boden_bis_zur_kurve() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(63.0, 80.0));
        let m = channel_mesh(rect, &[0, 10, 5], 10.0, Color32::WHITE);
        assert_eq!(m.vertices.len(), 6);
        assert_eq!(m.indices.len(), 12);
        // Spitze bei 38/40 der Hoehe.
        assert_eq!(m.vertices[2].pos, pos2(31.5, 80.0 - 76.0));
        assert!(
            m.vertices
                .iter()
                .skip(1)
                .step_by(2)
                .all(|v| v.pos.y == 80.0)
        );
        assert_eq!(additive(FILLS[0]).a(), 0, "additiv");
    }
}
