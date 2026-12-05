//! WGSL-Port gegen die Goldens aus dem WebGL-Renderer.
//!
//! Welche Paare (Fixture, Set) es gibt, sagt Ruling R7: alle Sets fuer
//! `R7_VOLL`, fuer die uebrigen Fixtures nur `R7_BASIS`. Ob ein Set laeuft,
//! folgt aus seinen Adjustments (`pending_stages`), nicht aus dem
//! `spike`-Flag; `UMSETZBAR_N5` haelt die erwartete Liste explizit fest
//! (Ruling 3), damit ein falsches `pending_stages` das Gate nicht still
//! verkleinert. Seit N4 tragen 7 Sets einen `edit` (Zuschnitt, Winkel,
//! Linse, Masken), gerendert in `output_size`. N5 Task 2: Lichterrettung
//! (Stufe 7c2, `highlight-recovery-max`), Task 3: Schaerfen (7d) und
//! lokaler Kontrast (7e) ueber den Detail-Cache. Sets in `ERSETZT_N5`
//! (Verfahren bewusst ersetzt: `noise-max`, Web-Bilateral) zaehlen getrennt
//! von „Stufe fehlt“.

#[path = "common/golden.rs"]
mod golden;

use std::fs;
use std::path::{Path, PathBuf};

use golden::{
    DeModus, GoldenEdit, GoldenSet, de_aus_env, de_grenze_aus, de_modus_aus, de_verletzt,
    delta_e2000, drucke_tabelle, golden_root, gpu_fuer_test, load_sets, max_de_pixel, pruefe_gates,
    read_png, read_source, vergleiche,
};
use lumen_gpu::{Developer, SourceTexture, Variant, output_size, pending_stages};
use lumen_raw::Rgb16Image;

/// R7: Fixtures mit allen Sets.
const R7_VOLL: [&str; 2] = ["Nikon_D7100", "Nikon_1_S2_portrait"];
/// R7: Sets fuer alle uebrigen Fixtures.
const R7_BASIS: [&str; 3] = ["neutral-pv2", "neutral-pv1", "combo-pv2"];

/// Die Sets, die das WGSL nach N4 umsetzt: N2 (15 Spike-Sets + Dynamik,
/// Saettigung, HSL; Ruling 3), die Tonkurve (N3, Stufe 7c) und die 7 Sets
/// mit `edit` (N4, `NEU_N4`).
const UMSETZBAR_N4: [&str; 26] = [
    "neutral-pv2",
    "neutral-pv1",
    "exposure-p2",
    "exposure-m2",
    "contrast-p100",
    "contrast-m100",
    "highlights-m100",
    "shadows-p100",
    "whites-p100",
    "blacks-m100",
    "temperature-p100",
    "temperature-m100",
    "tint-p100",
    "combo-pv2",
    "combo-pv1",
    "vibrance-p100",
    "saturation-m100",
    "hsl-mix",
    "curve-s",
    "crop-rotate",
    "lens-distortion-vignette",
    "lens-tca",
    "mask-linear",
    "mask-radial",
    "masks-max",
    "geo-combo-pv1",
];

/// N4: die 7 Sets mit `edit` (Spec „Neue Sets“).
const NEU_N4: [&str; 7] = [
    "crop-rotate",
    "lens-distortion-vignette",
    "lens-tca",
    "mask-linear",
    "mask-radial",
    "masks-max",
    "geo-combo-pv1",
];

/// N5: die N4-Liste plus die Sets der N5-Stufen, die das WGSL schon kann
/// (Task 2: Lichterrettung, Task 3: Schaerfen, lokaler Kontrast). Die
/// N4-Liste steht unveraendert vorne.
const UMSETZBAR_N5: [&str; 29] = [
    "neutral-pv2",
    "neutral-pv1",
    "exposure-p2",
    "exposure-m2",
    "contrast-p100",
    "contrast-m100",
    "highlights-m100",
    "shadows-p100",
    "whites-p100",
    "blacks-m100",
    "temperature-p100",
    "temperature-m100",
    "tint-p100",
    "combo-pv2",
    "combo-pv1",
    "vibrance-p100",
    "saturation-m100",
    "hsl-mix",
    "curve-s",
    "crop-rotate",
    "lens-distortion-vignette",
    "lens-tca",
    "mask-linear",
    "mask-radial",
    "masks-max",
    "geo-combo-pv1",
    "highlight-recovery-max",
    "sharpness-max",
    "local-contrast-max",
];

