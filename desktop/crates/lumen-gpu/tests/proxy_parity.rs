//! Ruling 7 / Entscheidung F3: der Proxy, den `open_staged` als `Editable`
//! liefert, muss im Look in der Toleranz der Goldens bleiben (max. 2/255,
//! dE2000 nach `LUMEN_DE_MODE`, Default Mittel < 1).
//!
//! - `proxy_wie_voll_in_proxy_groesse`: Proxy (lange Kante 2560) gegen
//!   Full -> `box_downscale(_, 2560)`, beide mit demselben Set gerendert.
//! - `proxy_im_golden_rahmen`: Proxy mit langer Kante 512 gegen das
//!   Golden-PNG.
//! - `messung_half_size_proxy` (ignoriert): der verworfene Weg aus Ruling 7,
//!   Proxy aus dem `half_size`-Decode. Er verfehlt die Toleranz deutlich
//!   (Zahlen im N2-Ledger); deshalb kommt der Proxy aus dem vollen Decode.
//!
//! Quellen kommen aus dem Download-Korpus, nicht aus `source.rgb16`.

#[path = "common/golden.rs"]
mod golden;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use golden::{
    Ergebnis, GoldenSet, de_aus_env, drucke_tabelle, golden_root, gpu_fuer_test, load_sets,
    max_de_pixel, pruefe_gates, read_png, source_size, vergleiche,
};
use lumen_gpu::{DevelopParams, Developer, Gpu, SourceTexture};
use lumen_raw::{
    DecodeMode, DecoderRegistry, OpenOptions, PROXY_MAX_LONG_EDGE, Rgb16Image, StageEvent,
    box_downscale, decode, open_staged, testutil,
};

/// Fixtures (Golden-Ordner, Korpus-Datei).
const FIXTURES: [(&str, &str); 2] = [
    ("Nikon_D7100", "Nikon_D7100.NEF"),
    ("Nikon_1_S2_portrait", "Nikon_1_S2_portrait.NEF"),
];
/// Sets wie R7_BASIS in `goldens.rs`.
const SETS: [&str; 3] = ["neutral-pv2", "neutral-pv1", "combo-pv2"];
/// Erwartete Faelle pro Test mit `LUMEN_REQUIRE_FIXTURES`.
const FAELLE: usize = FIXTURES.len() * SETS.len();
/// Lange Kante der Golden-Quellen.
const GOLDEN_KANTE: u32 = 512;
/// Wartezeit auf den Proxy (Debug-Build auf testbox unter Last).
const STUFE_MAX: Duration = Duration::from_secs(300);

fn sets_fuer_test() -> Vec<GoldenSet> {
    let sets: Vec<GoldenSet> = load_sets(&golden_root())
        .into_iter()
        .filter(|s| SETS.contains(&s.id.as_str()))
        .collect();
    assert_eq!(sets.len(), SETS.len(), "Sets in sets.json");
    sets
}

/// Der `Editable`-Proxy aus `open_staged` mit langer Kante `kante`.
fn proxy(path: &Path, kante: u32) -> Rgb16Image {
    let opts = OpenOptions {
        proxy_long_edge: kante,
        full: false,
        max_threads: None,
        ..OpenOptions::default()
    };
    let open = open_staged(
        path.to_owned(),
        opts,
        Arc::new(DecoderRegistry::with_builtin()),
    );
    while let Some(e) = open.recv_timeout(STUFE_MAX) {
        match e {
            StageEvent::Editable { proxy, .. } => return proxy,
            StageEvent::Failed(err) => panic!("{}: {err}", path.display()),
            StageEvent::Preview { .. }
            | StageEvent::Full { .. }
            | StageEvent::FileSize(_)
            | StageEvent::Fingerprint(_) => {}
        }
    }
    panic!("{}: kein Editable", path.display());
}

fn rendere(gpu: &Gpu, dev: &Developer, img: &Rgb16Image, set: &GoldenSet) -> Vec<u8> {
    let src = SourceTexture::upload(gpu, img).expect("Upload");
    dev.render_to_rgba8(
        gpu,
        &src,
        &DevelopParams::from_adjustments(&set.adjustments),
    )
    .expect("Rendern")
}

/// Tabelle, Zusammenfassung; mit `gates` Anzahl und Toleranz pruefen.
fn abschluss(name: &str, results: &[Ergebnis], gates: bool) {
    let (modus, grenze) = de_aus_env();
    drucke_tabelle(results, modus, grenze);
    eprintln!(
        "{name}: geprueft {}, max dE pixel {:.3}",
        results.len(),
        max_de_pixel(results)
    );
    if !gates {
        return;
    }
    if testutil::require_fixtures() {
        assert_eq!(
            results.len(),
            FAELLE,
            "LUMEN_REQUIRE_FIXTURES: Anzahl Faelle"
        );
    }
    pruefe_gates(results, modus, grenze);
}

