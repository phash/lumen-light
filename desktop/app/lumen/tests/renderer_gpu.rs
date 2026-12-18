//! `WgpuRenderer` gegen `lumen-gpu` (Task 13): gleiche Pixel wie
//! `Developer::render_to_rgba8`, feste egui-`TextureId`s je Ziel, Drag ohne
//! eigene Textur, Histogramm „letzte gewinnt“, Vorher = Bypass,
//! Messfenster nach `install` leer, Lesefehler kommt beim Abholen.
//!
//! Headless-`Gpu`, der egui-Renderer liegt auf demselben Geraet.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use lumen::render::{
    NOISE_STRIDE, PrepareJob, PreparedKind, PreparedValue, ProxyOutputs, ReadbackRequest,
    RenderSlot, Renderer, Target, WgpuRenderer, denoise_drag_edge,
};
use lumen_core::adjustments::Adjustments;
use lumen_core::histogram::{HistogramBins, compute_histogram};
use lumen_gpu::{
    CORE_WINDOW, DevelopParams, Developer, Gpu, OverlayMode, ReadbackData, SourceTexture,
};
use lumen_raw::Rgb16Image;
use serde_json::Value;

/// Ein Geraet je Testprozess (wie lumen-gpu `gpu_fuer_test`: parallele
/// `Gpu::headless()` liessen anv sporadisch abstuerzen).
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

/// Die Tests laufen nacheinander: `render_to_rgba8` prueft den Map-Callback
/// direkt nach seinem eigenen `poll(wait)`. Pollt ein anderer Testthread
/// gleichzeitig dasselbe Geraet, kann der den Callback erst danach ausloesen
/// („Puffer wurde nicht abgebildet“, lavapipe ~1 von 7 Laeufen). In der App
/// pollt nur der UI-Thread.
fn exklusiv() -> MutexGuard<'static, ()> {
    static SPERRE: Mutex<()> = Mutex::new(());
    SPERRE.lock().unwrap_or_else(PoisonError::into_inner)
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

fn golden_root() -> PathBuf {
    common::repo_root().join("tests-fixtures/goldens")
}

/// `None` + SKIP-Zeile, wenn die Golden-Quelle fehlt; mit
/// `LUMEN_REQUIRE_FIXTURES=1` ist das ein Fehler.
fn d7100(test: &str) -> Option<Rgb16Image> {
    let dir = golden_root().join("Nikon_D7100");
    if !dir.join("source.rgb16").is_file() {
        assert!(
            std::env::var("LUMEN_REQUIRE_FIXTURES").as_deref() != Ok("1"),
            "{} fehlt (LUMEN_REQUIRE_FIXTURES=1)",
            dir.display()
        );
        eprintln!("SKIP {test} (Golden-Quelle Nikon_D7100 fehlt)");
        return None;
    }
    Some(read_source(&dir))
}

fn read_source(dir: &Path) -> Rgb16Image {
    let meta: Value = serde_json::from_slice(&fs::read(dir.join("source.json")).unwrap()).unwrap();
    let (width, height) = (
        meta["width"].as_u64().unwrap() as u32,
        meta["height"].as_u64().unwrap() as u32,
    );
    let bytes = fs::read(dir.join("source.rgb16")).unwrap();
    assert_eq!(bytes.len(), width as usize * height as usize * 6);
    let data = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    Rgb16Image {
        width,
        height,
        data,
    }
}

fn set(id: &str) -> Adjustments {
    let sets: Value =
        serde_json::from_slice(&fs::read(golden_root().join("sets.json")).unwrap()).unwrap();
    let s = sets
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt"));
    serde_json::from_value(s["adjustments"].clone()).unwrap()
}

