//! Zoom/Schwenk-Mathematik des Viewports, Einpassen, Bildschirm -> Bild-UV und
//! Vergleichs-Split (Spec "Zoom und Schwenken", "Vergleichs-Split").
//!
//! Koordinaten in logischen Pixeln. `pan` und Anker sind relativ zur
//! Viewport-Mitte wie im Web (`translate(pan) scale(zoom)` um die Mitte des
//! eingepassten Bildes, `EditorOverlayCanvas.tsx:114`). Zoom 1 = eingepasst.

use crate::js;
use crate::overlay_keys::{NudgeKey, nudge_delta};

/// Kleinster Zoom (`Editor.tsx:1008`).
pub const ZOOM_MIN: f64 = 0.1;
/// Groesster Zoom (`Editor.tsx:1008`).
pub const ZOOM_MAX: f64 = 10.0;
/// Faktor je Mausrad-Ereignis (`Editor.tsx:1007`).
pub const WHEEL_FACTOR: f64 = 1.1;
/// Faktor der Tasten `+`/`=` und `-` (`Editor.tsx:1233-1234`).
pub const KEY_ZOOM_FACTOR: f64 = 1.25;
/// Schwenk-Schritt von Umschalt+Pfeil (Spec "Zoom und Schwenken").
pub const PAN_STEP_PX: f64 = 40.0;
/// Rand um das eingepasste Bild (Web `p-8`).
pub const FIT_MARGIN_PX: f64 = 32.0;

/// Zoom und Schwenk des Viewports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f64,
    /// Verschiebung der Bildmitte gegen die Viewport-Mitte.
    pub pan: [f64; 2],
}

impl Default for View {
    fn default() -> Self {
        View {
            zoom: 1.0,
            pan: [0.0, 0.0],
        }
    }
}

/// Achsenparalleles Rechteck (linke obere Ecke + Groesse).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min: [f64; 2],
    pub size: [f64; 2],
}

impl Rect {
    fn center(&self) -> [f64; 2] {
        [
            self.min[0] + self.size[0] / 2.0,
            self.min[1] + self.size[1] / 2.0,
        ]
    }
}

fn clamp_zoom(z: f64) -> f64 {
    // `Math.max(0.1, Math.min(10, z))`
    js::max(ZOOM_MIN, js::min(ZOOM_MAX, z))
}

impl View {
    /// Mausrad (`Editor.tsx:1003-1023`): genau ein Schritt je Ereignis, nur das
    /// Vorzeichen von `delta_y` zaehlt (`< 0` = hinein). Anker am Cursor:
    /// `pan' = c - (c - pan) * ratio`, `c` relativ zur Viewport-Mitte, `ratio`
    /// aus dem geklemmten Zoom. Abweichung vom Web: `delta_y == 0` (reines
    /// Seitwaerts-Scrollen) aendert nichts, im Web zoomte es heraus.
    pub fn wheel(self, delta_y: f64, cursor_rel_center: [f64; 2]) -> View {
        if delta_y == 0.0 || delta_y.is_nan() {
            return self;
        }
        let factor = if delta_y < 0.0 {
            WHEEL_FACTOR
        } else {
            1.0 / WHEEL_FACTOR
        };
        self.zoom_at(factor, cursor_rel_center)
    }

    /// Zoom um `factor`, verankert an `anchor_rel_center` (Pinch,
    /// `Editor.tsx:1088-1097`, und Mausrad).
    pub fn zoom_at(self, factor: f64, anchor_rel_center: [f64; 2]) -> View {
        let next = clamp_zoom(self.zoom * factor);
        if next == self.zoom {
            // Am Anschlag ist ratio 1: Schwenk exakt behalten (die Anker-Formel
            // wuerde `c - (c - pan)` um wenige ulp verschieben).
            return self;
        }
        let ratio = next / self.zoom;
        let [cx, cy] = anchor_rel_center;
        View {
            zoom: next,
            pan: [
                cx - (cx - self.pan[0]) * ratio,
                cy - (cy - self.pan[1]) * ratio,
            ],
        }
    }

    /// Tasten `+`/`=` bzw. `-` (`zoomBy`, `Editor.tsx:1205-1215`): Faktor 1,25
    /// um die Viewport-Mitte, der Schwenk skaliert mit.
    pub fn key_zoom(self, zoom_in: bool) -> View {
        let factor = if zoom_in {
            KEY_ZOOM_FACTOR
        } else {
            1.0 / KEY_ZOOM_FACTOR
        };
        let next = clamp_zoom(self.zoom * factor);
        let ratio = next / self.zoom;
        View {
            zoom: next,
            pan: [self.pan[0] * ratio, self.pan[1] * ratio],
        }
    }

