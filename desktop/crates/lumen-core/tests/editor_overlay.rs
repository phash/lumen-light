//! `editor::overlay`: Griff-Positionen, Treffertest, Zieh- und Tasten-Mathematik
//! fuer Crop, Verlauf und Radial (Spec N4 "Crop" und "Masken", Web
//! `CropOverlay.tsx`, `LinearMaskOverlay.tsx`, `RadialMaskOverlay.tsx`).

use lumen_core::editor::LinearPoint;
use lumen_core::editor::overlay::{
    DragStart, HANDLE_HIT_PX, HandleId, OverlayCtx, OverlayEdit, PositionValue, crop_frame,
    crop_handles, drag, hit_test, mask_handles, nudge, position_text, position_value,
    radial_outline,
};
use lumen_core::editor::view::Rect;
use lumen_core::mask::{
    LinearMask, LocalAdjustments, MaskId, MaskInstance, MaskShape, PointUv, RadialMask,
};
use lumen_core::overlay_keys::NudgeKey;
use lumen_core::transform::{
    AspectRatio, CropHandle, CropRect, UvMat3F64, apply_uv, apply_uv_f64, crop_display_rect,
    invert_uv_transform_f64, uv_transform_matrix, uv_transform_matrix_f64,
};

/// Toleranz der f64-Pfade (Ruling 11).
const F64_EPS: f64 = 1e-9;
/// Toleranz ueber die f32-Matrix `UvMat3`.
const F32_EPS: f64 = 1e-6;
const ZEHN_GRAD: f64 = 0.174_532_925_199_432_95;
const ASPECT: f64 = 1.5;

/// Bildrechteck 600x400 px (Seitenverhaeltnis 1,5) bei (100, 50).
const BILD: Rect = Rect {
    min: [100.0, 50.0],
    size: [600.0, 400.0],
};

fn crop(x0: f64, y0: f64, x1: f64, y1: f64) -> CropRect {
    CropRect { x0, y0, x1, y1 }
}

fn ctx(c: CropRect, angle: f64, crop_mode: bool) -> OverlayCtx {
    OverlayCtx {
        image: BILD,
        crop: c,
        angle,
        aspect: ASPECT,
        crop_mode,
    }
}

fn pt(u: f64, v: f64) -> PointUv {
    PointUv { u, v }
}

fn radial(id: &str, c: PointUv, rx: f64, ry: f64) -> MaskInstance {
    MaskInstance {
        id: MaskId(id.to_owned()),
        shape: MaskShape::Radial(RadialMask {
            center: c,
            rx,
            ry,
            feather: 0.3,
        }),
        local_adj: LocalAdjustments::default(),
    }
}

fn linear(id: &str, p1: PointUv, p2: PointUv) -> MaskInstance {
    MaskInstance {
        id: MaskId(id.to_owned()),
        shape: MaskShape::Linear(LinearMask {
            p1,
            p2,
            feather: 0.2,
        }),
        local_adj: LocalAdjustments::default(),
    }
}

fn radial_of(m: &MaskInstance) -> RadialMask {
    match &m.shape {
        MaskShape::Radial(r) => *r,
        MaskShape::Linear(_) => panic!("keine Radialmaske"),
    }
}

/// Anzeige-UV -> Bildschirm.
fn screen(uv: (f64, f64)) -> (f64, f64) {
    (
        BILD.min[0] + uv.0 * BILD.size[0],
        BILD.min[1] + uv.1 * BILD.size[1],
    )
}

/// Bildschirm -> Anzeige-UV (ungeklemmt).
fn out_uv(p: (f64, f64)) -> (f64, f64) {
    (
        (p.0 - BILD.min[0]) / BILD.size[0],
        (p.1 - BILD.min[1]) / BILD.size[1],
    )
}

fn inverse_of(m: &UvMat3F64) -> UvMat3F64 {
    invert_uv_transform_f64(m).expect("invertierbar")
}

fn key(k: &str, shift: bool) -> NudgeKey {
    NudgeKey {
        key: k.to_owned(),
        shift,
    }
}

fn assert_close(a: f64, b: f64, eps: f64, what: &str) {
    assert!(
        (a - b).abs() <= eps,
        "{what}: {a} != {b} (|d| = {})",
        (a - b).abs()
    );
}

fn assert_pt(a: (f64, f64), b: (f64, f64), eps: f64, what: &str) {
    assert_close(a.0, b.0, eps, &format!("{what} x"));
    assert_close(a.1, b.1, eps, &format!("{what} y"));
}

fn handle_pos(list: &[(HandleId, (f64, f64))], h: HandleId) -> (f64, f64) {
    list.iter()
        .find(|(id, _)| *id == h)
        .map(|(_, p)| *p)
        .unwrap_or_else(|| panic!("Griff {h:?} fehlt"))
}

fn crop_of(e: Option<OverlayEdit>) -> CropRect {
    match e {
        Some(OverlayEdit::Crop(c)) => c,
        other => panic!("kein Crop-Edit: {other:?}"),
    }
}

fn drag_start(pointer: (f64, f64), c: CropRect, mask: Option<&MaskInstance>) -> DragStart {
    DragStart {
        pointer,
        crop: c,
        mask: mask.cloned(),
    }
}

