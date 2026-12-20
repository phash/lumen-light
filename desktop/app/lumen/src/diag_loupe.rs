//! `LUMEN_DIAG=loupe` ohne Fenster (Plan N7 Task 16, Spec „Leistung“).
//!
//! Wie `diag_headless` (N6, Builder-Ruling 16) treibt der Ablauf die echte
//! `LumenApp` auf `Gpu::headless()` mit Offscreen-Ausgabe 1600 x 1000:
//!
//! 1. Katalog in `LUMEN_DATA_DIR`/`LUMEN_CACHE_DIR` (Pflicht: Scratch-Ordner,
//!    nie der Katalog des Nutzers), Referenz-Import von `LUMEN_DIAG_DIR`
//!    (>= `LOUPE_MIN_FILES` = 41 unterstuetzte Dateien: 40x vorwaerts ohne
//!    Umlauf, lokale SSD) samt 400er-Vorschaubildern.
//! 2. Ruhende Editor-Sitzung (Spec „Speicherbudget“: CPU-Spitze inkl.
//!    Editor-Sitzung): Bild aus der Mitte der Liste im Editor oeffnen, bis
//!    sein `Full` geladen ist, zurueck in die Bibliothek
//!    (`loupe_session_images`).
//! 3. Lupe auf dem ersten Bild (nicht dem der Sitzung), Schaerfe-Anzeige
//!    „Kanten“ an.
//! 4. 20x Blaettern im 2-s-Takt, dann 20x im 200-ms-Takt; nach jedem vierten
//!    Blaettern ein Zoom (je Takt 5): warten bis `Full` da ist, 1:1 ein,
//!    bis die Kachel steht, dann 100 Frames Ziehen (Verschieben innerhalb R),
//!    Zoom aus. Lupe zu.
//! 5. Lupe auf dem Bild der Sitzung: bis live, ein Zoom wie oben, 4x
//!    Blaettern im 2-s-Takt, Lupe zu (nur Speicher, eigene Probe). Die
//!    Sitzung gibt ihr `Full` bei offener Lupe ab (Ruling A, Fix-Runde 2);
//!    danach zurueck in den Editor, bis `Full` wieder da ist.
//! 6. `lumen-diag.json` (`LoupeDiagJson`) im aktuellen Ordner;
//!    `cpu_peak_mb` = schlechterer der Abschnitte 4 und 5 (`VmHWM` vor jedem
//!    der beiden zurueckgesetzt). Fehlt eine Probe (`missing_samples`),
//!    endet der Lauf nach dem Schreiben mit Exit != 0.
//!
//! Gemessen: `loupe_cache_ms`/`loupe_live_ms` je Blaettern (gesamt und je
//! Takt; nicht eingetroffen = zensiert mit der Zeit bis zum Weiterblaettern),
//! Zoom bis Kachel (`zoom_first_ms` = erster Zoom), CPU je Verschiebe-Frame,
//! GPU-Allocator als Delta zum Stand vor dem Oeffnen der Lupe (ohne/mit
//! Zoom), `VmHWM`.
//! Die Diagnose schreibt keine Einstellungen (`settings_path: None`) und
//! keine Begleitdatei (die Lupe bearbeitet nichts).

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Event, PointerButton, Pos2, pos2};
use lumen_catalog::{Catalog, CatalogEvent, CatalogPaths, ImageId, JobKind};
use lumen_core::editor::keys::cmd;
use lumen_core::formats::SUPPORTED_EXT;
use lumen_gpu::Gpu;

use crate::app::{AppDeps, LumenApp};
use crate::catalog_bridge::CatalogPort;
use crate::clock::{Clock, SystemClock};
use crate::diag::{
    LOUPE_FAST_MS, LOUPE_MIN_FILES, LOUPE_PAGES, LOUPE_PAN_FRAMES, LOUPE_SAME_PAGES, LOUPE_SLOW_MS,
    LOUPE_ZOOMS, LoupeDiag, LoupeDiagJson, LoupeProbe, LoupeTakt, hwm_mb, loupe_cpu_worst,
    loupe_page_moved, loupe_session_images, reset_hwm, rss_now_mb, write_loupe_json,
};
use crate::diag_headless::{FRAME, FrameOut, Offscreen, SIZE};
use crate::loupe::OpenedFrom;
use crate::render::WgpuRenderer;
use crate::view::View as MainView;

