//! Vorschaubilder der App (Plan N6 Task 20, Spec „Vorschaubild-Cache“,
//! A16, A42, A54): Editor-Vorschaubild nach Verlassen bzw. 2 s Ruhe, nie
//! waehrend eines Zugs; Hintergrund-Auftraege aus `ThumbWanted`; Pause des
//! Hintergrunds nach Edit-Aenderungen und waehrend des Vordergrund-Decodes;
//! „Vorschaubilder neu erzeugen“. `FakeCatalog` + `FakeRenderer` + Attrappe
//! des Hintergrund-Renderers; JPEG-Kodierung laeuft echt auf `lumen-io`.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek_ids, thumb_cache, zeile};
use common::{TempDir, by_test_id};
use egui::Modifiers;
use lumen::params::params_for_state;
use lumen::render::fake::FAKE_THUMB;
use lumen::session::Stage;
use lumen::thumb_jobs::{AppSchedClock, ThumbBackend, ThumbDeps};
use lumen::ui::ids;
use lumen::view::View as MainView;
use lumen_catalog::edit_hash::edit_hash;
use lumen_catalog::query::{LibraryQuery, Source};
use lumen_catalog::schema::ImageRow;
use lumen_catalog::thumbs::src_sig_stat;
use lumen_catalog::{CatalogEvent, ImageId, ThumbKind, ThumbScope};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::keys::cmd;
use lumen_core::library::filter::LibraryFilter;
use lumen_gpu::{Admit, GpuScheduler, ThumbJob, ThumbOutput};
use serde_json::json;

// ----- Attrappe des Hintergrund-Renderers -----

#[derive(Default)]
struct BgInner {
    jobs: Vec<ThumbJob>,
    prio: Vec<Vec<i64>>,
    outputs: Vec<ThumbOutput>,
    lost: usize,
}

#[derive(Clone, Default)]
struct FakeBg(Arc<Mutex<BgInner>>);

impl FakeBg {
    fn jobs(&self) -> Vec<ThumbJob> {
        self.0.lock().unwrap().jobs.clone()
    }
    fn liefere(&self, o: ThumbOutput) {
        self.0.lock().unwrap().outputs.push(o);
    }
}

impl ThumbBackend for FakeBg {
    fn enqueue(&self, job: ThumbJob) {
        self.0.lock().unwrap().jobs.push(job);
    }
    fn prioritize(&self, ids: &[i64]) {
        self.0.lock().unwrap().prio.push(ids.to_vec());
    }
    fn try_recv(&self) -> Option<ThumbOutput> {
        let mut z = self.0.lock().unwrap();
        (!z.outputs.is_empty()).then(|| z.outputs.remove(0))
    }
    fn device_lost(&self) {
        self.0.lock().unwrap().lost += 1;
    }
}

struct T {
    l: L,
    bg: FakeBg,
    sched: Arc<GpuScheduler>,
}

