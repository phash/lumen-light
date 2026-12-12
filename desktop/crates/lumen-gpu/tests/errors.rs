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
