//! Histogramm per Compute-Shader gegen `lumen_core::histogram` (Orakel).
//!
//! Quelle ist die angezeigte Ausgabetextur (RGBA8 nach der ganzen
//! Pipeline). Gleiche Pixel wie `render_to_rgba8` -> gleiche Zaehler.

#[path = "common/golden.rs"]
mod golden;

use golden::{golden_root, gpu_fuer_test, load_sets, read_source};
use lumen_core::adjustments::Adjustments;
use lumen_core::histogram::{HISTOGRAM_BIN_COUNT, compute_histogram};
use lumen_gpu::{
    DevelopParams, Developer, GPU_HISTOGRAM_BINS, GPU_HISTOGRAM_BYTES, Gpu, GpuError, GpuHistogram,
    HistogramPass, SourceTexture,
};
use lumen_raw::Rgb16Image;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Ausgabetextur, die gerendert und vom Histogramm gelesen werden kann.
fn ausgabe(gpu: &Gpu, w: u32, h: u32, usage: wgpu::TextureUsages) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("histogramm-test-ausgabe"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage,
        view_formats: &[],
    })
}

fn nutzbar() -> wgpu::TextureUsages {
    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
}

/// Rendert `img` mit `a` in eine Ausgabetextur und liest das GPU-Histogramm.
/// Liefert zusaetzlich die RGBA8-Pixel derselben Entwicklung.
fn histogramm_von(
    gpu: &Gpu,
    dev: &Developer,
    pass: &HistogramPass,
    img: &Rgb16Image,
    a: &Adjustments,
) -> (GpuHistogram, Vec<u8>) {
    let src = SourceTexture::upload(gpu, img).expect("Upload");
    let p = DevelopParams::from_adjustments(a);
    let tex = ausgabe(gpu, img.width, img.height, nutzbar());
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    dev.render(gpu, &src, &p, &view, [img.width, img.height])
        .expect("Rendern");
    pass.request(gpu, &tex).expect("Anfrage");
    assert!(pass.is_pending(), "Anfrage muss offen sein");
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let hist = pass.try_take().expect("Histogramm nach poll(Wait) fertig");
    assert!(!pass.is_pending());
    let rgba = dev.render_to_rgba8(gpu, &src, &p).expect("Readback");
    (hist, rgba)
}

/// Luminanz-Bins auf der CPU: Gewichte wie `auto_adjust`, Rundung wie
/// `js::round` (halb nach oben). Nur fuer den Toleranzvergleich.
fn luma_cpu(rgba: &[u8]) -> [u32; 256] {
    let mut bins = [0u32; 256];
    for &[r, g, b, _] in rgba.as_chunks::<4>().0 {
        let l = 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
        let i = (lumen_core::js::round(l) as usize).min(255);
        bins[i] += 1;
    }
    bins
}

fn pruefe_wie_core(fixture: &str, set_id: &str) {
    let root = golden_root();
    let sets = load_sets(&root);
    let set = sets
        .iter()
        .find(|s| s.id == set_id)
        .unwrap_or_else(|| panic!("{set_id} fehlt in sets.json"));
    let img = read_source(&root.join(fixture));
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    let pass = HistogramPass::new(gpu);
    let (hist, rgba) = histogramm_von(gpu, &dev, &pass, &img, &set.adjustments);

    let ist = hist.to_bins(HISTOGRAM_BIN_COUNT);
    let soll = compute_histogram(&rgba, HISTOGRAM_BIN_COUNT).expect("Orakel");
    assert_eq!(ist.r, soll.r, "{fixture}/{set_id}: R");
    assert_eq!(ist.g, soll.g, "{fixture}/{set_id}: G");
    assert_eq!(ist.b, soll.b, "{fixture}/{set_id}: B");
    assert_eq!(ist.max, soll.max, "{fixture}/{set_id}: max");
    assert_eq!(ist.r.len() + ist.g.len() + ist.b.len(), 192);

    // Luminanz hat kein Core-Orakel; f32 auf der GPU gegen f64 hier kann
    // bei fast genau x,5 um einen Bin abweichen.
    let cpu = luma_cpu(&rgba);
    let l1: u32 = hist
        .luma
        .iter()
        .zip(&cpu)
        .map(|(a, b)| a.abs_diff(*b))
        .sum();
    let pixel = img.width * img.height;
    eprintln!("{fixture}/{set_id}: Luma-L1 {l1} bei {pixel} Pixeln");
    assert!(
        l1 * 1000 <= pixel,
        "{fixture}/{set_id}: Luma weicht zu stark ab (L1 {l1})"
    );
}

#[test]
fn histogramm_wie_core() {
    pruefe_wie_core("Nikon_D7100", "combo-pv2");
    pruefe_wie_core("Nikon_1_S2_portrait", "neutral-pv1");
}

/// 300x170: nicht durch 16 teilbar, Randgruppen sind nur teilweise im Bild.
fn verlauf(w: u32, h: u32) -> Rgb16Image {
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            data.extend_from_slice(&[
                (x * 65535 / (w - 1)) as u16,
                (y * 65535 / (h - 1)) as u16,
                ((x + y) * 65535 / (w + h - 2)) as u16,
            ]);
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

#[test]
fn summe_gleich_pixelzahl() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    let pass = HistogramPass::new(gpu);
    let img = verlauf(300, 170);
    let (hist, _) = histogramm_von(gpu, &dev, &pass, &img, &Adjustments::new_image());
    let n = 300 * 170;
    for (name, kanal) in [
        ("r", &hist.r),
        ("g", &hist.g),
        ("b", &hist.b),
        ("luma", &hist.luma),
    ] {
        assert_eq!(kanal.iter().sum::<u32>(), n, "Summe {name}");
    }
    // Zweiter Lauf auf demselben Pass: der Puffer wird vorher geleert.
    let (wieder, _) = histogramm_von(gpu, &dev, &pass, &img, &Adjustments::new_image());
    assert_eq!(wieder, hist, "zweiter Lauf zaehlt nicht weiter");
}