/// Bibliothek mit dem Hintergrund-Renderer-Ersatz; `zeilen` wie `Aufbau`.
fn aufbau(ids: Vec<i64>, zeilen: HashMap<i64, ImageRow>, thumbs: Option<PathBuf>) -> T {
    let bg = FakeBg::default();
    let slot: Arc<Mutex<Option<Arc<GpuScheduler>>>> = Arc::default();
    let (bg2, slot2) = (bg.clone(), Arc::clone(&slot));
    let l = bibliothek_ids(
        ids.into_iter().map(ImageId).collect(),
        Aufbau {
            zeilen,
            thumbs,
            deps: Box::new(move |d| {
                let sched = GpuScheduler::new(Arc::new(AppSchedClock(Arc::clone(&d.clock))));
                *slot2.lock().unwrap() = Some(Arc::clone(&sched));
                d.thumbs = Some(ThumbDeps {
                    sched,
                    backend: Some(Box::new(bg2)),
                });
            }),
            ..Aufbau::default()
        },
    );
    let sched = slot.lock().unwrap().take().expect("ThumbDeps angelegt");
    T { l, bg, sched }
}

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(40, 30, |x, y| {
        image::Rgb([(x * 6) as u8, (y * 8) as u8, ((x + y) * 3) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

/// Zeilen mit echten JPEGs in `dir` (`b<id>.jpg`).
fn echte_zeilen(dir: &Path, ids: &[i64]) -> HashMap<i64, ImageRow> {
    ids.iter()
        .map(|&id| {
            let mut r = zeile(id);
            r.path = dir.join(format!("b{id}.jpg"));
            jpeg(&r.path);
            (id, r)
        })
        .collect()
}

fn stand(e: f64) -> ImageEditState {
    let mut adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    adj["exposure"] = json!(e);
    serde_json::from_value(json!({ "adjustments": adj })).unwrap()
}

fn offen(l: &L) -> Option<i64> {
    l.a().session().and_then(|s| s.image_id).map(|i| i.0)
}

/// Bild oeffnen, Katalog-Stand beantworten, warten bis bearbeitbar.
fn oeffnen(l: &mut L, id: i64, state: Option<ImageEditState>) {
    l.app().open_catalog_image(ImageId(id));
    l.laufen(1);
    let req = l
        .fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::LoadEdit(i, r) if *i == ImageId(id) => Some(*r),
            _ => None,
        })
        .expect("kein load_edit");
    l.fake.push(CatalogEvent::Edit {
        req,
        id: ImageId(id),
        state: state.map(Box::new),
        revision: 0,
        sidecar: None,
    });
    l.laufen(1);
    l.warte(&format!("Bild {id} bearbeitbar"), |l| {
        offen(l) == Some(id) && l.a().stage() == Stage::Editable
    });
}

fn anfragen(l: &L) -> usize {
    l.render.thumb_requests().len()
}

fn gespeichert(l: &L, id: i64) -> Vec<lumen_catalog::RenderedThumb> {
    l.fake
        .stored_thumbs()
        .into_iter()
        .filter(|(i, _)| *i == ImageId(id))
        .map(|(_, t)| t)
        .collect()
}

fn bearbeiten(l: &mut L, e: f64) {
    l.app().set_adjustment(AdjustmentKey::Exposure, e);
    l.laufen(1);
}

// ----- Editor-Vorschaubild -----

#[test]
fn editor_thumb_nach_2s_ruhe() {
    let d = TempDir::new("t20-ruhe");
    let mut t = aufbau(vec![1, 2], echte_zeilen(d.path(), &[1, 2]), None);
    let l = &mut t.l;
    oeffnen(l, 1, None);
    l.laufen(2);
    assert_eq!(anfragen(l), 0, "ohne Bearbeitung kein Editor-Vorschaubild");
    bearbeiten(l, 0.4);
    l.uhr.advance(1_900);
    l.laufen(2);
    assert_eq!(anfragen(l), 0, "vor 2 s Ruhe nichts");
    l.uhr.advance(200);
    l.laufen(2);
    let req = l.render.thumb_requests();
    assert_eq!(req.len(), 1, "nach 2 s Ruhe genau ein Auftrag");
    let es = l.a().state().to_edit_state();
    let (p, kante) = &req[0];
    assert_eq!(*kante, 1600);
    assert_eq!(p.adjustments, params_for_state(&es, None).adjustments);
    assert!(!p.bypass);
    l.warte("store_thumb", |l| !gespeichert(l, 1).is_empty());
    let s = &gespeichert(l, 1)[0];
    assert_eq!(s.kind, ThumbKind::Developed);
    assert_eq!(s.edit_hash, Some(edit_hash(&es)));
    let r = zeile(1);
    assert_eq!(s.src_sig, src_sig_stat(r.size, r.mtime_ns));
    assert_eq!((s.w400, s.h400), FAKE_THUMB);
    assert!(!s.jpeg400.is_empty(), "JPEG auf lumen-io kodiert");
    // Gleicher Stand: kein zweiter Auftrag, auch nicht nach weiterer Ruhe.
    l.uhr.advance(5_000);
    l.laufen(2);
    assert_eq!(anfragen(l), 1);
}

#[test]
fn editor_thumb_nach_verlassen() {
    let d = TempDir::new("t20-verlassen");
    let mut t = aufbau(vec![1, 2, 3], echte_zeilen(d.path(), &[1, 2, 3]), None);
    let l = &mut t.l;
    // Unbearbeitet verlassen: nichts.
    oeffnen(l, 3, None);
    l.app().dispatch(cmd::VIEW_LIBRARY);
    l.laufen(2);
    assert_eq!(anfragen(l), 0);
    // Bearbeitet, sofort zurueck in die Bibliothek (keine 2 s Ruhe).
    oeffnen(l, 1, None);
    bearbeiten(l, 0.3);
    l.app().dispatch(cmd::VIEW_LIBRARY);
    l.laufen(2);
    assert_eq!(l.a().view(), MainView::Library);
    assert_eq!(anfragen(l), 1, "Verlassen in die Bibliothek");
    l.warte("store_thumb 1", |l| !gespeichert(l, 1).is_empty());
    // Bearbeitet, dann ein anderes Bild oeffnen.
    oeffnen(l, 2, None);
    bearbeiten(l, -0.5);
    let es2 = l.a().state().to_edit_state();
    l.app().open_catalog_image(ImageId(3));
    l.laufen(1);
    assert_eq!(anfragen(l), 2, "Bildwechsel");
    l.warte("store_thumb 2", |l| !gespeichert(l, 2).is_empty());
    assert_eq!(gespeichert(l, 2)[0].edit_hash, Some(edit_hash(&es2)));
}

fn zeiger(l: &mut L, p: egui::Pos2) {
    l.schritt(|i| i.events.push(egui::Event::PointerMoved(p)));
}

fn knopf(l: &mut L, p: egui::Pos2, gedrueckt: bool) {
    l.schritt(|i| {
        i.events.push(egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed: gedrueckt,
            modifiers: Modifiers::NONE,
        })
    });
}

#[test]
fn nie_waehrend_ziehen() {
    let d = TempDir::new("t20-ziehen");
    let mut t = aufbau(vec![1], echte_zeilen(d.path(), &[1]), None);
    let l = &mut t.l;
    oeffnen(l, 1, None);
    l.laufen(1);
    // Zug an der Belichtung, der Zeiger bleibt unten.
    let spur = by_test_id(&l.h, &ids::slider(AdjustmentKey::Exposure)).rect();
    let p = spur.center();
    zeiger(l, p);
    knopf(l, p, true);
    for k in 1..=3 {
        zeiger(l, p + egui::vec2(6.0 * k as f32, 0.0));
    }
    assert!(l.a().drag_active(), "Testaufbau: kein Zug");
    assert_ne!(l.a().state().adjustments.exposure, 0.0);
    l.uhr.advance(3_000);
    l.laufen(2);
    assert!(l.a().drag_active(), "Zug laeuft noch");
    assert_eq!(anfragen(l), 0, "kein Vorschaubild waehrend des Zugs");
    knopf(l, p + egui::vec2(18.0, 0.0), false);
    l.laufen(1);
    assert!(!l.a().drag_active());
    l.uhr.advance(2_100);
    l.laufen(2);
    assert_eq!(anfragen(l), 1, "nach dem Zug und 2 s Ruhe");
}

// ----- Scheduler -----

#[test]
fn editaenderung_pausiert_hintergrund() {
    let d = TempDir::new("t20-pause");
    let mut t = aufbau(vec![1], echte_zeilen(d.path(), &[1]), None);
    oeffnen(&mut t.l, 1, None);
    t.l.laufen(2);
    assert_eq!(t.sched.admit(1.0), Admit::Go, "ohne Interaktion offen");
    bearbeiten(&mut t.l, 0.6);
    match t.sched.admit(1.0) {
        Admit::Wait(ms) => assert!(ms > 0 && ms <= 250, "Wait({ms})"),
        a => panic!("nach Regleraenderung erwartet Wait, war {a:?}"),
    }
    t.l.uhr.advance(250);
    assert_eq!(t.sched.admit(1.0), Admit::Go, "nach 250 ms wieder offen");
    // Undo ist ebenfalls eine Edit-Aenderung.
    t.l.app().dispatch(cmd::EDIT_UNDO);
    t.l.laufen(1);
    assert!(
        matches!(t.sched.admit(1.0), Admit::Wait(_)),
        "Undo pausiert"
    );
}

#[test]
fn vordergrund_decode_pausiert_hintergrund() {
    let d = TempDir::new("t20-decode");
    let mut t = aufbau(vec![1], echte_zeilen(d.path(), &[1]), None);
    assert!(!t.sched.foreground_decode());
    t.l.app().open_catalog_image(ImageId(1));
    assert!(
        t.sched.foreground_decode(),
        "Oeffnen setzt den Vordergrund-Decode"
    );
    assert!(matches!(t.sched.admit(1.0), Admit::Wait(_)));
    let l = &mut t.l;
    l.warte("Vollbild", |l| {
        l.a()
            .session()
            .is_some_and(|s| s.full_available || s.finished)
    });
    l.laufen(1);
    assert!(!t.sched.foreground_decode(), "nach Full wieder frei");
    assert_eq!(t.sched.admit(1.0), Admit::Go);
}

// ----- Hintergrund-Auftraege -----

fn wanted(id: i64, kind: ThumbKind, edit: Option<ImageEditState>, no_mmap: bool) -> CatalogEvent {
    CatalogEvent::ThumbWanted {
        id: ImageId(id),
        kind,
        path: PathBuf::from(format!("/fotos/b{id}.nef")),
        no_mmap,
        src_sig: [id as u8; 32],
        edit: edit.map(Box::new),
    }
}

#[test]
fn lumen_import_plant_entwickelt() {
    let mut t = aufbau(vec![1, 2], HashMap::new(), None);
    let e = stand(0.7);
    t.l.fake
        .push(wanted(1, ThumbKind::Developed, Some(e.clone()), false));
    t.l.fake.push(wanted(2, ThumbKind::Decoded, None, false));
    t.l.laufen(1);
    let jobs = t.bg.jobs();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].image_id, 1);
    assert_eq!(jobs[0].params, Some(params_for_state(&e, None)));
    assert_eq!(jobs[0].edit_hash, Some(edit_hash(&e)));
    assert_eq!(jobs[1].image_id, 2);
    assert_eq!(jobs[1].params, None, "Decoded = PV2-Standard im Renderer");
    assert_eq!(jobs[1].edit_hash, None);
}

