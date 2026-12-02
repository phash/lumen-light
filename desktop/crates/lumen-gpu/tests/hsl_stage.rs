//! Stufe 7 (Dynamik/Saettigung) und 7b (HSL-Mischer) im WGSL.
//!
//! Die Stufe rechnet jedes Pixel rgb -> hsl -> rgb, auch wenn alle Regler
//! neutral sind. Die Rundreise muss dann fast die Identitaet sein; der
//! Vergleich laeuft gegen eine Pipeline, in der die Stufe per
//! `override HSL_STAGE` abgeschaltet ist (nur fuer Tests).

#[path = "common/golden.rs"]
mod golden;

use golden::gpu_fuer_test;
use lumen_core::adjustments::Adjustments;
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

/// 256x1 gesaettigte Farben: Farbton 0..1, Saettigung 1, Helligkeit 0,5.
fn farbrampe() -> Rgb16Image {
    let data = (0..BREITE)
        .flat_map(|x| {
            let h = f64::from(x) / f64::from(BREITE);
            // Farbkreis mit S = 1, L = 0,5: je Kanal eine Dreieckskurve.
            let kanal = |n: f64| {
                let k = (n + h * 12.0) % 12.0;
                let v = 0.5 - 0.5 * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
                (v * 65535.0).round() as u16
            };
            [kanal(0.0), kanal(8.0), kanal(4.0)]
        })
        .collect();
    Rgb16Image {
        width: BREITE,
        height: 1,
        data,
    }
}

fn rendere(gpu: &Gpu, dev: &Developer, img: &Rgb16Image, a: &Adjustments) -> Vec<u8> {
    let src = SourceTexture::upload(gpu, img).expect("Upload");
    dev.render_to_rgba8(gpu, &src, &DevelopParams::from_adjustments(a))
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

#[test]
fn rundreise_neutral_fast_identisch() {
    let gpu = gpu_fuer_test();
    let mit = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    mit.wait_variants();
    let ohne = Developer::__with_overrides(gpu, &[("HSL_STAGE", 0.0)]);
    let neutral = Adjustments::new_image();
    for (name, img) in [("grau", graurampe()), ("farbe", farbrampe())] {
        let a = rendere(gpu, &mit, &img, &neutral);
        let b = rendere(gpu, &ohne, &img, &neutral);
        let d = max_abweichung(&a, &b);
        eprintln!("{name}: max Abweichung Rundreise {d}/255");
        assert!(d <= 1, "{name}: Rundreise weicht um {d}/255 ab");
    }
}

#[test]
fn saettigung_minus_eins_ist_grau() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let a = Adjustments {
        saturation: -1.0,
        ..Adjustments::new_image()
    };
    let out = rendere(gpu, &dev, &farbrampe(), &a);
    let mut max_spreizung = 0u8;
    for (x, px) in out.as_chunks::<4>().0.iter().enumerate() {
        let hi = px[0].max(px[1]).max(px[2]);
        let lo = px[0].min(px[1]).min(px[2]);
        let spreizung = hi - lo;
        max_spreizung = max_spreizung.max(spreizung);
        assert!(spreizung <= 1, "Pixel {x}: {px:?} ist nicht grau");
    }
    eprintln!("max Spreizung R/G/B {max_spreizung}/255");
}
