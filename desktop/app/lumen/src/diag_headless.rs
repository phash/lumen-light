//! `LUMEN_DIAG=library` ohne Fenster (Plan N6 Task 21, Builder-Ruling 16).
//!
//! testbox hat kein Display; `diag_headless` treibt die echte `LumenApp`
//! darum selbst: `egui::Context::run_ui` (darin `logic()` und `ui()` wie
//! eframe) + `tessellate`, `egui_wgpu::Renderer` zeichnet in eine
//! Offscreen-Textur 1600 x 1000 auf `Gpu::headless()` (dasselbe Geraet fuer
//! `ThumbRenderer` und `Developer`), dpr 1, Kachel 200 (Standard), Frames im
//! 60-Hz-Takt. Gemessen je Phase (`LUMEN_DIAG_PHASE`):
//!
//! - `open5k`/`open10k`: `Catalog::open` bis zum ersten Frame, in dem alle
//!   sichtbaren Kacheln ihr Vorschaubild zeigen (G1/G1b), Prozessstart bis
//!   dahin (G1c, `LUMEN_DIAG_SPAWN_MS`).
//! - `grid`: danach 3 000 px/s (50 px je Frame) bis zum Ende der Liste;
//!   CPU-Zeit `logic()+ui()+tessellate` je Frame (G2/G2b), Kachel sichtbar
//!   ohne Textur bis Textur (G3b, warmer Cache). Danach Spruenge (Anfang,
//!   10 Spruenge, Ende) ausserhalb von Vorlauf und Textur-LRU, damit
//!   sichtbare Kacheln echt auf Cache-Treffer warten (G3b, Manuel
//!   2026-12-10, B); Sprung-Frames zaehlen nicht zu G2/G2b.
//! - `cold`: Kacheln ohne Cache-Eintrag (RAW) bis zur eingebetteten Vorschau
//!   (G3); erster Bildschirm und 5 weitere, je nachdem der vorige fertig ist.
//! - `empty`: leere App.
//!
//! Jede Phase misst `VmRSS` nach 200 Frames (G10). Ergebnis
//! `lumen-diag.json` im aktuellen Ordner; die Diagnose schreibt keine
//! Einstellungen (`settings_path: None`; Phase `cold` mit eigener Datei,
//! Sortierung nach Namen).

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::mutex::RwLock;
use egui::{Pos2, Rect, ViewportCommand, ViewportId, vec2};
use lumen_gpu::Gpu;

use crate::app::{AppDeps, LumenApp};
use crate::catalog_bridge::CatalogPort;
use crate::clock::{Clock, SystemClock};
use crate::diag::{
    ENV_DIAG_SPAWN_MS, LibraryDiag, LibraryDiagJson, LibraryPhase, RequestProbe, TileProbe,
    g3b_ergebnis, p95_of_ms, rss_mb, write_library_json,
};
use crate::render::WgpuRenderer;

/// Fenstergroesse der Messung (Spec G1: 1600 x 1000 logische px, dpr 1).
pub const SIZE: [u32; 2] = [1600, 1000];
/// Frame-Takt (60 Hz).
pub const FRAME: Duration = Duration::from_micros(16_667);
/// Scrollen 3 000 px/s bei 60 Hz.
pub const SCROLL_PX_PER_FRAME: f32 = 50.0;
/// RSS nach so vielen Frames (G10).
pub const RSS_FRAMES: u32 = 200;
/// `cold`: weitere Bildschirme nach dem ersten.
pub const COLD_SCREENS: u32 = 5;
/// G3b-Spruenge nach dem Durchscrollen (ohne Anfang und Ende).
pub const SPRUENGE: usize = 10;
/// Mindestabstand zweier Sprungziele in Bildschirmen (Vorlauf = je ein
/// Bildschirm ueber und unter dem sichtbaren).
pub const SPRUNG_MIN_SCREENS: f32 = 3.0;
/// Hoechstens so lange auf vollstaendig gezeichnete Kacheln warten.
const OPEN_TIMEOUT: Duration = Duration::from_secs(60);
const SCREEN_TIMEOUT: Duration = Duration::from_secs(15);
/// Obergrenze fuer das Durchscrollen (10 000 Bilder ~ 100 s).
const SCROLL_TIMEOUT: Duration = Duration::from_secs(300);
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Ergebnis eines Frames.
pub struct FrameOut {
    /// CPU `raw_input_hook` + `logic()` + `ui()` + `tessellate`.
    pub cpu: Duration,
    /// Anteile von `cpu`: `logic()`, `ui()`, `tessellate` (Diagnose
    /// `ui_cpu`, Optimierungsrunde N7 Task 16).
    pub cpu_parts: [Duration; 3],
    pub accesskit: Option<egui::accesskit::TreeUpdate>,
    /// Die App hat `ViewportCommand::Close` gesendet.
    pub close: bool,
}

