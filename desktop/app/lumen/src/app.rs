//! Die App (`LumenApp<R: Renderer>`): Bildsitzung, Laden in Stufen, Ordner
//! blaettern (Spec „Ablauf je Bild“, „Bildwechsel“, „Ordner blättern“).
//!
//! `logic()` ruft nur `tick_logic` (Ruling 16): Kanaele leeren, Verlauf
//! ticken, Autosave-Auftraege schicken, bei `dirty` rendern, Renderer
//! pollen, Fristen bestellen. `ui()` zeichnet nur und gibt Klicks als
//! Befehls-ID an den Befehlsbus.
//!
//! Autosave (Task 15, Spec „Begleitdatei `.lumen`“): jede Bearbeitung setzt
//! `edited`; `note_edit` reicht den Stand an die `AutosaveQueue`, die die
//! Auftraege fuer `lumen-io` erzeugt. Fokusverlust schreibt sofort,
//! Fokus-Rueckkehr liest die Begleitdatei neu (Konflikt).

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use egui::{Color32, RichText};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::keys::cmd;
use lumen_core::editor::{AdjustmentsInput, EditorState};
use lumen_core::history::Millis as CoreMillis;
use lumen_gpu::DevelopParams;
use lumen_raw::{DecoderRegistry, OpenOptions, RawError, proxy_long_edge};
use lumen_sidecar::{Fingerprint, Loaded, SidecarFile, rfc3339_utc_millis};

use crate::autosave::{
    AutosaveQueue, Block, FingerprintOutcome, LoadInfo, WRITER, WriteOrder, WriteOutcome,
};
use crate::clock::{Clock, FakeClock, Millis};
use crate::commands::{CommandBus, CommandEnv};
use crate::events::{AppEvent, EventBus};
use crate::folder::{FolderList, NavDir, is_raw_ext};
use crate::io_worker::{IoJob, IoResult, IoWorker, Waker};
use crate::loader::{Loader, LoaderEvent};
use crate::render::{PreparedKind, Renderer, Target};
use crate::session::{
    Banner, BannerAction, BannerKind, OpenOrigin, RebuildTimer, Session, Stage, banner_cmd,
    pending_banner, proxy_rebuild_needed, raw_error_text,
};
use crate::settings::{Settings, SettingsWriter};
use crate::ui::{self, ids};
use crate::{START_WINDOW_SIZE, cli, strings, theme};

/// Verzoegerung beim Blaettern mit gehaltener Taste.
pub const HELD_NAV_DELAY_MS: Millis = 150;

/// Startet die App nach einem Grafikfehler neu (echt: Task 20).
pub trait RestartSpawner {
    fn spawn(&self, args: &[OsString], env: &[(String, String)]) -> io::Result<()>;
}

/// Weder Portal noch zenity: kein Dateidialog moeglich.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogMissing;

