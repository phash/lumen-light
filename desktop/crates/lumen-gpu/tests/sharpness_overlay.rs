//! N7 Task 7b: Overlay-Pass `sharpness-overlay` (`Developer::
//! render_sharpness_overlay`, `SharpnessTextures`).
//!
//! - `overlay_deckt_develop_geometrie` (Review Focus 7): synthetisches
//!   Schachbrett 1200 x 800, Crop + 10 Grad + Linse D7100-Profil; jedes
//!   gruene Overlay-Pixel liegt hoechstens 1 Ausgabepixel neben einem
//!   Kantenpixel der CPU-Referenz (`lumen_core::transform`/`lens`, wie
//!   `source_window`) und umgekehrt.
//! - `kachel_overlay_wie_ganzes`: Kachel aus `zoom_tile_plan`/`source_window`
//!   mit `with_tile_edges` (`measure_tile`) gegen den Ausschnitt des ganzen
//!   Overlays bei voller Kanten-Aufloesung, beide Darstellungen, nach der
//!   N8-Paritaetsregel (`common/paritaet.rs`): Identitaet bitgleich, sonst
//!   hoechstens 0,01 % der Werte > 1/255 (Software-Adapter 0,1 %) und je
//!   Kachelkante hoechstens 2.
//! - Farben: `heatmap_keine_struktur_grau`, `heatmap_skala_monoton`,
//!   `kanten_aus_keine_farbe`, `kanten_rand_dunkel`; Fix-Runde 1:
//!   `ausserhalb_der_quelle_durchsichtig`, `heatmap_mischt_grau_und_farbe`.
//! - Abschluss-Review R1 gpu-raw: `overlay_bindungsgruppen_freigeben`
//!   (`release_overlay`/`release_overlay_tile` lassen keine Kanten-/
//!   Heatmap-Views im Cache zurueck).

#[path = "common/golden.rs"]
mod golden;
#[path = "common/paritaet.rs"]
mod paritaet;

use golden::gpu_fuer_test;
use lumen_core::adjustments::Adjustments;
use lumen_core::editor::view_window::zoom_tile_plan;
use lumen_core::lens::{apply_distortion, clamp_lens};
use lumen_core::transform::{CropRect, apply_uv_f64, uv_transform_matrix_f64};
use lumen_gpu::sharpness::{measure, measure_tile};
use lumen_gpu::{
    CIVIDIS, DevelopParams, Developer, EDGE_MIN, EDGE_RAND, EDGE_RAND_ALPHA, EDGE_RGB, HEAT_ALPHA,
    HEAT_BLOCK_PX, HEAT_HI, HEAT_LO, HEAT_NO_STRUCTURE, NO_STRUCTURE_ALPHA, NO_STRUCTURE_GRAY,
    NOISE_CLASSES, OVERLAY_FORMAT, OverlayMode, RenderRef, SharpnessMap, SharpnessTextures,
    Thresholds, TileEdges, estimate_noise, frame_sets, output_size, source_window,
};
use lumen_raw::{DecodeMode, Rgb16Image, decode, testutil};
use paritaet::paritaet_bericht_rgba8;

const KORPUS_DATEI: &str = "Nikon_D7100.NEF";
/// Ausschnitt des vollen Decodes, der als ganze Quelle dient (wie
/// `zoom_tile.rs`).
const QUELLE: [u32; 2] = [3000, 2000];
/// Sichtflaeche der Lupe (physische Pixel).
const FLAECHE: [u32; 2] = [1280, 720];
/// Faelle x Lagen x Darstellungen mit `LUMEN_REQUIRE_FIXTURES`.
const VERGLEICHE: usize = 2 * 2 * 2;

// ---------------------------------------------------------------- Helfer

fn warte(gpu: &lumen_gpu::Gpu) {
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

fn einreichen(gpu: &lumen_gpu::Gpu) -> impl FnMut(wgpu::CommandBuffer, f64) -> Option<f64> + '_ {
    move |cmd, _| {
        gpu.queue.submit([cmd]);
        None
    }
}

