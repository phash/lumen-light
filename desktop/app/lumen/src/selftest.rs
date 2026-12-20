//! `lumen --selftest PFAD` (Plan Task 21, Ruling 8 und 18).
//!
//! Oeffnet das Bild ueber die normale App (Proxy-Kante 512 wie die
//! Goldens), wartet auf `Editable` (hoechstens 120 s), setzt die Geometrie
//! zurueck (Profil-Automatik, N4) und das Set `curve-s`, rendert `Full`, vergleicht die groesste Kanalabweichung mit
//! `<goldens>/<Fixture>/curve-s.png` (<= 2/255, kein dE im Produktionscode),
//! laesst den Autosave die Begleitdatei schreiben und liest sie mit
//! `lumen_sidecar::load` zurueck. N4 (Plan Task 18, Schritt
//! `geometry_sidecar`): danach ersetzt er in dieser Begleitdatei den Stand
//! durch `geo-combo-pv1` (Zuschnitt, Winkel, Linse, zwei Masken), oeffnet das
//! Bild erneut ueber den normalen Weg, wartet, bis der Stand geladen ist,
//! rendert und vergleicht mit `<goldens>/<Fixture>/geo-combo-pv1.png`
//! (<= 2/255). Das Bild wird vorher in einen Temp-Ordner
//! kopiert: die Begleitdatei landet dort, nie neben dem Original. Danach
//! `selftest.json` im aktuellen Ordner (`{ ok, adapter, steps }`).
//!
//! Normal laeuft der Selbsttest im eframe-Fenster (Schritt `window`). Mit
//! `LUMEN_SELFTEST_HEADLESS=1` (Ruling 18) laufen dieselben Schritte ueber
//! `Gpu::headless` + `WgpuRenderer` ohne eframe; `window` ist dann
//! `ok: false`, „nicht pruefbar“, und zaehlt nicht gegen den Bericht.
//! N8 (Task 10, Schritt `export`): danach exportiert der echte
//! `ExportWorker` die Bildkopie (Stand aus ihrer Begleitdatei) mit der
//! Vorgabe Web nach `<Temp-Ordner>/Export/` und prueft Datei (JPEG, Name),
//! sRGB-ICC, EXIF und die lange Kante.
//! Ein Waechter-Thread schreibt nach `GESAMT_S` den Stand und beendet den
//! Prozess (Fenster ohne Frames, haengendes Laden).

pub mod catalog;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::AdjustmentsInput;
use lumen_core::editor::keys::cmd;
use lumen_export::{EXPORT_DIR, Preset, Size, Target as ExportTarget};
use lumen_gpu::sched::SystemSchedClock;
use lumen_gpu::{Gpu, GpuScheduler, ReadbackData};
use lumen_raw::DecoderRegistry;
use lumen_sidecar::{Loaded, Location, SidecarFile, app_dirs};
use serde::Serialize;

use crate::app::{AppDeps, LumenApp};
use crate::clock::SystemClock;
use crate::export_worker::{ExportBackend, ExportEvent, ExportItem, ExportWorker};
use crate::render::{ReadbackRequest, Renderer, Target, WgpuRenderer};
use crate::session::{BannerKind, Stage};
use crate::{cli, device, renderer_from, strings};

/// Ergebnisdatei im aktuellen Ordner.
pub const FILE_NAME: &str = "selftest.json";
/// Umgebungsvariable fuer den Lauf ohne Fenster (Ruling 18).
pub const ENV_HEADLESS: &str = "LUMEN_SELFTEST_HEADLESS";
/// Schritte in dieser Reihenfolge.
pub const STEPS: [&str; 10] = [
    "window",
    "open",
    "editable",
    "render_curve_s",
    "golden_compare",
    "sidecar_roundtrip",
    "geometry_sidecar",
    "data_dir_localappdata",
    "software_adapter",
    "export",
];
/// Detail des Schritts `window` ohne eframe (zaehlt nicht als Fehler).
pub const NICHT_PRUEFBAR: &str = "nicht pruefbar";
/// Detail eines Schritts, der nicht lief.
pub const NICHT_AUSGEFUEHRT: &str = "nicht ausgefuehrt";
/// Lange Kante der Goldens (Proxy-Kante im Selbsttest).
pub const GOLDEN_EDGE: u32 = 512;
/// Golden-Set des Selbsttests.
pub const SET: &str = "curve-s";
/// Golden-Set des Schritts `geometry_sidecar` (Geometrie und Masken, N4).
pub const GEOMETRY_SET: &str = "geo-combo-pv1";
/// Groesste erlaubte Kanalabweichung (wie `goldens.rs`).
pub const MAX_DEVIATION: u8 = 2;
/// Hoechstens so lange bis `Editable`.
pub const EDITABLE_S: u64 = 120;
/// Hoechstens so lange auf die Begleitdatei.
pub const SIDECAR_S: u64 = 60;
/// Hoechstens so lange auf einen Readback.
pub const READBACK_S: u64 = 30;
/// Hoechstens so lange auf den Export (N8, Vorgabe Web; WARP ist langsam).
pub const EXPORT_S: u64 = 240;
/// Waechter: danach Bericht schreiben und den Prozess beenden (N8: plus
/// `EXPORT_S`).
pub const GESAMT_S: u64 = 300 + EXPORT_S;

/// Ein Schritt im Bericht.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

/// Inhalt von `selftest.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SelftestReport {
    pub ok: bool,
    pub adapter: String,
    pub steps: Vec<Step>,
}

impl SelftestReport {
    /// Alle Schritte aus `STEPS`, keiner gelaufen.
    pub fn new(adapter: &str) -> SelftestReport {
        SelftestReport {
            ok: false,
            adapter: adapter.to_owned(),
            steps: STEPS
                .iter()
                .map(|n| Step {
                    name: (*n).to_owned(),
                    ok: false,
                    detail: NICHT_AUSGEFUEHRT.to_owned(),
                })
                .collect(),
        }
    }