#[test]
fn griffe_bei_null_grad_wie_web() {
    let c = crop(0.1, 0.2, 0.7, 0.8);
    let o = ctx(c, 0.0, false);
    let m = radial("r", pt(0.4, 0.5), 0.2, 0.15);
    let r = radial_of(&m);
    let fwd = uv_transform_matrix_f64(&c, 0.0, ASPECT);
    assert_eq!(o.forward(), fwd);
    let inv = inverse_of(&fwd);
    // Web `RadialMaskOverlay.tsx:116-140`: Projektion auf die Achse.
    let center_out = apply_uv_f64(&inv, r.center.u, r.center.v);
    let rx_end = apply_uv_f64(&inv, r.center.u + r.rx, r.center.v);
    let ry_end = apply_uv_f64(&inv, r.center.u, r.center.v + r.ry);
    let rx_out = (rx_end.0 - center_out.0).abs();
    let ry_out = (ry_end.1 - center_out.1).abs();
    let griffe = mask_handles(&o, &m);
    assert_eq!(griffe.len(), 3);
    assert_pt(
        handle_pos(&griffe, HandleId::RadialCenter),
        screen(center_out),
        F64_EPS,
        "Zentrum",
    );
    assert_pt(
        handle_pos(&griffe, HandleId::RadialRx),
        screen((center_out.0 + rx_out, center_out.1)),
        F64_EPS,
        "rx",
    );
    assert_pt(
        handle_pos(&griffe, HandleId::RadialRy),
        screen((center_out.0, center_out.1 + ry_out)),
        F64_EPS,
        "ry",
    );

    let l = linear("l", pt(0.2, 0.3), pt(0.6, 0.9));
    let griffe = mask_handles(&o, &l);
    assert_eq!(griffe.len(), 2);
    assert_pt(
        handle_pos(&griffe, HandleId::LinearP1),
        screen(apply_uv_f64(&inv, 0.2, 0.3)),
        F64_EPS,
        "p1",
    );
    assert_pt(
        handle_pos(&griffe, HandleId::LinearP2),
        screen(apply_uv_f64(&inv, 0.6, 0.9)),
        F64_EPS,
        "p2",
    );
}

#[test]
fn griffe_mit_drehung_auf_ellipse() {
    let c = crop(0.1, 0.2, 0.7, 0.8);
    let o = ctx(c, 0.1, false);
    let m = radial("r", pt(0.4, 0.5), 0.2, 0.15);
    let inv = inverse_of(&uv_transform_matrix_f64(&c, 0.1, ASPECT));
    assert_eq!(o.inverse(), inv);
    let griffe = mask_handles(&o, &m);
    let rx = screen(apply_uv_f64(&inv, 0.6, 0.5));
    let ry = screen(apply_uv_f64(&inv, 0.4, 0.65));
    assert_pt(handle_pos(&griffe, HandleId::RadialRx), rx, F64_EPS, "rx");
    assert_pt(handle_pos(&griffe, HandleId::RadialRy), ry, F64_EPS, "ry");
    // Die Web-Projektion laege bei Drehung woanders (sonst waere der Test leer).
    let center_out = apply_uv_f64(&inv, 0.4, 0.5);
    let web_rx_y = screen(center_out).1;
    assert!(
        (rx.1 - web_rx_y).abs() > 1.0,
        "rx-Griff liegt nicht auf der Achse"
    );

    // Ellipse: 64 Punkte, t = 0 ist der rx-Griff, t = pi/2 der ry-Griff.
    let umriss = radial_outline(&o, &radial_of(&m));
    assert_eq!(umriss.len(), 64);
    assert_pt(umriss[0], rx, F64_EPS, "Umriss[0]");
    assert_pt(umriss[16], ry, F64_EPS, "Umriss[16]");
    for (k, p) in umriss.iter().enumerate() {
        let t = std::f64::consts::TAU * k as f64 / 64.0;
        let e = screen(apply_uv_f64(
            &inv,
            0.4 + 0.2 * t.cos(),
            0.5 + 0.15 * t.sin(),
        ));
        assert_pt(*p, e, F64_EPS, &format!("Umriss[{k}]"));
    }
}

#[test]
fn trefferprioritaet() {
    let c = crop(0.25, 0.25, 0.75, 0.75);
    let o = ctx(c, 0.0, true);
    let griffe = crop_handles(&o);
    assert_eq!(griffe.len(), 8);
    let nw = handle_pos(&griffe, HandleId::Crop(CropHandle::Nw));
    assert_pt(nw, screen((0.25, 0.25)), F64_EPS, "nw");
    // Zentrum einer Radialmaske genau auf der nw-Ecke: Maskengriff gewinnt.
    let m = radial("r", pt(0.25, 0.25), 0.1, 0.1);
    assert_eq!(hit_test(&o, nw, Some(&m)), Some(HandleId::RadialCenter));
    assert_eq!(hit_test(&o, nw, None), Some(HandleId::Crop(CropHandle::Nw)));
    // Crop-Griff vor Verschiebeflaeche: 5 px innerhalb neben dem e-Griff.
    let e = handle_pos(&griffe, HandleId::Crop(CropHandle::E));
    assert_eq!(
        hit_test(&o, (e.0 - 5.0, e.1), None),
        Some(HandleId::Crop(CropHandle::E))
    );
    // Rand der Trefferflaeche: 12 px gehoert dazu, 12,5 px nicht mehr.
    let halb = HANDLE_HIT_PX / 2.0;
    assert_eq!(
        hit_test(&o, (e.0 + halb, e.1), None),
        Some(HandleId::Crop(CropHandle::E))
    );
    assert_eq!(hit_test(&o, (e.0 + halb + 0.5, e.1), None), None);
    // Mitte des Rahmens = Verschiebeflaeche.
    let mitte = screen((0.5, 0.5));
    assert_eq!(hit_test(&o, mitte, None), Some(HandleId::CropMove));
    // Ausserhalb des Rahmens und ohne Griff: nichts.
    assert_eq!(hit_test(&o, screen((0.1, 0.5)), None), None);
}

