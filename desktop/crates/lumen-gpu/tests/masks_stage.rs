//! Geometrie-, Linsen- und Maskenstufen im WGSL (N4 Task 2) auf der
//! D7100-Golden-Quelle.
//!
//! - Varianten: jede spezifische Variante liefert fuer Parameter, die sie
//!   abdeckt, dieselben Bytes wie die Uber-Variante.
//! - Null-Masken und TCA unter der Web-Schwelle aendern kein Byte.
//! - Bypass behaelt Verzeichnung und TCA, laesst Masken und Vignette weg
//!   (`shaders.ts:283`, die Vignette kommt erst am Ende).
//! - Das N3-Set bleibt in der Golden-Toleranz (`v_uv` aus dem
//!   Vertex-Shader darf um ulps wandern).

#[path = "common/golden.rs"]
mod golden;

use golden::{
    de_aus_env, golden_root, gpu_fuer_test, load_sets, read_png, read_source, vergleiche, verletzt,
};
use lumen_core::adjustments::Adjustments;
use lumen_core::lens::LensCorrection;
use lumen_core::mask::{
    LinearMask, LocalAdjustments, MaskId, MaskInstance, MaskShape, PointUv, RadialMask,
};
use lumen_gpu::{DevelopParams, Developer, Geometry, Gpu, SourceTexture, Variant, frame_sets};

const FIXTURE: &str = "Nikon_D7100";

fn set_adjustments(id: &str) -> Adjustments {
    load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt in sets.json"))
        .adjustments
}

fn basis() -> DevelopParams {
    DevelopParams::from_adjustments(&set_adjustments("combo-pv2"))
}

fn quelle(gpu: &Gpu) -> (u32, u32, SourceTexture) {
    let img = read_source(&golden_root().join(FIXTURE));
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    (img.width, img.height, src)
}

fn linse(distortion: f64, vignette: f64, tca_r: f64, tca_b: f64) -> Geometry {
    Geometry {
        lens: LensCorrection {
            distortion,
            vignette,
            tca_r,
            tca_b,
        },
        ..Geometry::default()
    }
}

/// Spezifischste Variante fuer `p` auf einer Quelle `w` x `h`.
fn spezifisch(p: &DevelopParams, w: u32, h: u32) -> Variant {
    Variant::for_render(p, w, h)
}

fn maske(shape: MaskShape, local_adj: LocalAdjustments) -> MaskInstance {
    MaskInstance {
        id: MaskId("m0".into()),
        shape,
        local_adj,
    }
}

/// Parameter, die genau die Stufen von `v` brauchen: Masken (FRAME_EDIT-
/// Masken), Linse (Profil-Linse), TCA (nur mit Linsenstufe waehlbar, weil
/// TCA die Verzeichnungsrechnung einschaltet). Eine Variante mit TCA ohne
/// Linse deckt nur Parameter ohne Linse ab.
fn params_fuer(v: Variant) -> DevelopParams {
    let mut p = basis();
    if v.masks {
        p = p.with_masks(frame_sets::frame_edit(basis()).masks);
    }
    if v.lens {
        let tca = if v.tca { (0.6, -0.6) } else { (0.0, 0.0) };
        p = p.with_geometry(linse(-0.7, 0.3, tca.0, tca.1));
    }
    if v.detail {
        // N5 Task 3: Schaerfen und lokaler Kontrast (Detail-Cache).
        p.adjustments.sharpness = 0.6;
        p.adjustments.local_contrast = -0.4;
    }
    p
}

#[test]
fn varianten_gleich_uber() {
    let gpu = gpu_fuer_test();
    let (w, h, src) = quelle(gpu);
    let uber = Developer::__with_variant(gpu, Variant::UBER);
    let rendere =
        |dev: &Developer, p: &DevelopParams| dev.render_to_rgba8(gpu, &src, p).expect("Rendern");
    let neu = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    neu.wait_variants();
    assert_eq!(Variant::ALL.len(), 16, "alle 16 Kombinationen");
    for v in Variant::ALL {
        let p = params_fuer(v);
        let name = v.label();
        // Die spezifischste Variante fuer p ist v, ausser TCA ohne Linse
        // (dann ohne TCA: p hat keine Linse).
        let erwartet = Variant {
            tca: v.tca && v.lens,
            ..v
        };
        assert_eq!(spezifisch(&p, w, h), erwartet, "{name}: Variante");
        let dev = Developer::__with_variant(gpu, v);
        let a = rendere(&dev, &p);
        assert_eq!(dev.__last_variant(), v, "{name}");
        let b = rendere(&uber, &p);
        assert_eq!(uber.__last_variant(), Variant::UBER, "{name}");
        assert!(a == b, "{name} weicht von Uber ab");
        // Developer::new waehlt die spezifische Variante, gleiche Bytes.
        assert!(rendere(&neu, &p) == a, "{name}: Developer::new weicht ab");
        assert_eq!(neu.__last_variant(), erwartet, "{name}: Developer::new");
    }
    // Die Stufen wirken wirklich (sonst prueft der Vergleich nichts).
    let ohne = basis();
    let ohne_bild = rendere(&uber, &ohne);
    let linse_bild = rendere(&uber, &basis().with_geometry(linse(-0.7, 0.3, 0.0, 0.0)));
    assert!(linse_bild != ohne_bild, "Linse ohne Wirkung");
    let nur_masken = frame_sets::frame_edit(basis());
    let ohne_masken = frame_sets::frame_edit(basis()).with_masks(Vec::new());
    assert!(
        rendere(&uber, &nur_masken) != rendere(&uber, &ohne_masken),
        "Masken ohne Wirkung"
    );
    let nur_tca = basis().with_geometry(linse(-0.7, 0.3, 0.6, -0.6));
    assert!(rendere(&uber, &nur_tca) != linse_bild, "TCA ohne Wirkung");
}