/// N5: neu umsetzbare Sets (am Ende von `UMSETZBAR_N5`).
const NEU_N5: [&str; 3] = [
    "highlight-recovery-max",
    "sharpness-max",
    "local-contrast-max",
];

/// N5: Sets, deren Web-Verfahren die Desktop-App bewusst ersetzt; gezaehlter
/// SKIP „Verfahren ersetzt (N5, 4b)“, geprueft vor `pending_stages`.
/// Spec-Wortlaut Manuel 1/4b: das neue Entrauschen ersetzt den Web-Bilateral.
const ERSETZT_N5: [&str; 1] = ["noise-max"];

/// Sets, deren Stufe das WGSL noch nicht hat, obwohl sie zum Meilenstein
/// gehoeren. Seit Task 9 (Stufe 7/7b im WGSL) leer.
const NOCH_NICHT_IM_SHADER: [&str; 0] = [];

/// Stand N5 Task 3 neben der Formel: (19 + 7 + 3) Sets x 2 + 3 Basis-Sets x 6.
const GEPRUEFT_N5: usize = 76;

#[test]
fn noch_nicht_im_shader_leer() {
    assert!(NOCH_NICHT_IM_SHADER.is_empty());
    // Die N4-Sets stehen am Ende der Liste.
    assert_eq!(UMSETZBAR_N4[UMSETZBAR_N4.len() - NEU_N4.len()..], NEU_N4);
    // N5 erweitert die N4-Liste nur am Ende.
    assert_eq!(UMSETZBAR_N5[..UMSETZBAR_N4.len()], UMSETZBAR_N4);
    assert_eq!(UMSETZBAR_N5[UMSETZBAR_N4.len()..], NEU_N5);
}

#[test]
fn golden_edit_parst_sets_json() {
    let sets: serde_json::Value =
        serde_json::from_slice(&fs::read(golden_root().join("sets.json")).unwrap()).unwrap();
    let mut mit_edit: Vec<String> = Vec::new();
    for s in sets.as_array().unwrap() {
        if let Some(e) = s.get("edit") {
            let id = s["id"].as_str().unwrap();
            GoldenEdit::from_value(e).unwrap_or_else(|err| panic!("{id}: {err}"));
            mit_edit.push(id.to_owned());
        }
    }
    assert_eq!(mit_edit, NEU_N4, "Sets mit edit");
    // Ein falscher Schluessel faellt durch (deny_unknown_fields).
    let falsch = serde_json::json!({ "cropRect": { "x0": 0, "y0": 0, "x1": 1, "y1": 1 } });
    assert!(GoldenEdit::from_value(&falsch).is_err());
    let falsch_linse = serde_json::json!({
        "lensCorrection": { "distortion": 0, "vignette": 0, "tcaR": 0, "tcaBlue": 0 }
    });
    assert!(GoldenEdit::from_value(&falsch_linse).is_err());
    // Die Werte kommen in den lumen_core-Typen an (camelCase, Radiant).
    let geo = load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == "geo-combo-pv1")
        .unwrap();
    let p = geo.params();
    assert_eq!(p.geometry.straighten_angle, -0.04);
    assert_eq!(p.geometry.lens.vignette, -0.4);
    assert_eq!(p.masks.len(), 2);
    let tca = load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == "lens-tca")
        .unwrap()
        .params();
    assert_eq!(
        (tca.geometry.lens.tca_r, tca.geometry.lens.tca_b),
        (0.6, -0.6)
    );
}

#[test]
fn de_modus_wird_aus_env_wert_gelesen() {
    assert_eq!(de_modus_aus(None), DeModus::Mittel);
    assert_eq!(de_modus_aus(Some("mean")), DeModus::Mittel);
    assert_eq!(de_modus_aus(Some("pixel")), DeModus::Pixel);
    assert_eq!(de_modus_aus(Some("off")), DeModus::Aus);
    assert_eq!(de_grenze_aus(None), 1.0);
    assert_eq!(de_grenze_aus(Some("1.5")), 1.5);
}