/// Fensterloser egui-Lauf mit wgpu-Zeichnen in eine Offscreen-Textur.
pub struct Offscreen {
    gpu: Arc<Gpu>,
    egui: Arc<RwLock<egui_wgpu::Renderer>>,
    view: wgpu::TextureView,
    size: [u32; 2],
    ctx: egui::Context,
    frame: eframe::Frame,
    start: Instant,
    /// Eingabe fuer den naechsten Frame (N7 Task 16: Ziehen im Zoom).
    events: Vec<egui::Event>,
}

impl Offscreen {
    pub fn new(gpu: Arc<Gpu>, size: [u32; 2]) -> Offscreen {
        let ziel = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lumen-diag-offscreen"),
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
        });
        let view = ziel.create_view(&wgpu::TextureViewDescriptor::default());
        let egui = Arc::new(RwLock::new(egui_wgpu::Renderer::new(
            &gpu.device,
            FORMAT,
            egui_wgpu::RendererOptions {
                dithering: false,
                ..Default::default()
            },
        )));
        Offscreen {
            gpu,
            egui,
            view,
            size,
            ctx: egui::Context::default(),
            frame: eframe::Frame::_new_kittest(),
            start: Instant::now(),
            events: Vec::new(),
        }
    }

    pub fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// Renderer der App auf diesem Geraet und diesem egui-Renderer.
    pub fn renderer(&self) -> WgpuRenderer {
        WgpuRenderer::new(Arc::clone(&self.gpu), Arc::clone(&self.egui))
    }

    /// Eingabe-Ereignisse fuer den naechsten Frame.
    pub fn push_events(&mut self, ev: impl IntoIterator<Item = egui::Event>) {
        self.events.extend(ev);
    }

    /// Geraet der Offscreen-Ausgabe.
    pub fn gpu(&self) -> &Arc<Gpu> {
        &self.gpu
    }

    /// `CreationContext` ohne Fenster (wie egui_kittest).
    pub fn creation_context(&self) -> eframe::CreationContext<'static> {
        eframe::CreationContext::_new_kittest(self.ctx.clone())
    }

    /// Ein Frame: Eingabe, `logic()` + `ui()` (wie eframe), `tessellate`,
    /// zeichnen, auf die GPU warten (Warten zaehlt nicht zur CPU-Zeit).
    pub fn frame(&mut self, app: &mut dyn eframe::App) -> Result<FrameOut, String> {
        let [w, h] = self.size;
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32))),
            time: Some(self.start.elapsed().as_secs_f64()),
            predicted_dt: FRAME.as_secs_f32(),
            focused: true,
            events: std::mem::take(&mut self.events),
            ..Default::default()
        };
        let ctx = self.ctx.clone();
        let frame = &mut self.frame;
        let t0 = Instant::now();
        app.raw_input_hook(&ctx, &mut raw);
        let mut t_logic = Duration::ZERO;
        let mut t_ui = Duration::ZERO;
        let mut out = ctx.run_ui(raw, |ui| {
            let t = Instant::now();
            app.logic(ui.ctx(), frame);
            t_logic += t.elapsed();
            let t = Instant::now();
            app.ui(ui, frame);
            t_ui += t.elapsed();
        });
        let t = Instant::now();
        let shapes = std::mem::take(&mut out.shapes);
        let prims = ctx.tessellate(shapes, out.pixels_per_point);
        let t_tess = t.elapsed();
        let cpu = t0.elapsed();

        let gpu = &self.gpu;
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: out.pixels_per_point,
        };
        let sub = {
            let mut r = self.egui.write();
            deltas_setzen(&mut r, gpu, &mut out.textures_delta);
            let mut enc = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("lumen-diag-offscreen"),
                });
            let mut cmds = r.update_buffers(&gpu.device, &gpu.queue, &mut enc, &prims, &screen);
            {
                let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("lumen-diag-offscreen"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.view,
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
                r.render(&mut pass, &prims, &screen);
            }
            cmds.push(enc.finish());
            let sub = gpu.queue.submit(cmds);
            deltas_freigeben(&mut r, &mut out.textures_delta);
            sub
        };
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(sub),
                timeout: Some(Duration::from_secs(5)),
            })
            .map_err(|e| e.to_string())?;
        let close = out
            .viewport_output
            .get(&ViewportId::ROOT)
            .is_some_and(|v| v.commands.contains(&ViewportCommand::Close));
        Ok(FrameOut {
            cpu,
            cpu_parts: [t_logic, t_ui, t_tess],
            accesskit: out.platform_output.accesskit_update.take(),
            close,
        })
    }
}

/// Neue/geaenderte Texturen vor dem Zeichnen anwenden und aus `d` nehmen.
/// `TexturesDelta` prueft beim Drop (`debug_assert`), dass nichts
/// unangewendet bleibt; Debug-Bauten (Windows-VM) paniken sonst mit
/// „Dropped TexturesDelta with 1 unapplied deltas“.
fn deltas_setzen(r: &mut egui_wgpu::Renderer, gpu: &Gpu, d: &mut egui::TexturesDelta) {
    for (id, deltas) in &d.set {
        for delta in deltas {
            r.update_texture(&gpu.device, &gpu.queue, *id, delta);
        }
    }
    d.set.clear();
}

