//! Hauptansicht und Katalog-Start (Plan N6 Task 12, Spec „Start, Katalog
//! öffnen, Migration“, „Bibliothek: Aufbau“) ueber `LumenApp<FakeRenderer>`
//! mit `FakeCatalog` in kittest; Einstellungen `[library]`, `[import]`,
//! `[cache]` und die Standard-Fotowurzel als reine Funktionen.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::fake_catalog::{Call, FakeCatalog, FakeCatalogOpener};
use common::{TempDir, by_test_id, query_by_test_id, step_with_hook};
use egui::accesskit::Role;
use egui::{Event, Modifiers, Pos2, RawInput, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::FakeRenderer;
use lumen::session::Stage;
use lumen::settings::{LibrarySource, Settings, default_photo_root};
use lumen::strings;
use lumen::ui::ids;
use lumen::view::View;
use lumen_catalog::db::OpenInfo;
use lumen_catalog::xmp::LabelLang;
use lumen_catalog::{CatalogEvent, OpenError, OpenMode};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::editor::keys::cmd;
use lumen_core::library::filter::{ColorLabelFilter, FlagFilter, ImageSort, LibraryFilter};
use lumen_core::library::sharpness::SharpnessFilter;
use lumen_core::library::view_prefs::LibraryView;
use lumen_sidecar::app_dirs::{RootSource, StorageRoots};

type App = LumenApp<FakeRenderer>;

struct T {
    h: Harness<'static, App>,
    fake: FakeCatalog,
}

fn app_mit(start: Option<PathBuf>) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let fake = FakeCatalog::new();
    let port = fake.port();
    let mut port = Some(port);
    let h = Harness::builder()
        .with_size(vec2(1420.0, 760.0))
        .build_eframe(move |cc| {
            let (r, _handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, uhr);
            deps.catalog = port.take();
            if let Some(p) = start {
                deps.start.paths = vec![p];
            }
            LumenApp::new(cc, deps)
        });
    let mut t = T { h, fake };
    t.h.step();
    t
}

fn app() -> T {
    app_mit(None)
}

/// Wurzeln aus `[storage] dir` (N11).
fn wurzeln_einstellung(dir: &Path) -> StorageRoots {
    StorageRoots {
        data_dir: dir.to_path_buf(),
        cache_dir: dir.join("cache"),
        data_source: RootSource::Setting,
        cache_source: RootSource::Setting,
    }
}

/// App mit `FakeCatalog`, `FakeCatalogOpener` und Wurzeln aus der
/// Einstellung (N11, Start mit `MustExist`).
fn app_mit_opener(dir: &Path) -> (T, FakeCatalogOpener) {
    app_mit_opener_und(dir, |_| {})
}

/// Wie `app_mit_opener`, `f` aendert die Abhaengigkeiten vor dem Start.
fn app_mit_opener_und(
    dir: &Path,
    f: impl FnOnce(&mut AppDeps<FakeRenderer>) + 'static,
) -> (T, FakeCatalogOpener) {
    let mut f = Some(f);
    let uhr = Arc::new(FakeClock::new(1_000));
    let fake = FakeCatalog::new();
    let opener = FakeCatalogOpener::new(fake.clone());
    let mut port = Some(fake.port());
    let mut op = Some(opener.boxed());
    let roots = wurzeln_einstellung(dir);
    let h = Harness::builder()
        .with_size(vec2(1420.0, 760.0))
        .build_eframe(move |cc| {
            let (r, _handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, uhr);
            deps.catalog = port.take();
            deps.catalog_opener = op.take();
            deps.roots = Some(roots.clone());
            if let Some(f) = f.take() {
                f(&mut deps);
            }
            LumenApp::new(cc, deps)
        });
    let mut t = T { h, fake };
    t.h.step();
    (t, opener)
}

fn fehlt(dir: &str) -> CatalogEvent {
    CatalogEvent::OpenFailed(OpenError::Missing {
        dir: PathBuf::from(dir),
    })
}

fn geoeffnet() -> CatalogEvent {
    CatalogEvent::Opened(OpenInfo {
        catalog_uuid: "u".into(),
        created: true,
        migrated_from: None,
        backup: None,
        was_unclean: false,
    })
}

impl T {
    fn app(&mut self) -> &mut App {
        self.h.state_mut()
    }

    fn step(&mut self) {
        self.h.step();
    }

    /// Ereignis einlegen und zwei Frames laufen lassen (logic, dann ui).
    fn ereignis(&mut self, e: CatalogEvent) {
        self.fake.push(e);
        self.step();
        self.step();
    }

