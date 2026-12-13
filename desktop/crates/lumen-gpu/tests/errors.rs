//! Fehlerpfade: kein Adapter, ungueltige Quelle, Texturlimit, verlorenes Geraet.

use lumen_core::adjustments::Adjustments;
use lumen_gpu::{DevelopParams, Developer, Gpu, GpuError, SourceTexture};
use lumen_raw::Rgb16Image;

fn gpu_fuer_test() -> Gpu {
    let gpu = Gpu::headless().expect("GPU fuer den Test noetig");
    eprintln!(
        "Adapter: {} ({:?}, {:?})",
        gpu.adapter_info.name, gpu.adapter_info.device_type, gpu.adapter_info.backend
    );
    gpu
}

fn bild(width: u32, height: u32, len: usize) -> Rgb16Image {
    Rgb16Image {
        width,
        height,
        data: vec![0x8000; len],
    }
}

#[test]
fn hochladen_ohne_panik() {
    let gpu = gpu_fuer_test();

    for (w, h) in [(0, 4), (4, 0), (0, 0)] {
        match SourceTexture::upload(&gpu, &bild(w, h, 0)) {
            Err(GpuError::EmptyImage) => {}
            Err(e) => panic!("{w}x{h}: falscher Fehler: {e}"),
            Ok(_) => panic!("{w}x{h}: leeres Bild darf nicht hochgeladen werden"),
        }
    }

    match SourceTexture::upload(&gpu, &bild(2, 2, 11)) {
        Err(e) => assert_eq!(
            e,
            GpuError::BadLength {
                expected: 12,
                got: 11
            }
        ),
        Ok(_) => panic!("11 Werte fuer 2x2 duerfen nicht hochgeladen werden"),
    }
    match SourceTexture::upload(&gpu, &bild(2, 2, 13)) {
        Err(e) => assert_eq!(
            e,
            GpuError::BadLength {
                expected: 12,
                got: 13
            }
        ),
        Ok(_) => panic!("13 Werte fuer 2x2 duerfen nicht hochgeladen werden"),
    }

    let max = gpu.limits.max_texture_dimension_2d;
    let width = max + 1;
    match SourceTexture::upload(&gpu, &bild(width, 1, width as usize * 3)) {
        Err(e) => assert_eq!(
            e,
            GpuError::TextureTooLarge {
                width,
                height: 1,
                max
            }
        ),
        Ok(_) => panic!("Upload ueber dem Texturlimit darf nicht gelingen"),
    }

    // Ein gueltiges Bild geht danach weiter durch (das Geraet ist heil).
    let src = SourceTexture::upload(&gpu, &bild(2, 2, 12)).expect("gueltiger Upload");
    let dev = Developer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    let out = dev
        .render_to_rgba8(
            &gpu,
            &src,
            &DevelopParams::from_adjustments(&Adjustments::new_image()),
        )
        .expect("Rendern nach Fehlern");
    assert_eq!(out.len(), 2 * 2 * 4);
    assert!(!gpu.is_lost());
    assert_eq!(gpu.lost_reason(), None);
}

#[test]
fn fehlertexte_deutsch() {
    let cases = [
        (
            GpuError::NoAdapter,
            "Kein passender GPU-Adapter gefunden (Vulkan-, DX12- oder GL-Treiber prüfen).",
        ),
        (
            GpuError::RequestDevice("x".into()),
            "GPU-Gerät konnte nicht angelegt werden: x",
        ),
        (
            GpuError::TextureTooLarge {
                width: 20000,
                height: 10,
                max: 16384,
            },
            "Bild 20000×10 ist größer als das Texturlimit der GPU (16384 px).",
        ),
        (
            GpuError::EmptyImage,
            "Das Bild hat keine Pixel (Breite oder Höhe 0).",
        ),
        (
            GpuError::BadLength {
                expected: 12,
                got: 11,
            },
            "Bilddaten passen nicht zur Größe: 12 Werte erwartet, 11 erhalten.",
        ),
        (
            GpuError::Readback("x".into()),
            "Ergebnis konnte nicht von der GPU gelesen werden: x",
        ),
        (
            GpuError::DeviceLost("x".into()),
            "Die Verbindung zur GPU ist verloren gegangen: x",
        ),
        (
            GpuError::BadTexture("x".into()),
            "Textur ist für das Histogramm nicht geeignet: x",
        ),
        (
            GpuError::OutOfMemory("x".into()),
            "Zu wenig Grafikspeicher: x",
        ),
        (
            GpuError::BadRenderRef("x".into()),
            "Ungültiger Kachel-Bezug: x",
        ),
    ];
    for (err, text) in cases {
        assert_eq!(err.to_string(), text, "{err:?}");
    }
}