/// Synthetischer Verlauf (kein Fixture noetig).
fn verlauf(w: u32, h: u32) -> Rgb16Image {
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            data.push((x * 65535 / (w - 1)) as u16);
            data.push((y * 65535 / (h - 1)) as u16);
            data.push(((x + y) * 65535 / (w + h - 2)) as u16);
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

/// Bereitet den Proxy wie `lumen-prepare` vor und installiert ihn.
fn installiere_proxy(r: &mut WgpuRenderer, proxy: Rgb16Image, drag_edge: u32) {
    let prepare = r.preparer();
    let p = prepare(PrepareJob::Proxy {
        generation: 1,
        proxy: std::sync::Arc::new(proxy),
        drag_edge,
        denoise_drag_edge: denoise_drag_edge(drag_edge),
        outputs: ProxyOutputs::Editor,
    })
    .expect("Aufbereiten");
    assert_eq!(p.kind(), PreparedKind::Proxy);
    r.install(p);
}

/// Wartet auf die GPU, pollt den Renderer und fragt `f`, bis es etwas gibt.
fn warte<T>(r: &mut WgpuRenderer, mut f: impl FnMut(&mut WgpuRenderer) -> Option<T>) -> T {
    let gpu = gpu();
    for _ in 0..200 {
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        r.poll();
        if let Some(x) = f(r) {
            return x;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("GPU-Ergebnis kam nicht an");
}

fn lies(r: &mut WgpuRenderer, t: Target) -> ReadbackData {
    assert!(
        r.request_readback(t, ReadbackRequest::Whole),
        "Readback frei"
    );
    warte(r, |r| r.take_readback()).expect("Readback")
}

fn referenz(img: &Rgb16Image, p: &DevelopParams) -> Vec<u8> {
    let gpu = gpu();
    let dev = Developer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    let src = SourceTexture::upload(&gpu, img).expect("Upload");
    dev.render_to_rgba8(&gpu, &src, p).expect("Rendern")
}

fn kein_fehler(r: &WgpuRenderer) {
    assert_eq!(r.lost(), None, "unerwarteter wgpu-Fehler");
}

#[test]
fn voll_wie_render_to_rgba8() {
    let _sperre = exklusiv();
    let Some(img) = d7100("voll_wie_render_to_rgba8") else {
        return;
    };
    let mut r = renderer();
    let kante = img.width.max(img.height);
    installiere_proxy(&mut r, img.clone(), kante);
    let p = DevelopParams::from_adjustments(&set("combo-pv2"));
    r.render(Target::Full, &p).expect("Rendern");
    let out = lies(&mut r, Target::Full);
    assert_eq!([out.width, out.height], [img.width, img.height]);
    let erwartet = referenz(&img, &p);
    assert!(out.rgba == erwartet, "Full weicht von render_to_rgba8 ab");
    kein_fehler(&r);
}

#[test]
fn texture_ids_stabil() {
    let _sperre = exklusiv();
    let mut r = renderer();
    assert_eq!(r.texture(Target::Full), None);
    assert_eq!(r.preview_texture(), None);
    installiere_proxy(&mut r, verlauf(1200, 800), 960);
    let (full, s1) = r.texture(Target::Full).expect("Full");
    let (drag, d1) = r.texture(Target::Drag).expect("Drag");
    let (before, b1) = r.texture(Target::Before).expect("Before");
    assert_eq!(s1, [1200, 800]);
    assert_eq!(d1, [960, 640]);
    assert_eq!(b1, [1200, 800]);
    let prepare = r.preparer();
    let vorschau = prepare(PrepareJob::Preview {
        generation: 1,
        width: 4,
        height: 2,
        rgba: vec![128; 4 * 2 * 4],
    })
    .expect("Vorschau");
    assert_eq!(vorschau.kind(), PreparedKind::Preview);
    r.install(vorschau);
    let (vor, v1) = r.preview_texture().expect("Vorschau");
    assert_eq!(v1, [4, 2]);

    installiere_proxy(&mut r, verlauf(1000, 1500), 960);
    assert_eq!(r.texture(Target::Full), Some((full, [1000, 1500])));
    assert_eq!(r.texture(Target::Drag), Some((drag, [640, 960])));
    assert_eq!(r.texture(Target::Before), Some((before, [1000, 1500])));
    let vorschau = prepare(PrepareJob::Preview {
        generation: 2,
        width: 3,
        height: 5,
        rgba: vec![7; 3 * 5 * 4],
    })
    .expect("Vorschau");
    r.install(vorschau);
    assert_eq!(r.preview_texture(), Some((vor, [3, 5])));
    let ids = [full, drag, before, vor];
    for (i, a) in ids.iter().enumerate() {
        for b in &ids[i + 1..] {
            assert_ne!(a, b, "jedes Ziel hat eine eigene TextureId");
        }
    }
    r.clear();
    assert_eq!(r.texture(Target::Full), None);
    assert_eq!(r.preview_texture(), None);
    installiere_proxy(&mut r, verlauf(64, 32), 64);
    assert_eq!(r.texture(Target::Full), Some((full, [64, 32])));
    kein_fehler(&r);
}

/// N5 Task 9 (Ruling 15): Proxy 2400, Drag 1200 -> eigenes
/// Entrauschen-Ziehbild 960 mit eigener `TextureId`; es rendert wie
/// `render_to_rgba8` auf dem verkleinerten Proxy und folgt dem Zuschnitt.
/// Proxy- und Noise-Auftrag liefern `estimate_noise(bild, 2)`.
#[test]
fn entrauschen_ziehbild_eigene_textur() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let img = verlauf(2400, 1600);
    let prepare = r.preparer();
    let p = prepare(PrepareJob::Proxy {
        generation: 7,
        proxy: std::sync::Arc::new(img.clone()),
        drag_edge: 1200,
        denoise_drag_edge: denoise_drag_edge(1200),
        outputs: ProxyOutputs::Editor,
    })
    .expect("Aufbereiten");
    let modell = lumen_gpu::estimate_noise(&img, NOISE_STRIDE);
    assert_eq!(p.noise(), Some((7, modell)));
    r.install(p);
    let voll = std::sync::Arc::new(img.clone());
    let n = prepare(PrepareJob::Noise {
        generation: 7,
        image: voll,
    })
    .expect("Schaetzung");
    assert_eq!(n.kind(), PreparedKind::Noise);
    assert_eq!(n.noise(), Some((7, modell)));

    let (drag, d1) = r.texture(Target::Drag).expect("Drag");
    let (denoise, e1) = r
        .texture(Target::DenoiseDrag)
        .expect("Entrauschen-Ziehbild");
    assert_eq!((d1, e1), ([1200, 800], [960, 640]));
    assert_ne!(drag, denoise);
    // Erzwungenes Modell: der Verlauf selbst ist rauschfrei.
    let erzwungen = lumen_gpu::NoiseModel {
        sigma: [[0.01; lumen_gpu::NOISE_CLASSES]; 3],
        ref_long_edge: 2400,
    };
    let mut a = set("combo-pv2");
    a.noise_reduction = 0.5;
    let p = DevelopParams::from_adjustments(&a).with_noise(Some(erzwungen));
    r.render(Target::DenoiseDrag, &p)
        .expect("Entrauschen-Ziehbild");
    let out = lies(&mut r, Target::DenoiseDrag);
    assert_eq!((out.width, out.height), (960, 640));
    let klein = lumen_raw::box_downscale(&img, 960);
    assert!(
        out.rgba == referenz(&klein, &p),
        "weicht von render_to_rgba8 ab"
    );
    // Zuschnitt: alle Ziele wechseln gemeinsam, dieselben IDs.
    let crop = lumen_gpu::Geometry {
        crop: lumen_core::transform::CropRect {
            x0: 0.0,
            y0: 0.0,
            x1: 0.5,
            y1: 0.5,
        },
        ..Default::default()
    };
    let pc = p.clone().with_geometry(crop);
    r.render(Target::DenoiseDrag, &pc).expect("mit Zuschnitt");
    assert_eq!(r.texture(Target::DenoiseDrag), Some((denoise, [480, 320])));
    assert_eq!(r.texture(Target::Drag), Some((drag, [600, 400])));
    r.clear();
    assert_eq!(r.texture(Target::DenoiseDrag), None);
    // Proxy 1600: Drag 960, kein eigenes Entrauschen-Ziehbild.
    installiere_proxy(&mut r, verlauf(1600, 1200), 960);
    assert_eq!(r.texture(Target::DenoiseDrag), None);
    r.render(Target::DenoiseDrag, &p).expect("rendert wie Drag");
    let out = lies(&mut r, Target::DenoiseDrag);
    assert_eq!((out.width, out.height), (960, 720));
    kein_fehler(&r);
}

#[test]
fn drag_ohne_eigene_textur_rendert_voll() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let img = verlauf(900, 600);
    installiere_proxy(&mut r, img.clone(), 900);
    assert_eq!(r.texture(Target::Drag), None, "Drag-Kante = Proxy-Kante");
    let p = DevelopParams::from_adjustments(&set("combo-pv2"));
    r.render(Target::Drag, &p).expect("Drag rendert Full");
    let out = lies(&mut r, Target::Full);
    assert!(out.rgba == referenz(&img, &p), "Drag landet in out_full");
    if !r.timings().timestamps {
        eprintln!("SKIP drag_ohne_eigene_textur_rendert_voll/drag_p95 (Adapter ohne Zeitstempel)");
        kein_fehler(&r);
        return;
    }
    for _ in 0..CORE_WINDOW + 5 {
        r.render(Target::Drag, &p).expect("Drag");
        let _ = gpu().device.poll(wgpu::PollType::wait_indefinitely());
        r.poll();
    }
    let t = r.timings();
    assert!(t.drag_p95_ms.is_some(), "Drag-Fenster misst: {t:?}");
    assert_eq!(t.core_p95_ms, None, "Full-Fenster bleibt leer: {t:?}");
    kein_fehler(&r);
}

#[test]
fn histogramm_letzte_gewinnt() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let img = verlauf(320, 200);
    installiere_proxy(&mut r, img.clone(), 320);
    let p1 = DevelopParams::from_adjustments(&Adjustments::new_image());
    let mut a2 = Adjustments::new_image();
    a2.exposure = 1.5;
    let p2 = DevelopParams::from_adjustments(&a2);
    let cpu = |p: &DevelopParams| -> HistogramBins {
        compute_histogram(&referenz(&img, p), 64).expect("Histogramm")
    };
    // Zwei Anfragen in einem Frame: die zweite wartet und laeuft nach der
    // Abholung der ersten einmal, auf dem dann aktuellen Bild.
    r.render(Target::Full, &p1).unwrap();
    r.request_histogram(Target::Full);
    r.render(Target::Full, &p2).unwrap();
    r.request_histogram(Target::Full);
    let erstes = warte(&mut r, |r| r.take_histogram());
    let zweites = warte(&mut r, |r| r.take_histogram());
    for _ in 0..5 {
        let _ = gpu().device.poll(wgpu::PollType::wait_indefinitely());
        r.poll();
        assert_eq!(r.take_histogram(), None, "genau zwei Ergebnisse");
    }
    assert_eq!(erstes, cpu(&p1));
    assert_eq!(zweites, cpu(&p2));
    assert_ne!(erstes, zweites);
    kein_fehler(&r);
}

