//! Lupe: Nachbarn vorab laden und vorab entwickeln (Plan N7 Task 5, Spec
//! „Vorab laden und vorab entwickeln“, „GPU und Hintergrundarbeit“).
//! `FakeCatalog`, `FakeRenderer`, `FakeLoupeOpen`; der echte
//! `LoupeOpener` mit kleinen JPEGs.

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant as StdInstant};

use common::TempDir;
use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek_mit};
use lumen::events::AppEvent;
use lumen::loupe::open::{FakeOpenCall, WindowEntry};
use lumen::loupe::{
    FakeLoupeOpen, LoupeImage, LoupeOpenEvent, LoupeOpenPort, LoupeOpener, OpenedFrom,
};
use lumen::render::{PreparedKind, RenderError, RenderSlot};
use lumen::thumb_jobs::{AppSchedClock, ThumbDeps};
use lumen_catalog::{CatalogEvent, EditRow, ImageId};
use lumen_core::editor::EditorState;
use lumen_core::editor::keys::cmd;
use lumen_core::library::loupe::NavDir;
use lumen_gpu::{GpuScheduler, NoiseModel};
use lumen_raw::{DecoderRegistry, RawMeta, Rgb16Image};

// ----- Helfer -----

struct T {
    l: L,
    open: FakeLoupeOpen,
    sched: Option<Arc<GpuScheduler>>,
}

fn lupe(n: i64) -> T {
    aufbau(n, false)
}

fn aufbau(n: i64, mit_sched: bool) -> T {
    let open = FakeLoupeOpen::default();
    let o2 = open.clone();
    let slot: Arc<Mutex<Option<Arc<GpuScheduler>>>> = Arc::default();
    let slot2 = Arc::clone(&slot);
    let a = Aufbau {
        deps: Box::new(move |d| {
            d.loupe_open = Some(Box::new(o2));
            if mit_sched {
                let sched = GpuScheduler::new(Arc::new(AppSchedClock(Arc::clone(&d.clock))));
                *slot2.lock().unwrap() = Some(Arc::clone(&sched));
                d.thumbs = Some(ThumbDeps {
                    sched,
                    backend: None,
                });
            }
        }),
        ..Aufbau::default()
    };
    let l = bibliothek_mit(n, a);
    let sched = slot.lock().unwrap().take();
    T { l, open, sched }
}

/// Fenster-IDs eines Auftrags.
fn ids_von(w: &[Option<WindowEntry>; 3]) -> [Option<i64>; 3] {
    [0, 1, 2].map(|k| w[k].as_ref().map(|e| e.0))
}

fn modell(s: f32) -> NoiseModel {
    NoiseModel {
        sigma: [[s; 8]; 3],
        ref_long_edge: 1000,
    }
}

fn bearbeitet(hash: u8, entrauschen: f64) -> EditRow {
    let mut state = EditorState::new().to_edit_state();
    state.adjustments.exposure = 0.5;
    state.adjustments.noise_reduction = entrauschen;
    EditRow {
        state,
        revision: 1,
        edit_hash: [hash; 32],
        provisional: false,
    }
}

fn bild_rgb() -> Arc<Rgb16Image> {
    Arc::new(Rgb16Image {
        width: 300,
        height: 200,
        data: vec![30_000; 300 * 200 * 3],
    })
}

impl T {
    fn oeffne(&mut self, id: i64) {
        self.l.app().open_loupe(ImageId(id), OpenedFrom::Button);
        self.l.laufen(1);
    }

    fn aktuell(&self) -> Option<i64> {
        self.l.a().loupe().map(|v| v.state.current)
    }

    fn bild<R>(&self, id: i64, f: impl FnOnce(&LoupeImage) -> R) -> Option<R> {
        self.l.a().loupe().and_then(|v| v.image(id)).map(f)
    }

    fn platz(&self, id: i64) -> RenderSlot {
        self.l
            .a()
            .loupe()
            .and_then(|v| v.slot_of(id))
            .expect("Bild im Fenster")
    }