#[test]
fn crop_nur_im_crop_modus() {
    let c = crop(0.25, 0.25, 0.75, 0.75);
    let o = ctx(c, 0.0, false);
    let nw = handle_pos(
        &crop_handles(&ctx(c, 0.0, true)),
        HandleId::Crop(CropHandle::Nw),
    );
    assert_eq!(hit_test(&o, nw, None), None);
    assert_eq!(hit_test(&o, screen((0.5, 0.5)), None), None);
    // Maskengriffe wirken auch ausserhalb des Crop-Modus.
    let m = radial("r", pt(0.5, 0.5), 0.1, 0.1);
    let center = handle_pos(&mask_handles(&o, &m), HandleId::RadialCenter);
    assert_eq!(hit_test(&o, center, Some(&m)), Some(HandleId::RadialCenter));
    // Crop-Zug und Crop-Taste ohne Crop-Modus: keine Aenderung.
    let start = drag_start(nw, c, None);
    assert_eq!(
        drag(
            &o,
            HandleId::Crop(CropHandle::Nw),
            &start,
            (nw.0 + 10.0, nw.1),
            AspectRatio::Free
        ),
        None
    );
    assert_eq!(
        nudge(
            &o,
            HandleId::CropMove,
            &key("ArrowLeft", false),
            AspectRatio::Free,
            None
        ),
        None
    );
}

#[test]
fn flaeche_verschieben_klemmt_in_quelle() {
    let start_crop = crop(0.2, 0.3, 0.5, 0.6);
    let w = start_crop.x1 - start_crop.x0;
    let h = start_crop.y1 - start_crop.y0;
    for angle in [0.0, 0.1] {
        let o = ctx(start_crop, angle, true);
        let p0 = screen((0.4, 0.4));
        let start = drag_start(p0, start_crop, None);
        let r = crop_of(drag(
            &o,
            HandleId::CropMove,
            &start,
            (p0.0 + 10_000.0, p0.1),
            AspectRatio::Free,
        ));
        assert_eq!(r.x0, 1.0 - w, "Winkel {angle}: x0");
        assert_close(r.x1 - r.x0, w, 1e-12, "Breite");
        assert_close(r.y1 - r.y0, h, 1e-12, "Hoehe");
        assert!(r.y0 >= 0.0 && r.y1 <= 1.0, "y in Quelle: {r:?}");
    }
    // Bei 0 Grad bitgleich zur Web-Rechnung (`CropOverlay.tsx:90-97`).
    let o = ctx(start_crop, 0.0, true);
    let p0 = screen((0.4, 0.4));
    let start = drag_start(p0, start_crop, None);
    let r = crop_of(drag(
        &o,
        HandleId::CropMove,
        &start,
        (p0.0 + 60.0, p0.1 - 20.0),
        AspectRatio::Free,
    ));
    let (dx, dy) = (60.0 / 600.0, -20.0 / 400.0);
    let x0 = 0.0_f64.max((1.0 - w).min(start_crop.x0 + dx));
    let y0 = 0.0_f64.max((1.0 - h).min(start_crop.y0 + dy));
    assert_eq!(r, crop(x0, y0, x0 + w, y0 + h));
}

#[test]
fn griff_zieht_mit_verhaeltnis() {
    let start_crop = crop(0.2, 0.2, 0.5, 0.5);
    for angle in [0.0, 0.1] {
        let o = ctx(start_crop, angle, true);
        let se = handle_pos(&crop_handles(&o), HandleId::Crop(CropHandle::Se));
        let start = drag_start(se, start_crop, None);
        let r = crop_of(drag(
            &o,
            HandleId::Crop(CropHandle::Se),
            &start,
            (se.0 + 30.0, se.1 + 5.0),
            AspectRatio::Square,
        ));
        let (w, h) = (r.x1 - r.x0, r.y1 - r.y0);
        assert_close(w, 0.35, 1e-12, "Breite");
        assert_close(h, w * ASPECT, 1e-12, "Hoehe = Breite * Bildverhaeltnis");
    }
}