#[test]
fn vorher_ist_bypass() {
    let _sperre = exklusiv();
    let Some(img) = d7100("vorher_ist_bypass") else {
        return;
    };
    let mut r = renderer();
    installiere_proxy(&mut r, img.clone(), 512);
    // Ohne Bypass uebergeben: `Before` muss ihn selbst setzen.
    let p = DevelopParams::from_adjustments(&set("combo-pv2"));
    assert!(!p.bypass);
    r.render(Target::Full, &p).expect("Voll");
    r.render(Target::Before, &p).expect("Vorher");
    let out_before = lies(&mut r, Target::Before);
    let mit_bypass = referenz(&img, &p.clone().with_bypass(true));
    let ohne_bypass = referenz(&img, &p);
    assert!(mit_bypass != ohne_bypass, "combo-pv2 aendert das Bild");
    assert!(out_before.rgba == mit_bypass, "Vorher weicht vom Bypass ab");
    let out_full = lies(&mut r, Target::Full);
    assert!(
        out_full.rgba == ohne_bypass,
        "Vorher ueberschreibt out_full nicht"
    );
    kein_fehler(&r);
}

#[test]
fn clear_verwirft_offenen_readback() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let p = DevelopParams::from_adjustments(&Adjustments::new_image());
    let warte_gpu = |r: &mut WgpuRenderer| {
        let _ = gpu().device.poll(wgpu::PollType::wait_indefinitely());
        r.poll();
    };

    // Altes Bild: Readback offen, dann Bildwechsel.
    installiere_proxy(&mut r, verlauf(64, 32), 64);
    r.render(Target::Full, &p).unwrap();
    assert!(r.request_readback(Target::Full, ReadbackRequest::Whole));
    r.clear();
    installiere_proxy(&mut r, verlauf(40, 20), 40);
    r.render(Target::Full, &p).unwrap();
    for _ in 0..5 {
        warte_gpu(&mut r);
        assert!(
            r.take_readback().is_none(),
            "Readback des alten Bildes wird verworfen"
        );
    }
    let neu = lies(&mut r, Target::Full);
    assert_eq!([neu.width, neu.height], [40, 20]);

    // Eine neue Anfrage wird angenommen, ohne das alte Ergebnis abzuholen.
    assert!(r.request_readback(Target::Full, ReadbackRequest::Whole));
    r.clear();
    installiere_proxy(&mut r, verlauf(24, 12), 24);
    r.render(Target::Full, &p).unwrap();
    warte_gpu(&mut r);
    let neu = lies(&mut r, Target::Full);
    assert_eq!([neu.width, neu.height], [24, 12]);

    // Ein Anfragefehler vor dem Bildwechsel kommt danach nicht mehr.
    r.clear();
    assert!(
        r.request_readback(Target::Full, ReadbackRequest::Whole),
        "ohne Proxy: Fehler beim Abholen"
    );
    r.clear();
    installiere_proxy(&mut r, verlauf(24, 12), 24);
    assert!(r.take_readback().is_none(), "Anfragefehler verworfen");
    assert!(r.request_readback(Target::Full, ReadbackRequest::Whole));
    let _ = warte(&mut r, |r| r.take_readback()).expect("Readback");
    kein_fehler(&r);
}

