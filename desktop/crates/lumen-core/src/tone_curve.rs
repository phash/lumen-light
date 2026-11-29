//! Tonkurve (Port von `frontend/src/editor/toneCurve.ts`): monotone kubische
//! Hermite-Interpolation nach Fritsch-Carlson und die 256er-LUT fuer den
//! Shader. Rechenreihenfolge und Schwellen 1:1 wie TS, damit die LUT
//! bitgleich bleibt.
//!
//! Abweichungen (TS wirft dort, Rust darf nicht abstuerzen):
//! - leere Kurve: die LUT ist die Identitaet `lut[i] = i` (wie die
//!   WebGL-Starttextur); `evaluate` klemmt x wie in TS.
//! - Kurve mit einem Punkt und x = NaN: `evaluate` gibt NaN zurueck.

use crate::adjustments::{ToneCurve, ToneCurvePoint};
use crate::js;

pub const TONE_CURVE_LUT_SIZE: usize = 256;

/// Schwelle fuer entartete Abstaende (Sekante, Segmentbreite).
const DEGENERATE_EPS: f64 = 1e-9;

fn clamp01(v: f64) -> f64 {
    js::max(0.0, js::min(1.0, v))
}

/// Tangenten m_i nach Fritsch-Carlson. Die Korrektur laeuft bewusst
/// sequenziell: Schritt i ueberschreibt m[i+1], das Schritt i+1 liest.
/// Fuer die Integrationstests sichtbar, nicht Teil der API.
#[doc(hidden)]
pub fn tangents(points: &[ToneCurvePoint]) -> Vec<f64> {
    let n = points.len();
    let mut m = vec![0.0; n];
    if n < 2 {
        return m;
    }

    // Sekantensteigungen
    let d: Vec<f64> = points
        .windows(2)
        .map(|w| {
            let dx = w[1].x - w[0].x;
            if dx > DEGENERATE_EPS {
                (w[1].y - w[0].y) / dx
            } else {
                0.0
            }
        })
        .collect();

    // Initiale Tangenten; Vorzeichenwechsel oder Null-Sekante -> waagerecht
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        m[i] = if d[i - 1] * d[i] <= 0.0 {
            0.0
        } else {
            (d[i - 1] + d[i]) / 2.0
        };
    }

    // Fritsch-Carlson-Korrektur fuer Monotonie
    for i in 0..n - 1 {
        let dk = d[i];
        if dk.abs() < DEGENERATE_EPS {
            m[i] = 0.0;
            m[i + 1] = 0.0;
            continue;
        }
        let a = m[i] / dk;
        let b = m[i + 1] / dk;
        let s = a * a + b * b;
        if s > 9.0 {
            let t = 3.0 / s.sqrt();
            m[i] = t * a * dk;
            m[i + 1] = t * b * dk;
        }
    }
    m
}

/// Hermite-Basis, Summationsreihenfolge wie TS.
fn hermite(p0: ToneCurvePoint, p1: ToneCurvePoint, m0: f64, m1: f64, h: f64, t: f64) -> f64 {
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    h00 * p0.y + h10 * h * m0 + h01 * p1.y + h11 * h * m1
}

/// Kurve mit einmal berechneten Tangenten (ersetzt den WeakMap-Cache in TS).
#[derive(Clone, Debug)]
pub struct PreparedToneCurve<'a> {
    points: &'a [ToneCurvePoint],
    tangents: Vec<f64>,
}

impl<'a> PreparedToneCurve<'a> {
    pub fn new(curve: &'a ToneCurve) -> Self {
        Self {
            points: &curve.points,
            tangents: tangents(&curve.points),
        }
    }

    /// `evaluateToneCurve`: vor dem ersten bzw. nach dem letzten Punkt auf
    /// dessen y geklemmt, Ergebnis immer auf 0..1 (NaN bleibt NaN).
    pub fn evaluate(&self, x: f64) -> f64 {
        let pts = self.points;
        let n = pts.len();
        let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
            return clamp01(x);
        };
        if x <= first.x {
            return clamp01(first.y);
        }
        if x >= last.x {
            return clamp01(last.y);
        }
        if n < 2 {
            // Nur bei NaN erreichbar; TS wirft hier.
            return clamp01(x);
        }

        // Segment finden (strikt <: x auf einem Knoten bleibt im linken Segment)
        let mut i = 0;
        while i < n - 1 && pts[i + 1].x < x {
            i += 1;
        }
        let Some((&p0, &p1)) = pts.get(i).zip(pts.get(i + 1)) else {
            // Nur bei unsortierten bzw. NaN-Punkten denkbar; TS wirft hier.
            return clamp01(x);
        };
        let h = p1.x - p0.x;
        if h < DEGENERATE_EPS {
            return clamp01(p0.y);
        }
        let t = (x - p0.x) / h;
        clamp01(hermite(
            p0,
            p1,
            self.tangents[i],
            self.tangents[i + 1],
            h,
            t,
        ))
    }

    /// `computeToneCurveLut`: lut[i] = round(clamp01(y(i/255)) * 255), mit
    /// monoton mitlaufendem Segmentzeiger wie in TS.
    pub fn lut(&self) -> [u8; TONE_CURVE_LUT_SIZE] {
        let mut lut = [0u8; TONE_CURVE_LUT_SIZE];
        let pts = self.points;
        let n = pts.len();
        let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
            // Abweichung: TS wirft bei leerer Kurve; hier Identitaet.
            for (i, b) in lut.iter_mut().enumerate() {
                *b = i as u8;
            }
            return lut;
        };
        let mut seg = 0;
        for (i, b) in lut.iter_mut().enumerate() {
            let x = i as f64 / (TONE_CURVE_LUT_SIZE - 1) as f64;
            while seg + 2 < n && pts[seg + 1].x < x {
                seg += 1;
            }
            let y = if x <= first.x {
                first.y
            } else if x >= last.x {
                last.y
            } else if seg + 1 < n {
                let p0 = pts[seg];
                let p1 = pts[seg + 1];
                let h = p1.x - p0.x;
                let t = if h > DEGENERATE_EPS {
                    (x - p0.x) / h
                } else {
                    0.0
                };
                hermite(p0, p1, self.tangents[seg], self.tangents[seg + 1], h, t)
            } else {
                // Ein Punkt mit x = NaN; TS wirft hier.
                x
            };
            // `as u8` bildet NaN auf 0 ab, wie die Zuweisung an ein Uint8Array.
            *b = js::max(0.0, js::min(255.0, js::round(clamp01(y) * 255.0))) as u8;
        }
        lut
    }
}

/// `evaluateToneCurve` ohne vorbereitete Tangenten (berechnet sie je Aufruf).
pub fn evaluate_tone_curve(curve: &ToneCurve, x: f64) -> f64 {
    PreparedToneCurve::new(curve).evaluate(x)
}

/// `computeToneCurveLut`; leere Kurve -> Identitaet (TS wirft).
pub fn compute_tone_curve_lut(curve: &ToneCurve) -> [u8; TONE_CURVE_LUT_SIZE] {
    PreparedToneCurve::new(curve).lut()
}
