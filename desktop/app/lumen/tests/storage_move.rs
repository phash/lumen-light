//! „Lumen-Ordner verschieben …“ (N11 Task 5, Spec „Verschieben“) ueber
//! `LumenApp<FakeRenderer>` in kittest: echte Temp-Ordner mit echtem
//! Katalog, `FakeCatalog` als offener Port, `FakeCatalogOpener` fuer den
//! Rueckweg, Neustart-Attrappe, Wurzeln aus `[storage] dir`.

mod common;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::fake_catalog::{FakeCatalog, FakeCatalogOpener};
use common::fake_export::FakeExport;
use common::fake_sharp::FakeSharp;
use common::{TempDir, by_test_id, query_by_test_id};
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;
use lumen::app::{AppDeps, DialogMissing, FileDialogPort, LumenApp, RestartSpawner};
use lumen::clock::FakeClock;
use lumen::render::FakeRenderer;
use lumen::storage::{MoveView, gb_text, move_old_data_text};
use lumen::strings;
use lumen::ui::ids;
use lumen_catalog::db::OpenInfo;
use lumen_catalog::{Catalog, CatalogEvent, CatalogPaths, OpenMode};
use lumen_core::editor::keys::cmd;
use lumen_sidecar::app_dirs::{RootSource, StorageRoots};

type App = LumenApp<FakeRenderer>;

// ----- Attrappen -----

/// Ein Neustart: Argumente und Umgebung.
type Neustart = (Vec<OsString>, Vec<(String, String)>);
type Aufrufe = Arc<Mutex<Vec<Neustart>>>;

struct FakeSpawner(Aufrufe);

impl RestartSpawner for FakeSpawner {
    fn spawn(&self, args: &[OsString], env: &[(String, String)]) -> io::Result<()> {
        self.0.lock().unwrap().push((args.to_vec(), env.to_vec()));
        Ok(())
    }
}

/// Ordnerdialog: liefert die eingelegten Ordner der Reihe nach, zaehlt
/// die Aufrufe.
#[derive(Clone, Default)]
struct OrdnerDialog {
    ziele: Arc<Mutex<VecDeque<PathBuf>>>,
    aufrufe: Arc<Mutex<usize>>,
}

impl FileDialogPort for OrdnerDialog {
    fn pick(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(None)
    }
    fn pick_folder(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        *self.aufrufe.lock().unwrap() += 1;
        Ok(self.ziele.lock().unwrap().pop_front())
    }
}

// ----- Aufbau -----

fn still() -> lumen_catalog::Notify {
    Arc::new(|| {})
}

/// Echten Katalog in `paths` anlegen und sauber schliessen.
fn echter_katalog(paths: &CatalogPaths) {
    let cat = Catalog::open_with_mode(paths.clone(), OpenMode::CreateIfMissing, still());
    let bis = Instant::now() + Duration::from_secs(20);
    'warten: loop {
        for ev in cat.poll() {
            match ev {
                CatalogEvent::Opened(_) => break 'warten,
                CatalogEvent::OpenFailed(e) => panic!("Katalog: {e}"),
                _ => {}
            }
        }
        assert!(Instant::now() < bis, "Katalog oeffnet nicht");
        std::thread::sleep(Duration::from_millis(2));
    }
    cat.shutdown();
}

fn wurzeln(dir: &Path, quelle: RootSource) -> StorageRoots {
    StorageRoots {
        data_dir: dir.to_path_buf(),
        cache_dir: dir.join("cache"),
        data_source: quelle,
        cache_source: quelle,
    }
}

fn geoeffnet() -> CatalogEvent {
    CatalogEvent::Opened(OpenInfo {
        catalog_uuid: "u".into(),
        created: false,
        migrated_from: None,
        backup: None,
        was_unclean: false,
    })
}

struct M {
    h: Harness<'static, App>,
    fake: FakeCatalog,
    opener: FakeCatalogOpener,
    spawns: Aufrufe,
    dialog: OrdnerDialog,
    export: FakeExport,
    sharp: FakeSharp,
    /// Basis (kanonisch), alter Lumen-Ordner `basis/alt`.
    basis: PathBuf,
    alt: PathBuf,
    _tmp: TempDir,
}

