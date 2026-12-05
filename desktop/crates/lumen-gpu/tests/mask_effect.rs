//! Masken-Wirkungs-Textur (Manuel E2 = A, N4 Task 10) auf der D7100-Golden-
//! Quelle.
//!
//! - Bindung 8 im Layout; ohne Maske liest Develop den Platzhalter.
//! - Die Textur haelt `Σ m_i · local_i` wie die CPU-Referenz
//!   (`MaskShape::factor` bei denselben Pixelmitten).
//! - Der Masken-Pass laeuft nur bei geaenderten Masken, Crop, Begradigen oder
//!   Zielgroesse; Regler, Linse und Bypass loesen ihn nicht aus.
//! - Die Zeitmessung umfasst den Masken-Pass, wenn er laeuft.

#[path = "common/golden.rs"]
mod golden;

use golden::{golden_root, gpu_fuer_test, load_sets, read_source};
use lumen_core::lens::LensCorrection;
use lumen_core::mask::{MaskShape, PointUv};
use lumen_core::transform::{CropRect, apply_uv_f64, uv_transform_matrix_f64};
use lumen_gpu::{
    DevelopParams, Developer, Geometry, Gpu, GpuTimer, SourceTexture, Variant, frame_sets,
    output_size,
};

const FIXTURE: &str = "Nikon_D7100";
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn set_params(id: &str) -> DevelopParams {
    load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt in sets.json"))
        .params()
}

fn basis() -> DevelopParams {
    set_params("combo-pv2")
}

fn quelle(gpu: &Gpu) -> (u32, u32, SourceTexture) {
    let img = read_source(&golden_root().join(FIXTURE));
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    (img.width, img.height, src)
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
            label: Some("mask-effect-test-ziel"),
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

fn warte(gpu: &Gpu) {
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

/// Verschiebt die Mitte der ersten Radialmaske um `d` (Maskenzug).
fn radial_mitte(p: &DevelopParams, d: f64) -> DevelopParams {
    let mut q = p.clone();
    let m = q
        .masks
        .iter_mut()
        .find_map(|m| match &mut m.shape {
            MaskShape::Radial(r) => Some(r),
            MaskShape::Linear(_) => None,
        })
        .expect("Radialmaske");
    m.center.u += d;
    q
}

fn mit_linse(p: &DevelopParams, lens: LensCorrection) -> DevelopParams {
    let g = Geometry { lens, ..p.geometry };
    p.clone().with_geometry(g)
}

#[test]
fn bindung_8_im_layout() {
    let gpu = gpu_fuer_test();
    let (_, _, src) = quelle(gpu);
    let dev = entwickler(gpu);
    assert_eq!(
        dev.__layout_bindings(),
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        "Eintraege des Bind-Group-Layouts"
    );
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    dev.render_to_rgba8(gpu, &src, &basis())
        .expect("ohne Masken");
    dev.render_to_rgba8(gpu, &src, &frame_sets::frame_edit(basis()))
        .expect("mit Masken");
    let fehler = pollster::block_on(scope.pop());
    assert!(fehler.is_none(), "wgpu-Validierungsfehler: {fehler:?}");
}

/// CPU-Referenz `Σ factor · local` (nur gepackte Masken: lokale Werte nicht
/// alle 0, alles endlich) je Pixelmitte, dazu `Σ |local|` je Kanal.
fn cpu_wirkung(p: &DevelopParams, w: u32, h: u32, size: [u32; 2]) -> Vec<([f64; 4], [f64; 4])> {
    let g = &p.geometry;
    let m = uv_transform_matrix_f64(&g.crop, g.straighten_angle, f64::from(w) / f64::from(h));
    let masken: Vec<_> = p
        .masks
        .iter()
        .filter(|m| {
            let l = m.local_adj;
            [l.exposure, l.contrast, l.saturation, l.temperature] != [0.0; 4]
        })
        .collect();
    let mut out = Vec::with_capacity((size[0] * size[1]) as usize);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let (u, v) = apply_uv_f64(
                &m,
                (f64::from(x) + 0.5) / f64::from(size[0]),
                (f64::from(y) + 0.5) / f64::from(size[1]),
            );
            let mut summe = [0.0; 4];
            let mut betrag = [0.0; 4];
            for mk in &masken {
                let f = mk.shape.factor(PointUv { u, v });
                let l = mk.local_adj;
                for (c, lv) in [l.exposure, l.contrast, l.saturation, l.temperature]
                    .into_iter()
                    .enumerate()
                {
                    summe[c] += f * lv;
                    betrag[c] += lv.abs();
                }
            }
            out.push((summe, betrag));
        }
    }
    out
}