    /// Schwenk um `d` Pixel (Ziehen, Umschalt+Pfeile).
    pub fn pan_by(self, d: [f64; 2]) -> View {
        View {
            zoom: self.zoom,
            pan: [self.pan[0] + d[0], self.pan[1] + d[1]],
        }
    }

    /// `canResetView` negiert (`Editor.tsx:1582`): Zoom 1 und kein Schwenk.
    pub fn is_reset(&self) -> bool {
        self.zoom == 1.0 && self.pan[0] == 0.0 && self.pan[1] == 0.0
    }
}

/// Bild mit Seitenverhaeltnis in den Viewport minus `FIT_MARGIN_PX` je Seite
/// eingepasst und zentriert (Zoom 1). Zu kleiner Viewport oder Bild ohne
/// Flaeche: Groesse 0 in der Viewport-Mitte. Anders als das Web
/// (`max-w-full max-h-full`) wird auch vergroessert: der Proxy ist ohnehin auf
/// die Anzeige zugeschnitten.
pub fn fit_rect(viewport: Rect, image: [u32; 2]) -> Rect {
    let inner_w = (viewport.size[0] - 2.0 * FIT_MARGIN_PX).max(0.0);
    let inner_h = (viewport.size[1] - 2.0 * FIT_MARGIN_PX).max(0.0);
    let c = viewport.center();
    if image[0] == 0 || image[1] == 0 || inner_w <= 0.0 || inner_h <= 0.0 {
        return Rect {
            min: c,
            size: [0.0, 0.0],
        };
    }
    let (iw, ih) = (f64::from(image[0]), f64::from(image[1]));
    let scale = (inner_w / iw).min(inner_h / ih);
    let size = [iw * scale, ih * scale];
    Rect {
        min: [c[0] - size[0] / 2.0, c[1] - size[1] / 2.0],
        size,
    }
}

/// Angezeigtes Bildrechteck: eingepasstes Rechteck, um die Viewport-Mitte mit
/// `zoom` skaliert und um `pan` verschoben.
pub fn image_rect(viewport: Rect, image: [u32; 2], v: View) -> Rect {
    let fit = fit_rect(viewport, image);
    let c = viewport.center();
    let size = [fit.size[0] * v.zoom, fit.size[1] * v.zoom];
    Rect {
        min: [
            c[0] + v.pan[0] - size[0] / 2.0,
            c[1] + v.pan[1] - size[1] / 2.0,
        ],
        size,
    }
}

/// Bildschirmpunkt -> Bild-UV (0..1, Ursprung oben links); `None` ausserhalb
/// des Rechtecks (Raender gehoeren dazu) oder ohne Flaeche.
pub fn screen_to_uv(r: Rect, p: [f64; 2]) -> Option<[f64; 2]> {
    if !(r.size[0] > 0.0 && r.size[1] > 0.0) {
        return None;
    }
    let u = (p[0] - r.min[0]) / r.size[0];
    let v = (p[1] - r.min[1]) / r.size[1];
    ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some([u, v])
}

/// UV -> Texel (abgerundet, auf `size - 1` geklemmt). Groesse 0 gibt (0, 0).
pub fn uv_to_texel(uv: [f64; 2], size: [u32; 2]) -> [u32; 2] {
    let axis = |t: f64, n: u32| -> u32 {
        let last = n.saturating_sub(1);
        // `as` saettigt: NaN und negative Werte werden 0.
        ((t * f64::from(n)).floor() as u32).min(last)
    };
    [axis(uv[0], size[0]), axis(uv[1], size[1])]
}

/// Split-Position aus einer Zeiger-x-Koordinate, linear ueber das angezeigte
/// Bildrechteck, geklemmt 0..1 (`CompareSplitOverlay.tsx:38-45`). Ohne Breite
/// (Web: keine Aenderung) liefert sie die Mitte 0,5 statt NaN.
pub fn split_from_x(r: Rect, x: f64) -> f64 {
    if r.size[0].is_nan() || r.size[0] <= 0.0 {
        return 0.5;
    }
    js::max(0.0, js::min(1.0, (x - r.min[0]) / r.size[0]))
}

/// Tasten auf dem Split-Balken (`CompareSplitOverlay.tsx:59-71`): Pos1 = 0,
/// Ende = 1, Pfeil links/rechts ueber `nudge_delta` (Umschalt = gross),
/// geklemmt; alle anderen Tasten (auch hoch/runter) `None`.
pub fn split_key(split: f64, key: &NudgeKey) -> Option<f64> {
    let next = match key.key.as_str() {
        "Home" => 0.0,
        "End" => 1.0,
        "ArrowLeft" | "ArrowRight" => split + nudge_delta(key)?.0,
        _ => return None,
    };
    Some(js::max(0.0, js::min(1.0, next)))
}
