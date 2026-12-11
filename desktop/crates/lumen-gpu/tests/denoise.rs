//! Entrauschen-Vorpass (N5 Task 6, Spec „Entrauschen (neu)“, Rulings 2, 4,
//! 5, 16; Review Focus 1, 3, 5).
//!
//! - Rauschfreie Flaechen bleiben unveraendert (≤ 1/255), auch mit
//!   erzwungenem Rauschmodell (Schwellenpfad aktiv, `d_i` = 0).
//! - Luminanz 0 macht den Detail-Regler wirkungslos; Luma-/Chroma-Rest
//!   faellt monoton mit den Reglern, Detail haelt mehr Luma.
//! - Winzige Bilder (1x1, 1x40, 40x1, 7x5) ohne Fehler, Ausgabe endlich.
//! - Cache: neue Quelle gleicher Groesse rechnet neu, Belichtungs-/
//!   Schaerfen-Zug trifft, Entrauschen-Zug rechnet je Frame, Proxy und
//!   Ziehbild getrennt, `invalidate_caches` leert.
//! - Bypass zeigt die Quelle ohne Entrauschen; Develop-Bindung 1 und der
//!   Detail-Cache rechnen aus `denoised`; die Zeitmessung beginnt mit `denoise-h1`.

#[path = "common/golden.rs"]
mod golden;
#[path = "common/synth.rs"]
mod synth;

use golden::gpu_fuer_test;
use lumen_core::adjustments::Adjustments;
use lumen_gpu::{
    __quelltexel, DevelopParams, Developer, Gpu, GpuTimer, NOISE_CLASSES, NoiseModel,
    SourceTexture, estimate_noise, output_size,
};
use lumen_raw::{Rgb16Image, box_downscale};
use synth::{Img, bild, luma};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const N: usize = 256;
/// Hoechstens 1/255 Abweichung (Spec: rauschfreie Eingabe bleibt).
const EIN_LSB: f64 = 1.0 / 255.0;

fn entwickler(gpu: &Gpu) -> Developer {
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    dev
}

fn hochladen(gpu: &Gpu, img: &Rgb16Image) -> SourceTexture {
    SourceTexture::upload(gpu, img).expect("Upload")
}

fn ziel(gpu: &Gpu, size: [u32; 2]) -> wgpu::TextureView {
    gpu.device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("denoise-test-ziel"),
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

/// Regler mit Rauschmodell.
fn params(
    modell: NoiseModel,
    nr: f64,
    nrc: f64,
    detail: f64,
    f: impl FnOnce(&mut Adjustments),
) -> DevelopParams {
    let mut a = Adjustments::new_image();
    a.noise_reduction = nr;
    a.noise_reduction_color = nrc;
    a.noise_reduction_detail = detail;
    f(&mut a);
    DevelopParams::from_adjustments(&a).with_noise(Some(modell))
}

/// Erzwungenes Modell: sigma `s` in allen Klassen und Kanaelen.
fn modell_fest(s: f32, img: &Rgb16Image) -> NoiseModel {
    NoiseModel {
        sigma: [[s; NOISE_CLASSES]; 3],
        ref_long_edge: img.width.max(img.height),
    }
}

/// Quelle als f32, wie die Textur sie haelt (Half).
fn quelle_f32(img: &Rgb16Image) -> Vec<[f32; 3]> {
    img.data
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| p.map(__quelltexel))
        .collect()
}

/// Groesste Abweichung (RGB) zwischen `denoised` und der Quelle.
fn max_abweichung(img: &Rgb16Image, out: &[[f32; 4]]) -> f64 {
    let q = quelle_f32(img);
    assert_eq!(q.len(), out.len());
    q.iter()
        .zip(out)
        .flat_map(|(a, b)| (0..3).map(move |c| f64::from((a[c] - b[c]).abs())))
        .fold(0.0, f64::max)
}

fn nur_vorpass(gpu: &Gpu, dev: &Developer, img: &Rgb16Image, p: &DevelopParams) -> Vec<[f32; 4]> {
    let src = hochladen(gpu, img);
    dev.__denoise_only(gpu, &src, p)
        .expect("Entrauschen aktiv, Rueckgabe")
}

/// Flache, rauschfreie Flaechen (linear): Schwarz, Weiss, Grau 0,4,
/// gesaettigtes Rot.
fn flaechen(w: usize, h: usize) -> Vec<(&'static str, Img)> {
    [
        ("schwarz", [0.0f32; 3]),
        ("weiss", [1.0; 3]),
        ("grau-0.4", [0.4; 3]),
        ("rot-gesaettigt", [0.6, 0.05, 0.05]),
    ]
    .into_iter()
    .map(|(name, c)| (name, bild(w, h, None, move |_, _| c)))
    .collect()
}