/// Freizugebende Texturen nach dem Zeichnen freigeben und aus `d` nehmen.
fn deltas_freigeben(r: &mut egui_wgpu::Renderer, d: &mut egui::TexturesDelta) {
    for id in &d.free {
        r.free_texture(id);
    }
    d.free.clear();
}

/// Sichtbare Kacheln mit „hat Textur“; `nur_raw` laesst Kacheln ohne Zeile
/// und Nicht-RAW-Dateien weg (G3 misst RAW-Kacheln).
fn kacheln<R: crate::render::Renderer>(app: &LumenApp<R>, nur_raw: bool) -> Vec<(i64, bool)> {
    let lib = app.library();
    lib.visible()
        .iter()
        .filter(|id| !nur_raw || lib.rows.peek(**id).is_some_and(|r| ist_raw(&r.file_name)))
        .map(|id| (id.0, lib.textures.get(*id).is_some()))
        .collect()
}

/// G3b: wartende Bilder (angefordert ohne Textur oder sichtbar ohne
/// Textur, `sichtbar` aus `kacheln`) und Bilder mit Textur. Eine sichtbare
/// Kachel wird erst im naechsten `logic()` angefordert; ihre Wartezeit
/// beginnt mit dem Sichtbarwerden.
fn anforderungen<R: crate::render::Renderer>(
    app: &LumenApp<R>,
    sichtbar: &[(i64, bool)],
) -> (Vec<i64>, Vec<i64>) {
    let lib = app.library();
    let mut wartend: Vec<i64> = lib.loading_ids().map(|id| id.0).collect();
    wartend.extend(sichtbar.iter().filter(|(_, t)| !*t).map(|(id, _)| *id));
    (wartend, lib.textures.ids().map(|id| id.0).collect())
}

/// G3b-Sprungziele (Scroll-Offsets, Manuel 2026-12-10, B): Anfang, dann
/// `SPRUENGE` Ziele, dann Ende. `ende` = groesster Offset, `view_h` =
/// Bildschirmhoehe, `lru_h` = Hoehe des Bereichs am Ende der Liste, den die
/// Textur-LRU nach dem Durchscrollen noch haelt. Die mittleren Ziele liegen
/// gleichmaessig zwischen 3 Bildschirmen und dem Beginn dieses Bereichs
/// (ihr sichtbarer Teil ausserhalb), je zwei mindestens
/// `SPRUNG_MIN_SCREENS` auseinander (kein Ziel im Vorlauf eines anderen)
/// und abwechselnd vorn/hinten angesprungen (aufeinanderfolgende weit
/// auseinander). Zu kurze Liste = Fehler statt weniger Messwerte.
fn sprung_ziele(ende: f32, view_h: f32, lru_h: f32) -> Result<Vec<f32>, String> {
    let min = SPRUNG_MIN_SCREENS * view_h;
    let lo = min;
    let hi = ende - (lru_h + view_h).max(min);
    let schritt = (hi - lo) / (SPRUENGE - 1) as f32;
    let passt = view_h > 0.0 && ende.is_finite() && lru_h.is_finite() && schritt >= min;
    if !passt {
        return Err(format!(
            "Liste zu kurz fuer {SPRUENGE} G3b-Spruenge ausserhalb von Vorlauf und Textur-LRU (Ende {ende:.0} px, Bildschirm {view_h:.0} px, LRU {lru_h:.0} px)"
        ));
    }
    // Reihenfolge 0, 5, 1, 6, …: aufeinanderfolgende Ziele >= 4 Schritte
    // auseinander.
    let halb = SPRUENGE / 2;
    let mut z = vec![0.0];
    z.extend((0..SPRUENGE).map(|i| {
        let k = if i % 2 == 0 { i / 2 } else { halb + i / 2 };
        (lo + k as f32 * schritt).min(hi)
    }));
    z.push(ende);
    Ok(z)
}

/// RAW nach Endung (Bench-Korpus: alles ausser JPEG/PNG/TIFF).
fn ist_raw(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ![".jpg", ".jpeg", ".png", ".tif", ".tiff"]
        .iter()
        .any(|e| n.ends_with(e))
}

fn unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

/// Messlauf einer Phase, siehe Modulkommentar.
struct Lauf<R: crate::render::Renderer> {
    off: Offscreen,
    app: LumenApp<R>,
    frames: u32,
    rss: Option<f64>,
    t_open: Instant,
    main_start: Instant,
    spawn_ms: Option<u128>,
}

impl<R: crate::render::Renderer> Lauf<R> {
    /// Ein Frame im 60-Hz-Takt; RSS nach `RSS_FRAMES`.
    fn schritt(&mut self) -> Result<FrameOut, String> {
        let t = Instant::now();
        let out = self.off.frame(&mut self.app)?;
        self.frames += 1;
        if self.frames == RSS_FRAMES {
            self.rss = rss_mb();
        }
        if let Some(rest) = FRAME.checked_sub(t.elapsed()) {
            std::thread::sleep(rest);
        }
        Ok(out)
    }

