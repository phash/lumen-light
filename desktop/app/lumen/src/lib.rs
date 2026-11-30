//! Lumen Desktop: Editor-App (N3, Spec `2026-11-30-n3-editor-ui-design.md`).
//!
//! `lib.rs` traegt alle Module, `main.rs` ist duenn (Ruling 11), damit
//! `tests/` die App ueber kittest steuern koennen. Stand Task 13: Geruest mit
//! Schriften, Thema, Menueleiste, Leerzustand, Befehlsbus, Einstellungen,
//! Ereignissen, Geraete-Setup und Renderer; die Sitzung (Task 14) folgt.

pub mod cli;
pub mod clock;
pub mod commands;
pub mod device;
pub mod events;
pub mod fonts;
pub mod keymap;
pub mod render;
pub mod settings;
pub mod strings;
pub mod theme;
pub mod ui;

use std::path::PathBuf;
use std::sync::Arc;

use wgpu::rwh::{HasWindowHandle, RawWindowHandle};

/// Mindestgroesse des Fensters (Spec „Layout“).
pub const MIN_WINDOW_SIZE: [f32; 2] = [960.0, 600.0];
/// Startgroesse des Fensters.
pub const START_WINDOW_SIZE: [f32; 2] = [1440.0, 900.0];

/// Die App. Task 14 ersetzt sie durch `app::LumenApp<R: Renderer>`.
pub struct LumenApp {
    /// Erster Pfad der Kommandozeile; geoeffnet wird ab Task 14.
    pub initial_path: Option<PathBuf>,
    /// Ablege-Hinweis im Leerzustand (Drag & Drop geht unter Wayland nicht,
    /// Spec „Drag & Drop unter Wayland“, Entscheidung (a)).
    pub drop_hint: bool,
    /// Letzter ueber den Befehlsbus ausgeloeste Befehl (Menue, Leerzustand).
    pub last_command: Option<&'static str>,
    pub commands: commands::CommandBus,
    pub settings: settings::Settings,
    pub settings_writer: settings::SettingsWriter,
    pub events: events::EventBus,
    pub clock: Arc<dyn clock::Clock>,
    /// GPU-Renderer auf dem Geraet von eframe; `None` in kittest-Tests.
    /// Task 14 macht daraus `LumenApp<R: Renderer>`.
    pub renderer: Option<render::WgpuRenderer>,
}

impl LumenApp {
    /// Richtet Schriften, Thema und Optionen auf dem Kontext ein.
    pub fn new(ctx: &egui::Context, args: cli::Args, drop_hint: bool) -> Self {
        setup_context(ctx);
        let clock: Arc<dyn clock::Clock> = Arc::new(clock::SystemClock::new());
        LumenApp {
            initial_path: args.paths.into_iter().next(),
            drop_hint,
            last_command: None,
            commands: commands::CommandBus::builtin(),
            settings: settings::Settings::default(),
            settings_writer: settings::SettingsWriter::new(None, clock.clone()),
            events: events::EventBus::new(),
            clock,
            renderer: None,
        }
    }

    /// Uebernimmt geladene Einstellungen; `path` = Ziel fuers Schreiben
    /// (`None` = nur im Speicher).
    pub fn set_settings(&mut self, s: settings::Settings, path: Option<PathBuf>) {
        self.settings = s;
        self.settings_writer = settings::SettingsWriter::new(path, self.clock.clone());
    }

    /// Zustand fuer die Freischaltung der Befehle. Bis Task 14 ist kein Bild
    /// offen.
    pub fn command_env(&self) -> commands::CommandEnv {
        commands::CommandEnv {
            editor: true,
            library: false,
            selection: 0,
            editable: false,
        }
    }

    /// Loest einen Befehl ueber den Bus aus; `None`, wenn er gesperrt ist.
    pub fn dispatch(&mut self, id: &str) -> Option<&'static str> {
        let env = self.command_env();
        let c = self.commands.dispatch(id, &env)?;
        self.last_command = Some(c);
        Some(c)
    }

    /// Aendert die Einstellungen und merkt sie zum entprellten Schreiben vor
    /// (Sektion auf/zu, Einzeltasten, letzter Ordner).
    pub fn update_settings(&mut self, f: impl FnOnce(&mut settings::Settings)) {
        f(&mut self.settings);
        self.settings_writer.changed(&self.settings);
    }

    /// Logik eines Frames (Ruling 16: `logic()` delegiert hierher):
    /// entprelltes Schreiben der Einstellungen. Wartet danach noch ein Stand,
    /// bestellt sie einen Frame zum Faelligkeitszeitpunkt; ohne ihn liefe
    /// `logic()` erst bei der naechsten Eingabe wieder.
    pub fn tick_logic(&mut self, ctx: &egui::Context) {
        if let Err(e) = self.settings_writer.tick() {
            eprintln!("{}{e}", strings::SETTINGS_WRITE_FAILED_PREFIX);
        }
        if let Some(rest) = self.settings_writer.due_in() {
            ctx.request_repaint_after(rest);
        }
    }

    /// Menueleiste aus dem Befehlsbus. Bis Task 14 gibt es keinen Verlauf.
    fn menu_model(&self) -> ui::MenuModel {
        ui::MenuModel::new(
            &self.commands,
            &self.command_env(),
            ui::HistoryAvail::default(),
        )
    }
}

/// Schriften, Thema und egui-Optionen (Spec „Zoom und Schwenken“: kein
/// UI-Zoom per Tastatur, sonst kaeme Strg+0 nie an).
pub fn setup_context(ctx: &egui::Context) {
    ctx.set_fonts(fonts::font_definitions());
    theme::apply(ctx);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

impl eframe::App for LumenApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let modell = self.menu_model();
        let menu = egui::Panel::top("lumen-menu")
            .show(ui, |ui| ui::menu_bar(ui, &modell))
            .inner;
        let leer = egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::STONE_950))
            .show(ui, |ui| ui::empty_state(ui, self.drop_hint))
            .inner;
        let befehl = menu.or(leer.then_some(lumen_core::editor::keys::cmd::FILE_OPEN));
        if let Some(c) = befehl.and_then(|c| self.dispatch(c))
            && c == lumen_core::editor::keys::cmd::FILE_QUIT
        {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn on_exit(&mut self) {
        if let Err(e) = self.settings_writer.flush_now() {
            eprintln!("{}{e}", strings::SETTINGS_WRITE_FAILED_PREFIX);
        }
    }
}

/// Drag & Drop ist nur ohne nativen Wayland-Backend moeglich (winit 0.30.13).
fn drop_hint_from(cc: &eframe::CreationContext<'_>) -> bool {
    !matches!(
        cc.window_handle().map(|h| h.as_raw()),
        Ok(RawWindowHandle::Wayland(_))
    )
}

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

/// Oeffnet das Fenster und laeuft bis zum Schliessen.
pub fn run(args: cli::Args) -> eframe::Result {
    let pfad = settings::Settings::default_path();
    let (geladen, warnung) = settings::Settings::load(pfad.as_deref());
    if let Some(w) = warnung {
        eprintln!("{w}");
    }
    eframe::run_native(
        strings::APP_NAME,
        device::native_options(),
        Box::new(move |cc| {
            let Some(renderer) = renderer_from(cc) else {
                return Err(device::NO_RENDER_STATE.into());
            };
            let drop_hint = drop_hint_from(cc);
            let mut app = LumenApp::new(&cc.egui_ctx, args, drop_hint);
            app.set_settings(geladen, pfad);
            app.renderer = Some(renderer);
            Ok(Box::new(app))
        }),
    )
}
