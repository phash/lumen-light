//! Entrauschen-Qualitaet auf den synthetischen Faellen (N5 Task 7, Spec
//! „Entrauschen (neu)“ Tests, Zielwerte aus dem Spike, Ledger Task 1
//! „Zielwerte“, Task 1d, Ruling 17).
//!
//! Standard nr 0,6, nrc 0,8, Detail 0,5, Modell = `estimate_noise` des
//! verrauschten Bildes mit Schrittweite 1 (wie der Spike, Ledger Task 1
//! „Metriken“). Gemessen wird `denoised` (`__denoise_only`), sRGB 0..1.
//! Kennzahlen wie im Spike: Flaechen = kleinster Gewinn bzw. groesster
//! Chroma-Rest der 5 Graustufen, Schatten/gesaettigt = kleinster Gewinn und
//! groesste Drift der drei Faelle.

#[path = "common/golden.rs"]
mod golden;
#[path = "common/synth.rs"]
mod synth;

use std::sync::OnceLock;

use golden::gpu_fuer_test;
use lumen_core::adjustments::Adjustments;
use lumen_gpu::{DevelopParams, Developer, SourceTexture, estimate_noise};
use synth::{Case, Img, Kind, bilateral_cpu, cases};

/// `X_Y`: Luma-PSNR-Gewinn Flaechen (Bilateral nr 1 + 2 dB).
const X_Y: f64 = 5.52;
/// `X_C`: Chroma-Rest Flaechen in %.
const X_C: f64 = 20.0;
/// `Y`: Kantenbreite-Zuwachs in %.
const Y_KANTE: f64 = 20.0;
/// `Z`: Halo in 1/255.
const Z_HALO: f64 = 2.0;
/// `W`: Streifen-Kontrast in %.
const W_STREIFEN: f64 = 70.0;
/// `V`: Farbsaum in 1/255.
const V_SAUM: f64 = 2.0;
/// Farbton-Drift Schatten/gesaettigt in 1/255.
const DRIFT: f64 = 1.0;
/// Abstand zum Bilateral nr 1 (Spec: „besser als der Bilateral“).
const BILATERAL_ABSTAND: f64 = 2.0;

/// Ein Fall und seine entrauschte Ausgabe.
struct Ergebnis {
    case: Case,
    out: Img,
}

/// Alle Faelle einmal entrauscht (ein Entwickler fuer alle Tests).
fn ergebnisse() -> &'static [Ergebnis] {
    static E: OnceLock<Vec<Ergebnis>> = OnceLock::new();
    E.get_or_init(|| {
        let gpu = gpu_fuer_test();
        let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
        dev.wait_variants();
        cases()
            .into_iter()
            .map(|case| {
                let rgb = case.noisy.to_rgb16();
                let modell = estimate_noise(&rgb, 1);
                let mut a = Adjustments::new_image();
                a.noise_reduction = 0.6;
                a.noise_reduction_color = 0.8;
                a.noise_reduction_detail = 0.5;
                let p = DevelopParams::from_adjustments(&a).with_noise(Some(modell));
                let src = SourceTexture::upload(gpu, &rgb).expect("Upload");
                let px = dev
                    .__denoise_only(gpu, &src, &p)
                    .unwrap_or_else(|| panic!("{}: Entrauschen aktiv, Rueckgabe", case.name));
                let out = Img::from_rgba(case.noisy.w, case.noisy.h, &px);
                Ergebnis { case, out }
            })
            .collect()
    })
}

fn von(kind: Kind) -> impl Iterator<Item = &'static Ergebnis> {
    ergebnisse().iter().filter(move |e| e.case.kind == kind)
}

fn gewinn(e: &Ergebnis) -> f64 {
    synth::luma_gain(&e.case.clean, &e.case.noisy, &e.out)
}

/// Kleinster Luma-Gewinn der Faelle `kinds`.
fn kleinster_gewinn(kinds: &[Kind]) -> f64 {
    kinds
        .iter()
        .flat_map(|k| von(*k))
        .map(|e| {
            let g = gewinn(e);
            eprintln!("  {}: Luma-Gewinn {g:.3} dB", e.case.name);
            g
        })
        .fold(f64::MAX, f64::min)
}

fn einzig(kind: Kind) -> &'static Ergebnis {
    let mut it = von(kind);
    let e = it.next().expect("Fall vorhanden");
    assert!(it.next().is_none(), "genau ein Fall {kind:?}");
    e
}