/// App mit Wurzeln `roots` (Standard: `[storage] dir = basis/alt`), echtem
/// Katalog in `basis/alt`, `settings.toml` in `basis/alt` (wie unter
/// Windows: Konfig- und Datenordner gleich) mit `settings_extra`.
fn app_mit(
    name: &str,
    roots: impl FnOnce(&Path) -> StorageRoots,
    settings_extra: impl FnOnce(&Path) -> String,
) -> M {
    app_voll(
        name,
        roots,
        |datei, basis| {
            std::fs::write(
                datei,
                format!("[onboarding]\ndone = true\n{}", settings_extra(basis)),
            )
            .unwrap();
        },
        None,
    )
}

/// Wie `app_mit`; `settings` legt `settings.toml` selbst an (Pfad, Basis),
/// `volumes` ersetzt die Volume-Attrappe.
fn app_voll(
    name: &str,
    roots: impl FnOnce(&Path) -> StorageRoots,
    settings_anlegen: impl FnOnce(&Path, &Path),
    volumes: Option<Box<dyn lumen_catalog::VolumeSource>>,
) -> M {
    let tmp = TempDir::new(name);
    let basis = std::fs::canonicalize(tmp.path()).unwrap();
    let alt = basis.join("alt");
    echter_katalog(&CatalogPaths {
        data_dir: alt.clone(),
        cache_dir: alt.join("cache"),
    });
    let settings = alt.join("settings.toml");
    settings_anlegen(&settings, &basis);
    let mut volumes = volumes;
    let roots = roots(&basis);
    let uhr = Arc::new(FakeClock::new(1_000));
    let fake = FakeCatalog::new();
    let opener = FakeCatalogOpener::new(fake.clone());
    let spawns: Aufrufe = Arc::default();
    let dialog = OrdnerDialog::default();
    let export = FakeExport::default();
    let sharp = FakeSharp::default();
    let mut port = Some(fake.port());
    let mut op = Some(opener.boxed());
    let sp = Arc::clone(&spawns);
    let dl = dialog.clone();
    let ex = export.clone();
    let sh = sharp.clone();
    let h = Harness::builder()
        .with_size(vec2(1420.0, 760.0))
        .build_eframe(move |cc| {
            let (r, _handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, uhr);
            deps.catalog = port.take();
            deps.catalog_opener = op.take();
            deps.roots = Some(roots.clone());
            deps.settings_path = Some(settings.clone());
            deps.restart_spawner = Some(Box::new(FakeSpawner(Arc::clone(&sp))));
            deps.file_dialog = Some(Box::new(dl.clone()));
            deps.export = Some(Box::new(ex.clone()));
            deps.sharp = Some(Box::new(sh.clone()));
            deps.volumes = Some(volumes.take().unwrap_or_else(|| {
                Box::new(lumen_catalog::volumes::FakeVolumes::new(vec![
                    lumen_catalog::VolumeInfo {
                        identity: "path:/".into(),
                        kind: lumen_catalog::VolumeKind::Fixed,
                        is_card: false,
                        case_insensitive: false,
                        label: None,
                        mount_path: PathBuf::from("/"),
                    },
                ]))
            }));
            LumenApp::new(cc, deps)
        });
    let mut m = M {
        h,
        fake,
        opener,
        spawns,
        dialog,
        export,
        sharp,
        basis,
        alt,
        _tmp: tmp,
    };
    m.h.step();
    m
}

/// Standard: Lumen-Ordner aus `[storage] dir = basis/alt`, Katalog offen.
fn app(name: &str) -> M {
    let mut m = app_mit(
        name,
        |b| wurzeln(&b.join("alt"), RootSource::Setting),
        |b| format!("[storage]\ndir = {}\n", common::toml_pfad(&b.join("alt"))),
    );
    m.oeffnen();
    m
}

impl M {
    fn app(&mut self) -> &mut App {
        self.h.state_mut()
    }

    fn oeffnen(&mut self) {
        self.fake.push(geoeffnet());
        self.h.step();
        self.h.step();
    }

    fn gibt(&self, id: &str) -> bool {
        query_by_test_id(&self.h, id).is_some()
    }

    fn text(&self, id: &str) -> String {
        let n = by_test_id(&self.h, id);
        let a = n.accesskit_node();
        a.label().or_else(|| a.value()).unwrap_or_default()
    }