    /// Letzter `request`-Auftrag: Fenster-IDs, Richtung, Generation.
    fn letzter_auftrag(&self) -> ([Option<i64>; 3], NavDir, u64) {
        self.open
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                FakeOpenCall::Request {
                    window,
                    dir,
                    generation,
                } => Some((ids_von(window), *dir, *generation)),
                FakeOpenCall::Cancel(_) => None,
            })
            .expect("kein Auftrag")
    }

    fn abgebrochen(&self) -> Vec<i64> {
        self.open
            .calls()
            .iter()
            .filter_map(|c| match c {
                FakeOpenCall::Cancel(id) => Some(*id),
                FakeOpenCall::Request { .. } => None,
            })
            .collect()
    }

    /// Generation des letzten Auftrags, der `id` enthaelt.
    fn generation(&self, id: i64) -> u64 {
        self.open
            .requests()
            .into_iter()
            .rev()
            .find(|(w, _)| w.iter().flatten().any(|e| e.0 == id))
            .map(|(_, g)| g)
            .expect("Decode beauftragt")
    }

    /// Letzte `read_edit`-Anfrage fuer `id`.
    fn edit_req(&self, id: i64) -> Option<u64> {
        self.l.fake.calls().iter().rev().find_map(|c| match c {
            Call::ReadEdit(i, r) if i.0 == id => Some(*r),
            _ => None,
        })
    }

    fn edit_reqs(&self, id: i64) -> usize {
        self.l
            .fake
            .count(|c| matches!(c, Call::ReadEdit(i, _) if i.0 == id))
    }

    /// Antwort des Lesethreads ohne Frame.
    fn edit_antwort(&mut self, id: i64, row: Option<EditRow>) {
        let req = self.edit_req(id).expect("read_edit gestellt");
        self.l.fake.push(CatalogEvent::EditRead {
            req,
            id: ImageId(id),
            row: row.map(Box::new),
        });
    }

    fn edit(&mut self, id: i64, row: Option<EditRow>) {
        self.edit_antwort(id, row);
        self.l.laufen(1);
    }

    /// Decode liefert den Proxy; wartet, bis er im Platz liegt.
    fn proxy(&mut self, id: i64) {
        let generation = self.generation(id);
        self.open.push(LoupeOpenEvent::Editable {
            id,
            generation,
            proxy: bild_rgb(),
            meta: RawMeta::default(),
        });
        // Aktuelles Bild: Quelle hochgeladen; Nachbar: CPU-Proxy da (seine
        // Quelle kommt erst, wenn er rendern darf).
        self.l.warte("Proxy angekommen", |l| {
            l.a().loupe().is_some_and(|v| {
                v.image(id)
                    .is_some_and(|i| i.proxy.is_some() && (v.img.id != id || i.installed || i.live))
            })
        });
    }

    /// Frames laufen lassen, bis `ok`; je Frame hoechstens ein
    /// Nachbar-Render (Spec „GPU und Hintergrundarbeit“).
    fn warte_vorab(&mut self, was: &str, ok: impl Fn(&T) -> bool) {
        let bis = std::time::Instant::now() + Duration::from_secs(60);
        let mut vorher = self.develop_lupe();
        while !ok(self) {
            assert!(std::time::Instant::now() < bis, "Zeit abgelaufen: {was}");
            self.l.step();
            let jetzt = self.develop_lupe();
            assert!(jetzt - vorher <= 1, "mehr als ein Render je Frame");
            vorher = jetzt;
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Zahl der Lupen-Quellen, die gerade auf der (Attrappen-)GPU liegen
    /// bzw. unterwegs sind, ohne das aktuelle Bild.
    fn nachbar_quellen(&self) -> usize {
        self.l.a().loupe().map_or(0, |v| {
            v.neighbors
                .iter()
                .flatten()
                .filter(|n| n.installed || n.uploading)
                .count()
        })
    }

    fn full(&mut self, id: i64) {
        let generation = self.generation(id);
        self.open.push(LoupeOpenEvent::Full {
            id,
            generation,
            full: bild_rgb(),
        });
    }

    fn develop(&self, s: RenderSlot) -> u64 {
        self.l.render.develop_calls(s)
    }

    fn develop_lupe(&self) -> u64 {
        (0..3).map(|k| self.develop(RenderSlot::Loupe(k))).sum()
    }
}

// ----- Fenster und Decode -----

#[test]
fn reihenfolge_aktuell_richtung_andere() {
    let mut t = lupe(9);
    t.oeffne(5);
    let (w, dir, g) = t.letzter_auftrag();
    assert_eq!(w, [Some(5), Some(6), Some(4)]);
    assert_eq!(dir, NavDir::Forward);
    let e = t.open.requests().last().unwrap().0[1].clone().unwrap();
    assert_eq!(e, (6, PathBuf::from("/fotos/b6.jpg"), false));
    t.l.app().dispatch(cmd::LOUPE_PREV);
    t.l.laufen(1);
    assert_eq!(t.aktuell(), Some(4));
    let (w2, dir2, g2) = t.letzter_auftrag();
    assert_eq!(w2, [Some(4), Some(3), Some(5)]);
    assert_eq!(dir2, NavDir::Backward);
    assert!(g2 > g);
}

#[test]
fn sofortbild_der_nachbarn_vorab() {
    let mut t = lupe(9);
    t.l.app().open_loupe(ImageId(5), OpenedFrom::Button);
    // Im selben Aufruf: aktuelles Bild und beide Nachbarn in Lupengroesse.
    let r = t.l.a().__loupe_thumb_requests();
    let ids: Vec<i64> = r.iter().map(|(i, _)| i.0).collect();
    assert_eq!(ids, vec![5, 6, 4]);
    assert!(r.iter().all(|(_, px)| *px == r[0].1 && *px > 0));
    t.l.laufen(1);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.step();
    let r = t.l.a().__loupe_thumb_requests();
    let ids: Vec<i64> = r.iter().map(|(i, _)| i.0).collect();
    assert_eq!(ids, vec![5, 6, 4, 7], "nur das neue Bild");
}

#[test]
fn abbruch_beim_verlassen() {
    let mut t = lupe(9);
    t.oeffne(5);
    assert!(t.abgebrochen().is_empty());
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(1);
    assert_eq!(t.abgebrochen(), vec![4]);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(1);
    assert_eq!(t.abgebrochen(), vec![4, 5]);
}

#[test]
fn spaetes_ergebnis_verworfen() {
    let mut t = lupe(9);
    t.oeffne(5);
    let g1 = t.generation(5);
    for _ in 0..2 {
        t.l.app().dispatch(cmd::LOUPE_NEXT);
        t.l.laufen(1);
    }
    assert_eq!(t.aktuell(), Some(7));
    let installs = t.l.render.slot_installs().len();
    // Bild 5 ist nicht mehr im Fenster, Bild 8 kam erst spaeter hinein.
    for id in [5, 8] {
        t.open.push(LoupeOpenEvent::Editable {
            id,
            generation: g1,
            proxy: bild_rgb(),
            meta: RawMeta::default(),
        });
    }
    t.l.laufen(3);
    std::thread::sleep(Duration::from_millis(30));
    t.l.laufen(2);
    assert!(t.bild(5, |_| ()).is_none());
    assert_eq!(t.bild(8, |i| i.proxy.is_some()), Some(false));
    assert_eq!(
        t.l.render.slot_installs().len(),
        installs,
        "nichts installiert"
    );
    // Bild 5 kommt zurueck ins Fenster: das Ergebnis des frueheren
    // Aufenthalts gilt weiter nicht, das neue schon.
    t.l.app().dispatch(cmd::LOUPE_PREV);
    t.l.laufen(1);
    assert_eq!(t.aktuell(), Some(6));
    t.open.push(LoupeOpenEvent::Editable {
        id: 5,
        generation: g1,
        proxy: bild_rgb(),
        meta: RawMeta::default(),
    });
    t.l.laufen(2);
    assert_eq!(t.bild(5, |i| i.proxy.is_some()), Some(false));
    t.proxy(5);
    assert_eq!(t.bild(5, |i| i.proxy.is_some()), Some(true));
}

// ----- Vorab entwickeln -----

#[test]
fn vorab_nur_in_frames_ohne_eigenen_render() {
    let mut t = lupe(9);
    t.oeffne(5);
    for id in [5, 6, 4] {
        t.proxy(id);
    }
    let (n6, n4) = (t.platz(6), t.platz(4));
    assert_eq!(t.develop_lupe(), 0, "ohne Edit kein Render");
    // Alle Edits im selben Frame: erst das aktuelle Bild.
    for id in [5, 6, 4] {
        t.edit_antwort(id, None);
    }
    t.l.step();
    assert_eq!(t.develop(RenderSlot::Loupe(0)), 1);
    assert_eq!(t.develop(n6) + t.develop(n4), 0, "Frame mit eigenem Render");
    // Danach je Frame hoechstens ein Nachbar, der in Richtung zuerst, und
    // hoechstens eine Nachbar-Quelle zugleich.
    t.warte_vorab("Nachbar in Richtung", |t| {
        assert!(t.nachbar_quellen() <= 1);
        t.develop(n6) == 1
    });
    assert_eq!(t.develop(n4), 0);
    t.warte_vorab("anderer Nachbar", |t| {
        assert!(t.nachbar_quellen() <= 1);
        t.develop(n4) == 1
    });
    t.l.laufen(3);
    assert_eq!(t.develop_lupe(), 3, "jedes Bild genau einmal");
    assert_eq!(t.nachbar_quellen(), 0, "Quellen nach dem Render frei");
}

#[test]
fn nachbar_quelle_nach_render_frei() {
    let mut t = lupe(9);
    t.oeffne(5);
    t.proxy(6);
    let n6 = t.platz(6);
    assert!(!t.l.render.slot_releases().contains(&n6));
    assert_eq!(t.nachbar_quellen(), 0, "ohne Edit keine Quelle");
    t.edit(6, None);
    t.warte_vorab("Nachbar entwickelt", |t| t.develop(n6) == 1);
    assert!(t.l.render.slot_releases().contains(&n6));
    assert_eq!(t.bild(6, |i| (i.live, i.installed)), Some((true, false)));
    assert_eq!(
        t.bild(6, |i| i.proxy.is_some()),
        Some(true),
        "CPU-Proxy bleibt"
    );
}

#[test]
fn blaetter_frame_ohne_develop() {
    let mut t = lupe(9);
    t.oeffne(5);
    t.proxy(5);
    t.proxy(6);
    t.edit(5, None);
    t.edit(6, None);
    t.l.warte("Nachbar entwickelt", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.image(6))
            .is_some_and(|i| i.live)
    });
    let tex6 =
        t.l.a()
            .__slot_texture(t.platz(6))
            .expect("Ausgabe des Nachbarn");
    let vorher = t.develop_lupe();
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.step();
    assert_eq!(t.aktuell(), Some(6));
    assert_eq!(t.develop_lupe(), vorher, "kein Develop im Blaetter-Frame");
    assert_eq!(t.l.a().__loupe_image(), Some(tex6), "Textur getauscht");
    assert!(t.l.a().loupe().unwrap().live);
}

