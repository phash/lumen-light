//! Render ueber den App-Pfad (Spec „Teststrategie“): `LumenApp` oeffnet die
//! Golden-Quelle von `Nikon_D7100` mit Proxy-Kante 512, setzt die Sets
//! `combo-pv2`, `hsl-mix`, `curve-s` ueber `apply_adjustments`, rendert
//! `Full` und vergleicht mit dem Golden (gleiche Toleranz und dE-Modus wie
//! `lumen-gpu/tests/goldens.rs`). Echte GPU (`Gpu::headless`). N4 (Task 18):
//! `geo-combo-pv1` und `masks-max` mit Geometrie und Masken ueber die
//! Editor-Aktionen.
//!
//! Geoeffnet wird `source.rgb16` als 16-bit-PNG (Ruling Task 14), nicht die
//! NEF: der LibRaw-Proxy weicht bei `hsl-mix` in einem Pixel um 4/255 von der
//! Golden-Quelle ab (Quelle, nicht App-Pfad; `proxy_parity.rs` prueft den
//! Proxy nur mit den drei Grundsets). Der Test prueft Zustand ->
//! `DevelopParams` -> Shader in der App; die PNG laeuft durch denselben
//! Ablauf (`open_staged`, `ImageDecoder`, Proxy, `lumen-prepare`).

mod common;

#[path = "../../../crates/lumen-gpu/tests/common/golden.rs"]
mod golden;

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::{ReadbackRequest, Renderer, Target, WgpuRenderer};
use lumen::session::Stage;
use lumen_core::editor::AdjustmentsInput;
use lumen_core::mask::{LocalAdjustments, MaskInstance, MaskShape};
use lumen_gpu::{Gpu, ReadbackData};
use serde_json::Value;

const FIXTURE: &str = "Nikon_D7100";
const SETS: [&str; 3] = ["combo-pv2", "hsl-mix", "curve-s"];
const KANTE: u32 = 512;

/// Ein Geraet je Testprozess (wie `renderer_gpu.rs`).
fn gpu() -> Arc<Gpu> {
    static GPU: OnceLock<Arc<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| {
        let gpu = Gpu::headless().expect("GPU fuer den Test noetig");
        eprintln!(
            "Adapter: {} ({:?}, {:?})",
            gpu.adapter_info.name, gpu.adapter_info.device_type, gpu.adapter_info.backend
        );
        if let Ok(want) = std::env::var("LUMEN_EXPECT_ADAPTER") {
            assert!(
                gpu.adapter_info.name.contains(&want),
                "Adapter {:?} enthaelt nicht {want:?}",
                gpu.adapter_info.name
            );
        }
        Arc::new(gpu)
    })
    .clone()
}

fn renderer() -> WgpuRenderer {
    let gpu = gpu();
    let egui = egui_wgpu::Renderer::new(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        egui_wgpu::RendererOptions::default(),
    );
    WgpuRenderer::new(gpu, Arc::new(egui::mutex::RwLock::new(egui)))
}

/// Rohes JSON der Sets (fuer `AdjustmentsInput::from_json`).
fn set_json(id: &str) -> Value {
    let root = golden::golden_root();
    let v: Value = serde_json::from_slice(&std::fs::read(root.join("sets.json")).unwrap()).unwrap();
    v.as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt"))["adjustments"]
        .clone()
}

/// Golden-Quelle als 16-bit-PNG in einem Temp-Ordner; `None` = SKIP (ohne
/// Korpus, nur ohne `LUMEN_REQUIRE_FIXTURES`).
fn quelle_als_png(test: &str) -> Option<(common::TempDir, std::path::PathBuf)> {
    let dir = golden::golden_root().join(FIXTURE);
    if !dir.join("source.rgb16").is_file() {
        assert!(
            !lumen_raw::testutil::require_fixtures(),
            "{} fehlt",
            dir.display()
        );
        eprintln!("SKIP {test} (Golden-Quelle fehlt)");
        return None;
    }
    let quelle = golden::read_source(&dir);
    assert_eq!(quelle.width.max(quelle.height), KANTE);
    let tmp = common::TempDir::new(test);
    let pfad = tmp.join("Nikon_D7100-quelle.png");
    image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(quelle.width, quelle.height, quelle.data)
        .unwrap()
        .save_with_format(&pfad, image::ImageFormat::Png)
        .unwrap();
    Some((tmp, pfad))
}

