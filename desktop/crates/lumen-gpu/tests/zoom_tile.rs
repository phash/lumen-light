//! N7 Task 2: Zoom-Kachel ueber die N8-Naht und `Developer::evict_source`.
//!
//! - `zoom_kachel_wie_ausschnitt`: Quelle = 3000 x 2000-Ausschnitt aus der
//!   Mitte des vollen `Nikon_D7100`-Decodes (als ganze Quelle). R aus
//!   `zoom_tile_plan` (Flaeche 1280 x 720, Mitte und linke obere Ecke),
//!   Quellfenster aus `source_window`, Kachel per `render_uncached_ref`
//!   gegen den Ausschnitt des ganzen `render_uncached` nach der
//!   N8-Paritaetsregel (`common/paritaet.rs`): Identitaet bitgleich, sonst
//!   hoechstens 0,01 % der Werte > 1/255 (Software-Adapter 0,1 %) und je
//!   Kachelkante hoechstens 2.
//! - `evict_source_laesst_andere_quellen`: zwei Quellen ueber den gecachten
//!   Weg, `evict_source(a)` -> naechster Render von a rechnet Entrauschen und
//!   Detail neu, b bleibt Treffer. Masken-Wirkung wird nicht geprueft (bleibt).

#[path = "common/golden.rs"]
mod golden;
#[path = "common/paritaet.rs"]
mod paritaet;

use golden::{GoldenSet, golden_root, gpu_fuer_test, load_sets, read_source};
use lumen_core::editor::view_window::zoom_tile_plan;
use lumen_core::lens::LensCorrection;
use lumen_core::transform::CropRect;
use lumen_gpu::{
    DevelopParams, Developer, EXPORT_FORMAT, Geometry, Gpu, RenderRef, SourceTexture,
    estimate_noise, frame_sets, half_to_u16, output_size, source_window,
};
use lumen_raw::{DecodeMode, Rgb16Image, decode, testutil};
use paritaet::paritaet_bericht;

const KORPUS_DATEI: &str = "Nikon_D7100.NEF";
/// Ausschnitt des vollen Decodes, der als ganze Quelle dient.
const QUELLE: [u32; 2] = [3000, 2000];
/// Sichtflaeche der Lupe (physische Pixel).
const FLAECHE: [u32; 2] = [1280, 720];
/// Faelle x Lagen mit `LUMEN_REQUIRE_FIXTURES`.
const VERGLEICHE: usize = 6 * 2;

fn set(id: &str) -> GoldenSet {
    load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt"))
}

/// Wie lumen-bench: combo-pv2 + Dynamik 0,3 + HSL aus hsl-mix + Kurve aus
/// curve-s (Spike `n7-viewwindow` `base_params`).
fn basis() -> DevelopParams {
    let mut a = set("combo-pv2").adjustments;
    a.vibrance = 0.3;
    a.hsl = set("hsl-mix").adjustments.hsl;
    a.tone_curve = set("curve-s").adjustments.tone_curve;
    DevelopParams::from_adjustments(&a)
}

/// Ausschnitt `f` (x, y, w, h).
fn ausschnitt(img: &Rgb16Image, f: [u32; 4]) -> Rgb16Image {
    let mut data = Vec::with_capacity(f[2] as usize * f[3] as usize * 3);
    let breite = img.width as usize;
    for y in f[1] as usize..(f[1] + f[3]) as usize {
        let s = (y * breite + f[0] as usize) * 3;
        data.extend_from_slice(&img.data[s..s + f[2] as usize * 3]);
    }
    Rgb16Image {
        width: f[2],
        height: f[3],
        data,
    }
}

/// Setzt `k` an `t` in eine Kopie von `ganz` (Naht-Pruefung).
fn einsetzen(ganz: &Rgb16Image, t: [u32; 4], k: &Rgb16Image) -> Rgb16Image {
    let mut out = ganz.clone();
    let zeile = t[2] as usize * 3;
    for j in 0..t[3] as usize {
        let d = ((t[1] as usize + j) * ganz.width as usize + t[0] as usize) * 3;
        out.data[d..d + zeile].copy_from_slice(&k.data[j * zeile..(j + 1) * zeile]);
    }
    out
}