#[test]
fn edit_aenderung_verwirft_vorab_render() {
    let mut t = lupe(9);
    t.oeffne(5);
    t.proxy(6);
    t.edit(6, None);
    let n6 = t.platz(6);
    t.warte_vorab("Nachbar entwickelt", |t| t.develop(n6) == 1);
    let reqs = t.edit_reqs(6);
    let drops = t.l.render.slot_drops().len();
    // Meta-Aenderung (gleicher `edit_hash`): nichts am Bild.
    t.l.zeilen
        .entry(6)
        .or_insert_with(|| common::library::zeile(6))
        .meta
        .rating = 3;
    t.l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(6)]));
    t.l.laufen(3);
    assert_eq!(
        t.bild(6, |i| i.row.as_ref().map(|r| r.meta.rating)),
        Some(Some(3))
    );
    assert_eq!(t.edit_reqs(6), reqs);
    assert_eq!(t.develop(n6), 1);
    assert_eq!(t.l.render.slot_drops().len(), drops);
    assert_eq!(t.bild(6, |i| i.live), Some(true));
    // Neuer `edit_hash` (z. B. Batch): Ausgabe verworfen, Edit neu gelesen,
    // neu entwickelt.
    t.l.zeilen.get_mut(&6).unwrap().edit_hash = Some([9; 32]);
    t.l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(6)]));
    t.l.laufen(3);
    assert_eq!(t.bild(6, |i| i.live), Some(false));
    assert!(t.l.render.slot_drops()[drops..].contains(&n6));
    assert_eq!(t.edit_reqs(6), reqs + 1);
    t.edit(6, Some(bearbeitet(9, 0.0)));
    t.l.warte("neu entwickelt", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.image(6))
            .is_some_and(|i| i.live)
    });
    assert_eq!(t.develop(n6), 2);
    let (s, p) = t.l.render.slot_calls().last().cloned().unwrap();
    assert_eq!(s, n6);
    assert_eq!(p.adjustments.exposure, 0.5);
}

