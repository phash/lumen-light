//! Vorschau/Export-Paritaet des Entrauschens (N5 Task 7, Spec-Anti-Ziel
//! „Entrauschen, das auf Proxy und Export verschieden stark wirkt“).
//!
//! `voll_dann_verkleinern_wie_proxy`: Modell aus dem vollen Decode
//! (`estimate_noise(voll, 2)`, wie die App nach `Full`). A = Vorpass auf
//! dem vollen Bild, danach CPU-Box-Verkleinerung; B = Vorpass auf
//! `box_downscale(voll)` mit demselben Modell (Umrechnung ueber
//! `NoiseModel::scaled`). Je Kanal sRGB·255: Mittel |A−B| ≤ 2 und p95
//! |A−B| ≤ 6. Drei Faelle: D7100 Faktor 2 und 3, Z6III 6048 -> 2560
//! (nicht ganzzahlig). Diagnose: `estimate_noise(proxy, 2)` gegen `scaled`
//! je Klasse (nur `eprintln`, Ledger).
//!
//! Auf Software-Adaptern (lavapipe, WARP) gezaehlter SKIP vor dem Decode
//! (zwei volle 24-MP-Vorpaesse, Ruling 11). Mit `LUMEN_REQUIRE_FIXTURES=1`
//! muessen genau 3 Faelle geprueft werden.

#[path = "common/golden.rs"]
mod golden;

use golden::gpu_fuer_test;
use lumen_core::adjustments::Adjustments;
use lumen_gpu::{
    DevelopParams, Developer, NOISE_CLASSES, NoiseModel, SourceTexture, estimate_noise,
    is_software_adapter,
};
use lumen_raw::{DecodeMode, Rgb16Image, box_downscale, decode, testutil};

/// Ziel der Verkleinerung.
#[derive(Debug, Clone, Copy)]
enum Ziel {
    /// Lange Kante = volle lange Kante / Teiler.
    Teiler(u32),
    /// Feste lange Kante.
    Kante(u32),
}

/// Korpus-Datei und ihre Faelle.
const FAELLE: [(&str, &[Ziel]); 2] = [
    ("Nikon_D7100.NEF", &[Ziel::Teiler(2), Ziel::Teiler(3)]),
    ("Nikon_Z6III_lossless.NEF", &[Ziel::Kante(2560)]),
];
/// Erwartete Faelle mit `LUMEN_REQUIRE_FIXTURES`.
const FALLZAHL: usize = 3;
/// Grenzen je Kanal in sRGB·255.
const MITTEL_MAX: f64 = 2.0;
const P95_MAX: f64 = 6.0;

/// Spec-Standard des Entrauschens (wie `denoise_quality`).
fn params(modell: NoiseModel) -> DevelopParams {
    let mut a = Adjustments::new_image();
    a.noise_reduction = 0.6;
    a.noise_reduction_color = 0.8;
    a.noise_reduction_detail = 0.5;
    DevelopParams::from_adjustments(&a).with_noise(Some(modell))
}

/// `denoised` (sRGB f32) als unorm16-Bild fuer `box_downscale`.
fn als_rgb16(w: u32, h: u32, px: &[[f32; 4]]) -> Rgb16Image {
    let data = px
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16)
        .collect();
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

/// p95 nach naechstem Rang.
fn p95(mut v: Vec<f32>) -> f64 {
    let rank = ((0.95 * v.len() as f64).ceil() as usize).clamp(1, v.len()) - 1;
    let (_, x, _) = v.select_nth_unstable_by(rank, f32::total_cmp);
    f64::from(*x)
}

/// Je Kanal (Mittel, p95) von |A−B| in sRGB·255.
fn abweichung(a: &Rgb16Image, b: &[[f32; 4]]) -> [(f64, f64); 3] {
    assert_eq!(a.data.len() / 3, b.len(), "Pixelzahl A/B");
    std::array::from_fn(|c| {
        let d: Vec<f32> = a
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .zip(b)
            .map(|(pa, pb)| (f32::from(pa[c]) / 65535.0 - pb[c]).abs() * 255.0)
            .collect();
        let mittel = d.iter().map(|x| f64::from(*x)).sum::<f64>() / d.len() as f64;
        (mittel, p95(d))
    })
}

