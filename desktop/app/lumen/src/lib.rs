//! Lumen Desktop: Editor-App (N3, Spec `2026-11-30-n3-editor-ui-design.md`).
//!
//! `lib.rs` traegt alle Module, `main.rs` ist duenn (Ruling 11), damit
//! `tests/` die App ueber kittest steuern koennen. Stand Task 16a: App mit
//! Bildsitzung, Laden in Stufen, Ordner blaettern (`app::LumenApp<R>`)
//! hinter dem Renderer-Trait, Autosave in die Begleitdatei (`autosave`),
//! Viewport mit Zoom/Schwenk, Vergleich, Pipette und Auto-Ton/WB
//! (`ui::viewport`, `ui::compare`), Werkzeugleiste, Banner, Menueleiste
//! und Oeffnen per Dialog und Ablegen (`ui::toolbar`, `ui::banners`,
//! `ui::menubar`, `open_ui`), Seitenleiste aus `PanelDesc` mit
//! `LumenSlider`, HSL und Histogramm (`builtin_panels`, `ui::sidebar`,
//! `ui::panels`, `ui::slider`, `ui::histogram`), Tastenkuerzel vor egui
//! (`input`, `raw_input_hook`) mit Hilfe- und Ueber-Dialog (`ui::help`,
//! `ui::about`), Beenden mit Speichern, Neustart nach Grafikfehler und
//! `LUMEN_DIAG=frames` (`lifecycle`, `diag`, `ui::quit`) und `--selftest`
//! (`selftest`).

pub mod app;
pub mod autosave;
pub mod builtin_panels;
pub mod catalog_bridge;
pub mod cli;
pub mod clock;
pub mod commands;
pub mod device;
pub mod diag;
pub mod diag_headless;
pub mod diag_loupe;
pub mod events;
pub mod export_worker;
pub mod folder;
pub mod fonts;
pub mod input;
pub mod io_worker;
pub mod keymap;
pub mod library;
pub mod lifecycle;
pub mod loader;
pub mod loupe;
pub mod marketplace;
pub mod net_bridge;
pub mod open_ui;
pub mod params;
pub mod render;
pub mod selftest;
pub mod session;
pub mod settings;
pub mod sharp_batch;
pub mod start_state;
pub mod storage;
pub mod strings;
pub mod theme;
pub mod thumb_jobs;
pub mod ui;
pub mod update_check;
pub mod view;

use std::sync::Arc;

pub use app::{AppDeps, LumenApp, setup_context};

/// Mindestgroesse des Fensters (Spec „Layout“).
pub const MIN_WINDOW_SIZE: [f32; 2] = [960.0, 600.0];
/// Startgroesse des Fensters.
pub const START_WINDOW_SIZE: [f32; 2] = [1440.0, 900.0];

/// Renderer aus dem wgpu-Zustand von eframe (`Gpu::from_parts`, egui-Renderer
/// geteilt). `None`, wenn eframe ohne wgpu laeuft.
pub fn renderer_from(cc: &eframe::CreationContext<'_>) -> Option<render::WgpuRenderer> {
    let rs = cc.wgpu_render_state.as_ref()?;
    let gpu = lumen_gpu::Gpu::from_parts(rs.device.clone(), rs.queue.clone(), &rs.adapter);
    Some(render::WgpuRenderer::new(
        Arc::new(gpu),
        Arc::clone(&rs.renderer),
    ))
}

/// GPU-Scheduler auf der Uhr der App und (mit Katalog) der Hintergrund-
/// Renderer `lumen-thumb-gpu` auf dem Geraet von eframe (`Gpu::share`, kein
/// zweiter Device-lost-Callback, N6 Task 20).
pub(crate) fn thumb_deps(
    renderer: &render::WgpuRenderer,
    clock: &Arc<dyn clock::Clock>,
    registry: &Arc<lumen_raw::DecoderRegistry>,
    ctx: &egui::Context,
    with_catalog: bool,
) -> thumb_jobs::ThumbDeps {
    let sched =
        lumen_gpu::GpuScheduler::new(Arc::new(thumb_jobs::AppSchedClock(Arc::clone(clock))));
    let backend = with_catalog.then(|| {
        let ctx = ctx.clone();
        let notify: lumen_raw::Notify = Arc::new(move || ctx.request_repaint());
        Box::new(lumen_gpu::ThumbRenderer::spawn(
            renderer.gpu().share(),
            Arc::clone(&sched),
            Arc::clone(registry),
            notify,
        )) as Box<dyn thumb_jobs::ThumbBackend>
    });
    thumb_jobs::ThumbDeps { sched, backend }
}