#[test]
fn neu_render_nur_mit_entrauschen() {
    for (entrauschen, renders) in [(0.4, 2), (0.0, 1)] {
        let mut t = lupe(9);
        t.l.render
            .set_noise(|k, _| modell(if k == PreparedKind::Noise { 0.2 } else { 0.1 }));
        t.oeffne(5);
        t.edit(5, Some(bearbeitet(1, entrauschen)));
        t.proxy(5);
        t.l.laufen(1);
        assert_eq!(t.develop(RenderSlot::Loupe(0)), 1);
        let (_, p) = t.l.render.slot_calls().last().cloned().unwrap();
        assert_eq!(p.noise, Some(modell(0.1)), "erst das Proxy-Modell");
        t.full(5);
        t.l.warte("volles Modell", |l| {
            l.a().loupe().is_some_and(|v| v.noise_full)
        });
        t.l.laufen(2);
        assert_eq!(
            t.develop(RenderSlot::Loupe(0)),
            renders,
            "noiseReduction {entrauschen}"
        );
        if renders == 2 {
            let (_, p) = t.l.render.slot_calls().last().cloned().unwrap();
            assert_eq!(p.noise, Some(modell(0.2)), "volles Modell");
        }
    }
}

#[test]
fn sigma_auch_fuer_nachbar_gegen_richtung() {
    let mut t = lupe(9);
    t.l.render
        .set_noise(|k, _| modell(if k == PreparedKind::Noise { 0.2 } else { 0.1 }));
    t.oeffne(5);
    let g4 = t.bild(4, |i| i.generation).unwrap();
    t.full(4);
    t.l.warte("sigma des anderen Nachbarn", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.image(4))
            .is_some_and(|i| i.noise_full)
    });
    assert!(t.l.render.noise_jobs().contains(&g4));
    assert_eq!(
        t.bild(4, |i| i.full.is_some()),
        Some(false),
        "Full verworfen"
    );
    assert_eq!(
        t.bild(4, |i| i.noise),
        Some(Some(modell(0.2))),
        "Skalar bleibt"
    );
}

#[test]
fn full_nur_aktuell_und_richtung() {
    let mut t = lupe(9);
    t.oeffne(5);
    let gens: Vec<u64> = [4, 5, 6]
        .iter()
        .map(|&id| t.bild(id, |i| i.generation).unwrap())
        .collect();
    // Schaetzung anhalten: `Full` des anderen Nachbarn ist schon nach dem
    // Auftrag weg.
    t.l.render.hold_noise(true);
    for id in [4, 5, 6] {
        t.full(id);
    }
    t.l.laufen(2);
    t.l.warte("Noise-Auftrag begonnen", |l| {
        !l.render.noise_jobs().is_empty()
    });
    let mut behalten = t.l.a().loupe().unwrap().kept_full();
    behalten.sort_unstable();
    assert_eq!(behalten, vec![5, 6]);
    t.l.render.hold_noise(false);
    t.l.warte("alle geschaetzt", |l| {
        l.a()
            .loupe()
            .is_some_and(|v| v.images().all(|i| i.noise_full))
    });
    let mut jobs = t.l.render.noise_jobs();
    jobs.sort_unstable();
    let mut erwartet = gens.clone();
    erwartet.sort_unstable();
    assert_eq!(jobs, erwartet, "sigma fuer alle drei");
    let mut behalten = t.l.a().loupe().unwrap().kept_full();
    behalten.sort_unstable();
    assert_eq!(behalten, vec![5, 6], "genau zwei Vollbilder");
    // Richtungswechsel: 4 wird aktuell, 5 der andere Nachbar -> 5 verwirft.
    t.l.app().dispatch(cmd::LOUPE_PREV);
    t.l.laufen(1);
    let mut behalten = t.l.a().loupe().unwrap().kept_full();
    behalten.sort_unstable();
    // 4 gab sein `Full` als anderer Nachbar schon ab (Neu-Decode fuer den
    // Zoom: Task 6), 5 ist jetzt der andere Nachbar, 3 ist neu: keins.
    assert_eq!(behalten, Vec::<i64>::new());
    assert_eq!(t.bild(4, |i| i.full_seen), Some(true));
}

#[test]
fn schwerer_vorab_render_erst_nach_250ms_ruhe() {
    let mut t = lupe(9);
    t.l.render.script_predict_ms(Some(50.0));
    t.oeffne(4);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(1);
    assert_eq!(t.aktuell(), Some(5));
    t.proxy(6);
    t.edit(6, None);
    let n6 = t.platz(6);
    t.l.laufen(5);
    assert_eq!(t.develop(n6), 0, "Vorhersage > 8 ms: wartet auf Ruhe");
    t.l.uhr.advance(249);
    t.l.laufen(1);
    assert_eq!(t.develop(n6), 0);
    assert_eq!(t.nachbar_quellen(), 0, "wartet ohne GPU-Quelle");
    t.l.uhr.advance(1);
    t.warte_vorab("nach 250 ms ohne Eingabe", |t| t.develop(n6) == 1);
}