/// Geglaettete Kante 0,2 -> 0,8 (linear, sigma 1 px) ohne Rauschen.
fn kante() -> Img {
    bild(N, N, None, |x, _| {
        let t = synth::edge_t(x) as f32;
        [0.2 + 0.6 * t; 3]
    })
}

#[test]
fn rauschfrei_unveraendert() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let mut bilder = flaechen(N, N);
    bilder.push(("kante", kante()));
    let mut gesamt = 0.0f64;
    for (name, img) in &bilder {
        let rgb = img.to_rgb16();
        let modell = estimate_noise(&rgb, 2);
        for nr in [0.5, 1.0] {
            for nrc in [0.5, 1.0] {
                for detail in [0.0, 1.0] {
                    let out =
                        nur_vorpass(gpu, &dev, &rgb, &params(modell, nr, nrc, detail, |_| {}));
                    let d = max_abweichung(&rgb, &out);
                    gesamt = gesamt.max(d);
                    assert!(
                        d <= EIN_LSB,
                        "{name} nr {nr} nrc {nrc} Detail {detail}: max {:.3}/255",
                        d * 255.0
                    );
                }
            }
        }
    }
    eprintln!("rauschfrei_unveraendert: max {:.3}/255", gesamt * 255.0);
}

#[test]
fn flaechen_mit_modell_unveraendert() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let mut gesamt = 0.0f64;
    for (name, img) in flaechen(N, N) {
        let rgb = img.to_rgb16();
        let p = params(modell_fest(0.02, &rgb), 1.0, 1.0, 0.5, |_| {});
        let d = max_abweichung(&rgb, &nur_vorpass(gpu, &dev, &rgb, &p));
        gesamt = gesamt.max(d);
        assert!(d <= EIN_LSB, "{name}: max {:.3}/255", d * 255.0);
    }
    eprintln!(
        "flaechen_mit_modell_unveraendert: max {:.3}/255",
        gesamt * 255.0
    );
}

/// Verrauschte Flaeche (linear `l`, Poisson+Gauss wie der Spike).
fn rauschflaeche(l: f32, seed: u64) -> Rgb16Image {
    bild(N, N, Some(seed), move |_, _| [l; 3]).to_rgb16()
}

#[test]
fn luminanz_null_detail_ohne_wirkung() {
    let gpu = gpu_fuer_test();
    let img = rauschflaeche(0.18, 11);
    let modell = estimate_noise(&img, 2);
    // Getrennte Entwickler: kein Cache-Treffer zwischen den beiden.
    let a = nur_vorpass(
        gpu,
        &entwickler(gpu),
        &img,
        &params(modell, 0.0, 0.5, 0.0, |_| {}),
    );
    let b = nur_vorpass(
        gpu,
        &entwickler(gpu),
        &img,
        &params(modell, 0.0, 0.5, 1.0, |_| {}),
    );
    let bits = |v: &[[f32; 4]]| -> Vec<u32> { v.iter().flatten().map(|x| x.to_bits()).collect() };
    assert_eq!(bits(&a), bits(&b), "Detail 0 und 1 bei Luminanz 0");
}

fn std_von(v: impl Iterator<Item = f64> + Clone) -> f64 {
    let n = v.clone().count() as f64;
    let m = v.clone().sum::<f64>() / n;
    (v.map(|x| (x - m).powi(2)).sum::<f64>() / n).sqrt()
}

/// Luma- und Chroma-Reststd (sRGB-Metrik wie der Spike) einer Flaeche.
fn reststd(px: &[[f32; 3]]) -> (f64, f64) {
    let l = std_von(px.iter().map(|p| luma(*p)));
    let cb = std_von(px.iter().map(|p| synth::chroma(*p).0));
    let cr = std_von(px.iter().map(|p| synth::chroma(*p).1));
    (l, (cb * cb + cr * cr).sqrt())
}

