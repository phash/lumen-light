//! Nativer 1:1-Zoom der Lupe (N7 Task 6, Spec „1:1-Zoom“, Manuel O2 = a):
//! ein Pixel des entwickelten Ausgabebildes (volle Quelle, nach Zuschnitt und
//! Drehung) = ein physisches Bildschirmpixel. Flaeche, Anker, Verschiebung
//! und Kachelplan rechnen in physischen Pixeln.
//!
//! Reine Teile: Lage des Bildes in der Flaeche (`layout`), Kachel-Schluessel
//! und der Ein-Eintrag-Cache (`TileKey`, `TileCache`, Naht fuer N11a,
//! Spec „Plugin-Nahtstellen“), Zustand der Lupe im Zoom (`ZoomView`).
//! Die Kachel selbst rendert `logic()` ueber `RenderSlot::Tile`
//! (`PrepareJob::Tile` auf `lumen-loupe-prep`, Ruling 5).

use egui::Rect;
use lumen_core::editor::view_window::PxRect;
use lumen_core::library::zoom::{ScrollBox, ZoomAnchor, scroll_for_anchor};

/// Ab diesem Weg (|dx| + |dy|, Punkte) ist ein Druecken ein Ziehen, darunter
/// ein Klick (Spec „Ein/aus“, „Verschieben“).
pub const DRAG_THRESHOLD_PX: f32 = 4.0;

/// Schluessel einer gerenderten Kachel: Bild, Edit-Stand, ganze Ausgabe und
/// Kachel darin (Naht fuer die Plugin-Kachel-LRU von N11a).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct TileKey {
    pub image: i64,
    pub edit_hash: [u8; 32],
    pub out_size: [u32; 2],
    pub out_tile: [u32; 4],
}

impl TileKey {
    /// Kachel desselben Bildes, Edit-Stands und derselben Ausgabe, die den
    /// sichtbaren Bereich `v` ganz umschliesst.
    pub fn covers(&self, image: i64, edit_hash: &[u8; 32], out_size: [u32; 2], v: PxRect) -> bool {
        let [x, y, w, h] = self.out_tile;
        self.image == image
            && self.edit_hash == *edit_hash
            && self.out_size == out_size
            && v.x >= x
            && v.y >= y
            && u64::from(v.x) + u64::from(v.w) <= u64::from(x) + u64::from(w)
            && u64::from(v.y) + u64::from(v.h) <= u64::from(y) + u64::from(h)
    }

    /// Wie `covers` fuer den sichtbaren Bereich `v` (gleiche Form, `out_tile`
    /// = V).
    pub fn covers_key(&self, v: &TileKey) -> bool {
        let [x, y, w, h] = v.out_tile;
        self.covers(v.image, &v.edit_hash, v.out_size, PxRect { x, y, w, h })
    }
}

/// Kachel-Cache der Lupe: ein Eintrag (die Kachel im Platz `Tile`). N11a
/// haengt hier eine LRU mit mehr Eintraegen an.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TileCache {
    entry: Option<TileKey>,
}

impl TileCache {
    pub fn get(&self) -> Option<&TileKey> {
        self.entry.as_ref()
    }

    pub fn put(&mut self, k: TileKey) {
        self.entry = Some(k);
    }

    pub fn clear(&mut self) {
        self.entry = None;
    }
}

/// Rueckfall bei fehlendem Grafikspeicher (Spec „Fehlerbehandlung“).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OomStage {
    /// Kachel mit Erweiterung.
    #[default]
    Normal,
    /// Erste Kachel scheiterte: R ohne Erweiterung (= V).
    Half,
    /// Auch die scheiterte: nur noch die Vorschau, vergroessert.
    Preview,
}

/// Zustand der Lupe im Zoom (gehoert zum aktuellen Bild `image`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ZoomView {
    /// Bild, fuer das der Zustand gilt (0 = Zoom aus).
    pub image: i64,
    /// Bildflaeche in physischen Pixeln (letzter Frame, auch eingepasst).
    pub view_px: [u32; 2],
    /// Ganze Ausgabe in physischen Pixeln (aus `logic()`); `None` ohne
    /// irgendein Bild.
    pub total: Option<[u32; 2]>,
    /// Die Kachel im Platz `Tile` (gerendert).
    pub cache: TileCache,
    /// Auftrag unterwegs: Generation und Schluessel.
    pub pending: Option<(u64, TileKey)>,
    /// Was gerade sichtbar ist (Form `TileKey`, `out_tile` = V); `None`
    /// ohne `Full`.
    pub visible: Option<TileKey>,
    pub oom: OomStage,
    /// Kachel scheiterte aus anderem Grund als Grafikspeicher: keine
    /// weiteren Auftraege fuer dieses Bild, Vorschau bleibt.
    pub failed: bool,
    /// Proxy-GPU-Quelle des aktuellen Bildes ist im Zoom frei.
    pub released: bool,
}

impl ZoomView {
    /// Zoom laeuft fuer ein Bild.
    pub fn active(&self) -> bool {
        self.image != 0
    }
}