/// App mit echtem Renderer, `pfad` geoeffnet bis `Editable`.
fn app_bearbeitbar(pfad: std::path::PathBuf) -> Harness<'static, LumenApp<WgpuRenderer>> {
    let uhr = Arc::new(FakeClock::new(1_000));
    let mut h: Harness<'static, LumenApp<WgpuRenderer>> = Harness::new_eframe(|cc| {
        let mut deps = AppDeps::test(renderer(), uhr.clone());
        deps.proxy_edge_override = Some(KANTE);
        LumenApp::new(cc, deps)
    });
    h.step();
    h.state_mut().open(pfad);
    let bis = Instant::now() + Duration::from_secs(300);
    while h.state().stage() != Stage::Editable {
        assert!(
            Instant::now() < bis,
            "nicht bearbeitbar: {:?} {:?}",
            h.state().stage(),
            h.state().banners()
        );
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    h
}

/// Rendert (ein `logic()`) und liest `Full` zurueck.
fn render_und_lies(h: &mut Harness<'static, LumenApp<WgpuRenderer>>) -> ReadbackData {
    h.step();
    let r = h.state_mut().renderer_mut();
    assert!(r.request_readback(Target::Full, ReadbackRequest::Whole));
    let bis = Instant::now() + Duration::from_secs(30);
    loop {
        let _ = gpu().device.poll(wgpu::PollType::wait_indefinitely());
        let r = h.state_mut().renderer_mut();
        r.poll();
        if let Some(x) = r.take_readback() {
            return x.expect("Readback");
        }
        assert!(Instant::now() < bis, "Readback kam nicht an");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn vergleiche_set(set: &str, daten: &ReadbackData) -> golden::Ergebnis {
    let dir = golden::golden_root().join(FIXTURE);
    let (pw, ph, png) = golden::read_png(&dir.join(format!("{set}.png")));
    assert_eq!((daten.width, daten.height), (pw, ph), "{set}: Groesse");
    golden::vergleiche(FIXTURE, set, &daten.rgba, &png)
}

#[test]
fn app_pfad_trifft_goldens() {
    let Some((_tmp, pfad)) = quelle_als_png("render-path") else {
        return;
    };
    let mut h = app_bearbeitbar(pfad);
    let (modus, grenze) = golden::de_aus_env();
    let mut results = Vec::new();
    for set in SETS {
        let input = AdjustmentsInput::from_json(&set_json(set));
        h.state_mut().apply_adjustments(&input);
        let daten = render_und_lies(&mut h);
        results.push(vergleiche_set(set, &daten));
    }
    golden::drucke_tabelle(&results, modus, grenze);
    assert_eq!(results.len(), 3, "Vergleiche");
    golden::pruefe_gates(&results, modus, grenze);
}

/// Masken ohne Kennung (die App vergibt eigene).
fn ohne_ids(m: &[MaskInstance]) -> Vec<(MaskShape, LocalAdjustments)> {
    m.iter().map(|m| (m.shape, m.local_adj)).collect()
}

/// N4 (Plan Task 18): Regler per `apply_adjustments`, Zuschnitt, Winkel,
/// Linse und Masken ueber die Editor-Aktionen der App
/// (`apply_geometry_and_masks`: `add_mask`, Overlay-Aenderungen,
/// `set_mask_feather`, lokale Regler), dann `develop_params` -> GPU ->
/// Golden mit dE wie in N3. Der Zustand muss genau das Set ergeben.
fn set_ueber_aktionen(id: &str, test: &str) {
    let Some((_tmp, pfad)) = quelle_als_png(test) else {
        return;
    };
    let sets = golden::load_sets(&golden::golden_root());
    let set = sets
        .iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt"));
    assert!(set.edit.is_some(), "{id} ohne edit");
    let soll = set.params();
    let mut h = app_bearbeitbar(pfad);
    h.state_mut()
        .apply_adjustments(&AdjustmentsInput::from_json(&set_json(id)));
    h.state_mut()
        .apply_geometry_and_masks(&soll.geometry, &soll.masks);
    let ist = h.state().develop_params(false);
    assert_eq!(ist.adjustments, soll.adjustments, "{id}: Regler");
    assert_eq!(ist.geometry, soll.geometry, "{id}: Geometrie");
    assert_eq!(ohne_ids(&ist.masks), ohne_ids(&soll.masks), "{id}: Masken");
    assert_eq!(
        h.state().state().selected_mask(),
        None,
        "{id}: keine Auswahl"
    );

    let (modus, grenze) = golden::de_aus_env();
    let daten = render_und_lies(&mut h);
    let results = vec![vergleiche_set(id, &daten)];
    golden::drucke_tabelle(&results, modus, grenze);
    golden::pruefe_gates(&results, modus, grenze);
}

#[test]
fn geo_combo_pv1_ueber_aktionen() {
    set_ueber_aktionen("geo-combo-pv1", "render-path-geo");
}

#[test]
fn masks_max_ueber_aktionen() {
    set_ueber_aktionen("masks-max", "render-path-masks");
}

/// N5 Task 9: Entrauschen ueber den App-Pfad. Das Rauschmodell kommt aus
/// dem Proxy-Auftrag bzw. dem vollen Decode (`lumen-prepare`), die Regler
/// ueber `PanelHost::set`. Luminanz 0,5 aendert das Bild, zurueck auf 0 ist
/// es bytegleich zum ersten Render ohne Entrauschen.
#[test]
fn entrauschen_ueber_app_pfad() {
    use lumen::ui::panels::{Gesture, PanelHost};

    let Some((_tmp, pfad)) = quelle_als_png("render-path-entrauschen") else {
        return;
    };
    let mut h = app_bearbeitbar(pfad);
    let bis = Instant::now() + Duration::from_secs(300);
    while !h.state().noise_state().is_some_and(|n| n.full) {
        assert!(Instant::now() < bis, "kein volles Rauschmodell");
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    let modell = h.state().noise_state().copied().unwrap().model;
    assert!(
        modell.sigma.iter().flatten().any(|s| *s > 0.0),
        "Rauschmodell ohne Rauschen: {modell:?}"
    );
    let ohne = render_und_lies(&mut h);
    assert_eq!(
        h.state().develop_params(false).noise,
        Some(modell),
        "Modell im Render-Pfad"
    );
    h.state_mut().set("noiseReduction", 0.5, Gesture::Press);
    let mit = render_und_lies(&mut h);
    assert_eq!((mit.width, mit.height), (ohne.width, ohne.height));
    let anders = ohne
        .rgba
        .iter()
        .zip(&mit.rgba)
        .filter(|(a, b)| a != b)
        .count();
    eprintln!("entrauschen_ueber_app_pfad: {anders} Bytes verschieden");
    assert!(anders > 0, "Luminanz 0,5 ohne Wirkung");
    h.state_mut().set("noiseReduction", 0.0, Gesture::Press);
    let zurueck = render_und_lies(&mut h);
    assert!(zurueck.rgba == ohne.rgba, "Luminanz 0 nicht bytegleich");
}

/// N5 Task 10: `highlight-recovery-max`, `sharpness-max`,
/// `local-contrast-max` ueber `PanelHost::set` (wie ein Regler in der
/// Seitenleiste) -> GPU -> Golden mit dE wie N3. Grundstand `neutral-pv2`
/// per `apply_adjustments`, dann nur der N5-Regler ueber den Wirt.
#[test]
fn n5_goldens_ueber_regler() {
    use lumen::ui::panels::{Gesture, PanelHost};
    use lumen_core::adjustments::AdjustmentKey;

    let Some((_tmp, pfad)) = quelle_als_png("render-path-n5") else {
        return;
    };
    let mut h = app_bearbeitbar(pfad);
    let (modus, grenze) = golden::de_aus_env();
    let mut results = Vec::new();
    for (set, key) in [
        ("highlight-recovery-max", AdjustmentKey::HighlightRecovery),
        ("sharpness-max", AdjustmentKey::Sharpness),
        ("local-contrast-max", AdjustmentKey::LocalContrast),
    ] {
        h.state_mut()
            .apply_adjustments(&AdjustmentsInput::from_json(&set_json("neutral-pv2")));
        let soll = set_json(set);
        let wert = soll[key.wire_name()].as_f64().unwrap();
        assert!(wert > 0.0, "{set}");
        h.state_mut().set(key.wire_name(), wert, Gesture::Press);
        for k in AdjustmentKey::ALL {
            assert_eq!(
                h.state().state().adjustments.get(k),
                soll[k.wire_name()].as_f64().unwrap(),
                "{set}: {k:?}"
            );
        }
        let daten = render_und_lies(&mut h);
        results.push(vergleiche_set(set, &daten));
    }
    golden::drucke_tabelle(&results, modus, grenze);
    assert_eq!(results.len(), 3, "Vergleiche");
    golden::pruefe_gates(&results, modus, grenze);
}