/// Ecken des Rahmens (Bildschirm) ueber `forward` des Crop-Modus = Ecken der
/// spaeteren Ausgabe des gespeicherten Crops in Quell-UV.
fn pruefe_rahmen_gleich_ausgabe(gespeichert: CropRect, angle: f64) {
    let o = ctx(gespeichert, angle, true);
    let fwd = o.forward();
    let ausgabe = uv_transform_matrix_f64(&gespeichert, angle, ASPECT);
    let ausgabe_f32 = uv_transform_matrix(&gespeichert, angle, ASPECT);
    let ecken = crop_frame(&o);
    for (i, (p, (u, v))) in ecken
        .iter()
        .zip([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)])
        .enumerate()
    {
        let d = out_uv(*p);
        let quelle = apply_uv_f64(&fwd, d.0, d.1);
        assert_pt(
            quelle,
            apply_uv_f64(&ausgabe, u, v),
            F64_EPS,
            &format!("Ecke {i}"),
        );
        assert_pt(
            quelle,
            apply_uv(&ausgabe_f32, u, v),
            F32_EPS,
            &format!("Ecke {i} f32"),
        );
    }
}

#[test]
fn rahmen_ecken_gleich_ausgabe_am_rand_bei_10_grad() {
    // Crop unten links am Bildrand: bei 10 Grad ragt der Rahmen links heraus.
    let start_crop = crop(0.0, 0.6, 0.4, 1.0);
    let o = ctx(start_crop, ZEHN_GRAD, true);
    assert!(crop_display_rect(&start_crop, ZEHN_GRAD, ASPECT).x0 < 0.0);
    pruefe_rahmen_gleich_ausgabe(start_crop, ZEHN_GRAD);

    // Griffzug (nw, 1:1) nach links oben ueber den Rand hinaus.
    let nw = handle_pos(&crop_handles(&o), HandleId::Crop(CropHandle::Nw));
    let start = drag_start(nw, start_crop, None);
    let nach_griff = crop_of(drag(
        &o,
        HandleId::Crop(CropHandle::Nw),
        &start,
        (nw.0 - 80.0, nw.1 - 30.0),
        AspectRatio::Square,
    ));
    assert_ne!(nach_griff, start_crop);
    pruefe_rahmen_gleich_ausgabe(nach_griff, ZEHN_GRAD);

    // Flaechenzug weiter nach links unten an den Rand.
    let o = ctx(nach_griff, ZEHN_GRAD, true);
    let p0 = screen((0.2, 0.7));
    let start = drag_start(p0, nach_griff, None);
    let nach_zug = crop_of(drag(
        &o,
        HandleId::CropMove,
        &start,
        (p0.0 - 200.0, p0.1 + 150.0),
        AspectRatio::Square,
    ));
    assert_ne!(nach_zug, nach_griff);
    pruefe_rahmen_gleich_ausgabe(nach_zug, ZEHN_GRAD);
}

#[test]
fn erster_zug_ohne_weg_aendert_nichts() {
    let start_crop = crop(0.0, 0.5, 0.375, 1.0);
    for angle in [0.0, ZEHN_GRAD] {
        let o = ctx(start_crop, angle, true);
        let griffe = crop_handles(&o);
        for (h, p) in griffe
            .iter()
            .copied()
            .chain([(HandleId::CropMove, screen((0.2, 0.7)))])
        {
            let start = drag_start(p, start_crop, None);
            assert_eq!(
                drag(&o, h, &start, p, AspectRatio::Free),
                Some(OverlayEdit::Crop(start_crop)),
                "Winkel {angle}, Griff {h:?}"
            );
        }
        // Zentrum einer Maske: Zug ohne Weg laesst es stehen.
        let m = radial("r", pt(0.3, 0.6), 0.2, 0.2);
        let c = handle_pos(&mask_handles(&o, &m), HandleId::RadialCenter);
        let start = drag_start((c.0 + 4.0, c.1 - 3.0), start_crop, Some(&m));
        match drag(
            &o,
            HandleId::RadialCenter,
            &start,
            start.pointer,
            AspectRatio::Free,
        ) {
            Some(OverlayEdit::RadialCenter { uv, .. }) => {
                assert_close(uv.u, 0.3, 1e-12, "u");
                assert_close(uv.v, 0.6, 1e-12, "v");
            }
            other => panic!("kein Zentrum-Edit: {other:?}"),
        }
    }
}

fn assert_crop_close(a: CropRect, b: CropRect, eps: f64, what: &str) {
    assert_close(a.x0, b.x0, eps, &format!("{what} x0"));
    assert_close(a.y0, b.y0, eps, &format!("{what} y0"));
    assert_close(a.x1, b.x1, eps, &format!("{what} x1"));
    assert_close(a.y1, b.y1, eps, &format!("{what} y1"));
}

/// Review Focus 1: 10 Grad, Crop aussermittig am Bildrand, bereits 1:1 in
/// Pixeln (Breite * Bildverhaeltnis = Hoehe). Ein Zug ohne Weg auf jedem
/// Griff und auf der Flaeche laesst Crop und Rahmenecken stehen.
#[test]
fn erster_zug_ohne_weg_bei_1_zu_1_am_rand() {
    let start_crop = crop(0.0, 0.4, 0.4, 1.0);
    assert_close(
        (start_crop.x1 - start_crop.x0) * ASPECT,
        start_crop.y1 - start_crop.y0,
        1e-15,
        "Start ist 1:1",
    );
    let o = ctx(start_crop, ZEHN_GRAD, true);
    assert!(crop_display_rect(&start_crop, ZEHN_GRAD, ASPECT).x0 < 0.0);
    let ecken_vorher = crop_frame(&o);
    for (h, p) in crop_handles(&o)
        .iter()
        .copied()
        .chain([(HandleId::CropMove, screen((0.2, 0.7)))])
    {
        let start = drag_start(p, start_crop, None);
        let r = crop_of(drag(&o, h, &start, p, AspectRatio::Square));
        assert_crop_close(r, start_crop, 1e-12, &format!("Griff {h:?}"));
        let ecken_nachher = crop_frame(&ctx(r, ZEHN_GRAD, true));
        for (i, (a, b)) in ecken_nachher.iter().zip(ecken_vorher.iter()).enumerate() {
            assert_pt(*a, *b, 1e-9, &format!("Griff {h:?} Ecke {i}"));
        }
    }
}

