//! Stufe 7c (Tonkurve) im WGSL: Luminanz ueber eine 256x1-R8-LUT, die
//! `lumen_core::tone_curve::compute_tone_curve_lut` rechnet (`shaders.ts`
//! 7c, `webgl.ts:uploadToneCurveLut`). Die LUT wird nur bei Aenderung neu
//! hochgeladen.

#[path = "common/golden.rs"]
mod golden;

use golden::{golden_root, gpu_fuer_test, load_sets, read_source};
use lumen_core::adjustments::{Adjustments, ToneCurve, ToneCurvePoint};
use lumen_gpu::{DevelopParams, Developer, Gpu, SourceTexture};
use lumen_raw::Rgb16Image;

const BREITE: u32 = 256;

/// 256x1 Graurampe, 0..=65535.
fn graurampe() -> Rgb16Image {
    let data = (0..BREITE)
        .flat_map(|x| {
            let v = (x * 257) as u16;
            [v, v, v]
        })
        .collect();
    Rgb16Image {
        width: BREITE,
        height: 1,
        data,
    }
}

fn set_adjustments(id: &str) -> Adjustments {
    load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt in sets.json"))
        .adjustments
}

fn rendere(gpu: &Gpu, dev: &Developer, src: &SourceTexture, a: &Adjustments) -> Vec<u8> {
    dev.render_to_rgba8(gpu, src, &DevelopParams::from_adjustments(a))
        .expect("Rendern")
}

fn max_abweichung(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

fn kurve(punkte: &[(f64, f64)]) -> ToneCurve {
    ToneCurve {
        points: punkte
            .iter()
            .map(|&(x, y)| ToneCurvePoint { x, y })
            .collect(),
    }
}

#[test]
fn identitaet_nur_lut_quantisierung() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let img = read_source(&golden_root().join("Nikon_D7100"));
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let ohne = set_adjustments("combo-pv2");
    assert!(ohne.tone_curve.is_none(), "combo-pv2 hat keine Kurve");
    let mit = Adjustments {
        tone_curve: Some(ToneCurve::identity()),
        ..ohne.clone()
    };
    let a = rendere(gpu, &dev, &src, &ohne);
    let b = rendere(gpu, &dev, &src, &mit);
    let d = max_abweichung(&a, &b);
    eprintln!("Identitaetskurve: max Abweichung {d}/255");
    assert!(d <= 1, "Identitaetskurve weicht um {d}/255 ab");
}

#[test]
fn lut_nur_bei_aenderung() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let src = SourceTexture::upload(gpu, &graurampe()).expect("Upload");
    let s = kurve(&[(0.0, 0.0), (0.25, 0.18), (0.75, 0.85), (1.0, 1.0)]);
    let mit_kurve = |k: Option<ToneCurve>| Adjustments {
        tone_curve: k,
        ..Adjustments::new_image()
    };
    assert_eq!(dev.__lut_uploads(), 0, "neuer Developer");
    for _ in 0..3 {
        rendere(gpu, &dev, &src, &mit_kurve(Some(s.clone())));
    }
    assert_eq!(dev.__lut_uploads(), 1, "dreimal dieselbe Kurve");
    let geaendert = kurve(&[(0.0, 0.0), (0.25, 0.2), (0.75, 0.85), (1.0, 1.0)]);
    rendere(gpu, &dev, &src, &mit_kurve(Some(geaendert.clone())));
    assert_eq!(dev.__lut_uploads(), 2, "ein Punkt geaendert");
    rendere(gpu, &dev, &src, &mit_kurve(None));
    assert_eq!(dev.__lut_uploads(), 3, "keine Kurve nach einer Kurve");
    rendere(gpu, &dev, &src, &mit_kurve(None));
    assert_eq!(dev.__lut_uploads(), 3, "zweimal keine Kurve");
    rendere(gpu, &dev, &src, &mit_kurve(Some(geaendert)));
    assert_eq!(dev.__lut_uploads(), 4, "wieder dieselbe Kurve");
}

#[test]
fn kurve_s_hebt_mitten() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let src = SourceTexture::upload(gpu, &graurampe()).expect("Upload");
    let mit = set_adjustments("curve-s");
    assert!(mit.tone_curve.is_some(), "curve-s hat eine Kurve");
    let ohne = Adjustments {
        tone_curve: None,
        ..mit.clone()
    };
    let a = rendere(gpu, &dev, &src, &ohne);
    let b = rendere(gpu, &dev, &src, &mit);
    // Stelle der Rampe, an der Stufe 7c ohne Kurve den Wert `ziel` sieht.
    let stelle = |ziel: u8| -> usize {
        (0..BREITE as usize)
            .min_by_key(|&x| a[x * 4].abs_diff(ziel))
            .unwrap()
    };
    let x75 = stelle(191);
    let x25 = stelle(64);
    eprintln!(
        "0,75: ohne {} mit {}; 0,25: ohne {} mit {}",
        a[x75 * 4],
        b[x75 * 4],
        a[x25 * 4],
        b[x25 * 4]
    );
    assert!(b[x75 * 4] > a[x75 * 4], "0,75 wird nicht angehoben");
    assert!(b[x25 * 4] < a[x25 * 4], "0,25 wird nicht abgesenkt");
}