#[test]
fn interaction_bei_jedem_blaettern() {
    let mut t = lupe(9);
    t.oeffne(2);
    let _ = t.l.app().events();
    let mut n = 0;
    for _ in 0..3 {
        t.l.app().dispatch(cmd::LOUPE_NEXT);
        t.l.laufen(1);
        n +=
            t.l.app()
                .events()
                .iter()
                .filter(|e| matches!(e, AppEvent::Interaction(_)))
                .count();
    }
    assert_eq!(n, 3);
    assert_eq!(t.aktuell(), Some(5));
}

#[test]
fn oom_schaltet_vorab_aus() {
    let mut t = lupe(9);
    t.oeffne(5);
    t.proxy(6);
    let banner = t.l.a().banners().len();
    t.l.render.script_target_oom();
    t.edit(6, None);
    t.l.warte("Vorab aus", |l| {
        l.a().loupe().is_some_and(|v| v.prefetch_off)
    });
    let v = t.l.a().loupe().unwrap();
    assert!(v.prefetch_off);
    assert!(v.neighbors.iter().all(Option::is_none));
    assert_eq!(t.l.a().loupe_counters().prefetch_disabled_oom, 1);
    assert_eq!(t.l.a().banners().len(), banner, "kein Banner");
    let ab = t.abgebrochen();
    assert!(ab.contains(&6) && ab.contains(&4), "{ab:?}");
    assert_eq!(t.letzter_auftrag().0, [Some(5), None, None]);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(1);
    assert_eq!(t.letzter_auftrag().0, [Some(6), None, None]);
    assert_eq!(t.l.a().loupe_counters().prefetch_disabled_oom, 1);
}

#[test]
fn schliessen_gibt_alles_frei() {
    let mut t = lupe(9);
    t.oeffne(5);
    t.proxy(5);
    t.proxy(6);
    let drops = t.l.render.slot_drops().len();
    // Noch nicht abgeholtes `Full` (Thread meldete vor dem `cancel`).
    t.full(6);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(1);
    assert!(t.l.a().loupe().is_none());
    assert_eq!(t.open.pending(), 0, "Kanal beim Schliessen geleert");
    // Spaetes Ereignis nach dem Schliessen: verworfen, nicht aufgehoben.
    t.full(4);
    t.l.laufen(1);
    assert_eq!(t.open.pending(), 0, "spaetes Ereignis verworfen");
    let d = &t.l.render.slot_drops()[drops..];
    for s in [
        RenderSlot::Loupe(0),
        RenderSlot::Loupe(1),
        RenderSlot::Loupe(2),
        RenderSlot::Tile,
    ] {
        assert!(d.contains(&s), "{s:?} frei");
    }
    let ab = t.abgebrochen();
    for id in [5, 6, 4] {
        assert!(ab.contains(&id), "Decode {id} abgebrochen: {ab:?}");
    }
}

#[test]
fn hintergrund_pausiert_waehrend_lupen_decode() {
    let mut t = aufbau(9, true);
    let sched = t.sched.clone().expect("Scheduler");
    assert!(!sched.foreground_decode());
    t.oeffne(5);
    assert!(
        sched.foreground_decode(),
        "Lupen-Decode des aktuellen Bildes"
    );
    t.full(6);
    t.l.laufen(2);
    assert!(sched.foreground_decode(), "Nachbar-Decode aendert nichts");
    t.full(5);
    t.l.laufen(2);
    assert!(!sched.foreground_decode(), "nach Full des aktuellen Bildes");
}

// ----- Echter Decode -----

fn jpeg(dir: &TempDir, name: &str) -> PathBuf {
    jpeg_gross(dir, name, 48, 32)
}

fn jpeg_gross(dir: &TempDir, name: &str, w: u32, h: u32) -> PathBuf {
    let p = dir.join(name);
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x * 5) as u8, (y * 7) as u8, ((x + y) * 3) as u8])
    });
    img.save(&p).unwrap();
    p
}

/// Ereignisse sammeln, bis `fertig` sie annimmt (hoechstens 30 s).
fn sammle(
    o: &LoupeOpener,
    mut alle: Vec<LoupeOpenEvent>,
    fertig: impl Fn(&[LoupeOpenEvent]) -> bool,
) -> Vec<LoupeOpenEvent> {
    let bis = StdInstant::now() + Duration::from_secs(30);
    while !fertig(&alle) {
        alle.extend(o.poll());
        assert!(StdInstant::now() < bis, "Zeit abgelaufen");
        std::thread::sleep(Duration::from_millis(5));
    }
    alle
}

fn ist_full(e: &LoupeOpenEvent, id: i64) -> bool {
    matches!(e, LoupeOpenEvent::Full { id: i, .. } if *i == id)
}

