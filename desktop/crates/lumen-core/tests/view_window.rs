//! N7 Task 2: Zoom-Kachelplan (`editor::view_window::zoom_tile_plan`).
//!
//! V = sichtbarer Bereich (Ausgabepixel) aus Verschiebung + Flaeche,
//! R = V um `TILE_EXPAND` der Flaeche je Seite erweitert, auf das Bild
//! geklemmt, Flaeche hoechstens `TILE_CAP_PX` (mit Entrauschen
//! `TILE_CAP_DENOISE_PX`); reicht der Deckel nicht, wird die Erweiterung
//! kleiner, nie V.

use lumen_core::editor::view_window::{
    PxRect, TILE_CAP_DENOISE_PX, TILE_CAP_PX, TILE_EXPAND, ZoomTilePlan, zoom_tile_plan,
};

fn flaeche(r: PxRect) -> u64 {
    u64::from(r.w) * u64::from(r.h)
}

/// `aussen` enthaelt `innen` vollstaendig.
fn enthaelt(aussen: PxRect, innen: PxRect) -> bool {
    aussen.x <= innen.x
        && aussen.y <= innen.y
        && aussen.x + aussen.w >= innen.x + innen.w
        && aussen.y + aussen.h >= innen.y + innen.h
}

fn im_bild(r: PxRect, out: [u32; 2]) -> bool {
    r.x + r.w <= out[0] && r.y + r.h <= out[1]
}

/// Erweiterung je Seite `[links, oben, rechts, unten]`.
fn erweiterung(p: ZoomTilePlan) -> [u32; 4] {
    let (v, r) = (p.visible, p.render);
    [
        v.x - r.x,
        v.y - r.y,
        (r.x + r.w) - (v.x + v.w),
        (r.y + r.h) - (v.y + v.h),
    ]
}

#[test]
fn konstanten() {
    assert_eq!(TILE_EXPAND, 0.25);
    assert_eq!(TILE_CAP_PX, 12_000_000);
    assert_eq!(TILE_CAP_DENOISE_PX, 6_000_000);
    let r = PxRect {
        x: 1,
        y: 2,
        w: 3,
        h: 4,
    };
    assert_eq!(r.to_array(), [1, 2, 3, 4]);
}

#[test]
fn plan_mitte() {
    let out = [6000, 4000];
    let view = [1280, 720];
    // V mittig: links oben = Mitte - halbe Flaeche.
    let scroll = [2360.0, 1640.0];
    for denoise in [false, true] {
        let p = zoom_tile_plan(scroll, view, out, denoise);
        assert_eq!(
            p.visible,
            PxRect {
                x: 2360,
                y: 1640,
                w: 1280,
                h: 720
            }
        );
        // 25 % von 1280 = 320, von 720 = 180 je Seite.
        assert_eq!(
            p.render,
            PxRect {
                x: 2040,
                y: 1460,
                w: 1920,
                h: 1080
            },
            "denoise {denoise}"
        );
        assert_eq!(erweiterung(p), [320, 180, 320, 180]);
    }
}

#[test]
fn plan_bildrand_geklemmt() {
    let out = [6000, 4000];
    let view = [1280, 720];
    // Ecke oben links.
    let p = zoom_tile_plan([0.0, 0.0], view, out, false);
    assert_eq!(
        p.visible,
        PxRect {
            x: 0,
            y: 0,
            w: 1280,
            h: 720
        }
    );
    assert_eq!(
        p.render,
        PxRect {
            x: 0,
            y: 0,
            w: 1600,
            h: 900
        }
    );
    // Ecke unten rechts (Verschiebung ueber das Ende hinaus wird geklemmt).
    let p = zoom_tile_plan([9000.0, 9000.0], view, out, false);
    assert_eq!(
        p.visible,
        PxRect {
            x: 4720,
            y: 3280,
            w: 1280,
            h: 720
        }
    );
    assert_eq!(
        p.render,
        PxRect {
            x: 4400,
            y: 3100,
            w: 1600,
            h: 900
        }
    );
    // Negative bzw. nicht endliche Verschiebung = 0.
    let p = zoom_tile_plan([-50.0, f64::NAN], view, out, false);
    assert_eq!((p.visible.x, p.visible.y), (0, 0));
    for p in [
        zoom_tile_plan([0.0, 0.0], view, out, true),
        zoom_tile_plan([5990.0, 10.0], view, out, true),
        zoom_tile_plan([10.0, 3990.0], view, out, false),
    ] {
        assert!(im_bild(p.render, out), "{p:?}");
        assert!(enthaelt(p.render, p.visible), "{p:?}");
    }
}