/// Dateidialog (echt: `RfdDialog`, Task 16b).
pub trait FileDialogPort {
    fn pick(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing>;
}

/// Alles, was die App von aussen bekommt. Die letzten vier Felder sind
/// Testhaken (`None` = echtes Verhalten).
pub struct AppDeps<R> {
    pub renderer: R,
    pub clock: Arc<dyn Clock>,
    pub registry: Arc<DecoderRegistry>,
    /// Datenordner (Ausweichordner der Begleitdateien); `None` = keiner.
    pub data_dir: Option<PathBuf>,
    /// `settings.toml`; `None` = Einstellungen nur im Speicher.
    pub settings_path: Option<PathBuf>,
    pub start: cli::Args,
    /// Feste Proxy-Kante statt aus der Fenstergroesse (Tests, Selbsttest).
    pub proxy_edge_override: Option<u32>,
    pub open_tweak: Option<fn(&mut OpenOptions)>,
    pub restart_spawner: Option<Box<dyn RestartSpawner>>,
    pub file_dialog: Option<Box<dyn FileDialogPort>>,
}

impl<R> AppDeps<R> {
    /// Standard fuer Tests: Testuhr, eingebaute Decoder, sonst nichts.
    pub fn test(renderer: R, clock: Arc<FakeClock>) -> AppDeps<R> {
        AppDeps {
            renderer,
            clock,
            registry: Arc::new(DecoderRegistry::with_builtin()),
            data_dir: None,
            settings_path: None,
            start: cli::Args::default(),
            proxy_edge_override: None,
            open_tweak: None,
            restart_spawner: None,
            file_dialog: None,
        }
    }
}

/// Ordner des offenen Bildes und Position darin.
#[derive(Debug, Default)]
struct FolderNav {
    /// Ordner, zu dem `list`/`unreadable` gehoeren.
    dir: Option<PathBuf>,
    list: Option<FolderList>,
    /// Auflisten scheiterte: Blaettern aus, „– von –“.
    unreadable: bool,
    /// Dateiname der Position (das offene oder beim Halten das naechste Bild).
    name: Option<OsString>,
    /// Index der Position; `exact = false`: die Datei fehlt in der Liste,
    /// `pos` ist ihr naechster vorhandener Nachbar.
    pos: Option<usize>,
    exact: bool,
    /// Auflisten laeuft fuer diesen Ordner.
    listing: Option<PathBuf>,
    /// Gehaltene Taste: Oeffnen zu diesem Zeitpunkt.
    open_due: Option<Millis>,
}

impl FolderNav {
    fn follow_name(&mut self) {
        let (Some(list), Some(name)) = (&self.list, &self.name) else {
            self.pos = None;
            return;
        };
        match list.position(name) {
            Some(i) => {
                self.pos = Some(i);
                self.exact = true;
            }
            None => {
                self.pos = Some(list.insertion_point(name));
                self.exact = false;
            }
        }
    }
}

pub struct LumenApp<R: Renderer> {
    /// Ablege-Hinweis im Leerzustand (Drag & Drop geht unter Wayland nicht).
    pub drop_hint: bool,
    /// Letzter ueber den Befehlsbus ausgeloeste Befehl.
    pub last_command: Option<&'static str>,
    pub commands: CommandBus,
    pub settings: Settings,
    pub settings_writer: SettingsWriter,
    pub events: EventBus,
    pub clock: Arc<dyn Clock>,
    renderer: R,
    loader: Loader<R::Prepared>,
    io: IoWorker,
    state: EditorState,
    session: Option<Session>,
    banners: Vec<Banner>,
    folder: FolderNav,
    /// Startpfad: erst als Ordner versuchen, sonst als Datei oeffnen.
    start_probe: Option<PathBuf>,
    generation: u64,
    proxy_edge_override: Option<u32>,
    /// Letzte echte Viewport-Groesse (logische Pixel) und Skalierung.
    viewport: Option<([u32; 2], f32)>,
    rebuild: RebuildTimer,
    /// Renderer haelt noch das alte Bild (abgedunkelt bis zur ersten Stufe).
    renderer_stale: bool,
    dirty: bool,
    /// Seit dem letzten `note_edit` bearbeitet (Autosave).
    edited: bool,
    autosave: AutosaveQueue,
    /// Generationen abgebrochener Bilder, deren Autosave auf den
    /// Fingerabdruck wartet (Spec „Bildwechsel vor dem Hash“).
    hash_wait: Vec<(u64, PathBuf)>,
    /// Stand der Begleitdatei fuer „Trotzdem anwenden“ (anderes Bild).
    sidecar_offer: Option<ImageEditState>,
    /// Fremder Stand fuer „Fremde Version übernehmen“ (bis zum Bildwechsel).
    foreign: Option<ImageEditState>,
    compare: bool,
    title: String,
    restart_spawner: Option<Box<dyn RestartSpawner>>,
    file_dialog: Option<Box<dyn FileDialogPort>>,
}

/// Schriften, Thema und egui-Optionen (Spec „Zoom und Schwenken“: kein
/// UI-Zoom per Tastatur, sonst kaeme Strg+0 nie an).
pub fn setup_context(ctx: &egui::Context) {
    ctx.set_fonts(crate::fonts::font_definitions());
    theme::apply(ctx);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

/// Drag & Drop ist nur ohne nativen Wayland-Backend moeglich (winit 0.30.13).
fn drop_hint_from(cc: &eframe::CreationContext<'_>) -> bool {
    use wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    !matches!(
        cc.window_handle().map(|h| h.as_raw()),
        Ok(RawWindowHandle::Wayland(_))
    )
}

fn viewport_of(ctx: &egui::Context) -> ([u32; 2], f32) {
    let r = ctx.content_rect();
    let groesse = [r.width(), r.height()].map(|v| {
        if v.is_finite() && v > 0.0 {
            v.round() as u32
        } else {
            0
        }
    });
    (groesse, ctx.pixels_per_point())
}

/// Banner „anderes Bild“ mit „Trotzdem anwenden“.
fn other_image_banner() -> Banner {
    let mut b = Banner::new(BannerKind::Sidecar, strings::SIDECAR_OTHER_IMAGE, true);
    b.actions.push(BannerAction {
        label: strings::SIDECAR_APPLY_ANYWAY,
        command: banner_cmd::SIDECAR_APPLY_ANYWAY,
        test_id: ids::SIDECAR_APPLY_ANYWAY,
    });
    b
}

fn banner_test_id(k: BannerKind) -> &'static str {
    match k {
        BannerKind::Error | BannerKind::DialogMissing => ids::EDITOR_ERROR,
        BannerKind::Decoding => ids::EDITOR_DECODING,
        BannerKind::CameraInfo => ids::EDITOR_CAMERA_INFO,
        BannerKind::He => ids::EDITOR_HE_NOTICE,
        BannerKind::PendingStages => ids::EDITOR_PENDING_STAGES,
        BannerKind::Sidecar => ids::EDITOR_SIDECAR_NOTICE,
        BannerKind::Restart => ids::EDITOR_RESTART_NOTICE,
        BannerKind::Software => ids::EDITOR_SOFTWARE_NOTICE,
    }
}

impl<R: Renderer> LumenApp<R> {
    pub fn new(cc: &eframe::CreationContext<'_>, deps: AppDeps<R>) -> Self {
        let ctx = cc.egui_ctx.clone();
        setup_context(&ctx);
        let drop_hint = drop_hint_from(cc);
        let wecker_ctx = ctx.clone();
        let waker: Waker = Arc::new(move || wecker_ctx.request_repaint());
        let loader = Loader::new(
            deps.renderer.preparer(),
            deps.registry,
            Arc::clone(&waker),
            deps.open_tweak,
        );
        let io = match IoWorker::new(deps.data_dir, waker) {
            Ok(w) => w,
            // Ohne Thread laesst sich nichts lesen oder schreiben; ein
            // Fortfahren ohne Begleitdateien waere stiller Datenverlust.
            Err(e) => panic!("lumen-io: {e}"),
        };
        let (settings, warnung) = Settings::load(deps.settings_path.as_deref());
        if let Some(w) = warnung {
            eprintln!("{w}");
        }
        let (vp, dpr) = viewport_of(&ctx);
        let mut app = LumenApp {
            drop_hint,
            last_command: None,
            commands: CommandBus::builtin(),
            settings,
            settings_writer: SettingsWriter::new(deps.settings_path, deps.clock.clone()),
            events: EventBus::new(),
            clock: deps.clock,
            renderer: deps.renderer,
            loader,
            io,
            state: EditorState::new(),
            session: None,
            banners: Vec::new(),
            folder: FolderNav::default(),
            start_probe: None,
            generation: 0,
            proxy_edge_override: deps.proxy_edge_override,
            viewport: (vp[0] > 0 && vp[1] > 0).then_some((vp, dpr)),
            rebuild: RebuildTimer::new(),
            renderer_stale: false,
            dirty: false,
            edited: false,
            autosave: AutosaveQueue::new(),
            hash_wait: Vec::new(),
            sidecar_offer: None,
            foreign: None,
            compare: false,
            title: strings::APP_NAME.to_owned(),
            restart_spawner: deps.restart_spawner,
            file_dialog: deps.file_dialog,
        };
        if let Some(p) = deps.start.paths.into_iter().next() {
            app.start_probe = Some(p.clone());
            app.io.send(IoJob::List(p));
        }
        app
    }

    // ----- Einstellungen und Befehle -----

    /// Uebernimmt geladene Einstellungen; `path` = Ziel fuers Schreiben.
    pub fn set_settings(&mut self, s: Settings, path: Option<PathBuf>) {
        self.settings = s;
        self.settings_writer = SettingsWriter::new(path, self.clock.clone());
    }

    /// Aendert die Einstellungen und merkt sie zum entprellten Schreiben vor.
    pub fn update_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        self.settings_writer.changed(&self.settings);
    }

