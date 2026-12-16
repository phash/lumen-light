//! N7 Task 16 (Optimierungsrunde, CPU-Spitze): `SourceTexture::upload_window`
//! laedt ein Fenster direkt aus dem ganzen Bild in Streifen hoch, ohne
//! Zwischenkopie des Ausschnitts und ohne Half-Puffer in voller Groesse. Das
//! Ergebnis gleicht `upload` des ausgeschnittenen Bildes.

#[path = "common/golden.rs"]
mod golden;

use golden::gpu_fuer_test;
use lumen_core::adjustments::Adjustments;
use lumen_gpu::{DevelopParams, Developer, GpuError, SourceTexture};
use lumen_raw::Rgb16Image;

/// Muster mit Zeilen- und Spaltenwechseln (verrutschte Streifen fallen auch
/// nach 8 bit auf).
fn muster(w: u32, h: u32) -> Rgb16Image {
    let mut data = Vec::with_capacity(w as usize * h as usize * 3);
    for y in 0..h {
        for x in 0..w {
            let v = (x * 7919 + y * 104_729) % 65_536;
            data.extend_from_slice(&[v as u16, ((v * 3) % 65_536) as u16, (65_535 - v) as u16]);
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

fn ausschnitt(img: &Rgb16Image, f: [u32; 4]) -> Rgb16Image {
    let mut data = Vec::new();
    for y in f[1]..f[1] + f[3] {
        let s = ((y * img.width + f[0]) * 3) as usize;
        data.extend_from_slice(&img.data[s..s + f[2] as usize * 3]);
    }
    Rgb16Image {
        width: f[2],
        height: f[3],
        data,
    }
}

#[test]
fn fenster_upload_wie_ausschnitt() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new_lazy(gpu, wgpu::TextureFormat::Rgba8Unorm);
    let mut p = DevelopParams::from_adjustments(&Adjustments::new_image());
    p.bypass = true;
    // Breite 1500: Streifen von 4 MiB = 349 Zeilen, Fenster 1100 Zeilen hoch
    // -> vier Streifen, der letzte kuerzer.
    let img = muster(1700, 1300);
    for f in [[37, 91, 1500, 1100], [0, 0, 1700, 1300], [1699, 1299, 1, 1]] {
        let a = SourceTexture::upload(gpu, &ausschnitt(&img, f)).expect("upload");
        let b = SourceTexture::upload_window(gpu, &img, f).expect("upload_window");
        assert_eq!((b.width, b.height), (f[2], f[3]));
        let ra = dev.render_to_rgba8(gpu, &a, &p).expect("render a");
        let rb = dev.render_to_rgba8(gpu, &b, &p).expect("render b");
        assert!(ra == rb, "Fenster {f:?}: Ausgaben verschieden");
    }
}

#[test]
fn fenster_ausserhalb_abgelehnt() {
    let gpu = gpu_fuer_test();
    let img = muster(64, 48);
    for f in [[0, 0, 65, 48], [10, 40, 10, 9], [0, 0, 0, 5]] {
        assert!(
            matches!(
                SourceTexture::upload_window(gpu, &img, f),
                Err(GpuError::EmptyImage | GpuError::BadLength { .. })
            ),
            "Fenster {f:?}"
        );
    }
}