#[test]
fn null_maske_bytegleich_ohne() {
    let gpu = gpu_fuer_test();
    let (w, h, src) = quelle(gpu);
    let null = maske(
        MaskShape::Radial(RadialMask {
            center: PointUv { u: 0.4, v: 0.6 },
            rx: 0.3,
            ry: 0.2,
            feather: 0.4,
        }),
        LocalAdjustments::default(),
    );
    let ohne = basis();
    let mit = basis().with_masks(vec![null]);
    assert_eq!(spezifisch(&mit, w, h), Variant::PLAIN);
    for dev in [
        Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm),
        Developer::__with_variant(gpu, Variant::UBER),
    ] {
        dev.wait_variants();
        let a = dev.render_to_rgba8(gpu, &src, &ohne).expect("Rendern");
        let b = dev.render_to_rgba8(gpu, &src, &mit).expect("Rendern");
        assert!(a == b, "Null-Maske aendert die Ausgabe");
    }
}

#[test]
fn tca_unter_schwelle_bytegleich() {
    let gpu = gpu_fuer_test();
    let (w, h, src) = quelle(gpu);
    let ohne = basis();
    let unter = basis().with_geometry(linse(0.0, 0.0, 0.0005, -0.0009));
    assert_eq!(spezifisch(&unter, w, h), Variant::PLAIN);
    for dev in [
        Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm),
        Developer::__with_variant(gpu, Variant::UBER),
    ] {
        dev.wait_variants();
        let a = dev.render_to_rgba8(gpu, &src, &ohne).expect("Rendern");
        let b = dev.render_to_rgba8(gpu, &src, &unter).expect("Rendern");
        assert!(a == b, "TCA unter 0,001 aendert die Ausgabe");
    }
}

#[test]
fn bypass_behaelt_geometrie() {
    let gpu = gpu_fuer_test();
    let (_, _, src) = quelle(gpu);
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let rendere = |p: &DevelopParams| dev.render_to_rgba8(gpu, &src, p).expect("Rendern");
    let verlauf = maske(
        MaskShape::Linear(LinearMask {
            p1: PointUv { u: 0.5, v: 0.1 },
            p2: PointUv { u: 0.5, v: 0.6 },
            feather: 0.5,
        }),
        LocalAdjustments {
            exposure: -0.8,
            ..LocalAdjustments::default()
        },
    );
    let voll = basis()
        .with_bypass(true)
        .with_geometry(linse(-0.7, 0.3, 0.6, -0.6))
        .with_masks(vec![verlauf]);
    let ohne_vignette_maske = basis()
        .with_bypass(true)
        .with_geometry(linse(-0.7, 0.0, 0.6, -0.6));
    let a = rendere(&voll);
    let b = rendere(&ohne_vignette_maske);
    assert!(a == b, "Bypass wendet Maske oder Vignette an");
    // TCA und Verzeichnung bleiben im Bypass wirklich erhalten.
    let ohne_tca = basis()
        .with_bypass(true)
        .with_geometry(linse(-0.7, 0.0, 0.0, 0.0));
    let c = rendere(&ohne_tca);
    assert!(b != c, "Bypass verliert die TCA");
    let quelle_pur = rendere(&basis().with_bypass(true));
    assert!(c != quelle_pur, "Bypass verliert die Verzeichnung");
}

#[test]
fn n3_set_unveraendert() {
    let gpu = gpu_fuer_test();
    let (w, h, src) = quelle(gpu);
    let (de_modus, de_grenze) = de_aus_env();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let p = basis();
    assert_eq!(spezifisch(&p, w, h), Variant::PLAIN);
    let out = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    let (gw, gh, png) = read_png(&golden_root().join(FIXTURE).join("combo-pv2.png"));
    assert_eq!((gw, gh), (w, h));
    let r = vergleiche(FIXTURE, "combo-pv2", &out, &png);
    eprintln!(
        "combo-pv2: max {} / 255, mittl. dE {:.4}, max dE {:.3}",
        r.max, r.mean_de, r.max_de
    );
    assert!(
        !verletzt(&r, de_modus, de_grenze),
        "combo-pv2 ausserhalb der Toleranz"
    );
}