#[test]
fn geraet_verloren_wird_gemeldet() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    let img = bild(4, 4, 4 * 4 * 3);
    let src = SourceTexture::upload(&gpu, &img).expect("Upload vor dem Verlust");
    let p = DevelopParams::from_adjustments(&Adjustments::new_image());
    dev.render_to_rgba8(&gpu, &src, &p)
        .expect("Rendern vor dem Verlust");
    assert!(!gpu.is_lost());

    gpu.device.destroy();
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    assert!(gpu.is_lost(), "Device-lost-Callback kam nicht an");
    let reason = gpu.lost_reason().expect("Grund fehlt");
    eprintln!("Grund: {reason}");
    assert!(!reason.is_empty());

    match dev.render_to_rgba8(&gpu, &src, &p) {
        Err(GpuError::DeviceLost(r)) => assert_eq!(r, reason),
        Err(e) => panic!("falscher Fehler: {e}"),
        Ok(_) => panic!("Rendern auf verlorenem Geraet darf nicht gelingen"),
    }
    match SourceTexture::upload(&gpu, &img) {
        Err(GpuError::DeviceLost(r)) => assert_eq!(r, reason),
        Err(e) => panic!("falscher Fehler: {e}"),
        Ok(_) => panic!("Upload auf verlorenes Geraet darf nicht gelingen"),
    }
}

/// N6 Task 20: `Gpu::share` setzt keinen zweiten Device-lost-Callback; der
/// Verlust des Geraets zeigt sich in beiden Griffen (App-Neustartpfad und
/// `lumen-thumb-gpu`).
#[test]
fn geteiltes_gpu_sieht_verlust() {
    let gpu = gpu_fuer_test();
    let geteilt = gpu.share();
    assert!(!gpu.is_lost());
    assert!(!geteilt.is_lost());
    geteilt.device.destroy();
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    assert!(gpu.is_lost(), "Original sieht den Verlust nicht");
    assert!(geteilt.is_lost(), "geteilter Griff sieht den Verlust nicht");
    assert_eq!(gpu.lost_reason(), geteilt.lost_reason());
}

#[test]
fn ohne_adapter_lesbarer_fehler() {
    let erwartet = "Kein passender GPU-Adapter gefunden (Vulkan-, DX12- oder GL-Treiber prüfen).";
    // Leere Backend-Menge (frueher Ausstieg) und ein Backend, das es nativ
    // nicht gibt (Weg ueber request_adapter).
    for backends in [wgpu::Backends::empty(), wgpu::Backends::BROWSER_WEBGPU] {
        let err = match Gpu::headless_with(backends) {
            Err(e) => e,
            Ok(_) => panic!("{backends:?}: darf keinen Adapter liefern"),
        };
        assert_eq!(err, GpuError::NoAdapter, "{backends:?}");
        assert_eq!(err.to_string(), erwartet, "{backends:?}");
    }
}