    /// Bis alle sichtbaren Kacheln eine Textur haben: (G1-Zeit, G1c-Zeit).
    fn bis_gezeichnet(&mut self) -> Result<Option<(f64, f64)>, String> {
        let bis = Instant::now() + OPEN_TIMEOUT;
        while Instant::now() < bis {
            self.schritt()?;
            let k = kacheln(&self.app, false);
            if self.app.library().loaded() && !k.is_empty() && k.iter().all(|(_, t)| *t) {
                let open = self.t_open.elapsed().as_secs_f64() * 1_000.0;
                let start = match self.spawn_ms {
                    Some(s) => unix_ms().saturating_sub(s) as f64,
                    None => self.main_start.elapsed().as_secs_f64() * 1_000.0,
                };
                return Ok(Some((open, start)));
            }
        }
        eprintln!("[diag library] Kacheln nach {OPEN_TIMEOUT:?} nicht gezeichnet");
        Ok(None)
    }

    fn bis_rss(&mut self) -> Result<(), String> {
        while self.frames < RSS_FRAMES {
            self.schritt()?;
        }
        Ok(())
    }
}

/// `LUMEN_DIAG=library`: eine Phase messen, `lumen-diag.json` schreiben.
/// `main_start` = Beginn von `main` (Rueckfall fuer G1c).
pub fn run(diag: LibraryDiag, main_start: Instant) -> ExitCode {
    match messen(&diag, main_start) {
        Ok(j) => {
            eprintln!(
                "[diag library] {}: open {:?} ms, start {:?} ms, grid p95 {:?} / max {:?} ms, sichtbar p95 {:?} ms ({}), Cache p95 {:?} ms ({}), RSS {:?} MB, {} Bilder, {} Frames",
                j.phase,
                j.catalog_open_ms,
                j.app_start_ms,
                j.grid_frame_p95_ms,
                j.grid_frame_max_ms,
                j.thumb_visible_p95_ms,
                j.samples_visible,
                j.thumb_cached_p95_ms,
                j.samples_cached,
                j.rss_mb,
                j.images,
                j.frames
            );
            match write_library_json(&diag.out, &j) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("[diag library] {}: {e}", diag.out.display());
                    ExitCode::FAILURE
                }
            }
        }
        Err(e) => {
            eprintln!("[diag library] FEHLER {e}");
            ExitCode::FAILURE
        }
    }
}

fn messen(diag: &LibraryDiag, main_start: Instant) -> Result<LibraryDiagJson, String> {
    let gpu = Arc::new(Gpu::headless().map_err(|e| format!("kein GPU-Geraet: {e}"))?);
    let adapter = gpu.adapter_summary();
    let off = Offscreen::new(Arc::clone(&gpu), SIZE);
    let renderer = off.renderer();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let registry = Arc::new(lumen_raw::DecoderRegistry::with_builtin());
    let paths = lumen_catalog::CatalogPaths {
        data_dir: lumen_sidecar::app_dirs::data_dir().ok_or("kein Datenordner")?,
        cache_dir: lumen_sidecar::app_dirs::cache_dir().ok_or("kein Cache-Ordner")?,
    };
    let rctx = off.ctx().clone();
    let notify: lumen_raw::Notify = Arc::new(move || rctx.request_repaint());
    // G1 zaehlt ab hier: wgpu-Start und Pipeline-Bau (`WgpuRenderer::new`)
    // liegen davor (A73).
    let settings_path = cold_settings(diag.phase)?;
    let t_open = Instant::now();
    let catalog = lumen_catalog::Catalog::open(paths, notify);
    let thumbs = crate::thumb_deps(&renderer, &clock, &registry, off.ctx(), true);
    let deps = AppDeps {
        renderer,
        clock,
        registry,
        data_dir: lumen_sidecar::app_dirs::data_dir(),
        roots: None,
        settings_path,
        start: crate::cli::Args::default(),
        proxy_edge_override: None,
        open_tweak: None,
        restart_spawner: None,
        file_dialog: None,
        restarted: None,
        restart_at: None,
        restart_view: Default::default(),
        diag: None,
        catalog: Some(Box::new(catalog) as Box<dyn CatalogPort>),
        catalog_opener: None,
        volumes: None,
        reveal: None,
        thumbs: Some(thumbs),
        export: None,
        sharp: None,
        loupe_open: None,
        net: None,
        browser: None,
    };
    let cc = off.creation_context();
    let app = LumenApp::new(&cc, deps);
    let spawn_ms = std::env::var(ENV_DIAG_SPAWN_MS)
        .ok()
        .and_then(|v| v.trim().parse::<u128>().ok());
    let mut l = Lauf {
        off,
        app,
        frames: 0,
        rss: None,
        t_open,
        main_start,
        spawn_ms,
    };
    let mut j = LibraryDiagJson {
        phase: diag.phase.name().to_owned(),
        catalog_open_ms: None,
        app_start_ms: None,
        grid_frame_p95_ms: None,
        grid_frame_max_ms: None,
        thumb_visible_p95_ms: None,
        thumb_cached_p95_ms: None,
        rss_mb: None,
        images: 0,
        frames: 0,
        samples_visible: 0,
        samples_cached: 0,
        prefetched_visible: 0,
        jumps: 0,
        samples_cached_jumps: 0,
        g3b_error: None,
        g3_error: None,
        adapter: adapter.name.clone(),
        device_type: format!("{:?}", adapter.device_type),
        software: adapter.software || adapter.device_type == wgpu::DeviceType::Cpu,
    };
    match diag.phase {
        LibraryPhase::Open5k | LibraryPhase::Open10k => {
            if let Some((open, start)) = l.bis_gezeichnet()? {
                j.catalog_open_ms = Some(open);
                j.app_start_ms = Some(start);
            }
        }
        LibraryPhase::Empty => {}
        LibraryPhase::Grid => grid(&mut l, &mut j)?,
        LibraryPhase::Cold => cold(&mut l, &mut j)?,
    }
    l.bis_rss()?;
    j.rss_mb = l.rss;
    j.images = l.app.library().ids().len();
    j.frames = l.frames;
    eframe::App::on_exit(&mut l.app);
    Ok(j)
}

