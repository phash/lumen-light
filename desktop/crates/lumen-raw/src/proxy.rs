//! Groesse der Proxy-Textur (Ruling 7): lange Kante = Anzeigegroesse × DPR,
//! hoechstens 2560. Dazu die Kante des Drag-Proxys (N3, Ruling 4).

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

/// Kleinste lange Kante des Drag-Proxys (ein kleinerer Proxy bleibt, wie er ist).
pub const DRAG_PROXY_MIN_EDGE: u32 = 960;

/// Lange Kante des Drag-Proxys (Ruling 4): `proxy_edge`, wenn hoechstens
/// 960, sonst `clamp(round(proxy_edge · 0,5), 960, proxy_edge)`. Ist das
/// Ergebnis gleich `proxy_edge`, braucht es keine zweite Textur.
pub fn drag_proxy_long_edge(proxy_edge: u32) -> u32 {
    if proxy_edge <= DRAG_PROXY_MIN_EDGE {
        return proxy_edge;
    }
    // round(e/2) mit .5 nach oben, wie f64::round fuer positive Werte.
    let halb = proxy_edge / 2 + proxy_edge % 2;
    halb.clamp(DRAG_PROXY_MIN_EDGE, proxy_edge)
}