    /// Setzt einen Schritt (unbekannte Namen werden ignoriert).
    pub fn set(&mut self, name: &str, ok: bool, detail: impl Into<String>) {
        if let Some(s) = self.steps.iter_mut().find(|s| s.name == name) {
            s.ok = ok;
            s.detail = detail.into();
        }
    }

    pub fn step(&self, name: &str) -> Option<&Step> {
        self.steps.iter().find(|s| s.name == name)
    }

    /// `ok` = alle Schritte ok; `window` mit „nicht pruefbar“ (ohne eframe,
    /// Ruling 18) zaehlt nicht.
    pub fn finish(&mut self) {
        self.ok = self
            .steps
            .iter()
            .all(|s| s.ok || (s.name == STEPS[0] && s.detail == NICHT_PRUEFBAR));
    }

    pub fn to_json(&self) -> String {
        // Ein reiner Datentyp laesst sich immer serialisieren.
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, self.to_json() + "\n")
    }
}

/// `LUMEN_SELFTEST_HEADLESS=1`.
pub fn headless_from_env() -> bool {
    std::env::var(ENV_HEADLESS).is_ok_and(|v| v.trim() == "1")
}

type Shared = Arc<Mutex<SelftestReport>>;

fn lock(r: &Shared) -> std::sync::MutexGuard<'_, SelftestReport> {
    r.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Fuehrt den Selbsttest aus, schreibt `selftest.json` in den aktuellen
/// Ordner und liefert den Bericht (Exit-Code: `ok`).
pub fn run(path: PathBuf, headless: bool) -> SelftestReport {
    let report: Shared = Arc::new(Mutex::new(SelftestReport::new("")));
    let fertig = Arc::new(AtomicBool::new(false));
    waechter(Arc::clone(&report), Arc::clone(&fertig));
    let tmp = eigener_temp_ordner(&std::env::temp_dir(), zufallsnamen());
    let ablauf = match &tmp {
        Ok(t) => Ablauf::new(&path, t, Arc::clone(&report)),
        Err(e) => Err(format!("Temp-Ordner: {e}")),
    };
    let photo = ablauf.as_ref().ok().map(|a| a.photo.clone());
    match ablauf {
        Ok(ablauf) => {
            if headless {
                lock(&report).set(STEPS[0], false, NICHT_PRUEFBAR);
                ohne_fenster(ablauf);
            } else {
                mit_fenster(ablauf, &report);
            }
        }
        Err(e) => lock(&report).set("open", false, e),
    }
    if let Some(photo) = photo.filter(|p| p.is_file()) {
        let (ok, detail) = pruefe_export(&photo);
        lock(&report).set("export", ok, detail);
    }
    fertig.store(true, Ordering::SeqCst);
    let mut r = lock(&report).clone();
    r.finish();
    ausgeben(&r);
    if let Ok(t) = &tmp {
        let _ = std::fs::remove_dir_all(t);
    }
    r
}

/// Legt fuer die Bildkopie einen neuen Ordner unter `basis` an, unter dem
/// ersten freien der `namen` (Final-Review 4). Nie `create_dir_all`, nie ein
/// vorhandener Pfad: ein Ordner oder Symlink, den ein anderer Nutzer im
/// gemeinsamen Temp-Ordner vorher angelegt hat, ist `AlreadyExists` und der
/// naechste Name kommt dran. Unix: 0700.
fn eigener_temp_ordner(
    basis: &Path,
    namen: impl Iterator<Item = String>,
) -> std::io::Result<PathBuf> {
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    let mut belegt = None;
    for name in namen {
        let p = basis.join(name);
        match b.create(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => belegt = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(belegt.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::AlreadyExists, "kein freier Name")
    }))
}

/// Acht Namen `lumen-selftest-<pid>-<32 Hex>`; der Zufall kommt aus
/// `RandomState` (Schluessel vom Betriebssystem), kein neues Crate.
fn zufallsnamen() -> impl Iterator<Item = String> {
    use std::hash::BuildHasher;
    let pid = std::process::id();
    (0..8).map(move |i| {
        let jetzt = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let a = std::collections::hash_map::RandomState::new().hash_one((pid, i, jetzt));
        let b = std::collections::hash_map::RandomState::new().hash_one((jetzt, i, pid));
        format!("lumen-selftest-{pid}-{a:016x}{b:016x}")
    })
}

fn ausgeben(r: &SelftestReport) {
    let ziel = PathBuf::from(FILE_NAME);
    if let Err(e) = r.write(&ziel) {
        eprintln!("selftest: {}: {e}", ziel.display());
    }
    for s in &r.steps {
        eprintln!(
            "selftest: {} {} {}",
            s.name,
            if s.ok { "ok" } else { "FEHLER" },
            s.detail
        );
    }
    eprintln!("selftest: ok={} adapter={}", r.ok, r.adapter);
}