/// RGBA8-Textur zeilenweise lesen.
fn lies_rgba8(gpu: &lumen_gpu::Gpu, tex: &wgpu::Texture) -> Vec<u8> {
    assert_eq!(tex.format(), OVERLAY_FORMAT);
    let (w, h) = (tex.width(), tex.height());
    let row = w * 4;
    let padded = row.div_ceil(256) * 256;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("overlay-lies"),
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
    let mut out = Vec::with_capacity(row as usize * h as usize);
    for y in 0..h as usize {
        out.extend_from_slice(&m[y * padded as usize..y * padded as usize + row as usize]);
    }
    out
}

/// Overlay rendern und lesen.
fn overlay(
    dev: &Developer,
    tex: &SharpnessTextures,
    p: &DevelopParams,
    r: RenderRef,
    mode: OverlayMode,
) -> Vec<u8> {
    let gpu = gpu_fuer_test();
    let t = dev
        .render_sharpness_overlay(gpu, tex, p, r, mode, &mut einreichen(gpu))
        .expect("render_sharpness_overlay");
    assert_eq!([t.width(), t.height()], [r.out_tile[2], r.out_tile[3]]);
    warte(gpu);
    lies_rgba8(gpu, &t)
}

fn neutral() -> DevelopParams {
    DevelopParams::from_adjustments(&Adjustments::new_image())
}

/// Karte mit eigenen Kanten und Heatmap (Schwellen egal).
fn karte(src: [u32; 2], edges: Vec<u8>, heat: Vec<f32>, heat_grid: [u32; 2]) -> SharpnessMap {
    assert_eq!(edges.len(), (src[0] * src[1]) as usize);
    assert_eq!(heat.len(), (heat_grid[0] * heat_grid[1]) as usize);
    SharpnessMap {
        edges,
        edges_size: src,
        heat,
        heat_grid,
        block_px: HEAT_BLOCK_PX,
        src_size: src,
        thresholds: Thresholds {
            t: [1.0; NOISE_CLASSES],
        },
    }
}

/// Overlay einer `karte` 1:1 ohne Geometrie.
fn overlay_1zu1(map: &SharpnessMap, mode: OverlayMode) -> Vec<u8> {
    let gpu = gpu_fuer_test();
    let dev = Developer::new_lazy(gpu, OVERLAY_FORMAT);
    let tex = SharpnessTextures::upload(gpu, map).expect("upload");
    let [w, h] = map.src_size;
    overlay(&dev, &tex, &neutral(), RenderRef::whole(w, h, [w, h]), mode)
}

fn px(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [img[i], img[i + 1], img[i + 2], img[i + 3]]
}