#[test]
fn thumb_job_traegt_no_mmap_und_signatur() {
    let mut t = aufbau(vec![4], HashMap::new(), None);
    t.l.fake
        .push(wanted(4, ThumbKind::Developed, Some(stand(0.1)), true));
    t.l.laufen(1);
    let j = &t.bg.jobs()[0];
    assert!(j.no_mmap);
    assert_eq!(j.src_sig, [4; 32]);
    assert_eq!(j.path, PathBuf::from("/fotos/b4.nef"));
}

fn ausgabe(id: i64, edit_hash: Option<[u8; 32]>) -> ThumbOutput {
    ThumbOutput {
        image_id: id,
        src_sig: [id as u8; 32],
        edit_hash,
        rgba1600: Some((16, 12, [90u8, 120, 150, 255].repeat(16 * 12))),
        rgba400: (4, 3, [90u8, 120, 150, 255].repeat(12)),
        reduced_edge: None,
        error: None,
    }
}

#[test]
fn stale_bis_neu() {
    let d = TempDir::new("t20-stale");
    let e = stand(0.9);
    let h_neu = edit_hash(&e);
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.edit_hash = Some(h_neu);
    z.insert(1, r);
    let db = thumb_cache(&d, &[(1, ThumbKind::Developed, Some([9; 32]))]);
    let mut t = aufbau(vec![1, 2], z, Some(db.clone()));
    let l = &mut t.l;
    l.warte("Vorschau 1", |l| {
        l.a().library().textures.get(ImageId(1)).is_some()
    });
    assert!(
        l.gibt(&ids::image_stale(ImageId(1))),
        "alter Edit-Hash: veraltet"
    );
    l.fake
        .push(wanted(1, ThumbKind::Developed, Some(e.clone()), false));
    l.laufen(1);
    assert_eq!(t.bg.jobs().len(), 1);
    t.bg.liefere(ausgabe(1, Some(h_neu)));
    let l = &mut t.l;
    l.warte("store_thumb", |l| !gespeichert(l, 1).is_empty());
    let s = &gespeichert(l, 1)[0];
    assert_eq!(s.kind, ThumbKind::Developed);
    assert_eq!(s.src_sig, [1; 32]);
    assert_eq!(s.edit_hash, Some(h_neu));
    assert_eq!((s.w400, s.h400), (4, 3));
    assert!(s.jpeg1600.is_some());
    // Bis der Katalog das neue Bild meldet, bleibt das Abzeichen.
    l.laufen(1);
    assert!(l.gibt(&ids::image_stale(ImageId(1))));
    // Katalog legt es ab und meldet `ThumbStored`.
    let c = lumen_catalog::ThumbCache::open(&db, "u");
    c.put_400(
        ImageId(1),
        ThumbKind::Developed,
        [1; 32],
        Some(h_neu),
        s.w400,
        s.h400,
        s.jpeg400.clone(),
    )
    .unwrap();
    l.fake.push(CatalogEvent::ThumbStored(ImageId(1)));
    l.warte("neue Textur", |l| {
        l.a()
            .library()
            .textures
            .get(ImageId(1))
            .is_some_and(|t| t.edit_hash == Some(h_neu))
    });
    l.laufen(1);
    assert!(
        !l.gibt(&ids::image_stale(ImageId(1))),
        "neu: nicht veraltet"
    );
}