    fn klick(&mut self, id: &str) {
        by_test_id(&self.h, id).click();
        self.h.step();
        self.h.step();
    }

    fn warte(&mut self, was: &str, mut ok: impl FnMut(&mut M) -> bool) {
        let bis = Instant::now() + Duration::from_secs(60);
        loop {
            self.h.step();
            if ok(self) {
                return;
            }
            assert!(Instant::now() < bis, "Zeit abgelaufen: {was}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn warte_id(&mut self, id: &str) {
        let id = id.to_owned();
        self.warte(&id.clone(), move |m| m.gibt(&id));
    }

    /// Befehl ausloesen, `ziel` im Ordnerdialog waehlen.
    fn verschieben_nach(&mut self, ziel: &Path) {
        self.dialog
            .ziele
            .lock()
            .unwrap()
            .push_back(ziel.to_path_buf());
        assert!(self.app().dispatch(cmd::FILE_MOVE_LUMEN_FOLDER).is_some());
    }

    fn dialog_aufrufe(&self) -> usize {
        *self.dialog.aufrufe.lock().unwrap()
    }

    fn spawns(&self) -> Vec<Neustart> {
        self.spawns.lock().unwrap().clone()
    }

    fn alt_paths(&self) -> CatalogPaths {
        CatalogPaths {
            data_dir: self.alt.clone(),
            cache_dir: self.alt.join("cache"),
        }
    }
}

fn eintraege(p: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(p)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Dateien (relativ) mit Inhalt, sortiert.
fn baum(p: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut v = Vec::new();
    let mut stapel = vec![p.to_path_buf()];
    while let Some(d) = stapel.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_dir() {
                stapel.push(e.path());
            } else {
                v.push((
                    e.path().strip_prefix(p).unwrap().to_path_buf(),
                    std::fs::read(e.path()).unwrap(),
                ));
            }
        }
    }
    v.sort();
    v
}

// ----- Tests -----

#[test]
fn menue_aus_bei_env_wurzeln() {
    // Daten aus der Umgebung.
    let mut m = app_mit(
        "move-env-daten",
        |b| StorageRoots {
            data_source: RootSource::Env,
            ..wurzeln(&b.join("alt"), RootSource::Setting)
        },
        |_| String::new(),
    );
    m.oeffnen();
    assert!(!m.app().command_env().move_lumen_folder);
    assert!(m.app().dispatch(cmd::FILE_MOVE_LUMEN_FOLDER).is_none());
    // Cache aus der Umgebung.
    let mut m = app_mit(
        "move-env-cache",
        |b| StorageRoots {
            cache_source: RootSource::Env,
            ..wurzeln(&b.join("alt"), RootSource::Setting)
        },
        |_| String::new(),
    );
    m.oeffnen();
    assert!(!m.app().command_env().move_lumen_folder);
    // Ohne offenen Katalog (vor `Opened`) aus, danach an.
    let mut m = app_mit(
        "move-env-zu",
        |b| wurzeln(&b.join("alt"), RootSource::Setting),
        |_| String::new(),
    );
    assert!(!m.app().command_env().move_lumen_folder);
    m.oeffnen();
    assert!(m.app().command_env().move_lumen_folder);
}

#[test]
fn laufender_job_blockiert() {
    let mut m = app("move-busy");
    m.export.set_running(true);
    let ziel = m.basis.join("neu");
    m.verschieben_nach(&ziel);
    assert_eq!(m.app().__move_view(), Some(&MoveView::Busy));
    m.warte_id(ids::MOVE_BUSY);
    assert_eq!(m.text(ids::MOVE_BUSY), strings::MOVE_BUSY);
    // Kein Ordnerdialog, keine Pruefung.
    std::thread::sleep(Duration::from_millis(50));
    m.h.step();
    assert_eq!(m.dialog_aufrufe(), 0);
    assert!(!m.gibt(ids::MOVE_CONFIRM));
    m.klick(ids::MOVE_CLOSE);
    assert!(!m.gibt(ids::MOVE_BUSY));
    assert!(!ziel.exists());
    assert!(!m.app().__catalog_is_none());
}

/// N11 Task 10: eine laufende Schaerfe-Pruefung blockiert das Verschieben
/// wie ein Export (`work_in_flight`), ohne Ordnerdialog.
#[test]
fn laufender_schaerfe_lauf_blockiert_verschieben() {
    let mut m = app("move-busy-sharp");
    m.sharp.set_running(true);
    let ziel = m.basis.join("neu");
    m.verschieben_nach(&ziel);
    assert_eq!(m.app().__move_view(), Some(&MoveView::Busy));
    m.warte_id(ids::MOVE_BUSY);
    std::thread::sleep(Duration::from_millis(50));
    m.h.step();
    assert_eq!(m.dialog_aufrufe(), 0);
    assert!(!m.gibt(ids::MOVE_CONFIRM));
    m.klick(ids::MOVE_CLOSE);
    assert!(!ziel.exists());
}

#[test]
fn rueckfrage_zeigt_groesse_und_neustart() {
    let mut m = app("move-frage");
    let ziel = m.basis.join("neu");
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_CONFIRM);
    let groesse = lumen_catalog::lumen_dir::plan_move(&m.alt_paths(), &ziel)
        .unwrap()
        .total_bytes;
    let t = m.text(ids::MOVE_CONFIRM);
    assert!(t.contains(&format!("{} GB", gb_text(groesse))), "{t}");
    assert!(t.contains(&ziel.display().to_string()), "{t}");
    assert!(t.contains(strings::MOVE_RESTART_HINT), "{t}");
    assert_eq!(strings::MOVE_RESTART_HINT, "Lumen startet danach neu.");
    // Abbrechen: nichts geschieht.
    m.klick(ids::MOVE_CONFIRM_NO);
    assert!(!m.gibt(ids::MOVE_CONFIRM));
    assert!(!ziel.exists());
    assert!(m.opener.calls().is_empty());
    assert!(!m.app().__catalog_is_none());
    assert!(m.spawns().is_empty());
}