#[test]
fn clear_verwirft_offenes_histogramm() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let p = DevelopParams::from_adjustments(&Adjustments::new_image());
    installiere_proxy(&mut r, verlauf(320, 200), 320);
    r.render(Target::Full, &p).unwrap();
    r.request_histogram(Target::Full);
    r.request_histogram(Target::Full);
    r.clear();
    let img = verlauf(200, 320);
    installiere_proxy(&mut r, img.clone(), 320);
    r.render(Target::Full, &p).unwrap();
    for _ in 0..5 {
        let _ = gpu().device.poll(wgpu::PollType::wait_indefinitely());
        r.poll();
        assert_eq!(
            r.take_histogram(),
            None,
            "Histogramm und Nachlauf des alten Bildes verworfen"
        );
    }
    r.request_histogram(Target::Full);
    let h = warte(&mut r, |r| r.take_histogram());
    assert_eq!(h, compute_histogram(&referenz(&img, &p), 64).unwrap());
    kein_fehler(&r);
}

#[test]
fn install_verwirft_messfenster() {
    let _sperre = exklusiv();
    let mut r = renderer();
    installiere_proxy(&mut r, verlauf(640, 400), 640);
    if !r.timings().timestamps {
        eprintln!("SKIP install_verwirft_messfenster (Adapter ohne Zeitstempel)");
        return;
    }
    let p = DevelopParams::from_adjustments(&Adjustments::new_image());
    // CORE_WINDOW Frames, damit das Fenster voll ist (vorher ist p95 ohnehin None).
    let mut n = 0;
    while r.timings().core_p95_ms.is_none() {
        assert!(n < CORE_WINDOW * 4, "Fenster wird nicht voll");
        r.render(Target::Full, &p).unwrap();
        let _ = gpu().device.poll(wgpu::PollType::wait_indefinitely());
        r.poll();
        n += 1;
    }
    installiere_proxy(&mut r, verlauf(500, 300), 500);
    assert_eq!(r.timings().core_p95_ms, None, "install leert das Fenster");
    for _ in 0..10 {
        r.render(Target::Full, &p).unwrap();
        let _ = gpu().device.poll(wgpu::PollType::wait_indefinitely());
        r.poll();
    }
    assert_eq!(
        r.timings().core_p95_ms,
        None,
        "10 neue Frames fuellen es nicht"
    );
    kein_fehler(&r);
}

#[test]
fn lesefehler_bei_anfrage_kommt_beim_abholen() {
    let _sperre = exklusiv();
    let mut r = renderer();
    installiere_proxy(&mut r, verlauf(16, 8), 16);
    r.render(
        Target::Full,
        &DevelopParams::from_adjustments(&Adjustments::new_image()),
    )
    .unwrap();
    assert!(r.request_readback(Target::Full, ReadbackRequest::Texel([16, 0])));
    let e = warte(&mut r, |r| r.take_readback()).expect_err("Texel ausserhalb");
    assert!(e.text.contains("außerhalb"), "{}", e.text);
    assert!(r.take_readback().is_none(), "Fehler kommt genau einmal");
    // Danach ist der Readback wieder frei.
    let px = {
        assert!(r.request_readback(Target::Full, ReadbackRequest::Texel([3, 2])));
        warte(&mut r, |r| r.take_readback()).expect("Texel")
    };
    assert_eq!([px.width, px.height], [1, 1]);
    kein_fehler(&r);
}

#[test]
fn zielgroesse_folgt_zuschnitt() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let img = verlauf(600, 400);
    installiere_proxy(&mut r, img.clone(), 300);
    let (full, _) = r.texture(Target::Full).expect("Full");
    let (drag, _) = r.texture(Target::Drag).expect("Drag");
    let (before, _) = r.texture(Target::Before).expect("Before");
    let crop = lumen_core::transform::CropRect {
        x0: 0.25,
        y0: 0.0,
        x1: 0.75,
        y1: 0.5,
    };
    let p = DevelopParams::from_adjustments(&set("combo-pv2")).with_geometry(lumen_gpu::Geometry {
        crop,
        straighten_angle: 0.05,
        ..Default::default()
    });
    r.render(Target::Full, &p).expect("Full");
    assert_eq!(r.texture(Target::Full), Some((full, [300, 200])));
    assert_eq!(r.texture(Target::Before), Some((before, [300, 200])));
    let out = lies(&mut r, Target::Full);
    assert_eq!([out.width, out.height], [300, 200]);
    assert!(out.rgba == referenz(&img, &p), "Zuschnitt weicht ab");
    r.render(Target::Drag, &p).expect("Drag");
    assert_eq!(r.texture(Target::Drag), Some((drag, [150, 100])));
    r.render(Target::Before, &p).expect("Vorher");
    let vorher = lies(&mut r, Target::Before);
    assert!(
        vorher.rgba == referenz(&img, &p.clone().with_bypass(true)),
        "Vorher weicht ab"
    );
    // Zurueck ohne Zuschnitt: alte Groesse, gleiche IDs.
    let p0 = DevelopParams::from_adjustments(&set("combo-pv2"));
    r.render(Target::Full, &p0).expect("Full");
    assert_eq!(r.texture(Target::Full), Some((full, [600, 400])));
    kein_fehler(&r);
}

/// Neuanlage der Ziele leert den Masken-Cache (Plan Task 10, Ledger-Ruling
/// Task 10): kein Eintrag der alten Groesse bleibt liegen; ohne
/// Groessenwechsel bleibt der Cache stehen.
#[test]
fn zielwechsel_leert_maskencache() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let img = verlauf(600, 400);
    installiere_proxy(&mut r, img.clone(), 300);
    let p = lumen_gpu::frame_sets::frame_edit(DevelopParams::from_adjustments(&set("combo-pv2")));
    r.render(Target::Full, &p).expect("Full");
    assert_eq!(r.__mask_effect_entries(), 1);
    let mut geo = p.geometry.clone();
    geo.crop = lumen_core::transform::CropRect {
        x0: 0.25,
        y0: 0.0,
        x1: 0.75,
        y1: 0.5,
    };
    let pc = p.clone().with_geometry(geo);
    r.render(Target::Full, &pc).expect("Full nach Zuschnitt");
    assert_eq!(
        r.__mask_effect_entries(),
        1,
        "Eintrag der alten Zielgroesse liegt noch im Cache"
    );
    let out = lies(&mut r, Target::Full);
    assert_eq!([out.width, out.height], [300, 200]);
    assert!(
        out.rgba == referenz(&img, &pc),
        "Zuschnitt mit Masken weicht ab"
    );
    // Gleiche Zielgroessen: kein Leeren, Drag kommt dazu, Full trifft.
    r.render(Target::Drag, &pc).expect("Drag");
    r.render(Target::Full, &pc).expect("Full erneut");
    assert_eq!(r.__mask_effect_entries(), 2);
    kein_fehler(&r);
}

