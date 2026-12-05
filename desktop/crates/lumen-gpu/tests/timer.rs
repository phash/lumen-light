//! Zeitstempel-Timer um den Kern-Pass: p95 nach naechstem Rang ueber die
//! letzten 30 Frames, Ring aus 3 Query-Sets, der nie blockiert.

#[path = "common/golden.rs"]
mod golden;

use std::time::{Duration, Instant};

use golden::gpu_fuer_test;
use lumen_core::adjustments::{Adjustments, HslAdjustments};
use lumen_gpu::{
    CORE_WINDOW, CoreWindow, DevelopParams, Developer, Gpu, GpuTimer, SourceTexture,
    p95_nearest_rank,
};
use lumen_raw::Rgb16Image;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Synthetischer Verlauf in Proxy-Groesse (kein Fixture noetig).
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

fn ziel(gpu: &Gpu, w: u32, h: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("timer-test-ziel"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// Alle N2-Stufen an: Toene, Weissabgleich, Dynamik, Saettigung, HSL-Mischer.
fn alle_stufen() -> DevelopParams {
    let mut a = Adjustments::new_image();
    a.exposure = 0.4;
    a.contrast = 20.0;
    a.highlights = -30.0;
    a.shadows = 25.0;
    a.whites = 10.0;
    a.blacks = -10.0;
    a.temperature = 15.0;
    a.tint = -5.0;
    a.vibrance = 30.0;
    a.saturation = 10.0;
    let mut hsl = HslAdjustments::default();
    hsl.hue.orange = -10.0;
    hsl.saturation.blue = 25.0;
    hsl.luminance.green = -15.0;
    a.hsl = Some(hsl);
    DevelopParams::from_adjustments(&a)
}

#[test]
fn p95_naechster_rang() {
    let bis_30: Vec<f64> = (1..=30).map(f64::from).collect();
    assert_eq!(p95_nearest_rank(&bis_30), Some(29.0));
    let bis_20: Vec<f64> = (1..=20).map(f64::from).collect();
    assert_eq!(p95_nearest_rank(&bis_20), Some(19.0));
    assert_eq!(p95_nearest_rank(&[]), None);
    // Reihenfolge egal, ein Wert ist sein eigenes p95.
    let mut rueckwaerts = bis_30.clone();
    rueckwaerts.reverse();
    assert_eq!(p95_nearest_rank(&rueckwaerts), Some(29.0));
    assert_eq!(p95_nearest_rank(&[7.5]), Some(7.5));
}

/// Fensterlogik: 35 Werte, es zaehlen nur die letzten 30.
fn pruefe_fenster<T>(t: &mut T, record: fn(&mut T, f64), p95: fn(&T) -> Option<f64>) {
    assert_eq!(p95(t), None, "leer");
    for i in 1..=29 {
        record(t, f64::from(i));
    }
    assert_eq!(p95(t), None, "29 Werte reichen nicht");
    for i in 30..=35 {
        record(t, f64::from(i));
    }
    // Letzte 30 = 6..=35, Rang 29 -> 34.
    assert_eq!(p95(t), Some(34.0));
}

#[test]
fn fenster_30_und_invalidate() {
    assert_eq!(CORE_WINDOW, 30);
    // Ohne GPU, damit die Logik auch auf Adaptern ohne Zeitstempel laeuft.
    let mut w = CoreWindow::new();
    pruefe_fenster(&mut w, CoreWindow::record, CoreWindow::core_p95);
    assert_eq!(w.len(), CORE_WINDOW);
    w.invalidate();
    assert_eq!(w.core_p95(), None, "nach invalidate leer");
    assert_eq!(w.len(), 0);
    // Nicht endliche oder negative Werte zaehlen nicht.
    w.record(f64::NAN);
    w.record(f64::INFINITY);
    w.record(-1.0);
    assert_eq!(w.len(), 0);

    // Derselbe Vertrag am GpuTimer, falls der Adapter Zeitstempel kann.
    let gpu = gpu_fuer_test();
    match GpuTimer::new(gpu) {
        Some(mut t) => {
            pruefe_fenster(&mut t, GpuTimer::record, GpuTimer::core_p95);
            t.invalidate();
            assert_eq!(t.core_p95(), None);
        }
        None => eprintln!("SKIP GpuTimer-Fenster: Adapter ohne TIMESTAMP_QUERY"),
    }
}

#[test]
fn zeitstempel_wenn_verfuegbar() {
    let gpu = gpu_fuer_test();
    let Some(mut timer) = GpuTimer::new(gpu) else {
        eprintln!(
            "SKIP zeitstempel_wenn_verfuegbar: {} ohne TIMESTAMP_QUERY",
            gpu.adapter_info.name
        );
        return;
    };
    let (w, h) = (2560, 1706);
    let dev = Developer::new(gpu, FORMAT);
    let src = SourceTexture::upload(gpu, &verlauf(w, h)).expect("Upload");
    let tex = ziel(gpu, w, h);
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let p = alle_stufen();
    let mut gemessen = 0;
    for _ in 0..40 {
        dev.render_timed(gpu, &src, &p, &view, [w, h], &mut timer)
            .expect("render_timed");
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        gemessen += timer.poll_results();
    }
    assert_eq!(gemessen, 40, "jeder Frame mit Wait-Poll ist gemessen");
    let p95 = timer.core_p95().expect("30 Werte im Fenster");
    eprintln!(
        "core_p95 {p95:.3} ms auf {} ({:?}), {w}x{h}",
        gpu.adapter_info.name, gpu.adapter_info.device_type
    );
    // Plausibilitaetsgrenze: Hardware < 100 ms; ein Software-Adapter (WARP,
    // llvmpipe) hat auch Zeitstempel, rechnet aber auf der CPU (WARP in der
    // Windows-VM: ~0,8 s pro Frame). Gewertet wird core_p95 dort ohnehin nicht.
    let grenze = if gpu.adapter_info.device_type == wgpu::DeviceType::Cpu {
        10_000.0
    } else {
        100.0
    };
    assert!(
        p95 > 0.0 && p95 < grenze,
        "core_p95 {p95} ms ausserhalb (0, {grenze})"
    );
}

#[test]
fn ring_blockiert_nie() {
    let gpu = gpu_fuer_test();
    let Some(mut timer) = GpuTimer::new(gpu) else {
        eprintln!(
            "SKIP ring_blockiert_nie: {} ohne TIMESTAMP_QUERY",
            gpu.adapter_info.name
        );
        return;
    };
    let (w, h) = (640, 427);
    let dev = Developer::new(gpu, FORMAT);
    let src = SourceTexture::upload(gpu, &verlauf(w, h)).expect("Upload");
    let tex = ziel(gpu, w, h);
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let p = alle_stufen();

    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let t0 = Instant::now();
    for _ in 0..5 {
        dev.render_timed(gpu, &src, &p, &view, [w, h], &mut timer)
            .expect("render_timed");
    }
    let dauer = t0.elapsed();
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let fehler = pollster::block_on(scope.pop());
    assert!(fehler.is_none(), "wgpu-Validierungsfehler: {fehler:?}");
    assert!(
        dauer < Duration::from_secs(2),
        "5 render_timed ohne Poll dauerten {dauer:?}"
    );
    let gemessen = timer.poll_results();
    eprintln!("ring: {gemessen} von 5 gemessen, {dauer:?}");
    assert_eq!(
        gemessen, 3,
        "Ring hat 3 Plaetze, der Rest laeuft ungemessen"
    );
    // Danach sind alle Plaetze wieder frei.
    dev.render_timed(gpu, &src, &p, &view, [w, h], &mut timer)
        .expect("render_timed");
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    assert_eq!(timer.poll_results(), 1);
}

#[test]
fn invalidate_verwirft_laufende_messungen() {
    let gpu = gpu_fuer_test();
    let Some(mut timer) = GpuTimer::new(gpu) else {
        eprintln!("SKIP invalidate_verwirft_laufende_messungen: ohne TIMESTAMP_QUERY");
        return;
    };
    let (w, h) = (256, 171);
    let dev = Developer::new(gpu, FORMAT);
    let src = SourceTexture::upload(gpu, &verlauf(w, h)).expect("Upload");
    let tex = ziel(gpu, w, h);
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let p = alle_stufen();
    dev.render_timed(gpu, &src, &p, &view, [w, h], &mut timer)
        .expect("render_timed");
    // Wechsel (z. B. Proxygroesse) waehrend die Messung unterwegs ist.
    timer.invalidate();
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    assert_eq!(timer.poll_results(), 0, "alte Messung zaehlt nicht");
    assert_eq!(timer.core_p95(), None);
}

#[test]
fn fenster_median_fuer_diagnose() {
    // N5 Task 8: Median der letzten 30 Werte (Bench `denoise_pass_*`).
    let mut w = CoreWindow::new();
    for i in 1..=29 {
        w.record(f64::from(i));
    }
    assert_eq!(w.p50(), None, "29 Werte reichen nicht");
    for i in 30..=35 {
        w.record(f64::from(i));
    }
    // Letzte 30 = 6..=35, Mitte (20 + 21) / 2.
    assert_eq!(w.p50(), Some(20.5));
    w.invalidate();
    assert_eq!(w.p50(), None);
}
