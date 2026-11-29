//! Port von `frontend/src/editor/autoAdjust.ts` (Auto-Ton, Auto-WB) und der
//! WB-Pipette aus `pages/Editor.tsx` (`onCanvasClickForWb`, dort ohne eigenes
//! Modul).
//!
//! Eingabe ist das gerenderte 8-bit-sRGB-Bild (nach allen Reglern), vom
//! Aufrufer auf `ANALYSIS_SIZE` x `ANALYSIS_SIZE` verkleinert. Die Ergebnisse
//! sind absolute neue Reglerwerte (aktueller Wert + Delta, geklemmt);
//! nochmaliges Anwenden rueckt naeher ans Ziel.
//!
//! Rechenreihenfolge wie TS (`sum / n / 255`, Rec.-709-Summe von links), damit
//! die Statistik bitgleich ist. NaN-Semantik ueber `js::max`/`js::min`.

use serde::{Deserialize, Serialize};

use crate::adjustments::{AdjustmentKey, Adjustments, clamp_adjustment};
use crate::js;
use crate::tonemap::{TEMP_GAIN, TINT_GAIN};

/// Kantenlaenge, auf die das Web das Bild vor der Analyse staucht (ohne
/// Seitenverhaeltnis). Vertrag fuer den Aufrufer, `analyze_pixels` nimmt
/// jede Groesse.
pub const ANALYSIS_SIZE: u32 = 200;

/// Luminanz-Quantile und Kanalmittel, alles in 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistogramStats {
    /// Quantil 0.5 % der Luminanz.
    pub p005: f64,
    /// Median.
    pub p500: f64,
    /// Quantil 99.5 %.
    pub p995: f64,
    pub mean_r: f64,
    pub mean_g: f64,
    pub mean_b: f64,
    /// Mittel ohne Pixel unter dem 5- und ueber dem 95-%-Quantil (ganze Bins).
    pub trimmed_mean_r: f64,
    pub trimmed_mean_g: f64,
    pub trimmed_mean_b: f64,
}

/// `analyzePixels`. `None` bei weniger als 4 Bytes wie TS, zusaetzlich bei
/// einer Laenge, die kein Vielfaches von 4 ist (TS liest dort `undefined` und
/// rechnet NaN; bewusste Abweichung, Review Focus 3).
pub fn analyze_pixels(rgba: &[u8]) -> Option<HistogramStats> {
    if rgba.len() < 4 || !rgba.len().is_multiple_of(4) {
        return None;
    }
    // Luminanz-Histogramm mit 256 Bins und Kanalsummen pro Bin (Trimmed Mean
    // ohne zweiten Durchlauf).
    let mut bins = [0u32; 256];
    let mut bin_r = [0f64; 256];
    let mut bin_g = [0f64; 256];
    let mut bin_b = [0f64; 256];
    let (mut sum_r, mut sum_g, mut sum_b) = (0f64, 0f64, 0f64);
    for &[r, g, b, _] in rgba.as_chunks::<4>().0 {
        let (r, g, b) = (f64::from(r), f64::from(g), f64::from(b));
        sum_r += r;
        sum_g += g;
        sum_b += b;
        // Gewichte summieren zu 1: Index 0..=255.
        let lum = js::round(0.2126 * r + 0.7152 * g + 0.0722 * b) as usize;
        bins[lum] = bins[lum].wrapping_add(1);
        bin_r[lum] += r;
        bin_g[lum] += g;
        bin_b[lum] += b;
    }
    let n = (rgba.len() / 4) as f64;
    let total = n;
    let target005 = total * 0.005;
    let target050 = total * 0.05;
    let target500 = total * 0.5;
    let target950 = total * 0.95;
    let target995 = total * 0.995;
    let mut cum = 0f64;
    let (mut p005, mut p500, mut p995) = (0f64, 0f64, 0f64);
    let (mut trim_low, mut trim_high) = (0usize, 255usize);
    let (mut found_low, mut found_mid, mut found_trim_low, mut found_trim_high) =
        (false, false, false, false);
    for (i, &count) in bins.iter().enumerate() {
        cum += f64::from(count);
        if !found_low && cum >= target005 {
            p005 = i as f64 / 255.0;
            found_low = true;
        }
        if !found_trim_low && cum >= target050 {
            trim_low = i;
            found_trim_low = true;
        }
        if !found_mid && cum >= target500 {
            p500 = i as f64 / 255.0;
            found_mid = true;
        }
        if !found_trim_high && cum >= target950 {
            trim_high = i;
            found_trim_high = true;
        }
        if cum >= target995 {
            p995 = i as f64 / 255.0;
            break;
        }
    }

    let (mut t_count, mut t_r, mut t_g, mut t_b) = (0f64, 0f64, 0f64, 0f64);
    for i in trim_low..=trim_high {
        t_count += f64::from(bins[i]);
        t_r += bin_r[i];
        t_g += bin_g[i];
        t_b += bin_b[i];
    }
    // Rueckfall auf das ungetrimmte Mittel (bei gueltiger Eingabe praktisch tot,
    // wie in TS beibehalten).
    let use_trim = t_count > 0.0;
    let trimmed = |t: f64, s: f64| {
        if use_trim {
            t / t_count / 255.0
        } else {
            s / n / 255.0
        }
    };
    Some(HistogramStats {
        p005,
        p500,
        p995,
        mean_r: sum_r / n / 255.0,
        mean_g: sum_g / n / 255.0,
        mean_b: sum_b / n / 255.0,
        trimmed_mean_r: trimmed(t_r, sum_r),
        trimmed_mean_g: trimmed(t_g, sum_g),
        trimmed_mean_b: trimmed(t_b, sum_b),
    })
}

