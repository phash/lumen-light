//! Groesse der Proxy-Textur (Ruling 7): lange Kante = Anzeigegroesse × DPR,
//! hoechstens 2560.

/// Hoechste lange Kante des Proxys.
pub const PROXY_MAX_LONG_EDGE: u32 = 2560;

/// f32-DPR wie 1.1 ist 1.10000002; so viel Ueberstand ergibt kein Pixel mehr.
const RUNDUNGS_SPIEL: f64 = 1e-3;

/// Lange Kante des Proxys fuer eine Anzeige mit `display_long_edge_px`
/// logischen Pixeln und Skalierung `dpr`: `min(2560, ceil(px · dpr))`,
/// mindestens 1. Eine unsinnige DPR (NaN, <= 0) ergibt 1.
pub fn proxy_long_edge(display_long_edge_px: u32, dpr: f32) -> u32 {
    let v = (f64::from(display_long_edge_px) * f64::from(dpr) - RUNDUNGS_SPIEL).ceil();
    if v >= f64::from(PROXY_MAX_LONG_EDGE) {
        PROXY_MAX_LONG_EDGE
    } else if v >= 1.0 {
        v as u32
    } else {
        // Auch NaN landet hier.
        1
    }
}