#[test]
fn monoton() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let img = rauschflaeche(0.18, 21);
    let modell = estimate_noise(&img, 2);
    let quelle = Img::from_rgb16(&img).px;
    let rest = |nr: f64, nrc: f64, detail: f64| -> (f64, f64) {
        if nr <= 0.001 && nrc <= 0.001 {
            return reststd(&quelle);
        }
        let out = nur_vorpass(gpu, &dev, &img, &params(modell, nr, nrc, detail, |_| {}));
        reststd(&Img::from_rgba(N, N, &out).px)
    };
    let stufen = [0.0, 0.25, 0.5, 0.75, 1.0];
    let luma: Vec<f64> = stufen.iter().map(|&nr| rest(nr, 0.0, 0.5).0).collect();
    let chroma: Vec<f64> = stufen.iter().map(|&nrc| rest(0.0, nrc, 0.5).1).collect();
    let detail: Vec<f64> = [0.0, 0.5, 1.0]
        .iter()
        .map(|&d| rest(0.6, 0.0, d).0)
        .collect();
    eprintln!("monoton: Luma {luma:.6?}, Chroma {chroma:.6?}, Detail {detail:.6?}");
    for w in luma.windows(2) {
        assert!(w[1] <= w[0] + 1e-6, "Luma-Rest steigt: {luma:?}");
    }
    for w in chroma.windows(2) {
        assert!(w[1] <= w[0] + 1e-6, "Chroma-Rest steigt: {chroma:?}");
    }
    for w in detail.windows(2) {
        assert!(
            w[1] >= w[0] - 1e-6,
            "Detail senkt den Luma-Rest: {detail:?}"
        );
    }
    assert!(luma[4] < 0.5 * luma[0], "Luminanz wirkt: {luma:?}");
    assert!(chroma[4] < 0.5 * chroma[0], "Farbe wirkt: {chroma:?}");
}

#[test]
fn winzige_bilder_entrauschen() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    for (w, h) in [(1usize, 1usize), (1, 40), (40, 1), (7, 5)] {
        // Mit Rauschen: kein Fehler, alles endlich, Render erfolgreich.
        let laut = bild(w, h, Some(31), |x, y| [0.1 + 0.02 * (x + y) as f32; 3]).to_rgb16();
        let p = params(modell_fest(0.02, &laut), 1.0, 1.0, 0.5, |a| {
            a.sharpness = 0.5
        });
        let out = nur_vorpass(gpu, &dev, &laut, &p);
        assert_eq!(out.len(), w * h);
        assert!(
            out.iter().flatten().all(|v| v.is_finite()),
            "{w}x{h}: nicht endlich"
        );
        let src = hochladen(gpu, &laut);
        let rgba = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
        assert_eq!(rgba.len(), w * h * 4, "{w}x{h}");
        // Flach ohne Rauschen mit erzwungenem Modell: unveraendert.
        for (name, img) in flaechen(w, h) {
            let rgb = img.to_rgb16();
            let p = params(modell_fest(0.02, &rgb), 1.0, 1.0, 0.5, |_| {});
            let d = max_abweichung(&rgb, &nur_vorpass(gpu, &dev, &rgb, &p));
            assert!(d <= EIN_LSB, "{w}x{h} {name}: max {:.3}/255", d * 255.0);
        }
    }
}

#[test]
fn neue_quelle_gleicher_groesse_rechnet_neu() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let a = rauschflaeche(0.18, 41);
    let b = rauschflaeche(0.45, 42);
    let modell = estimate_noise(&a, 2);
    let p = params(modell, 0.5, 0.5, 0.5, |a| a.sharpness = 0.5);
    let out_a = dev
        .render_to_rgba8(gpu, &hochladen(gpu, &a), &p)
        .expect("Rendern");
    let out_b = dev
        .render_to_rgba8(gpu, &hochladen(gpu, &b), &p)
        .expect("Rendern");
    assert_eq!(dev.__denoise_passes(), 2, "Vorpaesse");
    assert_eq!(dev.__detail_passes(), 2, "Detail-Paesse");
    assert_ne!(out_a, out_b, "neues Bild zeigt eigene Pixel");
}

#[test]
fn reglerzug_trifft_cache() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let img = rauschflaeche(0.18, 51);
    let src = hochladen(gpu, &img);
    let modell = estimate_noise(&img, 2);
    for i in 0..10 {
        let p = params(modell, 0.5, 0.5, 0.5, |a| {
            a.sharpness = 0.5 + 0.03 * f64::from(i % 3);
            a.exposure = 0.1 * f64::from(i);
        });
        render(gpu, &dev, &src, &p);
    }
    warte(gpu);
    assert_eq!(dev.__denoise_passes(), 1, "Vorpaesse");
    assert_eq!(dev.__detail_passes(), 1, "Detail-Paesse");
}

#[test]
fn entrauschen_zug_rechnet_je_frame() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let img = rauschflaeche(0.18, 61);
    let src = hochladen(gpu, &img);
    let modell = estimate_noise(&img, 2);
    for i in 0..10 {
        let nr = 0.4 + 0.01 * f64::from(i);
        render(
            gpu,
            &dev,
            &src,
            &params(modell, nr, 0.5, 0.5, |a| a.sharpness = 0.5),
        );
    }
    warte(gpu);
    assert_eq!(dev.__denoise_passes(), 10, "Vorpaesse");
    assert_eq!(dev.__detail_passes(), 10, "Detail-Paesse");
}