#[test]
fn echter_oeffner_nachbarn_der_reihe_nach() {
    let dir = TempDir::new("lupe-vorab-echt");
    let (a, b, c) = (
        jpeg(&dir, "a.jpg"),
        jpeg(&dir, "b.jpg"),
        jpeg(&dir, "c.jpg"),
    );
    let o = LoupeOpener::spawn(Arc::new(DecoderRegistry::with_builtin()), Arc::new(|| {}));
    o.request(
        [
            Some((1, a.clone(), false)),
            Some((2, b.clone(), false)),
            Some((3, c, false)),
        ],
        NavDir::Forward,
        7,
    );
    let ev = sammle(&o, Vec::new(), |e| {
        (1..=3).all(|id| e.iter().any(|x| ist_full(x, id)))
    });
    // Ein Decode zugleich, in Fensterreihenfolge.
    let folge: Vec<i64> = ev.iter().map(LoupeOpenEvent::id).collect();
    let mut sortiert = folge.clone();
    sortiert.sort_unstable();
    assert_eq!(folge, sortiert, "{folge:?}");
    assert!(ev.iter().all(|e| e.generation() == 7));
    // Schon dekodierte Bilder im Fenster: kein zweiter Decode.
    o.request(
        [
            Some((2, b.clone(), false)),
            Some((1, a.clone(), false)),
            None,
        ],
        NavDir::Backward,
        8,
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(o.poll().is_empty(), "kein zweiter Decode");
    // `cancel` vergisst das Bild: ein neuer Auftrag dekodiert es wieder.
    o.cancel(1);
    o.request(
        [Some((2, b, false)), Some((1, a, false)), None],
        NavDir::Backward,
        9,
    );
    let ev = sammle(&o, Vec::new(), |e| e.iter().any(|x| ist_full(x, 1)));
    assert!(ev.iter().all(|e| e.id() == 1 && e.generation() == 9));
}

/// Review Task 5: `cancel` ohne neuen Auftrag beendet den Decode endgueltig
/// (Lupe schliessen); erst ein neuer Auftrag dekodiert wieder.
#[test]
fn echter_oeffner_cancel_ohne_auftrag_still() {
    let dir = TempDir::new("lupe-vorab-cancel");
    // Gross genug, dass die `cancel` den ersten Decode noch laufend treffen.
    let gross = |n: &str| jpeg_gross(&dir, n, 6000, 4000);
    let (a, b, c) = (gross("a.jpg"), gross("b.jpg"), gross("c.jpg"));
    let o = LoupeOpener::spawn(Arc::new(DecoderRegistry::with_builtin()), Arc::new(|| {}));
    let fenster = [
        Some((1, a.clone(), false)),
        Some((2, b, false)),
        Some((3, c, false)),
    ];
    o.request(fenster, NavDir::Forward, 4);
    for id in 1..=3 {
        o.cancel(id);
    }
    // Was vor den `cancel` schon gemeldet war, verwerfen.
    std::thread::sleep(Duration::from_millis(50));
    drop(o.poll());
    std::thread::sleep(Duration::from_millis(1500));
    assert!(o.poll().is_empty(), "nach cancel kein neuer Decode");
    // Auch nach fertigem Decode: cancel startet nichts neu.
    o.request(
        [Some((1, a.clone(), false)), None, None],
        NavDir::Forward,
        5,
    );
    sammle(&o, Vec::new(), |e| e.iter().any(|x| ist_full(x, 1)));
    o.cancel(1);
    std::thread::sleep(Duration::from_millis(300));
    assert!(o.poll().is_empty(), "fertiges Bild nach cancel nicht neu");
    o.request([Some((1, a, false)), None, None], NavDir::Forward, 6);
    let ev = sammle(&o, Vec::new(), |e| e.iter().any(|x| ist_full(x, 1)));
    assert!(ev.iter().all(|e| e.generation() == 6));
}

/// Review Task 5: umbenannte Datei im Fenster (gleiche ID, anderer Pfad)
/// wird neu dekodiert.
#[test]
fn echter_oeffner_neuer_pfad_neu_dekodiert() {
    let dir = TempDir::new("lupe-vorab-pfad");
    let (a, b) = (jpeg(&dir, "a.jpg"), jpeg(&dir, "b.jpg"));
    let o = LoupeOpener::spawn(Arc::new(DecoderRegistry::with_builtin()), Arc::new(|| {}));
    o.request([Some((1, a, false)), None, None], NavDir::Forward, 1);
    sammle(&o, Vec::new(), |e| e.iter().any(|x| ist_full(x, 1)));
    o.request([Some((1, b, false)), None, None], NavDir::Forward, 2);
    let ev = sammle(&o, Vec::new(), |e| e.iter().any(|x| ist_full(x, 1)));
    assert!(ev.iter().all(|e| e.generation() == 2));
}

// ----- Re-Review 1 zu Task 7: Wiederaufnahme nach GPU-Fehler -----

/// Upload-Versuche (Proxy-Auftraege) fuer das Fensterbild `id`.
fn upload_versuche(t: &T, id: i64) -> usize {
    let g = t.bild(id, |i| i.generation).expect("Bild im Fenster");
    t.l.render.proxy_jobs().iter().filter(|x| **x == g).count()
}

#[test]
fn oom_aktuell_nach_freigabe_ein_weiterer_versuch() {
    let mut t = lupe(9);
    t.oeffne(5);
    t.edit(5, None);
    // Der erste Upload scheitert am Grafikspeicher; nach dem Freigeben der
    // Nachbarn gelingt der eine weitere Versuch.
    t.l.render.script_prepare_error(RenderError::oom("voll"));
    let generation = t.generation(5);
    t.open.push(LoupeOpenEvent::Editable {
        id: 5,
        generation,
        proxy: bild_rgb(),
        meta: RawMeta::default(),
    });
    t.l.warte("aktuelles Bild live nach Wiederaufnahme", |l| {
        l.a().loupe().is_some_and(|v| v.live)
    });
    t.l.laufen(4);
    assert_eq!(upload_versuche(&t, 5), 2, "genau ein weiterer Versuch");
    let v = t.l.a().loupe().unwrap();
    assert!(v.prefetch_off && !v.gpu_failed);
    assert_eq!(t.develop(RenderSlot::Loupe(0)), 1);
    assert_eq!(t.l.a().loupe_counters().shown_oom, 1);
}

#[test]
fn nachbar_fehler_frischer_versuch_als_aktuelles() {
    let mut t = lupe(9);
    t.oeffne(5);
    t.proxy(5);
    t.edit(5, None);
    t.l.warte("aktuelles Bild live", |l| {
        l.a().loupe().is_some_and(|v| v.live)
    });
    // Upload des Nachbarn 6 scheitert (kein OOM): Nachbar gesperrt.
    t.l.render.script_prepare_error(RenderError::new("kaputt"));
    t.proxy(6);
    t.edit(6, None);
    t.l.warte("Nachbar gescheitert", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.image(6))
            .is_some_and(|i| i.gpu_failed)
    });
    t.l.laufen(4);
    assert_eq!(
        upload_versuche(&t, 6),
        1,
        "als Nachbar kein zweiter Versuch"
    );
    assert!(!t.l.a().loupe().unwrap().prefetch_off, "kein OOM");
    // Weiterblaettern: als aktuelles Bild genau ein frischer Versuch.
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(1);
    assert_eq!(t.aktuell(), Some(6));
    t.l.warte("6 live als aktuelles Bild", |l| {
        l.a().loupe().is_some_and(|v| v.live)
    });
    t.l.laufen(4);
    assert_eq!(upload_versuche(&t, 6), 2);
}