/// N7 Task 4: ein Lupen-Platz rendert in Proxy-Ausgabegroesse mit eigener
/// Textur, die Editor-Ziele bleiben unberuehrt; ohne Quelle (freigegeben)
/// scheitert das Rendern, die Ausgabe bleibt; `drop_slot` nimmt sie weg.
#[test]
fn lupen_platz_eigene_textur() {
    let _sperre = exklusiv();
    let mut r = renderer();
    installiere_proxy(&mut r, verlauf(600, 400), 600);
    let editor = r.texture(Target::Full).expect("Editor-Ziel");
    let prepare = r.preparer();
    let p = prepare(PrepareJob::Proxy {
        generation: 2,
        proxy: Arc::new(verlauf(300, 200)),
        drag_edge: 0,
        denoise_drag_edge: 0,
        outputs: ProxyOutputs::Slot(None),
    })
    .expect("Aufbereiten");
    r.install_slot(RenderSlot::Loupe(0), p);
    let params = DevelopParams::from_adjustments(&Adjustments::new_image());
    r.render_slot(RenderSlot::Loupe(0), &params)
        .expect("Rendern");
    let (id, groesse) = r.slot_texture(RenderSlot::Loupe(0)).expect("Platz");
    assert_eq!(groesse, [300, 200]);
    assert_ne!(id, editor.0);
    assert_eq!(r.texture(Target::Full), Some(editor));
    assert_eq!(r.slot_filter(RenderSlot::Tile), wgpu::FilterMode::Nearest);
    assert_eq!(
        r.slot_filter(RenderSlot::Loupe(0)),
        wgpu::FilterMode::Linear
    );
    r.release_slot_source(RenderSlot::Loupe(0));
    assert!(r.render_slot(RenderSlot::Loupe(0), &params).is_err());
    assert_eq!(r.slot_texture(RenderSlot::Loupe(0)), Some((id, [300, 200])));
    r.drop_slot(RenderSlot::Loupe(0));
    assert_eq!(r.slot_texture(RenderSlot::Loupe(0)), None);
    r.release_editor_gpu();
    assert_eq!(r.texture(Target::Full), None);
    kein_fehler(&r);
}

/// Abschluss-Review R1 (app-loupe 16): `ProxyOutputs::Slot(Some(groesse))`
/// legt die Ausgabe gleich in der Groesse des Edit-Stands an (Zuschnitt);
/// `render_slot` behaelt sie (gleiche ID), statt sie neu anzulegen.
#[test]
fn platz_ausgabe_in_zuschnitt_groesse() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let prepare = r.preparer();
    let geo = lumen_gpu::Geometry {
        crop: lumen_core::transform::CropRect {
            x0: 0.0,
            y0: 0.0,
            x1: 0.5,
            y1: 0.5,
        },
        ..Default::default()
    };
    let params = DevelopParams::from_adjustments(&Adjustments::new_image()).with_geometry(geo);
    let groesse = lumen_gpu::output_size(300, 200, &params);
    assert_eq!(groesse, [150, 100]);
    let p = prepare(PrepareJob::Proxy {
        generation: 4,
        proxy: Arc::new(verlauf(300, 200)),
        drag_edge: 0,
        denoise_drag_edge: 0,
        outputs: ProxyOutputs::Slot(Some(groesse)),
    })
    .expect("Aufbereiten");
    r.install_slot(RenderSlot::Loupe(0), p);
    let vorher = r.slot_texture(RenderSlot::Loupe(0)).expect("Ausgabe");
    assert_eq!(vorher.1, [150, 100]);
    r.render_slot(RenderSlot::Loupe(0), &params)
        .expect("Rendern");
    assert_eq!(
        r.slot_texture(RenderSlot::Loupe(0)),
        Some(vorher),
        "keine neue Ausgabe"
    );
    kein_fehler(&r);
}

/// N7 Task 16 (Uebertrag Task 5 Minor 3): `ProxyOutputs::SourceOnly` legt
/// keine Ausgabe an. In einen Platz mit Ausgabe bleibt deren Textur (gleiche
/// ID und Groesse); in einen Platz ohne Ausgabe legt `render_slot` sie an.
#[test]
fn nur_quelle_ohne_neue_ausgabe() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let prepare = r.preparer();
    let job = |outputs| PrepareJob::Proxy {
        generation: 3,
        proxy: Arc::new(verlauf(300, 200)),
        drag_edge: 0,
        denoise_drag_edge: 0,
        outputs,
    };
    let params = DevelopParams::from_adjustments(&Adjustments::new_image());
    r.install_slot(
        RenderSlot::Loupe(0),
        prepare(job(ProxyOutputs::Slot(None))).expect("a"),
    );
    r.render_slot(RenderSlot::Loupe(0), &params).expect("a");
    let vorher = r.slot_texture(RenderSlot::Loupe(0)).expect("Ausgabe");
    r.release_slot_source(RenderSlot::Loupe(0));
    let p = prepare(job(ProxyOutputs::SourceOnly)).expect("b");
    assert_eq!(p.kind(), PreparedKind::Proxy);
    r.install_slot(RenderSlot::Loupe(0), p);
    assert_eq!(r.slot_texture(RenderSlot::Loupe(0)), Some(vorher));
    r.render_slot(RenderSlot::Loupe(0), &params).expect("b");
    assert_eq!(r.slot_texture(RenderSlot::Loupe(0)), Some(vorher));
    // Leerer Platz: nur Quelle, Ausgabe entsteht beim Rendern.
    r.install_slot(
        RenderSlot::Loupe(1),
        prepare(job(ProxyOutputs::SourceOnly)).expect("c"),
    );
    assert_eq!(r.slot_texture(RenderSlot::Loupe(1)), None);
    r.render_slot(RenderSlot::Loupe(1), &params).expect("c");
    let (id, groesse) = r.slot_texture(RenderSlot::Loupe(1)).expect("angelegt");
    assert_eq!(groesse, [300, 200]);
    assert_ne!(id, vorher.0);
    let px = r.__read_slot(RenderSlot::Loupe(1)).expect("lesbar");
    assert_eq!(px.len(), 300 * 200 * 4);
    assert!(px.iter().any(|b| *b != 0), "gerendert");
    kein_fehler(&r);
}