    fn schritt(&mut self, f: impl FnOnce(&mut RawInput)) {
        step_with_hook(&mut self.h, f);
    }

    fn klick_id(&mut self, id: &str) {
        let p = by_test_id(&self.h, id).rect().center();
        self.klick(p);
    }

    fn klick(&mut self, p: Pos2) {
        self.schritt(|i| i.events.push(Event::PointerMoved(p)));
        for gedrueckt in [true, false] {
            self.schritt(|i| {
                i.events.push(Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: gedrueckt,
                    modifiers: Modifiers::NONE,
                })
            });
        }
        self.step();
    }

    fn gibt(&self, id: &str) -> bool {
        query_by_test_id(&self.h, id).is_some()
    }

    /// Gibt es einen Knoten mit genau diesem Namen?
    fn hat_text(&self, t: &str) -> bool {
        use egui_kittest::kittest::Queryable as _;
        self.h.query_all_by_label(t).next().is_some()
    }

    fn text(&self, id: &str) -> String {
        let n = by_test_id(&self.h, id);
        let a = n.accesskit_node();
        a.label().or_else(|| a.value()).unwrap_or_default()
    }

    fn warte(&mut self, was: &str, mut ok: impl FnMut(&mut App) -> bool) {
        let bis = Instant::now() + Duration::from_secs(60);
        loop {
            self.h.step();
            if ok(self.h.state_mut()) {
                return;
            }
            assert!(Instant::now() < bis, "Zeit abgelaufen: {was}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(400, 300, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

// ----- Start -----

#[test]
fn startet_in_bibliothek_mit_laden() {
    let mut t = app();
    assert_eq!(t.app().view(), View::Library);
    assert!(t.gibt(ids::VIEW_LIBRARY) && t.gibt(ids::VIEW_EDITOR));
    let tab = by_test_id(&t.h, ids::VIEW_LIBRARY);
    assert_eq!(tab.accesskit_node().role(), Role::Tab);
    assert_eq!(tab.accesskit_node().is_selected(), Some(true));
    assert_eq!(t.text(ids::LIBRARY_LOADING), strings::LIBRARY_LOADING);
    assert_eq!(strings::LIBRARY_LOADING, "Lädt …");
    // CPU-Budget beim Start an den Katalog.
    assert_eq!(t.fake.count(|c| matches!(c, Call::SetCpu(_))), 1);
    t.ereignis(geoeffnet());
    assert!(!t.gibt(ids::LIBRARY_LOADING), "Laden bleibt nach Opened");
    assert_eq!(t.text(ids::LIBRARY_HEADING), strings::LIBRARY_HEADING);
    // Erste Abfrage nach dem Oeffnen.
    assert_eq!(t.fake.count(|c| matches!(c, Call::Query(..))), 1);
}

#[test]
fn cli_pfad_startet_editor() {
    let d = TempDir::new("start-cli");
    let a = d.join("a.jpg");
    jpeg(&a);
    let mut t = app_mit(Some(a.clone()));
    assert_eq!(t.app().view(), View::Editor);
    assert!(!t.gibt(ids::LIBRARY_LOADING));
    assert_eq!(
        by_test_id(&t.h, ids::VIEW_EDITOR)
            .accesskit_node()
            .is_selected(),
        Some(true)
    );
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);
    assert_eq!(t.app().view(), View::Editor);
}

// ----- Fehlerseiten -----

#[test]
fn gesperrt_seite() {
    let mut t = app();
    t.ereignis(CatalogEvent::OpenFailed(OpenError::Locked));
    assert_eq!(t.text(ids::CATALOG_LOCKED), strings::CATALOG_LOCKED);
    assert_eq!(
        strings::CATALOG_LOCKED,
        "Lumen läuft bereits mit diesem Katalog. Bitte das andere Fenster verwenden."
    );
    assert!(!t.gibt(ids::LIBRARY_LOADING));
    assert_eq!(t.text(ids::CATALOG_QUIT), strings::MENU_FILE_QUIT);
    t.klick_id(ids::CATALOG_QUIT);
    assert!(t.app().dispatch_log().contains(&cmd::FILE_QUIT));
}

#[test]
fn neuer_seite_schreibt_nichts() {
    let mut t = app();
    t.ereignis(CatalogEvent::OpenFailed(OpenError::Newer {
        found: 2,
        known: 1,
    }));
    assert_eq!(t.text(ids::CATALOG_NEWER), strings::CATALOG_NEWER);
    assert_eq!(
        strings::CATALOG_NEWER,
        "Der Katalog stammt aus einer neueren Lumen-Version und kann nicht geöffnet werden."
    );
    for _ in 0..5 {
        t.step();
    }
    assert_eq!(t.fake.writes(), 0, "Aufrufe: {:?}", t.fake.calls());
}

#[test]
fn fremd_seite() {
    let mut t = app();
    t.ereignis(CatalogEvent::OpenFailed(OpenError::Foreign));
    assert_eq!(
        t.text(ids::CATALOG_FOREIGN),
        "Die Datei ist kein Lumen-Katalog."
    );
    assert_eq!(t.fake.writes(), 0);
}

#[test]
fn migration_gescheitert_seite() {
    let mut t = app();
    let sicherung = PathBuf::from("/daten/backups/catalog-v1-20261205-101500.sqlite");
    t.ereignis(CatalogEvent::OpenFailed(OpenError::Migration {
        step: 2,
        backup: sicherung.clone(),
        cause: "kaputt".into(),
    }));
    let text = t.text(ids::CATALOG_MIGRATION_FAILED);
    assert!(
        text.starts_with(strings::CATALOG_MIGRATION_FAILED_PREFIX),
        "{text}"
    );
    assert!(text.contains(&sicherung.display().to_string()), "{text}");
    assert_eq!(t.fake.writes(), 0);
}

#[test]
fn beschaedigt_dialog_mit_sicherung() {
    let mut t = app();
    let sicherung = PathBuf::from("/daten/backups/catalog-v1-20261205-101500.sqlite");
    t.ereignis(CatalogEvent::OpenFailed(OpenError::Corrupt {
        backup: Some(sicherung.clone()),
    }));
    assert_eq!(t.text(ids::CATALOG_CORRUPT), strings::CATALOG_CORRUPT);
    assert_eq!(strings::CATALOG_CORRUPT, "Der Katalog ist beschädigt.");
    assert_eq!(
        t.text(ids::CATALOG_RESTORE_BACKUP),
        "Letzte Sicherung wiederherstellen"
    );
    assert!(t.gibt(ids::CATALOG_RECREATE));
    t.klick_id(ids::CATALOG_RESTORE_BACKUP);
    assert_eq!(
        t.fake
            .count(|c| *c == Call::RestoreBackup(sicherung.clone())),
        1
    );
    assert_eq!(t.fake.count(|c| *c == Call::Recreate), 0);
    // Bis zur Antwort laedt die Bibliothek wieder.
    t.step();
    assert!(!t.gibt(ids::CATALOG_CORRUPT));
    assert!(t.gibt(ids::LIBRARY_LOADING));
}

#[test]
fn beschaedigt_ohne_sicherung_nur_neu() {
    let mut t = app();
    t.ereignis(CatalogEvent::OpenFailed(OpenError::Corrupt {
        backup: None,
    }));
    assert!(t.gibt(ids::CATALOG_CORRUPT));
    assert!(!t.gibt(ids::CATALOG_RESTORE_BACKUP));
    assert_eq!(t.text(ids::CATALOG_RECREATE), "Neuen Katalog anlegen");
    t.klick_id(ids::CATALOG_RECREATE);
    assert_eq!(t.fake.count(|c| *c == Call::Recreate), 1);
    assert_eq!(t.fake.count(|c| matches!(c, Call::RestoreBackup(_))), 0);
}

#[test]
fn korrupt_zur_laufzeit_dialog() {
    let mut t = app();
    t.ereignis(geoeffnet());
    assert!(!t.gibt(ids::CATALOG_CORRUPT));
    t.ereignis(CatalogEvent::Corrupt);
    assert_eq!(t.text(ids::CATALOG_CORRUPT), strings::CATALOG_CORRUPT);
    t.klick_id(ids::CATALOG_RECREATE);
    assert_eq!(t.fake.count(|c| *c == Call::Recreate), 1);
}

// ----- Lumen-Ordner nicht erreichbar (N11) -----

#[test]
fn ordner_fehlt_zeigt_seite() {
    let mut t = app();
    t.ereignis(fehlt("/mnt/weg/Lumen"));
    let text = t.text(ids::CATALOG_MISSING);
    assert!(text.starts_with(strings::CATALOG_MISSING), "{text}");
    assert!(text.contains("/mnt/weg/Lumen"), "{text}");
    assert_eq!(strings::CATALOG_MISSING, "Lumen-Ordner nicht erreichbar");
    assert_eq!(
        strings::CATALOG_MISSING_HINT,
        "Ist die Platte angeschlossen?"
    );
    assert_eq!(
        t.text(ids::CATALOG_MISSING_RETRY),
        strings::CATALOG_MISSING_RETRY
    );
    assert_eq!(strings::CATALOG_MISSING_RETRY, "Erneut versuchen");
    assert_eq!(
        t.text(ids::CATALOG_MISSING_CHOOSE),
        strings::CATALOG_MISSING_CHOOSE
    );
    assert_eq!(strings::CATALOG_MISSING_CHOOSE, "Anderen Ordner wählen …");
    assert_eq!(t.text(ids::CATALOG_QUIT), strings::MENU_FILE_QUIT);
    assert!(!t.gibt(ids::LIBRARY_LOADING));
    assert!(!t.gibt(ids::CATALOG_OPEN_FAILED));
    assert_eq!(t.fake.writes(), 0, "Aufrufe: {:?}", t.fake.calls());
}

#[test]
fn erneut_versuchen_oeffnet_neu() {
    let d = TempDir::new("missing-retry");
    let dir = d.join("weg");
    let (mut t, opener) = app_mit_opener(&dir);
    t.ereignis(fehlt(&dir.display().to_string()));
    assert!(t.gibt(ids::CATALOG_MISSING));
    assert!(opener.calls().is_empty());
    t.klick_id(ids::CATALOG_MISSING_RETRY);
    assert_eq!(opener.calls(), vec![(dir.clone(), OpenMode::MustExist)]);
    assert!(!t.gibt(ids::CATALOG_MISSING));
    assert!(t.gibt(ids::LIBRARY_LOADING));
    assert!(!t.app().__catalog_is_none());
    // Der neue Port bekommt CPU-Budget und XMP-Einstellungen wie beim Start.
    assert_eq!(t.fake.count(|c| matches!(c, Call::SetCpu(_))), 2);
    // Gelingt das Oeffnen jetzt, ist die Bibliothek da.
    assert_eq!(t.app().__data_dir(), None, "vor Opened zurueckgehalten");
    t.ereignis(geoeffnet());
    assert!(!t.gibt(ids::LIBRARY_LOADING));
    assert_eq!(t.text(ids::LIBRARY_HEADING), strings::LIBRARY_HEADING);
    // `Opened` gibt den Datenordner frei (Pre-Flight F1).
    assert_eq!(t.app().__data_dir(), Some(dir.as_path()));
}

/// Ordnerdialog mit eingelegten Antworten (sonst „abgebrochen“).
#[derive(Clone, Default)]
struct OrdnerDialog(Arc<std::sync::Mutex<std::collections::VecDeque<PathBuf>>>);

impl lumen::app::FileDialogPort for OrdnerDialog {
    fn pick(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, lumen::app::DialogMissing> {
        Ok(None)
    }
    fn pick_folder(
        &self,
        _start: Option<PathBuf>,
    ) -> Result<Option<PathBuf>, lumen::app::DialogMissing> {
        Ok(self.0.lock().unwrap().pop_front())
    }
}

/// 100-Byte-Kopf eines Lumen-Katalogs (`application_id` „LUMN“).
fn lumen_katalog(dir: &Path) {
    let mut kopf = [0u8; 100];
    kopf[..16].copy_from_slice(b"SQLite format 3\0");
    kopf[60..64].copy_from_slice(&1u32.to_be_bytes());
    kopf[68..72].copy_from_slice(&lumen_catalog::db::APPLICATION_ID.to_be_bytes());
    std::fs::write(dir.join("catalog.sqlite"), kopf).unwrap();
}

/// Seite „nicht erreichbar“, „Anderen Ordner wählen …“ (N11 Task 4):
/// (a) Ordner mit Lumen-Katalog wird ohne Anlegen geoeffnet, Einstellung
/// geschrieben; (b) leerer Ordner erst nach der Rueckfrage, Nein fuehrt
/// zurueck, Ja legt an; (c) Ordner mit fremden Dateien wird abgelehnt.
#[test]
fn anderer_ordner_auf_fehlerseite() {
    let d = TempDir::new("missing-anders");
    let basis = std::fs::canonicalize(d.path()).unwrap();
    let weg = basis.join("weg");
    let alt = basis.join("alt");
    std::fs::create_dir_all(&alt).unwrap();
    lumen_katalog(&alt);
    let leer = basis.join("leer");
    std::fs::create_dir_all(&leer).unwrap();
    let voll = basis.join("voll");
    std::fs::create_dir_all(&voll).unwrap();
    std::fs::write(voll.join("x.txt"), b"x").unwrap();
    let dialog = OrdnerDialog::default();
    let dl = dialog.clone();
    // Schreibbare Einstellungen: ohne Datei waere der neue Ort nach dem
    // Neustart vergessen (Final-Review storage-2).
    let datei = basis.join("settings.toml");
    std::fs::write(&datei, "[onboarding]\ndone = true\n").unwrap();
    let (mut t, opener) = app_mit_opener_und(&weg, move |deps| {
        deps.settings_path = Some(datei);
        deps.file_dialog = Some(Box::new(dl));
        deps.volumes = Some(Box::new(lumen_catalog::volumes::FakeVolumes::new(vec![
            lumen_catalog::VolumeInfo {
                identity: "path:/".into(),
                kind: lumen_catalog::VolumeKind::Fixed,
                is_card: false,
                case_insensitive: false,
                label: None,
                mount_path: PathBuf::from("/"),
            },
        ])));
    });
    let waehle = |t: &mut T, p: &Path| {
        dialog.0.lock().unwrap().push_back(p.to_path_buf());
        t.klick_id(ids::CATALOG_MISSING_CHOOSE);
    };

    // (c) fremde Dateien: Ablehnung auf der Seite, kein Oeffnen.
    t.ereignis(fehlt(&weg.display().to_string()));
    waehle(&mut t, &voll);
    t.warte("Ablehnung", |a| a.__folder_pick().error.is_some());
    t.step();
    assert_eq!(t.text(ids::LIBRARY_ERROR), strings::FOLDER_NOT_EMPTY);
    assert!(t.gibt(ids::CATALOG_MISSING));
    assert!(opener.calls().is_empty());

    // (b) leerer Ordner: Rueckfrage; Nein = zurueck zur Seite.
    waehle(&mut t, &leer);
    t.warte("Rueckfrage", |a| a.__new_catalog_asked());
    t.step();
    assert!(t.hat_text("Neuen, leeren Katalog anlegen?"));
    assert_eq!(
        strings::FOLDER_NEW_CATALOG,
        "Neuen, leeren Katalog anlegen?"
    );
    t.klick_id(ids::CATALOG_NEW_CANCEL);
    assert!(!t.app().__new_catalog_asked());
    assert!(t.gibt(ids::CATALOG_MISSING));
    assert!(!t.gibt(ids::LIBRARY_ERROR));
    assert!(opener.calls().is_empty());
    assert_eq!(t.app().settings.storage.dir, None);
    // ... Ja = anlegen, Einstellung geschrieben.
    waehle(&mut t, &leer);
    t.warte("Rueckfrage", |a| a.__new_catalog_asked());
    t.step();
    t.klick_id(ids::CATALOG_NEW_CONFIRM);
    assert_eq!(
        opener.calls(),
        vec![(leer.clone(), OpenMode::CreateIfMissing)]
    );
    assert_eq!(t.app().settings.storage.dir, Some(leer.clone()));
    assert!(t.gibt(ids::LIBRARY_LOADING));

    // (a) Ordner mit Lumen-Katalog: ohne Rueckfrage, ohne Anlegen.
    t.ereignis(fehlt(&leer.display().to_string()));
    waehle(&mut t, &alt);
    t.warte("geoeffnet", |_| opener.calls().len() == 2);
    t.step();
    assert_eq!(opener.calls()[1], (alt.clone(), OpenMode::MustExist));
    assert_eq!(t.app().settings.storage.dir, Some(alt.clone()));
    assert!(!t.app().__new_catalog_asked());
    // `Opened` gibt den neuen Datenordner frei (Pre-Flight F1).
    t.ereignis(geoeffnet());
    assert_eq!(t.app().__data_dir(), Some(alt.as_path()));
}

/// Final-Review storage-2: lassen sich die Einstellungen nicht schreiben
/// (Datei unlesbar), uebernimmt „Anderen Ordner wählen …“ keinen Ort, der
/// `[storage] dir` braucht: Hinweis statt stillem Vergessen beim Neustart.
#[test]
fn fehlerseite_ohne_schreibbare_einstellungen() {
    let d = TempDir::new("missing-ohne-settings");
    let basis = std::fs::canonicalize(d.path()).unwrap();
    let weg = basis.join("weg");
    let alt = basis.join("alt");
    std::fs::create_dir_all(&alt).unwrap();
    lumen_katalog(&alt);
    let leer = basis.join("leer");
    std::fs::create_dir_all(&leer).unwrap();
    // `settings.toml` ist ein Ordner: nicht lesbar, Schreiben gesperrt.
    let datei = basis.join("settings.toml");
    std::fs::create_dir_all(&datei).unwrap();
    let dialog = OrdnerDialog::default();
    let dl = dialog.clone();
    let (mut t, opener) = app_mit_opener_und(&weg, move |deps| {
        deps.settings_path = Some(datei);
        deps.file_dialog = Some(Box::new(dl));
        deps.volumes = Some(Box::new(lumen_catalog::volumes::FakeVolumes::new(vec![
            lumen_catalog::VolumeInfo {
                identity: "path:/".into(),
                kind: lumen_catalog::VolumeKind::Fixed,
                is_card: false,
                case_insensitive: false,
                label: None,
                mount_path: PathBuf::from("/"),
            },
        ])));
    });
    assert!(!t.app().settings_writer.has_path());
    t.ereignis(fehlt(&weg.display().to_string()));
    if t.gibt(ids::ONBOARDING_SKIP) {
        t.klick_id(ids::ONBOARDING_SKIP);
    }
    // Ordner mit Katalog: nicht uebernommen.
    dialog.0.lock().unwrap().push_back(alt.clone());
    t.klick_id(ids::CATALOG_MISSING_CHOOSE);
    t.warte("Hinweis", |a| a.__folder_pick().error.is_some());
    t.step();
    assert_eq!(
        t.text(ids::LIBRARY_ERROR),
        strings::FOLDER_SETTINGS_UNWRITABLE
    );
    assert!(opener.calls().is_empty());
    assert!(t.gibt(ids::CATALOG_MISSING));
    assert_eq!(t.app().settings.storage.dir, None);
    // Leerer Ordner: auch nach „Anlegen“ nicht.
    dialog.0.lock().unwrap().push_back(leer.clone());
    t.klick_id(ids::CATALOG_MISSING_CHOOSE);
    t.warte("Rueckfrage", |a| a.__new_catalog_asked());
    t.step();
    t.klick_id(ids::CATALOG_NEW_CONFIRM);
    assert!(opener.calls().is_empty());
    assert_eq!(
        t.app().__folder_pick().error.as_deref(),
        Some(strings::FOLDER_SETTINGS_UNWRITABLE)
    );
    assert!(!leer.join("catalog.sqlite").exists());
}

/// Volumes, deren `scan` wartet, bis der Test das Tor oeffnet (haelt
/// `lumen-dir-check` an).
struct TorVolumes {
    tor: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    fertig: Arc<std::sync::atomic::AtomicBool>,
}

impl lumen_catalog::VolumeSource for TorVolumes {
    fn scan(&mut self) -> Vec<lumen_catalog::VolumeInfo> {
        let (m, c) = &*self.tor;
        let mut offen = m.lock().unwrap();
        while !*offen {
            offen = c.wait(offen).unwrap();
        }
        self.fertig.store(true, std::sync::atomic::Ordering::SeqCst);
        vec![lumen_catalog::VolumeInfo {
            identity: "path:/".into(),
            kind: lumen_catalog::VolumeKind::Fixed,
            is_card: false,
            case_insensitive: false,
            label: None,
            mount_path: PathBuf::from("/"),
        }]
    }

    fn wait_change(&mut self, _timeout: Duration) -> bool {
        false
    }
}

/// Review Task 4: „Erneut versuchen“ waehrend `lumen-dir-check` laeuft,
/// das Ergebnis kommt erst waehrend des Ladens. Danach (Oeffnen wieder
/// gescheitert) oeffnet „Anderen Ordner wählen …“ den Dialog erneut.
#[test]
fn erneut_versuchen_waehrend_pruefung() {
    let d = TempDir::new("missing-pruefung-retry");
    let basis = std::fs::canonicalize(d.path()).unwrap();
    let weg = basis.join("weg");
    let leer = basis.join("leer");
    std::fs::create_dir_all(&leer).unwrap();
    let dialog = OrdnerDialog::default();
    dialog.0.lock().unwrap().push_back(leer.clone());
    let tor = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let fertig = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (dl, t2, f2) = (dialog.clone(), Arc::clone(&tor), Arc::clone(&fertig));
    let (mut t, opener) = app_mit_opener_und(&weg, move |deps| {
        deps.file_dialog = Some(Box::new(dl));
        deps.volumes = Some(Box::new(TorVolumes {
            tor: t2,
            fertig: f2,
        }));
    });
    t.ereignis(fehlt(&weg.display().to_string()));
    t.klick_id(ids::CATALOG_MISSING_CHOOSE);
    t.warte("Pruefung laeuft", |a| a.__folder_pick().checking);
    // Erneut versuchen, waehrend die Pruefung haengt.
    t.klick_id(ids::CATALOG_MISSING_RETRY);
    assert_eq!(opener.calls(), vec![(weg.clone(), OpenMode::MustExist)]);
    assert!(t.gibt(ids::LIBRARY_LOADING));
    // Spaetes Ergebnis kommt, solange die Bibliothek laedt.
    {
        let (m, c) = &*tor;
        *m.lock().unwrap() = true;
        c.notify_all();
    }
    let bis = Instant::now() + Duration::from_secs(60);
    while !fertig.load(std::sync::atomic::Ordering::SeqCst) {
        assert!(Instant::now() < bis, "Pruefung nicht fertig");
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(10));
        t.step();
    }
    assert!(!t.app().__folder_pick().checking, "Pruefung haengt nicht");
    assert!(!t.app().__new_catalog_asked());
    // Oeffnen scheitert wieder: Seite, Wahl oeffnet den Dialog erneut.
    t.ereignis(fehlt(&weg.display().to_string()));
    assert!(t.gibt(ids::CATALOG_MISSING));
    assert!(!t.gibt(ids::LIBRARY_ERROR));
    dialog.0.lock().unwrap().push_back(leer.clone());
    t.klick_id(ids::CATALOG_MISSING_CHOOSE);
    t.warte("Rueckfrage", |a| a.__new_catalog_asked());
    assert!(dialog.0.lock().unwrap().is_empty(), "Dialog erneut gefragt");
}

#[test]
fn beenden_dispatcht_quit() {
    let mut t = app();
    t.ereignis(fehlt("/mnt/weg/Lumen"));
    t.klick_id(ids::CATALOG_QUIT);
    assert!(t.app().dispatch_log().contains(&cmd::FILE_QUIT));
}

#[test]
fn fehlender_ordner_kein_cache() {
    use lumen::catalog_bridge::{CatalogOpener, SystemCatalogOpener};
    let d = TempDir::new("missing-echt");
    let weg = d.join("weg");
    let roots = wurzeln_einstellung(&weg);
    let modus = lumen::storage::start_mode(&roots, true, false);
    assert_eq!(modus, lumen::storage::StartMode::Open(OpenMode::MustExist));
    let uhr = Arc::new(FakeClock::new(1_000));
    let h = Harness::builder()
        .with_size(vec2(1420.0, 760.0))
        .build_eframe(move |cc| {
            let (r, _handle) = FakeRenderer::new(&cc.egui_ctx);
            let opener = SystemCatalogOpener {
                ctx: cc.egui_ctx.clone(),
            };
            let mut deps = AppDeps::test(r, uhr);
            let lumen::storage::StartMode::Open(m) = modus else {
                unreachable!()
            };
            deps.catalog = Some(opener.open(&roots, m));
            deps.catalog_opener = Some(Box::new(opener));
            deps.roots = Some(roots.clone());
            // Wie `run` bei `MustExist`: Datenordner zurueckgehalten.
            deps.data_dir = None;
            LumenApp::new(cc, deps)
        });
    let mut t = T {
        h,
        fake: FakeCatalog::new(),
    };
    let bis = Instant::now() + Duration::from_secs(60);
    while !t.gibt(ids::CATALOG_MISSING) {
        assert!(Instant::now() < bis, "Seite kam nicht");
        t.step();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        t.text(ids::CATALOG_MISSING)
            .contains(&weg.display().to_string())
    );
    for _ in 0..5 {
        t.step();
    }
    assert!(!weg.exists(), "Lumen-Ordner angelegt");
    assert!(!t.app().__thumb_io_started());
    assert!(!t.app().__catalog_is_none());
    assert_eq!(t.app().__data_dir(), None);
}

// ----- Ansichtswechsel -----

#[test]
fn ansicht_wechsel_flusht_autosave() {
    let d = TempDir::new("start-flush");
    let a = d.join("a.jpg");
    jpeg(&a);
    let mut t = app_mit(Some(a.clone()));
    t.warte("bearbeitbar mit Fingerabdruck", |x| {
        x.stage() == Stage::Editable && x.session().is_some_and(|s| s.fingerprint.is_some())
    });
    t.app().set_adjustment(AdjustmentKey::Exposure, 1.0);
    t.step();
    let begleit = lumen_sidecar::beside_path(&a);
    assert!(!begleit.exists(), "vor dem Wechsel schon geschrieben");
    t.klick_id(ids::VIEW_LIBRARY);
    assert_eq!(t.app().view(), View::Library);
    // Uhr steht: ohne Flush schriebe der Autosave nie.
    t.warte("Begleitdatei", |_| begleit.exists());
    // Die Editor-Sitzung bleibt.
    assert!(t.app().session().is_some_and(|s| s.path == a));
    t.klick_id(ids::VIEW_EDITOR);
    assert_eq!(t.app().view(), View::Editor);
}

#[test]
fn view_editor_aus_ohne_bild() {
    let mut t = app();
    t.ereignis(geoeffnet());
    assert!(
        by_test_id(&t.h, ids::VIEW_EDITOR)
            .accesskit_node()
            .is_disabled()
    );
    t.klick_id(ids::VIEW_EDITOR);
    assert_eq!(t.app().view(), View::Library);
    assert_eq!(t.app().dispatch(cmd::VIEW_EDITOR), None);
}

// ----- Einstellungen -----

#[test]
fn einstellungen_rundreise() {
    let text = "\
single_key_shortcuts = true

[library]
view = \"list\"
tile_size = 260
source = \"folder:7\"
fremd = \"bleibt\"

[library.filter]
minRating = \"3\"
colorLabel = [\"red\", \"none\"]
flag = \"pick\"
sort = \"rating_desc\"

[import]
photo_root = \"/home/m/Bilder/Fotos\"
card_prompt = false
xmp_label_names = \"en\"
anders = 5

[cache]
thumbs_1600_max_mb = 512
";
    let dir = TempDir::new("settings-n6");
    let p = dir.join("settings.toml");
    std::fs::write(&p, text).unwrap();
    let (s, w) = Settings::load(Some(&p));
    assert_eq!(w, None);
    assert_eq!(s.library.view, LibraryView::List);
    assert_eq!(s.library.tile_size, 260);
    assert_eq!(s.library.source, LibrarySource::Folder(7));
    assert_eq!(
        s.library.filter,
        LibraryFilter {
            min_rating: 3,
            color_labels: vec![ColorLabelFilter::Red, ColorLabelFilter::None],
            flag: FlagFilter::Pick,
            sort: ImageSort::RatingDesc,
            sharpness: SharpnessFilter::All,
        }
    );
    assert_eq!(
        s.import.photo_root,
        Some(PathBuf::from("/home/m/Bilder/Fotos"))
    );
    assert!(!s.import.card_prompt);
    assert!(s.import.xmp_write, "xmp_write fehlt → true (O1 = b)");
    assert_eq!(s.import.xmp_label_lang, LabelLang::En);
    assert_eq!(s.cache.thumbs_1600_max_mb, 512);
    let neu = s.to_toml();
    let t: toml::Table = neu.parse().unwrap();
    assert_eq!(t["library"]["fremd"].as_str(), Some("bleibt"), "{neu}");
    assert_eq!(t["import"]["anders"].as_integer(), Some(5), "{neu}");
    assert_eq!(t["library"]["filter"]["minRating"].as_str(), Some("3"));
    std::fs::write(&p, &neu).unwrap();
    let (s2, _) = Settings::load(Some(&p));
    assert_eq!(s2, s);
    assert_eq!(s2.to_toml(), neu);
    // Standardwerte: Filter ohne Eintraege, Quelle „all“.
    let d = Settings::default();
    assert_eq!(d.library.source, LibrarySource::All);
    assert_eq!(d.library.tile_size, 200);
    assert!(d.import.card_prompt && d.import.xmp_write);
    assert_eq!(d.import.xmp_label_lang, LabelLang::De);
    let t: toml::Table = d.to_toml().parse().unwrap();
    assert!(t["library"].get("filter").is_none(), "{}", d.to_toml());
}

#[test]
fn standard_fotowurzel() {
    let home = Path::new("/home/m");
    let dirs =
        "# kommentar\nXDG_DESKTOP_DIR=\"$HOME/Schreibtisch\"\nXDG_PICTURES_DIR=\"$HOME/Bilder\"\n";
    assert_eq!(
        default_photo_root(Some(dirs), home),
        PathBuf::from("/home/m/Bilder/Fotos")
    );
    assert_eq!(
        default_photo_root(Some("XDG_PICTURES_DIR=\"/daten/fotos\"\n"), home),
        PathBuf::from("/daten/fotos/Fotos")
    );
    assert_eq!(
        default_photo_root(None, home),
        PathBuf::from("/home/m/Pictures/Fotos")
    );
    assert_eq!(
        default_photo_root(Some("XDG_MUSIC_DIR=\"$HOME/Musik\"\n"), home),
        PathBuf::from("/home/m/Pictures/Fotos")
    );
}