/// Oeffnet das Fenster und laeuft bis zum Schliessen. `env` = Neustart-
/// und Diagnosewerte aus der Umgebung (`lifecycle::StartEnv::from_env`).
pub fn run(args: cli::Args, env: lifecycle::StartEnv) -> eframe::Result {
    eframe::run_native(
        strings::APP_NAME,
        device::native_options(),
        Box::new(move |cc| {
            let Some(renderer) = renderer_from(cc) else {
                return Err(device::NO_RENDER_STATE.into());
            };
            let clock: Arc<dyn clock::Clock> = Arc::new(clock::SystemClock::new());
            let registry = Arc::new(lumen_raw::DecoderRegistry::with_builtin());
            // Eine Aufloesung der Wurzeln fuer die ganze Sitzung (N11, Spec
            // „Lumen-Ordner“): Env > `[storage] dir` > Plattform je Wurzel.
            let settings_path = settings::Settings::default_path();
            // Defekt oder unlesbar: `[storage]` nachsichtig bzw. aus der
            // `.bak` (`load_checked`), nie Anlegen am Standard (storage-2).
            let (geladen, warnung, _) = settings::Settings::load_checked(settings_path.as_deref());
            let roots = lumen_sidecar::app_dirs::storage_roots(geladen.storage.dir.as_deref());
            // N11: erst oeffnen, wenn der Ort feststeht; mit gesetzter
            // Einstellung nie anlegen (`storage::start_mode`).
            let eligible = settings_path.is_some() && env.diag.is_none();
            let damaged = warnung.is_some();
            let mode = roots
                .as_ref()
                .map(|r| storage::start_mode(r, eligible, damaged));
            let opener = catalog_bridge::SystemCatalogOpener {
                ctx: cc.egui_ctx.clone(),
            };
            let catalog = match (&roots, mode) {
                (Some(r), Some(storage::StartMode::Open(m))) => {
                    Some(catalog_bridge::CatalogOpener::open(&opener, r, m))
                }
                _ => None,
            };
            // Ausweichordner erst nach `Opened`, solange der Ordner fehlen
            // darf (Pre-Flight F1): so entsteht kein `sidecars/` auf einer
            // fehlenden Platte. `LumenApp` setzt ihn beim `Opened` nach.
            let withhold = matches!(
                mode,
                Some(
                    storage::StartMode::AwaitFolder
                        | storage::StartMode::Open(lumen_catalog::OpenMode::MustExist)
                )
            );
            let data_dir = roots
                .as_ref()
                .filter(|_| !withhold)
                .map(|r| r.data_dir.clone());
            // Auch bei `AwaitFolder` mit Hintergrund-Renderer: er fasst keine
            // Datei an, `lumen-thumb-io` startet erst nach `Opened`.
            let thumbs = thumb_deps(&renderer, &clock, &registry, &cc.egui_ctx, roots.is_some());
            // Export-Thread `lumen-export` (N8): geteiltes Geraet, derselbe
            // Scheduler wie die Vorschaubilder.
            let export = {
                let ctx = cc.egui_ctx.clone();
                let notify: lumen_raw::Notify = Arc::new(move || ctx.request_repaint());
                Box::new(export_worker::ExportWorker::spawn(
                    renderer.gpu().share(),
                    Arc::clone(&thumbs.sched),
                    Arc::clone(&registry),
                    catalog_bridge::system_cpu_budget(),
                    data_dir.clone(),
                    notify,
                )) as Box<dyn export_worker::ExportBackend>
            };
            // Schaerfe-Pruefung `lumen-sharp-batch` (N11): wartet ohne Auftrag.
            let sharp = {
                let ctx = cc.egui_ctx.clone();
                let notify: lumen_raw::Notify = Arc::new(move || ctx.request_repaint());
                Box::new(sharp_batch::SharpBatch::spawn(
                    Arc::clone(&registry),
                    notify,
                )) as Box<dyn sharp_batch::SharpBatchPort>
            };
            let thumbs = Some(thumbs);
            let deps = AppDeps {
                renderer,
                clock,
                registry,
                data_dir,
                roots,
                settings_path,
                start: args,
                proxy_edge_override: None,
                open_tweak: None,
                restart_spawner: Some(Box::new(lifecycle::ProcessSpawner)),
                file_dialog: Some(Box::new(open_ui::RfdDialog::new(cc))),
                restarted: env.restarted,
                restart_at: env.restart_at,
                restart_view: env.restart_view,
                diag: env.diag,
                catalog,
                catalog_opener: Some(Box::new(opener)),
                volumes: None,
                reveal: Some(Arc::new(open_ui::SystemReveal)),
                thumbs,
                export: Some(export),
                sharp: Some(sharp),
                loupe_open: None,
                // N9: Thread `lumen-net` erst beim ersten Auftrag; Adresse
                // setzt `LumenApp::new` aus `[net] server`.
                net: Some(Box::new(net_bridge::LazyNet::new(
                    settings::NET_SERVER_DEFAULT,
                ))),
                browser: Some(Box::new(lumen_net::SystemBrowser)),
            };
            Ok(Box::new(LumenApp::new(cc, deps)))
        }),
    )
}
