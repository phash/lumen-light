//! `editor::view`: Zoom/Schwenk-Mathematik, Einpassen, Bildschirm -> UV und
//! Vergleichs-Split (Spec "Zoom und Schwenken", Web `Editor.tsx:1003-1023`,
//! `:1205-1215`, `CompareSplitOverlay.tsx:38-71`).

use lumen_core::editor::view::{
    Rect, View, ZOOM_MAX, ZOOM_MIN, fit_rect, image_rect, screen_to_uv, split_from_x, split_key,
    uv_to_texel,
};
use lumen_core::overlay_keys::NudgeKey;

const EPS: f64 = 1e-12;

fn nah(a: f64, b: f64) -> bool {
    (a - b).abs() <= EPS * b.abs().max(1.0)
}

#[test]
fn rad_ein_schritt_je_ereignis() {
    let v = View::default();
    assert_eq!(v.wheel(-3.0, [0.0, 0.0]).zoom, 1.1);
    assert_eq!(v.wheel(-120.0, [0.0, 0.0]).zoom, 1.1);
    assert_eq!(v.wheel(1.0, [0.0, 0.0]).zoom, 1.0 / 1.1);
    // Ohne Richtung keine Aenderung.
    assert_eq!(v.wheel(0.0, [10.0, 20.0]), v);
}

#[test]
fn rad_anker_bleibt_unter_cursor() {
    let v = View::default().wheel(-1.0, [100.0, 50.0]);
    assert_eq!(v.zoom, 1.1);
    assert!(nah(v.pan[0], 100.0 - 100.0 * 1.1), "pan x {}", v.pan[0]);
    assert!(nah(v.pan[1], 50.0 - 50.0 * 1.1), "pan y {}", v.pan[1]);
}

#[test]
fn grenzen_0_1_bis_10() {
    let mut v = View::default();
    for _ in 0..50 {
        v = v.wheel(-1.0, [30.0, -20.0]);
    }
    assert_eq!(v.zoom, ZOOM_MAX);
    // Am Anschlag ist ratio 1: der Schwenk bleibt stehen.
    let w = v.wheel(-1.0, [30.0, -20.0]);
    assert_eq!(w, v);
    let mut v = View::default();
    for _ in 0..50 {
        v = v.wheel(1.0, [0.0, 0.0]);
    }
    assert_eq!(v.zoom, ZOOM_MIN);
    assert_eq!(v.key_zoom(false), v);
}

#[test]
fn tastenzoom_zentriert() {
    let v = View {
        zoom: 1.0,
        pan: [10.0, 0.0],
    };
    let w = v.key_zoom(true);
    assert_eq!(w.zoom, 1.25);
    assert_eq!(w.pan, [12.5, 0.0]);
    let z = v.key_zoom(false);
    assert_eq!(z.zoom, 1.0 / 1.25);
    assert!(nah(z.pan[0], 8.0));
}

#[test]
fn pinch_verankert() {
    let v = View::default().zoom_at(2.0, [40.0, -10.0]);
    assert_eq!(v.zoom, 2.0);
    assert_eq!(v.pan, [40.0 - 40.0 * 2.0, -10.0 + 10.0 * 2.0]);
    // Ueber die Grenze geklemmt, ratio aus dem geklemmten Wert.
    let w = View::default().zoom_at(100.0, [1.0, 0.0]);
    assert_eq!(w.zoom, ZOOM_MAX);
    assert_eq!(w.pan, [1.0 - 10.0, 0.0]);
}

#[test]
fn schwenk_und_ruecksetzen() {
    let v = View::default();
    assert!(v.is_reset());
    let w = v.pan_by([40.0, -40.0]);
    assert_eq!(w.pan, [40.0, -40.0]);
    assert!(!w.is_reset());
    assert!(!View::default().key_zoom(true).is_reset());
}

#[test]
fn einpassen_mit_rand() {
    let vp = Rect {
        min: [0.0, 0.0],
        size: [1000.0, 600.0],
    };
    let r = fit_rect(vp, [6000, 4000]);
    assert!(nah(r.size[0], 804.0) && nah(r.size[1], 536.0), "{r:?}");
    assert!(nah(r.min[0], 98.0) && nah(r.min[1], 32.0), "{r:?}");
    // Hochformat passt nach Hoehe, Viewport verschoben.
    let vp2 = Rect {
        min: [10.0, 20.0],
        size: [1000.0, 600.0],
    };
    let r2 = fit_rect(vp2, [4000, 6000]);
    assert!(nah(r2.size[1], 536.0) && nah(r2.size[0], 536.0 * 4000.0 / 6000.0));
    assert!(nah(r2.min[1], 52.0));
    assert!(nah(r2.min[0] + r2.size[0] / 2.0, 510.0));
}

