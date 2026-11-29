//! Port von `frontend/src/editor/histogram.ts`: RGB-Histogramm aus RGBA8-Pixeln
//! (Alpha wird ignoriert). Verkleinern und GPU-Readback macht der Aufrufer.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::js;

/// Standard-Anzahl der Bins pro Kanal.
pub const HISTOGRAM_BIN_COUNT: usize = 64;

/// Zaehler pro Kanal plus groesster Zaehler (fuer die Skalierung, mindestens 1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistogramBins {
    pub r: Vec<u32>,
    pub g: Vec<u32>,
    pub b: Vec<u32>,
    pub max: u32,
}

/// Fehlertexte wie die Exceptions in TS.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum HistogramError {
    #[error("binCount muss in (0, 256] liegen, war {0}")]
    InvalidBinCount(usize),
    #[error("Pixel-Daten muessen ein Vielfaches von 4 (RGBA) sein")]
    NotRgba { len: usize },
}

/// `computeHistogram`: erst `bin_count` (1..=256) pruefen, dann die Laenge.
/// Ein leerer Puffer ist gueltig (alle Bins 0, `max` 1).
pub fn compute_histogram(rgba: &[u8], bin_count: usize) -> Result<HistogramBins, HistogramError> {
    if bin_count == 0 || bin_count > 256 {
        return Err(HistogramError::InvalidBinCount(bin_count));
    }
    if !rgba.len().is_multiple_of(4) {
        return Err(HistogramError::NotRgba { len: rgba.len() });
    }
    let mut r = vec![0u32; bin_count];
    let mut g = vec![0u32; bin_count];
    let mut b = vec![0u32; bin_count];
    // f64 wie TS: bei nicht ganzzahligem 256 / binCount (z. B. 3) zaehlt die
    // Rundung von shift mit.
    let shift = 256.0 / bin_count as f64;
    let last = (bin_count - 1) as f64;
    let index = |v: u8| js::min(last, (f64::from(v) / shift).floor()) as usize;
    for &[pr, pg, pb, _] in rgba.as_chunks::<4>().0 {
        // Uint32Array laeuft bei 2^32 ueber; praktisch unerreichbar.
        let ri = index(pr);
        let gi = index(pg);
        let bi = index(pb);
        r[ri] = r[ri].wrapping_add(1);
        g[gi] = g[gi].wrapping_add(1);
        b[bi] = b[bi].wrapping_add(1);
    }
    let max = r.iter().chain(&g).chain(&b).copied().max().unwrap_or(0);
    Ok(HistogramBins {
        r,
        g,
        b,
        max: if max == 0 { 1 } else { max },
    })
}