#[test]
fn wirkungs_textur_wie_cpu() {
    let gpu = gpu_fuer_test();
    let (w, h, src) = quelle(gpu);
    let heavy = frame_sets::heavy(basis());
    for (name, p) in [("masks-max", set_params("masks-max")), ("heavy", heavy)] {
        let dev = entwickler(gpu);
        dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
        let size = output_size(w, h, &p);
        let gpu_werte = dev
            .__read_mask_effect(gpu, size)
            .unwrap_or_else(|| panic!("{name}: kein Eintrag {size:?}"));
        let cpu = cpu_wirkung(&p, w, h, size);
        assert_eq!(gpu_werte.len(), cpu.len(), "{name}: Texel");
        let mut max_delta: f64 = 0.0;
        let mut ungleich_null = 0usize;
        for (i, (g, (e, betrag))) in gpu_werte.iter().zip(&cpu).enumerate() {
            for c in 0..4 {
                let d = (f64::from(g[c]) - e[c]).abs();
                let grenze = 2e-3 * betrag[c] + 2f64.powi(-11) * e[c].abs() + 1e-4;
                assert!(
                    d <= grenze,
                    "{name}: Texel {} ({}, {}) Kanal {c}: GPU {} CPU {} (|d| {d:e} > {grenze:e})",
                    i,
                    i as u32 % size[0],
                    i as u32 / size[0],
                    g[c],
                    e[c]
                );
                max_delta = max_delta.max(d);
                if e[c].abs() > 1e-3 {
                    ungleich_null += 1;
                }
            }
        }
        assert!(ungleich_null > 1000, "{name}: Masken ohne Wirkung");
        eprintln!("{name}: {size:?}, max |d| {max_delta:e}");
    }
}

#[test]
fn reglerzug_trifft_cache() {
    let gpu = gpu_fuer_test();
    let (_, _, src) = quelle(gpu);
    let dev = entwickler(gpu);
    let p = frame_sets::frame_edit(basis());
    for i in 0..10 {
        let mut q = p.clone();
        q.adjustments.exposure += (f64::from(i) - 5.0) / 100.0;
        dev.render_to_rgba8(gpu, &src, &q).expect("Rendern");
    }
    assert_eq!(dev.__mask_passes(), 1, "Reglerzug rendert die Masken neu");
    assert_eq!(dev.__mask_effect_entries(), 1);
}

#[test]
fn maskenzug_rendert_neu() {
    let gpu = gpu_fuer_test();
    let (_, _, src) = quelle(gpu);
    let dev = entwickler(gpu);
    let p = frame_sets::frame_edit(basis());
    for i in 0..10u32 {
        let q = radial_mitte(&p, (f64::from(i % 21) - 10.0) * 1e-5);
        dev.render_to_rgba8(gpu, &src, &q).expect("Rendern");
    }
    assert_eq!(dev.__mask_passes(), 10);
    assert_eq!(dev.__mask_effect_entries(), 2);
}

#[test]
fn crop_und_begradigen_rendern_neu() {
    let gpu = gpu_fuer_test();
    let (_, _, src) = quelle(gpu);
    let dev = entwickler(gpu);
    let p = frame_sets::frame_edit(basis());
    let crop = p.clone().with_geometry(Geometry {
        crop: CropRect {
            x0: 0.1,
            y0: 0.15,
            x1: 0.85,
            y1: 0.9,
        },
        ..p.geometry
    });
    let gedreht = crop.clone().with_geometry(Geometry {
        straighten_angle: 0.06,
        ..crop.geometry
    });
    let mut erwartet = 0;
    for (name, q) in [
        ("erster Zustand", &p),
        ("Crop", &crop),
        ("Begradigen", &gedreht),
        ("zurueck", &p),
    ] {
        dev.render_to_rgba8(gpu, &src, q).expect("Rendern");
        erwartet += 1;
        assert_eq!(dev.__mask_passes(), erwartet, "{name}");
    }
}