#[test]
fn ziel_nicht_leer_kopiert_nichts() {
    let mut m = app("move-nicht-leer");
    let ziel = m.basis.join("voll");
    std::fs::create_dir_all(&ziel).unwrap();
    std::fs::write(ziel.join("fremd.txt"), b"x").unwrap();
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_ERROR);
    assert_eq!(m.text(ids::MOVE_ERROR), strings::FOLDER_NOT_EMPTY);
    assert_eq!(
        strings::FOLDER_NOT_EMPTY,
        "Bitte einen leeren Ordner wählen."
    );
    assert_eq!(eintraege(&ziel), ["fremd.txt"]);
    assert!(m.opener.calls().is_empty());
    assert!(!m.app().__catalog_is_none());
    m.klick(ids::MOVE_CLOSE);
    assert!(!m.gibt(ids::MOVE_ERROR));
    // Im aktuellen Lumen-Ordner: abgelehnt.
    let innen = m.alt.join("unter");
    m.verschieben_nach(&innen);
    m.warte_id(ids::MOVE_ERROR);
    assert_eq!(m.text(ids::MOVE_ERROR), strings::FOLDER_INSIDE_CURRENT);
    assert!(!innen.exists());
}

#[test]
fn kein_platz_meldet() {
    let mut m = app("move-voll");
    m.app().__set_free_bytes(Some(1));
    let ziel = m.basis.join("neu");
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_ERROR);
    assert_eq!(m.text(ids::MOVE_ERROR), strings::MOVE_NO_SPACE);
    assert_eq!(
        strings::MOVE_NO_SPACE,
        "Auf dem Ziel ist nicht genug Platz."
    );
    assert!(!ziel.exists(), "nichts kopiert");
    assert!(m.opener.calls().is_empty());
    assert!(!m.app().__catalog_is_none());
}