/// Bewusstes Web-Verhalten (transform.ts `updateCropOnDrag`): ein Crop, der
/// nicht 1:1 ist, rastet unter 1:1 schon beim ersten Zug ohne Weg ein (sofern
/// die Zielhoehe ins Bild passt; sonst klemmt `clampCropRect` sie zurueck).
#[test]
fn nicht_quadratischer_crop_rastet_bei_1_zu_1_ein() {
    let start_crop = crop(0.0, 0.4, 0.375, 0.9);
    let o = ctx(start_crop, ZEHN_GRAD, true);
    let se = handle_pos(&crop_handles(&o), HandleId::Crop(CropHandle::Se));
    let start = drag_start(se, start_crop, None);
    let r = crop_of(drag(
        &o,
        HandleId::Crop(CropHandle::Se),
        &start,
        se,
        AspectRatio::Square,
    ));
    assert_ne!(r, start_crop);
    assert_close(
        (r.x1 - r.x0) * ASPECT,
        r.y1 - r.y0,
        1e-12,
        "eingerastet 1:1",
    );
}

#[test]
fn zentrum_zug_mit_greifversatz() {
    let o = ctx(CropRect::default(), 0.0, false);
    let m = radial("r", pt(0.5, 0.5), 0.2, 0.2);
    let c = handle_pos(&mask_handles(&o, &m), HandleId::RadialCenter);
    assert_pt(c, (400.0, 250.0), F64_EPS, "Zentrum");
    let start = drag_start((c.0 + 5.0, c.1), CropRect::default(), Some(&m));
    let mut letztes = None;
    for i in 1..=5 {
        let p = (start.pointer.0 + 2.0 * f64::from(i), start.pointer.1);
        letztes = drag(&o, HandleId::RadialCenter, &start, p, AspectRatio::Free);
    }
    match letztes {
        Some(OverlayEdit::RadialCenter { id, uv }) => {
            assert_eq!(id, MaskId("r".to_owned()));
            assert_close(uv.u, 0.5 + 10.0 / 600.0, 1e-12, "u");
            assert_close(uv.v, 0.5, 1e-12, "v");
        }
        other => panic!("kein Zentrum-Edit: {other:?}"),
    }
}

#[test]
fn radius_zug_absolut() {
    let c = crop(0.1, 0.1, 0.9, 0.9);
    let o = ctx(c, 0.05, false);
    let m = radial("r", pt(0.5, 0.5), 0.2, 0.15);
    let rx = handle_pos(&mask_handles(&o, &m), HandleId::RadialRx);
    let start = drag_start(rx, c, Some(&m));
    let ziel = (rx.0 + 40.0, rx.1 + 7.0);
    let mut letztes = None;
    for p in [(rx.0 + 100.0, rx.1), (rx.0 - 30.0, rx.1 + 2.0), ziel] {
        letztes = drag(&o, HandleId::RadialRx, &start, p, AspectRatio::Free);
    }
    let direkt = drag(&o, HandleId::RadialRx, &start, ziel, AspectRatio::Free);
    assert_eq!(letztes, direkt);
    let d = out_uv(ziel);
    let src = apply_uv_f64(&o.forward(), d.0, d.1);
    assert_eq!(
        direkt,
        Some(OverlayEdit::RadialRadii {
            id: MaskId("r".to_owned()),
            rx: (src.0 - 0.5).abs(),
            ry: 0.15,
        })
    );
    // ry-Griff: rx bleibt, ry aus v.
    let ry = handle_pos(&mask_handles(&o, &m), HandleId::RadialRy);
    let start = drag_start(ry, c, Some(&m));
    let ziel = (ry.0 + 3.0, ry.1 + 20.0);
    let d = out_uv(ziel);
    let src = apply_uv_f64(&o.forward(), d.0, d.1);
    assert_eq!(
        drag(&o, HandleId::RadialRy, &start, ziel, AspectRatio::Free),
        Some(OverlayEdit::RadialRadii {
            id: MaskId("r".to_owned()),
            rx: 0.2,
            ry: (src.1 - 0.5).abs(),
        })
    );
}