#[test]
fn linse_ohne_raster_rendert_nicht_neu() {
    let gpu = gpu_fuer_test();
    let (_, _, src) = quelle(gpu);
    let dev = entwickler(gpu);
    let p = frame_sets::frame_edit(basis());
    let l = p.geometry.lens;
    let a = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(dev.__mask_passes(), 1);
    let ohne_vz = mit_linse(
        &p,
        LensCorrection {
            distortion: 0.0,
            ..l
        },
    );
    let b = dev.render_to_rgba8(gpu, &src, &ohne_vz).expect("Rendern");
    let c = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    let tca = mit_linse(&p, LensCorrection { tca_r: 0.6, ..l });
    let d = dev.render_to_rgba8(gpu, &src, &tca).expect("Rendern");
    let e = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(dev.__mask_passes(), 1, "Linse loest den Masken-Pass aus");
    assert!(a != b, "Verzeichnung ohne Wirkung");
    assert!(a == c, "Rueckweg weicht ab");
    assert!(a != d, "TCA ohne Wirkung");
    assert!(a == e, "Rueckweg nach TCA weicht ab");
}

#[test]
fn voll_und_drag_getrennt() {
    let gpu = gpu_fuer_test();
    let (w, h, src) = quelle(gpu);
    let dev = entwickler(gpu);
    let p = frame_sets::frame_edit(basis());
    let voll = [w, h];
    let drag = [w / 2, h / 2];
    let (ziel_voll, ziel_drag) = (ziel(gpu, voll), ziel(gpu, drag));
    let rendere = |q: &DevelopParams, voll_ja: bool| {
        let (z, s) = if voll_ja {
            (&ziel_voll, voll)
        } else {
            (&ziel_drag, drag)
        };
        dev.render(gpu, &src, q, z, s).expect("Rendern");
        warte(gpu);
    };
    for voll_ja in [true, false, true, false] {
        rendere(&p, voll_ja);
    }
    assert_eq!(dev.__mask_passes(), 2, "je Groesse ein Pass");
    assert_eq!(dev.__mask_effect_entries(), 2);
    let geaendert = radial_mitte(&p, 0.01);
    rendere(&geaendert, false);
    rendere(&geaendert, true);
    assert_eq!(dev.__mask_passes(), 4, "Maskenaenderung je Groesse neu");
    assert_eq!(dev.__mask_effect_entries(), 2);
}

#[test]
fn bypass_ohne_pass() {
    let gpu = gpu_fuer_test();
    let (_, _, src) = quelle(gpu);
    let dev = entwickler(gpu);
    let p = frame_sets::frame_edit(basis());
    dev.render_to_rgba8(gpu, &src, &p.clone().with_bypass(true))
        .expect("Rendern");
    assert_eq!(dev.__mask_passes(), 0, "Bypass rendert keine Masken");
    assert_eq!(dev.__mask_effect_entries(), 0);
    dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(dev.__mask_passes(), 1);
}

#[test]
fn ohne_masken_kein_pass() {
    let gpu = gpu_fuer_test();
    let (_, _, src) = quelle(gpu);
    let dev = entwickler(gpu);
    let p = basis();
    let a = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(dev.__mask_passes(), 0);
    assert!(!dev.__last_variant().masks, "Variante ohne Masken");
    let plain = Developer::__with_variant(gpu, Variant::PLAIN);
    let b = plain.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert!(a == b, "weicht von PLAIN ab");
    // Uber (liest Bindung 8) ohne Masken: Platzhalter, gleiche Bytes.
    let uber = Developer::__with_variant(gpu, Variant::UBER);
    let c = uber.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(uber.__mask_passes(), 0);
    assert!(a == c, "Uber ohne Masken weicht ab");
}

#[test]
fn zeitmessung_umfasst_masken_pass() {
    let gpu = gpu_fuer_test();
    let Some(mut timer) = GpuTimer::new(gpu) else {
        eprintln!("SKIP zeitmessung_umfasst_masken_pass: Geraet ohne Zeitstempel");
        return;
    };
    let (w, h, src) = quelle(gpu);
    let dev = entwickler(gpu);
    let p = frame_sets::frame_edit(basis());
    let size = [w, h];
    let z = ziel(gpu, size);
    dev.render_timed(gpu, &src, &p, &z, size, &mut timer)
        .expect("Rendern");
    warte(gpu);
    timer.poll_results();
    assert_eq!(
        dev.__last_pass_labels(),
        ["mask-effect", "develop"],
        "Fehlschlag"
    );
    let mut q = p.clone();
    q.adjustments.exposure += 0.2;
    dev.render_timed(gpu, &src, &q, &z, size, &mut timer)
        .expect("Rendern");
    warte(gpu);
    timer.poll_results();
    assert_eq!(dev.__last_pass_labels(), ["develop"], "Treffer");
}