/// N7 Task 5: `swap_slots` tauscht Ausgabe und egui-ID zweier Lupen-Plaetze
/// (Blaettern ohne Develop); ein erneuter Upload in einen Platz mit Ausgabe
/// laesst die Ausgabe stehen, bis neu gerendert wird.
#[test]
fn lupen_plaetze_tauschen_und_ausgabe_bleibt() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let prepare = r.preparer();
    let job = |w: u32, h: u32| PrepareJob::Proxy {
        generation: 4,
        proxy: Arc::new(verlauf(w, h)),
        drag_edge: 0,
        denoise_drag_edge: 0,
        outputs: ProxyOutputs::Slot(None),
    };
    let params = DevelopParams::from_adjustments(&Adjustments::new_image());
    r.install_slot(RenderSlot::Loupe(0), prepare(job(300, 200)).expect("a"));
    r.install_slot(RenderSlot::Loupe(1), prepare(job(240, 160)).expect("b"));
    r.render_slot(RenderSlot::Loupe(0), &params).expect("a");
    r.render_slot(RenderSlot::Loupe(1), &params).expect("b");
    let a = r.slot_texture(RenderSlot::Loupe(0)).expect("a");
    let b = r.slot_texture(RenderSlot::Loupe(1)).expect("b");
    r.swap_slots(RenderSlot::Loupe(0), RenderSlot::Loupe(1));
    assert_eq!(r.slot_texture(RenderSlot::Loupe(0)), Some(b));
    assert_eq!(r.slot_texture(RenderSlot::Loupe(1)), Some(a));
    // Kachel-Platz tauscht nie (anderer Filter).
    r.swap_slots(RenderSlot::Loupe(0), RenderSlot::Tile);
    assert_eq!(r.slot_texture(RenderSlot::Loupe(0)), Some(b));
    // Quelle frei, neu hochgeladen: Ausgabe bleibt bis zum Render.
    r.release_slot_source(RenderSlot::Loupe(0));
    r.install_slot(RenderSlot::Loupe(0), prepare(job(240, 160)).expect("b2"));
    assert_eq!(r.slot_texture(RenderSlot::Loupe(0)), Some(b));
    r.render_slot(RenderSlot::Loupe(0), &params)
        .expect("nach neuem Upload");
    kein_fehler(&r);
}

/// N7 Task 6: die Zoom-Kachel (`PrepareJob::Tile`, Ruling 5) laedt nur das
/// Quellfenster hoch, rendert ueber `render_uncached_ref` in Kachelgroesse
/// und ist bei egui mit `FilterMode::Nearest` angemeldet (1:1-Pixel).
#[test]
fn kachel_platz_nearest_und_ausschnitt() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let prepare = r.preparer();
    let voll = Arc::new(verlauf(600, 400));
    let params = DevelopParams::from_adjustments(&Adjustments::new_image());
    let out = lumen_gpu::output_size(600, 400, &params);
    let tile = [100, 50, 200, 120];
    let rr = lumen_gpu::RenderRef {
        src_size: [600, 400],
        window: lumen_gpu::source_window(&params, [600, 400], out, tile),
        out_size: out,
        out_tile: tile,
    };
    let p = prepare(PrepareJob::Tile {
        generation: 9,
        full: Arc::clone(&voll),
        r: rr,
        thresholds: None,
    })
    .expect("Kachel aufbereiten");
    assert_eq!(p.kind(), PreparedKind::Tile);
    assert_eq!(
        r.slot_texture(RenderSlot::Tile),
        None,
        "noch nicht gerendert"
    );
    r.install_slot(RenderSlot::Tile, p);
    r.render_slot(RenderSlot::Tile, &params)
        .expect("Kachel rendern");
    let (id, groesse) = r.slot_texture(RenderSlot::Tile).expect("Kachel");
    assert_eq!(groesse, [200, 120]);
    assert_eq!(r.slot_filter(RenderSlot::Tile), wgpu::FilterMode::Nearest);
    // Quelle frei: die Ausgabe bleibt sichtbar, ein neuer Render scheitert.
    r.release_slot_source(RenderSlot::Tile);
    assert_eq!(r.slot_texture(RenderSlot::Tile), Some((id, [200, 120])));
    assert!(r.render_slot(RenderSlot::Tile, &params).is_err());
    r.drop_slot(RenderSlot::Tile);
    assert_eq!(r.slot_texture(RenderSlot::Tile), None);
    kein_fehler(&r);
}