#[test]
fn erfolg_schreibt_einstellung_und_startet_neu() {
    let mut m = app("move-erfolg");
    let vorher = baum(&m.alt);
    let ziel = m.basis.join("neu/Lumen");
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_CONFIRM);
    m.klick(ids::MOVE_CONFIRM_YES);
    m.warte("Neustart", |m| !m.spawns().is_empty());
    let s = m.app().settings.storage.clone();
    assert_eq!(s.dir, Some(ziel.clone()));
    assert_eq!(s.moved_from, Some(m.alt.clone()));
    assert_eq!(s.moved_from_cache, Some(m.alt.join("cache")));
    let spawns = m.spawns();
    assert_eq!(spawns.len(), 1);
    assert!(spawns[0].0.is_empty(), "keine Argumente");
    assert_eq!(spawns[0].1, lumen::lifecycle::move_restart_env());
    assert!(
        !spawns[0]
            .1
            .iter()
            .any(|(k, _)| k == lumen::lifecycle::ENV_RESTARTS)
    );
    assert!(m.app().__catalog_is_none());
    assert!(m.app().__move_view().is_none());
    // Einstellung auf der Platte, Katalog am Ziel, Quelle unveraendert.
    let toml = std::fs::read_to_string(m.alt.join("settings.toml")).unwrap();
    assert!(toml.contains(&ziel.display().to_string()), "{toml}");
    assert!(ziel.join("catalog.sqlite").is_file());
    assert!(ziel.join("cache/thumbs.sqlite").is_file());
    assert!(!ziel.join(lumen_catalog::lumen_dir::MOVE_TMP).exists());
    let mut nachher = baum(&m.alt);
    nachher.retain(|(p, _)| p != Path::new("settings.toml"));
    let mut vorher = vorher;
    vorher.retain(|(p, _)| p != Path::new("settings.toml"));
    assert_eq!(nachher, vorher, "alter Ordner unveraendert");
    assert!(m.opener.calls().is_empty());
}

#[test]
fn abbruch_oeffnet_alten_katalog() {
    let mut m = app("move-abbruch");
    let vorher = baum(&m.alt);
    m.app().__hold_move_copy(true);
    let ziel = m.basis.join("neu");
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_CONFIRM);
    m.klick(ids::MOVE_CONFIRM_YES);
    m.warte_id(ids::MOVE_PROGRESS);
    assert!(
        m.app().__catalog_is_none(),
        "Katalog waehrend des Kopierens zu"
    );
    assert_eq!(m.text(ids::MOVE_PROGRESS), strings::MOVE_COPYING);
    m.klick(ids::MOVE_CANCEL);
    m.warte("alter Katalog", |m| !m.opener.calls().is_empty());
    assert_eq!(m.opener.calls(), vec![(m.alt.clone(), OpenMode::MustExist)]);
    assert!(m.app().__move_view().is_none());
    assert!(!m.app().__catalog_is_none());
    let alt = m.alt.clone();
    assert_eq!(m.app().settings.storage.dir, Some(alt));
    assert_eq!(m.app().settings.storage.moved_from, None);
    assert!(m.spawns().is_empty());
    assert!(!ziel.exists(), "keine Reste im Ziel");
    let mut nachher = baum(&m.alt);
    let mut vorher = vorher;
    nachher.retain(|(p, _)| p != Path::new("settings.toml"));
    vorher.retain(|(p, _)| p != Path::new("settings.toml"));
    assert_eq!(nachher, vorher);
}

/// Nach dem Neustart: Lumen-Ordner `basis/neu`, `moved_from` = `basis/alt`.
fn nach_neustart(name: &str) -> M {
    let mut m = app_mit(
        name,
        |b| wurzeln(&b.join("neu"), RootSource::Setting),
        |b| {
            format!(
                "[storage]\ndir = {}\nmoved_from = {}\nmoved_from_cache = {}\n",
                common::toml_pfad(&b.join("neu")),
                common::toml_pfad(&b.join("alt")),
                common::toml_pfad(&b.join("alt/cache"))
            )
        },
    );
    std::fs::create_dir_all(m.basis.join("neu")).unwrap();
    std::fs::write(m.alt.join("fremd.txt"), b"f").unwrap();
    let alt = m.alt.clone();
    assert_eq!(m.app().settings.storage.moved_from, Some(alt));
    m.oeffnen();
    m.warte_id(ids::MOVE_OLD_DATA);
    m
}

