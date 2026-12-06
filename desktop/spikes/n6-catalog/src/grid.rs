//! `grid`: fensterloser egui-Treiber (Plan-Ruling 16). `egui::Context` laeuft
//! ohne eframe, `egui_wgpu::Renderer` zeichnet in eine Offscreen-Textur auf
//! `Gpu::headless()`. `ScrollArea::show_rows` mit 10 000 IDs, Kachel 200 px
//! (4:3-Bildflaeche + 64 px Steuerzeilen, Abstand 12 px wie Spec „Raster“),
//! Platzhalter-Textur, Dateiname, 5 Sterne, 2 Markierungs-Knoepfe und
//! Labelknopf je Kachel. Skriptgesteuertes Scrollen 3 000 px/s bei 60 Hz
//! (50 px je Frame, per `vertical_scroll_offset` gesetzt).
//!
//! Gemessen je Frame: UI-CPU = `run_ui` + `tessellate` (Schaetzung G2/G2b);
//! getrennt berichtet: Renderer-Vorbereitung (Texturen, Puffer, Pass, Submit).

use std::time::Instant;

use egui::{Color32, Pos2, Rect, Sense, TextureOptions, Vec2, vec2};
use lumen_gpu::Gpu;

use crate::{Res, max, mean, quantile, summary};

const BREITE: u32 = 1600;
const HOEHE: u32 = 1000;
const BILDER: usize = 10_000;
const KACHEL: f32 = 200.0;
const ABSTAND: f32 = 12.0;
const STEUER: f32 = 64.0;
const AUFWAERM: usize = 60;
const FRAMES: usize = 600;
const PX_JE_FRAME: f32 = 3000.0 / 60.0;

pub fn run(runs: usize) -> Res<()> {
    let gpu = Gpu::headless()?;
    let soft = lumen_gpu::is_software_adapter(&gpu.adapter_info);
    println!(
        "[n6-spike] grid Adapter: {} ({:?}){}",
        gpu.adapter_info.name,
        gpu.adapter_info.backend,
        if soft { " SOFTWARE" } else { "" }
    );
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let ziel = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("n6-grid-ziel"),
        size: wgpu::Extent3d {
            width: BREITE,
            height: HOEHE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = ziel.create_view(&wgpu::TextureViewDescriptor::default());
    let namen: Vec<String> = (0..BILDER)
        .map(|i| format!("DSC_{:05}.NEF", i + 1))
        .collect();

    let mut p95_runs = Vec::new();
    let mut max_runs = Vec::new();
    let mut prep_runs = Vec::new();
    for lauf in 1..=runs {
        let mut renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            format,
            egui_wgpu::RendererOptions {
                dithering: false,
                ..Default::default()
            },
        );
        let ctx = egui::Context::default();
        lumen::setup_context(&ctx);
        let platzhalter = ctx.load_texture(
            "platzhalter",
            egui::ColorImage::filled([256, 192], Color32::from_gray(70)),
            TextureOptions::LINEAR,
        );
        let tex = platzhalter.id();
        let mut ui_ms = Vec::new();
        let mut tess_ms = Vec::new();
        let mut prep_ms = Vec::new();
        // Plausibilitaet: Dreiecke je Frame (Kacheln wirklich gezeichnet).
        let mut dreiecke = Vec::new();
        let mut offset = 0.0f32;
        for frame in 0..(AUFWAERM + FRAMES) {
            if frame >= AUFWAERM {
                offset += PX_JE_FRAME;
            }
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    vec2(BREITE as f32, HOEHE as f32),
                )),
                time: Some(frame as f64 / 60.0),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            };
            let t0 = Instant::now();
            let mut out = ctx.run_ui(input, |ui| raster(ui, offset, tex, &namen));
            let t1 = Instant::now();
            let shapes = std::mem::take(&mut out.shapes);
            let prims = ctx.tessellate(shapes, out.pixels_per_point);
            let t2 = Instant::now();

            for (id, delta) in &out.textures_delta.set {
                for d in delta {
                    renderer.update_texture(&gpu.device, &gpu.queue, *id, d);
                }
            }
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [BREITE, HOEHE],
                pixels_per_point: out.pixels_per_point,
            };
            let mut enc = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            let mut cmds =
                renderer.update_buffers(&gpu.device, &gpu.queue, &mut enc, &prims, &screen);
            {
                let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("n6-grid"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let mut pass = pass.forget_lifetime();
                renderer.render(&mut pass, &prims, &screen);
            }
            cmds.push(enc.finish());
            let sub = gpu.queue.submit(cmds);
            for id in &out.textures_delta.free {
                renderer.free_texture(id);
            }
            out.textures_delta.clear();
            let t3 = Instant::now();
            let _ = gpu.device.poll(wgpu::PollType::Wait {
                submission_index: Some(sub),
                timeout: Some(std::time::Duration::from_secs(5)),
            });
            if frame >= AUFWAERM {
                ui_ms.push((t2 - t0).as_secs_f64() * 1e3);
                tess_ms.push((t2 - t1).as_secs_f64() * 1e3);
                prep_ms.push((t3 - t2).as_secs_f64() * 1e3);
                let n: usize = prims
                    .iter()
                    .map(|p| match &p.primitive {
                        egui::epaint::Primitive::Mesh(m) => m.indices.len() / 3,
                        egui::epaint::Primitive::Callback(_) => 0,
                    })
                    .sum();
                dreiecke.push(n as f64);
            }
        }
        let p95 = quantile(&ui_ms, 0.95);
        println!(
            "[n6-spike] grid Lauf {lauf}: {} Frames, UI-CPU p95 {p95:.2} ms, max {:.2} ms, Mittel {:.2} ms (davon tessellate p95 {:.2} ms); Renderer-Vorbereitung p95 {:.2} ms; Scroll {offset:.0} px, Dreiecke je Frame Mittel {:.0}",
            ui_ms.len(),
            max(&ui_ms),
            mean(&ui_ms),
            quantile(&tess_ms, 0.95),
            quantile(&prep_ms, 0.95),
            mean(&dreiecke),
        );
        p95_runs.push(p95);
        max_runs.push(max(&ui_ms));
        prep_runs.push(quantile(&prep_ms, 0.95));
    }
    summary("grid_frame_p95_ms (G2-Schaetzung)", "ms", &p95_runs, false);
    summary("grid_frame_max_ms (G2b-Schaetzung)", "ms", &max_runs, false);
    summary(
        "renderer_prep_p95_ms (nicht im Gate)",
        "ms",
        &prep_runs,
        false,
    );
    Ok(())
}

