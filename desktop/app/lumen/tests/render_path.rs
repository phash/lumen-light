//! Render ueber den App-Pfad (Spec „Teststrategie“): `LumenApp` oeffnet die
//! Golden-Quelle von `Nikon_D7100` mit Proxy-Kante 512, setzt die Sets
//! `combo-pv2`, `hsl-mix`, `curve-s` ueber `apply_adjustments`, rendert
//! `Full` und vergleicht mit dem Golden (gleiche Toleranz und dE-Modus wie
//! `lumen-gpu/tests/goldens.rs`). Echte GPU (`Gpu::headless`).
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
use lumen_gpu::Gpu;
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

#[test]
fn app_pfad_trifft_goldens() {
    let dir = golden::golden_root().join(FIXTURE);
    if !dir.join("source.rgb16").is_file() {
        assert!(
            !lumen_raw::testutil::require_fixtures(),
            "{} fehlt",
            dir.display()
        );
        eprintln!("SKIP app_pfad_trifft_goldens (Golden-Quelle fehlt)");
        return;
    }
    let quelle = golden::read_source(&dir);
    assert_eq!(quelle.width.max(quelle.height), KANTE);
    let tmp = common::TempDir::new("render-path");
    let pfad = tmp.join("Nikon_D7100-quelle.png");
    image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(quelle.width, quelle.height, quelle.data)
        .unwrap()
        .save_with_format(&pfad, image::ImageFormat::Png)
        .unwrap();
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

    let (modus, grenze) = golden::de_aus_env();
    let mut results = Vec::new();
    for set in SETS {
        let input = AdjustmentsInput::from_json(&set_json(set));
        h.state_mut().apply_adjustments(&input);
        h.step();
        let r = h.state_mut().renderer_mut();
        assert!(r.request_readback(Target::Full, ReadbackRequest::Whole));
        let bis = Instant::now() + Duration::from_secs(30);
        let daten = loop {
            let _ = gpu().device.poll(wgpu::PollType::wait_indefinitely());
            let r = h.state_mut().renderer_mut();
            r.poll();
            if let Some(x) = r.take_readback() {
                break x.expect("Readback");
            }
            assert!(Instant::now() < bis, "Readback kam nicht an");
            std::thread::sleep(Duration::from_millis(2));
        };
        let (pw, ph, png) = golden::read_png(&dir.join(format!("{set}.png")));
        assert_eq!((daten.width, daten.height), (pw, ph), "{set}: Groesse");
        results.push(golden::vergleiche(FIXTURE, set, &daten.rgba, &png));
    }
    golden::drucke_tabelle(&results, modus, grenze);
    assert_eq!(results.len(), 3, "Vergleiche");
    golden::pruefe_gates(&results, modus, grenze);
}