#[test]
fn hinweis_alte_daten_nach_neustart() {
    let mut m = nach_neustart("move-alt-loeschen");
    let groesse = lumen_catalog::lumen_dir::moved_parts_size(&m.alt_paths());
    assert!(groesse > 0);
    let t = m.text(ids::MOVE_OLD_DATA);
    assert_eq!(t, move_old_data_text(&m.alt, groesse));
    assert!(t.contains("GB)."), "{t}");
    assert_eq!(strings::MOVE_OLD_DATA_DELETE, "Alte Daten löschen");
    m.klick(ids::MOVE_OLD_DATA_DELETE);
    m.warte("geloescht", |m| m.app().__old_data().is_none());
    assert_eq!(m.app().settings.storage.moved_from, None);
    assert_eq!(m.app().settings.storage.moved_from_cache, None);
    assert!(m.app().__move_view().is_none(), "kein Fehler");
    assert!(m.alt.join("settings.toml").is_file());
    assert!(m.alt.join("fremd.txt").is_file());
    assert!(!m.alt.join("catalog.sqlite").exists());
    assert!(!m.alt.join("catalog.lock").exists());
    assert!(!m.alt.join("cache/thumbs.sqlite").exists());

    // „Schließen“ leert `moved_from` ebenfalls, nichts geloescht.
    let mut m = nach_neustart("move-alt-schliessen");
    m.klick(ids::MOVE_OLD_DATA_CLOSE);
    assert!(m.app().__old_data().is_none());
    assert_eq!(m.app().settings.storage.moved_from, None);
    assert!(m.alt.join("catalog.sqlite").is_file());
    // Ein zweites `Opened` zeigt den Hinweis nicht wieder.
    m.oeffnen();
    std::thread::sleep(Duration::from_millis(50));
    m.h.step();
    assert!(!m.gibt(ids::MOVE_OLD_DATA));
}

/// Review Task 5 (wichtig): getrennter Cache-Ordner (Linux-Standard
/// `~/.cache/lumen`): ein Ziel darin wird abgelehnt wie eines im
/// Datenordner, nichts wird angelegt.
#[test]
fn ziel_im_getrennten_cache_abgelehnt() {
    let mut m = app_mit(
        "move-cache-getrennt",
        |b| StorageRoots {
            data_dir: b.join("alt"),
            cache_dir: b.join("alt-cache"),
            data_source: RootSource::Platform,
            cache_source: RootSource::Platform,
        },
        |_| String::new(),
    );
    m.oeffnen();
    std::fs::create_dir_all(m.basis.join("alt-cache/thumbs")).unwrap();
    let ziel = m.basis.join("alt-cache/thumbs/Lumen");
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_ERROR);
    assert_eq!(m.text(ids::MOVE_ERROR), strings::FOLDER_INSIDE_CURRENT);
    assert!(!ziel.exists());
    assert!(m.opener.calls().is_empty());
    assert!(!m.app().__catalog_is_none());
}

/// Review Task 5 (wichtig): liegt der aktuelle Lumen-Ordner unter dem
/// alten Cache-Ordner, bietet Lumen „Alte Daten löschen“ nicht an und
/// loescht nichts.
#[test]
fn hinweis_nicht_bei_verschachtelung() {
    let mut m = app_mit(
        "move-alt-verschachtelt",
        |b| wurzeln(&b.join("alt-cache/thumbs/Lumen"), RootSource::Setting),
        |b| {
            format!(
                "[storage]\ndir = {}\nmoved_from = {}\nmoved_from_cache = {}\n",
                common::toml_pfad(&b.join("alt-cache/thumbs/Lumen")),
                common::toml_pfad(&b.join("alt")),
                common::toml_pfad(&b.join("alt-cache"))
            )
        },
    );
    let neu = m.basis.join("alt-cache/thumbs/Lumen");
    std::fs::create_dir_all(&neu).unwrap();
    std::fs::write(neu.join("catalog.sqlite"), b"aktuell").unwrap();
    let vorher = baum(&m.basis);
    m.oeffnen();
    m.warte("moved_from geleert", |m| {
        m.app().settings.storage.moved_from.is_none()
    });
    std::thread::sleep(Duration::from_millis(50));
    m.h.step();
    assert!(!m.gibt(ids::MOVE_OLD_DATA));
    assert!(m.app().__old_data().is_none());
    let mut nachher = baum(&m.basis);
    nachher.retain(|(p, _)| p != Path::new("alt/settings.toml"));
    let mut vorher = vorher;
    vorher.retain(|(p, _)| p != Path::new("alt/settings.toml"));
    assert_eq!(nachher, vorher, "nichts geloescht");
}