/// Nach `GESAMT_S` ohne Ende: Stand schreiben und mit 1 beenden.
fn waechter(report: Shared, fertig: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new()
        .name("lumen-selftest-watchdog".into())
        .spawn(move || {
            let bis = Instant::now() + Duration::from_secs(GESAMT_S);
            while Instant::now() < bis {
                if fertig.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            if fertig.load(Ordering::SeqCst) {
                return;
            }
            let mut r = lock(&report).clone();
            for s in &mut r.steps {
                if !s.ok && s.detail == NICHT_AUSGEFUEHRT {
                    s.detail = format!("Zeitueberschreitung nach {GESAMT_S} s");
                }
            }
            r.finish();
            r.ok = false;
            ausgeben(&r);
            std::process::exit(1);
        });
}

fn deps(renderer: WgpuRenderer) -> AppDeps<WgpuRenderer> {
    AppDeps {
        renderer,
        clock: Arc::new(SystemClock::new()),
        registry: Arc::new(DecoderRegistry::with_builtin()),
        // Ausweichordner wie im echten Lauf (LUMEN_DATA_DIR lenkt um).
        data_dir: app_dirs::data_dir(),
        roots: None,
        // Die Einstellungen des Nutzers bleiben unberuehrt.
        settings_path: None,
        start: cli::Args::default(),
        proxy_edge_override: Some(GOLDEN_EDGE),
        open_tweak: None,
        restart_spawner: None,
        file_dialog: None,
        restarted: None,
        restart_at: None,
        restart_view: Default::default(),
        diag: None,
        // Selbsttest ohne Katalog (Editor wie N3).
        catalog: None,
        catalog_opener: None,
        volumes: None,
        reveal: None,
        thumbs: None,
        export: None,
        sharp: None,
        loupe_open: None,
        net: None,
        browser: None,
    }
}

/// eframe-Fenster mit der App; die Schritte laufen nach jedem `logic()`.
fn mit_fenster(ablauf: Ablauf, report: &Shared) {
    let ergebnis = eframe::run_native(
        strings::APP_NAME,
        device::native_options(),
        Box::new(move |cc| {
            let Some(renderer) = renderer_from(cc) else {
                return Err(device::NO_RENDER_STATE.into());
            };
            let app = LumenApp::new(cc, deps(renderer));
            Ok(Box::new(SelftestApp {
                inner: app,
                ablauf,
                frames: 0,
                quit: false,
            }))
        }),
    );
    if let Err(e) = ergebnis {
        lock(report).set(STEPS[0], false, format!("eframe: {e}"));
    }
}

/// Ohne eframe (Ruling 18): dieselben Schritte ueber `Gpu::headless`.
fn ohne_fenster(mut ablauf: Ablauf) {
    let gpu = match Gpu::headless() {
        Ok(g) => Arc::new(g),
        Err(e) => {
            lock(&ablauf.report).set("open", false, format!("keine GPU: {e}"));
            return;
        }
    };
    let egui = egui_wgpu::Renderer::new(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        egui_wgpu::RendererOptions::default(),
    );
    let renderer = WgpuRenderer::new(gpu, Arc::new(egui::mutex::RwLock::new(egui)));
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = LumenApp::new(&cc, deps(renderer));
    loop {
        app.tick_logic(&ctx);
        if ablauf.tick(&mut app) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for e in app.exit_sync() {
        eprintln!("selftest: {e}");
    }
}

/// eframe-App um `LumenApp`: alles wird durchgereicht, nach `logic()` laeuft
/// der naechste Schritt.
struct SelftestApp {
    inner: LumenApp<WgpuRenderer>,
    ablauf: Ablauf,
    /// Gezeichnete Frames (`ui()`-Aufrufe).
    frames: u64,
    quit: bool,
}

impl eframe::App for SelftestApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.inner.raw_input_hook(ctx, raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.inner.logic(ctx, frame);
        // Ein `logic()` nach dem ersten `ui()`: der erste Frame ist gezeichnet.
        if self.frames > 0 && !self.ablauf.window_ok {
            self.ablauf.window_ok = true;
            let r = ctx.content_rect();
            lock(&self.ablauf.report).set(
                STEPS[0],
                true,
                format!(
                    "erster Frame gezeichnet ({:.0}x{:.0})",
                    r.width(),
                    r.height()
                ),
            );
        }
        if self.ablauf.tick(&mut self.inner) && !self.quit {
            self.quit = true;
            self.inner.dispatch(cmd::FILE_QUIT);
        }
        ctx.request_repaint();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.inner.ui(ui, frame);
        self.frames += 1;
    }

    fn on_exit(&mut self) {
        self.inner.on_exit();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Start,
    Oeffnen,
    Bearbeitbar,
    Rendern,
    Speichern,
    /// Bild mit dem `geo-combo-pv1`-Stand erneut geoeffnet: warten, bis er
    /// geladen ist.
    GeoLaden,
    /// Stand geladen; ein `logic()` rendert, dann zuruecklesen.
    GeoRendern,
    Fertig,
}

/// Schrittfolge des Selbsttests (fuer Fenster und ohne Fenster gleich).
struct Ablauf {
    report: Shared,
    /// Kopie des Bildes im Temp-Ordner (Begleitdatei landet daneben).
    photo: PathBuf,
    /// Golden-Ordner des Fixtures (`<goldens>/<Dateistamm>`).
    golden_dir: PathBuf,
    phase: Phase,
    start: Instant,
    speichern_seit: Option<Instant>,
    /// Beginn des Schritts `geometry_sidecar`.
    geo_seit: Option<Instant>,
    /// Erwarteter Stand nach dem Laden (`normalized`).
    geo_soll: Option<ImageEditState>,
    window_ok: bool,
}

/// Golden-Wurzel: `LUMEN_REPO_ROOT/tests-fixtures/goldens`, sonst neben dem
/// Korpus-Ordner des Bildes (`raw-samples/../goldens`).
fn golden_root(original: &Path) -> PathBuf {
    match std::env::var_os("LUMEN_REPO_ROOT").filter(|v| !v.is_empty()) {
        Some(r) => PathBuf::from(r).join("tests-fixtures").join("goldens"),
        None => original
            .parent()
            .and_then(Path::parent)
            .unwrap_or(Path::new("."))
            .join("goldens"),
    }
}

impl Ablauf {
    fn new(original: &Path, tmp: &Path, report: Shared) -> Result<Ablauf, String> {
        let (Some(name), Some(stamm)) = (original.file_name(), original.file_stem()) else {
            return Err(format!("kein Dateiname: {}", original.display()));
        };
        let golden_dir = golden_root(original).join(stamm);
        // `tmp` hat `eigener_temp_ordner` frisch angelegt.
        let photo = tmp.join(name);
        std::fs::copy(original, &photo)
            .map_err(|e| format!("{} kopieren: {e}", original.display()))?;
        Ok(Ablauf {
            report,
            photo,
            golden_dir,
            phase: Phase::Start,
            start: Instant::now(),
            speichern_seit: None,
            geo_seit: None,
            geo_soll: None,
            window_ok: false,
        })
    }

    fn set(&self, name: &str, ok: bool, detail: impl Into<String>) {
        lock(&self.report).set(name, ok, detail);
    }

    fn abgelaufen(&self) -> bool {
        self.start.elapsed() > Duration::from_secs(EDITABLE_S)
    }

    fn geo_abgelaufen(&self) -> bool {
        self.geo_seit
            .is_some_and(|t| t.elapsed() > Duration::from_secs(EDITABLE_S))
    }

    /// Ersetzt in der eben geschriebenen Begleitdatei (neben der Bildkopie,
    /// Fingerabdruck und Groesse passen also) den Stand durch
    /// `geometry_edit_state()` und liefert den erwarteten geladenen Stand.
    fn schreibe_geometrie_begleitdatei(&self) -> Result<ImageEditState, String> {
        let stand = geometry_edit_state()?;
        let file = match lumen_sidecar::load(&self.photo, app_dirs::data_dir().as_deref()) {
            Loaded::Ok {
                file,
                at: Location::Beside,
                ..
            } => file,
            other => return Err(format!("Begleitdatei fuer den Stand: {other:?}")),
        };
        let neu = SidecarFile {
            edit_state: stand.clone(),
            ..file
        };
        let ziel = lumen_sidecar::beside_path(&self.photo);
        lumen_sidecar::write_atomic(&ziel, &lumen_sidecar::to_bytes(&neu), |_| Ok(()))
            .map_err(|e| format!("{}: {e}", ziel.display()))?;
        Ok(stand.normalized())
    }

    /// Naechster Schritt nach einem `logic()`; `true` = fertig.
    fn tick(&mut self, app: &mut LumenApp<WgpuRenderer>) -> bool {
        if self.phase == Phase::Fertig {
            return true;
        }
        if lock(&self.report).adapter.is_empty() {
            lock(&self.report).adapter = app.renderer().adapter().name;
        }
        if let Some(p) = app.lost_page() {
            let name = self.aktueller_schritt();
            self.set(name, false, format!("Grafikfehler: {}", p.text()));
            self.phase = Phase::Fertig;
            return true;
        }
        let stage = app.stage();
        match self.phase {
            Phase::Start => {
                app.open(self.photo.clone());
                self.phase = Phase::Oeffnen;
            }
            Phase::Oeffnen => match stage {
                Stage::Preview | Stage::Editable => {
                    self.set("open", true, format!("{stage:?} nach {} ms", self.ms()));
                    self.phase = Phase::Bearbeitbar;
                }
                Stage::Failed | Stage::He => {
                    self.set("open", false, format!("{stage:?}: {}", banner_texte(app)));
                    self.phase = Phase::Fertig;
                }
                Stage::Empty | Stage::Opening if self.abgelaufen() => {
                    self.set("open", false, format!("Zeitueberschreitung ({stage:?})"));
                    self.phase = Phase::Fertig;
                }
                Stage::Empty | Stage::Opening => {}
            },
            Phase::Bearbeitbar => match stage {
                Stage::Editable => {
                    self.set("editable", true, format!("nach {} ms", self.ms()));
                    let (ok, detail) = pruefe_datenordner();
                    self.set("data_dir_localappdata", ok, detail);
                    let a = app.renderer().adapter();
                    let banner = app.banner(BannerKind::Software).is_some();
                    self.set(
                        "software_adapter",
                        software_adapter_ok(&a.name, a.software, banner),
                        format!("{} (software: {}, Banner: {banner})", a.name, a.software),
                    );
                    match crate::diag::set_adjustments(SET) {
                        Ok(set) => {
                            // Das Golden hat keine Geometrie; die
                            // Profil-Automatik (N4) setzt beim Oeffnen einer
                            // RAW-Datei mit Profil-Treffer aber die Linse.
                            // „Geometrie zurücksetzen“ wie der Nutzer.
                            app.reset_geometry();
                            app.apply_adjustments(&AdjustmentsInput::from(&set));
                            self.phase = Phase::Rendern;
                        }
                        Err(e) => {
                            self.set("render_curve_s", false, e);
                            self.phase = Phase::Fertig;
                        }
                    }
                }
                Stage::Failed | Stage::He => {
                    self.set(
                        "editable",
                        false,
                        format!("{stage:?}: {}", banner_texte(app)),
                    );
                    self.phase = Phase::Fertig;
                }
                _ if self.abgelaufen() => {
                    self.set(
                        "editable",
                        false,
                        format!("Zeitueberschreitung nach {EDITABLE_S} s ({stage:?})"),
                    );
                    self.phase = Phase::Fertig;
                }
                _ => {}
            },
            Phase::Rendern => {
                // Der `logic()` davor hat mit `curve-s` gerendert (dirty).
                match lies_full(app) {
                    Ok(d) => {
                        self.set("render_curve_s", true, format!("{}x{}", d.width, d.height));
                        let (ok, detail) = vergleiche_golden(&self.golden_dir, SET, &d);
                        self.set("golden_compare", ok, detail);
                    }
                    Err(e) => self.set("render_curve_s", false, e),
                }
                app.write_all_now();
                self.speichern_seit = Some(Instant::now());
                self.phase = Phase::Speichern;
            }
            Phase::Speichern => {
                if let Some((ok, detail)) = self.pruefe_begleitdatei(app) {
                    self.set("sidecar_roundtrip", ok, detail);
                    self.geo_seit = Some(Instant::now());
                    match self.schreibe_geometrie_begleitdatei() {
                        Ok(soll) => {
                            self.geo_soll = Some(soll);
                            app.open(self.photo.clone());
                            self.phase = Phase::GeoLaden;
                        }
                        Err(e) => {
                            self.set("geometry_sidecar", false, e);
                            self.phase = Phase::Fertig;
                        }
                    }
                }
            }
            Phase::GeoLaden => {
                let geladen = stage == Stage::Editable
                    && self.geo_soll.as_ref().is_some_and(|soll| {
                        serde_json::to_value(app.state().to_edit_state()).ok()
                            == serde_json::to_value(soll).ok()
                    });
                if geladen {
                    self.phase = Phase::GeoRendern;
                } else if matches!(stage, Stage::Failed | Stage::He) {
                    self.set(
                        "geometry_sidecar",
                        false,
                        format!("{stage:?}: {}", banner_texte(app)),
                    );
                    self.phase = Phase::Fertig;
                } else if self.geo_abgelaufen() {
                    self.set(
                        "geometry_sidecar",
                        false,
                        format!(
                            "Stand nach {EDITABLE_S} s nicht geladen ({stage:?}, Banner: {})",
                            banner_texte(app)
                        ),
                    );
                    self.phase = Phase::Fertig;
                }
            }
            Phase::GeoRendern => {
                // Der `logic()` davor hat mit dem geladenen Stand gerendert.
                let (ok, detail) = match lies_full(app) {
                    Ok(d) => vergleiche_golden(&self.golden_dir, GEOMETRY_SET, &d),
                    Err(e) => (false, e),
                };
                self.set("geometry_sidecar", ok, detail);
                self.phase = Phase::Fertig;
            }
            Phase::Fertig => {}
        }
        self.phase == Phase::Fertig
    }

    fn ms(&self) -> u128 {
        self.start.elapsed().as_millis()
    }

    /// Schritt, dem ein Abbruch in der aktuellen Phase gehoert.
    fn aktueller_schritt(&self) -> &'static str {
        match self.phase {
            Phase::Start | Phase::Oeffnen => "open",
            Phase::Bearbeitbar => "editable",
            Phase::Rendern => "render_curve_s",
            Phase::Speichern => "sidecar_roundtrip",
            Phase::GeoLaden | Phase::GeoRendern | Phase::Fertig => "geometry_sidecar",
        }
    }

    /// `None` = weiter warten. Fertig, sobald der Autosave des Bildes keine
    /// Arbeit mehr hat: Begleitdatei lesen und mit dem Stand vergleichen.
    fn pruefe_begleitdatei(&self, app: &LumenApp<WgpuRenderer>) -> Option<(bool, String)> {
        let seit = self.speichern_seit.unwrap_or(self.start);
        let eintrag = app.autosave().get(&self.photo);
        if let Some(e) = eintrag
            && let crate::autosave::SaveStatus::Failed { file_name } = e.status()
        {
            return Some((false, format!("Schreiben scheiterte: {file_name}")));
        }
        if !eintrag.is_some_and(|e| !e.has_pending_work()) {
            if seit.elapsed() > Duration::from_secs(SIDECAR_S) {
                return Some((false, format!("Zeitueberschreitung nach {SIDECAR_S} s")));
            }
            return None;
        }
        let data_dir = app_dirs::data_dir();
        let erwartet = serde_json::to_value(app.state().to_edit_state()).ok();
        Some(
            match lumen_sidecar::load(&self.photo, data_dir.as_deref()) {
                Loaded::Ok { file, at, .. } => {
                    let gelesen = serde_json::to_value(&file.edit_state).ok();
                    let gleich = gelesen.is_some() && gelesen == erwartet;
                    let ort = match at {
                        Location::Beside => lumen_sidecar::beside_path(&self.photo),
                        Location::Fallback => PathBuf::from("Ausweichordner"),
                    };
                    (
                        gleich && at == Location::Beside,
                        format!(
                            "{} ({})",
                            ort.display(),
                            if gleich {
                                "Stand gleich"
                            } else {
                                "Stand verschieden"
                            }
                        ),
                    )
                }
                other => (false, format!("gelesen: {other:?}")),
            },
        )
    }
}

/// Stand des Sets `GEOMETRY_SET` aus `sets.json` (Regler plus `edit`:
/// Zuschnitt, Winkel, Linse, Masken). Die Linse gilt als von Hand gesetzt,
/// damit die Profil-Automatik einer RAW-Datei sie nie ersetzt (sie greift bei
/// einer passenden Begleitdatei ohnehin nicht).
pub fn geometry_edit_state() -> Result<ImageEditState, String> {
    let set = crate::diag::set_value(GEOMETRY_SET)?;
    let mut v = set
        .get("edit")
        .cloned()
        .ok_or_else(|| format!("{GEOMETRY_SET}: kein edit"))?;
    let obj = v
        .as_object_mut()
        .ok_or_else(|| format!("{GEOMETRY_SET}: edit ist kein Objekt"))?;
    obj.insert("adjustments".to_owned(), set["adjustments"].clone());
    obj.insert(
        "manualLensOverride".to_owned(),
        serde_json::Value::Bool(true),
    );
    serde_json::from_value(v).map_err(|e| format!("{GEOMETRY_SET}: {e}"))
}

/// Schritt `export` (N8): exportiert `photo` ueber den echten
/// `ExportWorker` (eigenes headless-Geraet, eigener Scheduler) mit der
/// Vorgabe Web neben das Original und prueft die Datei.
fn pruefe_export(photo: &Path) -> (bool, String) {
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => return (false, format!("keine GPU: {e}")),
    };
    let sched = GpuScheduler::new(Arc::new(SystemSchedClock::new()));
    let notify: lumen_raw::Notify = Arc::new(|| {});
    let w = ExportWorker::spawn(
        gpu,
        sched,
        Arc::new(DecoderRegistry::with_builtin()),
        crate::catalog_bridge::system_cpu_budget(),
        app_dirs::data_dir(),
        notify,
    );
    let start = Instant::now();
    let job = w.start(
        vec![ExportItem::file(photo.to_path_buf())],
        Preset::Web.options(ExportTarget::BesideOriginal),
    );
    let mut out = None;
    let mut fehler = None;
    loop {
        let mut fertig = false;
        for e in w.poll() {
            match e {
                ExportEvent::ItemDone { out: o, .. } => out = Some(o),
                ExportEvent::ItemFailed { error, .. } => fehler = Some(format!("{error:?}")),
                ExportEvent::Finished { .. } => fertig = true,
                ExportEvent::Progress(_) => {}
            }
        }
        if fertig {
            break;
        }
        if start.elapsed() > Duration::from_secs(EXPORT_S) {
            w.cancel(job);
            return (false, format!("Zeitueberschreitung nach {EXPORT_S} s"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let ms = start.elapsed().as_millis();
    match out {
        Some(o) => match pruefe_export_datei(photo, &o) {
            Ok(d) => (true, format!("{d} nach {ms} ms")),
            Err(e) => (false, e),
        },
        None => (
            false,
            fehler.unwrap_or_else(|| "keine Datei exportiert".to_owned()),
        ),
    }
}

/// Prueft eine Web-Export-Datei von `photo`: liegt in `<Ordner>/Export/`,
/// Endung `jpg`, JPEG mit genau dem sRGB-ICC von `lumen-export` und EXIF
/// (lesbar, `Orientation` 1, kein GPS, `Software` „Lumen …“; Review r1
/// EB-7, frueher nur Bytesuche), lange Kante = Vorgabe Web.
pub fn pruefe_export_datei(photo: &Path, out: &Path) -> Result<String, String> {
    let soll = photo.parent().map(|p| p.join(EXPORT_DIR));
    if out.parent() != soll.as_deref() {
        return Err(format!("{}: nicht in {EXPORT_DIR}/", out.display()));
    }
    if out.extension().and_then(|e| e.to_str()) != Some("jpg") {
        return Err(format!("{}: Endung nicht jpg", out.display()));
    }
    let bytes = std::fs::read(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let enthaelt = |nadel: &[u8]| bytes.windows(nadel.len()).any(|w| w == nadel);
    if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Err(format!("{}: kein JPEG", out.display()));
    }
    if !enthaelt(b"ICC_PROFILE\0") {
        return Err(format!("{}: ohne ICC-Profil", out.display()));
    }
    if !enthaelt(b"Exif\0\0") {
        return Err(format!("{}: ohne EXIF", out.display()));
    }
    use image::ImageDecoder;
    let fehler = |e: image::ImageError| format!("{}: {e}", out.display());
    let mut dec =
        image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&bytes)).map_err(fehler)?;
    if dec.icc_profile().map_err(fehler)?.as_deref() != Some(lumen_export::SRGB_ICC) {
        return Err(format!(
            "{}: ICC-Profil nicht das sRGB-Profil",
            out.display()
        ));
    }
    let roh = dec
        .exif_metadata()
        .map_err(fehler)?
        .ok_or_else(|| format!("{}: ohne EXIF", out.display()))?;
    pruefe_export_exif(roh).map_err(|e| format!("{}: EXIF {e}", out.display()))?;
    let (w, h) = dec.dimensions();
    let kante = match Preset::Web.options(ExportTarget::BesideOriginal).size {
        Size::LongEdge(n) => n,
        Size::Original => w.max(h),
    };
    if w.max(h) != kante {
        return Err(format!(
            "{}: {w}x{h}, lange Kante nicht {kante}",
            out.display()
        ));
    }
    Ok(format!(
        "{} ({w}x{h}, {} KiB, ICC, EXIF)",
        out.display(),
        bytes.len() / 1024
    ))
}

/// EXIF einer Export-Datei: lesbar, `Orientation` 1, keine GPS-Felder,
/// `Software` beginnt mit „Lumen “.
fn pruefe_export_exif(roh: Vec<u8>) -> Result<(), String> {
    let e = exif::Reader::new()
        .read_raw(roh)
        .map_err(|e| format!("nicht lesbar ({e})"))?;
    let o = e
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0));
    if o != Some(1) {
        return Err(format!("Orientation {o:?} statt 1"));
    }
    if e.fields()
        .any(|f| f.tag.context() == exif::Context::Gps || f.tag == exif::Tag::GPSInfoIFDPointer)
    {
        return Err("mit GPS".into());
    }
    let software = e
        .get_field(exif::Tag::Software, exif::In::PRIMARY)
        .map(|f| f.display_value().to_string())
        .unwrap_or_default();
    if !software.trim_matches('"').starts_with("Lumen ") {
        return Err(format!("Software {software:?}"));
    }
    Ok(())
}

