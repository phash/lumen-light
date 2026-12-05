//! Detail-Cache (N5 Task 3, Spec „Detail-Cache“, Manuel 3, Ruling 14).
//!
//! - Bindung 9 im Layout; der Pass `detail-cache` schreibt `avg4` und
//!   `gauss5x5(Y)` der Quelle an jeder Texelmitte (CPU-Referenz).
//! - Cache-Pfad (Modus 0) gleich dem direkten Pfad mit eigener bilinearer
//!   Interpolation (Modus 2) bis 1/255, im Inneren und am Rand, auch unter
//!   Crop, Rotation, Verzeichnung und TCA. Modus 1 (direkt mit Hardware-
//!   Bilinear wie GLSL) wird nur berichtet.
//! - Der Pass laeuft nur bei neuer Quelle (Quell-ID) oder Groesse; Regler
//!   und Bypass loesen ihn nicht aus.

#[path = "common/golden.rs"]
mod golden;

use golden::{golden_root, gpu_fuer_test, load_sets, read_source};
use lumen_core::lens::LensCorrection;
use lumen_core::transform::CropRect;
use lumen_gpu::{
    __quelltexel, DevelopParams, Developer, Geometry, Gpu, SourceTexture, output_size,
};
use lumen_raw::{Rgb16Image, box_downscale};

const FIXTURE: &str = "Nikon_D7100";
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn set_params(id: &str) -> DevelopParams {
    load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt in sets.json"))
        .params()
}

fn golden_bild() -> Rgb16Image {
    read_source(&golden_root().join(FIXTURE))
}

fn hochladen(gpu: &Gpu, img: &Rgb16Image) -> SourceTexture {
    SourceTexture::upload(gpu, img).expect("Upload")
}

fn entwickler(gpu: &Gpu) -> Developer {
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    dev
}