/// Raster wie Spec „Raster“: Spalten = floor((Breite + Abstand) / (Kachel + Abstand)).
fn raster(ui: &mut egui::Ui, offset: f32, tex: egui::TextureId, namen: &[String]) {
    let breite = ui.available_width();
    let cols = (((breite + ABSTAND) / (KACHEL + ABSTAND)).floor() as usize).max(1);
    let zeilen = namen.len().div_ceil(cols);
    let bild_h = KACHEL * 3.0 / 4.0;
    ui.spacing_mut().item_spacing = vec2(ABSTAND, ABSTAND);
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .vertical_scroll_offset(offset)
        .show_rows(ui, bild_h + STEUER, zeilen, |ui, range| {
            for r in range {
                ui.horizontal(|ui| {
                    for c in 0..cols {
                        let i = r * cols + c;
                        if i >= namen.len() {
                            break;
                        }
                        kachel(ui, i, tex, &namen[i], bild_h);
                    }
                });
            }
        });
}

fn kachel(ui: &mut egui::Ui, i: usize, tex: egui::TextureId, name: &str, bild_h: f32) {
    ui.push_id(i, |ui| {
        ui.allocate_ui(vec2(KACHEL, bild_h + STEUER), |ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
            ui.vertical(|ui| {
                let (rect, _resp) = ui.allocate_exact_size(vec2(KACHEL, bild_h), Sense::click());
                let p = ui.painter();
                p.rect_filled(rect, 4.0, Color32::from_gray(30));
                // Bild 3:2 eingepasst in die 4:3-Flaeche.
                let bild = Rect::from_center_size(rect.center(), vec2(KACHEL, KACHEL * 2.0 / 3.0));
                p.image(
                    tex,
                    bild,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                if i % 7 == 0 {
                    let balken = Rect::from_min_size(
                        rect.left_bottom() - Vec2::new(0.0, 4.0),
                        vec2(KACHEL, 4.0),
                    );
                    p.rect_filled(balken, 0.0, Color32::from_rgb(200, 60, 60));
                }
                ui.add(egui::Label::new(name).truncate());
                ui.horizontal(|ui| {
                    for s in 1..=5u8 {
                        let farbe = if (i % 6) as u8 >= s {
                            Color32::from_rgb(240, 200, 60)
                        } else {
                            Color32::from_gray(110)
                        };
                        ui.add(
                            egui::Button::new(egui::RichText::new("★").color(farbe))
                                .small()
                                .frame(false),
                        );
                    }
                    ui.add(egui::Button::new("⚑").small().frame(false));
                    ui.add(egui::Button::new("✖").small().frame(false));
                    ui.add(egui::Button::new("●").small().frame(false));
                });
            });
        });
    });
}