/// Was der letzte Frame im Zoom gezeichnet hat (Punkte; Tests, Diagnose).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomDrawn {
    pub ppp: f32,
    /// Bildflaeche (`loupe-zoom-viewport`).
    pub viewport: Rect,
    /// Das ganze Ausgabebild in 1:1 (unbeschnitten, Ecke auf dem physischen
    /// Raster).
    pub image: Rect,
    /// Das hochskalierte Proxy- bzw. Cache-Bild liegt darunter.
    pub base: bool,
    /// Rechteck der Kachel (`None` ohne Kachel).
    pub tile: Option<Rect>,
}

/// Lage des Bildes in der Flaeche: Verschiebung (links/oben, physische
/// Pixel, wie `scroll_for_anchor`) und Versatz der linken oberen Bildecke
/// zur Flaeche (physische Pixel; zentriert, wenn das Bild schmaler bzw.
/// niedriger ist als die Flaeche).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub scroll: [f64; 2],
    pub offset: [f64; 2],
}

/// Scroll-Masse fuer `scroll_for_anchor`/`anchor_for_scroll`.
pub fn scroll_box(total: [u32; 2], view: [u32; 2]) -> ScrollBox {
    ScrollBox {
        scroll_width: f64::from(total[0]),
        scroll_height: f64::from(total[1]),
        client_width: f64::from(view[0]),
        client_height: f64::from(view[1]),
    }
}

/// Lage fuer Anker `a`, ganzes Bild `total`, Flaeche `view`.
pub fn layout(a: ZoomAnchor, total: [u32; 2], view: [u32; 2]) -> Layout {
    let (l, t) = scroll_for_anchor(a, scroll_box(total, view));
    layout_scroll([l, t], total, view)
}

/// Lage fuer eine Verschiebung `scroll` (geklemmt, ganze Pixel).
pub fn layout_scroll(scroll: [f64; 2], total: [u32; 2], view: [u32; 2]) -> Layout {
    let achse = |s: f64, t: u32, v: u32| {
        if t <= v {
            (0.0, f64::from((v - t) / 2))
        } else {
            let s = s.round().clamp(0.0, f64::from(t - v));
            (s, -s)
        }
    };
    let (sx, ox) = achse(scroll[0], total[0], view[0]);
    let (sy, oy) = achse(scroll[1], total[1], view[1]);
    Layout {
        scroll: [sx, sy],
        offset: [ox, oy],
    }
}

/// Ganze Ausgabe ohne `Full` (Spec „Ablauf beim Einschalten“ 2, Ruling 15):
/// Bild der Groesse `shown` (Proxy-Ausgabe bzw. Cache-Bild) auf die lange
/// Kante `full_long` der Originaldatei vergroessert (nie verkleinert);
/// ohne Kante bleibt es bei `shown` (1:1 der Vorschau).
pub fn upscaled_total(shown: [u32; 2], full_long: Option<u32>) -> [u32; 2] {
    let lang = shown[0].max(shown[1]).max(1);
    match full_long {
        Some(z) if z > lang => {
            let s = f64::from(z) / f64::from(lang);
            [
                ((f64::from(shown[0]) * s).round() as u32).max(1),
                ((f64::from(shown[1]) * s).round() as u32).max(1),
            ]
        }
        _ => shown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::library::zoom::CENTER_ANCHOR;

    #[test]
    fn layout_zentriert_kleines_bild() {
        let l = layout(CENTER_ANCHOR, [300, 200], [1001, 600]);
        assert_eq!(l.scroll, [0.0, 0.0]);
        assert_eq!(l.offset, [350.0, 200.0]);
    }

    #[test]
    fn layout_grosses_bild_folgt_anker() {
        let l = layout(CENTER_ANCHOR, [6000, 4000], [1000, 500]);
        assert_eq!(l.scroll, [2500.0, 1750.0]);
        assert_eq!(l.offset, [-2500.0, -1750.0]);
        let l = layout_scroll([-5.0, 99_999.0], [6000, 4000], [1000, 500]);
        assert_eq!(l.scroll, [0.0, 3500.0]);
    }

    #[test]
    fn kachel_deckt_nur_gleiches() {
        let k = TileKey {
            image: 1,
            edit_hash: [0; 32],
            out_size: [100, 100],
            out_tile: [10, 10, 50, 50],
        };
        let v = PxRect {
            x: 20,
            y: 20,
            w: 40,
            h: 40,
        };
        assert!(k.covers(1, &[0; 32], [100, 100], v));
        assert!(!k.covers(2, &[0; 32], [100, 100], v));
        assert!(!k.covers(1, &[1; 32], [100, 100], v));
        assert!(!k.covers(1, &[0; 32], [100, 101], v));
        assert!(!k.covers(1, &[0; 32], [100, 100], PxRect { w: 41, ..v }));
    }

    #[test]
    fn hochskalieren_nie_kleiner() {
        assert_eq!(upscaled_total([300, 200], Some(6000)), [6000, 4000]);
        assert_eq!(upscaled_total([300, 200], Some(100)), [300, 200]);
        assert_eq!(upscaled_total([300, 200], None), [300, 200]);
    }
}