#[test]
fn de_grenze_greift_je_nach_modus() {
    // Messwert aus dem Spike: Mittel 0,08, einzelnes Pixel 1,25.
    assert!(!de_verletzt(DeModus::Mittel, 1.0, 0.08, 1.25));
    assert!(de_verletzt(DeModus::Pixel, 1.0, 0.08, 1.25));
    assert!(!de_verletzt(DeModus::Pixel, 1.5, 0.08, 1.25));
    assert!(de_verletzt(DeModus::Mittel, 1.0, 1.0, 1.0));
    assert!(!de_verletzt(DeModus::Aus, 1.0, 9.0, 9.0));
}

#[test]
fn delta_e2000_referenzwerte_sharma() {
    // Testpaare aus Sharma et al. (2005), Tabelle 1.
    let cases = [
        ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
        ([50.0, -1.0, 2.0], [50.0, 0.0, 0.0], 2.3669),
        ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
        (
            [60.2574, -34.0099, 36.2677],
            [60.4626, -34.1751, 39.4387],
            1.2644,
        ),
    ];
    for (a, b, want) in cases {
        let got = delta_e2000(a, b);
        assert!((got - want).abs() < 1e-4, "{a:?} {b:?}: {got} statt {want}");
    }
}

/// Fixture-Ordner mit `source.rgb16`, sortiert.
fn fixture_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(root)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("source.rgb16").is_file())
        .collect();
    dirs.sort();
    dirs
}

fn fixture_name(dir: &Path) -> String {
    dir.file_name().unwrap().to_string_lossy().into_owned()
}

/// Sets, die R7 fuer dieses Fixture verlangt.
fn r7_sets<'a>(fixture: &str, sets: &'a [GoldenSet]) -> Vec<&'a GoldenSet> {
    sets.iter()
        .filter(|s| R7_VOLL.contains(&fixture) || R7_BASIS.contains(&s.id.as_str()))
        .collect()
}

/// Grund eines SKIPs.
#[derive(Debug, Clone, PartialEq)]
enum Skip {
    /// Verfahren bewusst ersetzt (`ERSETZT_N5`).
    Ersetzt,
    /// Stufe fehlt im WGSL; Text fuer die SKIP-Zeile.
    StufeFehlt(String),
}

impl std::fmt::Display for Skip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Skip::Ersetzt => f.write_str("Verfahren ersetzt (N5, 4b)"),
            Skip::StufeFehlt(g) => f.write_str(g),
        }
    }
}

/// `Ok` = das WGSL kann das Set; `Err` = Grund fuer den SKIP.
fn umsetzbar(set: &GoldenSet) -> Result<(), Skip> {
    if ERSETZT_N5.contains(&set.id.as_str()) {
        return Err(Skip::Ersetzt);
    }
    let pending = pending_stages(&set.adjustments);
    if !pending.is_empty() {
        let gruende: Vec<String> = pending
            .iter()
            .map(|p| format!("{} ({})", p.label(), p.milestone()))
            .collect();
        return Err(Skip::StufeFehlt(gruende.join(", ")));
    }
    if NOCH_NICHT_IM_SHADER.contains(&set.id.as_str()) {
        return Err(Skip::StufeFehlt(
            "Dynamik/Saettigung/HSL (Task 9)".to_owned(),
        ));
    }
    Ok(())
}

/// Erwartete Vergleiche: umsetzbare Sets x R7_VOLL + umsetzbare R7_BASIS-Sets
/// x uebrige Fixtures.
fn erwartete_vergleiche(sets: &[GoldenSet], fixtures: usize) -> usize {
    let alle = sets.iter().filter(|s| umsetzbar(s).is_ok()).count();
    let basis = sets
        .iter()
        .filter(|s| R7_BASIS.contains(&s.id.as_str()) && umsetzbar(s).is_ok())
        .count();
    alle * R7_VOLL.len() + basis * (fixtures - R7_VOLL.len())
}

fn umsetzbare_ids(sets: &[GoldenSet]) -> Vec<String> {
    let mut ids: Vec<String> = sets
        .iter()
        .filter(|s| umsetzbar(s).is_ok())
        .map(|s| s.id.clone())
        .collect();
    ids.sort();
    ids
}