#[test]
fn graubild_luma_gleich_rot() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    let pass = HistogramPass::new(gpu);
    let (w, h) = (256u32, 4u32);
    let data = (0..h)
        .flat_map(|_| {
            (0..w).flat_map(|x| {
                let v = (x * 257) as u16;
                [v, v, v]
            })
        })
        .collect();
    let img = Rgb16Image {
        width: w,
        height: h,
        data,
    };
    let (hist, rgba) = histogramm_von(gpu, &dev, &pass, &img, &Adjustments::new_image());
    assert!(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] == p[1] && p[1] == p[2]),
        "neutrale Entwicklung einer Graurampe muss grau bleiben"
    );
    assert_eq!(hist.luma, hist.r, "Luma == R");
    assert_eq!(hist.g, hist.r);
    assert_eq!(hist.b, hist.r);
}

#[test]
fn puffer_ist_4_kib() {
    assert_eq!(GPU_HISTOGRAM_BINS, 256);
    assert_eq!(GPU_HISTOGRAM_BYTES, 4096);
    let gpu = gpu_fuer_test();
    let pass = HistogramPass::new(gpu);
    assert_eq!(pass.readback_bytes(), 4096);
}

#[test]
fn zweite_anfrage_waehrend_offen() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    let pass = HistogramPass::new(gpu);
    let img = verlauf(64, 48);
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let tex = ausgabe(gpu, 64, 48, nutzbar());
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let p = DevelopParams::from_adjustments(&Adjustments::new_image());

    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    dev.render(gpu, &src, &p, &view, [64, 48]).expect("Rendern");
    pass.request(gpu, &tex).expect("erste Anfrage");
    pass.request(gpu, &tex)
        .expect("zweite Anfrage wird ignoriert");
    assert!(pass.is_pending());
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let fehler = pollster::block_on(scope.pop());
    assert!(fehler.is_none(), "wgpu-Validierungsfehler: {fehler:?}");

    let hist = pass.try_take().expect("ein Ergebnis");
    assert_eq!(hist.r.iter().sum::<u32>(), 64 * 48, "nur einmal gezaehlt");
    assert!(pass.try_take().is_none(), "kein zweites Ergebnis");
    assert!(!pass.is_pending());
}

#[test]
fn falsche_textur_gibt_fehler() {
    let gpu = gpu_fuer_test();
    let pass = HistogramPass::new(gpu);
    // Ohne TEXTURE_BINDING.
    let ohne = ausgabe(gpu, 8, 8, wgpu::TextureUsages::RENDER_ATTACHMENT);
    assert!(matches!(
        pass.request(gpu, &ohne),
        Err(GpuError::BadTexture(_))
    ));
    // Falsches Format.
    let rgba16 = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("histogramm-test-rgba16"),
        size: wgpu::Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    match pass.request(gpu, &rgba16) {
        Err(GpuError::BadTexture(text)) => assert!(text.contains("Rgba8Unorm"), "{text}"),
        other => panic!("BadTexture erwartet, war {other:?}"),
    }
    assert!(!pass.is_pending());
}

#[test]
fn bins_zusammenfassen() {
    let mut h = GpuHistogram {
        r: [0; 256],
        g: [0; 256],
        b: [0; 256],
        luma: [0; 256],
    };
    h.r[0] = 1;
    h.r[3] = 2;
    h.r[4] = 5;
    h.g[255] = 7;
    h.luma[10] = 1000;
    let bins = h.to_bins(64);
    assert_eq!(bins.r[0], 3);
    assert_eq!(bins.r[1], 5);
    assert_eq!(bins.g[63], 7);
    assert_eq!(bins.max, 7, "max nur ueber R, G, B");
    let leer = GpuHistogram {
        r: [0; 256],
        g: [0; 256],
        b: [0; 256],
        luma: [0; 256],
    };
    assert_eq!(leer.to_bins(256).max, 1, "max mindestens 1");
}

#[test]
#[should_panic(expected = "muss 256 teilen")]
fn bins_nicht_teilbar_panikt() {
    let h = GpuHistogram {
        r: [0; 256],
        g: [0; 256],
        b: [0; 256],
        luma: [0; 256],
    };
    let _ = h.to_bins(3);
}

#[test]
fn histogramm_shader_validiert() {
    let src = include_str!("../src/shaders/histogram.wgsl");
    let module = naga::front::wgsl::parse_str(src)
        .unwrap_or_else(|e| panic!("WGSL nicht lesbar:\n{}", e.emit_to_string(src)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("WGSL ungueltig:\n{}", e.emit_to_string(src)));
    let ep = module
        .entry_points
        .iter()
        .find(|e| e.name == "cs_main")
        .expect("cs_main fehlt");
    assert_eq!(ep.workgroup_size, [16, 16, 1]);
    // 4 KB Workgroup-Speicher (1024 atomare u32).
    let lokal = module
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("lokal"))
        .expect("lokal fehlt")
        .1;
    assert_eq!(lokal.space, naga::AddressSpace::WorkGroup);
    assert_eq!(module.types[lokal.ty].inner.size(module.to_ctx()), 4096);
}