/// Phase `cold`: Sortierung nach Namen (Ordner gemischt, 11 von 12 Kacheln
/// RAW). Nach Aufnahmezeit stuenden die JPEGs ohne EXIF-Datum (Dateizeit =
/// juengste) auf den ersten Bildschirmen und G3 saehe keine RAW-Kachel.
/// Einstellungen in `LUMEN_CONFIG_DIR` (Bench: Scratch-Ordner je Phase);
/// andere Phasen laufen mit Standard-Einstellungen ohne Datei.
fn cold_settings(phase: LibraryPhase) -> Result<Option<std::path::PathBuf>, String> {
    if phase != LibraryPhase::Cold {
        return Ok(None);
    }
    let path = crate::settings::Settings::default_path().ok_or("kein Konfigurationsordner")?;
    let mut s = crate::settings::Settings::default();
    s.library.filter.sort = lumen_core::library::filter::ImageSort::NameAsc;
    // Phase `cold` hat echte Einstellungen: die Einfuehrung darf die
    // Messung nicht ueberdecken (N10).
    s.onboarding.done = true;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(&path, s.to_toml()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(path))
}

/// G2/G2b/G3b: nach dem ersten vollstaendigen Bildschirm 3 000 px/s bis
/// zum Ende der Liste. G3b = `RequestProbe` (Anforderung einer sichtbaren
/// Kachel bis Textur, Vorlauf zaehlt nicht; Manuel 2026-12-09, 2A);
/// `TileProbe` zaehlt nur zur Einordnung, wie viele Kacheln
/// beim Sichtbarwerden schon fertig waren. Danach `spruenge` (G3b = B).
fn grid<R: crate::render::Renderer>(
    l: &mut Lauf<R>,
    j: &mut LibraryDiagJson,
) -> Result<(), String> {
    l.bis_gezeichnet()?
        .ok_or("erster Bildschirm nicht gezeichnet")?;
    let layout = l.app.library().layout().ok_or("kein Raster-Layout")?;
    let n = l.app.library().ids().len();
    let zeilen = n.div_ceil(layout.cols.max(1));
    let ende = (zeilen as f32 * layout.row_h - layout.view_h).max(0.0);
    let mut probe = TileProbe::default();
    probe.skip(&kacheln(&l.app, false));
    let mut anf = RequestProbe::default();
    {
        let (laden, textur) = anforderungen(&l.app, &kacheln(&l.app, false));
        anf.start(&laden, &textur);
    }
    let mut cpu = Vec::new();
    let mut offset = l.app.library().scroll_offset();
    let bis = Instant::now() + SCROLL_TIMEOUT;
    let t0 = Instant::now();
    while offset < ende && Instant::now() < bis {
        offset = (offset + SCROLL_PX_PER_FRAME).min(ende);
        // Fortlaufend wie Mausrad/Rollbalken: ohne Sprung-Vorabanforderung
        // (die gilt nur fuer Spruenge, unten in `spruenge`).
        l.app.library_scroll_continuous(offset);
        let out = l.schritt()?;
        cpu.push(out.cpu.as_secs_f64() * 1_000.0);
        let now = t0.elapsed().as_millis() as u64;
        let k = kacheln(&l.app, false);
        probe.frame(now, &k);
        let (laden, textur) = anforderungen(&l.app, &k);
        let sichtbar: Vec<i64> = k.iter().map(|(id, _)| *id).collect();
        anf.frame(now, &laden, &textur, &sichtbar);
    }
    if offset < ende {
        eprintln!(
            "[diag library] Scrollen nach {SCROLL_TIMEOUT:?} bei {offset:.0} von {ende:.0} px abgebrochen"
        );
    }
    j.grid_frame_p95_ms = p95_of_ms(&cpu);
    j.grid_frame_max_ms = cpu.iter().copied().reduce(f64::max);
    let s = anf.samples_ms();
    let mut hist = std::collections::BTreeMap::<u64, usize>::new();
    for v in &s {
        *hist.entry(*v as u64).or_insert(0) += 1;
    }
    eprintln!(
        "[diag library] G3b sichtbar wartend bis Textur (ms: Anzahl) {hist:?}, Vorlauf fertig vor dem Sichtbarwerden (nicht gezaehlt) {}",
        anf.prefetched()
    );
    let w = probe.samples_ms();
    eprintln!(
        "[diag library] beim Sichtbarwerden schon mit Textur {}, ohne Textur {} (p95 Wartezeit {:?} ms)",
        probe.prefetched(),
        w.len(),
        p95_of_ms(&w)
    );
    j.prefetched_visible = probe.prefetched();
    // G3b = B (Manuel 2026-12-10): Spruenge, eigene Probe; G2/G2b oben
    // bleiben reine Scroll-Frames.
    // Ende = tatsaechlicher groesster Offset nach dem Scrollen (der
    // ScrollArea-Rand liegt eine Luecke vor `zeilen * row_h - view_h`).
    let ende_ist = l.app.library().scroll_offset();
    let (sprung_s, fehler) = spruenge(l, j, layout, ende_ist, t0)?;
    let mut alle = s;
    alle.extend_from_slice(&sprung_s);
    j.samples_cached = alle.len();
    j.samples_cached_jumps = sprung_s.len();
    match (g3b_ergebnis(&alle, j.jumps), fehler) {
        (Ok(p95), None) => j.thumb_cached_p95_ms = Some(p95),
        (Ok(_), Some(e)) | (Err(e), _) => {
            eprintln!("[diag library] FEHLER {e}");
            j.thumb_cached_p95_ms = None;
            j.g3b_error = Some(e);
        }
    }
    Ok(())
}

