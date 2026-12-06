//! Bibliothek gegen den echten Katalog (Plan N6 Task 15): Ordner hinzufuegen
//! bis zu den Kacheln, Bewertung ueber einen Neustart, Entfernen laesst die
//! Dateien stehen. Korpus-Kopien in einem Testordner; ohne Korpus gezaehlter
//! SKIP (mit `LUMEN_REQUIRE_FIXTURES=1` FAIL).

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{TempDir, by_test_id, query_by_test_id, step_with_hook};
use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use lumen::app::{AppDeps, DialogMissing, FileDialogPort, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::FakeRenderer;
use lumen::ui::ids;
use lumen_catalog::volumes::FakeVolumes;
use lumen_catalog::{Catalog, CatalogPaths, ImageId, VolumeInfo, VolumeKind};

type App = LumenApp<FakeRenderer>;

const DATEIEN: [&str; 2] = ["Canon_EOS_R.CR3", "Nikon_1_S2_portrait.NEF"];

struct OrdnerDialog(PathBuf);

impl FileDialogPort for OrdnerDialog {
    fn pick(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(None)
    }
    fn pick_folder(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(Some(self.0.clone()))
    }
}

/// Korpus-Kopien in `<dir>/fotos`; `None` = Korpus fehlt (SKIP).
fn fotos(dir: &TempDir, name: &str) -> Option<PathBuf> {
    let quelle = common::repo_root().join("tests-fixtures/raw-samples");
    if DATEIEN.iter().any(|d| !quelle.join(d).is_file()) {
        assert!(
            std::env::var("LUMEN_REQUIRE_FIXTURES").as_deref() != Ok("1"),
            "Korpus fehlt: {}",
            quelle.display()
        );
        println!("SKIP {name} (Korpus fehlt)");
        return None;
    }
    let ziel = dir.join("fotos");
    std::fs::create_dir_all(&ziel).unwrap();
    for d in DATEIEN {
        std::fs::copy(quelle.join(d), ziel.join(d)).unwrap();
    }
    Some(ziel)
}

fn katalog(dir: &Path) -> Catalog {
    let paths = CatalogPaths {
        data_dir: dir.join("daten"),
        cache_dir: dir.join("cache"),
    };
    let notify: lumen_catalog::Notify = Arc::new(|| {});
    let vol = VolumeInfo {
        identity: format!("path:{}", dir.display()),
        kind: VolumeKind::Fixed,
        is_card: false,
        case_insensitive: false,
        label: None,
        mount_path: dir.to_path_buf(),
    };
    Catalog::new_with_volumes(paths, notify, Box::new(FakeVolumes::new(vec![vol])))
}

fn app(dir: &Path, fotos: &Path) -> Harness<'static, App> {
    let mut cat = Some(katalog(dir));
    let fotos = fotos.to_path_buf();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1420.0, 760.0))
        .with_step_dt(1.0 / 60.0)
        .build_eframe(move |cc| {
            let (r, _handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, Arc::new(FakeClock::new(1_000)));
            deps.catalog = cat
                .take()
                .map(|c| Box::new(c) as Box<dyn lumen::catalog_bridge::CatalogPort>);
            deps.file_dialog = Some(Box::new(OrdnerDialog(fotos.clone())));
            LumenApp::new(cc, deps)
        });
    h.step();
    h
}

fn warte(
    h: &mut Harness<'static, App>,
    was: &str,
    mut ok: impl FnMut(&Harness<'static, App>) -> bool,
) {
    let bis = Instant::now() + Duration::from_secs(120);
    loop {
        h.step();
        if ok(h) {
            return;
        }
        assert!(Instant::now() < bis, "Zeit abgelaufen: {was}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn klick(h: &mut Harness<'static, App>, id: &str) {
    by_test_id(h, id).click();
    h.step();
    h.step();
}

fn kacheln(h: &Harness<'static, App>) -> Vec<ImageId> {
    h.state().library().ids().to_vec()
}

fn importiert(h: &mut Harness<'static, App>) {
    warte(h, "Katalog offen", |h| {
        query_by_test_id(h, ids::IMPORT_FOLDER_OPEN).is_some()
    });
    klick(h, ids::IMPORT_FOLDER_OPEN);
    warte(h, "zwei Kacheln", |h| {
        kacheln(h).len() == 2
            && kacheln(h)
                .iter()
                .all(|id| query_by_test_id(h, &ids::image_tile(*id)).is_some())
    });
}

#[test]
fn ordner_hinzufuegen_bis_kacheln() {
    let dir = TempDir::new("lib-cat-import");
    let Some(f) = fotos(&dir, "ordner_hinzufuegen_bis_kacheln") else {
        return;
    };
    let mut h = app(dir.path(), &f);
    warte(&mut h, "Katalog offen", |h| {
        query_by_test_id(h, ids::LIBRARY_EMPTY).is_some()
    });
    importiert(&mut h);
    // Ordner in der Quellenleiste, Zaehler aus dem Katalog.
    warte(&mut h, "Ordner", |h| {
        h.state()
            .library()
            .folders()
            .iter()
            .any(|n| n.count_recursive == 2)
    });
    warte(&mut h, "Ansage", |h| {
        h.state()
            .library()
            .announcement()
            .starts_with("Import fertig: 2 Bilder")
    });
    assert!(query_by_test_id(&h, ids::LIBRARY_EMPTY).is_none());
}

#[test]
fn bewerten_persistiert_nach_neustart() {
    let dir = TempDir::new("lib-cat-rating");
    let Some(f) = fotos(&dir, "bewerten_persistiert_nach_neustart") else {
        return;
    };
    let id;
    {
        let mut h = app(dir.path(), &f);
        importiert(&mut h);
        id = kacheln(&h)[0];
        klick(&mut h, &ids::image_tile(id));
        h.step();
        for pressed in [true, false] {
            step_with_hook(&mut h, |i| {
                i.events.push(Event::Key {
                    key: Key::Num3,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
            });
        }
        warte(&mut h, "gespeichert", |h| {
            h.state()
                .library()
                .rows
                .peek(id)
                .is_some_and(|r| r.meta.rating == 3)
        });
        // Antwort des Writers abwarten; das Schliessen arbeitet die
        // Warteschlange ohnehin ab.
        for _ in 0..20 {
            h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    // Neustart: gleicher Katalog, Bewertung aus der Datenbank.
    let mut h = app(dir.path(), &f);
    warte(&mut h, "Zeile", |h| {
        h.state()
            .library()
            .rows
            .peek(id)
            .is_some_and(|r| r.meta.rating == 3)
    });
}

#[test]
fn entfernen_laesst_dateien() {
    let dir = TempDir::new("lib-cat-remove");
    let Some(f) = fotos(&dir, "entfernen_laesst_dateien") else {
        return;
    };
    let mut h = app(dir.path(), &f);
    importiert(&mut h);
    let id = kacheln(&h)[0];
    klick(&mut h, &ids::image_tile(id));
    klick(&mut h, &ids::image_delete(id));
    let ok = ids::image_delete_confirm(id);
    warte(&mut h, "Bestaetigung", |h| {
        query_by_test_id(h, &ok).is_some()
    });
    klick(&mut h, &ok);
    warte(&mut h, "entfernt", |h| kacheln(h).len() == 1);
    for d in DATEIEN {
        assert!(f.join(d).is_file(), "{d} muss bleiben");
    }
}