fn b(v: f32) -> u8 {
    (v * 255.0).round() as u8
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

/// RGBA8-Ausschnitt `f` eines Bildes der Breite `w`.
fn ausschnitt_rgba8(img: &[u8], w: u32, f: [u32; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(f[2] as usize * f[3] as usize * 4);
    for y in f[1]..f[1] + f[3] {
        let s = ((y * w + f[0]) * 4) as usize;
        out.extend_from_slice(&img[s..s + f[2] as usize * 4]);
    }
    out
}

/// Setzt die Kachel `k` an `t` in eine Kopie von `ganz` (Naht-Pruefung).
fn einsetzen_rgba8(ganz: &[u8], w: u32, t: [u32; 4], k: &[u8]) -> Vec<u8> {
    let mut out = ganz.to_vec();
    let zeile = t[2] as usize * 4;
    for j in 0..t[3] as usize {
        let d = ((t[1] as usize + j) * w as usize + t[0] as usize) * 4;
        out[d..d + zeile].copy_from_slice(&k[j * zeile..(j + 1) * zeile]);
    }
    out
}

/// Crop + 10 Grad + Linse aus dem D7100-Profil (`frame_sets::frame_edit`).
fn crop_10grad_linse() -> DevelopParams {
    let mut p = neutral();
    p.geometry.crop = CropRect {
        x0: 0.1,
        y0: 0.05,
        x1: 0.85,
        y1: 0.9,
    };
    p.geometry.straighten_angle = 10f64.to_radians();
    p.geometry.lens = frame_sets::frame_edit(neutral()).geometry.lens;
    assert!(
        p.geometry.lens.distortion != 0.0,
        "Profil ohne Verzeichnung"
    );
    p
}

// ---------------------------------------------------------------- Tests

#[test]
fn overlay_deckt_develop_geometrie() {
    let (w, h) = (1200u32, 800u32);
    // Schachbrett 50 px, lineares Y 0,05 / 0,5, ohne Rauschen (Untergrenze).
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let hell = ((x / 50) + (y / 50)) % 2 == 0;
            let srgb: f32 = if hell { 0.735_357 } else { 0.248_514 };
            let v = (srgb * 65535.0).round() as u16;
            data.extend_from_slice(&[v, v, v]);
        }
    }
    let img = Rgb16Image {
        width: w,
        height: h,
        data,
    };
    let map = measure(&img, &estimate_noise(&img, 2), w);
    assert_eq!(map.edges_size, [w, h], "ungepoolt");
    let p = crop_10grad_linse();
    let out = output_size(w, h, &p);
    let gpu = gpu_fuer_test();
    let dev = Developer::new_lazy(gpu, OVERLAY_FORMAT);
    let tex = SharpnessTextures::upload(gpu, &map).expect("upload");
    let ov = overlay(
        &dev,
        &tex,
        &p,
        RenderRef::whole(w, h, out),
        OverlayMode::Edges,
    );

    // CPU-Referenz: Pixelmitte -> UV-Matrix (f64) -> Verzeichnung -> Quelle.
    let g = &p.geometry;
    let m = uv_transform_matrix_f64(&g.crop, g.straighten_angle, f64::from(w) / f64::from(h));
    let lens = clamp_lens(g.lens);
    let sichtbar = |c: u8| c > EDGE_MIN; // Alpha (c - 2) / 253 rundet ab 3 auf >= 1
    let [ow, oh] = out;
    let mut referenz = vec![false; (ow * oh) as usize];
    for j in 0..oh {
        for i in 0..ow {
            let (u, v) = apply_uv_f64(
                &m,
                (f64::from(i) + 0.5) / f64::from(ow),
                (f64::from(j) + 0.5) / f64::from(oh),
            );
            let (u, v) = apply_distortion(u, v, lens.distortion);
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                continue;
            }
            let x = ((u * f64::from(w)).floor() as u32).min(w - 1);
            let y = ((v * f64::from(h)).floor() as u32).min(h - 1);
            referenz[(j * ow + i) as usize] = sichtbar(map.edges[(y * w + x) as usize]);
        }
    }
    let gpu_kante: Vec<bool> = (0..oh)
        .flat_map(|j| (0..ow).map(move |i| (i, j)))
        .map(|(i, j)| px(&ov, ow, i, j)[1] > 0)
        .collect();
    let nahe = |set: &[bool], i: u32, j: u32| {
        (j.saturating_sub(1)..=(j + 1).min(oh - 1)).any(|y| {
            (i.saturating_sub(1)..=(i + 1).min(ow - 1)).any(|x| set[(y * ow + x) as usize])
        })
    };
    let (mut n_gpu, mut n_ref, mut ohne_ref, mut ohne_gpu) = (0usize, 0usize, 0usize, 0usize);
    for j in 0..oh {
        for i in 0..ow {
            let k = (j * ow + i) as usize;
            if gpu_kante[k] {
                n_gpu += 1;
                if !nahe(&referenz, i, j) {
                    ohne_ref += 1;
                }
            }
            if referenz[k] {
                n_ref += 1;
                if !nahe(&gpu_kante, i, j) {
                    ohne_gpu += 1;
                }
            }
        }
    }
    eprintln!(
        "Ausgabe {out:?}: {n_gpu} Overlay-Kantenpixel, {n_ref} Referenz; \
         {ohne_ref} ohne Referenz in 1 px, {ohne_gpu} Referenz ohne Overlay in 1 px"
    );
    assert!(n_ref > 10_000, "Referenz zu klein: {n_ref}");
    assert_eq!(ohne_ref, 0, "Overlay-Kanten neben der Geometrie");
    assert_eq!(ohne_gpu, 0, "Referenz-Kanten fehlen im Overlay");
}