/// G3b-Spruenge nach dem Durchscrollen (Manuel 2026-12-10, B): Anfang,
/// `SPRUENGE` Ziele ausserhalb von Vorlauf und Textur-LRU, Ende; nach jedem
/// Sprung Frames, bis alle sichtbaren Kacheln ihre Textur haben. Gemessen
/// mit eigener `RequestProbe` (sichtbar wartend bis Textur). Ergebnis:
/// Messwerte und ggf. ein Fehler (Liste zu kurz, Kacheln nach einem Sprung
/// ohne Textur).
fn spruenge<R: crate::render::Renderer>(
    l: &mut Lauf<R>,
    j: &mut LibraryDiagJson,
    layout: crate::library::state::GridLayout,
    ende: f32,
    t0: Instant,
) -> Result<(Vec<f64>, Option<String>), String> {
    // Bereich, den die Textur-LRU nach dem Scrollen haelt: ab der Zeile
    // der fruehesten Kachel mit Textur.
    let lru_h = {
        let lib = l.app.library();
        let mit: std::collections::HashSet<i64> = lib.textures.ids().map(|id| id.0).collect();
        let erste = lib.ids().iter().position(|id| mit.contains(&id.0));
        let cols = layout.cols.max(1);
        erste.map_or(0.0, |i| {
            (ende + layout.view_h - (i / cols) as f32 * layout.row_h).max(0.0)
        })
    };
    let ziele = match sprung_ziele(ende, layout.view_h, lru_h) {
        Ok(z) => z,
        Err(e) => return Ok((Vec::new(), Some(e))),
    };
    j.jumps = ziele.len();
    let mut anf = RequestProbe::default();
    {
        let (laden, textur) = anforderungen(&l.app, &kacheln(&l.app, false));
        anf.start(&laden, &textur);
    }
    let mut haenger = Vec::new();
    for (i, ziel) in ziele.iter().enumerate() {
        l.app.library_scroll_to(*ziel);
        let bis = Instant::now() + SCREEN_TIMEOUT;
        let mut gelandet: Option<(usize, usize)> = None;
        loop {
            l.schritt()?;
            let now = t0.elapsed().as_millis() as u64;
            let k = kacheln(&l.app, false);
            let (laden, textur) = anforderungen(&l.app, &k);
            let sichtbar: Vec<i64> = k.iter().map(|(id, _)| *id).collect();
            anf.frame(now, &laden, &textur, &sichtbar);
            // Der Sprung wirkt im ersten Frame danach (`ui()` uebernimmt den
            // Offset, die ScrollArea klemmt ihn an ihren Rand).
            let da = !k.is_empty();
            if da && gelandet.is_none() {
                gelandet = Some((k.iter().filter(|(_, t)| *t).count(), k.len()));
            }
            if da && l.app.library().loaded() && k.iter().all(|(_, t)| *t) {
                break;
            }
            if Instant::now() >= bis {
                let lib = l.app.library();
                let unterwegs: std::collections::HashSet<i64> =
                    lib.loading_ids().map(|id| id.0).collect();
                let ohne: Vec<i64> = k.iter().filter(|(_, t)| !*t).map(|(id, _)| *id).collect();
                haenger.push(format!(
                    "Sprung {i} auf {ziel:.0} px (Offset {:.0}): {} von {} Kacheln nach {SCREEN_TIMEOUT:?} ohne Textur, davon {} angefordert, {} ohne Vorschaubild, Upload-Warteschlange {}",
                    lib.scroll_offset(),
                    ohne.len(),
                    k.len(),
                    ohne.iter().filter(|id| unterwegs.contains(id)).count(),
                    ohne.iter()
                        .filter(|id| lib.no_thumb(lumen_catalog::ImageId(**id)))
                        .count(),
                    lib.textures.queued()
                ));
                break;
            }
        }
        let (schon, n) = gelandet.unwrap_or((0, 0));
        eprintln!(
            "[diag library] G3b Sprung {i} auf {ziel:.0} px: {schon} von {n} sichtbaren Kacheln schon mit Textur"
        );
    }
    let s = anf.samples_ms();
    let mut hist = std::collections::BTreeMap::<u64, usize>::new();
    for v in &s {
        *hist.entry(*v as u64).or_insert(0) += 1;
    }
    eprintln!(
        "[diag library] G3b Spruenge ({}, LRU nach dem Scrollen {lru_h:.0} px von {ende:.0} px): sichtbar wartend bis Textur (ms: Anzahl) {hist:?}, p95 {:?} ms, schon fertig {}",
        ziele.len(),
        p95_of_ms(&s),
        anf.prefetched()
    );
    let fehler = (!haenger.is_empty()).then(|| format!("G3b: {}", haenger.join("; ")));
    Ok((s, fehler))
}

