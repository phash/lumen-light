//! Port von `frontend/src/library/zoom.ts`: 1:1-Zoom der Lupe.
//!
//! Der Ausschnitt wird als Anker (0..1 relativ zum Bild) gefuehrt, damit ein
//! Quellwechsel (Vorschau -> Original) dieselbe Stelle zeigt. Klemmen ueber
//! `js::min`/`js::max` (NaN setzt sich durch, wie `Math.min`/`Math.max`).

use serde::{Deserialize, Serialize};

use crate::js;

/// Ankerpunkt als Bruchteil des Bildes (0..1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoomAnchor {
    pub x: f64,
    pub y: f64,
}

/// Bildmitte.
pub const CENTER_ANCHOR: ZoomAnchor = ZoomAnchor { x: 0.5, y: 0.5 };

/// Quelle des Zooms: Original (JPEG/PNG) oder die 1600-px-Vorschau (RAW/TIFF).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ZoomSource {
    Original,
    Preview,
}

/// `zoomSourceKind`: nur exakt `image/jpeg` und `image/png` (Gross-/
/// Kleinschreibung zaehlt) sind Originale.
pub fn zoom_source_kind(content_type: &str) -> ZoomSource {
    match content_type {
        "image/jpeg" | "image/png" => ZoomSource::Original,
        _ => ZoomSource::Preview,
    }
}

/// Rechteck des eingepassten Bildes (wie `getBoundingClientRect`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// Scroll-Masse des Zoom-Bereichs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollBox {
    pub scroll_width: f64,
    pub scroll_height: f64,
    pub client_width: f64,
    pub client_height: f64,
}

fn clamp01(v: f64) -> f64 {
    js::min(1.0, js::max(0.0, v))
}

/// Klickpunkt relativ zum Bild, geklemmt auf 0..1; Breite oder Hoehe <= 0
/// liefert die Mitte (NaN-Groessen nicht, wie TS).
pub fn anchor_from_point(rect: Rect, x: f64, y: f64) -> ZoomAnchor {
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return CENTER_ANCHOR;
    }
    ZoomAnchor {
        x: clamp01((x - rect.left) / rect.width),
        y: clamp01((y - rect.top) / rect.height),
    }
}

/// Scroll-Position (links, oben), die den Anker mittig zeigt, im gueltigen
/// Bereich und auf ganze Pixel gerundet (`Math.round`).
pub fn scroll_for_anchor(anchor: ZoomAnchor, b: ScrollBox) -> (f64, f64) {
    let axis = |frac: f64, total: f64, view: f64| {
        js::round(js::min(
            js::max(0.0, total - view),
            js::max(0.0, frac * total - view / 2.0),
        ))
    };
    (
        axis(anchor.x, b.scroll_width, b.client_width),
        axis(anchor.y, b.scroll_height, b.client_height),
    )
}

/// Umkehrung: welcher Bildpunkt steht gerade in der Mitte? Leerer Inhalt
/// (Gesamtgroesse <= 0) liefert 0.5.
pub fn anchor_for_scroll(left: f64, top: f64, b: ScrollBox) -> ZoomAnchor {
    let axis = |pos: f64, total: f64, view: f64| {
        if total > 0.0 {
            clamp01((pos + view / 2.0) / total)
        } else {
            0.5
        }
    };
    ZoomAnchor {
        x: axis(left, b.scroll_width, b.client_width),
        y: axis(top, b.scroll_height, b.client_height),
    }
}