#[test]
fn erwartete_anzahl_aus_r7() {
    let root = golden_root();
    let sets = load_sets(&root);
    let dirs = fixture_dirs(&root);
    assert_eq!(sets.len(), 30, "sets.json");
    assert_eq!(dirs.len(), 8, "Golden-Fixtures");
    for f in R7_VOLL {
        assert!(
            dirs.iter().any(|d| fixture_name(d) == f),
            "R7-Fixture {f} fehlt"
        );
    }
    for b in R7_BASIS {
        let set = sets.iter().find(|s| s.id == b).expect("R7_BASIS-Set fehlt");
        assert!(umsetzbar(set).is_ok(), "R7_BASIS-Set {b} nicht umsetzbar");
    }
    let paare: usize = dirs
        .iter()
        .map(|d| r7_sets(&fixture_name(d), &sets).len())
        .sum();
    assert_eq!(paare, 2 * 30 + 6 * 3, "alle R7-Paare");
    let erwartet = erwartete_vergleiche(&sets, dirs.len());
    let umsetzbar_paare: usize = dirs
        .iter()
        .map(|d| {
            r7_sets(&fixture_name(d), &sets)
                .into_iter()
                .filter(|s| umsetzbar(s).is_ok())
                .count()
        })
        .sum();
    assert_eq!(erwartet, umsetzbar_paare, "Formel gegen Aufzaehlung");
    assert_eq!(erwartet, GEPRUEFT_N5, "N5 Task 3: Formel");
    eprintln!("R7-Paare {paare}, davon umsetzbar {erwartet}");
}

#[test]
fn umsetzbare_ids_explizit() {
    let sets = load_sets(&golden_root());
    let mut erwartet: Vec<String> = UMSETZBAR_N5
        .iter()
        .filter(|id| !NOCH_NICHT_IM_SHADER.contains(id))
        .map(|id| (*id).to_owned())
        .collect();
    erwartet.sort();
    assert_eq!(umsetzbare_ids(&sets), erwartet);
    // Jede ID der Listen existiert in sets.json.
    for id in UMSETZBAR_N5
        .iter()
        .chain(NOCH_NICHT_IM_SHADER.iter())
        .chain(ERSETZT_N5.iter())
    {
        assert!(sets.iter().any(|s| s.id == *id), "{id} fehlt in sets.json");
    }
}

/// Zaehlzeile der Golden-Ausgabe.
fn zaehlzeile(geprueft: usize, ersetzt: usize, stufe_fehlt: usize, png_fehlt: usize) -> String {
    format!(
        "geprueft {geprueft}, ersetzt {ersetzt}, Stufe fehlt {stufe_fehlt}, PNG fehlt {png_fehlt}"
    )
}

#[test]
fn zaehler_ersetzt_getrennt() {
    // Gleiche Zaehlung wie `umsetzbare_sets_treffen_goldens`, ohne GPU: je
    // R7-Paar ersetzt, Stufe fehlt, PNG fehlt oder geprueft.
    let root = golden_root();
    let sets = load_sets(&root);
    let (mut geprueft, mut ersetzt, mut stufe_fehlt, mut png_fehlt) = (0, 0, 0, 0);
    for dir in fixture_dirs(&root) {
        let fixture = fixture_name(&dir);
        for set in r7_sets(&fixture, &sets) {
            match umsetzbar(set) {
                Err(Skip::Ersetzt) => ersetzt += 1,
                Err(Skip::StufeFehlt(_)) => stufe_fehlt += 1,
                Ok(()) if !dir.join(format!("{}.png", set.id)).is_file() => png_fehlt += 1,
                Ok(()) => geprueft += 1,
            }
        }
    }
    assert_eq!(
        zaehlzeile(geprueft, ersetzt, stufe_fehlt, png_fehlt),
        "geprueft 76, ersetzt 2, Stufe fehlt 0, PNG fehlt 0"
    );
    // noise-max ist ersetzt, nicht „Stufe fehlt“, obwohl pending_stages
    // das Entrauschen bis Task 9 meldet.
    let noise = sets
        .iter()
        .find(|s| s.id == "noise-max")
        .expect("noise-max");
    assert!(!pending_stages(&noise.adjustments).is_empty());
    assert_eq!(umsetzbar(noise), Err(Skip::Ersetzt));
    assert_eq!(
        Skip::Ersetzt.to_string(),
        "Verfahren ersetzt (N5, 4b)",
        "SKIP-Grund Spec-Wortlaut"
    );
}

