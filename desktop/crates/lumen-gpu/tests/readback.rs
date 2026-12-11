//! Asynchroner Readback (`ReadbackPass`) fuer Auto-Ton/WB und Pipette:
//! Ganzbild und Einzeltexel gegen das blockierende `render_to_rgba8`.
//! N4 Task 7: `render_to_rgba8` rendert in `output_size` (Crop-Groesse) und
//! wartet hoechstens `READBACK_TIMEOUT` (`GpuError::ReadbackTimeout`).

#[path = "common/golden.rs"]
mod golden;

use golden::{golden_root, gpu_fuer_test, load_sets, read_source};
use std::sync::mpsc;
use std::time::Duration;

use lumen_core::transform::CropRect;
use lumen_gpu::{
    DevelopParams, Developer, Geometry, Gpu, GpuError, READBACK_TIMEOUT, ReadbackPass,
    SourceTexture, output_size,
};
use lumen_raw::Rgb16Image;

/// Breite, die keine 64 Pixel (256 Byte) teilt: Zeilen werden aufgefuellt.
const BREITE: u32 = 341;

/// Linke `BREITE` Spalten der D7100-Quelle (341 x 341).
fn quelle_341() -> Rgb16Image {
    let img = read_source(&golden_root().join("Nikon_D7100"));
    assert!(img.width >= BREITE && img.height > 200, "Quelle zu klein");
    let w = img.width as usize;
    let data = (0..img.height as usize)
        .flat_map(|y| {
            img.data[y * w * 3..(y * w + BREITE as usize) * 3]
                .iter()
                .copied()
        })
        .collect();
    Rgb16Image {
        width: BREITE,
        height: img.height,
        data,
    }
}

fn combo_pv2() -> DevelopParams {
    let set = load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == "combo-pv2")
        .expect("combo-pv2 fehlt in sets.json");
    DevelopParams::from_adjustments(&set.adjustments)
}