/// Review Task 5 (2c): Fenster-Schliessen (X) waehrend des Kopierens wird
/// mit `CancelClose` aufgehalten und bricht das Verschieben ab; der alte
/// Katalog oeffnet wieder, das Ziel ist leer, kein Neustart, kein `Close`.
#[test]
fn fenster_schliessen_bricht_kopieren_ab() {
    use egui::{ViewportCommand, ViewportEvent, ViewportId};
    let mut m = app("move-fenster-zu");
    m.app().__hold_move_copy(true);
    let ziel = m.basis.join("neu");
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_CONFIRM);
    m.klick(ids::MOVE_CONFIRM_YES);
    m.warte_id(ids::MOVE_PROGRESS);
    m.h.input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    m.h.step();
    let befehle = |m: &M| -> Vec<ViewportCommand> {
        m.h.output()
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default()
    };
    let b = befehle(&m);
    assert!(b.contains(&ViewportCommand::CancelClose), "{b:?}");
    assert!(!b.contains(&ViewportCommand::Close), "{b:?}");
    m.warte("alter Katalog", |m| !m.opener.calls().is_empty());
    assert_eq!(m.opener.calls(), vec![(m.alt.clone(), OpenMode::MustExist)]);
    for _ in 0..5 {
        m.h.step();
        assert!(!befehle(&m).contains(&ViewportCommand::Close));
    }
    assert!(m.app().__move_view().is_none());
    assert!(m.spawns().is_empty());
    assert!(!ziel.exists());
    let alt = m.alt.clone();
    assert_eq!(m.app().settings.storage.dir, Some(alt));
}

// ----- Final-Review N11 -----

/// Final-Review storage-1: ein Ziel in einer Fotowurzel des Katalogs wird
/// abgelehnt (Import und Watcher saehen sonst die eigenen Vorschaubilder).
#[test]
fn ziel_in_fotowurzel_abgelehnt() {
    let mut m = app("move-fotowurzel");
    let fotos = m.basis.join("Fotos");
    std::fs::create_dir_all(&fotos).unwrap();
    m.fake
        .push(CatalogEvent::Folders(vec![lumen_catalog::FolderNode {
            id: lumen_catalog::FolderId(1),
            parent: None,
            volume_id: lumen_catalog::VolumeId(1),
            rel_path: "Fotos".into(),
            abs_path: fotos.clone(),
            name: "Fotos".into(),
            count_recursive: 0,
            is_root: true,
            offline: false,
        }]));
    m.h.step();
    m.h.step();
    let ziel = fotos.join("Lumen");
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_ERROR);
    assert_eq!(m.text(ids::MOVE_ERROR), strings::FOLDER_INSIDE_PHOTO_ROOT);
    assert!(!ziel.exists());
    assert!(m.opener.calls().is_empty());
    assert!(!m.app().__catalog_is_none());
}

/// Final-Review storage-2: ist `settings.toml` nicht lesbar (hier ein
/// Ordner), schreibt Lumen in dieser Sitzung nichts; Verschieben wird mit
/// Hinweis abgelehnt, statt nach dem Neustart den alten Ort zu oeffnen.
#[test]
fn einstellungen_unlesbar_sperren_verschieben() {
    let mut m = app_voll(
        "move-settings-unlesbar",
        |b| wurzeln(&b.join("alt"), RootSource::Setting),
        |datei, _| std::fs::create_dir_all(datei).unwrap(),
        None,
    );
    m.oeffnen();
    if m.gibt(ids::ONBOARDING_SKIP) {
        m.klick(ids::ONBOARDING_SKIP);
    }
    assert!(!m.app().settings_writer.has_path());
    let ziel = m.basis.join("neu");
    m.verschieben_nach(&ziel);
    assert_eq!(
        m.app().__move_view(),
        Some(&MoveView::Error(
            strings::FOLDER_SETTINGS_UNWRITABLE.to_owned()
        ))
    );
    m.warte_id(ids::MOVE_ERROR);
    assert_eq!(m.text(ids::MOVE_ERROR), strings::FOLDER_SETTINGS_UNWRITABLE);
    std::thread::sleep(Duration::from_millis(50));
    m.h.step();
    assert_eq!(m.dialog_aufrufe(), 0, "kein Ordnerdialog");
    assert!(!ziel.exists());
    assert!(m.spawns().is_empty());
    // Ein Schreiben ohne Datei ist kein Erfolg.
    assert!(m.app().settings_writer.flush_required().is_err());
}