/// Parameter mit Entrauschen, Schaerfen und einer Radialmaske (alle drei
/// Vorpass-Caches).
fn vorpass_params(img: &Rgb16Image) -> DevelopParams {
    use lumen_core::mask::{
        LocalAdjustments, MaskId, MaskInstance, MaskShape, PointUv, RadialMask,
    };
    let mut a = Adjustments::new_image();
    a.noise_reduction = 0.5;
    a.sharpness = 0.5;
    DevelopParams::from_adjustments(&a)
        .with_masks(vec![MaskInstance {
            id: MaskId("m0".into()),
            shape: MaskShape::Radial(RadialMask {
                center: PointUv { u: 0.5, v: 0.5 },
                rx: 0.3,
                ry: 0.2,
                feather: 0.4,
            }),
            local_adj: LocalAdjustments {
                exposure: 0.5,
                ..LocalAdjustments::default()
            },
        }])
        .with_noise(Some(lumen_gpu::estimate_noise(img, 2)))
}

/// Review r1 GPU-8: Geraeteverlust liefert `DeviceLost` und leert alle drei
/// Vorpass-Caches.
#[test]
fn geraeteverlust_leert_vorpass_caches() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    let img = Rgb16Image {
        width: 64,
        height: 48,
        data: (0..64 * 48 * 3)
            .map(|i| (i * 977 % 65_536) as u16)
            .collect(),
    };
    let src = SourceTexture::upload(&gpu, &img).expect("Upload");
    let p = vorpass_params(&img);
    dev.render_to_rgba8(&gpu, &src, &p)
        .expect("Rendern vor dem Verlust");
    assert_eq!(dev.__denoise_cache_entries(), 1);
    assert_eq!(dev.__detail_cache_entries(), 1);
    assert_eq!(dev.__mask_effect_entries(), 1);

    gpu.device.destroy();
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    assert!(gpu.is_lost());
    let r = dev.render_to_rgba8(&gpu, &src, &p);
    assert!(matches!(r, Err(GpuError::DeviceLost(_))), "{:?}", r.err());
    assert_eq!(dev.__denoise_cache_entries(), 0, "Entrauschen-Cache");
    assert_eq!(dev.__detail_cache_entries(), 0, "Detail-Cache");
    assert_eq!(dev.__mask_effect_entries(), 0, "Masken-Cache");
}

/// Review r1 GPU-5 (b): Geraeteverlust mitten im Export (zwischen zwei
/// Scheduler-Einreichungen) kommt als `DeviceLost`, nicht als Lesefehler;
/// danach ist kein Hintergrund-Submit mehr „in Arbeit“.
#[test]
fn geraeteverlust_im_export_ist_device_lost() {
    use lumen_gpu::{ExportRenderer, GpuScheduler, SchedClock};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    struct Uhr(AtomicU64);
    impl SchedClock for Uhr {
        fn now_ms(&self) -> u64 {
            self.0.fetch_add(1, Ordering::SeqCst)
        }
    }
    let gpu = gpu_fuer_test();
    let img = Rgb16Image {
        width: 96,
        height: 64,
        data: (0..96 * 64 * 3)
            .map(|i| (i * 613 % 65_536) as u16)
            .collect(),
    };
    let p = vorpass_params(&img);
    let sched = GpuScheduler::new(Arc::new(Uhr(AtomicU64::new(0))));
    let ex = ExportRenderer::new(&gpu, Arc::clone(&sched));
    ex.__export_tile_size(Some(32));
    // Der dritte Blick auf `stop` (vor dem dritten Pass der ersten Kachel)
    // zerstoert das Geraet und laesst den Export weiterlaufen.
    let fragen = AtomicU32::new(0);
    let r = ex.render(
        &gpu,
        &img,
        &p,
        &|| {
            if fragen.fetch_add(1, Ordering::SeqCst) == 3 {
                gpu.device.destroy();
                let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            }
            false
        },
        &mut |_, _| {},
    );
    assert!(matches!(r, Err(GpuError::DeviceLost(_))), "{:?}", r.err());
    assert!(!sched.in_flight(), "Platz in Arbeit belegt");
}
