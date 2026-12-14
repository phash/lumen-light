//! Bibliothek gegen den echten Katalog (Plan N6 Task 15): Ordner hinzufuegen
//! bis zu den Kacheln (erst Platzhalter, dann echte Vorschaubilder ueber
//! `thumbs.sqlite` und `lumen-thumb-io`), Bewertung ueber einen Neustart,
//! Entfernen laesst Foto, `.lumen` und `.xmp` stehen und ein erneuter Import
//! bringt die Bearbeitung zurueck. Korpus-Kopien in einem Testordner; ohne
//! Korpus gezaehlter SKIP (mit `LUMEN_REQUIRE_FIXTURES=1` FAIL).

mod common;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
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
use lumen_core::editor::EditorState;
use lumen_sidecar::{Fingerprint, ImageRef, SidecarFile, beside_path};
use sha2::{Digest, Sha256};

type App = LumenApp<FakeRenderer>;

const DATEIEN: [&str; 2] = ["Canon_EOS_R.CR3", "Nikon_1_S2_portrait.NEF"];

thread_local! {
    /// Uhr der zuletzt gebauten App dieses Test-Threads; `warte` laesst sie
    /// je Frame um `step_dt` laufen (Neuabfrage nach `ImagesAdded` ist auf
    /// 500 ms getaktet und kaeme mit stehender Uhr nie).
    static UHR: RefCell<Option<Arc<FakeClock>>> = const { RefCell::new(None) };
}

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
    let uhr = Arc::new(FakeClock::new(1_000));
    UHR.with(|u| *u.borrow_mut() = Some(Arc::clone(&uhr)));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1420.0, 760.0))
        .with_step_dt(1.0 / 60.0)
        .build_eframe(move |cc| {
            let (r, _handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, uhr.clone());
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
        UHR.with(|u| {
            if let Some(u) = u.borrow().as_ref() {
                u.advance(16);
            }
        });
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
    // Ohne `klick`: dessen Zwischenschritte koennten den Platzhalter-Frame
    // ueberspringen.
    by_test_id(&h, ids::IMPORT_FOLDER_OPEN).click();
    let mut platzhalter: HashSet<ImageId> = HashSet::new();
    warte(&mut h, "zwei Kacheln mit Vorschaubild", |h| {
        let liste = kacheln(h);
        for id in &liste {
            if query_by_test_id(h, &ids::image_thumb_placeholder(*id)).is_some() {
                platzhalter.insert(*id);
            }
        }
        liste.len() == 2
            && liste.iter().all(|id| {
                h.state().library().textures.get(*id).is_some()
                    && query_by_test_id(h, &ids::image_thumb(*id)).is_some()
                    && query_by_test_id(h, &ids::image_thumb_placeholder(*id)).is_none()
            })
    });
    // Jede Kachel war zuerst Platzhalter, bevor das eingebettete 400er aus
    // dem echten Katalog als Textur ankam.
    for id in kacheln(&h) {
        assert!(platzhalter.contains(&id), "Kachel {id:?} ohne Platzhalter");
        let t = h.state().library().textures.get(id).unwrap();
        assert!(t.w > 0 && t.h > 0, "leere Textur fuer {id:?}");
    }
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

/// `.lumen` neben `photo` mit passender Groesse und Fingerabdruck
/// (Belichtung 0,7), wie ihn der Editor-Autosave schreibt.
fn begleitdatei(photo: &Path) {
    let inhalt = std::fs::read(photo).unwrap();
    let mut stand = EditorState::new();
    stand.adjustments.exposure = 0.7;
    let file = SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-12-01T10:00:00.000Z".into(),
        image: ImageRef::for_photo(
            photo,
            inhalt.len() as u64,
            Fingerprint(Sha256::digest(&inhalt).into()),
            None,
        ),
        edit_state: stand.to_edit_state(),
    };
    std::fs::write(beside_path(photo), lumen_sidecar::to_bytes(&file)).unwrap();
}

/// `<base>.xmp` neben `photo`. Das Schreiben von XMP (`xmp_write`) kommt
/// erst mit Task 19; bis dahin eine fremde Datei in der Form, die Task 19
/// schreibt (`xmp:Rating`/`xmp:Label` am ersten `rdf:Description`).
fn xmp_datei(photo: &Path) -> PathBuf {
    let p = photo.with_extension("xmp");
    std::fs::write(
        &p,
        concat!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n",
            " <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n",
            "  <rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n",
            "   xmp:Rating=\"4\" xmp:Label=\"Rot\"/>\n",
            " </rdf:RDF>\n",
            "</x:xmpmeta>\n",
        ),
    )
    .unwrap();
    p
}