#[test]
fn kachel_overlay_wie_ganzes() {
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
    // Volle Kanten-Aufloesung (ungepoolt) wie die Kachelmaske.
    let map = measure(&img, &estimate_noise(&img, 2), src_size[0].max(src_size[1]));
    assert_eq!(map.edges_size, src_size, "ungepoolt");
    let gpu = gpu_fuer_test();
    let software = gpu.adapter_info.device_type == wgpu::DeviceType::Cpu;
    let dev = Developer::new_lazy(gpu, OVERLAY_FORMAT);
    let tex = SharpnessTextures::upload(gpu, &map).expect("upload");
    let faelle = [
        ("identitaet", neutral(), true),
        ("crop_10grad_linse", crop_10grad_linse(), false),
    ];
    let mut verglichen = 0usize;
    let mut fehler = Vec::new();
    for (name, p, identitaet) in faelle {
        let out_full = output_size(src_size[0], src_size[1], &p);
        let mitte = [
            f64::from(out_full[0].saturating_sub(FLAECHE[0])) / 2.0,
            f64::from(out_full[1].saturating_sub(FLAECHE[1])) / 2.0,
        ];
        for mode in [OverlayMode::Edges, OverlayMode::Heatmap] {
            let ganz = overlay(
                &dev,
                &tex,
                &p,
                RenderRef::whole(src_size[0], src_size[1], out_full),
                mode,
            );
            for (lage, scroll) in [("mitte", mitte), ("ecke_oben_links", [0.0, 0.0])] {
                let plan = zoom_tile_plan(scroll, FLAECHE, out_full, false);
                let r = plan.render.to_array();
                let window = source_window(&p, src_size, out_full, r);
                let kanten = measure_tile(&img, window, &map.thresholds);
                let ktex = tex
                    .with_tile_edges(gpu, &kanten, window)
                    .expect("with_tile_edges");
                assert_eq!(ktex.edges_window(), window);
                let rr = RenderRef {
                    src_size,
                    window,
                    out_size: out_full,
                    out_tile: r,
                };
                let kachel = overlay(&dev, &ktex, &p, rr, mode);
                let anteil = paritaet_bericht_rgba8(
                    &ausschnitt_rgba8(&ganz, out_full[0], r),
                    &kachel,
                    [r[2], r[3]],
                    &[],
                );
                let naht = paritaet_bericht_rgba8(
                    &ganz,
                    &einsetzen_rgba8(&ganz, out_full[0], r, &kachel),
                    out_full,
                    &[r],
                );
                eprintln!(
                    "{name} {mode:?} {lage}: R {r:?}, Fenster {window:?}, out {out_full:?}; \
                     ungleich {}, max8 {}, {} von {} Werten > 1/255, max je Kachelkante {}",
                    anteil.ungleich, anteil.max8, anteil.ausreisser, anteil.werte, naht.naht_max
                );
                let grund = if identitaet && !anteil.bitgleich() {
                    Some(format!(
                        "Identitaet nicht bitgleich ({} Werte, max8 {})",
                        anteil.ungleich, anteil.max8
                    ))
                } else {
                    anteil
                        .verletzung(software)
                        .or_else(|| naht.verletzung(software))
                };
                if let Some(g) = grund {
                    fehler.push(format!("{name} {mode:?} {lage}: {g}"));
                }
                verglichen += 1;
            }
        }
    }
    assert_eq!(verglichen, VERGLEICHE, "Anzahl Vergleiche");
    assert!(fehler.is_empty(), "Paritaet verletzt: {fehler:#?}");
}

#[test]
fn heatmap_keine_struktur_grau() {
    let src = [128u32, 128];
    let map = karte(
        src,
        vec![255; (src[0] * src[1]) as usize],
        vec![HEAT_NO_STRUCTURE; 4],
        [2, 2],
    );
    let ov = overlay_1zu1(&map, OverlayMode::Heatmap);
    let g = b(NO_STRUCTURE_GRAY * NO_STRUCTURE_ALPHA);
    let soll = [g, g, g, b(NO_STRUCTURE_ALPHA)];
    let abw = ov.as_chunks::<4>().0.iter().filter(|p| **p != soll).count();
    assert_eq!(
        abw,
        0,
        "{abw} Pixel nicht {soll:?}, erstes {:?}",
        px(&ov, src[0], 0, 0)
    );
}

