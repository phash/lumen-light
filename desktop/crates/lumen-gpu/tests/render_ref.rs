//! N8 Task 5: Quell-Fenster und Bezugsgroesse fuer Kachel-Render
//! (`Developer::render_uncached_ref`, `RenderRef`, `Geo::src_win`).
//!
//! - `fenster_identitaet_bytegleich`: `render_uncached` == `render_uncached_ref`
//!   mit explizitem `RenderRef::whole`, Byte fuer Byte (auch mit Entrauschen,
//!   Detail, Masken, Geometrie).
//! - `kachel_wie_ganzes`: ganze Quelle, Kacheln der Ausgabe (Zuschnitt,
//!   Begradigen, Linse, TCA, Masken) == Ausschnitt des ganzen Renders,
//!   hoechstens 1/255.
//! - `fenster_mit_rand_wie_ganzes`: hochgeladenes Fenster = Kachel + 64 Texel
//!   Rand, Entrauschen/Schaerfen/lokaler Kontrast/Masken, Rauschmodell und
//!   Stufen aus der ganzen Quelle == Ausschnitt des ganzen Renders,
//!   hoechstens 2/255.
//! - `bezug_falsch_abgelehnt`: Fenster ungleich Textur bzw. Kachel ausserhalb
//!   = `BadRenderRef`.
//!
//! Quelle: Golden-Quelle `Nikon_D7100` (512 x 341, im Repo).

#[path = "common/golden.rs"]
mod golden;

use golden::{GoldenSet, golden_root, gpu_fuer_test, load_sets, read_source};
use lumen_gpu::{
    DevelopParams, Developer, Gpu, GpuError, RenderRef, SourceTexture, estimate_noise, output_size,
};
use lumen_raw::Rgb16Image;

const FIXTURE: &str = "Nikon_D7100";
/// Kachelrand im Export (Global Constraints N8).
const RAND: u32 = 64;

fn quelle() -> Rgb16Image {
    read_source(&golden_root().join(FIXTURE))
}

fn set(id: &str) -> GoldenSet {
    load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt"))
}

/// Set `id` mit Entrauschen (Modell der ganzen Quelle) und Detail-Stufen.
fn mit_entrauschen(id: &str, img: &Rgb16Image) -> DevelopParams {
    let mut p = set(id).params();
    let a = &mut p.adjustments;
    a.noise_reduction = 0.6;
    a.noise_reduction_color = 0.6;
    a.noise_reduction_detail = 0.3;
    a.sharpness = 0.5;
    a.local_contrast = 0.4;
    p.with_noise(Some(estimate_noise(img, 2)))
}

/// RGBA8-Textur lesen (Testhilfe).
fn lies(gpu: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = w * 4;
    let padded = row.div_ceil(256) * 256;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test-lies"),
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
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().expect("map").expect("map ok");
    let m = buf.slice(..).get_mapped_range().expect("mapped");
    let mut out = Vec::with_capacity((row * h) as usize);
    for y in 0..h as usize {
        let s = y * padded as usize;
        out.extend_from_slice(&m[s..s + row as usize]);
    }
    out
}

fn einreichen(gpu: &Gpu) -> impl FnMut(wgpu::CommandBuffer, f64) -> Option<f64> + '_ {
    move |cmd, _| {
        gpu.queue.submit([cmd]);
        None
    }
}

fn ganz(gpu: &Gpu, dev: &Developer, src: &SourceTexture, p: &DevelopParams) -> Vec<u8> {
    let ziel = output_size(src.width, src.height, p);
    let tex = dev
        .render_uncached(gpu, src, p, ziel, &mut einreichen(gpu))
        .expect("render_uncached");
    lies(gpu, &tex)
}

fn kachel(
    gpu: &Gpu,
    dev: &Developer,
    src: &SourceTexture,
    p: &DevelopParams,
    r: RenderRef,
) -> Vec<u8> {
    let tex = dev
        .render_uncached_ref(gpu, src, p, r, &mut einreichen(gpu))
        .expect("render_uncached_ref");
    assert_eq!([tex.width(), tex.height()], [r.out_tile[2], r.out_tile[3]]);
    lies(gpu, &tex)
}