#[test]
fn entfernen_laesst_dateien() {
    let dir = TempDir::new("lib-cat-remove");
    let Some(f) = fotos(&dir, "entfernen_laesst_dateien") else {
        return;
    };
    // Foto, `.lumen` und `.xmp` je Bild mit ihren Bytes vor dem Entfernen.
    let mut dateien: Vec<PathBuf> = Vec::new();
    for d in DATEIEN {
        let foto = f.join(d);
        begleitdatei(&foto);
        dateien.push(beside_path(&foto));
        dateien.push(xmp_datei(&foto));
        dateien.push(foto);
    }
    let vorher: HashMap<PathBuf, Vec<u8>> = dateien
        .iter()
        .map(|p| (p.clone(), std::fs::read(p).unwrap()))
        .collect();

    let mut h = app(dir.path(), &f);
    importiert(&mut h);
    let id = kacheln(&h)[0];
    // Der Import hat die Bearbeitung aus der `.lumen` uebernommen.
    warte(&mut h, "Bearbeitung aus der Begleitdatei", |h| {
        h.state()
            .library()
            .rows
            .peek(id)
            .is_some_and(|r| r.edit_hash.is_some())
    });
    let zeile = h.state().library().rows.peek(id).unwrap();
    let name = zeile.file_name.clone();
    let hash = zeile.edit_hash;

    klick(&mut h, &ids::image_tile(id));
    klick(&mut h, &ids::image_delete(id));
    let ok = ids::image_delete_confirm(id);
    warte(&mut h, "Bestaetigung", |h| {
        query_by_test_id(h, &ok).is_some()
    });
    klick(&mut h, &ok);
    warte(&mut h, "entfernt", |h| kacheln(h).len() == 1);
    for p in &dateien {
        let jetzt = std::fs::read(p).unwrap_or_else(|e| panic!("{} fehlt: {e}", p.display()));
        assert!(jetzt == vorher[p], "{} veraendert", p.display());
    }

    // Erneuter Import: dasselbe Foto kommt mit der Bearbeitung zurueck.
    klick(&mut h, ids::IMPORT_FOLDER_OPEN);
    warte(&mut h, "Bild mit Bearbeitung zurueck", |h| {
        let lib = h.state().library();
        lib.ids().len() == 2
            && lib.ids().iter().any(|i| {
                *i != id
                    && lib
                        .rows
                        .peek(*i)
                        .is_some_and(|r| r.file_name == name && r.edit_hash == hash)
            })
    });
    for p in &dateien {
        assert!(p.is_file(), "{} muss bleiben", p.display());
    }
}

// ----- Review r1 APPEDITOR-5: Neustart nach Grafikfehler -----

/// Spawner, der beim Start der neuen Instanz prueft, ob die Katalog-Sperre
/// frei ist (wie die neue Instanz es taete).
struct SperrPruefer {
    lock: PathBuf,
    frei: Arc<std::sync::Mutex<Vec<bool>>>,
}

impl lumen::app::RestartSpawner for SperrPruefer {
    fn spawn(
        &self,
        _args: &[std::ffi::OsString],
        _env: &[(String, String)],
    ) -> std::io::Result<()> {
        let f = std::fs::OpenOptions::new().write(true).open(&self.lock)?;
        let frei = f.try_lock().is_ok();
        self.frei.lock().unwrap().push(frei);
        Ok(())
    }
}

/// Der Neustart nach Device lost startet die neue Instanz erst, wenn dieser
/// Prozess die Katalog-Sperre freigegeben hat.
#[test]
fn neustart_gibt_katalogsperre_vorher_frei() {
    let dir = TempDir::new("neustart-sperre");
    let mut cat = Some(katalog(dir.path()));
    let frei: Arc<std::sync::Mutex<Vec<bool>>> = Arc::default();
    let f2 = Arc::clone(&frei);
    let lock = dir.join("daten").join("catalog.lock");
    let griff: Arc<std::sync::Mutex<Option<lumen::render::FakeHandle>>> = Arc::default();
    let g2 = Arc::clone(&griff);
    let uhr = Arc::new(FakeClock::new(1_000));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1420.0, 760.0))
        .with_step_dt(1.0 / 60.0)
        .build_eframe(move |cc| {
            let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
            *g2.lock().unwrap() = Some(handle);
            let mut deps = AppDeps::test(r, uhr.clone());
            deps.catalog = cat
                .take()
                .map(|c| Box::new(c) as Box<dyn lumen::catalog_bridge::CatalogPort>);
            deps.restart_spawner = Some(Box::new(SperrPruefer {
                lock: lock.clone(),
                frei: Arc::clone(&f2),
            }));
            LumenApp::new(cc, deps)
        });
    h.step();
    let bis = Instant::now() + Duration::from_secs(30);
    while !h.state().library().is_open() {
        assert!(Instant::now() < bis, "Katalog nicht offen");
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let handle = griff.lock().unwrap().take().unwrap();
    handle.set_lost("Geraet weg".into());
    h.step();
    assert_eq!(
        *frei.lock().unwrap(),
        vec![true],
        "Sperre beim Neustart frei"
    );
}