#[test]
fn heatmap_skala_monoton() {
    // 8 Bloecke nebeneinander, HEAT_LO .. HEAT_HI geometrisch.
    let src = [8 * HEAT_BLOCK_PX, HEAT_BLOCK_PX];
    let stufen: Vec<f32> = (0..8)
        .map(|i| HEAT_LO * (HEAT_HI / HEAT_LO).powf(i as f32 / 7.0))
        .collect();
    let map = karte(
        src,
        vec![0; (src[0] * src[1]) as usize],
        stufen.clone(),
        [8, 1],
    );
    let ov = overlay_1zu1(&map, OverlayMode::Heatmap);
    let mut hell = Vec::new();
    for (i, s) in stufen.iter().enumerate() {
        // Blockmitte: Gewicht fast nur dieser Block.
        let p = px(
            &ov,
            src[0],
            i as u32 * HEAT_BLOCK_PX + HEAT_BLOCK_PX / 2,
            src[1] / 2,
        );
        assert_eq!(p[3], b(HEAT_ALPHA), "Stufe {i} ({s}): Alpha {p:?}");
        let y = 0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]);
        hell.push(y);
    }
    eprintln!("Helligkeit je Stufe: {hell:?}");
    assert!(
        hell.windows(2).all(|w| w[1] > w[0]),
        "Helligkeit steigt nicht streng: {hell:?}"
    );
    // Endpunkte = erster und letzter Stuetzpunkt der Skala.
    let rand = |c: [f32; 3]| c.map(|v| b(v * HEAT_ALPHA));
    let p0 = px(&ov, src[0], HEAT_BLOCK_PX / 2, src[1] / 2);
    let p7 = px(
        &ov,
        src[0],
        7 * HEAT_BLOCK_PX + HEAT_BLOCK_PX / 2,
        src[1] / 2,
    );
    let nah = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2);
    assert!(
        nah([p0[0], p0[1], p0[2]], rand(CIVIDIS[0])),
        "HEAT_LO {p0:?}"
    );
    assert!(
        nah([p7[0], p7[1], p7[2]], rand(CIVIDIS[2])),
        "HEAT_HI {p7:?}"
    );
}

#[test]
fn kanten_aus_keine_farbe() {
    let src = [96u32, 64];
    let map = karte(
        src,
        vec![0; (src[0] * src[1]) as usize],
        vec![4.0; 2],
        [2, 1],
    );
    let ov = overlay_1zu1(&map, OverlayMode::Edges);
    let bunt = ov.iter().filter(|v| **v != 0).count();
    assert_eq!(bunt, 0, "{bunt} Werte != 0");
}

#[test]
fn kanten_rand_dunkel() {
    // Links EDGE_RAND, rechts 255.
    let src = [64u32, 32];
    let edges: Vec<u8> = (0..src[1])
        .flat_map(|_| (0..src[0]).map(|x| if x < 32 { EDGE_RAND } else { 255 }))
        .collect();
    let map = karte(src, edges, vec![HEAT_NO_STRUCTURE], [1, 1]);
    let ov = overlay_1zu1(&map, OverlayMode::Edges);
    let saum = [0, 0, 0, b(EDGE_RAND_ALPHA)];
    let kante = [EDGE_RGB[0], EDGE_RGB[1], EDGE_RGB[2], 255];
    for y in 0..src[1] {
        for x in 0..src[0] {
            let soll = if x < 32 { saum } else { kante };
            assert_eq!(px(&ov, src[0], x, y), soll, "Pixel {x},{y}");
        }
    }
}