#[test]
fn voll_und_drag_getrennt() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let voll = rauschflaeche(0.18, 71);
    let drag = box_downscale(&voll, 128);
    assert_eq!(drag.width.max(drag.height), 128);
    let src_voll = hochladen(gpu, &voll);
    let src_drag = hochladen(gpu, &drag);
    let modell = estimate_noise(&voll, 2);
    let p = params(modell, 0.5, 0.5, 0.5, |a| a.sharpness = 0.5);
    for i in 0..6 {
        let src = if i % 2 == 0 { &src_voll } else { &src_drag };
        let mut q = p.clone();
        q.adjustments.exposure = 0.05 * f64::from(i);
        render(gpu, &dev, src, &q);
    }
    warte(gpu);
    assert_eq!(dev.__denoise_cache_entries(), 2);
    assert_eq!(dev.__denoise_passes(), 2, "Wechsel ohne neue Vorpaesse");
    assert_eq!(dev.__detail_passes(), 2);
    assert!(
        dev.__read_denoised(gpu, [voll.width, voll.height])
            .is_some()
    );
    assert!(
        dev.__read_denoised(gpu, [drag.width, drag.height])
            .is_some()
    );
}

#[test]
fn bypass_zeigt_quelle_ohne_entrauschen() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let img = rauschflaeche(0.18, 81);
    let src = hochladen(gpu, &img);
    let modell = estimate_noise(&img, 2);
    let mit = params(modell, 0.8, 0.8, 0.5, |a| a.sharpness = 0.5).with_bypass(true);
    let ohne = params(modell, 0.0, 0.0, 0.5, |a| a.sharpness = 0.5).with_bypass(true);
    let a = dev.render_to_rgba8(gpu, &src, &mit).expect("Rendern");
    let b = dev.render_to_rgba8(gpu, &src, &ohne).expect("Rendern");
    assert_eq!(a, b, "Bypass mit und ohne Entrauschen");
    assert_eq!(dev.__denoise_passes(), 0, "kein Vorpass bei Bypass");
    // Gegenprobe: ohne Bypass wirkt das Entrauschen (beide Seiten ohne
    // Bypass, sonst unterschieden sich schon Ton und Schaerfen).
    let c = dev
        .render_to_rgba8(gpu, &src, &mit.clone().with_bypass(false))
        .expect("Rendern");
    let d = dev
        .render_to_rgba8(gpu, &src, &ohne.clone().with_bypass(false))
        .expect("Rendern");
    assert_eq!(dev.__denoise_passes(), 1);
    assert!(c != d, "ohne Bypass: mit und ohne Entrauschen gleich");
}

/// Develop-Bindung 1 liest `denoised` (Spec: `denoised` ersetzt die Quelle).
/// Ohne Schaerfen und lokalen Kontrast gibt es keinen Detail-Pass, also kann
/// nur das Zentrumspixel aus Bindung 1 das Entrauschen zeigen. Referenz:
/// `denoised` selbst als Quelle hochgeladen und ohne Entrauschen entwickelt.
#[test]
fn develop_liest_denoised() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let img = rauschflaeche(0.18, 121);
    let src = hochladen(gpu, &img);
    let modell = estimate_noise(&img, 2);
    let neutral = |a: &mut Adjustments| {
        a.sharpness = 0.0;
        a.local_contrast = 0.0;
    };
    let mit = params(modell, 0.8, 0.8, 0.5, neutral);
    let ohne = params(modell, 0.0, 0.0, 0.5, neutral);
    let out_mit = dev.render_to_rgba8(gpu, &src, &mit).expect("Rendern");
    assert_eq!(dev.__denoise_passes(), 1, "ein Vorpass");
    assert_eq!(dev.__detail_passes(), 0, "kein Detail-Pass");
    let dn = dev
        .__read_denoised(gpu, [img.width, img.height])
        .expect("denoised");
    let out_ohne = dev.render_to_rgba8(gpu, &src, &ohne).expect("Rendern");
    assert!(out_mit != out_ohne, "Develop zeigt kein Entrauschen");
    // denoised als Quelle (Half -> unorm16 -> Half), ohne Entrauschen.
    let dn_src = hochladen(gpu, &Img::from_rgba(N, N, &dn).to_rgb16());
    let out_ref = dev.render_to_rgba8(gpu, &dn_src, &ohne).expect("Rendern");
    assert_eq!(dev.__denoise_passes(), 1, "Referenz ohne Vorpass");
    let max = out_mit
        .iter()
        .zip(&out_ref)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    let max_ohne = out_ohne
        .iter()
        .zip(&out_ref)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    eprintln!("develop_liest_denoised: max |mit - Ref| {max}, max |ohne - Ref| {max_ohne}");
    assert!(max <= 1, "Develop-Ausgabe != Develop(denoised): {max}/255");
    assert!(max_ohne > 2, "Referenz unterscheidet nicht: {max_ohne}/255");
}