#[test]
fn umsetzbare_sets_treffen_goldens() {
    let root = golden_root();
    let sets = load_sets(&root);
    let require = lumen_raw::testutil::require_fixtures();

    let (de_modus, de_grenze) = de_aus_env();

    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    // Spec-Entscheidung 31: gegen die spezifische Variante pruefen, die die
    // App im eingeschwungenen Zustand nutzt.
    dev.wait_variants();

    let dirs = fixture_dirs(&root);
    assert!(
        !dirs.is_empty(),
        "keine Golden-Fixtures unter {}",
        root.display()
    );

    let mut results = Vec::new();
    let mut stufe_fehlt = 0usize;
    let mut ersetzt = 0usize;
    let mut png_fehlt = Vec::new();
    let mut portrait_checked = false;
    for dir in &dirs {
        let fixture = fixture_name(dir);
        let mut src_cache: Option<(Rgb16Image, SourceTexture)> = None;
        for set in r7_sets(&fixture, &sets) {
            match umsetzbar(set) {
                Ok(()) => {}
                Err(Skip::Ersetzt) => {
                    eprintln!("SKIP {} {fixture}: {}", set.id, Skip::Ersetzt);
                    ersetzt += 1;
                    continue;
                }
                Err(grund) => {
                    eprintln!("SKIP {fixture}/{}: {grund}", set.id);
                    stufe_fehlt += 1;
                    continue;
                }
            }
            let png_path = dir.join(format!("{}.png", set.id));
            if !png_path.is_file() {
                eprintln!("SKIP {fixture}/{}: PNG fehlt", set.id);
                png_fehlt.push(format!("{fixture}/{}", set.id));
                continue;
            }
            let (img, src) = src_cache.get_or_insert_with(|| {
                let img = read_source(dir);
                let src = SourceTexture::upload(gpu, &img).expect("Upload");
                (img, src)
            });
            let (gw, gh, golden) = read_png(&png_path);
            let params = set.params();
            // Goldens laufen ohne Rauschmodell (N5 Task 6): kein Vorpass,
            // `noise-max` steht in `ERSETZT_N5`.
            assert_eq!(params.noise, None, "{fixture}/{}: Rauschmodell", set.id);
            assert_eq!(
                [gw, gh],
                output_size(img.width, img.height, &params),
                "{fixture}/{}: Groesse",
                set.id
            );
            let out = dev.render_to_rgba8(gpu, src, &params).expect("Rendern");
            assert_eq!(
                dev.__last_variant(),
                Variant::for_render(&params, img.width, img.height),
                "{fixture}/{}: spezifische Variante",
                set.id
            );
            if img.height > img.width {
                portrait_checked = true;
            }
            results.push(vergleiche(&fixture, &set.id, &out, &golden));
        }
    }

    drucke_tabelle(&results, de_modus, de_grenze);
    let max_de_pixel = max_de_pixel(&results);
    eprintln!(
        "{}, max dE pixel {max_de_pixel:.3}",
        zaehlzeile(results.len(), ersetzt, stufe_fehlt, png_fehlt.len())
    );
    if require {
        assert!(
            png_fehlt.is_empty(),
            "LUMEN_REQUIRE_FIXTURES: {} Golden-PNGs fehlen: {}",
            png_fehlt.len(),
            png_fehlt.join(", ")
        );
        assert_eq!(
            results.len(),
            erwartete_vergleiche(&sets, dirs.len()),
            "LUMEN_REQUIRE_FIXTURES: Anzahl Vergleiche"
        );
        let ids: Vec<String> = results
            .iter()
            .map(|r| r.set.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut erwartet: Vec<String> = UMSETZBAR_N5
            .iter()
            .filter(|id| !NOCH_NICHT_IM_SHADER.contains(id))
            .map(|id| (*id).to_owned())
            .collect();
        erwartet.sort();
        assert_eq!(ids, erwartet, "gepruefte Set-IDs gegen UMSETZBAR_N5");
        assert_eq!(results.len(), GEPRUEFT_N5, "N5 Task 3: Anzahl Vergleiche");
        assert!(portrait_checked, "kein Hochformat-Fixture geprueft");
    }
    pruefe_gates(&results, de_modus, de_grenze);
}