/// Name des DX12-WARP-Adapters (Windows-VM ohne GPU).
pub const WARP_NAME: &str = "Microsoft Basic Render Driver";

/// Schritt `software_adapter`: auf WARP (Name unabhaengig von
/// `is_software_adapter` erkannt) muessen Erkennung und Banner beide an
/// sein, sonst faellt eine kaputte WARP-Erkennung nicht auf. Auf anderen
/// Adaptern muessen Erkennung und Banner uebereinstimmen.
pub fn software_adapter_ok(name: &str, software: bool, banner: bool) -> bool {
    if name.contains(WARP_NAME) || name.contains("WARP") {
        software && banner
    } else {
        software == banner
    }
}

fn banner_texte(app: &LumenApp<WgpuRenderer>) -> String {
    let t: Vec<&str> = app.banners().iter().map(|b| b.text.as_str()).collect();
    t.join(" | ")
}

/// Readback von `Full`, blockierend (hoechstens `READBACK_S`).
fn lies_full(app: &mut LumenApp<WgpuRenderer>) -> Result<ReadbackData, String> {
    let r = app.renderer_mut();
    if r.texture(Target::Full).is_none() {
        return Err("kein Proxy installiert".to_owned());
    }
    if !r.request_readback(Target::Full, ReadbackRequest::Whole) {
        return Err("Readback belegt".to_owned());
    }
    let gpu = Arc::clone(r.gpu());
    let bis = Instant::now() + Duration::from_secs(READBACK_S);
    loop {
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let r = app.renderer_mut();
        r.poll();
        if let Some(x) = r.take_readback() {
            return x.map_err(|e| e.text);
        }
        if Instant::now() > bis {
            return Err(format!("Readback kam nicht nach {READBACK_S} s"));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Liest ein 8-bit-PNG (RGB oder RGBA) als RGBA.
pub fn read_png_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let decoder = png::Decoder::new(std::io::BufReader::new(f));
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let groesse = reader
        .output_buffer_size()
        .ok_or_else(|| format!("{}: zu gross", path.display()))?;
    let mut buf = vec![0; groesse];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if info.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "{}: {:?} statt 8 bit",
            path.display(),
            info.bit_depth
        ));
    }
    let data = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => return Err(format!("{}: Farbtyp {other:?}", path.display())),
    };
    Ok((info.width, info.height, rgba))
}

