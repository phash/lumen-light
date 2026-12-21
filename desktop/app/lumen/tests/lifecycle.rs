//! Beenden mit Speichern, Grafikfehler mit Neustart, Software-Adapter
//! (Plan Task 20, Spec „Begleitdatei“ Beenden, „Fehlerbehandlung“).
//!
//! kittest ruft weder `on_exit` noch schliesst es das Fenster: das
//! Schliessen kommt als `ViewportEvent::Close` in die Eingabe, die Befehle
//! der App stehen in `viewport_output[ROOT].commands` des jeweiligen Schritts.

mod common;

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{TempDir, by_test_id, query_by_test_id, step_with_hook};
use egui::{
    Event, Modifiers, PointerButton, Pos2, ViewportCommand, ViewportEvent, ViewportId, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::app::{AppDeps, LumenApp, RestartSpawner};
use lumen::builtin_panels::panel_id;
use lumen::clock::{Clock, FakeClock};
use lumen::render::{FakeHandle, FakeRenderer};
use lumen::session::{BannerKind, Stage};
use lumen::strings;
use lumen::ui::{Menu, ids};
use lumen_core::adjustments::AdjustmentKey;
use lumen_gpu::AdapterSummary;

type App = LumenApp<FakeRenderer>;

// ----- Neustart-Attrappe -----

type Aufrufe = Arc<Mutex<Vec<(Vec<OsString>, Vec<(String, String)>)>>>;

struct FakeSpawner(Aufrufe);

impl RestartSpawner for FakeSpawner {
    fn spawn(&self, args: &[OsString], env: &[(String, String)]) -> io::Result<()> {
        self.0.lock().unwrap().push((args.to_vec(), env.to_vec()));
        Ok(())
    }
}

// ----- Harness -----

struct T {
    h: Harness<'static, App>,
    uhr: Arc<FakeClock>,
    handle: FakeHandle,
}

fn app_mit(f: impl FnOnce(&mut AppDeps<FakeRenderer>, &FakeHandle)) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let u = uhr.clone();
    let griff: Arc<Mutex<Option<FakeHandle>>> = Arc::default();
    let g = Arc::clone(&griff);
    let h = Harness::builder()
        .with_size(vec2(1420.0, 1000.0))
        .with_step_dt(1.0 / 60.0)
        .build_eframe(move |cc| {
            let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, u);
            f(&mut deps, &handle);
            *g.lock().unwrap() = Some(handle);
            LumenApp::new(cc, deps)
        });
    let handle = griff.lock().unwrap().take().unwrap();
    let mut t = T { h, uhr, handle };
    t.h.step();
    t
}

fn app() -> T {
    app_mit(|_, _| {})
}

impl T {
    fn app(&mut self) -> &mut App {
        self.h.state_mut()
    }

    /// Ein Schritt; liefert die Fensterbefehle dieses Schritts.
    fn step(&mut self) -> Vec<ViewportCommand> {
        self.h.step();
        befehle(&self.h)
    }

    fn schritt(&mut self, f: impl FnOnce(&mut egui::RawInput)) -> Vec<ViewportCommand> {
        step_with_hook(&mut self.h, f);
        befehle(&self.h)
    }