#[test]
fn ausserhalb_der_quelle_durchsichtig() {
    // 10 Grad ohne Zuschnitt: die Ecken der Ausgabe liegen ausserhalb der
    // Quelle; Kanten ueberall 255, Heatmap ueberall gueltig.
    let src = [128u32, 128];
    let map = karte(
        src,
        vec![255; (src[0] * src[1]) as usize],
        vec![HEAT_HI; 4],
        [2, 2],
    );
    let mut p = neutral();
    p.geometry.straighten_angle = 10f64.to_radians();
    let out = output_size(src[0], src[1], &p);
    let g = &p.geometry;
    let m = uv_transform_matrix_f64(&g.crop, g.straighten_angle, 1.0);
    let (u, v) = apply_uv_f64(&m, 0.5 / f64::from(out[0]), 0.5 / f64::from(out[1]));
    assert!(
        !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v),
        "Ecke liegt in der Quelle: {u}, {v}"
    );
    let gpu = gpu_fuer_test();
    let dev = Developer::new_lazy(gpu, OVERLAY_FORMAT);
    let tex = SharpnessTextures::upload(gpu, &map).expect("upload");
    for mode in [OverlayMode::Edges, OverlayMode::Heatmap] {
        let ov = overlay(&dev, &tex, &p, RenderRef::whole(src[0], src[1], out), mode);
        assert_eq!(px(&ov, out[0], 0, 0), [0, 0, 0, 0], "{mode:?}: Ecke");
        assert_ne!(
            px(&ov, out[0], out[0] / 2, out[1] / 2)[3],
            0,
            "{mode:?}: Mitte ohne Overlay"
        );
    }
}

#[test]
fn heatmap_mischt_grau_und_farbe() {
    // Links gueltig (HEAT_HI), rechts keine Struktur.
    let src = [2 * HEAT_BLOCK_PX, HEAT_BLOCK_PX];
    let map = karte(
        src,
        vec![0; (src[0] * src[1]) as usize],
        vec![HEAT_HI, HEAT_NO_STRUCTURE],
        [2, 1],
    );
    let ov = overlay_1zu1(&map, OverlayMode::Heatmap);
    let y = src[1] / 2;
    // Aussenkanten: Clamp-to-Edge, nur der eigene Block wirkt.
    let links = px(&ov, src[0], 0, y);
    let mitte = px(&ov, src[0], HEAT_BLOCK_PX, y);
    let rechts = px(&ov, src[0], src[0] - 1, y);
    assert_eq!(links[3], b(HEAT_ALPHA), "links {links:?}");
    let g = b(NO_STRUCTURE_GRAY * NO_STRUCTURE_ALPHA);
    assert_eq!(rechts, [g, g, g, b(NO_STRUCTURE_ALPHA)], "rechts");
    // Zwischen den Blockmitten: Alpha und Farbe zwischen Grau und cividis.
    assert!(
        mitte[3] > rechts[3] && mitte[3] < links[3],
        "Alpha {mitte:?} nicht zwischen {rechts:?} und {links:?}"
    );
    assert!(
        mitte[1] > rechts[1] && mitte[1] < links[1],
        "Gruen {mitte:?}"
    );
    assert_ne!(mitte[0], mitte[2], "Mitte ist reines Grau: {mitte:?}");
}