/// Rgba8Unorm-Ziel wie `out_full` in der App.
fn ziel(gpu: &Gpu, w: u32, h: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("readback-test-ziel"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// Entwickelt `combo-pv2` in ein frisches Ziel; liefert Ziel und die
/// blockierende Referenz aus `render_to_rgba8`.
fn entwickelt(gpu: &Gpu) -> (wgpu::Texture, Vec<u8>, u32, u32) {
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let img = quelle_341();
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let p = combo_pv2();
    let tex = ziel(gpu, img.width, img.height);
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    dev.render(gpu, &src, &p, &view, [img.width, img.height])
        .expect("Rendern");
    let referenz = dev.render_to_rgba8(gpu, &src, &p).expect("Referenz");
    (tex, referenz, img.width, img.height)
}

fn warte(gpu: &Gpu) {
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

/// Wartet auf das Ergebnis von `pass`. Das Geraet ist mit parallelen Tests
/// geteilt (`gpu_fuer_test`): ein `poll` eines anderen Threads kann den
/// Map-Rueckruf ausfuehren, waehrend unser `poll` schon zurueckkehrt. Darum
/// erneut pollen, bis das Ergebnis da ist (hoechstens 10 s).
fn abholen(gpu: &Gpu, pass: &mut ReadbackPass) -> Result<lumen_gpu::ReadbackData, GpuError> {
    let start = std::time::Instant::now();
    loop {
        warte(gpu);
        if let Some(r) = pass.try_take() {
            return r;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Ergebnis da (nach 10 s)"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn ganzbild_wie_render_to_rgba8() {
    let gpu = gpu_fuer_test();
    let (tex, referenz, w, h) = entwickelt(gpu);
    let mut pass = ReadbackPass::new(gpu);
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    assert!(
        pass.request_whole(gpu, &tex).expect("Anfrage"),
        "angenommen"
    );
    assert!(pass.is_pending());
    let daten = abholen(gpu, &mut pass).expect("lesbar");
    let fehler = pollster::block_on(scope.pop());
    assert!(fehler.is_none(), "wgpu-Validierungsfehler: {fehler:?}");
    assert_eq!((daten.width, daten.height), (w, h));
    assert_eq!(
        daten.rgba.len(),
        (w * h * 4) as usize,
        "Zeilen ohne Fuellung"
    );
    assert!(
        daten.rgba == referenz,
        "Ganzbild weicht von render_to_rgba8 ab"
    );
    assert!(!pass.is_pending(), "nach dem Abholen frei");
}

#[test]
fn texel_wie_ganzbild() {
    let gpu = gpu_fuer_test();
    let (tex, referenz, w, _) = entwickelt(gpu);
    let mut pass = ReadbackPass::new(gpu);
    assert!(pass.request_texel(gpu, &tex, 17, 200).expect("Anfrage"));
    let daten = abholen(gpu, &mut pass).expect("lesbar");
    assert_eq!((daten.width, daten.height), (1, 1));
    let i = ((200 * w + 17) * 4) as usize;
    assert_eq!(daten.rgba, referenz[i..i + 4].to_vec());
    // Danach ist der Pass wieder frei: Ganzbild mit demselben Pass.
    assert!(pass.request_whole(gpu, &tex).expect("Anfrage"));
    let ganz = abholen(gpu, &mut pass).expect("lesbar");
    assert_eq!(ganz.rgba[i..i + 4], daten.rgba[..]);
}

#[test]
fn zweite_anfrage_waehrend_offen() {
    let gpu = gpu_fuer_test();
    let (tex, _, _, _) = entwickelt(gpu);
    let mut pass = ReadbackPass::new(gpu);
    assert!(pass.request_whole(gpu, &tex).expect("erste Anfrage"));
    assert!(!pass.request_whole(gpu, &tex).expect("zweite Anfrage"));
    assert!(!pass.request_texel(gpu, &tex, 0, 0).expect("Texel-Anfrage"));
    warte(gpu);
    // Abgebildet, aber nicht abgeholt: weiterhin belegt.
    assert!(pass.is_pending());
    assert!(!pass.request_texel(gpu, &tex, 0, 0).expect("Texel-Anfrage"));
    let daten = abholen(gpu, &mut pass).expect("lesbar");
    assert_eq!(daten.width, BREITE, "das erste (Ganzbild) gewinnt");
    assert!(pass.try_take().is_none(), "kein zweites Ergebnis");
    assert!(!pass.is_pending());
}

#[test]
fn abholen_ohne_anfrage_none() {
    let gpu = gpu_fuer_test();
    let mut pass = ReadbackPass::new(gpu);
    assert!(!pass.is_pending());
    assert!(pass.try_take().is_none());
}

#[test]
fn ungeeignete_textur_gibt_fehler() {
    let gpu = gpu_fuer_test();
    let mut pass = ReadbackPass::new(gpu);
    let ohne_copy = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("readback-test-ohne-copy"),
        size: wgpu::Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    match pass.request_whole(gpu, &ohne_copy) {
        Err(GpuError::Readback(text)) => assert!(text.contains("COPY_SRC"), "{text}"),
        other => panic!("Readback-Fehler erwartet, war {other:?}"),
    }
    let tex = ziel(gpu, 8, 8);
    match pass.request_texel(gpu, &tex, 8, 0) {
        Err(GpuError::Readback(text)) => assert!(text.contains("(8, 0)"), "{text}"),
        other => panic!("Readback-Fehler erwartet, war {other:?}"),
    }
    assert!(!pass.is_pending(), "nach Fehler nichts offen");
}

#[test]
fn render_to_rgba8_in_crop_groesse() {
    let gpu = gpu_fuer_test();
    let img = read_source(&golden_root().join("Nikon_D7100"));
    assert_eq!((img.width, img.height), (512, 341), "Golden-Quelle");
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let p = combo_pv2().with_geometry(Geometry {
        crop: CropRect {
            x0: 0.1,
            y0: 0.15,
            x1: 0.85,
            y1: 0.9,
        },
        ..Geometry::default()
    });
    let [w, h] = output_size(img.width, img.height, &p);
    assert!(w < img.width && h < img.height, "Crop verkleinert: {w}x{h}");
    let out = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(out.len(), (w * h * 4) as usize, "Laenge = {w}x{h}x4");
    // Ohne Crop bleibt es die Quellgroesse.
    let voll = dev
        .render_to_rgba8(gpu, &src, &combo_pv2())
        .expect("Rendern");
    assert_eq!(voll.len(), (img.width * img.height * 4) as usize);
}

#[test]
fn readback_timeout_ist_fehler() {
    assert_eq!(READBACK_TIMEOUT, Duration::from_secs(10));
    let warte = lumen_gpu::__warte_auf_abbildung::<wgpu::BufferAsyncError>;
    // Zeitueberschreitung schon beim Warten auf die GPU.
    let (_tx, rx) = mpsc::channel();
    assert_eq!(
        warte(
            Err(wgpu::PollError::Timeout),
            &rx,
            Duration::from_millis(10)
        ),
        Err(GpuError::ReadbackTimeout)
    );
    // GPU fertig, aber der Abbild-Callback kommt nie.
    let (_tx, rx) = mpsc::channel();
    assert_eq!(
        warte(
            Ok(wgpu::PollStatus::WaitSucceeded),
            &rx,
            Duration::from_millis(10)
        ),
        Err(GpuError::ReadbackTimeout)
    );
    // Callback kam: kein Fehler.
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(())).expect("senden");
    assert_eq!(
        warte(
            Ok(wgpu::PollStatus::QueueEmpty),
            &rx,
            Duration::from_millis(10)
        ),
        Ok(())
    );
    // Callback verworfen (Sender weg): Readback-Fehler, kein Timeout.
    let (tx, rx) = mpsc::channel::<Result<(), wgpu::BufferAsyncError>>();
    drop(tx);
    assert!(matches!(
        warte(
            Ok(wgpu::PollStatus::QueueEmpty),
            &rx,
            Duration::from_millis(10)
        ),
        Err(GpuError::Readback(_))
    ));
    assert_eq!(
        GpuError::ReadbackTimeout.to_string(),
        "Die GPU hat das Ergebnis nicht innerhalb von 10 s geliefert."
    );
}