/// Fix-Runde 1 Task 16: ein bereitgestelltes Vollbild (Bild der ruhenden
/// Editor-Sitzung) ersetzt den Decode: `Editable` (Proxy wie `open_staged`)
/// und `Full` mit demselben `Arc`, ohne die Datei zu lesen (sie gibt es hier
/// nicht); die Nachbarn dekodieren danach normal.
#[test]
fn echter_oeffner_bereitgestelltes_vollbild_ohne_decode() {
    let dir = TempDir::new("lupe-vorab-bereit");
    let b = jpeg(&dir, "b.jpg");
    let fehlt = dir.join("gibt-es-nicht.NEF");
    let full = Arc::new(Rgb16Image {
        width: 3000,
        height: 2000,
        data: (0..3000 * 2000 * 3).map(|i| (i % 65_521) as u16).collect(),
    });
    let o = LoupeOpener::spawn(Arc::new(DecoderRegistry::with_builtin()), Arc::new(|| {}));
    o.provide(1, fehlt.clone(), Arc::clone(&full), RawMeta::default());
    o.request(
        [Some((1, fehlt.clone(), false)), Some((2, b, false)), None],
        NavDir::Forward,
        3,
    );
    let ev = sammle(&o, Vec::new(), |e| ist_full_von(e, 1) && ist_full_von(e, 2));
    assert!(
        !ev.iter()
            .any(|e| matches!(e, LoupeOpenEvent::Failed { id: 1, .. })),
        "Datei nicht gelesen: {ev:?}"
    );
    let erwartet = lumen_raw::box_downscale(&full, lumen_raw::PROXY_MAX_LONG_EDGE);
    let proxy = ev
        .iter()
        .find_map(|e| match e {
            LoupeOpenEvent::Editable { id: 1, proxy, .. } => Some(Arc::clone(proxy)),
            _ => None,
        })
        .expect("Editable fuer Bild 1");
    assert_eq!(*proxy, erwartet, "Proxy wie open_staged");
    assert!(ev.iter().any(|e| matches!(e,
        LoupeOpenEvent::Full { id: 1, full: f, generation: 3 } if Arc::ptr_eq(f, &full))));
    // Erst Bild 1, dann der Nachbar (Fensterreihenfolge).
    let erstes = ev.iter().map(LoupeOpenEvent::id).next();
    assert_eq!(erstes, Some(1));
    // Ein Auftrag ohne das Bild vergisst die Bereitstellung: ein spaeterer
    // Auftrag liest die (fehlende) Datei.
    o.request([None, None, None], NavDir::Forward, 4);
    o.request([Some((1, fehlt, false)), None, None], NavDir::Forward, 5);
    let ev = sammle(&o, Vec::new(), |e| {
        e.iter()
            .any(|x| matches!(x, LoupeOpenEvent::Failed { id: 1, .. }))
    });
    assert!(ev.iter().all(|e| e.generation() == 5));
}

fn ist_full_von(e: &[LoupeOpenEvent], id: i64) -> bool {
    e.iter().any(|x| ist_full(x, id))
}

/// Decoder, der den Decode bis zum Abbruch anhaelt (keine Vorschau).
struct HalteDecoder;

const HALTE_KENNUNG: &[u8] = b"LUMENR1HALT";

impl lumen_raw::Decoder for HalteDecoder {
    fn id(&self) -> &str {
        "lumen-r1-halt"
    }

    fn probe(&self, head: &[u8], _ext: &str) -> lumen_raw::Claim {
        if head.len() > 4 + HALTE_KENNUNG.len()
            && &head[4..4 + HALTE_KENNUNG.len()] == HALTE_KENNUNG
        {
            lumen_raw::Claim::Primary
        } else {
            lumen_raw::Claim::No
        }
    }

    fn embedded_preview(
        &self,
        _src: &lumen_raw::RawSource,
        _min: u32,
    ) -> Result<Option<Vec<u8>>, lumen_raw::RawError> {
        Ok(None)
    }