/// Import des Ordners.
const IMPORT_TIMEOUT: Duration = Duration::from_secs(600);
/// Bibliothek geladen, Lupe offen, erstes Bild live.
const OPEN_TIMEOUT: Duration = Duration::from_secs(60);
/// `Full` vor dem Zoom, Kachel nach dem Zoom.
const ZOOM_TIMEOUT: Duration = Duration::from_secs(60);
/// Verschiebung je Frame beim Ziehen (innerhalb von R, Spec „Zoom“).
const PAN_PX: f32 = 3.0;

fn ms_seit(t0: Instant) -> f64 {
    t0.elapsed().as_secs_f64() * 1_000.0
}

fn mb(b: u64) -> f64 {
    b as f64 / (1024.0 * 1024.0)
}

/// Allocator-Stand des Geraets in MB (`None` ohne Report, z. B. GL).
pub fn gpu_allocated_mb(gpu: &Gpu) -> Option<f64> {
    gpu.device
        .generate_allocator_report()
        .map(|r| mb(r.total_allocated_bytes))
}

/// Unterstuetzte Dateien direkt in `dir`.
fn dateien(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter(|e| {
            e.path()
                .extension()
                .map(|x| x.to_string_lossy().to_ascii_lowercase())
                .is_some_and(|x| SUPPORTED_EXT.contains(&x.as_str()))
        })
        .count()
}