    /// Freischaltung der Befehle: `selection` = Bild offen (auch HE),
    /// `editable` = bearbeitbar (Ruling 14).
    pub fn command_env(&self) -> CommandEnv {
        let stage = self.stage();
        let preview = self.session.as_ref().is_some_and(|s| s.preview_installed);
        let offen = matches!(stage, Stage::Preview | Stage::Editable | Stage::He)
            || (stage == Stage::Failed && preview);
        CommandEnv {
            editor: true,
            library: false,
            selection: u32::from(offen),
            editable: stage == Stage::Editable,
        }
    }

    /// Loest einen Befehl ueber den Bus aus; `None`, wenn er gesperrt ist.
    pub fn dispatch(&mut self, id: &str) -> Option<&'static str> {
        let env = self.command_env();
        let c = self.commands.dispatch(id, &env)?;
        self.last_command = Some(c);
        match c {
            cmd::EDIT_UNDO => self.undo(),
            cmd::EDIT_REDO => self.redo(),
            cmd::EDIT_RESET_ALL => self.reset_all(),
            cmd::NAV_PREV => self.navigate(NavDir::Prev, false),
            cmd::NAV_NEXT => self.navigate(NavDir::Next, false),
            cmd::VIEW_COMPARE => self.set_compare(!self.compare),
            banner_cmd::SIDECAR_APPLY_ANYWAY => self.sidecar_apply_anyway(),
            banner_cmd::SIDECAR_KEEP_ANYWAY => self.sidecar_keep_anyway(),
            banner_cmd::SIDECAR_DISCARD => self.sidecar_discard(),
            banner_cmd::SIDECAR_TAKE_FOREIGN => self.sidecar_take_foreign(),
            _ => {}
        }
        Some(c)
    }

    // ----- Testzugriffe -----

    pub fn state(&self) -> &EditorState {
        &self.state
    }

    pub fn stage(&self) -> Stage {
        self.session.as_ref().map_or(Stage::Empty, |s| s.stage)
    }

    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    pub fn banners(&self) -> &[Banner] {
        &self.banners
    }

    pub fn banner(&self, kind: BannerKind) -> Option<&Banner> {
        self.banners.iter().find(|b| b.kind == kind)
    }

    /// Alle gepufferten Ereignisse (leert den Puffer).
    pub fn events(&mut self) -> Vec<AppEvent> {
        self.events.drain()
    }

    pub fn loader_slots(&self) -> (bool, bool) {
        self.loader.busy_slots()
    }

    /// Generation der wartenden Ladung (Test, Spec „Bildwechsel“ 4).
    pub fn loader_waiting(&self) -> Option<u64> {
        self.loader.waiting_generation()
    }

    /// Zaehlt jede Ladung (Bildgeneration).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn renderer(&self) -> &R {
        &self.renderer
    }

    pub fn renderer_mut(&mut self) -> &mut R {
        &mut self.renderer
    }

    pub fn compare(&self) -> bool {
        self.compare
    }

    /// Autosave aller Bilder (Speicherstatus, Tests).
    pub fn autosave(&self) -> &AutosaveQueue {
        &self.autosave
    }

    pub fn has_restart_spawner(&self) -> bool {
        self.restart_spawner.is_some()
    }

    pub fn file_dialog(&self) -> Option<&dyn FileDialogPort> {
        self.file_dialog.as_deref()
    }

    /// „DSC_0001.NEF · 12 von 148“; Ordner nicht lesbar: „… · – von –“.
    pub fn position_text(&self) -> String {
        let name = match (&self.folder.name, &self.session) {
            (Some(n), _) => n.to_string_lossy().into_owned(),
            (None, Some(s)) => s.file_name(),
            (None, None) => return String::new(),
        };
        let zaehler = match (&self.folder.list, self.folder.pos) {
            (Some(l), Some(i)) if !self.folder.unreadable && i < l.entries.len() => {
                format!("{}{}{}", i + 1, strings::POSITION_OF, l.entries.len())
            }
            _ => strings::POSITION_UNKNOWN.to_owned(),
        };
        format!("{name}{}{zaehler}", strings::POSITION_SEPARATOR)
    }

    // ----- Banner -----

    fn set_banner(&mut self, b: Banner) {
        let gleich = |k: BannerKind| {
            k == b.kind
                || matches!(
                    (k, b.kind),
                    (BannerKind::Error, BannerKind::DialogMissing)
                        | (BannerKind::DialogMissing, BannerKind::Error)
                )
        };
        self.banners.retain(|x| !gleich(x.kind));
        self.banners.push(b);
    }

    fn remove_banner(&mut self, kind: BannerKind) {
        self.banners.retain(|b| b.kind != kind);
    }

    /// Schliesst ein Banner (nur schliessbare).
    pub fn dismiss_banner(&mut self, kind: BannerKind) {
        self.banners.retain(|b| b.kind != kind || !b.closable);
    }

    // ----- Bearbeiten -----

    fn editable(&self) -> bool {
        self.stage() == Stage::Editable
    }

    fn interaction(&mut self, now: Millis) {
        self.events.emit(AppEvent::Interaction(now));
    }

    pub fn set_adjustment(&mut self, key: AdjustmentKey, v: f64) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        self.state.set_adjustment(key, v, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
        self.interaction(now);
    }

    /// Doppelklick-Reset eines Reglers.
    pub fn reset_adjustment(&mut self, key: AdjustmentKey) {
        self.set_adjustment(key, key.definition().default);
    }

    pub fn apply_adjustments(&mut self, input: &AdjustmentsInput) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        self.state.apply_adjustments(input, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
    }

    pub fn reset_all(&mut self) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        self.state.reset_all(CoreMillis(now));
        self.dirty = true;
        self.edited = true;
    }

    pub fn undo(&mut self) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        if self.state.undo(CoreMillis(now)) {
            self.dirty = true;
            self.edited = true;
        }
        self.interaction(now);
    }

    pub fn redo(&mut self) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        if self.state.redo(CoreMillis(now)) {
            self.dirty = true;
            self.edited = true;
        }
        self.interaction(now);
    }

    /// Vergleichsansicht ein/aus (Bedienung ab Task 16a).
    pub fn set_compare(&mut self, on: bool) {
        if self.compare != on {
            self.compare = on;
            self.dirty = true;
        }
    }

    // ----- Oeffnen und Blaettern -----

    /// Lange Kante des Proxys fuer die aktuelle Fenstergroesse.
    fn proxy_edge(&self) -> u32 {
        if let Some(e) = self.proxy_edge_override {
            return e.max(1);
        }
        let (groesse, dpr) = self
            .viewport
            .unwrap_or((START_WINDOW_SIZE.map(|v| v as u32), 1.0));
        proxy_long_edge(groesse[0].max(groesse[1]), dpr)
    }

    /// Oeffnet ein Bild (Dialog, Drag & Drop, Kommandozeile).
    pub fn open(&mut self, path: PathBuf) {
        self.open_with(path, OpenOrigin::User);
    }

    fn open_with(&mut self, path: PathBuf, origin: OpenOrigin) {
        // Bildwechsel 1: offener Schub wird ein Schritt. 2: weicht der Stand
        // ab, sofort ein Schreibauftrag, und zwar vor dem Lesen des neuen
        // Bildes (`lumen-io` ist geordnet, Review Focus 3).
        let now = self.clock.now();
        self.state.flush();
        self.note_edit(now);
        if let Some(s) = &self.session
            && s.fingerprint.is_none()
            && !s.finished
            && self.autosave.get(&s.path).is_some()
        {
            self.hash_wait.push((s.generation, s.path.clone()));
        }
        if let Some(o) = self.autosave.switch_to(path.clone(), now) {
            self.send_write(o);
        }
        self.sidecar_offer = None;
        self.foreign = None;
        self.generation += 1;
        let generation = self.generation;
        self.state.reset_for_new_image();
        // Ansicht zuruecksetzen (Spec „Ablauf je Bild“ 2): Vergleich endet.
        self.compare = false;
        self.dirty = false;
        self.banners.retain(|b| !b.kind.per_image());
        let text = if is_raw_ext(&path) {
            strings::DECODING_RAW
        } else {
            strings::DECODING_IMAGE
        };
        self.set_banner(Banner::new(BannerKind::Decoding, text, false));
        let edge = self.proxy_edge();
        self.loader.request(path.clone(), generation, edge);
        self.io.send(IoJob::Load {
            generation,
            photo: path.clone(),
        });
        self.renderer_stale = true;
        self.folder.open_due = None;
        self.folder.name = path.file_name().map(OsStr::to_os_string);
        let dir = path.parent().map(Path::to_path_buf);
        if dir != self.folder.dir {
            self.folder.dir = dir;
            self.folder.list = None;
            self.folder.unreadable = false;
            self.request_relist();
        } else if origin != OpenOrigin::Nav {
            self.request_relist();
        }
        self.folder.follow_name();
        self.session = Some(Session::new(generation, path, origin, edge));
    }

    fn request_relist(&mut self) {
        let Some(dir) = self.folder.dir.clone() else {
            return;
        };
        if self.folder.listing.as_ref() == Some(&dir) {
            return;
        }
        self.folder.listing = Some(dir.clone());
        self.io.send(IoJob::List(dir));
    }

    /// Blaettern (←/→): ohne Umbruch. `held`: die Position wandert sofort,
    /// geoeffnet wird 150 ms nach dem letzten Schritt; sonst sofort.
    pub fn navigate(&mut self, dir: NavDir, held: bool) {
        let now = self.clock.now();
        let (Some(list), Some(from)) = (&self.folder.list, self.folder.pos) else {
            return;
        };
        if self.folder.unreadable {
            return;
        }
        let ziel = if self.folder.exact {
            list.neighbour(from, dir)
        } else {
            match dir {
                NavDir::Next => (from < list.entries.len()).then_some(from),
                NavDir::Prev => from.checked_sub(1),
            }
        };
        let Some(t) = ziel else {
            return;
        };
        let path = list.entries[t].clone();
        self.folder.pos = Some(t);
        self.folder.exact = true;
        self.folder.name = path.file_name().map(OsStr::to_os_string);
        self.request_relist();
        if held {
            self.folder.open_due = Some(now.saturating_add(HELD_NAV_DELAY_MS));
        } else {
            self.open_with(path, OpenOrigin::Nav);
        }
    }

    // ----- Frame-Logik -----

    /// Logik eines Frames (Ruling 16): Kanaele leeren, Verlauf ticken,
    /// rendern, Fristen bestellen.
    pub fn tick_logic(&mut self, ctx: &egui::Context) {
        let now = self.clock.now();
        if self.state.tick(CoreMillis(now)) {
            self.events.emit(AppEvent::EditChanged);
        }
        self.note_edit(now);
        if let Err(e) = self.settings_writer.tick() {
            eprintln!("{}{e}", strings::SETTINGS_WRITE_FAILED_PREFIX);
        }
        self.on_focus_events(ctx, now);
        while let Some(r) = self.io.try_recv() {
            self.on_io(r, now);
        }
        for e in self.loader.poll() {
            self.on_loader(e);
        }
        self.try_become_editable();
        if let Some(t) = self.folder.open_due
            && now >= t
        {
            self.folder.open_due = None;
            let ziel = self
                .folder
                .list
                .as_ref()
                .zip(self.folder.pos)
                .and_then(|(l, i)| l.entries.get(i).cloned());
            if let Some(p) = ziel {
                self.open_with(p, OpenOrigin::Nav);
            }
        }
        self.note_edit(now);
        for o in self.autosave.due(now) {
            self.send_write(o);
        }
        self.check_rebuild(ctx, now);
        self.render();
        self.renderer.poll();
        self.update_title(ctx);
        self.schedule(ctx, now);
    }

    fn on_io(&mut self, r: IoResult, now: Millis) {
        match r {
            IoResult::List { dir, result } => self.on_list(dir, result),
            IoResult::Loaded {
                generation, loaded, ..
            } => {
                if let Some(s) = self.session.as_mut()
                    && s.generation == generation
                {
                    s.sidecar = Some(loaded);
                }
            }
            IoResult::Written { ticket, result, .. } => {
                if let Some((photo, outcome)) = self.autosave.on_write_result(ticket, result, now) {
                    self.on_write_outcome(&photo, outcome);
                }
            }
            IoResult::Rechecked { photo, loaded } => self.on_recheck(&photo, loaded, now),
        }
    }

    fn on_list(&mut self, dir: PathBuf, result: io::Result<FolderList>) {
        if self.start_probe.as_ref() == Some(&dir) {
            self.start_probe = None;
            // Schon ein anderes Bild geoeffnet (Dialog, Drag & Drop): das gilt.
            if self.session.is_some() {
                return;
            }
            match result {
                Ok(list) => {
                    let erstes = list.entries.first().cloned();
                    self.folder.dir = Some(dir);
                    self.folder.list = Some(list);
                    self.folder.unreadable = false;
                    if let Some(p) = erstes {
                        self.open_with(p, OpenOrigin::Start);
                    }
                }
                // Kein Ordner: als Datei oeffnen (fehlt sie, meldet das
                // `lumen-open`).
                Err(_) => self.open_with(dir, OpenOrigin::Start),
            }
            return;
        }
        if self.folder.listing.as_ref() == Some(&dir) {
            self.folder.listing = None;
        }
        if self.folder.dir.as_ref() != Some(&dir) {
            return;
        }
        match result {
            Ok(list) => {
                self.folder.list = Some(list);
                self.folder.unreadable = false;
            }
            Err(_) => {
                self.folder.list = None;
                self.folder.unreadable = true;
            }
        }
        self.folder.follow_name();
    }

    fn current(&mut self, generation: u64) -> Option<&mut Session> {
        self.session.as_mut().filter(|s| s.generation == generation)
    }

    /// Erste Stufe des neuen Bildes: das alte Bild weg.
    fn clear_stale(&mut self) {
        if self.renderer_stale {
            self.renderer.clear();
            self.renderer_stale = false;
        }
    }

    fn on_loader(&mut self, e: LoaderEvent<R::Prepared>) {
        match e {
            LoaderEvent::Preview { .. } => {}
            LoaderEvent::Editable {
                generation, meta, ..
            } => {
                let raw = self.current(generation).map(|s| {
                    s.decoded = true;
                    s.meta = Some(meta.clone());
                    is_raw_ext(&s.path)
                });
                let kamera = format!("{} {}", meta.make, meta.model);
                if raw == Some(true) && !kamera.trim().is_empty() {
                    self.set_banner(Banner::new(BannerKind::CameraInfo, kamera.trim(), false));
                }
            }
            LoaderEvent::Full { generation } => {
                if let Some(s) = self.current(generation) {
                    s.full_available = true;
                }
            }
            LoaderEvent::FileSize { generation, size } => {
                if let Some(s) = self.current(generation) {
                    s.file_size = Some(size);
                }
            }
            LoaderEvent::Fingerprint {
                generation,
                fingerprint,
            } => self.on_fingerprint(generation, fingerprint),
            LoaderEvent::Finished { generation } => self.on_finished(generation),
            LoaderEvent::Failed { generation, error } => self.on_failed(generation, &error),
            LoaderEvent::PanicEnd { generation } => {
                if self.current(generation).is_some() {
                    self.fail(Some(strings::ERR_WORKER_PANIC.to_owned()));
                }
            }
            LoaderEvent::Prepared {
                generation,
                kind,
                value,
            } => {
                if self.current(generation).is_none() {
                    return;
                }
                self.clear_stale();
                self.renderer.install(value);
                if let Some(s) = self.current(generation) {
                    match kind {
                        PreparedKind::Preview => {
                            s.preview_installed = true;
                            if s.stage == Stage::Opening {
                                s.stage = Stage::Preview;
                            }
                        }
                        PreparedKind::Proxy => s.proxy_installed = true,
                    }
                }
                if kind == PreparedKind::Proxy {
                    self.dirty = true;
                }
            }
            LoaderEvent::PrepareFailed { generation, error } => {
                let Some(s) = self.current(generation) else {
                    return;
                };
                // Ohne Proxy wird das Bild nicht bearbeitbar; eine Vorschau bleibt.
                if s.stage == Stage::Opening {
                    s.stage = Stage::Failed;
                }
                self.clear_stale();
                self.remove_banner(BannerKind::Decoding);
                self.set_banner(Banner::error(error.0));
            }
        }
    }

    fn on_failed(&mut self, generation: u64, error: &RawError) {
        let Some(s) = self.current(generation) else {
            return;
        };
        if let RawError::UnsupportedCompression(c) = error
            && c.is_high_efficiency()
        {
            s.stage = Stage::He;
            self.clear_stale();
            self.remove_banner(BannerKind::Decoding);
            self.set_banner(Banner::new(BannerKind::He, strings::HE_NOTICE, false));
            return;
        }
        let fehlt = matches!(error, RawError::Io(e) if e.kind() == io::ErrorKind::NotFound);
        let (origin, pfad) = (s.origin, s.path.display().to_string());
        let text = if fehlt && origin == OpenOrigin::Nav {
            self.request_relist();
            Some(format!("{}{pfad}", strings::ERR_FILE_GONE_PREFIX))
        } else if fehlt {
            Some(format!("{}{pfad}", strings::ERR_FILE_NOT_FOUND_PREFIX))
        } else {
            raw_error_text(error)
        };
        self.fail(text);
    }

    /// Bild gescheitert: Fehlerbanner, eine gezeigte Vorschau bleibt.
    fn fail(&mut self, text: Option<String>) {
        if let Some(s) = self.session.as_mut() {
            s.stage = Stage::Failed;
        }
        self.clear_stale();
        self.remove_banner(BannerKind::Decoding);
        if let Some(t) = text {
            self.set_banner(Banner::error(t));
        }
    }

    /// Bearbeitbar, sobald Proxy hochgeladen und Begleitdatei gelesen sind
    /// (Spec „Ablauf je Bild“ 5). Wendet den gelesenen Stand an.
    fn try_become_editable(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if !s.ready_for_editing() {
            return;
        }
        s.stage = Stage::Editable;
        let path = s.path.clone();
        let file_size = s.file_size;
        let name = s.file_name();
        let (fingerprint, finished) = (s.fingerprint, s.finished);
        let info = s
            .sidecar
            .as_ref()
            .map(|l| LoadInfo::of(l, file_size))
            .unwrap_or(LoadInfo {
                kind: crate::autosave::LoadKind::Missing,
                disk: None,
                size: file_size,
            });
        let mut banner = None;
        match &s.sidecar {
            Some(Loaded::Ok { file, .. }) if Some(file.image.size) == file_size => {
                self.state.apply_edit_state(file.edit_state.clone());
            }
            Some(Loaded::Ok { file, .. }) => {
                self.sidecar_offer = Some(file.edit_state.clone());
                banner = Some(other_image_banner());
            }
            Some(Loaded::Newer { .. }) => {
                banner = Some(Banner::new(
                    BannerKind::Sidecar,
                    strings::SIDECAR_NEWER,
                    false,
                ));
            }
            Some(Loaded::Corrupt { .. }) => {
                banner = Some(Banner::new(
                    BannerKind::Sidecar,
                    format!(
                        "{}{name}{}",
                        strings::SIDECAR_CORRUPT_PREFIX,
                        strings::SIDECAR_CORRUPT_SUFFIX
                    ),
                    true,
                ));
            }
            Some(Loaded::Unreadable { .. }) => {
                banner = Some(Banner::new(
                    BannerKind::Sidecar,
                    strings::SIDECAR_UNREADABLE,
                    false,
                ));
            }
            Some(Loaded::Missing) | None => {}
        }
        // Ein noch nicht geschriebener Stand dieses Bildes (erneut geoeffnet)
        // gilt vor dem gelesenen.
        if let Some(eigen) = self
            .autosave
            .loaded(&path, info, &self.state.to_edit_state())
        {
            self.state.apply_edit_state(eigen);
        }
        self.remove_banner(BannerKind::Decoding);
        if let Some(b) = banner {
            self.set_banner(b);
        }
        if let Some(b) = pending_banner(&self.state) {
            self.set_banner(b);
        }
        self.dirty = true;
        self.events.emit(AppEvent::ImageOpened(path));
        if let Some(fp) = fingerprint {
            self.check_fingerprint(fp);
        } else if finished && let Some(e) = self.autosave.open_entry() {
            e.on_hash_missing();
        }
    }

    // ----- Autosave -----

    /// Reicht einen geaenderten Stand an den Autosave des offenen Bildes.
    fn note_edit(&mut self, now: Millis) {
        if !std::mem::take(&mut self.edited) || !self.editable() {
            return;
        }
        let s = self.state.to_edit_state();
        if let Some(e) = self.autosave.open_entry() {
            e.on_change(&s, now);
        }
    }

    /// Auftrag an `lumen-io`; `savedAt` = jetzt (beim Einreihen).
    fn send_write(&self, o: WriteOrder) {
        let file = SidecarFile {
            writer: WRITER.to_owned(),
            saved_at: rfc3339_utc_millis(SystemTime::now()),
            image: o.image,
            edit_state: o.edit_state,
        };
        self.io.send(IoJob::Write {
            photo: o.photo,
            file,
            expected: o.expected,
            backup_first: o.backup_first,
            ticket: o.ticket,
        });
    }

    /// Alle offenen Auftraege sofort (Beenden, Grafikfehler); offene Fragen
    /// gelten als „Trotzdem behalten“. Liefert die Zahl der Auftraege.
    pub fn write_all_now(&mut self) -> usize {
        let now = self.clock.now();
        self.state.flush();
        self.note_edit(now);
        let orders = self.autosave.on_quit(now);
        let n = orders.len();
        for o in orders {
            self.send_write(o);
        }
        n
    }

    fn on_focus_events(&mut self, ctx: &egui::Context, now: Millis) {
        let wechsel: Vec<bool> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::WindowFocused(f) => Some(*f),
                    _ => None,
                })
                .collect()
        });
        for fokus in wechsel {
            if fokus {
                // Spec „Konflikt“: beim Zurueckkehren des Fokus pruefen.
                if self.editable()
                    && let Some(s) = &self.session
                {
                    self.io.send(IoJob::Recheck(s.path.clone()));
                }
            } else {
                self.state.flush();
                self.autosave.on_focus_lost(now);
            }
        }
    }

    fn on_fingerprint(&mut self, generation: u64, fp: Fingerprint) {
        if let Some(i) = self.hash_wait.iter().position(|(g, _)| *g == generation) {
            let (_, photo) = self.hash_wait.swap_remove(i);
            // Dasselbe Bild ist wieder offen: dessen eigene Ladung liefert
            // den Fingerabdruck und laeuft ueber `check_fingerprint` (Banner).
            // Hier verbraucht, bliebe eine Frage ohne Banner offen.
            if self.reopened(&photo) {
                return;
            }
            if let Some(e) = self.autosave.entry(&photo) {
                let geaendert = e.unsaved();
                e.on_fingerprint(fp, geaendert);
            }
            return;
        }
        let Some(s) = self.current(generation) else {
            return;
        };
        s.fingerprint = Some(fp);
        if s.stage == Stage::Editable {
            self.check_fingerprint(fp);
        }
    }

    fn on_finished(&mut self, generation: u64) {
        if let Some(i) = self.hash_wait.iter().position(|(g, _)| *g == generation) {
            let (_, photo) = self.hash_wait.swap_remove(i);
            // Wie `on_fingerprint`: die neue Ladung entscheidet.
            if self.reopened(&photo) {
                return;
            }
            if let Some(e) = self.autosave.entry(&photo) {
                e.on_hash_missing();
            }
            return;
        }
        let Some(s) = self.current(generation) else {
            return;
        };
        s.finished = true;
        if s.stage == Stage::Editable
            && s.fingerprint.is_none()
            && let Some(e) = self.autosave.open_entry()
        {
            e.on_hash_missing();
        }
    }

    /// `photo` (aus `hash_wait`, also eine alte Ladung) ist wieder das
    /// offene Bild.
    fn reopened(&self, photo: &Path) -> bool {
        self.session.as_ref().is_some_and(|s| s.path == photo)
    }

    /// Fingerabdruck des offenen Bildes gegen den der Begleitdatei (Spec
    /// „Fingerabdruck später prüfen“).
    fn check_fingerprint(&mut self, fp: Fingerprint) {
        let Some(e) = self.autosave.open_entry() else {
            return;
        };
        let geaendert = e.unsaved();
        match e.on_fingerprint(fp, geaendert) {
            FingerprintOutcome::Match => {}
            FingerprintOutcome::ForeignUnchanged => {
                // Wie „anderes Bild“: Standard, Verlauf leer.
                self.sidecar_offer = self.loaded_sidecar_state();
                self.state
                    .apply_edit_state(EditorState::new().to_edit_state());
                let s = self.state.to_edit_state();
                if let Some(e) = self.autosave.open_entry() {
                    e.set_baseline(&s);
                }
                self.dirty = true;
                self.refresh_pending_banner();
                self.set_banner(other_image_banner());
            }
            FingerprintOutcome::ForeignChanged => {
                let mut b = Banner::new(
                    BannerKind::Sidecar,
                    strings::SIDECAR_MAYBE_OTHER_FILE,
                    false,
                );
                b.actions.push(BannerAction {
                    label: strings::SIDECAR_KEEP_ANYWAY,
                    command: banner_cmd::SIDECAR_KEEP_ANYWAY,
                    test_id: ids::SIDECAR_KEEP_ANYWAY,
                });
                b.actions.push(BannerAction {
                    label: strings::SIDECAR_DISCARD,
                    command: banner_cmd::SIDECAR_DISCARD,
                    test_id: ids::SIDECAR_DISCARD,
                });
                self.set_banner(b);
            }
        }
    }

    /// Stand der gelesenen Begleitdatei des offenen Bildes, falls gueltig.
    fn loaded_sidecar_state(&self) -> Option<ImageEditState> {
        match self.session.as_ref()?.sidecar.as_ref()? {
            Loaded::Ok { file, .. } => Some(file.edit_state.clone()),
            _ => None,
        }
    }

    fn refresh_pending_banner(&mut self) {
        match pending_banner(&self.state) {
            Some(b) => self.set_banner(b),
            None => self.remove_banner(BannerKind::PendingStages),
        }
    }

    fn is_open(&self, photo: &Path) -> bool {
        self.editable() && self.session.as_ref().is_some_and(|s| s.path == photo)
    }

    fn on_write_outcome(&mut self, photo: &Path, outcome: WriteOutcome) {
        if !self.is_open(photo) {
            // Fehler alter Bilder meldet nur der Speicherstatus.
            return;
        }
        match outcome {
            WriteOutcome::Saved | WriteOutcome::Failed => {}
            WriteOutcome::Conflict { foreign: Some(f) } => {
                // Spec „Konflikt“: eigener Stand wird geschrieben, der fremde
                // bleibt bis zum Bildwechsel uebernehmbar.
                self.foreign = Some(f);
                let mut b = Banner::new(BannerKind::Sidecar, strings::SIDECAR_CHANGED_KEPT, true);
                b.actions.push(BannerAction {
                    label: strings::SIDECAR_TAKE_FOREIGN,
                    command: banner_cmd::SIDECAR_TAKE_FOREIGN,
                    test_id: ids::SIDECAR_TAKE_FOREIGN,
                });
                self.set_banner(b);
            }
            WriteOutcome::Conflict { foreign: None } => {}
            WriteOutcome::Blocked(b) => self.blocked_banner(b),
        }
    }

    fn blocked_banner(&mut self, b: Block) {
        let text = match b {
            Block::Newer => strings::SIDECAR_NEWER,
            Block::Unreadable => strings::SIDECAR_UNREADABLE,
            Block::AwaitingFingerprint | Block::AwaitingAnswer => return,
        };
        self.set_banner(Banner::new(BannerKind::Sidecar, text, false));
    }

    /// Begleitdatei nach Fokus-Rueckkehr neu gelesen (Spec „Konflikt“).
    fn on_recheck(&mut self, photo: &Path, loaded: Loaded, now: Millis) {
        if !self.is_open(photo) {
            return;
        }
        let Some(e) = self.autosave.open_entry() else {
            return;
        };
        let erwartet = e.expected();
        match loaded {
            // Geloescht ist kein Konflikt; beim naechsten Schreiben neu.
            Loaded::Missing => {}
            Loaded::Ok { file, disk, .. } => {
                if Some(disk) == erwartet {
                    return;
                }
                if e.unsaved() {
                    // Eigene Aenderung offen: sofort schreiben, der Store
                    // meldet den Konflikt, der eigene Stand gewinnt.
                    e.on_focus_lost(now);
                    return;
                }
                e.set_expected(Some(disk));
                self.state
                    .apply_external_edit(file.edit_state, CoreMillis(now));
                let s = self.state.to_edit_state();
                if let Some(e) = self.autosave.open_entry() {
                    e.set_baseline(&s);
                }
                self.dirty = true;
                self.refresh_pending_banner();
                self.set_banner(Banner::new(
                    BannerKind::Sidecar,
                    strings::SIDECAR_CHANGED_RELOADED,
                    true,
                ));
            }
            Loaded::Newer { disk, .. } => {
                if Some(disk) != erwartet {
                    e.set_blocked(Block::Newer);
                    self.blocked_banner(Block::Newer);
                }
            }
            Loaded::Unreadable { .. } => {
                e.set_blocked(Block::Unreadable);
                self.blocked_banner(Block::Unreadable);
            }
            // Wird vor dem naechsten Schreiben gesichert (Store).
            Loaded::Corrupt { .. } => {}
        }
    }

    // ----- Knoepfe im Begleitdatei-Banner -----

    fn sidecar_apply_anyway(&mut self) {
        let now = self.clock.now();
        self.note_edit(now);
        let Some(s) = self.sidecar_offer.take() else {
            return;
        };
        self.state.apply_external_edit(s, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
        self.remove_banner(BannerKind::Sidecar);
        self.refresh_pending_banner();
    }

    fn sidecar_keep_anyway(&mut self) {
        let now = self.clock.now();
        self.note_edit(now);
        if let Some(e) = self.autosave.open_entry() {
            e.answer_keep(now);
        }
        self.remove_banner(BannerKind::Sidecar);
    }

    /// „Verwerfen“: Standard als ein Undo-Schritt, danach „anderes Bild“.
    fn sidecar_discard(&mut self) {
        let now = self.clock.now();
        self.note_edit(now);
        self.state
            .apply_external_edit(EditorState::new().to_edit_state(), CoreMillis(now));
        let s = self.state.to_edit_state();
        if let Some(e) = self.autosave.open_entry() {
            e.answer_discard(&s);
        }
        self.dirty = true;
        self.sidecar_offer = self.loaded_sidecar_state();
        self.refresh_pending_banner();
        self.set_banner(other_image_banner());
    }

    fn sidecar_take_foreign(&mut self) {
        let now = self.clock.now();
        self.note_edit(now);
        let Some(f) = self.foreign.take() else {
            return;
        };
        self.state.apply_external_edit(f, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
        self.remove_banner(BannerKind::Sidecar);
        self.refresh_pending_banner();
    }

    /// Proxy-Neuaufbau bei Groessen- oder DPR-Wechsel (Review Focus 1).
    fn check_rebuild(&mut self, ctx: &egui::Context, now: Millis) {
        let (groesse, dpr) = viewport_of(ctx);
        if groesse[0] > 0 && groesse[1] > 0 {
            self.viewport = Some((groesse, dpr));
        }
        self.rebuild.on_size(now, groesse, dpr);
        if self.session.is_none() {
            return;
        }
        let Some(edge) = self.rebuild.due(now) else {
            return;
        };
        if self.proxy_edge_override.is_some() {
            return;
        }
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if !matches!(s.stage, Stage::Opening | Stage::Preview | Stage::Editable)
            || !proxy_rebuild_needed(s.proxy_edge, edge)
        {
            return;
        }
        s.proxy_edge = edge;
        let generation = s.generation;
        self.loader.rebuild(generation, edge);
    }

    /// Rendert bei `dirty` (Spec „Gerendert wird nur bei `dirty`“).
    fn render(&mut self) {
        if !self.dirty {
            return;
        }
        let bereit = self
            .session
            .as_ref()
            .is_some_and(|s| s.stage == Stage::Editable && s.proxy_installed);
        if !bereit {
            return;
        }
        self.dirty = false;
        let p =
            DevelopParams::from_adjustments(&self.state.adjustments).with_bypass(self.state.bypass);
        let mut fehler = self.renderer.render(Target::Full, &p).err();
        if self.compare {
            let vorher = p.with_bypass(true);
            fehler = fehler.or(self.renderer.render(Target::Before, &vorher).err());
        }
        if let Some(e) = fehler {
            self.set_banner(Banner::error(e.0));
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self
            .folder
            .name
            .as_ref()
            .map(|n| n.to_string_lossy().into_owned())
            .or_else(|| self.session.as_ref().map(Session::file_name));
        let titel = match name {
            Some(n) => format!("{n}{}", strings::WINDOW_TITLE_SUFFIX),
            None => strings::APP_NAME.to_owned(),
        };
        if titel != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(titel.clone()));
            self.title = titel;
        }
    }

    /// Bestellt einen Frame zur naechsten Frist (Verlauf, gehaltene Taste,
    /// Neuaufbau, Einstellungen); ohne sie liefe `logic()` erst bei der
    /// naechsten Eingabe wieder.
    fn schedule(&self, ctx: &egui::Context, now: Millis) {
        let mut fristen = vec![
            self.state.next_deadline().map(|m| m.0),
            self.folder.open_due,
            self.autosave.next_deadline(),
        ];
        if self.session.is_some() {
            fristen.push(self.rebuild.next_deadline());
        }
        let naechste = fristen.into_iter().flatten().min();
        if let Some(t) = naechste {
            ctx.request_repaint_after(std::time::Duration::from_millis(t.saturating_sub(now)));
        }
        if let Some(rest) = self.settings_writer.due_in() {
            ctx.request_repaint_after(rest);
        }
    }

    /// Menueleiste aus dem Befehlsbus.
    fn menu_model(&self) -> ui::MenuModel {
        ui::MenuModel::new(
            &self.commands,
            &self.command_env(),
            ui::HistoryAvail {
                can_undo: self.state.can_undo(),
                can_redo: self.state.can_redo(),
            },
        )
    }

    // ----- Zeichnen -----

    fn draw_banners(&self, ui: &mut egui::Ui) -> (Option<BannerKind>, Option<&'static str>) {
        let mut schliessen = None;
        let mut befehl = None;
        for b in &self.banners {
            ui.horizontal(|ui| {
                let farbe = if b.kind == BannerKind::Error {
                    theme::STONE_200
                } else {
                    theme::STONE_400
                };
                let r = ui.label(RichText::new(&b.text).color(farbe));
                ui::a11y::set_test_id(ui.ctx(), r.id, banner_test_id(b.kind));
                for a in &b.actions {
                    let k = ui.button(a.label);
                    ui::a11y::set_test_id(ui.ctx(), k.id, a.test_id);
                    if k.clicked() {
                        befehl = Some(a.command);
                    }
                }
                if b.closable {
                    let k = ui
                        .button(strings::BANNER_DISMISS)
                        .on_hover_text(strings::BANNER_DISMISS_LABEL);
                    if b.kind == BannerKind::Error {
                        ui::a11y::set_test_id(ui.ctx(), k.id, ids::EDITOR_ERROR_DISMISS);
                    }
                    if k.clicked() {
                        schliessen = Some(b.kind);
                    }
                }
            });
        }
        (schliessen, befehl)
    }

    /// Bild in der Mitte: Proxy-Render, sonst Vorschau, sonst das alte Bild
    /// abgedunkelt; `false` ohne etwas zum Zeigen.
    fn draw_image(&self, ui: &mut egui::Ui) -> bool {
        let stage = self.stage();
        let textur = match stage {
            Stage::Editable => self.renderer.texture(Target::Full),
            _ if self.renderer_stale => self
                .renderer
                .texture(Target::Full)
                .or_else(|| self.renderer.preview_texture()),
            _ => self.renderer.preview_texture(),
        };
        let Some((id, [w, h])) = textur else {
            return false;
        };
        let dunkel = self.renderer_stale || stage == Stage::Failed;
        let bild = egui::Image::new(egui::load::SizedTexture::new(
            id,
            egui::vec2(w as f32, h as f32),
        ))
        .shrink_to_fit()
        .tint(if dunkel {
            Color32::from_gray(110)
        } else {
            Color32::WHITE
        });
        ui.centered_and_justified(|ui| {
            let r = ui.add(bild);
            ui::a11y::set_test_id(ui.ctx(), r.id, ids::EDITOR_CANVAS);
        });
        true
    }
}

impl<R: Renderer> eframe::App for LumenApp<R> {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let modell = self.menu_model();
        let menu = egui::Panel::top("lumen-menu")
            .show(ui, |ui| ui::menu_bar(ui, &modell))
            .inner;
        let position = self.position_text();
        if !position.is_empty() {
            egui::Panel::bottom("lumen-status").show(ui, |ui| {
                let r = ui.label(RichText::new(&position).color(theme::STONE_400));
                ui::a11y::set_test_id(ui.ctx(), r.id, ids::EDITOR_FOLDER_POSITION);
            });
        }
        let (leer, schliessen, banner_befehl) = egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::STONE_950))
            .show(ui, |ui| {
                let (s, b) = self.draw_banners(ui);
                let leer = if self.draw_image(ui) {
                    false
                } else {
                    ui::empty_state(ui, self.drop_hint)
                };
                (leer, s, b)
            })
            .inner;
        if let Some(k) = schliessen {
            self.dismiss_banner(k);
        }
        let befehl = menu.or(banner_befehl).or(leer.then_some(cmd::FILE_OPEN));
        if let Some(c) = befehl.and_then(|c| self.dispatch(c))
            && c == cmd::FILE_QUIT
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