#[test]
fn fehlerhafte_ausgabe_speichert_nichts() {
    let mut t = aufbau(vec![1], HashMap::new(), None);
    let mut o = ausgabe(1, None);
    o.error = Some("kaputt".into());
    o.rgba1600 = None;
    o.rgba400 = (0, 0, Vec::new());
    t.bg.liefere(o);
    t.l.laufen(3);
    assert!(
        gespeichert(&t.l, 1).is_empty(),
        "eingebettete Vorschau bleibt"
    );
}

// ----- Neu erzeugen -----

#[test]
fn rebuild_auswahl_sonst_quelle() {
    let mut t = aufbau(vec![1, 2, 3], HashMap::new(), None);
    let l = &mut t.l;
    l.klick_kachel(2, Modifiers::COMMAND);
    l.klick_kachel(3, Modifiers::COMMAND);
    l.app().dispatch(cmd::LIBRARY_REBUILD_THUMBS);
    l.laufen(1);
    let scopes: Vec<ThumbScope> = l
        .fake
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::RebuildThumbs(s) => Some(s),
            _ => None,
        })
        .collect();
    match &scopes[..] {
        [ThumbScope::Images(v)] => {
            let mut v = v.clone();
            v.sort();
            assert_eq!(v, vec![ImageId(2), ImageId(3)]);
        }
        s => panic!("erwartet Auswahl, war {s:?}"),
    }
    l.app().dispatch(cmd::ESCAPE);
    l.laufen(1);
    assert!(l.a().library().selection().is_empty());
    l.app().dispatch(cmd::LIBRARY_REBUILD_THUMBS);
    l.laufen(1);
    let letzte = l
        .fake
        .calls()
        .into_iter()
        .rev()
        .find_map(|c| match c {
            Call::RebuildThumbs(s) => Some(s),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        letzte,
        ThumbScope::Query(LibraryQuery {
            source: Source::All,
            filter: LibraryFilter::default(),
            sticky: Vec::new(),
        })
    );
}

#[test]
fn geraeteverlust_meldet_hintergrund() {
    let mut t = aufbau(vec![1], HashMap::new(), None);
    t.l.render.set_lost("Testverlust".into());
    t.l.laufen(2);
    assert_eq!(t.bg.0.lock().unwrap().lost, 1);
}