#[test]
fn plan_deckel() {
    // Flaeche 7680 x 4320 physisch (33 MP) auf grossem Bild: V ueber beiden
    // Deckeln -> R = V, V nie verkleinert.
    let out = [12_000, 8_000];
    let view = [7680, 4320];
    for denoise in [false, true] {
        let p = zoom_tile_plan([2000.0, 1500.0], view, out, denoise);
        assert_eq!(
            p.visible,
            PxRect {
                x: 2000,
                y: 1500,
                w: 7680,
                h: 4320
            }
        );
        assert_eq!(p.render, p.visible, "denoise {denoise}");
    }

    // V unter dem Deckel, volle Erweiterung darueber: der Deckel begrenzt
    // die Erweiterung, symmetrisch.
    let faelle: [([u32; 2], bool, u64); 3] = [
        // 3840 x 2160 = 8,3 MP, erweitert 5760 x 3240 = 18,7 MP > 12 MP.
        ([3840, 2160], false, TILE_CAP_PX),
        // 2560 x 1440 = 3,7 MP, erweitert 3840 x 2160 = 8,3 MP > 6 MP.
        ([2560, 1440], true, TILE_CAP_DENOISE_PX),
        // 3840 x 2160 mit Entrauschen: V (8,3 MP) schon ueber 6 MP -> R = V.
        ([3840, 2160], true, TILE_CAP_DENOISE_PX),
    ];
    for (view, denoise, deckel) in faelle {
        let p = zoom_tile_plan([3000.0, 2000.0], view, out, denoise);
        let v = p.visible;
        assert_eq!([v.w, v.h], view, "V nie verkleinert");
        assert!(enthaelt(p.render, v), "R umfasst V: {p:?}");
        assert!(im_bild(p.render, out));
        assert!(
            flaeche(p.render) <= deckel.max(flaeche(v)),
            "Flaeche {} > Deckel {deckel}: {p:?}",
            flaeche(p.render)
        );
        let e = erweiterung(p);
        assert_eq!(e[0], e[2], "links = rechts: {e:?}");
        assert_eq!(e[1], e[3], "oben = unten: {e:?}");
        if flaeche(v) < deckel {
            assert!(e[0] > 0 && e[1] > 0, "Erweiterung bleibt: {e:?}");
            assert!(e[0] < 960 && e[1] < 540, "Deckel begrenzt: {e:?}");
            // Seitenverhaeltnis der Erweiterung bleibt (bis auf Rundung).
            let soll = f64::from(e[0]) * f64::from(view[1]) / f64::from(view[0]);
            assert!(
                (f64::from(e[1]) - soll).abs() <= 1.0,
                "Erweiterung {e:?} nicht wie {view:?}"
            );
            // Groesstmoeglich: einen Schritt mehr ginge ueber den Deckel.
            let mehr = u64::from(v.w + 2 * (e[0] + 1)) * u64::from(v.h + 2 * (e[1] + 1));
            assert!(mehr > deckel, "Erweiterung {e:?} zu klein");
        } else {
            assert_eq!(p.render, v);
        }
    }
}

#[test]
fn plan_bild_kleiner_als_flaeche() {
    let out = [800, 533];
    let ganz = PxRect {
        x: 0,
        y: 0,
        w: 800,
        h: 533,
    };
    for scroll in [[0.0, 0.0], [100.0, 50.0]] {
        for denoise in [false, true] {
            let p = zoom_tile_plan(scroll, [2560, 1440], out, denoise);
            assert_eq!(p.visible, ganz);
            assert_eq!(p.render, ganz);
        }
    }
}