/// N7 Task 16, Optimierungsrunde: `render_sharpness_overlay_into` zeichnet in
/// die uebergebene Textur, wenn sie passt (gleiche Textur zurueck, Inhalt wie
/// mit neuer Textur), sonst in eine neue; die Bindungsgruppe wird bei
/// gleichem Eingang wiederverwendet.
#[test]
fn overlay_textur_und_bindungsgruppe_wiederverwendet() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new_lazy(gpu, OVERLAY_FORMAT);
    let src = [64, 48];
    let edges: Vec<u8> = (0..src[0] * src[1]).map(|i| (i % 7 * 40) as u8).collect();
    let map = karte(src, edges, vec![0.5], [1, 1]);
    let tex = SharpnessTextures::upload(gpu, &map).expect("upload");
    let p = neutral();
    let r = RenderRef::whole(src[0], src[1], src);
    let erst = dev
        .render_sharpness_overlay_into(
            gpu,
            &tex,
            &p,
            r,
            OverlayMode::Edges,
            None,
            &mut einreichen(gpu),
        )
        .expect("erst");
    assert_eq!(dev.__overlay_bind_groups(), 1);
    warte(gpu);
    let soll = lies_rgba8(gpu, &erst);
    // Heatmap in dieselbe Textur, dann wieder Kanten: gleiche Textur, gleicher Inhalt.
    let h = dev
        .render_sharpness_overlay_into(
            gpu,
            &tex,
            &p,
            r,
            OverlayMode::Heatmap,
            Some(&erst),
            &mut einreichen(gpu),
        )
        .expect("heat");
    assert_eq!(h, erst, "Textur wiederverwendet");
    let k = dev
        .render_sharpness_overlay_into(
            gpu,
            &tex,
            &p,
            r,
            OverlayMode::Edges,
            Some(&erst),
            &mut einreichen(gpu),
        )
        .expect("kanten");
    assert_eq!(k, erst);
    assert_eq!(
        dev.__overlay_bind_groups(),
        1,
        "Bindungsgruppe wiederverwendet"
    );
    warte(gpu);
    assert_eq!(lies_rgba8(gpu, &k), soll);
    // Andere Groesse: neue Textur; Geo/Ov arbeiten in UV, die Gruppe bleibt.
    let r2 = RenderRef::whole(src[0], src[1], [32, 24]);
    let n = dev
        .render_sharpness_overlay_into(
            gpu,
            &tex,
            &p,
            r2,
            OverlayMode::Edges,
            Some(&erst),
            &mut einreichen(gpu),
        )
        .expect("neu");
    assert_ne!(n, erst);
    assert_eq!([n.width(), n.height()], [32, 24]);
    assert_eq!(dev.__overlay_bind_groups(), 1);
    dev.invalidate_caches();
    assert_eq!(dev.__overlay_bind_groups(), 0);
}

/// Abschluss-Review R1 gpu-raw (Findings 1/2): der Bindungsgruppen-Cache
/// haelt Views der Kanten-/Heatmap-Texturen; `release_overlay` gibt alle
/// Eintraege einer Messung frei (auch Kachel-Eintraege mit ihrer Heatmap),
/// `release_overlay_tile` nur die einer Kachel-Maske. Eintraege anderer
/// Messungen bleiben.
#[test]
fn overlay_bindungsgruppen_freigeben() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new_lazy(gpu, OVERLAY_FORMAT);
    let src = [64, 48];
    let edges: Vec<u8> = (0..src[0] * src[1]).map(|i| (i % 5 * 50) as u8).collect();
    let map = karte(src, edges, vec![0.5], [1, 1]);
    let a = SharpnessTextures::upload(gpu, &map).expect("upload a");
    let b = SharpnessTextures::upload(gpu, &map).expect("upload b");
    let p = neutral();
    let ganz = RenderRef::whole(src[0], src[1], src);
    let kachel = [8, 8, 16, 12];
    let window = source_window(&p, src, src, kachel);
    let maske = TileEdges::upload(gpu, &vec![200; (window[2] * window[3]) as usize], window)
        .expect("Kachel-Maske");
    let at = a.with_tile(&maske).expect("with_tile");
    let kref = RenderRef {
        src_size: src,
        window,
        out_size: src,
        out_tile: kachel,
    };
    let zeichne = |t: &SharpnessTextures, r: RenderRef| {
        dev.render_sharpness_overlay(gpu, t, &p, r, OverlayMode::Edges, &mut einreichen(gpu))
            .expect("overlay");
    };
    zeichne(&a, ganz);
    zeichne(&b, ganz);
    zeichne(&at, kref);
    warte(gpu);
    assert_eq!(dev.__overlay_bind_groups(), 3);
    dev.release_overlay_tile(&maske);
    assert_eq!(dev.__overlay_bind_groups(), 2, "nur die Kachel-Gruppe weg");
    zeichne(&at, kref);
    assert_eq!(dev.__overlay_bind_groups(), 3);
    dev.release_overlay(&a);
    assert_eq!(
        dev.__overlay_bind_groups(),
        1,
        "Messung a samt Kachel weg, b bleibt"
    );
    dev.release_overlay(&b);
    assert_eq!(dev.__overlay_bind_groups(), 0);
}