/// Ziel im Ausgabeformat, Groesse `size`.
fn ziel(gpu: &Gpu, size: [u32; 2]) -> wgpu::TextureView {
    gpu.device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("detail-cache-test-ziel"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn render(gpu: &Gpu, dev: &Developer, src: &SourceTexture, p: &DevelopParams) {
    let size = output_size(src.width, src.height, p);
    dev.render(gpu, src, p, &ziel(gpu, size), size)
        .expect("Rendern");
}

fn warte(gpu: &Gpu) {
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

/// Quelltexel (Half als f32) an geklemmten Indizes.
fn texel(img: &Rgb16Image, x: i64, y: i64) -> [f64; 3] {
    let xi = x.clamp(0, i64::from(img.width) - 1) as usize;
    let yi = y.clamp(0, i64::from(img.height) - 1) as usize;
    let i = (yi * img.width as usize + xi) * 3;
    std::array::from_fn(|c| f64::from(__quelltexel(img.data[i + c])))
}

fn luminanz(c: [f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// CPU-Referenz des Caches: `rgb = avg4`, `a = gauss5x5(Y)` mit Gewichten
/// `exp(-r²/4.5)`, normiert (wie `shaders.ts:408-418`).
fn cpu_cache(img: &Rgb16Image) -> Vec<[f64; 4]> {
    let mut wsum = 0.0;
    for oy in -2i64..=2 {
        for ox in -2i64..=2 {
            wsum += (-((ox * ox + oy * oy) as f64) / 4.5).exp();
        }
    }
    let mut out = Vec::with_capacity((img.width * img.height) as usize);
    for y in 0..i64::from(img.height) {
        for x in 0..i64::from(img.width) {
            let mut avg = [0.0; 3];
            for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
                let t = texel(img, x + dx, y + dy);
                for c in 0..3 {
                    avg[c] += t[c] * 0.25;
                }
            }
            let mut g = 0.0;
            for oy in -2i64..=2 {
                for ox in -2i64..=2 {
                    let w = (-((ox * ox + oy * oy) as f64) / 4.5).exp();
                    g += luminanz(texel(img, x + ox, y + oy)) * w;
                }
            }
            out.push([avg[0], avg[1], avg[2], g / wsum]);
        }
    }
    out
}

#[test]
fn cache_wie_cpu() {
    let gpu = gpu_fuer_test();
    let img = golden_bild();
    let src = hochladen(gpu, &img);
    let dev = entwickler(gpu);
    render(gpu, &dev, &src, &set_params("sharpness-max"));
    let gpu_werte = dev
        .__read_detail_cache(gpu, [img.width, img.height])
        .expect("Detail-Cache in Quellgroesse");
    let cpu = cpu_cache(&img);
    assert_eq!(gpu_werte.len(), cpu.len());
    let mut max = 0.0f64;
    for (i, (g, c)) in gpu_werte.iter().zip(&cpu).enumerate() {
        for k in 0..4 {
            let d = (f64::from(g[k]) - c[k]).abs();
            assert!(
                d <= 1e-5,
                "Texel {i} ({}, {}), Kanal {k}: GPU {} CPU {}",
                i as u32 % img.width,
                i as u32 / img.width,
                g[k],
                c[k]
            );
            max = max.max(d);
        }
    }
    eprintln!("cache_wie_cpu: max |d| {max:.3e}");
}

/// Groesste Abweichung je Kanal in 1/255 und ihr Pixelindex.
fn max_abweichung(a: &[u8], b: &[u8]) -> (u8, usize) {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .enumerate()
        .map(|(i, (x, y))| (x.abs_diff(*y), i / 4))
        .max_by_key(|&(d, _)| d)
        .unwrap_or((0, 0))
}

/// 99. Perzentil der Abweichung je Kanal in 1/255.
fn p99(a: &[u8], b: &[u8]) -> u8 {
    let mut d: Vec<u8> = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).collect();
    d.sort_unstable();
    d.get(d.len() * 99 / 100).copied().unwrap_or(0)
}

/// Developer fuer Modus 0 (Cache, Produktion), 1 (direkt, Hardware) und 2
/// (direkt, eigene bilineare Interpolation).
fn drei_modi(gpu: &Gpu) -> [Developer; 3] {
    [
        entwickler(gpu),
        Developer::__with_overrides(gpu, &[("DETAIL_DIRECT", 1.0)]),
        Developer::__with_overrides(gpu, &[("DETAIL_DIRECT", 2.0)]),
    ]
}

fn mit_geometrie(p: &DevelopParams, g: &Geometry) -> DevelopParams {
    p.clone().with_geometry(g.clone())
}

#[test]
fn cache_gleich_direkt_innen() {
    let gpu = gpu_fuer_test();
    let img = golden_bild();
    let src = hochladen(gpu, &img);
    let [m0, m1, m2] = drei_modi(gpu);
    let geometrien = [
        ("ohne", Geometry::default()),
        ("crop-rotate", set_params("crop-rotate").geometry),
        (
            "lens-distortion-vignette",
            set_params("lens-distortion-vignette").geometry,
        ),
    ];
    for set in ["sharpness-max", "local-contrast-max"] {
        for (gname, g) in &geometrien {
            let p = mit_geometrie(&set_params(set), g);
            let a = m0.render_to_rgba8(gpu, &src, &p).expect("Modus 0");
            let b = m1.render_to_rgba8(gpu, &src, &p).expect("Modus 1");
            let c = m2.render_to_rgba8(gpu, &src, &p).expect("Modus 2");
            let (d02, i02) = max_abweichung(&a, &c);
            let (d01, _) = max_abweichung(&a, &b);
            eprintln!(
                "innen {set} {gname}: Modus 0/2 max {d02} (Pixel {i02}); Modus 0/1 max {d01} p99 {}",
                p99(&a, &b)
            );
            assert!(
                d02 <= 1,
                "{set} {gname}: Cache gegen direkt {d02}/255 an Pixel {i02}"
            );
        }
    }
}

/// Synthetische Quelle mit harten Kanten an allen vier Raendern und Ecken:
/// Schachbrett 4 px (dunkel/hell) innen, Rand 1 px oben rot, unten blau,
/// links gruen, rechts weiss, Ecken schwarz.
fn randbild(w: u32, h: u32) -> Rgb16Image {
    let v = |x: f64| (x * 65535.0).round() as u16;
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let links = x == 0;
            let rechts = x + 1 == w;
            let oben = y == 0;
            let unten = y + 1 == h;
            let rgb = match (links || rechts, oben || unten) {
                (true, true) => [0.0, 0.0, 0.0],
                _ if oben => [0.95, 0.05, 0.05],
                _ if unten => [0.05, 0.05, 0.95],
                _ if links => [0.05, 0.95, 0.05],
                _ if rechts => [1.0, 1.0, 1.0],
                _ if (x / 4 + y / 4) % 2 == 0 => [0.12, 0.1, 0.08],
                _ => [0.7, 0.75, 0.8],
            };
            data.extend(rgb.map(v));
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

#[test]
fn cache_gleich_direkt_rand() {
    let gpu = gpu_fuer_test();
    let [m0, m1, m2] = drei_modi(gpu);
    let crop = Geometry {
        crop: CropRect {
            x0: 0.0037,
            y0: 0.0051,
            x1: 0.9931,
            y1: 0.9967,
        },
        ..Geometry::default()
    };
    let rotation = Geometry {
        straighten_angle: 45f64.to_radians(),
        ..Geometry::default()
    };
    let verzeichnung = Geometry {
        lens: LensCorrection {
            distortion: -0.7,
            ..LensCorrection::default()
        },
        ..Geometry::default()
    };
    let tca = Geometry {
        lens: LensCorrection {
            tca_r: 0.6,
            tca_b: -0.6,
            ..LensCorrection::default()
        },
        ..Geometry::default()
    };
    let geometrien = [
        ("ohne", Geometry::default()),
        ("crop-subtexel", crop),
        ("rotation-45", rotation),
        ("verzeichnung-0.7", verzeichnung),
        ("tca", tca),
    ];
    let regler: [(f64, f64); 4] = [(1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (1.0, 1.0)];
    let mut faelle = 0;
    let mut gesamt_max = 0u8;
    for (w, h) in [(64u32, 48u32), (1, 37), (37, 1)] {
        let img = randbild(w, h);
        let src = hochladen(gpu, &img);
        for (gname, g) in &geometrien {
            for (s, lc) in regler {
                let mut a = lumen_core::adjustments::Adjustments::new_image();
                a.sharpness = s;
                a.local_contrast = lc;
                let p = DevelopParams::from_adjustments(&a).with_geometry(g.clone());
                let o0 = m0.render_to_rgba8(gpu, &src, &p).expect("Modus 0");
                let o1 = m1.render_to_rgba8(gpu, &src, &p).expect("Modus 1");
                let o2 = m2.render_to_rgba8(gpu, &src, &p).expect("Modus 2");
                let (d02, i02) = max_abweichung(&o0, &o2);
                let (d12, _) = max_abweichung(&o1, &o2);
                if d02 > 1 {
                    // Ruling 14: Ursache belegen (Modus 1 gegen 2 an denselben Pixeln).
                    let px = |o: &[u8]| o[i02 * 4..i02 * 4 + 4].to_vec();
                    panic!(
                        "{w}x{h} {gname} s {s} lc {lc}: Modus 0/2 {d02}/255 an Pixel {i02} \
                         (0 {:?}, 1 {:?}, 2 {:?}); Modus 1/2 max {d12}",
                        px(&o0),
                        px(&o1),
                        px(&o2)
                    );
                }
                gesamt_max = gesamt_max.max(d02);
                faelle += 1;
            }
        }
    }
    eprintln!("cache_gleich_direkt_rand: {faelle} Faelle, Modus 0/2 max {gesamt_max}");
    assert_eq!(faelle, 3 * 5 * 4);
}

#[test]
fn sampler_ohne_mip_und_aniso() {
    let gpu = gpu_fuer_test();
    let src = hochladen(gpu, &golden_bild());
    assert_eq!(src.texture.mip_level_count(), 1, "Quelle ohne Mipmaps");
    let dev = entwickler(gpu);
    let (aniso, mip) = dev.__sampler_desc();
    assert_eq!(aniso, 1, "Develop-Sampler ohne Anisotropie");
    assert_eq!(mip, wgpu::MipmapFilterMode::Nearest, "kein Mip-Filter");
}

#[test]
fn reglerzug_trifft_detail_cache() {
    let gpu = gpu_fuer_test();
    let src = hochladen(gpu, &golden_bild());
    let dev = entwickler(gpu);
    let basis = set_params("sharpness-max");
    for i in 0..10 {
        let mut p = basis.clone();
        p.adjustments.exposure = -0.5 + 0.1 * f64::from(i);
        render(gpu, &dev, &src, &p);
    }
    warte(gpu);
    assert_eq!(dev.__detail_passes(), 1, "Reglerzug baut den Cache neu");
    // Auch Schaerfe und lokaler Kontrast selbst loesen keinen Pass aus.
    let mut p = basis.clone();
    p.adjustments.sharpness = 0.2;
    p.adjustments.local_contrast = -0.6;
    render(gpu, &dev, &src, &p);
    assert_eq!(dev.__detail_passes(), 1);
}

#[test]
fn voll_und_drag_getrennt() {
    let gpu = gpu_fuer_test();
    let img = golden_bild();
    let voll = hochladen(gpu, &img);
    let drag = hochladen(gpu, &box_downscale(&img, img.width.max(img.height) / 2));
    assert_ne!(voll.id, drag.id, "Quell-IDs eindeutig");
    let dev = entwickler(gpu);
    let p = set_params("local-contrast-max");
    render(gpu, &dev, &voll, &p);
    render(gpu, &dev, &drag, &p);
    assert_eq!(dev.__detail_cache_entries(), 2);
    assert_eq!(dev.__detail_passes(), 2, "je Quelle ein Pass");
    render(gpu, &dev, &voll, &p);
    render(gpu, &dev, &drag, &p);
    warte(gpu);
    assert_eq!(dev.__detail_passes(), 2, "beide treffen");
    // Neue Quelle gleicher Groesse: eigener Eintrag (Quell-ID im Schluessel).
    let neu = hochladen(gpu, &img);
    render(gpu, &dev, &neu, &p);
    assert_eq!(dev.__detail_passes(), 3, "neue Quelle gleicher Groesse");
}

#[test]
fn bypass_ohne_detail_pass() {
    let gpu = gpu_fuer_test();
    let src = hochladen(gpu, &golden_bild());
    let dev = entwickler(gpu);
    let p = set_params("sharpness-max");
    render(gpu, &dev, &src, &p.clone().with_bypass(true));
    assert_eq!(
        dev.__detail_passes(),
        0,
        "Bypass rendert keinen Detail-Cache"
    );
    assert_eq!(dev.__detail_cache_entries(), 0);
    render(gpu, &dev, &src, &set_params("neutral-pv2"));
    assert_eq!(dev.__detail_passes(), 0, "ohne Schaerfe kein Pass");
    render(gpu, &dev, &src, &p);
    assert_eq!(dev.__detail_passes(), 1);
}

#[test]
fn bindung_9_im_layout() {
    let gpu = gpu_fuer_test();
    let src = hochladen(gpu, &golden_bild());
    let dev = entwickler(gpu);
    assert_eq!(
        dev.__layout_bindings(),
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        "Eintraege des Bind-Group-Layouts"
    );
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    dev.render_to_rgba8(gpu, &src, &set_params("neutral-pv2"))
        .expect("ohne Detail");
    dev.render_to_rgba8(gpu, &src, &set_params("sharpness-max"))
        .expect("mit Detail");
    let fehler = pollster::block_on(scope.pop());
    assert!(fehler.is_none(), "wgpu-Validierungsfehler: {fehler:?}");
}