#[test]
fn zeiger_ausserhalb_geklemmt() {
    for (c, angle) in [(CropRect::default(), 0.0), (crop(0.1, 0.2, 0.8, 0.9), 0.1)] {
        let o = ctx(c, angle, false);
        let m = linear("l", pt(0.5, 0.2), pt(0.5, 0.8));
        let p2 = handle_pos(&mask_handles(&o, &m), HandleId::LinearP2);
        let start = drag_start(p2, c, Some(&m));
        match drag(
            &o,
            HandleId::LinearP2,
            &start,
            (-500.0, 2000.0),
            AspectRatio::Free,
        ) {
            Some(OverlayEdit::LinearPoint { id, which, uv }) => {
                assert_eq!(id, MaskId("l".to_owned()));
                assert_eq!(which, LinearPoint::P2);
                assert!((0.0..=1.0).contains(&uv.u) && (0.0..=1.0).contains(&uv.v));
                // Ausgabe-UV wird auf (0, 1) geklemmt, dann `forward`, dann 0..1.
                let src = apply_uv_f64(&o.forward(), 0.0, 1.0);
                assert_eq!(uv.u, src.0.clamp(0.0, 1.0));
                assert_eq!(uv.v, src.1.clamp(0.0, 1.0));
            }
            other => panic!("kein Punkt-Edit: {other:?}"),
        }
    }
    let o = ctx(CropRect::default(), 0.0, false);
    let m = linear("l", pt(0.5, 0.2), pt(0.5, 0.8));
    let start = drag_start(screen((0.5, 0.2)), CropRect::default(), Some(&m));
    assert_eq!(
        drag(
            &o,
            HandleId::LinearP1,
            &start,
            (-500.0, 2000.0),
            AspectRatio::Free
        ),
        Some(OverlayEdit::LinearPoint {
            id: MaskId("l".to_owned()),
            which: LinearPoint::P1,
            uv: pt(0.0, 1.0),
        })
    );
}

#[test]
fn radius_tasten_rueckfall() {
    let o = ctx(CropRect::default(), 0.0, false);
    let m = radial("r", pt(0.5, 0.5), 0.25, 0.3);
    let id = MaskId("r".to_owned());
    let n = |h, k: &str, shift, m: &MaskInstance| {
        nudge(&o, h, &key(k, shift), AspectRatio::Free, Some(m))
    };
    let radii = |rx, ry| {
        Some(OverlayEdit::RadialRadii {
            id: id.clone(),
            rx,
            ry,
        })
    };
    // rx: rechts/hoch waechst, links/runter schrumpft.
    assert_eq!(
        n(HandleId::RadialRx, "ArrowUp", false, &m),
        radii(0.25 + 0.01, 0.3)
    );
    assert_eq!(
        n(HandleId::RadialRx, "ArrowRight", false, &m),
        radii(0.25 + 0.01, 0.3)
    );
    assert_eq!(
        n(HandleId::RadialRx, "ArrowDown", false, &m),
        radii(0.25 - 0.01, 0.3)
    );
    // ry: runter/rechts waechst.
    assert_eq!(
        n(HandleId::RadialRy, "ArrowRight", false, &m),
        radii(0.25, 0.3 + 0.01)
    );
    assert_eq!(
        n(HandleId::RadialRy, "ArrowDown", false, &m),
        radii(0.25, 0.3 + 0.01)
    );
    assert_eq!(
        n(HandleId::RadialRy, "ArrowUp", true, &m),
        radii(0.25, 0.3 - 0.05)
    );
    // Untergrenze 0,02 = Grenze der Aktion (Review r1 CORE-11).
    let klein = radial("r", pt(0.5, 0.5), 0.032, 0.3);
    assert_eq!(
        n(HandleId::RadialRx, "ArrowLeft", true, &klein),
        radii(0.02, 0.3)
    );
    // Keine Pfeiltaste: nichts.
    assert_eq!(n(HandleId::RadialRx, "a", false, &m), None);
}

#[test]
fn punkt_und_crop_tasten() {
    // Punkt: inverse -> +Delta -> klemmen -> forward -> klemmen (Web).
    let c = crop(0.1, 0.2, 0.8, 0.9);
    let o = ctx(c, 0.1, false);
    let m = linear("l", pt(0.3, 0.4), pt(0.6, 0.7));
    let inv = o.inverse();
    let fwd = o.forward();
    let out = apply_uv_f64(&inv, 0.3, 0.4);
    let src = apply_uv_f64(&fwd, (out.0 + 0.05).clamp(0.0, 1.0), out.1.clamp(0.0, 1.0));
    assert_eq!(
        nudge(
            &o,
            HandleId::LinearP1,
            &key("ArrowRight", true),
            AspectRatio::Free,
            Some(&m)
        ),
        Some(OverlayEdit::LinearPoint {
            id: MaskId("l".to_owned()),
            which: LinearPoint::P1,
            uv: pt(src.0.clamp(0.0, 1.0), src.1.clamp(0.0, 1.0)),
        })
    );
    // Crop-Taste = Zug um 0,01 der Bildbreite (gleiche Rechnung).
    let start_crop = crop(0.25, 0.25, 0.75, 0.75);
    let o = ctx(start_crop, ZEHN_GRAD, true);
    for h in [HandleId::Crop(CropHandle::E), HandleId::CropMove] {
        let p0 = screen((0.5, 0.5));
        let start = drag_start(p0, start_crop, None);
        let per_zug = drag(
            &o,
            h,
            &start,
            (p0.0 + 0.01 * 600.0, p0.1),
            AspectRatio::R3x2,
        );
        let per_taste = nudge(&o, h, &key("ArrowRight", false), AspectRatio::R3x2, None);
        let (a, b) = (crop_of(per_zug), crop_of(per_taste));
        for (x, y, k) in [
            (a.x0, b.x0, "x0"),
            (a.y0, b.y0, "y0"),
            (a.x1, b.x1, "x1"),
            (a.y1, b.y1, "y1"),
        ] {
            assert_close(x, y, 1e-12, &format!("{h:?} {k}"));
        }
    }
}

