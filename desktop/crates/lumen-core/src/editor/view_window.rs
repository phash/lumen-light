//! Zoom-Kachelplan der Lupe (N7, Spec „Kachelplan“), rein und ohne
//! Geometrie.
//!
//! V = sichtbarer Bereich in Ausgabepixeln (Verschiebung links/oben +
//! Flaeche, auf das Ausgabebild geklemmt). R = V um `TILE_EXPAND` der
//! Flaechenbreite bzw. -hoehe je Seite erweitert und auf das Ausgabebild
//! geklemmt; die Flaeche von R ist hoechstens `TILE_CAP_PX` (mit
//! Entrauschen `TILE_CAP_DENOISE_PX`). Reicht der Deckel nicht, wird die
//! Erweiterung symmetrisch und im Seitenverhaeltnis der Flaeche kleiner,
//! nie V. Das Quellfenster zu R rechnet der Aufrufer mit N8
//! `lumen_gpu::source_window(params, src_size, out_full, plan.render.to_array())`.

/// Erweiterung von R je Seite als Anteil der Flaechenbreite bzw. -hoehe.
pub const TILE_EXPAND: f64 = 0.25;
/// Deckel fuer die Flaeche von R ohne Entrauschen (Pixel).
pub const TILE_CAP_PX: u64 = 12_000_000;
/// Deckel fuer die Flaeche von R mit Entrauschen (Pixel; N5-Puffersatz).
pub const TILE_CAP_DENOISE_PX: u64 = 6_000_000;

/// Achsenparalleles Rechteck in Ausgabepixeln.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PxRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl PxRect {
    /// `[x, y, w, h]` (Form von `RenderRef::out_tile` und `source_window`).
    pub fn to_array(self) -> [u32; 4] {
        [self.x, self.y, self.w, self.h]
    }

    fn area(self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }
}

/// Sichtbarer Bereich V und Render-Bereich R (R umfasst V).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoomTilePlan {
    pub visible: PxRect,
    pub render: PxRect,
}

/// Plan fuer Verschiebung `scroll` (links, oben in Ausgabepixeln, wie
/// `library::zoom::scroll_for_anchor`), Flaeche `view_px` (physische Pixel),
/// Ausgabegroesse `out_full`; `denoise` waehlt den Deckel.
pub fn zoom_tile_plan(
    scroll: [f64; 2],
    view_px: [u32; 2],
    out_full: [u32; 2],
    denoise: bool,
) -> ZoomTilePlan {
    let visible = sichtbar(scroll, view_px, out_full);
    let cap = if denoise {
        TILE_CAP_DENOISE_PX
    } else {
        TILE_CAP_PX
    };
    let voll = [erweiterung(visible.w), erweiterung(visible.h)];
    let mit = |e: [u32; 2]| erweitert(visible, e, out_full);
    let render = if mit(voll).area() <= cap.max(visible.area()) {
        mit(voll)
    } else if visible.area() >= cap {
        visible
    } else {
        // Groesster Schritt k in 0..=m mit Flaeche <= Deckel; die Flaeche
        // waechst monoton mit k (k = 0 ist V und passt).
        let m = voll[0].max(voll[1]);
        let schritt = |k: u32| {
            [
                (u64::from(voll[0]) * u64::from(k) / u64::from(m)) as u32,
                (u64::from(voll[1]) * u64::from(k) / u64::from(m)) as u32,
            ]
        };
        let (mut lo, mut hi) = (0u32, m);
        while lo < hi {
            let mitte = lo + (hi - lo).div_ceil(2);
            if mit(schritt(mitte)).area() <= cap {
                lo = mitte;
            } else {
                hi = mitte - 1;
            }
        }
        mit(schritt(lo))
    };
    ZoomTilePlan { visible, render }
}

/// V: Flaeche auf das Bild gekappt, Verschiebung abgerundet und geklemmt
/// (negativ oder nicht endlich = 0).
fn sichtbar(scroll: [f64; 2], view_px: [u32; 2], out_full: [u32; 2]) -> PxRect {
    let achse = |pos: f64, view: u32, total: u32| {
        let w = view.min(total);
        let rest = total - w;
        let p = if pos.is_finite() && pos > 0.0 {
            pos.floor().min(f64::from(rest)) as u32
        } else {
            0
        };
        (p, w)
    };
    let (x, w) = achse(scroll[0], view_px[0], out_full[0]);
    let (y, h) = achse(scroll[1], view_px[1], out_full[1]);
    PxRect { x, y, w, h }
}

/// Volle Erweiterung je Seite: `TILE_EXPAND` der Seitenlaenge, gerundet.
fn erweiterung(seite: u32) -> u32 {
    (f64::from(seite) * TILE_EXPAND).round() as u32
}

/// V um `e` je Seite erweitert und auf `[0, out_full]` geklemmt.
fn erweitert(v: PxRect, e: [u32; 2], out_full: [u32; 2]) -> PxRect {
    let x0 = v.x.saturating_sub(e[0]);
    let y0 = v.y.saturating_sub(e[1]);
    let x1 = (v.x + v.w).saturating_add(e[0]).min(out_full[0]);
    let y1 = (v.y + v.h).saturating_add(e[1]).min(out_full[1]);
    PxRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}
