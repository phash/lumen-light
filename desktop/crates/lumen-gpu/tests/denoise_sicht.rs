//! Hohe-ISO-Sicht-Golden des Entrauschens (N5 Task 7, Ruling 11): die
//! Desktop-Ausgabe ist ihre eigene Referenz unter
//! `tests-fixtures/goldens-desktop/<fixture>/<set>.png`.
//!
//! Quelle: `Panasonic_DC-G9.RW2` (ISO 3200), voller Decode, Box-verkleinert
//! auf lange Kante 1024 vor dem Entrauschen; Modell `estimate_noise(quelle,
//! 1)` (Schrittweite 1 wie der Spike-Sichtvergleich, Ruling Task 1d).
//! Sets: `denoise-luma` (nr 0,6, nrc 0, Detail 0,5), `denoise-color` (nr 0,
//! nrc 0,8), `denoise-combo` (nr 0,6, nrc 0,6, Detail 0,3, Schaerfen 0,4);
//! Rest wie `neutral-pv2`. Toleranz max |Δ| ≤ 2/255 (Treiberstreuung
//! anv/lavapipe/radv, Spike). `LUMEN_BLESS=1` schreibt die PNGs neu;
//! fehlendes PNG ist mit `LUMEN_REQUIRE_FIXTURES=1` ein Fehler, sonst SKIP.
//! Auf DX12-WARP (nicht kalibriert) gezaehlter SKIP, lavapipe prueft.

#[path = "common/golden.rs"]
mod golden;

use std::fs;
use std::path::Path;

use golden::{golden_root, gpu_fuer_test, load_sets, read_png, repo_root};
use lumen_core::adjustments::Adjustments;
use lumen_gpu::{DevelopParams, Developer, SourceTexture, estimate_noise};
use lumen_raw::{DecodeMode, box_downscale, decode, testutil};

const DATEI: &str = "Panasonic_DC-G9.RW2";
const FIXTURE: &str = "Panasonic_DC-G9";
/// Lange Kante der Sicht-Quelle.
const KANTE: u32 = 1024;
/// `T_SICHT` in 1/255.
const TOLERANZ: u8 = 2;
/// Name des DX12-Software-Adapters (Windows-VM).
const WARP: &str = "Microsoft Basic Render Driver";

/// Sicht-Sets: (id, nr, nrc, Detail, Schaerfen).
const SETS: [(&str, f64, f64, f64, f64); 3] = [
    ("denoise-luma", 0.6, 0.0, 0.5, 0.0),
    ("denoise-color", 0.0, 0.8, 0.5, 0.0),
    ("denoise-combo", 0.6, 0.6, 0.3, 0.4),
];

fn bless() -> bool {
    std::env::var("LUMEN_BLESS").as_deref() == Ok("1")
}

fn schreibe_png(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    fs::create_dir_all(path.parent().expect("Ordner")).expect("Ordner anlegen");
    let file = fs::File::create(path).expect("PNG anlegen");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("PNG-Kopf");
    writer.write_image_data(rgba).expect("PNG-Daten");
}

fn basis() -> Adjustments {
    load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == "neutral-pv2")
        .expect("Set neutral-pv2")
        .adjustments
}

#[test]
fn denoise_sicht() {
    let gpu = gpu_fuer_test();
    if gpu.adapter_info.name.contains(WARP) {
        eprintln!("SKIP denoise_sicht (Software-Adapter WARP)");
        return;
    }
    let Some(path) = testutil::fixture(DATEI) else {
        assert!(
            !testutil::require_fixtures(),
            "LUMEN_REQUIRE_FIXTURES: {DATEI} fehlt"
        );
        return;
    };
    let (voll, _) = decode(&path, DecodeMode::Full).expect("Full-Decode");
    let quelle = box_downscale(&voll, KANTE);
    drop(voll);
    let modell = estimate_noise(&quelle, 1);
    eprintln!(
        "{DATEI}: Quelle {}x{}, sigma_Y {:?}, sigma_Cb {:?}, sigma_Cr {:?}",
        quelle.width, quelle.height, modell.sigma[0], modell.sigma[1], modell.sigma[2]
    );
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let src = SourceTexture::upload(gpu, &quelle).expect("Upload");
    let ordner = repo_root()
        .join("tests-fixtures/goldens-desktop")
        .join(FIXTURE);
    let mut geprueft = 0usize;
    let mut fehlt = 0usize;
    for (id, nr, nrc, detail, schaerfen) in SETS {
        let mut a = basis();
        a.noise_reduction = nr;
        a.noise_reduction_color = nrc;
        a.noise_reduction_detail = detail;
        a.sharpness = schaerfen;
        let p = DevelopParams::from_adjustments(&a).with_noise(Some(modell));
        let vorher = dev.__denoise_passes();
        let out = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
        assert_eq!(dev.__denoise_passes(), vorher + 1, "{id}: ein Vorpass");
        let png = ordner.join(format!("{id}.png"));
        if bless() {
            schreibe_png(&png, quelle.width, quelle.height, &out);
            eprintln!("{id}: geschrieben {}", png.display());
        }
        if !png.is_file() {
            eprintln!("SKIP {FIXTURE}/{id}: PNG fehlt ({})", png.display());
            fehlt += 1;
            continue;
        }
        let (w, h, soll) = read_png(&png);
        assert_eq!((w, h), (quelle.width, quelle.height), "{id}: PNG-Groesse");
        let mut max = 0u8;
        let mut anzahl = 0usize;
        for (x, y) in out.iter().zip(&soll) {
            let d = x.abs_diff(*y);
            max = max.max(d);
            if d > 0 {
                anzahl += 1;
            }
        }
        eprintln!(
            "{FIXTURE}/{id}: max |Delta| {max}/255, abweichende Bytes {anzahl} von {} (<= {TOLERANZ})",
            out.len()
        );
        assert!(max <= TOLERANZ, "{id}: max |Delta| {max}/255 > {TOLERANZ}");
        geprueft += 1;
    }
    eprintln!("denoise_sicht: geprueft {geprueft}, PNG fehlt {fehlt}");
    if testutil::require_fixtures() {
        assert_eq!(fehlt, 0, "LUMEN_REQUIRE_FIXTURES: PNG fehlt");
        assert_eq!(geprueft, SETS.len(), "LUMEN_REQUIRE_FIXTURES: Anzahl Sets");
    }
}