/// Wartet auf `Opened`; andere Ereignisse verfallen.
pub(crate) fn warte_offen(cat: &Catalog, max: Duration) -> Result<(), String> {
    let bis = Instant::now() + max;
    while Instant::now() < bis {
        for e in cat.poll() {
            match e {
                CatalogEvent::Opened(_) => return Ok(()),
                CatalogEvent::OpenFailed(err) => return Err(err.to_string()),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(format!("Katalog nach {max:?} nicht offen"))
}

/// Wartet auf das Ende von `job`; andere Ereignisse verfallen.
pub(crate) fn warte_job(
    cat: &Catalog,
    job: lumen_catalog::JobId,
    max: Duration,
) -> Result<(), String> {
    let bis = Instant::now() + max;
    while Instant::now() < bis {
        for e in cat.poll() {
            match e {
                CatalogEvent::JobDone {
                    job: j,
                    kind: JobKind::Import,
                    summary,
                } if j == job => {
                    return if summary.failed == 0 && !summary.cancelled {
                        Ok(())
                    } else {
                        Err(format!("Import: {summary:?}"))
                    };
                }
                CatalogEvent::OpenFailed(err) => return Err(err.to_string()),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(format!("Import nach {max:?} nicht fertig"))
}

/// Echte `LumenApp` auf der Offscreen-Ausgabe mit `catalog` (Vorschaubild-
/// Dienste an, keine Einstellungsdatei).
pub(crate) fn headless_app(
    off: &Offscreen,
    catalog: Catalog,
    data_dir: Option<std::path::PathBuf>,
) -> LumenApp<WgpuRenderer> {
    let renderer = off.renderer();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let registry = Arc::new(lumen_raw::DecoderRegistry::with_builtin());
    let thumbs = crate::thumb_deps(&renderer, &clock, &registry, off.ctx(), true);
    let deps = AppDeps {
        renderer,
        clock,
        registry,
        data_dir,
        roots: None,
        settings_path: None,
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
    LumenApp::new(&cc, deps)
}

/// Lauf: Offscreen + App + Messwerte.
struct Lauf {
    off: Offscreen,
    app: LumenApp<WgpuRenderer>,
    probe: LoupeProbe,
    t0: Instant,
    /// Anstiege von `VmHWM` (>= 8 MB) mit Zeit, RSS und Lupen-Stand
    /// (`__loupe_mem_state`; Diagnose Speicher, Optimierungsrunde Task 16).
    mem_log: Vec<(f64, f64, f64, [usize; 5])>,
}

impl Lauf {
    /// Ein Frame im 60-Hz-Takt, Speicherproben und Stand des Lupenbildes
    /// (`LoupeProbe::frame` in jedem Frame, auch beim Warten auf `Full` vor
    /// dem Zoom: ein spaet live gewordenes Bild zaehlt mit seiner echten
    /// Zeit, Abschluss-Review R1 tooling).
    fn schritt(&mut self) -> Result<FrameOut, String> {
        let t = Instant::now();
        let out = self.off.frame(&mut self.app)?;
        let (shown, live, _) = self.stand();
        let jetzt = self.jetzt();
        let aktuell = self.aktuell();
        self.probe.frame(jetzt, aktuell, shown, live);
        let zoom = self.app.__loupe_zoom_drawn().is_some();
        if let Some(m) = gpu_allocated_mb(self.off.gpu()) {
            self.probe.gpu(m, zoom);
        }
        if let Some(m) = hwm_mb() {
            self.probe.cpu(m);
            if self.mem_log.last().is_none_or(|l| m >= l.1 + 8.0) {
                let t = self.jetzt();
                let rss = rss_now_mb().unwrap_or(0.0);
                self.mem_log.push((t, m, rss, self.app.__loupe_mem_state()));
            }
        }
        if let Some(rest) = FRAME.checked_sub(t.elapsed()) {
            std::thread::sleep(rest);
        }
        Ok(out)
    }

    fn jetzt(&self) -> f64 {
        ms_seit(self.t0)
    }

    /// (zeigt etwas, live, `Full` da) des aktuellen Lupenbildes.
    fn stand(&self) -> (bool, bool, bool) {
        self.app.loupe().map_or((false, false, false), |v| {
            (v.instant.is_some() || v.live, v.live, v.full_seen)
        })
    }

    fn bis(&mut self, max: Duration, mut ok: impl FnMut(&Self) -> bool) -> Result<bool, String> {
        let bis = Instant::now() + max;
        while Instant::now() < bis {
            self.schritt()?;
            if ok(self) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Frames bis `dauer` nach `start` (Blaettern-Takt).
    fn takt(&mut self, start: f64, dauer: f64) -> Result<(), String> {
        while self.jetzt() < start + dauer {
            self.schritt()?;
        }
        Ok(())
    }

    /// Zoom an (nach `Full`), bis Kachel, 100 Frames ziehen, Zoom aus.
    fn zoom(&mut self) -> Result<(), String> {
        if !self.bis(ZOOM_TIMEOUT, |l| l.stand().2)? {
            return Err("Full kam nicht vor dem Zoom".into());
        }
        let t = self.jetzt();
        self.probe.zoom(t);
        self.app.dispatch(cmd::LOUPE_ZOOM_TOGGLE);
        let bis = Instant::now() + ZOOM_TIMEOUT;
        loop {
            self.schritt()?;
            let tile = self
                .app
                .__loupe_zoom_drawn()
                .is_some_and(|d| d.tile.is_some());
            let t = self.jetzt();
            self.probe.zoom_frame(t, tile);
            if tile {
                break;
            }
            if Instant::now() >= bis {
                return Err("Kachel kam nicht".into());
            }
        }
        // Ziehen in der Mitte der Bildflaeche (innerhalb von R).
        let mitte = self
            .app
            .__loupe_zoom_drawn()
            .map_or(pos2(SIZE[0] as f32 / 2.0, SIZE[1] as f32 / 2.0), |d| {
                d.viewport.center()
            });
        let knopf = |pos: Pos2, pressed: bool| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.off
            .push_events([Event::PointerMoved(mitte), knopf(mitte, true)]);
        self.schritt()?;
        let mut p = mitte;
        for _ in 0..LOUPE_PAN_FRAMES {
            p.x += PAN_PX;
            p.y += PAN_PX / 2.0;
            self.off.push_events([Event::PointerMoved(p)]);
            let out = self.schritt()?;
            let ms = |d: Duration| d.as_secs_f64() * 1_000.0;
            self.probe.pan(ms(out.cpu), out.cpu_parts.map(ms));
        }
        self.off.push_events([knopf(p, false)]);
        self.schritt()?;
        self.app.dispatch(cmd::LOUPE_ZOOM_TOGGLE);
        self.schritt()?;
        Ok(())
    }

    /// Editor-Sitzung auf `id` bis `Full` geladen, dann zurueck in die
    /// Bibliothek (die Sitzung bleibt dort geladen, N6).
    fn sitzung(&mut self, id: ImageId) -> Result<(), String> {
        self.app.open_catalog_image(id);
        let geladen = |l: &Self| {
            l.app
                .session()
                .is_some_and(|s| s.image_id == Some(id) && s.full_available)
        };
        if !self.bis(ZOOM_TIMEOUT, geladen)? {
            return Err("Editor-Sitzung: Full kam nicht".into());
        }
        self.app.dispatch(cmd::VIEW_LIBRARY);
        if !self.bis(OPEN_TIMEOUT, |l| l.app.view() == MainView::Library)? {
            return Err("Editor-Sitzung: Bibliothek kam nicht".into());
        }
        // Rueckweg auslaufen lassen (Autosave, Vorschaubild der Sitzung).
        self.bis(Duration::from_secs(3), |_| false)?;
        if !geladen(self) {
            return Err("Editor-Sitzung: Full nach dem Wechsel weg".into());
        }
        Ok(())
    }

    /// Lupe auf dem Bild der Sitzung: bis live, ein Zoom, Blaettern im
    /// 2-s-Takt, Lupe zu. Liefert die CPU-Spitze dieses Abschnitts (eigene
    /// Probe, die Werte des Hauptablaufs bleiben unberuehrt) und ob `VmHWM`
    /// davor zurueckgesetzt wurde: ohne Ruecksetzen enthielte die Spitze die
    /// des Hauptablaufs (Abschluss-Review R1 tooling).
    fn gleiches_bild(&mut self, id: ImageId) -> Result<(Option<f64>, bool), String> {
        let haupt = std::mem::take(&mut self.probe);
        let reset = reset_hwm();
        let r = self.gleiches_bild_ablauf(id);
        let spitze = self.probe.cpu_peak();
        self.probe = haupt;
        r.map(|()| (spitze, reset))
    }

    fn gleiches_bild_ablauf(&mut self, id: ImageId) -> Result<(), String> {
        eprintln!(
            "[diag loupe] Abschnitt gleiches Bild: RSS {:?} MB, HWM {:?} MB",
            rss_now_mb(),
            hwm_mb()
        );
        self.app.open_loupe(id, OpenedFrom::Key);
        self.app.dispatch(cmd::LOUPE_SHARPNESS_SET_EDGES);
        if !self.bis(OPEN_TIMEOUT, |l| l.stand().1)? {
            return Err("Lupe auf dem Bild der Sitzung nicht live".into());
        }
        self.zoom()?;
        for _ in 0..LOUPE_SAME_PAGES {
            let t = self.weiter(LoupeTakt::Slow)?;
            self.takt(t, LOUPE_SLOW_MS as f64)?;
        }
        self.app.close_loupe(false);
        self.schritt()?;
        Ok(())
    }

    /// Einmal vorwaerts blaettern, Probe oeffnen und einen Frame laufen
    /// lassen (der Befehl laeuft im naechsten `logic()`); Fehler, wenn die
    /// Lupe danach kein anderes Bild zeigt (Listenende, Abschluss-Review R2
    /// tooling). Liefert den Zeitpunkt des Blaetterns.
    fn weiter(&mut self, takt: LoupeTakt) -> Result<f64, String> {
        let vorher = self.aktuell().ok_or("Lupe zu vor dem Blaettern")?;
        let t = self.jetzt();
        self.probe.page(t, takt, vorher);
        self.app.dispatch(cmd::LOUPE_NEXT);
        self.schritt()?;
        loupe_page_moved(t, vorher, self.aktuell())?;
        Ok(t)
    }

    /// Bild der Lupe.
    fn aktuell(&self) -> Option<i64> {
        self.app.loupe().map(|v| v.state.current)
    }

    /// `n` Blaetterschritte im Takt `takt_ms`, nach jedem vierten ein Zoom.
    fn blaettern(&mut self, takt_ms: u64) -> Result<(), String> {
        let je = LOUPE_PAGES / LOUPE_ZOOMS;
        let takt = if takt_ms >= LOUPE_SLOW_MS {
            LoupeTakt::Slow
        } else {
            LoupeTakt::Fast
        };
        for i in 0..LOUPE_PAGES {
            let t = self.weiter(takt)?;
            self.takt(t, takt_ms as f64)?;
            if (i + 1) % je == 0 {
                self.zoom()?;
            }
        }
        Ok(())
    }
}

/// `LUMEN_DIAG=loupe`: Ablauf messen, `lumen-diag.json` schreiben.
pub fn run(diag: &LoupeDiag) -> ExitCode {
    match messen(diag) {
        Ok(j) => {
            eprintln!(
                "[diag loupe] Cache p95 {:?} ms (2 s {:?} / 200 ms {:?}, {} zensiert), live p95 {:?} ms (2 s {:?} / 200 ms {:?}, {} zensiert), Zoom erst {:?} / p95 {:?} ms, Schaerfe p95 {:?} ms, UI-CPU p95 {:?} ms (logic/ui/tessellate {:?}), GPU {:?} / Zoom-Delta {:?} MB, CPU {:?} MB (Sitzung anderes Bild {:?}, gleiches Bild {:?})",
                j.loupe_cache_ms_p95,
                j.loupe_cache_ms_p95_slow,
                j.loupe_cache_ms_p95_fast,
                j.cache_missed,
                j.loupe_live_ms_p95,
                j.loupe_live_ms_p95_slow,
                j.loupe_live_ms_p95_fast,
                j.live_missed,
                j.zoom_first_ms,
                j.zoom_tile_ms_p95,
                j.sharpness_ms_p95,
                j.ui_cpu_p95_ms,
                j.ui_cpu_parts_p95_ms,
                j.gpu_peak_mb,
                j.gpu_zoom_delta_mb,
                j.cpu_peak_mb,
                j.cpu_peak_other_mb,
                j.cpu_peak_same_mb
            );
            if let Err(e) = write_loupe_json(&diag.out, &j) {
                eprintln!("[diag loupe] {}: {e}", diag.out.display());
                return ExitCode::FAILURE;
            }
            // Fehlende Proben sehen sonst wie ein sauberer Bericht aus.
            let fehlt = j.missing_samples();
            if fehlt.is_empty() {
                ExitCode::SUCCESS
            } else {
                eprintln!(
                    "[diag loupe] FEHLER keine Messwerte: {} (JSON trotzdem geschrieben)",
                    fehlt.join(", ")
                );
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("[diag loupe] FEHLER {e}");
            ExitCode::FAILURE
        }
    }
}

fn messen(diag: &LoupeDiag) -> Result<LoupeDiagJson, String> {
    // Nie der Katalog des Nutzers (Spec: eigene Ordner setzen).
    for v in ["LUMEN_DATA_DIR", "LUMEN_CACHE_DIR"] {
        if std::env::var_os(v).is_none_or(|x| x.is_empty()) {
            return Err(format!("LUMEN_DIAG=loupe braucht {v} (Scratch-Ordner)"));
        }
    }
    let n = dateien(&diag.dir);
    if n < LOUPE_MIN_FILES {
        return Err(format!(
            "{}: {n} Dateien, mindestens {LOUPE_MIN_FILES}",
            diag.dir.display()
        ));
    }
    let gpu = Arc::new(Gpu::headless().map_err(|e| format!("kein GPU-Geraet: {e}"))?);
    let adapter = gpu.adapter_summary();
    let off = Offscreen::new(Arc::clone(&gpu), SIZE);
    let paths = CatalogPaths {
        data_dir: lumen_sidecar::app_dirs::data_dir().ok_or("kein Datenordner")?,
        cache_dir: lumen_sidecar::app_dirs::cache_dir().ok_or("kein Cache-Ordner")?,
    };
    let rctx = off.ctx().clone();
    let notify: lumen_raw::Notify = Arc::new(move || rctx.request_repaint());
    // Import auf einem eigenen Katalog-Handle; die App oeffnet danach neu
    // (sie braucht ihr eigenes `Opened`).
    let catalog = Catalog::open(paths.clone(), Arc::new(|| {}));
    warte_offen(&catalog, OPEN_TIMEOUT)?;
    let job = catalog.import_folder(diag.dir.clone());
    warte_job(&catalog, job, IMPORT_TIMEOUT)?;
    catalog.shutdown();
    let app = headless_app(
        &off,
        Catalog::open(paths, notify),
        lumen_sidecar::app_dirs::data_dir(),
    );
    let mut l = Lauf {
        off,
        app,
        probe: LoupeProbe::default(),
        t0: Instant::now(),
        mem_log: Vec::new(),
    };
    if !l.bis(OPEN_TIMEOUT, |l| {
        l.app.library().loaded() && l.app.library().ids().len() >= LOUPE_MIN_FILES
    })? {
        return Err("Bibliothek nicht geladen".into());
    }
    let ids: Vec<ImageId> = l.app.library().ids().to_vec();
    let (sitzung, erstes) = loupe_session_images(&ids).ok_or("zu wenige Bilder")?;
    l.sitzung(sitzung)?;
    // Hintergrund (Vorschaubilder des Imports) auslaufen lassen, dann die
    // CPU-Spitze ab hier messen (Lupen-Budget ohne Import).
    l.bis(Duration::from_secs(5), |_| false)?;
    let import_peak = hwm_mb();
    let reset = reset_hwm();
    let base_rss = rss_now_mb();
    l.probe = LoupeProbe::default();
    l.mem_log.clear();
    if let Some(m) = gpu_allocated_mb(&gpu) {
        l.probe.gpu_base(m);
    }
    l.app.open_loupe(erstes, OpenedFrom::Key);
    l.app.dispatch(cmd::LOUPE_SHARPNESS_SET_EDGES);
    if !l.bis(OPEN_TIMEOUT, |l| l.stand().1)? {
        return Err("erstes Lupenbild nicht live".into());
    }
    l.blaettern(LOUPE_SLOW_MS)?;
    l.blaettern(LOUPE_FAST_MS)?;
    // Letztes Bild noch auslaufen lassen (live-Zeit des letzten Schritts);
    // ist es danach nicht live, zaehlt es zensiert.
    let t = l.jetzt();
    l.takt(t, LOUPE_SLOW_MS as f64)?;
    let t = l.jetzt();
    l.probe.end(t);
    let mut j = l
        .probe
        .finish(l.app.sharpness_diag(), l.app.loupe_counters());
    j.images = ids.len();
    l.app.close_loupe(false);
    l.schritt()?;
    let (gleich, reset_gleich) = l.gleiches_bild(sitzung)?;
    j.cpu_peak_other_mb = j.cpu_peak_mb;
    j.cpu_peak_same_mb = gleich;
    j.cpu_peak_mb = loupe_cpu_worst(j.cpu_peak_other_mb, j.cpu_peak_same_mb);
    j.session_full_provided = l.app.loupe_counters().session_full_provided;
    // Ruling A (Fix-Runde 2): die ruhende Sitzung gab ihr `Full` bei offener
    // Lupe ab; zurueck im Editor kommt es wieder (von der Lupe oder neu
    // dekodiert). Nach der Messung, zaehlt nicht zur Spitze.
    l.app.dispatch(cmd::VIEW_EDITOR);
    let wieder = |l: &Lauf| {
        l.app
            .session()
            .is_some_and(|s| s.image_id == Some(sitzung) && s.full_available)
    };
    if !l.bis(ZOOM_TIMEOUT, wieder)? {
        return Err("Editor-Sitzung: Full kam im Editor nicht wieder".into());
    }
    eprintln!(
        "[diag loupe] Sitzung: Full uebergeben {}, zurueck {}",
        j.session_full_provided,
        l.app.loupe_counters().session_full_restored
    );
    for (t, hwm, rss, s) in &l.mem_log {
        eprintln!(
            "[diag loupe] HWM {hwm:.0} MB bei {t:.0} ms (RSS {rss:.0}; Full Rolle {}, Full Messung {}, Decodes {}, prep offen {}, sharp offen {})",
            s[0], s[1], s[2], s[3], s[4]
        );
    }
    j.cpu_import_peak_mb = import_peak;
    j.cpu_base_mb = base_rss;
    j.cpu_hwm_reset = reset && reset_gleich;
    j.adapter = adapter.name.clone();
    j.device_type = format!("{:?}", adapter.device_type);
    j.software = adapter.software || adapter.device_type == wgpu::DeviceType::Cpu;
    eframe::App::on_exit(&mut l.app);
    Ok(j)
}