    fn decode(
        &self,
        _src: &lumen_raw::RawSource,
        _mode: lumen_raw::DecodeMode,
        cx: &lumen_raw::TaskCx,
        _out: &mut dyn lumen_raw::ImageSink,
    ) -> Result<RawMeta, lumen_raw::RawError> {
        while !cx.is_cancelled() {
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(lumen_raw::RawError::Cancelled)
    }
}

/// Abschluss-Review R1 (app-loupe 3): `provide` waehrend des laufenden
/// Decodes desselben Bildes ersetzt ihn (kein zweiter voller Decode neben
/// dem Loader); ein schon fertiges Bild nimmt kein Vollbild mehr an.
#[test]
fn echter_oeffner_provide_ersetzt_laufenden_decode() {
    let dir = TempDir::new("lupe-r1-provide");
    let p = dir.join("halt.NEF");
    let mut b = b"II*\0".to_vec();
    b.extend_from_slice(HALTE_KENNUNG);
    b.resize(256, 0);
    std::fs::write(&p, b).unwrap();
    let mut r = DecoderRegistry::with_builtin();
    r.register(Arc::new(HalteDecoder), 10);
    let o = LoupeOpener::spawn(Arc::new(r), Arc::new(|| {}));
    o.request(
        [Some((1, p.clone(), false)), None, None],
        NavDir::Forward,
        4,
    );
    std::thread::sleep(Duration::from_millis(150));
    let full = Arc::new(Rgb16Image {
        width: 64,
        height: 48,
        data: vec![20_000; 64 * 48 * 3],
    });
    o.provide(1, p.clone(), Arc::clone(&full), RawMeta::default());
    let ev = sammle(&o, Vec::new(), |e| ist_full_von(e, 1));
    assert!(ev.iter().all(|e| e.generation() == 4));
    assert!(
        ev.iter()
            .any(|e| matches!(e, LoupeOpenEvent::Editable { id: 1, .. })),
        "Proxy aus dem Vollbild"
    );
    let geliefert = ev
        .iter()
        .find_map(|e| match e {
            LoupeOpenEvent::Full { full, .. } => Some(Arc::clone(full)),
            _ => None,
        })
        .unwrap();
    assert!(Arc::ptr_eq(&geliefert, &full), "dasselbe Vollbild");
    drop(geliefert);
    drop(ev);
    // Fertiges Bild: ein weiteres `provide` haelt nichts fest.
    let zweites = Arc::new(Rgb16Image {
        width: 64,
        height: 48,
        data: vec![1; 64 * 48 * 3],
    });
    o.provide(1, p, Arc::clone(&zweites), RawMeta::default());
    std::thread::sleep(Duration::from_millis(300));
    assert!(o.poll().is_empty(), "kein neues Ereignis");
    assert_eq!(Arc::strong_count(&zweites), 1, "nicht gespeichert");
}

/// Abschluss-Review R1 (app-loupe 9): eine Panik im Preparer von
/// `lumen-loupe-prep` kommt als Fehler zurueck; der Zaehler sinkt, der
/// Thread arbeitet weiter.
#[test]
fn prep_panik_wird_fehler() {
    use lumen::loupe::{LoupePrep, LoupePrepJob};
    use lumen::render::{PrepareJob, Preparer};
    let preparer: Preparer<u32> = Arc::new(|job: PrepareJob| {
        assert!(job.generation() != 1, "Testpanik");
        Ok(7)
    });
    let prep = LoupePrep::new(preparer, Arc::new(|| {}));
    let job = |g: u64| LoupePrepJob {
        slot: RenderSlot::Loupe(0),
        generation: g,
        job: PrepareJob::Noise {
            generation: g,
            image: Arc::new(Rgb16Image {
                width: 1,
                height: 1,
                data: vec![0; 3],
            }),
        },
    };
    prep.send(job(1)).unwrap();
    prep.send(job(2)).unwrap();
    let bis = StdInstant::now() + Duration::from_secs(10);
    let mut r = Vec::new();
    while r.len() < 2 {
        r.extend(prep.poll());
        assert!(StdInstant::now() < bis, "keine Ergebnisse: {}", r.len());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        (r[0].0, r[0].1, r[0].2),
        (RenderSlot::Loupe(0), 1, PreparedKind::Noise)
    );
    assert!(r[0].3.is_err(), "Panik als Fehler");
    assert_eq!(r[1].1, 2);
    assert_eq!(r[1].3.as_ref().ok(), Some(&7), "Thread lebt weiter");
    assert_eq!(prep.pending(), [0, 0]);
}

/// Abschluss-Review R1 (app-loupe 9): eine Panik auf `lumen-loupe-open`
/// (hier beim Verkleinern eines kaputten bereitgestellten Vollbilds) meldet
/// das Bild als gescheitert; der Thread dekodiert danach weiter.
#[test]
fn echter_oeffner_panik_meldet_fehler() {
    let dir = TempDir::new("lupe-r1-panik");
    let (a, b) = (jpeg(&dir, "a.jpg"), jpeg(&dir, "b.jpg"));
    let o = LoupeOpener::spawn(Arc::new(DecoderRegistry::with_builtin()), Arc::new(|| {}));
    o.set_proxy_edge(100);
    // Kaputt: Kanten ohne Pixel, das Verkleinern greift ins Leere.
    let kaputt = Arc::new(Rgb16Image {
        width: 4000,
        height: 3000,
        data: Vec::new(),
    });
    o.provide(1, a.clone(), kaputt, RawMeta::default());
    o.request([Some((1, a, false)), None, None], NavDir::Forward, 5);
    let ev = sammle(&o, Vec::new(), |e| {
        e.iter()
            .any(|x| matches!(x, LoupeOpenEvent::Failed { id: 1, .. }))
    });
    assert!(ev.iter().all(|e| e.generation() == 5));
    o.request([Some((2, b, false)), None, None], NavDir::Forward, 6);
    sammle(&o, Vec::new(), |e| ist_full_von(e, 2));
}