#[test]
fn radius_zug_ungeklemmt() {
    let o = ctx(CropRect::default(), 0.1, false);
    let m = radial("r", pt(0.2, 0.5), 0.1, 0.1);
    let rx = handle_pos(&mask_handles(&o, &m), HandleId::RadialRx);
    let start = drag_start(rx, CropRect::default(), Some(&m));
    // Ausgabe-UV wird auf (1, 1) geklemmt; src.u liegt dann jenseits von 1.
    let src = apply_uv_f64(&o.forward(), 1.0, 1.0);
    assert!(src.0 > 1.0, "src.u = {}", src.0);
    match drag(
        &o,
        HandleId::RadialRx,
        &start,
        (5000.0, 5000.0),
        AspectRatio::Free,
    ) {
        Some(OverlayEdit::RadialRadii { rx, ry, .. }) => {
            assert!(rx > 0.5, "rx = {rx}");
            assert_eq!(rx, (src.0 - 0.2).abs());
            assert_eq!(ry, 0.1);
        }
        other => panic!("kein Radius-Edit: {other:?}"),
    }
}

#[test]
fn edit_traegt_masken_id() {
    let o = ctx(CropRect::default(), 0.0, false);
    let a = radial("a", pt(0.3, 0.3), 0.1, 0.1);
    let b = radial("b", pt(0.3, 0.3), 0.1, 0.1);
    let c = handle_pos(&mask_handles(&o, &b), HandleId::RadialCenter);
    let start = drag_start(c, CropRect::default(), Some(&b));
    match drag(
        &o,
        HandleId::RadialCenter,
        &start,
        (c.0 + 10.0, c.1),
        AspectRatio::Free,
    ) {
        Some(OverlayEdit::RadialCenter { id, .. }) => assert_eq!(id, b.id),
        other => panic!("kein Zentrum-Edit: {other:?}"),
    }
    assert_ne!(a.id, b.id);
    match nudge(
        &o,
        HandleId::RadialRx,
        &key("ArrowUp", false),
        AspectRatio::Free,
        Some(&b),
    ) {
        Some(OverlayEdit::RadialRadii { id, .. }) => assert_eq!(id, b.id),
        other => panic!("kein Radius-Edit: {other:?}"),
    }
    // Griff passt nicht zur Art: kein Edit.
    let l = linear("l", pt(0.1, 0.1), pt(0.9, 0.9));
    let start = drag_start(c, CropRect::default(), Some(&l));
    assert_eq!(
        drag(
            &o,
            HandleId::RadialCenter,
            &start,
            (c.0 + 10.0, c.1),
            AspectRatio::Free
        ),
        None
    );
    assert_eq!(
        nudge(
            &o,
            HandleId::LinearP1,
            &key("ArrowUp", false),
            AspectRatio::Free,
            Some(&b)
        ),
        None
    );
}

#[test]
fn positionstexte() {
    assert_eq!(
        position_text(&PositionValue::Point {
            x_pct: 50.0,
            y_pct: 25.0
        }),
        "x 50 %, y 25 %"
    );
    assert_eq!(
        position_text(&PositionValue::Radius { pct: 25.0 }),
        "Radius 25 %"
    );
    // JS `Math.round`: Gleichstand Richtung +Unendlich, -0 als "0".
    assert_eq!(
        position_text(&PositionValue::Point {
            x_pct: 12.5,
            y_pct: -12.5
        }),
        "x 13 %, y -12 %"
    );
    assert_eq!(
        position_text(&PositionValue::Radius { pct: -0.4 }),
        "Radius 0 %"
    );

    // Werte: Quell-UV in Prozent.
    let c = crop(0.25, 0.5, 0.75, 1.0);
    let o = ctx(c, 0.0, true);
    assert_eq!(
        position_value(&o, HandleId::Crop(CropHandle::Nw), None),
        Some(PositionValue::Point {
            x_pct: 25.0,
            y_pct: 50.0
        })
    );
    assert_eq!(
        position_value(&o, HandleId::CropMove, None),
        Some(PositionValue::Point {
            x_pct: 50.0,
            y_pct: 75.0
        })
    );
    // Bei Drehung: Quellpunkt des Griffs = Ecke der spaeteren Ausgabe.
    let o = ctx(c, ZEHN_GRAD, true);
    let ecke = apply_uv_f64(&uv_transform_matrix_f64(&c, ZEHN_GRAD, ASPECT), 1.0, 1.0);
    match position_value(&o, HandleId::Crop(CropHandle::Se), None) {
        Some(PositionValue::Point { x_pct, y_pct }) => {
            assert_close(x_pct, ecke.0 * 100.0, 1e-7, "x");
            assert_close(y_pct, ecke.1 * 100.0, 1e-7, "y");
        }
        other => panic!("kein Punkt: {other:?}"),
    }
    let r = radial("r", pt(0.4, 0.6), 0.25, 0.125);
    assert_eq!(
        position_value(&o, HandleId::RadialRx, Some(&r)),
        Some(PositionValue::Radius { pct: 25.0 })
    );
    assert_eq!(
        position_value(&o, HandleId::RadialRy, Some(&r)),
        Some(PositionValue::Radius { pct: 12.5 })
    );
    assert_eq!(
        position_value(&o, HandleId::RadialCenter, Some(&r)),
        Some(PositionValue::Point {
            x_pct: 40.0,
            y_pct: 60.0
        })
    );
    let l = linear("l", pt(0.5, 0.25), pt(0.75, 1.0));
    assert_eq!(
        position_value(&o, HandleId::LinearP2, Some(&l)),
        Some(PositionValue::Point {
            x_pct: 75.0,
            y_pct: 100.0
        })
    );
    // Maskengriff ohne passende Maske: kein Wert.
    assert_eq!(position_value(&o, HandleId::LinearP1, Some(&r)), None);
    assert_eq!(position_value(&o, HandleId::RadialCenter, None), None);
}