/// N7 Task 7c: Schaerfemessung als reiner CPU-Auftrag, Overlay je Platz in
/// Ausgabegroesse (Lupe) bzw. Kachelgroesse (Kachel, mit Kachel-Maske), das
/// Overlay wandert mit `swap_slots` und faellt mit `drop_slot` bzw.
/// `drop_overlay_slot` weg.
#[test]
fn schaerfe_overlay_je_platz() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let prepare = r.preparer();
    let voll = Arc::new(verlauf(600, 400));
    let rauschen = lumen_gpu::NoiseModel {
        sigma: [[0.0; 8]; 3],
        ref_long_edge: 600,
    };
    let m = prepare(PrepareJob::Sharpness {
        full: Arc::clone(&voll),
        noise: rauschen,
        edges_long_edge: 300,
    })
    .expect("Messung");
    assert_eq!(m.kind(), PreparedKind::Sharpness);
    let map = m.sharpness().expect("Messung im Ergebnis");
    assert_eq!(map.src_size, [600, 400]);
    assert_eq!(map.edges_size, [300, 200]);
    assert!(m.sharpness_ms().is_some());
    let params = DevelopParams::from_adjustments(&Adjustments::new_image());
    // Ohne Ausgabe kein Overlay.
    assert!(
        r.render_overlay_slot(RenderSlot::Loupe(0), &map, &params, OverlayMode::Edges)
            .is_err()
    );
    let proxy = |w: u32, h: u32| PrepareJob::Proxy {
        generation: 5,
        proxy: Arc::new(verlauf(w, h)),
        drag_edge: 0,
        denoise_drag_edge: 0,
        outputs: ProxyOutputs::Slot(None),
    };
    r.install_slot(RenderSlot::Loupe(0), prepare(proxy(300, 200)).expect("a"));
    r.install_slot(RenderSlot::Loupe(1), prepare(proxy(240, 160)).expect("b"));
    r.render_slot(RenderSlot::Loupe(0), &params).expect("a");
    r.render_slot(RenderSlot::Loupe(1), &params).expect("b");
    r.release_slot_source(RenderSlot::Loupe(0));
    assert_eq!(r.overlay_texture(RenderSlot::Loupe(0)), None);
    // Ohne Quelle (nach dem Render frei) geht das Overlay trotzdem.
    r.render_overlay_slot(RenderSlot::Loupe(0), &map, &params, OverlayMode::Edges)
        .expect("Overlay a");
    r.render_overlay_slot(RenderSlot::Loupe(1), &map, &params, OverlayMode::Heatmap)
        .expect("Overlay b");
    let oa = r.overlay_texture(RenderSlot::Loupe(0)).expect("a");
    let ob = r.overlay_texture(RenderSlot::Loupe(1)).expect("b");
    assert_eq!(oa.1, [300, 200]);
    assert_eq!(ob.1, [240, 160]);
    assert_ne!(oa.0, r.slot_texture(RenderSlot::Loupe(0)).unwrap().0);
    // Gleiche egui-ID beim zweiten Pass.
    r.render_overlay_slot(RenderSlot::Loupe(0), &map, &params, OverlayMode::Heatmap)
        .expect("Overlay a2");
    assert_eq!(r.overlay_texture(RenderSlot::Loupe(0)), Some(oa));
    r.swap_slots(RenderSlot::Loupe(0), RenderSlot::Loupe(1));
    assert_eq!(r.overlay_texture(RenderSlot::Loupe(0)), Some(ob));
    assert_eq!(r.overlay_texture(RenderSlot::Loupe(1)), Some(oa));
    r.drop_overlay_slot(RenderSlot::Loupe(0));
    assert_eq!(r.overlay_texture(RenderSlot::Loupe(0)), None);
    assert!(
        r.slot_texture(RenderSlot::Loupe(0)).is_some(),
        "Ausgabe bleibt"
    );
    r.drop_slot(RenderSlot::Loupe(1));
    assert_eq!(r.overlay_texture(RenderSlot::Loupe(1)), None);
    // Kachel mit Kachel-Maske in voller Aufloesung.
    let out = lumen_gpu::output_size(600, 400, &params);
    let tile = [100, 50, 200, 120];
    let rr = lumen_gpu::RenderRef {
        src_size: [600, 400],
        window: lumen_gpu::source_window(&params, [600, 400], out, tile),
        out_size: out,
        out_tile: tile,
    };
    let k = prepare(PrepareJob::Tile {
        generation: 6,
        full: Arc::clone(&voll),
        r: rr,
        thresholds: Some(map.thresholds),
    })
    .expect("Kachel");
    r.install_slot(RenderSlot::Tile, k);
    r.render_slot(RenderSlot::Tile, &params)
        .expect("Kachel rendern");
    r.release_slot_source(RenderSlot::Tile);
    r.render_overlay_slot(RenderSlot::Tile, &map, &params, OverlayMode::Edges)
        .expect("Overlay Kachel");
    assert_eq!(
        r.overlay_texture(RenderSlot::Tile).map(|t| t.1),
        Some([200, 120])
    );
    r.drop_slot(RenderSlot::Tile);
    assert_eq!(r.overlay_texture(RenderSlot::Tile), None);
    kein_fehler(&r);
}

/// N7 Task 7c Fix-Runde 1: Messung und Kachel-Maske sind im Preparer
/// hochgeladen; Overlay-Passes (auch Moduswechsel) laden auf dem UI-Thread
/// nichts hoch.
#[test]
fn schaerfe_ohne_upload_im_ui_thread() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let prepare = r.preparer();
    let voll = Arc::new(verlauf(600, 400));
    let rauschen = lumen_gpu::NoiseModel {
        sigma: [[0.0; 8]; 3],
        ref_long_edge: 600,
    };
    let m = prepare(PrepareJob::Sharpness {
        full: Arc::clone(&voll),
        noise: rauschen,
        edges_long_edge: 300,
    })
    .expect("Messung");
    let map = m.sharpness().expect("Messung");
    let params = DevelopParams::from_adjustments(&Adjustments::new_image());
    let proxy = prepare(PrepareJob::Proxy {
        generation: 5,
        proxy: Arc::new(verlauf(300, 200)),
        drag_edge: 0,
        denoise_drag_edge: 0,
        outputs: ProxyOutputs::Slot(None),
    })
    .expect("Proxy");
    r.install_slot(RenderSlot::Loupe(0), proxy);
    r.render_slot(RenderSlot::Loupe(0), &params)
        .expect("Render");
    r.install_sharpness(RenderSlot::Loupe(0), m);
    let u0 = r.__overlay_uploads();
    for mode in [OverlayMode::Edges, OverlayMode::Heatmap, OverlayMode::Edges] {
        r.render_overlay_slot(RenderSlot::Loupe(0), &map, &params, mode)
            .expect("Overlay");
    }
    assert_eq!(r.__overlay_uploads() - u0, 0, "Lupe");
    let out = lumen_gpu::output_size(600, 400, &params);
    let tile = [100, 50, 200, 120];
    let rr = lumen_gpu::RenderRef {
        src_size: [600, 400],
        window: lumen_gpu::source_window(&params, [600, 400], out, tile),
        out_size: out,
        out_tile: tile,
    };
    let k = prepare(PrepareJob::Tile {
        generation: 6,
        full: Arc::clone(&voll),
        r: rr,
        thresholds: Some(map.thresholds),
    })
    .expect("Kachel");
    r.install_slot(RenderSlot::Tile, k);
    r.render_slot(RenderSlot::Tile, &params)
        .expect("Kachel rendern");
    for mode in [OverlayMode::Edges, OverlayMode::Heatmap, OverlayMode::Edges] {
        r.render_overlay_slot(RenderSlot::Tile, &map, &params, mode)
            .expect("Kachel-Overlay");
    }
    assert_eq!(r.__overlay_uploads() - u0, 0, "Kachel");
    assert_eq!(
        r.overlay_texture(RenderSlot::Tile).map(|t| t.1),
        Some([200, 120])
    );
    kein_fehler(&r);
}

