//! Lumen Desktop: Editor-App (N3, Spec `2026-11-30-n3-editor-ui-design.md`).
//!
//! `lib.rs` traegt alle Module, `main.rs` ist duenn (Ruling 11), damit
//! `tests/` die App ueber kittest steuern koennen. Stand Task 11: Geruest mit
//! Schriften, Thema, Menueleiste und Leerzustand; Befehlsbus (Task 12),
//! GPU-Anbindung (Task 13) und Sitzung (Task 14) folgen.

pub mod cli;
pub mod fonts;
pub mod strings;
pub mod theme;
pub mod ui;

use std::path::PathBuf;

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
    /// Letzter Befehl aus Menue oder Leerzustand (Befehlsbus ab Task 12).
    pub last_command: Option<&'static str>,
}

impl LumenApp {
    /// Richtet Schriften, Thema und Optionen auf dem Kontext ein.
    pub fn new(ctx: &egui::Context, args: cli::Args, drop_hint: bool) -> Self {
        setup_context(ctx);
        LumenApp {
            initial_path: args.paths.into_iter().next(),
            drop_hint,
            last_command: None,
        }
    }

    /// Logik eines Frames (Ruling 16: `logic()` delegiert hierher). Noch leer.
    pub fn tick_logic(&mut self, _ctx: &egui::Context) {}

    fn menu_env(&self) -> ui::MenuEnv {
        ui::MenuEnv::default()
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
        let env = self.menu_env();
        let menu = egui::Panel::top("lumen-menu")
            .show(ui, |ui| ui::menu_bar(ui, &env))
            .inner;
        let leer = egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::STONE_950))
            .show(ui, |ui| ui::empty_state(ui, self.drop_hint))
            .inner;
        let befehl = menu.or(leer.then_some(lumen_core::editor::keys::cmd::FILE_OPEN));
        if let Some(c) = befehl {
            self.last_command = Some(c);
            if c == lumen_core::editor::keys::cmd::FILE_QUIT {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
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

/// Oeffnet das Fenster und laeuft bis zum Schliessen.
pub fn run(args: cli::Args) -> eframe::Result {
    let viewport = egui::ViewportBuilder::default()
        .with_title(strings::APP_NAME)
        .with_app_id("lumen")
        .with_inner_size(START_WINDOW_SIZE)
        .with_min_inner_size(MIN_WINDOW_SIZE);
    let options = eframe::NativeOptions {
        viewport,
        dithering: false,
        ..Default::default()
    };
    eframe::run_native(
        strings::APP_NAME,
        options,
        Box::new(move |cc| {
            let drop_hint = drop_hint_from(cc);
            Ok(Box::new(LumenApp::new(&cc.egui_ctx, args, drop_hint)))
        }),
    )
}