#[test]
fn voll_dann_verkleinern_wie_proxy() {
    let gpu = gpu_fuer_test();
    if is_software_adapter(&gpu.adapter_info) {
        eprintln!(
            "SKIP denoise_parity (Software-Adapter {})",
            gpu.adapter_info.name
        );
        return;
    }
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let mut geprueft = 0usize;
    for (datei, ziele) in FAELLE {
        let Some(path) = testutil::fixture(datei) else {
            continue;
        };
        let (voll, _) = decode(&path, DecodeMode::Full).expect("Full-Decode");
        let lang = voll.width.max(voll.height);
        let modell = estimate_noise(&voll, 2);
        let p = params(modell);
        eprintln!(
            "{datei}: voll {}x{}, Modell sigma_Y {:?}",
            voll.width, voll.height, modell.sigma[0]
        );
        let a_voll = {
            let src = SourceTexture::upload(gpu, &voll).expect("Upload voll");
            let px = dev
                .__denoise_only(gpu, &src, &p)
                .expect("Entrauschen voll aktiv, Rueckgabe");
            als_rgb16(voll.width, voll.height, &px)
        };
        // Die volle Groesse belegt Cache und Puffersatz; freigeben.
        dev.invalidate_caches();
        for ziel in ziele {
            let kante = match *ziel {
                Ziel::Teiler(t) => lang / t,
                Ziel::Kante(k) => k,
            };
            let a = box_downscale(&a_voll, kante);
            let b_in = box_downscale(&voll, kante);
            assert_eq!(
                (a.width, a.height),
                (b_in.width, b_in.height),
                "{datei} {ziel:?}: Groesse A/B"
            );
            let src = SourceTexture::upload(gpu, &b_in).expect("Upload Proxy");
            let b = dev
                .__denoise_only(gpu, &src, &p)
                .expect("Entrauschen Proxy aktiv, Rueckgabe");
            let d = abweichung(&a, &b);
            eprintln!(
                "{datei} {ziel:?} -> {}x{}: Mittel R/G/B {:.3}/{:.3}/{:.3}, p95 {:.3}/{:.3}/{:.3} (Grenzen {MITTEL_MAX}/{P95_MAX})",
                a.width, a.height, d[0].0, d[1].0, d[2].0, d[0].1, d[1].1, d[2].1
            );
            // Diagnose: Proxy-Schaetzung gegen die Umrechnung des vollen Modells.
            let proxy_modell = estimate_noise(&b_in, 2);
            let soll = modell.scaled(kante);
            for (ch, name) in ["Y", "Cb", "Cr"].iter().enumerate() {
                let verh: Vec<String> = (0..NOISE_CLASSES)
                    .map(|k| {
                        let s = soll[ch][k];
                        if s > 0.0 {
                            format!("{:.2}", proxy_modell.sigma[ch][k] / s)
                        } else {
                            "-".to_owned()
                        }
                    })
                    .collect();
                eprintln!(
                    "  sigma {name} Proxy/scaled je Klasse: [{}]",
                    verh.join(", ")
                );
            }
            for (c, (mittel, q95)) in d.iter().enumerate() {
                assert!(
                    *mittel <= MITTEL_MAX,
                    "{datei} {ziel:?} Kanal {c}: Mittel {mittel:.3} > {MITTEL_MAX}"
                );
                assert!(
                    *q95 <= P95_MAX,
                    "{datei} {ziel:?} Kanal {c}: p95 {q95:.3} > {P95_MAX}"
                );
            }
            geprueft += 1;
        }
        dev.invalidate_caches();
    }
    eprintln!("denoise_parity: geprueft {geprueft}");
    if testutil::require_fixtures() {
        assert_eq!(geprueft, FALLZAHL, "LUMEN_REQUIRE_FIXTURES: Anzahl Faelle");
    }
}
