//! Auto-Begradigen (Port von `frontend/src/editor/autoStraighten.ts`, E5).
//!
//! Sobel-Gradient pro Pixel, Kantenrichtung = Gradient + 90 Grad, gefaltet auf
//! die naechste Achse; nur Tilts in (-10, +10) Grad stimmen magnitudengewichtet
//! in 0,5-Grad-Bins ab. Der geglaettete Peak-Bin ist der dominante Tilt, sein
//! negierter Mittelpunkt der Korrekturwinkel (vereinfachte Hough-Transform nur
//! ueber den Winkel).
//!
//! Bit-Treue zu TS (Inventar, Risiken der Gruppe `analysis`):
//! - Luminanz und Bins sind in TS `Float32Array`: die Luminanz wird in f64
//!   gerechnet und als f32 gespeichert, jeder Bin-Zuwachs ist
//!   `f32(f64(bin) + mag)`. `gx`, `gy`, `mag` und `total_weight` bleiben f64.
//! - Reihenfolge y aussen, x innen, sequenziell (f32-Summen haengen davon ab).
//! - Peak per expliziter Schleife mit strikt `>`: der niedrigste Bin gewinnt.
//! - `atan2` kommt aus der System-libm statt aus V8 (fdlibm); ein Sample genau
//!   an einer Bin- oder Schnittgrenze kann damit im Prinzip kippen.
//!
//! Der Aufrufer skaliert das Bild vorher auf 256x256 (quadratisch, ohne
//! Seitenverhaeltnis, wie im Web). Laengere Puffer werden akzeptiert, gelesen
//! werden nur die ersten 256x256 Pixel; Alpha wird ignoriert.
use serde::{Deserialize, Serialize};

/// Kantenlaenge des Analysebilds in Pixeln.
pub const ANALYSIS_SIZE: usize = 256;
/// Groesster erkannter Tilt in Grad (offenes Intervall).
pub const MAX_TILT_DEG: f64 = 10.0;
/// Bin-Breite in Grad.
pub const BIN_DEG: f64 = 0.5;
/// `Math.round(2 * MAX_TILT_DEG / BIN_DEG)`.
pub const BIN_COUNT: usize = 40;
/// Mindest-Confidence, ab der der Editor die Korrektur anwendet
/// (aus `Editor.tsx` `onAutoStraighten`, hier geteilt fuer die Desktop-App).
pub const MIN_APPLY_CONFIDENCE: f64 = 0.15;

const SOBEL_MIN_MAGNITUDE: f64 = 0.04;
const MIN_EDGE_PIXELS: u32 = 200;
const MIN_TOTAL_WEIGHT: f64 = 5.0;

// BIN_COUNT muss zu MAX_TILT_DEG/BIN_DEG passen (TS rechnet es aus).
const _: () = assert!(BIN_COUNT == 40);

/// Ergebnis der Analyse (Wire-Form wie TS `StraightenResult`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StraightenResult {
    /// Korrekturwinkel im Bogenmass (negierter Tilt), direkt fuer den Geradeausrichten-Regler.
    pub angle_rad: f64,
    /// 0..1, hoeher = klarerer Peak.
    pub confidence: f64,
    /// Anzahl beruecksichtigter Kanten-Samples.
    pub edge_pixels: u32,
}