#[test]
fn einpassen_winziger_viewport() {
    // Kleiner als der Rand: Groesse 0, keine negativen Masse.
    let r = fit_rect(
        Rect {
            min: [0.0, 0.0],
            size: [40.0, 40.0],
        },
        [100, 100],
    );
    assert_eq!(r.size, [0.0, 0.0]);
    let r = fit_rect(
        Rect {
            min: [0.0, 0.0],
            size: [500.0, 500.0],
        },
        [0, 100],
    );
    assert_eq!(r.size, [0.0, 0.0]);
}

#[test]
fn bildrechteck_mit_zoom_und_schwenk() {
    let vp = Rect {
        min: [0.0, 0.0],
        size: [1000.0, 600.0],
    };
    assert_eq!(
        image_rect(vp, [6000, 4000], View::default()),
        fit_rect(vp, [6000, 4000])
    );
    let r = image_rect(
        vp,
        [6000, 4000],
        View {
            zoom: 2.0,
            pan: [10.0, -5.0],
        },
    );
    assert!(nah(r.size[0], 1608.0) && nah(r.size[1], 1072.0));
    // Mitte = Viewport-Mitte + Schwenk.
    assert!(nah(r.min[0] + r.size[0] / 2.0, 510.0));
    assert!(nah(r.min[1] + r.size[1] / 2.0, 295.0));
}

#[test]
fn bildschirm_zu_uv() {
    let r = Rect {
        min: [98.0, 32.0],
        size: [804.0, 536.0],
    };
    assert_eq!(screen_to_uv(r, [500.0, 300.0]), Some([0.5, 0.5]));
    assert_eq!(screen_to_uv(r, [98.0, 32.0]), Some([0.0, 0.0]));
    assert_eq!(screen_to_uv(r, [97.0, 300.0]), None);
    assert_eq!(screen_to_uv(r, [903.0, 300.0]), None);
    assert_eq!(screen_to_uv(r, [500.0, 569.0]), None);
    let leer = Rect {
        min: [0.0, 0.0],
        size: [0.0, 0.0],
    };
    assert_eq!(screen_to_uv(leer, [0.0, 0.0]), None);
}

#[test]
fn texel_geklemmt() {
    assert_eq!(uv_to_texel([1.0, 1.0], [10, 10]), [9, 9]);
    assert_eq!(uv_to_texel([0.0, 0.0], [10, 10]), [0, 0]);
    assert_eq!(uv_to_texel([0.55, 0.099], [10, 10]), [5, 0]);
    assert_eq!(uv_to_texel([0.5, 0.5], [0, 0]), [0, 0]);
}

#[test]
fn split_linear_geklemmt() {
    let r = Rect {
        min: [100.0, 0.0],
        size: [400.0, 300.0],
    };
    assert_eq!(split_from_x(r, 200.0), 0.25);
    assert_eq!(split_from_x(r, 50.0), 0.0);
    assert_eq!(split_from_x(r, 900.0), 1.0);
    // Ohne Breite: Mitte statt NaN.
    let leer = Rect {
        min: [100.0, 0.0],
        size: [0.0, 300.0],
    };
    assert_eq!(split_from_x(leer, 100.0), 0.5);
}

fn taste(key: &str, shift: bool) -> NudgeKey {
    NudgeKey {
        key: key.to_owned(),
        shift,
    }
}

#[test]
fn split_tasten() {
    assert_eq!(split_key(0.5, &taste("ArrowLeft", false)), Some(0.49));
    assert_eq!(split_key(0.5, &taste("ArrowRight", true)), Some(0.55));
    assert_eq!(split_key(0.5, &taste("Home", false)), Some(0.0));
    assert_eq!(split_key(0.5, &taste("End", false)), Some(1.0));
    assert_eq!(split_key(0.5, &taste("ArrowUp", false)), None);
    assert_eq!(split_key(0.5, &taste("ArrowDown", true)), None);
    assert_eq!(split_key(0.5, &taste("a", false)), None);
    // Geklemmt.
    assert_eq!(split_key(0.99, &taste("ArrowRight", true)), Some(1.0));
    assert_eq!(split_key(0.0, &taste("ArrowLeft", false)), Some(0.0));
}