/// G3: RAW-Kacheln ohne Cache-Eintrag bis zur eingebetteten Vorschau; der
/// erste Bildschirm, dann `COLD_SCREENS` weitere, je ein Bildschirm weiter,
/// sobald alle sichtbaren RAW-Kacheln fertig sind.
fn cold<R: crate::render::Renderer>(
    l: &mut Lauf<R>,
    j: &mut LibraryDiagJson,
) -> Result<(), String> {
    let mut probe = TileProbe::default();
    let t0 = Instant::now();
    for bildschirm in 0..=COLD_SCREENS {
        if bildschirm > 0 {
            let layout = l.app.library().layout().ok_or("kein Raster-Layout")?;
            let ziel = l.app.library().scroll_offset() + layout.view_h;
            // Ohne Sprung-Vorabanforderung (Review Task 23): G3 misst den
            // Weg von Mausrad/Rollbalken, die in egui keine Anforderung
            // vorab stellen; Bild-ab-Taste waere hoechstens einen Frame
            // schneller.
            l.app.library_scroll_continuous(ziel);
        }
        let bis = Instant::now() + SCREEN_TIMEOUT;
        loop {
            l.schritt()?;
            let k = kacheln(&l.app, true);
            probe.frame(t0.elapsed().as_millis() as u64, &k);
            if l.app.library().loaded() && probe.all_textured(&k) {
                break;
            }
            if Instant::now() >= bis {
                // Wartende Kacheln zensiert zaehlen (EB-3), sonst fehlten sie
                // im p95 und G3 waere falsch gruen.
                probe.timeout(t0.elapsed().as_millis() as u64);
                eprintln!(
                    "[diag library] Bildschirm {bildschirm}: Kacheln nach {SCREEN_TIMEOUT:?} ohne Vorschau ({} von {} RAW-Kacheln mit Textur, {} sichtbar, geladen {})",
                    k.iter().filter(|(_, t)| *t).count(),
                    k.len(),
                    l.app.library().visible().len(),
                    l.app.library().loaded()
                );
                break;
            }
        }
    }
    let s = probe.samples_ms();
    eprintln!("[diag library] G3 Wartezeiten je Kachel (ms, Reihenfolge des Fertigwerdens) {s:?}");
    eprintln!(
        "[diag library] G3: {} RAW-Kacheln ohne Textur gemessen, {} beim Sichtbarwerden schon mit Textur (nicht gezaehlt)",
        s.len(),
        probe.prefetched()
    );
    j.samples_visible = s.len();
    j.thumb_visible_p95_ms = p95_of_ms(&s);
    j.prefetched_visible = probe.prefetched();
    if probe.hung() > 0 {
        j.g3_error = Some(format!(
            "G3: {} Kacheln nach {SCREEN_TIMEOUT:?} ohne Vorschaubild (zensiert gezaehlt)",
            probe.hung()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use lumen_gpu::Gpu;

    use super::*;
    use crate::app::{AppDeps, LumenApp};
    use crate::catalog_bridge::CatalogPort;
    use crate::clock::SystemClock;

    /// G3b-Spruenge (Manuel 2026-12-10, B): Anfang, 10 Spruenge, Ende; je
    /// zwei Ziele (auch nicht aufeinanderfolgende) liegen >= 3 Bildschirme
    /// auseinander, damit kein Ziel im Vorlauf eines anderen liegt; die 10
    /// mittleren liegen vor dem Bereich, den die Textur-LRU nach dem
    /// Durchscrollen noch haelt, und mindestens 3 Bildschirme hinter dem
    /// Anfang.
    #[test]
    fn sprungziele_ausserhalb_vorlauf_und_lru() {
        let (ende, vh, lru) = (256_000.0_f32, 1_000.0_f32, 65_000.0_f32);
        let z = sprung_ziele(ende, vh, lru).expect("Ziele");
        assert_eq!(z.len(), SPRUENGE + 2, "{z:?}");
        assert_eq!(z[0], 0.0, "Anfang zuerst");
        assert_eq!(*z.last().unwrap(), ende, "Ende zuletzt");
        for (i, a) in z.iter().enumerate() {
            for b in &z[i + 1..] {
                assert!(
                    (a - b).abs() >= SPRUNG_MIN_SCREENS * vh,
                    "{a} und {b} zu nah: {z:?}"
                );
            }
        }
        for m in &z[1..=SPRUENGE] {
            assert!(*m >= SPRUNG_MIN_SCREENS * vh, "{m} im Vorlauf des Anfangs");
            assert!(*m + vh <= ende - lru, "{m} in der Textur-LRU des Scrollens");
        }
        // Aufeinanderfolgende Spruenge weit auseinander (nicht nur 3
        // Bildschirme): kein Ziel liegt im Vorlauf des vorigen.
        for w in z.windows(2) {
            assert!((w[1] - w[0]).abs() >= SPRUNG_MIN_SCREENS * vh, "{w:?}");
        }
    }

    /// Zu kurze Liste fuer 10 getrennte Spruenge ausserhalb der LRU: Fehler
    /// statt still weniger (oder keiner) Messwerte.
    #[test]
    fn sprungziele_kurze_liste_ist_fehler() {
        let e = sprung_ziele(40_000.0, 1_000.0, 20_000.0).unwrap_err();
        assert!(e.contains("zu kurz"), "{e}");
        assert!(sprung_ziele(0.0, 1_000.0, 0.0).is_err());
    }

    /// Nach Setzen und Freigeben ist das `TexturesDelta` leer: sein Drop
    /// paniket in Debug-Bauten sonst (WARP-Lauf Task 22, Befund 6).
    #[test]
    fn textur_deltas_nach_frame_leer() {
        let gpu = Gpu::headless().expect("GPU-Adapter");
        let mut r = egui_wgpu::Renderer::new(&gpu.device, FORMAT, Default::default());
        let id = egui::TextureId::Managed(7);
        let mut d = egui::TexturesDelta::default();
        d.set.insert(
            id,
            [egui::epaint::ImageDelta::full(
                egui::ColorImage::filled([2, 2], egui::Color32::RED),
                egui::TextureOptions::LINEAR,
            )]
            .into_iter()
            .collect(),
        );
        d.free.insert(egui::TextureId::Managed(8));
        deltas_setzen(&mut r, &gpu, &mut d);
        assert!(d.set.is_empty(), "set nach dem Setzen: {d:?}");
        assert_eq!(d.free.len(), 1, "free erst nach dem Zeichnen");
        deltas_freigeben(&mut r, &mut d);
        assert!(d.is_empty(), "{d:?}");
        assert!(r.texture(&id).is_some());
    }

    /// Ein Frame auf `Gpu::headless()` ohne Fenster und ohne Display-
    /// Variable: die echte App zeichnet die Bibliothek in eine Offscreen-
    /// Textur, der AccessKit-Baum enthaelt das Raster `image-grid`.
    #[test]
    fn offscreen_frame_ohne_fenster() {
        let d = std::env::temp_dir().join(format!("lumen-headless-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let fotos = d.join("fotos");
        std::fs::create_dir_all(&fotos).unwrap();
        for i in 0..3u8 {
            image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8, y as u8, i * 60]))
                .save_with_format(fotos.join(format!("b{i}.jpg")), image::ImageFormat::Jpeg)
                .unwrap();
        }
        let gpu = Arc::new(Gpu::headless().expect("GPU-Adapter fuer den Offscreen-Frame"));
        let mut off = Offscreen::new(Arc::clone(&gpu), [1600, 1000]);
        off.ctx().enable_accesskit();
        let paths = lumen_catalog::CatalogPaths {
            data_dir: d.join("data"),
            cache_dir: d.join("cache"),
        };
        let notify: lumen_raw::Notify = Arc::new(|| {});
        let catalog = lumen_catalog::Catalog::open(paths, notify);
        catalog.import_folder(fotos);
        let mut deps = AppDeps::test(off.renderer(), Arc::new(crate::clock::FakeClock::new(0)));
        deps.clock = Arc::new(SystemClock::new());
        deps.catalog = Some(Box::new(catalog) as Box<dyn CatalogPort>);
        let cc = off.creation_context();
        let mut app = LumenApp::new(&cc, deps);
        let bis = Instant::now() + Duration::from_secs(30);
        let mut gefunden = false;
        let mut frames = 0;
        while !gefunden {
            assert!(
                Instant::now() < bis,
                "image-grid kam nicht ({frames} Frames)"
            );
            let out = off.frame(&mut app).expect("Frame");
            frames += 1;
            assert!(out.cpu > Duration::ZERO);
            gefunden = out.accesskit.as_ref().is_some_and(|u| {
                u.nodes
                    .iter()
                    .any(|(_, n)| n.author_id() == Some(crate::ui::ids::IMAGE_GRID))
            });
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(app);
        let _ = std::fs::remove_dir_all(&d);
    }
}