    fn warte(&mut self, was: &str, mut ok: impl FnMut(&mut App) -> bool) {
        let bis = Instant::now() + Duration::from_secs(60);
        loop {
            self.h.step();
            if ok(self.h.state_mut()) {
                return;
            }
            assert!(
                Instant::now() < bis,
                "Zeit abgelaufen: {was} (Stufe {:?})",
                self.h.state().stage()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Schritte, bis `cmd` kommt; liefert alle Befehle bis dahin.
    fn warte_befehl(&mut self, cmd: &ViewportCommand) -> Vec<ViewportCommand> {
        let bis = Instant::now() + Duration::from_secs(30);
        let mut alle = Vec::new();
        loop {
            let b = self.step();
            let da = b.contains(cmd);
            alle.extend(b);
            if da {
                return alle;
            }
            assert!(Instant::now() < bis, "{cmd:?} kam nicht: {alle:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Bild offen, bearbeitbar, Fingerabdruck und Ende des Workers da.
    fn offen(&mut self, p: &Path) {
        self.app().open(p.to_path_buf());
        let p = p.to_path_buf();
        self.warte("bearbeitbar mit Fingerabdruck", move |a| {
            a.stage() == Stage::Editable
                && a.session()
                    .is_some_and(|s| s.path == p && s.fingerprint.is_some() && s.finished)
        });
        self.step();
    }

    /// Fenster schliessen (Titelleiste, Alt+F4).
    fn schliessen(&mut self) -> Vec<ViewportCommand> {
        self.h
            .input_mut()
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .events
            .push(ViewportEvent::Close);
        self.step()
    }

    /// Klick; liefert die Fensterbefehle der drei Schritte.
    fn klick(&mut self, p: Pos2) -> Vec<ViewportCommand> {
        let mut alle = self.schritt(|i| i.events.push(Event::PointerMoved(p)));
        for gedrueckt in [true, false] {
            alle.extend(self.schritt(|i| {
                i.events.push(Event::PointerButton {
                    pos: p,
                    button: PointerButton::Primary,
                    pressed: gedrueckt,
                    modifiers: Modifiers::NONE,
                })
            }));
        }
        alle
    }

    fn klick_id(&mut self, id: &str) -> Vec<ViewportCommand> {
        let p = by_test_id(&self.h, id).rect().center();
        self.klick(p)
    }

    /// `Close` aus `schon` (bisherige Befehle) oder aus weiteren Schritten.
    fn bis_close(&mut self, schon: Vec<ViewportCommand>) -> Vec<ViewportCommand> {
        if schon.contains(&ViewportCommand::Close) {
            return schon;
        }
        let mut alle = schon;
        alle.extend(self.warte_befehl(&ViewportCommand::Close));
        alle
    }
}

/// Es gibt einen Knoten mit genau diesem Text (Wert oder Label).
fn hat_text(h: &Harness<'_, App>, text: &str) -> bool {
    h.query_all(
        by().predicate(|n| {
            n.value().as_deref() == Some(text) || n.label().as_deref() == Some(text)
        }),
    )
    .next()
    .is_some()
}

fn befehle(h: &Harness<'_, App>) -> Vec<ViewportCommand> {
    h.output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|v| v.commands.clone())
        .unwrap_or_default()
}

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(200, 150, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

fn ordner(name: &str, dateien: &[&str]) -> TempDir {
    let d = TempDir::new(&format!("lifecycle-{name}"));
    for f in dateien {
        jpeg(&d.join(f));
    }
    d
}

fn neben(foto: &Path) -> PathBuf {
    lumen_sidecar::beside_path(foto)
}

// ----- Beenden -----

#[test]
fn beenden_schreibt_offene_auftraege() {
    let d = ordner("beenden", &["a.jpg"]);
    let a = d.join("a.jpg");
    let mut t = app();
    t.offen(&a);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    assert!(!neben(&a).exists(), "vor dem Beenden entprellt");

    let b = t.schliessen();
    assert!(b.contains(&ViewportCommand::CancelClose), "{b:?}");
    // `Close` kommt, sobald `lumen-io` fertig ist (auch im selben Schritt).
    let alle = t.bis_close(b);
    assert!(neben(&a).exists(), "Begleitdatei vor Close: {alle:?}");
    let f = lumen_sidecar::load(&a, None);
    let lumen_sidecar::Loaded::Ok { file, .. } = f else {
        panic!("{f:?}");
    };
    assert_eq!(file.edit_state.adjustments.exposure, 0.5);

    // Das Close der App kommt als Schliessen zurueck: kein zweites CancelClose.
    let b = t.schliessen();
    assert!(!b.contains(&ViewportCommand::CancelClose), "{b:?}");
}

/// APPEDITOR-1: Beenden, solange der Fingerabdruck noch rechnet: `Close`
/// kommt erst nach dem Fingerabdruck, die Bearbeitung ist geschrieben.
/// Review r2 APPEDITOR-4: Tor statt fester Hash-Verzoegerung (sonst rot auf
/// langsamen Laeufern, wenn das Oeffnen laenger als die Verzoegerung dauert).
#[test]
fn beenden_vor_fingerabdruck_schreibt() {
    let d = ordner("beenden-hash", &["a.jpg"]);
    let a = d.join("a.jpg");
    let tor = Arc::new(AtomicBool::new(false));
    let mut t = app();
    t.app().__hold_fingerprints(Arc::clone(&tor));
    t.app().open(a.clone());
    let p = a.clone();
    t.warte("bearbeitbar", move |app| {
        app.stage() == Stage::Editable && app.session().is_some_and(|s| s.path == p)
    });
    assert!(
        t.app().session().is_some_and(|s| s.fingerprint.is_none()),
        "Fingerabdruck trotz geschlossenem Tor"
    );
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    let b = t.schliessen();
    assert!(b.contains(&ViewportCommand::CancelClose), "{b:?}");
    for _ in 0..3 {
        assert!(!t.step().contains(&ViewportCommand::Close));
    }
    tor.store(true, Ordering::Release);
    t.bis_close(b);
    assert!(
        t.app().session().is_some_and(|s| s.fingerprint.is_some()),
        "Close vor dem Fingerabdruck"
    );
    let f = lumen_sidecar::load(&a, None);
    let lumen_sidecar::Loaded::Ok { file, .. } = f else {
        panic!("{f:?}");
    };
    assert_eq!(file.edit_state.adjustments.exposure, 0.5);
}

/// Review r2 APPEDITOR-4: kommt der Fingerabdruck nie, zeigt das Beenden
/// nach der Frist den Fehlerdialog statt zu schliessen.
#[test]
fn beenden_ohne_fingerabdruck_dialog_nach_frist() {
    let d = ordner("beenden-hash-zu", &["a.jpg"]);
    let a = d.join("a.jpg");
    let tor = Arc::new(AtomicBool::new(false));
    let mut t = app();
    t.app().__hold_fingerprints(Arc::clone(&tor));
    t.app().open(a.clone());
    let p = a.clone();
    t.warte("bearbeitbar", move |app| {
        app.stage() == Stage::Editable && app.session().is_some_and(|s| s.path == p)
    });
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    let b = t.schliessen();
    assert!(b.contains(&ViewportCommand::CancelClose), "{b:?}");
    t.uhr.advance(lumen::lifecycle::QUIT_WAIT_MS);
    t.warte("Dialog", |a| a.quit_dialog().is_some());
    assert!(!t.step().contains(&ViewportCommand::Close));
    assert_eq!(t.h.state().quit_dialog(), Some("a.jpg"));
    tor.store(true, Ordering::Release);
}

#[test]
fn menue_beenden_wie_fenster_schliessen() {
    let d = ordner("menue", &["a.jpg"]);
    let a = d.join("a.jpg");
    let mut t = app();
    t.offen(&a);
    t.app().set_adjustment(AdjustmentKey::Contrast, 20.0);
    t.step();
    t.klick_id(Menu::File.test_id());
    t.step();
    let p =
        t.h.get(by().predicate(|n| {
            n.author_id().is_none()
                && n.label()
                    .is_some_and(|l| l.starts_with(strings::MENU_FILE_QUIT))
        }))
        .rect()
        .center();
    let mut alle = Vec::new();
    for (an, ev) in [
        (None, Event::PointerMoved(p)),
        (Some(true), Event::PointerMoved(p)),
        (Some(false), Event::PointerMoved(p)),
    ] {
        alle.extend(t.schritt(|i| {
            i.events.push(ev);
            if let Some(gedrueckt) = an {
                i.events.push(Event::PointerButton {
                    pos: p,
                    button: PointerButton::Primary,
                    pressed: gedrueckt,
                    modifiers: Modifiers::NONE,
                });
            }
        }));
    }
    let alle = t.bis_close(alle);
    assert!(!alle.contains(&ViewportCommand::CancelClose), "{alle:?}");
    assert!(neben(&a).exists());
}

#[test]
fn beenden_schreibt_einstellungen() {
    let d = ordner("einstellungen", &[]);
    let pfad = d.join("konfig").join("settings.toml");
    let p2 = pfad.clone();
    let mut t = app_mit(move |deps, _| deps.settings_path = Some(p2));
    t.app().toggle_section(panel_id::COLOR);
    t.step();
    assert!(!pfad.exists(), "entprellt (1 s)");
    let b = t.schliessen();
    assert!(b.contains(&ViewportCommand::CancelClose));
    // Nichts zu warten: `Close` im selben Schritt.
    assert!(b.contains(&ViewportCommand::Close), "{b:?}");
    let text = std::fs::read_to_string(&pfad).unwrap();
    assert!(text.contains("builtin.color"), "{text}");
}

#[test]
fn beenden_fehler_zeigt_dialog() {
    let d = ordner("fehler", &["a.jpg"]);
    let a = d.join("a.jpg");
    let mut t = app();
    t.offen(&a);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.step();
    // Ordner weg: das Schreiben scheitert (kein Ausweichordner).
    std::fs::remove_dir_all(d.path()).unwrap();
    let b = t.schliessen();
    assert!(b.contains(&ViewportCommand::CancelClose));
    t.warte("Dialog", |a| a.quit_dialog().is_some());
    let b = t.step();
    assert!(!b.contains(&ViewportCommand::Close), "{b:?}");
    assert!(query_by_test_id(&t.h, ids::QUIT_DIALOG).is_some());
    let text =
        t.h.query_all(by().predicate(|n| {
            n.value()
                .is_some_and(|v| v.starts_with(strings::QUIT_FAILED_PREFIX))
        }))
        .next()
        .and_then(|n| n.value())
        .unwrap();
    assert_eq!(
        text,
        format!(
            "{}a.jpg{}",
            strings::QUIT_FAILED_PREFIX,
            strings::QUIT_FAILED_SUFFIX
        )
    );
    assert_eq!(
        by_test_id(&t.h, ids::QUIT_ANYWAY).accesskit_node().label(),
        Some(strings::QUIT_ANYWAY.to_owned())
    );

    // „Abbrechen“: Fenster bleibt, Dialog zu.
    let mut alle = t.klick_id(ids::QUIT_CANCEL);
    for _ in 0..5 {
        alle.extend(t.step());
    }
    assert!(!alle.contains(&ViewportCommand::Close), "{alle:?}");
    assert!(t.h.state().quit_dialog().is_none());
    assert!(query_by_test_id(&t.h, ids::QUIT_DIALOG).is_none());

    // Esc wie „Abbrechen“ (Esc-Stapel, Task 8).
    let b = t.schliessen();
    assert!(b.contains(&ViewportCommand::CancelClose));
    t.warte("Dialog", |a| a.quit_dialog().is_some());
    t.step();
    let mut alle = Vec::new();
    for pressed in [true, false] {
        alle.extend(t.schritt(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
        }));
    }
    alle.extend(t.step());
    assert!(!alle.contains(&ViewportCommand::Close), "{alle:?}");
    assert!(t.h.state().quit_dialog().is_none(), "Esc schliesst");

    // Erneut schliessen: wieder der Dialog, „Trotzdem beenden“ schliesst.
    let b = t.schliessen();
    assert!(b.contains(&ViewportCommand::CancelClose));
    t.warte("Dialog", |a| a.quit_dialog().is_some());
    t.step();
    let b = t.klick_id(ids::QUIT_ANYWAY);
    t.bis_close(b);
}

#[test]
fn fokusverlust_schreibt_sofort() {
    let d = ordner("fokus", &["a.jpg"]);
    let a = d.join("a.jpg");
    let mut t = app();
    t.offen(&a);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.step();
    t.schritt(|i| i.events.push(Event::WindowFocused(false)));
    let n = neben(&a);
    t.warte("geschrieben", move |_| n.exists());
    // Ohne dass die Entprellzeit (1 200 ms) auf der Testuhr verging.
    assert_eq!(t.uhr.now(), 1_000);
}

// ----- Grafikfehler -----

#[test]
fn geraet_verloren_schreibt_und_startet_neu() {
    let d = ordner("verloren", &["a.jpg"]);
    let a = d.join("a.jpg");
    let aufrufe: Aufrufe = Arc::default();
    let auf = Arc::clone(&aufrufe);
    let mut t = app_mit(move |deps, _| deps.restart_spawner = Some(Box::new(FakeSpawner(auf))));
    t.offen(&a);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    t.step();
    let renders = t.handle.calls().len();
    t.handle.set_lost("Geraet weg".into());
    let b = t.step();
    // Blockierend geschrieben, bevor neu gestartet wird.
    assert!(neben(&a).exists());
    let v = aufrufe.lock().unwrap().clone();
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(v[0].0, vec![a.clone().into_os_string()]);
    assert!(
        v[0].1
            .contains(&("LUMEN_RESTARTS".to_owned(), "1".to_owned())),
        "{:?}",
        v[0].1
    );
    assert!(v[0].1.iter().any(|(k, _)| k == "LUMEN_RESTART_AT"));
    assert!(b.contains(&ViewportCommand::Close), "{b:?}");
    t.step();
    assert!(hat_text(&t.h, strings::DEVICE_LOST_RESTARTING));
    // Danach kein GPU-Aufruf mehr, kein zweiter Neustart.
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.1);
    for _ in 0..3 {
        t.step();
    }
    assert_eq!(t.handle.calls().len(), renders);
    assert_eq!(aufrufe.lock().unwrap().len(), 1);
}

#[test]
fn zweiter_neustart_zeigt_fehlerseite() {
    let aufrufe: Aufrufe = Arc::default();
    let auf = Arc::clone(&aufrufe);
    let jetzt = lumen::lifecycle::unix_ms(std::time::SystemTime::now());
    let mut t = app_mit(move |deps, _| {
        deps.restart_spawner = Some(Box::new(FakeSpawner(auf)));
        deps.restarted = Some(1);
        deps.restart_at = Some(jetzt.saturating_sub(10_000));
    });
    t.handle.set_lost("Treiber".into());
    let b = t.step();
    assert!(!b.contains(&ViewportCommand::Close), "{b:?}");
    t.step();
    assert!(aufrufe.lock().unwrap().is_empty());
    // Die Fehlerseite laesst sich ohne Rueckfrage schliessen.
    let b = t.schliessen();
    assert!(!b.contains(&ViewportCommand::CancelClose), "{b:?}");
    assert!(hat_text(
        &t.h,
        &format!("{}Treiber", strings::DEVICE_LOST_GIVE_UP_PREFIX)
    ));
}

#[test]
fn neustart_banner() {
    let mut t = app_mit(|deps, _| deps.restarted = Some(1));
    t.step();
    let b = t.h.state().banner(BannerKind::Restart).cloned().unwrap();
    assert_eq!(b.text, strings::RESTART_NOTICE);
    assert!(b.closable);
}

#[test]
fn software_banner() {
    let mut t = app_mit(|_, h| {
        h.set_adapter(AdapterSummary {
            name: "llvmpipe (LLVM 21.1.0, 256 bits)".into(),
            device_type: wgpu::DeviceType::Cpu,
            backend: wgpu::Backend::Vulkan,
            software: true,
        })
    });
    t.step();
    let b = t.h.state().banner(BannerKind::Software).cloned().unwrap();
    assert_eq!(b.text, strings::SOFTWARE_NOTICE);
    assert!(b.closable);
    assert!(query_by_test_id(&t.h, ids::EDITOR_SOFTWARE_NOTICE).is_some());
    // Bleibt beim Bildwechsel.
    let d = ordner("software", &["a.jpg"]);
    t.offen(&d.join("a.jpg"));
    assert!(t.h.state().banner(BannerKind::Software).is_some());

    // Hardware-Adapter: kein Banner.
    let mut t = app();
    t.step();
    assert!(t.h.state().banner(BannerKind::Software).is_none());
}

// ----- Export (N8 Task 8) -----

fn export_app() -> (T, common::fake_export::FakeExport) {
    let fake = common::fake_export::FakeExport::default();
    let f2 = fake.clone();
    let t = app_mit(move |deps, _| deps.export = Some(Box::new(f2)));
    (t, fake)
}

#[test]
fn beenden_wartet_auf_export_rueckfrage() {
    use lumen::export_worker::{ExportEvent, ExportItem, ExportJobId, ExportProgress};
    let (mut t, fake) = export_app();
    let opts = lumen_export::Preset::Web.options(lumen_export::Target::BesideOriginal);
    let items = ["a.NEF", "b.NEF", "c.NEF"]
        .iter()
        .map(|n| ExportItem::file(PathBuf::from("/x").join(n)))
        .collect();
    let id = t
        .app()
        .start_export(items, opts.clone())
        .expect("gestartet");
    assert_eq!(id, ExportJobId(1));
    assert_eq!(fake.0.lock().unwrap().started[0].2, opts);
    fake.push(ExportEvent::Progress(ExportProgress {
        job: id,
        done: 1,
        total: 3,
        failed: 0,
    }));
    t.step();
    // Schliessen: aufgehalten, Rueckfrage statt Beenden.
    let b = t.schliessen();
    assert!(b.contains(&ViewportCommand::CancelClose), "{b:?}");
    assert!(!b.contains(&ViewportCommand::Close), "{b:?}");
    assert_eq!(t.app().export_quit_question(), Some((1, 3)));
    // Weiter exportieren.
    t.app().keep_export_running();
    assert_eq!(t.app().export_quit_question(), None);
    assert!(!t.step().contains(&ViewportCommand::Close));
    // Nochmal, jetzt bestaetigt: Abbruch und Beenden.
    t.schliessen();
    assert!(t.app().export_quit_question().is_some());
    t.app().confirm_quit_export();
    assert_eq!(fake.0.lock().unwrap().cancelled, vec![id]);
    t.warte_befehl(&ViewportCommand::Close);
}

#[test]
fn export_fertig_waehrend_rueckfrage_beendet() {
    use lumen::export_worker::{ExportEvent, ExportItem};
    let (mut t, fake) = export_app();
    let opts = lumen_export::Preset::Full.options(lumen_export::Target::BesideOriginal);
    let id = t
        .app()
        .start_export(vec![ExportItem::file(PathBuf::from("/x/a.NEF"))], opts)
        .unwrap();
    t.schliessen();
    assert!(t.app().export_quit_question().is_some());
    fake.set_running(false);
    fake.push(ExportEvent::Finished {
        job: id,
        done: 1,
        failed: 0,
        out_dirs: vec![PathBuf::from("/x/Export")],
        cancelled: false,
    });
    t.warte_befehl(&ViewportCommand::Close);
    assert!(fake.0.lock().unwrap().cancelled.is_empty());
}

/// Final-Review storage-5: im AppImage startet der Neustart die
/// `.AppImage`-Datei (`$APPIMAGE`), nicht das Binary im FUSE-Mount.
#[test]
fn neustart_im_appimage_ueber_appimage_datei() {
    use std::ffi::OsString;
    use std::path::PathBuf;
    let mount = || Ok(PathBuf::from("/tmp/.mount_LumenX/usr/bin/lumen"));
    assert_eq!(
        lumen::lifecycle::restart_exe(Some(OsString::from("/home/x/Lumen.AppImage")), mount())
            .unwrap(),
        PathBuf::from("/home/x/Lumen.AppImage")
    );
    assert_eq!(
        lumen::lifecycle::restart_exe(None, mount()).unwrap(),
        PathBuf::from("/tmp/.mount_LumenX/usr/bin/lumen")
    );
    assert_eq!(
        lumen::lifecycle::restart_exe(Some(OsString::new()), mount()).unwrap(),
        PathBuf::from("/tmp/.mount_LumenX/usr/bin/lumen")
    );
    assert_eq!(lumen::lifecycle::ENV_APPIMAGE, "APPIMAGE");
}
