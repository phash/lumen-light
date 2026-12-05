//! Pipeline-Varianten im Hintergrund (N4 Task 7, Spec „Pipeline-Varianten“,
//! Entscheidung des Spec-Autors 10 und 31) und Upload von `Geo`/`Masks` nur
//! bei Aenderung (Entscheidung 6).
//!
//! - `Developer::new` baut nur `Variant::UBER` sofort; die uebrigen baut der
//!   Thread `lumen-pipelines`. Bis eine fertig ist, rendert Uber.
//! - Ein Ausgabeformat ungleich `Rgba8Unorm` baut fuer `render_to_rgba8` nur
//!   die Uber-Variante im Readback-Format dazu.
//! - Ein fehlgeschlagener Bau laesst Uber stehen und hinterlaesst eine Notiz.
//! - Eine Maske mit NaN-Weichheit (wie `set_mask_feather(NaN)` sie stehen
//!   laesst) rendert wie keine Maske (Review-Fokus 2).

#[path = "common/golden.rs"]
mod golden;

use golden::{golden_root, gpu_fuer_test, load_sets, read_source};
use lumen_core::editor::EditorState;
use lumen_core::history::Millis;
use lumen_core::lens::LensCorrection;
use lumen_core::mask::{
    LinearMask, LocalAdjKey, LocalAdjustments, MaskId, MaskInstance, MaskKind, MaskShape, PointUv,
    RadialMask,
};
use lumen_core::transform::CropRect;
use lumen_gpu::{DevelopParams, Developer, Geometry, Gpu, SourceTexture, Variant};

const FIXTURE: &str = "Nikon_D7100";

fn basis() -> DevelopParams {
    let set = load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == "combo-pv2")
        .expect("combo-pv2 fehlt in sets.json");
    DevelopParams::from_adjustments(&set.adjustments)
}

fn quelle(gpu: &Gpu) -> SourceTexture {
    let img = read_source(&golden_root().join(FIXTURE));
    SourceTexture::upload(gpu, &img).expect("Upload")
}

fn maske(shape: MaskShape) -> MaskInstance {
    MaskInstance {
        id: MaskId("m0".into()),
        shape,
        local_adj: LocalAdjustments {
            exposure: 0.5,
            saturation: -0.3,
            ..LocalAdjustments::default()
        },
    }
}

fn verlauf() -> MaskInstance {
    maske(MaskShape::Linear(LinearMask {
        p1: PointUv { u: 0.2, v: 0.1 },
        p2: PointUv { u: 0.8, v: 0.9 },
        feather: 0.4,
    }))
}

fn tca(tca_r: f64) -> Geometry {
    Geometry {
        lens: LensCorrection {
            distortion: 0.0,
            vignette: 0.0,
            tca_r,
            tca_b: -0.4,
        },
        ..Geometry::default()
    }
}

/// Parameter fuer die Stufen von `v`: Maske, Linse (Verzeichnung), TCA.
/// TCA schaltet die Verzeichnungsrechnung ein, ist also nur mit
/// Linsenstufe waehlbar (`waehlbar`).
fn params_fuer(v: Variant) -> DevelopParams {
    let mut p = basis();
    if v.masks {
        p = p.with_masks(vec![verlauf()]);
    }
    if v.tca {
        p = p.with_geometry(tca(0.6));
    } else if v.lens {
        p = p.with_geometry(Geometry {
            lens: LensCorrection {
                distortion: -0.7,
                vignette: 0.3,
                tca_r: 0.0,
                tca_b: 0.0,
            },
            ..Geometry::default()
        });
    }
    if v.detail {
        // N5 Task 3: Schaerfen und lokaler Kontrast (Detail-Cache).
        p.adjustments.sharpness = 0.6;
        p.adjustments.local_contrast = -0.4;
    }
    p
}

/// Variante, die `for_params` fuer `params_fuer(v)` waehlt: TCA bringt die
/// Linsenstufe mit.
fn waehlbar(v: Variant) -> Variant {
    Variant {
        lens: v.lens || v.tca,
        ..v
    }
}

#[test]
fn uber_sofort_bereit() {
    let gpu = gpu_fuer_test();
    let src = quelle(gpu);
    let (dev, gate) = Developer::__new_paused(gpu);
    let p = basis();
    let vorher = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(
        dev.__last_variant(),
        Variant::UBER,
        "vor dem Hintergrundbau rendert Uber"
    );
    assert_eq!(dev.__pipeline_count(), 1, "nur Uber gebaut");
    gate.release();
    dev.wait_variants();
    assert_eq!(dev.__pipeline_count(), Variant::COUNT);
    let nachher = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(dev.__last_variant(), Variant::PLAIN);
    assert!(nachher == vorher, "PLAIN weicht von UBER ab");
}