/// Ausschnitt `t` (x, y, w, h) aus einem RGBA8-Bild der Breite `w`.
fn ausschnitt(rgba: &[u8], w: u32, t: [u32; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity((t[2] * t[3] * 4) as usize);
    for y in t[1]..t[1] + t[3] {
        let s = ((y * w + t[0]) * 4) as usize;
        out.extend_from_slice(&rgba[s..s + (t[2] * 4) as usize]);
    }
    out
}

/// Ausschnitt `f` (x, y, w, h) einer `Rgb16Image`.
fn fenster(img: &Rgb16Image, f: [u32; 4]) -> Rgb16Image {
    let mut data = Vec::with_capacity((f[2] * f[3] * 3) as usize);
    for y in f[1]..f[1] + f[3] {
        let s = ((y * img.width + f[0]) * 3) as usize;
        data.extend_from_slice(&img.data[s..s + (f[2] * 3) as usize]);
    }
    Rgb16Image {
        width: f[2],
        height: f[3],
        data,
    }
}

fn max_abw(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

/// Zerlegt `out` in Kacheln mit ungleichen Kanten (Raster 3 x 2).
fn kacheln(out: [u32; 2]) -> Vec<[u32; 4]> {
    let xs = [0, out[0] * 3 / 10, out[0] * 7 / 10, out[0]];
    let ys = [0, out[1] * 4 / 9, out[1]];
    let mut v = Vec::new();
    for j in 0..2 {
        for i in 0..3 {
            v.push([xs[i], ys[j], xs[i + 1] - xs[i], ys[j + 1] - ys[j]]);
        }
    }
    v
}

#[test]
fn fenster_identitaet_bytegleich() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let dev = Developer::new_lazy(gpu, wgpu::TextureFormat::Rgba8Unorm);
    let mut faelle: Vec<(String, DevelopParams)> = [
        "combo-pv2",
        "geo-combo-pv1",
        "masks-max",
        "lens-tca",
        "sharpness-max",
        "local-contrast-max",
    ]
    .into_iter()
    .map(|id| (id.to_owned(), set(id).params()))
    .collect();
    faelle.push((
        "geo-combo-pv1+entrauschen".into(),
        mit_entrauschen("geo-combo-pv1", &img),
    ));
    for (id, p) in &faelle {
        let a = ganz(gpu, &dev, &src, p);
        let ziel = output_size(src.width, src.height, p);
        let r = RenderRef::whole(src.width, src.height, ziel);
        let b = kachel(gpu, &dev, &src, p, r);
        assert!(
            a == b,
            "{id}: render_uncached != render_uncached_ref(whole)"
        );
    }
}

#[test]
fn kachel_wie_ganzes() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let dev = Developer::new_lazy(gpu, wgpu::TextureFormat::Rgba8Unorm);
    for id in [
        "crop-rotate",
        "geo-combo-pv1",
        "lens-tca",
        "lens-distortion-vignette",
        "masks-max",
    ] {
        let p = set(id).params();
        let voll = ganz(gpu, &dev, &src, &p);
        let out = output_size(src.width, src.height, &p);
        let mut max = 0u8;
        for t in kacheln(out) {
            let r = RenderRef {
                src_size: [src.width, src.height],
                window: [0, 0, src.width, src.height],
                out_size: out,
                out_tile: t,
            };
            let k = kachel(gpu, &dev, &src, &p, r);
            max = max.max(max_abw(&k, &ausschnitt(&voll, out[0], t)));
        }
        eprintln!("{id}: Kacheln gegen Ganzes max |d| = {max}/255");
        assert!(max <= 1, "{id}: max |d| {max} > 1");
    }
}

#[test]
fn fenster_mit_rand_wie_ganzes() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let dev = Developer::new_lazy(gpu, wgpu::TextureFormat::Rgba8Unorm);
    // Ohne Geometrie: Ausgabepixel = Quelltexel, das Fenster ist die Kachel
    // plus RAND (an den Bildkanten geklemmt).
    let mut p = mit_entrauschen("masks-max", &img);
    p.geometry = Default::default();
    let voll = ganz(gpu, &dev, &src, &p);
    let out = [src.width, src.height];
    assert_eq!(output_size(src.width, src.height, &p), out);
    let mut max = 0u8;
    for t in kacheln(out) {
        let x0 = t[0].saturating_sub(RAND);
        let y0 = t[1].saturating_sub(RAND);
        let x1 = (t[0] + t[2] + RAND).min(out[0]);
        let y1 = (t[1] + t[3] + RAND).min(out[1]);
        let f = [x0, y0, x1 - x0, y1 - y0];
        let fsrc = SourceTexture::upload(gpu, &fenster(&img, f)).expect("Upload Fenster");
        let r = RenderRef {
            src_size: out,
            window: f,
            out_size: out,
            out_tile: t,
        };
        let k = kachel(gpu, &dev, &fsrc, &p, r);
        let d = max_abw(&k, &ausschnitt(&voll, out[0], t));
        eprintln!("Kachel {t:?} Fenster {f:?}: max |d| = {d}/255");
        max = max.max(d);
    }
    assert!(max <= 2, "Fenster mit Rand: max |d| {max} > 2");
}

#[test]
fn bezug_falsch_abgelehnt() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let dev = Developer::new_lazy(gpu, wgpu::TextureFormat::Rgba8Unorm);
    let p = set("neutral-pv2").params();
    let out = [src.width, src.height];
    let mut r = RenderRef::whole(src.width, src.height, out);
    // Fenster kleiner als die hochgeladene Textur.
    r.window = [0, 0, src.width - 1, src.height];
    let e = dev.render_uncached_ref(gpu, &src, &p, r, &mut einreichen(gpu));
    assert!(matches!(e, Err(GpuError::BadRenderRef(_))), "{e:?}");
    // Kachel ragt aus der Ausgabe.
    let mut r = RenderRef::whole(src.width, src.height, out);
    r.out_tile = [10, 10, src.width, 20];
    let e = dev.render_uncached_ref(gpu, &src, &p, r, &mut einreichen(gpu));
    assert!(matches!(e, Err(GpuError::BadRenderRef(_))), "{e:?}");
    // Teil-Kachel mit Ausgabe ungleich output_size (N8 Task 6).
    let mut r = RenderRef::whole(src.width, src.height, [src.width - 2, src.height]);
    r.out_tile = [0, 0, 100, 100];
    let e = dev.render_uncached_ref(gpu, &src, &p, r, &mut einreichen(gpu));
    assert!(matches!(e, Err(GpuError::BadRenderRef(_))), "{e:?}");
}