#[test]
fn luma_psnr_gewinn() {
    let g = kleinster_gewinn(&[Kind::Flat]);
    eprintln!("luma_psnr_gewinn: Flaechen kleinster {g:.3} dB (>= {X_Y})");
    assert_eq!(von(Kind::Flat).count(), 5, "5 Graustufen");
    assert!(g >= X_Y, "Luma-Gewinn {g:.3} dB < {X_Y}");
}

#[test]
fn chroma_rest() {
    let r = von(Kind::Flat)
        .map(|e| {
            let r = synth::chroma_rest(&e.case.noisy, &e.out);
            eprintln!("  {}: Chroma-Rest {r:.3} %", e.case.name);
            r
        })
        .fold(0.0, f64::max);
    eprintln!("chroma_rest: groesster {r:.3} % (<= {X_C})");
    assert!(r <= X_C, "Chroma-Rest {r:.3} % > {X_C}");
}

#[test]
fn kante_breite_und_halo() {
    let e = einzig(Kind::Edge);
    let m = synth::edge(&e.case.clean, &e.out);
    eprintln!(
        "kante_breite_und_halo: Breite sauber {:.3}, nachher {:.3}, Zuwachs {:.3} % (<= {Y_KANTE}), Halo {:.3}/255 (<= {Z_HALO})",
        m.width_clean, m.width_out, m.growth, m.halo
    );
    assert!(m.growth.is_finite(), "Kantenbreite nicht messbar");
    assert!(m.growth <= Y_KANTE, "Kantenzuwachs {:.3} %", m.growth);
    assert!(m.halo <= Z_HALO, "Halo {:.3}/255", m.halo);
}

#[test]
fn streifen_bleiben() {
    let e = einzig(Kind::Stripes);
    let s = synth::stripes(&e.case.clean, &e.out);
    eprintln!("streifen_bleiben: {s:.3} % (>= {W_STREIFEN})");
    assert!(s >= W_STREIFEN, "Streifen-Kontrast {s:.3} %");
}

#[test]
fn kein_farbsaum() {
    let e = einzig(Kind::ColorEdge);
    let f = synth::color_fringe(&e.case.clean, &e.out);
    eprintln!("kein_farbsaum: {f:.3}/255 (<= {V_SAUM})");
    assert!(f <= V_SAUM, "Farbsaum {f:.3}/255");
}

#[test]
fn korreliertes_rauschen() {
    let g = kleinster_gewinn(&[Kind::FlatCorr]);
    let grenze = X_Y / 3.0;
    eprintln!("korreliertes_rauschen: kleinster {g:.3} dB (>= {grenze:.3}, Ruling 17)");
    assert_eq!(von(Kind::FlatCorr).count(), 5, "5 Graustufen korreliert");
    assert!(g >= grenze, "Gewinn korreliert {g:.3} dB < {grenze:.3}");
}

#[test]
fn schatten_und_gesaettigt() {
    let kinds = [Kind::Shadow, Kind::Saturated];
    let g = kleinster_gewinn(&kinds);
    let drift = kinds
        .iter()
        .flat_map(|k| von(*k))
        .map(|e| {
            let d = synth::hue_drift(&e.case.clean, &e.out);
            eprintln!("  {}: Drift {d:.3}/255", e.case.name);
            d
        })
        .fold(0.0, f64::max);
    eprintln!(
        "schatten_und_gesaettigt: Gewinn kleinster {g:.3} dB (>= {:.3}), Drift {drift:.3}/255 (<= {DRIFT})",
        X_Y - 1.0
    );
    assert_eq!(kinds.iter().flat_map(|k| von(*k)).count(), 3, "3 Faelle");
    assert!(g >= X_Y - 1.0, "Gewinn {g:.3} dB");
    assert!(drift <= DRIFT, "Farbton-Drift {drift:.3}/255");
}

#[test]
fn besser_als_bilateral() {
    let starlet = kleinster_gewinn(&[Kind::Flat]);
    let bilateral = von(Kind::Flat)
        .map(|e| {
            let out = bilateral_cpu(&e.case.noisy, 1.0);
            let g = synth::luma_gain(&e.case.clean, &e.case.noisy, &out);
            eprintln!("  {}: Bilateral nr 1 {g:.3} dB", e.case.name);
            g
        })
        .fold(f64::MAX, f64::min);
    eprintln!(
        "besser_als_bilateral: Starlet {starlet:.3} dB, Bilateral nr 1 {bilateral:.3} dB (+ {BILATERAL_ABSTAND})"
    );
    assert!(
        starlet > bilateral + BILATERAL_ABSTAND,
        "Starlet {starlet:.3} dB nicht > Bilateral {bilateral:.3} + {BILATERAL_ABSTAND}"
    );
}