/// Review R2 app-loupe, Finding 5 (Task 7c aufgeschoben): scheitert nur der
/// Upload der Kachel-Kanten, bleibt die 1:1-Kachel; das Overlay nimmt die
/// Maske der Bild-Messung. Der naechste Auftrag laedt die Kanten wieder.
#[test]
fn kachel_ohne_kanten_bei_kanten_fehler() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let prepare = r.preparer();
    let voll = Arc::new(verlauf(600, 400));
    let rauschen = lumen_gpu::NoiseModel {
        sigma: [[0.0; 8]; 3],
        ref_long_edge: 600,
    };
    let map = prepare(PrepareJob::Sharpness {
        full: Arc::clone(&voll),
        noise: rauschen,
        edges_long_edge: 300,
    })
    .expect("Messung")
    .sharpness()
    .expect("Messung");
    let params = DevelopParams::from_adjustments(&Adjustments::new_image());
    let out = lumen_gpu::output_size(600, 400, &params);
    let tile = [100, 50, 200, 120];
    let rr = lumen_gpu::RenderRef {
        src_size: [600, 400],
        window: lumen_gpu::source_window(&params, [600, 400], out, tile),
        out_size: out,
        out_tile: tile,
    };
    let job = || PrepareJob::Tile {
        generation: 6,
        full: Arc::clone(&voll),
        r: rr,
        thresholds: Some(map.thresholds),
    };
    r.__fail_tile_edges(1);
    let k = prepare(job()).expect("Kachel trotz Kanten-Fehler");
    assert_eq!(k.kind(), PreparedKind::Tile);
    r.install_slot(RenderSlot::Tile, k);
    assert!(!r.__has_tile_edges(), "ohne Kachel-Kanten");
    r.render_slot(RenderSlot::Tile, &params)
        .expect("Kachel rendern");
    assert_eq!(
        r.slot_texture(RenderSlot::Tile).map(|t| t.1),
        Some([200, 120])
    );
    r.render_overlay_slot(RenderSlot::Tile, &map, &params, OverlayMode::Edges)
        .expect("Overlay mit Bild-Messung");
    assert_eq!(
        r.overlay_texture(RenderSlot::Tile).map(|t| t.1),
        Some([200, 120])
    );
    // Haken verbraucht: der naechste Auftrag hat wieder Kanten.
    r.install_slot(RenderSlot::Tile, prepare(job()).expect("Kachel"));
    assert!(r.__has_tile_edges(), "Kanten wieder da");
    r.drop_slot(RenderSlot::Tile);
    kein_fehler(&r);
}

/// Abschluss-Review R1 gpu-raw (Findings 1/2): `drop_slot` und ein
/// Kachelwechsel geben die Overlay-Bindungsgruppen frei, die Kanten- bzw.
/// Heatmap-Texturen des Platzes halten; nach dem Schliessen bleibt keine im
/// Cache.
#[test]
fn drop_slot_gibt_overlay_bindungsgruppen_frei() {
    let _sperre = exklusiv();
    let mut r = renderer();
    let prepare = r.preparer();
    let voll = Arc::new(verlauf(600, 400));
    let rauschen = lumen_gpu::NoiseModel {
        sigma: [[0.0; 8]; 3],
        ref_long_edge: 600,
    };
    let m = prepare(PrepareJob::Sharpness {
        full: Arc::clone(&voll),
        noise: rauschen,
        edges_long_edge: 300,
    })
    .expect("Messung");
    let map = m.sharpness().expect("Messung");
    let params = DevelopParams::from_adjustments(&Adjustments::new_image());
    let proxy = prepare(PrepareJob::Proxy {
        generation: 5,
        proxy: Arc::new(verlauf(300, 200)),
        drag_edge: 0,
        denoise_drag_edge: 0,
        outputs: ProxyOutputs::Slot(None),
    })
    .expect("Proxy");
    r.install_slot(RenderSlot::Loupe(0), proxy);
    r.render_slot(RenderSlot::Loupe(0), &params)
        .expect("Render");
    r.install_sharpness(RenderSlot::Loupe(0), m);
    r.render_overlay_slot(RenderSlot::Loupe(0), &map, &params, OverlayMode::Edges)
        .expect("Overlay");
    assert_eq!(r.__overlay_bind_groups(), 1);
    let out = lumen_gpu::output_size(600, 400, &params);
    let kachel = |tile: [u32; 4], generation: u64| {
        let rr = lumen_gpu::RenderRef {
            src_size: [600, 400],
            window: lumen_gpu::source_window(&params, [600, 400], out, tile),
            out_size: out,
            out_tile: tile,
        };
        prepare(PrepareJob::Tile {
            generation,
            full: Arc::clone(&voll),
            r: rr,
            thresholds: Some(map.thresholds),
        })
        .expect("Kachel")
    };
    r.install_slot(RenderSlot::Tile, kachel([100, 50, 200, 120], 6));
    r.render_slot(RenderSlot::Tile, &params)
        .expect("Kachel rendern");
    r.render_overlay_slot(RenderSlot::Tile, &map, &params, OverlayMode::Edges)
        .expect("Kachel-Overlay");
    assert_eq!(r.__overlay_bind_groups(), 2);
    // Verschieben: neue Kachel-Maske, die Gruppe der alten faellt weg.
    r.install_slot(RenderSlot::Tile, kachel([140, 60, 200, 120], 7));
    assert_eq!(r.__overlay_bind_groups(), 1, "alte Kachel-Maske frei");
    r.render_slot(RenderSlot::Tile, &params)
        .expect("Kachel rendern 2");
    r.render_overlay_slot(RenderSlot::Tile, &map, &params, OverlayMode::Edges)
        .expect("Kachel-Overlay 2");
    assert_eq!(r.__overlay_bind_groups(), 2);
    r.drop_slot(RenderSlot::Tile);
    r.drop_slot(RenderSlot::Loupe(0));
    assert_eq!(r.__overlay_bind_groups(), 0, "nach dem Schliessen leer");
    kein_fehler(&r);
}