#[test]
fn detail_nachbarn_aus_denoised() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let img = rauschflaeche(0.18, 91);
    let src = hochladen(gpu, &img);
    let modell = estimate_noise(&img, 2);
    render(
        gpu,
        &dev,
        &src,
        &params(modell, 0.5, 0.5, 0.5, |a| a.sharpness = 0.5),
    );
    let size = [img.width, img.height];
    let dn = dev.__read_denoised(gpu, size).expect("denoised");
    let cache = dev.__read_detail_cache(gpu, size).expect("Detail-Cache");
    let (w, h) = (N as i64, N as i64);
    let at = |x: i64, y: i64| dn[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    // Erweiterter Cache (Task 8b): Texel (x + 2, y + 2) = Quelltexel (x, y).
    let rand = i64::from(lumen_gpu::DETAIL_BORDER);
    let cw = w + 2 * rand;
    assert_eq!(cache.len() as i64, cw * (h + 2 * rand));
    let mut max = 0.0f32;
    for y in -rand..h + rand {
        for x in -rand..w + rand {
            let c = cache[((y + rand) * cw + x + rand) as usize];
            for (k, ck) in c.iter().take(3).enumerate() {
                let avg =
                    (at(x, y - 1)[k] + at(x, y + 1)[k] + at(x - 1, y)[k] + at(x + 1, y)[k]) * 0.25;
                max = max.max((avg - ck).abs());
            }
        }
    }
    eprintln!("detail_nachbarn_aus_denoised: max |avg4 - Cache| {max:.2e}");
    assert!(max <= 1e-3, "Detail-Cache nicht aus denoised: {max}");
    // Gegenprobe: denoised unterscheidet sich von der Quelle.
    assert!(max_abweichung(&img, &dn) > 2.0 * EIN_LSB);
}

#[test]
fn zeitmessung_umfasst_vorpass() {
    let gpu = gpu_fuer_test();
    let Some(mut timer) = GpuTimer::new(gpu) else {
        eprintln!("SKIP zeitmessung_umfasst_vorpass: Geraet ohne Zeitstempel");
        return;
    };
    let dev = entwickler(gpu);
    let img = rauschflaeche(0.18, 101);
    let src = hochladen(gpu, &img);
    let modell = estimate_noise(&img, 2);
    let p = params(modell, 0.5, 0.5, 0.5, |a| a.sharpness = 0.5);
    let size = [img.width, img.height];
    let z = ziel(gpu, size);
    dev.render_timed(gpu, &src, &p, &z, size, &mut timer)
        .expect("Rendern");
    warte(gpu);
    timer.poll_results();
    let labels = dev.__last_pass_labels();
    assert_eq!(labels.first(), Some(&"denoise-h1"), "{labels:?}");
    assert_eq!(labels.last(), Some(&"develop"), "{labels:?}");
    let erwartet: Vec<String> = (1..=5)
        .flat_map(|i| [format!("denoise-h{i}"), format!("denoise-v{i}")])
        .chain(["denoise-compose", "detail-cache", "develop"].map(String::from))
        .collect();
    assert_eq!(
        labels.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
        erwartet
    );
}

#[test]
fn invalidieren_leert_caches() {
    let gpu = gpu_fuer_test();
    let dev = entwickler(gpu);
    let img = rauschflaeche(0.18, 111);
    let src = hochladen(gpu, &img);
    let modell = estimate_noise(&img, 2);
    let p = params(modell, 0.5, 0.5, 0.5, |a| a.sharpness = 0.5);
    render(gpu, &dev, &src, &p);
    render(gpu, &dev, &src, &p);
    assert_eq!((dev.__denoise_passes(), dev.__detail_passes()), (1, 1));
    dev.invalidate_caches();
    assert_eq!(dev.__denoise_cache_entries(), 0);
    render(gpu, &dev, &src, &p);
    warte(gpu);
    assert_eq!((dev.__denoise_passes(), dev.__detail_passes()), (2, 2));
}