/// Ergebnis von `computeAutoTone` (`Partial<Adjustments>`): `contrast` nur,
/// wenn der Tonbereich schmal ist.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoTone {
    pub exposure: f64,
    pub whites: f64,
    pub blacks: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f64>,
}

impl AutoTone {
    /// Wie `{ ...current, ...autoTone }` im Editor.
    pub fn apply_to(&self, adj: &mut Adjustments) {
        adj.exposure = self.exposure;
        adj.whites = self.whites;
        adj.blacks = self.blacks;
        if let Some(c) = self.contrast {
            adj.contrast = c;
        }
    }
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    js::max(lo, js::min(hi, v))
}

/// `computeAutoTone`: Belichtung auf Median 0.45 (+-1.5 EV), Weiss anheben,
/// Schwarz absenken, Kontrast bei schmalem Bereich. Klemmgrenzen sind wie in
/// TS fest verdrahtet.
pub fn compute_auto_tone(stats: &HistogramStats, current: &Adjustments) -> AutoTone {
    let target_median = 0.45;
    let median = js::max(0.02, stats.p500);
    let d_exposure = clamp((target_median / median).log2(), -1.5, 1.5);
    let exposure = clamp(current.exposure + d_exposure, -5.0, 5.0);

    let d_whites = if stats.p995 < 0.85 {
        js::min(0.4, (0.95 - stats.p995) * 1.2)
    } else {
        0.0
    };
    let whites = clamp(current.whites + d_whites, -1.0, 1.0);

    let d_blacks = if stats.p005 > 0.15 {
        -js::min(0.3, (stats.p005 - 0.05) * 1.0)
    } else {
        0.0
    };
    let blacks = clamp(current.blacks + d_blacks, -1.0, 1.0);

    let range = stats.p995 - stats.p005;
    let contrast = (range < 0.5).then(|| {
        let d_contrast = (0.5 - range) * 0.5;
        clamp(current.contrast + d_contrast, -1.0, 1.0)
    });

    AutoTone {
        exposure,
        whites,
        blacks,
        contrast,
    }
}

/// Neue Temperatur/Tint (Auto-WB bzw. Pipette).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutoWb {
    pub temperature: f64,
    pub tint: f64,
}

impl AutoWb {
    pub fn apply_to(&self, adj: &mut Adjustments) {
        adj.temperature = self.temperature;
        adj.tint = self.tint;
    }
}

/// Gemeinsame Formel von Auto-WB und Pipette (in TS zweimal kopiert):
/// R/B ausgleichen, dann G gegen das R/B-Mittel; geteilt (nicht mal
/// Kehrwert, sonst nicht bitgleich) durch die Shader-Gains -> Slider-Delta.
fn wb_slider_delta(r: f64, g: f64, b: f64) -> (f64, f64) {
    let sum_rb = js::max(0.001, r + b);
    let d_temp_k = (b - r) / sum_rb;
    let r_eff = r * (1.0 + d_temp_k);
    let b_eff = b * (1.0 - d_temp_k);
    let mean_rb = (r_eff + b_eff) / 2.0;
    let d_tint_k = mean_rb / js::max(0.001, g) - 1.0;
    (d_temp_k / TEMP_GAIN, d_tint_k / TINT_GAIN)
}

/// `computeAutoWb`: Gray-World ueber das getrimmte Mittel, auf -1..1 geklemmt.
pub fn compute_auto_wb(stats: &HistogramStats, current: &Adjustments) -> AutoWb {
    let (d_temp, d_tint) = wb_slider_delta(
        stats.trimmed_mean_r,
        stats.trimmed_mean_g,
        stats.trimmed_mean_b,
    );
    AutoWb {
        temperature: clamp(current.temperature + d_temp, -1.0, 1.0),
        tint: clamp(current.tint + d_tint, -1.0, 1.0),
    }
}

/// WB-Pipette: ein Pixel des gerenderten Bildes soll neutral werden. Das Delta
/// kommt auf die aktuellen Regler und wird wie `setAdjustment` ueber
/// `clamp_adjustment` geklemmt (NaN -> Standardwert).
pub fn wb_from_pixel(rgb: [u8; 3], current: &Adjustments) -> AutoWb {
    let [r, g, b] = rgb.map(|v| f64::from(v) / 255.0);
    let (d_temp, d_tint) = wb_slider_delta(r, g, b);
    AutoWb {
        temperature: clamp_adjustment(AdjustmentKey::Temperature, current.temperature + d_temp),
        tint: clamp_adjustment(AdjustmentKey::Tint, current.tint + d_tint),
    }
}