fn warte(gpu: &Gpu) {
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

/// `Rgba16Float`-Textur -> RGB16 wie der Export (`half_to_u16`).
fn lies_rgb16(gpu: &Gpu, tex: &wgpu::Texture) -> Rgb16Image {
    let (w, h) = (tex.width(), tex.height());
    let row = w * 8;
    let padded = row.div_ceil(256) * 256;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("zoom-tile-lies"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        tex.size(),
    );
    gpu.queue.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    warte(gpu);
    rx.recv().expect("map").expect("map ok");
    let m = buf.slice(..).get_mapped_range().expect("mapped");
    let mut data = Vec::with_capacity(w as usize * h as usize * 3);
    for y in 0..h as usize {
        let zeile = &m[y * padded as usize..y * padded as usize + row as usize];
        for t in zeile.as_chunks::<8>().0 {
            for c in 0..3 {
                data.push(half_to_u16(u16::from_le_bytes([t[2 * c], t[2 * c + 1]])));
            }
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

fn einreichen(gpu: &Gpu) -> impl FnMut(wgpu::CommandBuffer, f64) -> Option<f64> + '_ {
    move |cmd, _| {
        gpu.queue.submit([cmd]);
        None
    }
}

/// Faelle `(Name, Params, Identitaet = bitgleich, Entrauschen)`.
fn faelle(img: &Rgb16Image) -> Vec<(&'static str, DevelopParams, bool, bool)> {
    let base = basis();
    let mut crop = base.clone();
    crop.geometry.crop = CropRect {
        x0: 0.1,
        y0: 0.05,
        x1: 0.85,
        y1: 0.9,
    };
    crop.geometry.straighten_angle = 10f64.to_radians();
    let mut linse = base.clone();
    linse.geometry.lens = LensCorrection {
        distortion: -0.7,
        vignette: 0.3,
        tca_r: 0.6,
        tca_b: -0.6,
    };
    // 4 Verlaeufe + 4 Radial aus `heavy`, ohne dessen Linse/TCA.
    let masken = frame_sets::heavy(base.clone()).with_geometry(Geometry::default());
    let mut schaerfe = base.clone();
    schaerfe.adjustments.sharpness = 0.5;
    schaerfe.adjustments.local_contrast = 0.4;
    let entrauschen = frame_sets::detail(base.clone(), estimate_noise(img, 2));
    vec![
        ("identitaet", base, true, false),
        ("crop_10grad", crop, false, false),
        ("linse_tca", linse, false, false),
        ("masken_4_4", masken, false, false),
        ("schaerfen_lokaler_kontrast", schaerfe, false, false),
        ("entrauschen", entrauschen, false, true),
    ]
}

#[test]
fn zoom_kachel_wie_ausschnitt() {
    let Some(pfad) = testutil::fixture(KORPUS_DATEI) else {
        assert!(
            !testutil::require_fixtures(),
            "LUMEN_REQUIRE_FIXTURES: {KORPUS_DATEI} fehlt"
        );
        return;
    };
    let (voll, _) = decode(&pfad, DecodeMode::Full).expect("Full-Decode");
    let q = [
        (voll.width - QUELLE[0]) / 2,
        (voll.height - QUELLE[1]) / 2,
        QUELLE[0],
        QUELLE[1],
    ];
    let img = ausschnitt(&voll, q);
    drop(voll);
    let src_size = [img.width, img.height];
    let gpu = gpu_fuer_test();
    let software = gpu.adapter_info.device_type == wgpu::DeviceType::Cpu;
    let dev = Developer::new(gpu, EXPORT_FORMAT);
    dev.wait_variants();
    let ganze_quelle = SourceTexture::upload(gpu, &img).expect("Upload");
    let mut verglichen = 0usize;
    let mut fehler = Vec::new();
    for (name, p, identitaet, denoise) in faelle(&img) {
        let out_full = output_size(src_size[0], src_size[1], &p);
        let tex = dev
            .render_uncached(gpu, &ganze_quelle, &p, out_full, &mut einreichen(gpu))
            .expect("render_uncached");
        warte(gpu);
        let ganz = lies_rgb16(gpu, &tex);
        drop(tex);
        let mitte = [
            f64::from(out_full[0].saturating_sub(FLAECHE[0])) / 2.0,
            f64::from(out_full[1].saturating_sub(FLAECHE[1])) / 2.0,
        ];
        for (lage, scroll) in [("mitte", mitte), ("ecke_oben_links", [0.0, 0.0])] {
            let plan = zoom_tile_plan(scroll, FLAECHE, out_full, denoise);
            let r = plan.render.to_array();
            let window = source_window(&p, src_size, out_full, r);
            let fenster = SourceTexture::upload(gpu, &ausschnitt(&img, window)).expect("Upload");
            let rr = RenderRef {
                src_size,
                window,
                out_size: out_full,
                out_tile: r,
            };
            let tex = dev
                .render_uncached_ref(gpu, &fenster, &p, rr, &mut einreichen(gpu))
                .expect("render_uncached_ref");
            warte(gpu);
            let kachel = lies_rgb16(gpu, &tex);
            assert_eq!([kachel.width, kachel.height], [r[2], r[3]]);
            let anteil = paritaet_bericht(&ausschnitt(&ganz, r), &kachel, &[]);
            let naht = paritaet_bericht(&ganz, &einsetzen(&ganz, r, &kachel), &[r]);
            eprintln!(
                "{name} {lage}: R {r:?}, Fenster {window:?}, out {out_full:?}; max16 {}, \
                 ungleich {}, max8 {}, {} von {} Werten > 1/255, max je Kachelkante {}",
                anteil.max16,
                anteil.ungleich,
                anteil.max8,
                anteil.ausreisser,
                anteil.werte,
                naht.naht_max
            );
            let grund = if identitaet && !anteil.bitgleich() {
                Some(format!(
                    "Identitaet nicht bitgleich (max16 {})",
                    anteil.max16
                ))
            } else {
                anteil
                    .verletzung(software)
                    .or_else(|| naht.verletzung(software))
            };
            if let Some(g) = grund {
                fehler.push(format!("{name} {lage}: {g}"));
            }
            verglichen += 1;
        }
    }
    assert_eq!(verglichen, VERGLEICHE, "Anzahl Vergleiche");
    assert!(fehler.is_empty(), "Paritaet verletzt: {fehler:#?}");
}

fn ziel(gpu: &Gpu, size: [u32; 2]) -> wgpu::TextureView {
    gpu.device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("zoom-tile-test-ziel"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// Gecachter Weg (`Developer::render`).
fn render(gpu: &Gpu, dev: &Developer, src: &SourceTexture, p: &DevelopParams) {
    let size = output_size(src.width, src.height, p);
    dev.render(gpu, src, p, &ziel(gpu, size), size)
        .expect("Rendern");
    warte(gpu);
}

/// Spiegelbild (andere Pixel, gleiche Groesse): zweite Quelle.
fn gespiegelt(img: &Rgb16Image) -> Rgb16Image {
    let mut data = Vec::with_capacity(img.data.len());
    for y in 0..img.height as usize {
        let s = y * img.width as usize * 3;
        let zeile = &img.data[s..s + img.width as usize * 3];
        for px in zeile.as_chunks::<3>().0.iter().rev() {
            data.extend_from_slice(px);
        }
    }
    Rgb16Image {
        width: img.width,
        height: img.height,
        data,
    }
}

#[test]
fn evict_source_laesst_andere_quellen() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let bild_a = read_source(&golden_root().join("Nikon_D7100"));
    let bild_b = gespiegelt(&bild_a);
    let a = SourceTexture::upload(gpu, &bild_a).expect("Upload a");
    let b = SourceTexture::upload(gpu, &bild_b).expect("Upload b");
    assert_ne!(a.id, b.id);
    let pa = frame_sets::detail(basis(), estimate_noise(&bild_a, 2));
    let pb = frame_sets::detail(basis(), estimate_noise(&bild_b, 2));
    let zaehler = |dev: &Developer| (dev.__denoise_passes(), dev.__detail_passes());

    // Beide Quellen fuellen die zwei Plaetze je Cache.
    render(gpu, &dev, &a, &pa);
    render(gpu, &dev, &b, &pb);
    assert_eq!(zaehler(&dev), (2, 2), "zwei Fehlschlaege je Cache");
    render(gpu, &dev, &a, &pa);
    render(gpu, &dev, &b, &pb);
    assert_eq!(zaehler(&dev), (2, 2), "ohne evict: beide Treffer");

    // Unbekannte Quelle: nichts passiert.
    dev.evict_source(u64::MAX);
    assert_eq!(dev.__denoise_cache_entries(), 2);
    assert_eq!(dev.__detail_cache_entries(), 2);

    dev.evict_source(a.id);
    assert_eq!(dev.__denoise_cache_entries(), 1, "Entrauschen: nur a weg");
    assert_eq!(dev.__detail_cache_entries(), 1, "Detail: nur a weg");
    render(gpu, &dev, &b, &pb);
    assert_eq!(zaehler(&dev), (2, 2), "b bleibt Treffer");
    render(gpu, &dev, &a, &pa);
    assert_eq!(zaehler(&dev), (3, 3), "a nach evict: Fehlschlag in beiden");
    render(gpu, &dev, &b, &pb);
    assert_eq!(zaehler(&dev), (3, 3), "b weiter Treffer");

    // Detail ohne Entrauschen (Detail-Eingang = Quelle statt `denoised`).
    let mut nur_detail = basis();
    nur_detail.adjustments.sharpness = 0.5;
    nur_detail.adjustments.local_contrast = 0.4;
    render(gpu, &dev, &a, &nur_detail);
    render(gpu, &dev, &b, &nur_detail);
    let detail = dev.__detail_passes();
    dev.evict_source(a.id);
    render(gpu, &dev, &b, &nur_detail);
    assert_eq!(dev.__detail_passes(), detail, "b (Quelle) bleibt Treffer");
    render(gpu, &dev, &a, &nur_detail);
    assert_eq!(dev.__detail_passes(), detail + 1, "a (Quelle) Fehlschlag");
}