fn gleiche_groesse(was: &str, ist: &Rgb16Image, soll: &Rgb16Image) {
    assert_eq!(
        (ist.width, ist.height),
        (soll.width, soll.height),
        "{was}: Groesse {}x{} != {}x{}",
        ist.width,
        ist.height,
        soll.width,
        soll.height
    );
}

#[test]
fn proxy_wie_voll_in_proxy_groesse() {
    let sets = sets_fuer_test();
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let mut results = Vec::new();

    for (fixture, datei) in FIXTURES {
        let Some(path) = testutil::fixture(datei) else {
            continue;
        };
        let p = proxy(&path, PROXY_MAX_LONG_EDGE);
        let (full, _) = decode(&path, DecodeMode::Full).expect("Full-Decode");
        let soll = box_downscale(&full, PROXY_MAX_LONG_EDGE);
        gleiche_groesse(&format!("{fixture} Proxy gegen Full"), &p, &soll);
        eprintln!(
            "{fixture}: Proxy {}x{} (Full {}x{})",
            p.width, p.height, full.width, full.height
        );
        for set in &sets {
            let aus_proxy = rendere(gpu, &dev, &p, set);
            let aus_full = rendere(gpu, &dev, &soll, set);
            results.push(vergleiche(fixture, &set.id, &aus_proxy, &aus_full));
        }
    }
    abschluss("Proxy gegen Full in Proxy-Groesse", &results, true);
}

#[test]
fn proxy_im_golden_rahmen() {
    let sets = sets_fuer_test();
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let root = golden_root();
    let mut results = Vec::new();

    for (fixture, datei) in FIXTURES {
        let Some(path) = testutil::fixture(datei) else {
            continue;
        };
        let dir = root.join(fixture);
        let (gw, gh) = source_size(&dir);
        assert_eq!(gw.max(gh), GOLDEN_KANTE, "{fixture}: Golden-Kante");
        let p = proxy(&path, GOLDEN_KANTE);
        assert_eq!(
            (p.width, p.height),
            (gw, gh),
            "{fixture}: Proxy {}x{} != Golden-Quelle {gw}x{gh}",
            p.width,
            p.height
        );
        for set in &sets {
            let (pw, ph, png) = read_png(&dir.join(format!("{}.png", set.id)));
            assert_eq!((pw, ph), (gw, gh), "{fixture}/{}: PNG-Groesse", set.id);
            let out = rendere(gpu, &dev, &p, set);
            results.push(vergleiche(fixture, &set.id, &out, &png));
        }
    }
    abschluss("Proxy gegen Goldens", &results, true);
}

/// Messung fuer das Ledger, kein Gate: Proxy aus `half_size` gegen Full in
/// Proxy-Groesse (bei kurzer Half-Kante beide auf diese) und gegen die
/// Goldens. `cargo test --release -p lumen-gpu --test proxy_parity --
/// --ignored --nocapture`.
#[test]
#[ignore = "Messung: half_size-Proxy (verworfen nach F3), Zahlen im N2-Ledger"]
fn messung_half_size_proxy() {
    let sets = sets_fuer_test();
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let root = golden_root();
    let (mut gegen_full, mut gegen_golden) = (Vec::new(), Vec::new());

    for (fixture, datei) in FIXTURES {
        let Some(path) = testutil::fixture(datei) else {
            continue;
        };
        let (half, _) = decode(&path, DecodeMode::Half).expect("Half-Decode");
        let (full, _) = decode(&path, DecodeMode::Full).expect("Full-Decode");
        let kante = PROXY_MAX_LONG_EDGE.min(half.width.max(half.height));
        let half_p = box_downscale(&half, kante);
        let full_p = box_downscale(&full, kante);
        gleiche_groesse(&format!("{fixture} Half gegen Full"), &half_p, &full_p);
        eprintln!(
            "{fixture}: Half {}x{}, Full {}x{}, verglichen bei {}x{}",
            half.width, half.height, full.width, full.height, half_p.width, half_p.height
        );
        let dir = root.join(fixture);
        let (gw, gh) = source_size(&dir);
        let half_g = box_downscale(&half, gw.max(gh));
        for set in &sets {
            let a = rendere(gpu, &dev, &half_p, set);
            let b = rendere(gpu, &dev, &full_p, set);
            gegen_full.push(vergleiche(fixture, &set.id, &a, &b));
            let (_, _, png) = read_png(&dir.join(format!("{}.png", set.id)));
            let c = rendere(gpu, &dev, &half_g, set);
            gegen_golden.push(vergleiche(fixture, &set.id, &c, &png));
        }
    }
    abschluss("half_size gegen Full in Proxy-Groesse", &gegen_full, false);
    abschluss("half_size gegen Goldens", &gegen_golden, false);
}