#[test]
fn nicht_endliche_griffe_fehlen() {
    // NaN-Position (z. B. aus einem Tasten-Nudge von NaN): Griff fehlt, kein Treffer.
    let o = ctx(CropRect::default(), 0.0, false);
    let m = radial("r", pt(f64::NAN, 0.5), 0.2, 0.2);
    let griffe = mask_handles(&o, &m);
    assert!(
        griffe
            .iter()
            .all(|(_, p)| p.0.is_finite() && p.1.is_finite())
    );
    assert!(!griffe.iter().any(|(h, _)| *h == HandleId::RadialCenter));
    // NaN-Winkel: keine Matrix, keine Griffe, kein Treffer.
    let o = ctx(CropRect::default(), f64::NAN, false);
    assert!(mask_handles(&o, &m).is_empty());
    assert!(radial_outline(&o, &radial_of(&m)).is_empty());
    assert_eq!(hit_test(&o, screen((0.5, 0.5)), Some(&m)), None);
}

/// Review r1 CORE-11: am Minimum (0,02) liefert Pfeil-links keinen Edit
/// (sonst leerer Undo-Schritt und Autosave).
#[test]
fn radius_am_minimum_kein_edit() {
    let o = ctx(CropRect::default(), 0.0, false);
    let m = radial("r", pt(0.5, 0.5), 0.02, 0.02);
    for (h, k) in [
        (HandleId::RadialRx, "ArrowLeft"),
        (HandleId::RadialRx, "ArrowDown"),
        (HandleId::RadialRy, "ArrowUp"),
        (HandleId::RadialRy, "ArrowLeft"),
    ] {
        assert_eq!(
            nudge(&o, h, &key(k, false), AspectRatio::Free, Some(&m)),
            None,
            "{h:?} {k}"
        );
    }
}

/// Review r2 CORE-1: am Maximum (1,0) liefert Vergroessern keinen Edit;
/// knapp darunter wird auf 1 geklemmt.
#[test]
fn radius_am_maximum_kein_edit() {
    let o = ctx(CropRect::default(), 0.0, false);
    let m = radial("r", pt(0.5, 0.5), 1.0, 1.0);
    for (h, k) in [
        (HandleId::RadialRx, "ArrowRight"),
        (HandleId::RadialRx, "ArrowUp"),
        (HandleId::RadialRy, "ArrowDown"),
        (HandleId::RadialRy, "ArrowRight"),
    ] {
        assert_eq!(
            nudge(&o, h, &key(k, false), AspectRatio::Free, Some(&m)),
            None,
            "{h:?} {k}"
        );
    }
    let m = radial("r", pt(0.5, 0.5), 0.98, 0.98);
    let e = nudge(
        &o,
        HandleId::RadialRx,
        &key("ArrowRight", true),
        AspectRatio::Free,
        Some(&m),
    );
    assert_eq!(
        e,
        Some(OverlayEdit::RadialRadii {
            id: MaskId("r".into()),
            rx: 1.0,
            ry: 0.98
        })
    );
}

/// Review r2 CORE-1: ein Punkt bzw. Zentrum am Bildrand liefert beim
/// Schieben ueber den Rand keinen Edit.
#[test]
fn punkt_am_rand_kein_edit() {
    let o = ctx(CropRect::default(), 0.0, false);
    let r = radial("r", pt(1.0, 0.5), 0.2, 0.2);
    assert_eq!(
        nudge(
            &o,
            HandleId::RadialCenter,
            &key("ArrowRight", false),
            AspectRatio::Free,
            Some(&r)
        ),
        None
    );
    let l = linear("l", pt(0.0, 0.0), pt(1.0, 1.0));
    for (h, k) in [
        (HandleId::LinearP1, "ArrowLeft"),
        (HandleId::LinearP1, "ArrowUp"),
        (HandleId::LinearP2, "ArrowRight"),
        (HandleId::LinearP2, "ArrowDown"),
    ] {
        assert_eq!(
            nudge(&o, h, &key(k, false), AspectRatio::Free, Some(&l)),
            None,
            "{h:?} {k}"
        );
    }
    // Vom Rand weg bleibt ein Edit.
    assert!(
        nudge(
            &o,
            HandleId::RadialCenter,
            &key("ArrowLeft", false),
            AspectRatio::Free,
            Some(&r)
        )
        .is_some()
    );
}