/// Volumes, deren `scan` wartet, bis der Test das Tor oeffnet (haelt
/// `lumen-dir-check` an).
#[derive(Clone)]
struct Tor(Arc<(Mutex<bool>, std::sync::Condvar)>);

impl Tor {
    fn neu() -> Tor {
        Tor(Arc::new((Mutex::new(false), std::sync::Condvar::new())))
    }
    fn auf(&self) {
        *self.0.0.lock().unwrap() = true;
        self.0.1.notify_all();
    }
}

impl lumen_catalog::VolumeSource for Tor {
    fn scan(&mut self) -> Vec<lumen_catalog::VolumeInfo> {
        let mut offen = self.0.0.lock().unwrap();
        while !*offen {
            offen = self.0.1.wait(offen).unwrap();
        }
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

/// Final-Review cross-1: waehrend `lumen-dir-check` das Ziel prueft, ist
/// das Fenster modal („Ziel wird geprüft …“, keine anderen Dialoge, keine
/// Lupe); Abbrechen verwirft das spaete Ergebnis.
#[test]
fn zielpruefung_ist_modal() {
    let tor = Tor::neu();
    let mut m = app_voll(
        "move-pruefung-modal",
        |b| wurzeln(&b.join("alt"), RootSource::Setting),
        |datei, b| {
            std::fs::write(
                datei,
                format!(
                    "[onboarding]\ndone = true\n[storage]\ndir = {}\n",
                    common::toml_pfad(&b.join("alt"))
                ),
            )
            .unwrap();
        },
        Some(Box::new(tor.clone())),
    );
    m.oeffnen();
    let ziel = m.basis.join("neu");
    m.verschieben_nach(&ziel);
    m.warte("Pruefung", |m| m.app().__folder_pick().checking);
    m.h.step();
    assert_eq!(m.app().__move_view(), Some(&MoveView::Checking));
    assert!(m.app().dialog_open(), "modal waehrend der Pruefung");
    assert_eq!(m.text(ids::MOVE_PROGRESS), strings::MOVE_CHECKING);
    assert_eq!(strings::MOVE_CHECKING, "Ziel wird geprüft …");
    // Ein zweites „Verschieben“ waehrend der Pruefung oeffnet nichts.
    let dialoge = m.dialog_aufrufe();
    m.app().dispatch(cmd::FILE_MOVE_LUMEN_FOLDER);
    m.h.step();
    assert_eq!(m.app().__move_view(), Some(&MoveView::Checking));
    assert_eq!(m.dialog_aufrufe(), dialoge);
    // Abbrechen: kein Dialog mehr, das spaete Ergebnis verfaellt.
    m.klick(ids::MOVE_CANCEL);
    assert!(m.app().__move_view().is_none());
    assert!(!m.app().dialog_open());
    tor.auf();
    std::thread::sleep(Duration::from_millis(100));
    for _ in 0..5 {
        m.h.step();
    }
    assert!(!m.gibt(ids::MOVE_CONFIRM));
    assert!(m.app().__move_view().is_none());
    // Danach geht es normal weiter.
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_CONFIRM);
}

/// Final-Review cross-1: waehrend des Kopierens (Katalog zu, danach
/// Neustart) startet kein Export.
#[test]
fn kein_export_waehrend_des_kopierens() {
    use lumen::export_worker::ExportItem;
    let mut m = app("move-kein-export");
    m.app().__hold_move_copy(true);
    let ziel = m.basis.join("neu");
    m.verschieben_nach(&ziel);
    m.warte_id(ids::MOVE_CONFIRM);
    m.klick(ids::MOVE_CONFIRM_YES);
    m.warte_id(ids::MOVE_PROGRESS);
    let opts = lumen_export::Preset::Full.options(lumen_export::Target::BesideOriginal);
    let id = m
        .app()
        .start_export(vec![ExportItem::file(PathBuf::from("/x/a.NEF"))], opts);
    assert_eq!(id, None);
    assert!(m.export.0.lock().unwrap().started.is_empty());
    m.klick(ids::MOVE_CANCEL);
    m.warte("alter Katalog", |m| !m.opener.calls().is_empty());
}