#[test]
fn nach_warten_spezifisch() {
    let gpu = gpu_fuer_test();
    let src = quelle(gpu);
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    assert_eq!(Variant::ALL.len(), 16);
    for v in Variant::ALL {
        dev.render_to_rgba8(gpu, &src, &params_fuer(v))
            .expect("Rendern");
        assert_eq!(dev.__last_variant(), waehlbar(v), "{}", v.label());
    }
    // Zweites Warten kehrt sofort zurueck.
    dev.wait_variants();
}

#[test]
fn ausgabeformat_abweichend_nur_uber() {
    let gpu = gpu_fuer_test();
    let src = quelle(gpu);
    let dev = Developer::new(gpu, wgpu::TextureFormat::Bgra8Unorm);
    dev.wait_variants();
    assert_eq!(dev.__pipeline_count(), Variant::COUNT, "vor dem Readback");
    let p = basis();
    let out = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert!(
        dev.__pipeline_count() <= Variant::COUNT + 1,
        "{} Pipelines",
        dev.__pipeline_count()
    );
    assert_eq!(
        dev.__last_variant(),
        Variant::UBER,
        "Readback-Pipeline ist Uber"
    );
    // Gleiche Bytes wie die App-Variante im Readback-Format.
    let app = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    app.wait_variants();
    let erwartet = app.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert!(out == erwartet, "Readback-Uber weicht ab");
    // Ein zweiter Readback baut nichts nach.
    let n = dev.__pipeline_count();
    dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(dev.__pipeline_count(), n);
}

#[test]
fn pipeline_fehler_behaelt_uber() {
    let gpu = gpu_fuer_test();
    let src = quelle(gpu);
    let dev = Developer::__new_failing(gpu, Variant::PLAIN);
    dev.wait_variants();
    assert_eq!(dev.__pipeline_count(), Variant::COUNT - 1);
    let p = basis();
    let out = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(
        dev.__last_variant(),
        Variant::UBER,
        "PLAIN fehlt, Uber rendert"
    );
    let gut = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    gut.wait_variants();
    let erwartet = gut.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert!(out == erwartet, "Bytes nach Baufehler weichen ab");
    let notizen = dev.pipeline_notes();
    assert_eq!(notizen.len(), 1, "{notizen:?}");
    assert!(
        notizen[0].contains(Variant::PLAIN.label()),
        "{:?}",
        notizen[0]
    );
    assert!(gut.pipeline_notes().is_empty());
    // Die anderen Varianten sind gebaut und werden genutzt.
    dev.render_to_rgba8(gpu, &src, &params_fuer(Variant::ALL[1]))
        .expect("Rendern");
    assert_eq!(dev.__last_variant(), Variant::ALL[1]);
}

#[test]
fn uniforms_nur_bei_aenderung() {
    let gpu = gpu_fuer_test();
    let src = quelle(gpu);
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let p = basis().with_masks(vec![verlauf()]);
    for _ in 0..3 {
        dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    }
    assert_eq!(dev.__uniform_uploads(), (1, 1), "gleiche Parameter");
    let mut belichtung = p.clone();
    belichtung.adjustments.exposure += 0.3;
    dev.render_to_rgba8(gpu, &src, &belichtung)
        .expect("Rendern");
    assert_eq!(dev.__uniform_uploads(), (1, 1), "nur Belichtung");
    let mut andere_maske = belichtung.clone();
    andere_maske.masks[0].local_adj.exposure = -0.5;
    dev.render_to_rgba8(gpu, &src, &andere_maske)
        .expect("Rendern");
    assert_eq!(dev.__uniform_uploads(), (1, 2), "Maske geaendert");
    let crop = andere_maske.clone().with_geometry(Geometry {
        crop: CropRect {
            x0: 0.1,
            y0: 0.1,
            x1: 0.9,
            y1: 0.9,
        },
        ..Geometry::default()
    });
    dev.render_to_rgba8(gpu, &src, &crop).expect("Rendern");
    assert_eq!(dev.__uniform_uploads(), (2, 2), "Crop geaendert");
}

#[test]
fn nan_maske_rendert_wie_ohne() {
    let gpu = gpu_fuer_test();
    let src = quelle(gpu);
    let mut st = EditorState::new();
    let id = st
        .add_mask(MaskKind::Radial, Millis(0))
        .expect("Maske angelegt");
    st.set_mask_local_adjustment(&id, LocalAdjKey::Exposure, 0.8, Millis(1));
    st.set_mask_feather(&id, f64::NAN, Millis(2));
    let MaskShape::Radial(RadialMask { feather, .. }) = st.masks[0].shape else {
        panic!("Radialmaske erwartet");
    };
    assert!(feather.is_nan(), "Aktion laesst NaN stehen");
    assert_eq!(st.masks[0].local_adj.exposure, 0.8);
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let ohne = basis();
    let mit = basis().with_masks(st.masks.clone());
    let a = dev.render_to_rgba8(gpu, &src, &ohne).expect("Rendern");
    let b = dev.render_to_rgba8(gpu, &src, &mit).expect("Rendern");
    assert_eq!(dev.__last_variant(), Variant::PLAIN, "Maske nicht gepackt");
    assert!(a == b, "NaN-Maske veraendert Pixel");
}