/// Analysiert einen RGBA8-Puffer von `ANALYSIS_SIZE x ANALYSIS_SIZE` Pixeln
/// (zeilenweise, y nach unten). `None` bei zu kurzem Puffer oder zu wenig Kanten.
pub fn analyze_straighten_angle(rgba: &[u8]) -> Option<StraightenResult> {
    let n = ANALYSIS_SIZE;
    if rgba.len() < n * n * 4 {
        return None;
    }

    // Luminanz in f64 rechnen, als f32 speichern (Float32Array).
    #[allow(clippy::cast_possible_truncation)]
    let lum: Vec<f32> = rgba[..n * n * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let r = f64::from(p[0]) / 255.0;
            let g = f64::from(p[1]) / 255.0;
            let b = f64::from(p[2]) / 255.0;
            (0.2126 * r + 0.7152 * g + 0.0722 * b) as f32
        })
        .collect();
    let at = |i: usize| f64::from(lum[i]);

    let mut bins = [0.0f32; BIN_COUNT];
    let mut total_weight = 0.0f64;
    let mut edge_pixels: u32 = 0;

    for y in 1..n - 1 {
        for x in 1..n - 1 {
            let i = y * n + x;
            let a = at(i - n - 1);
            let b2 = at(i - n);
            let c = at(i - n + 1);
            let d = at(i - 1);
            let f = at(i + 1);
            let g = at(i + n - 1);
            let h = at(i + n);
            let j = at(i + n + 1);
            // Gleiche Operationsreihenfolge wie TS (links nach rechts).
            let gx = -a - 2.0 * d - g + c + 2.0 * f + j;
            let gy = -a - 2.0 * b2 - c + g + 2.0 * h + j;
            let mag = (gx * gx + gy * gy).sqrt();
            if mag < SOBEL_MIN_MAGNITUDE {
                continue;
            }

            // Linienrichtung = senkrecht zum Gradienten, modulo 180 Grad.
            let mut a_deg =
                ((gy.atan2(gx) + std::f64::consts::PI / 2.0) * 180.0) / std::f64::consts::PI;
            // aDeg + 540 ist positiv: `%` (fmod) wie in JS.
            a_deg = ((a_deg + 540.0) % 180.0) - 90.0;
            let tilt = if a_deg > 45.0 {
                a_deg - 90.0
            } else if a_deg < -45.0 {
                a_deg + 90.0
            } else {
                a_deg
            };
            if tilt <= -MAX_TILT_DEG || tilt >= MAX_TILT_DEG {
                continue;
            }

            // Math.min(BIN_COUNT - 1, Math.max(0, floor(...))); tilt ist endlich.
            let raw = ((tilt + MAX_TILT_DEG) / BIN_DEG).floor();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let bin = raw.clamp(0.0, (BIN_COUNT - 1) as f64) as usize;
            #[allow(clippy::cast_possible_truncation)]
            {
                bins[bin] = (f64::from(bins[bin]) + mag) as f32;
            }
            total_weight += mag;
            edge_pixels += 1;
        }
    }

    // Weniger als 200 Samples oder Gewicht < 5: Aussage zu unsicher.
    if edge_pixels < MIN_EDGE_PIXELS || total_weight < MIN_TOTAL_WEIGHT {
        return None;
    }

    let best = peak_bin(&bins);
    #[allow(clippy::cast_precision_loss)]
    let tilt_deg = (best as f64 + 0.5) * BIN_DEG - MAX_TILT_DEG;
    // Korrektur: negieren, damit Anwenden den Tilt aufhebt.
    let angle_rad = (-tilt_deg * std::f64::consts::PI) / 180.0;
    // Confidence: Anteil des Peak-Bins samt Nachbarn am Gesamtgewicht.
    let peak_neighbor = f64::from(bins[best])
        + if best > 0 {
            f64::from(bins[best - 1])
        } else {
            0.0
        }
        + if best < BIN_COUNT - 1 {
            f64::from(bins[best + 1])
        } else {
            0.0
        };
    #[allow(clippy::cast_precision_loss)]
    let scale = BIN_COUNT as f64 / 6.0;
    let confidence = crate::js::min(1.0, peak_neighbor / total_weight * scale);
    Some(StraightenResult {
        angle_rad,
        confidence,
        edge_pixels,
    })
}

/// Anwendungsregel des Knopfs (`Editor.tsx` `onAutoStraighten`): `None` =
/// nichts tun (kein Ergebnis oder `confidence < MIN_APPLY_CONFIDENCE`), sonst
/// neuer Winkel = `current + angle_rad`. Geklemmt wird erst in
/// `set_straighten_angle`.
pub fn next_straighten_angle(current: f64, r: Option<&StraightenResult>) -> Option<f64> {
    let r = r?;
    if r.confidence < MIN_APPLY_CONFIDENCE {
        return None;
    }
    Some(current + r.angle_rad)
}

/// Bin mit dem hoechsten mit [0.5, 1, 0.5] geglaetteten Wert. Strikt `>` ab -1
/// wie in TS: bei Gleichstand gewinnt der niedrigste Index (nicht `max_by`,
/// das liefert das letzte Maximum).
#[doc(hidden)]
pub fn peak_bin(bins: &[f32; BIN_COUNT]) -> usize {
    let mut best_bin = 0;
    let mut best_smoothed = -1.0f64;
    for b in 0..BIN_COUNT {
        let left = if b > 0 { f64::from(bins[b - 1]) } else { 0.0 };
        let right = if b < BIN_COUNT - 1 {
            f64::from(bins[b + 1])
        } else {
            0.0
        };
        let v = f64::from(bins[b]) + 0.5 * left + 0.5 * right;
        if v > best_smoothed {
            best_smoothed = v;
            best_bin = b;
        }
    }
    best_bin
}