/// Groesste Abweichung ueber R, G, B (Alpha zaehlt nicht).
pub fn max_deviation(a: &[u8], b: &[u8]) -> u8 {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .map(|(x, y)| (0..3).map(|c| x[c].abs_diff(y[c])).max().unwrap_or(0))
        .max()
        .unwrap_or(0)
}

fn vergleiche_golden(dir: &Path, set: &str, d: &ReadbackData) -> (bool, String) {
    let pfad = dir.join(format!("{set}.png"));
    let (w, h, golden) = match read_png_rgba(&pfad) {
        Ok(x) => x,
        Err(e) => return (false, e),
    };
    if (w, h) != (d.width, d.height) || golden.len() != d.rgba.len() {
        return (
            false,
            format!("Groesse {}x{} statt {w}x{h}", d.width, d.height),
        );
    }
    let max = max_deviation(&d.rgba, &golden);
    (
        max <= MAX_DEVIATION,
        format!(
            "max {max}/255 (Grenze {MAX_DEVIATION}/255) gegen {}",
            pfad.display()
        ),
    )
}

/// `data_dir_localappdata`: unter Windows liegt der Datenordner der
/// Plattform unter `%LOCALAPPDATA%` und heisst `Lumen`; der aktive Ordner
/// ist `LUMEN_DATA_DIR`, wenn gesetzt, sonst dieser.
fn pruefe_datenordner() -> (bool, String) {
    let aktiv = app_dirs::data_dir();
    let plattform = app_dirs::platform_data_dir();
    let umgelenkt = std::env::var_os("LUMEN_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let aktiv_ok = aktiv.is_some() && aktiv == umgelenkt.clone().or(plattform.clone());
    let text = format!("Plattform {plattform:?}, aktiv {aktiv:?}");
    if cfg!(windows) {
        let lad = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let unter = match (&plattform, &lad) {
            (Some(p), Some(l)) => {
                let klein = |x: &Path| x.to_string_lossy().to_lowercase();
                klein(p).starts_with(&klein(l)) && p.file_name().is_some_and(|n| n == "Lumen")
            }
            _ => false,
        };
        (unter && aktiv_ok, format!("{text}, LOCALAPPDATA {lad:?}"))
    } else {
        (aktiv_ok, format!("{text} (kein Windows)"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selftest_schritte_vollstaendig() {
        let r = SelftestReport::new("Adapter");
        let namen: Vec<&str> = r.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            namen,
            [
                "window",
                "open",
                "editable",
                "render_curve_s",
                "golden_compare",
                "sidecar_roundtrip",
                "geometry_sidecar",
                "data_dir_localappdata",
                "software_adapter",
                "export",
            ]
        );
        assert_eq!(STEPS.len(), 10);
        assert!(r.steps.iter().all(|s| !s.ok), "anfangs nichts ok");
    }

    /// Stand des Schritts `geometry_sidecar`: Set `geo-combo-pv1` mit
    /// Zuschnitt, Winkel, Linse (von Hand, damit die Profil-Automatik ihn
    /// nicht anfasst) und zwei Masken.
    #[test]
    fn geometrie_stand_aus_set() {
        let s = geometry_edit_state().unwrap();
        assert_eq!(
            s.adjustments.process_version,
            Some(lumen_core::adjustments::ProcessVersion::V1)
        );
        assert_eq!(s.adjustments.exposure, 0.7);
        let c = s.crop.unwrap();
        assert_eq!((c.x0, c.y0, c.x1, c.y1), (0.05, 0.1, 0.9, 0.95));
        assert_eq!(s.straighten_angle, -0.04);
        let l = s.lens_correction.unwrap();
        assert_eq!((l.distortion, l.vignette), (-0.3, -0.4));
        assert!(s.manual_lens_override);
        assert_eq!(s.lens_profile_id, None);
        assert_eq!(s.masks.len(), 2);
        assert_eq!(GEOMETRY_SET, "geo-combo-pv1");
    }

    #[test]
    fn software_adapter_warp_braucht_banner() {
        let warp = "Microsoft Basic Render Driver";
        assert!(software_adapter_ok(warp, true, true));
        // Erkennung kaputt: kein Banner auf WARP darf nicht durchgehen.
        assert!(!software_adapter_ok(warp, false, false));
        assert!(!software_adapter_ok(warp, true, false));
        assert!(!software_adapter_ok(warp, false, true));
        assert!(!software_adapter_ok("WARP Adapter", false, false));
        // Andere Adapter: Erkennung und Banner muessen uebereinstimmen.
        assert!(software_adapter_ok("AMD Radeon 680M", false, false));
        assert!(software_adapter_ok("llvmpipe (LLVM 21)", true, true));
        assert!(!software_adapter_ok("AMD Radeon 680M", false, true));
        assert!(!software_adapter_ok("llvmpipe (LLVM 21)", true, false));
    }

    #[test]
    fn selftest_bericht_format() {
        let mut r = SelftestReport::new("Microsoft Basic Render Driver");
        for name in STEPS {
            r.set(name, true, "x");
        }
        r.set("golden_compare", false, "max 3/255");
        r.finish();
        let j: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(j["ok"], false);
        assert_eq!(j["adapter"], "Microsoft Basic Render Driver");
        let schritt = j["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "golden_compare")
            .unwrap();
        assert_eq!(schritt["ok"], false);
        assert_eq!(schritt["detail"], "max 3/255");

        // Alles ok: Bericht ok.
        r.set("golden_compare", true, "max 1/255");
        r.finish();
        assert!(r.ok);
        // Fenster ohne eframe (Ruling 18) laesst den Bericht ok.
        r.set("window", false, NICHT_PRUEFBAR);
        r.finish();
        assert!(r.ok);
        let j: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(j["ok"], true);
        assert_eq!(j["steps"][0]["ok"], false);
        // Ein gescheitertes Fenster dagegen nicht.
        r.set("window", false, "kein Frame");
        r.finish();
        assert!(!r.ok);
    }

    /// N8: Schritt `export` prueft Ordner, Endung, JPEG, ICC, EXIF und die
    /// lange Kante der Vorgabe Web.
    #[test]
    fn export_datei_pruefung() {
        let basis =
            std::env::temp_dir().join(format!("lumen-selftest-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&basis);
        let export = basis.join(EXPORT_DIR);
        std::fs::create_dir_all(&export).unwrap();
        let photo = basis.join("bild.nef");
        let meta = lumen_export::ExportMeta {
            make: "Nikon".into(),
            model: "D7100".into(),
            lens: None,
            captured_at: None,
            exposure_time: None,
            f_number: None,
            iso: None,
            focal_len: None,
        };
        let bild = |w: u32, h: u32| lumen_raw::Rgb16Image {
            width: w,
            height: h,
            data: vec![30_000; (w * h * 3) as usize],
        };
        let jpeg = |w, h, m: Option<&lumen_export::ExportMeta>| {
            lumen_export::encode(&bild(w, h), lumen_export::Format::Jpeg { quality: 85 }, m)
                .unwrap()
        };
        let gut = export.join("bild.jpg");
        std::fs::write(&gut, jpeg(2048, 16, Some(&meta))).unwrap();
        let d = pruefe_export_datei(&photo, &gut).unwrap();
        assert!(d.contains("2048x16") && d.contains("ICC, EXIF"), "{d}");
        // Falsche Groesse, ohne EXIF, kein JPEG, falscher Ordner/Endung.
        let klein = export.join("klein.jpg");
        std::fs::write(&klein, jpeg(1000, 16, Some(&meta))).unwrap();
        assert!(
            pruefe_export_datei(&photo, &klein)
                .unwrap_err()
                .contains("lange Kante")
        );
        let ohne = export.join("ohne.jpg");
        std::fs::write(&ohne, jpeg(2048, 16, None)).unwrap();
        assert!(
            pruefe_export_datei(&photo, &ohne)
                .unwrap_err()
                .contains("EXIF")
        );
        let kaputt = export.join("kaputt.jpg");
        std::fs::write(&kaputt, b"PNG").unwrap();
        assert!(
            pruefe_export_datei(&photo, &kaputt)
                .unwrap_err()
                .contains("kein JPEG")
        );
        let daneben = basis.join("bild.jpg");
        std::fs::write(&daneben, jpeg(2048, 16, Some(&meta))).unwrap();
        assert!(pruefe_export_datei(&photo, &daneben).is_err());
        let png = export.join("bild.png");
        std::fs::write(&png, jpeg(2048, 16, Some(&meta))).unwrap();
        assert!(
            pruefe_export_datei(&photo, &png)
                .unwrap_err()
                .contains("Endung")
        );
        // EB-7: falsches ICC-Profil bzw. fremdes EXIF (Software, GPS).
        let fremd = |icc: Vec<u8>, exif: Vec<u8>| {
            use image::ImageEncoder;
            let mut out = Vec::new();
            let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
            e.set_icc_profile(icc).unwrap();
            e.set_exif_metadata(exif).unwrap();
            e.write_image(
                &vec![128u8; 2048 * 16 * 3],
                2048,
                16,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
            out
        };
        let lumen_exif = lumen_export::exif_bytes(&meta, "Lumen 0.1.0");
        let icc = export.join("icc.jpg");
        std::fs::write(&icc, fremd(vec![0; 200], lumen_exif.clone())).unwrap();
        let f = pruefe_export_datei(&photo, &icc).unwrap_err();
        assert!(f.contains("ICC"), "{f}");
        let sw = export.join("software.jpg");
        let fremd_exif = lumen_export::exif_bytes(&meta, "Fremd 1.0");
        std::fs::write(&sw, fremd(lumen_export::SRGB_ICC.to_vec(), fremd_exif)).unwrap();
        let f = pruefe_export_datei(&photo, &sw).unwrap_err();
        assert!(f.contains("Software"), "{f}");
        // Gegenprobe: gleiche Bauart mit Lumen-EXIF und sRGB besteht.
        let ok = export.join("ok.jpg");
        std::fs::write(&ok, fremd(lumen_export::SRGB_ICC.to_vec(), lumen_exif)).unwrap();
        pruefe_export_datei(&photo, &ok).unwrap();
        let _ = std::fs::remove_dir_all(&basis);
    }

    /// Final-Review 4: nie ein vorhandener Pfad (Ordner oder Symlink), nur
    /// ein frisch angelegter Ordner (Unix 0700).
    #[test]
    fn temp_ordner_nie_vorhandener_pfad() {
        let basis =
            std::env::temp_dir().join(format!("lumen-selftest-unittest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&basis);
        std::fs::create_dir(&basis).unwrap();
        std::fs::create_dir(basis.join("a")).unwrap();
        std::fs::write(basis.join("a/fremd"), b"x").unwrap();
        std::fs::create_dir(basis.join("ziel")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(basis.join("ziel"), basis.join("b")).unwrap();
        #[cfg(not(unix))]
        std::fs::create_dir(basis.join("b")).unwrap();
        let namen = || ["a", "b", "c"].into_iter().map(String::from);

        let p = eigener_temp_ordner(&basis, namen()).unwrap();
        assert_eq!(p, basis.join("c"));
        assert!(std::fs::read_dir(&p).unwrap().next().is_none(), "frisch");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
            assert!(
                std::fs::symlink_metadata(basis.join("b"))
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert!(
                std::fs::read_dir(basis.join("ziel"))
                    .unwrap()
                    .next()
                    .is_none()
            );
        }
        assert_eq!(std::fs::read_dir(basis.join("a")).unwrap().count(), 1);
        // Alle Kandidaten belegt: Fehler statt Wiederverwenden.
        assert!(eigener_temp_ordner(&basis, namen()).is_err());
        // Zufallsnamen: verschieden, nicht nur die PID.
        let z: Vec<String> = zufallsnamen().collect();
        assert_eq!(z.len(), 8);
        assert!(
            z.iter()
                .all(|n| n.len() > format!("lumen-selftest-{}-", std::process::id()).len() + 31)
        );
        let mut eindeutig = z.clone();
        eindeutig.sort();
        eindeutig.dedup();
        assert_eq!(eindeutig.len(), 8);
        let _ = std::fs::remove_dir_all(&basis);
    }
}
