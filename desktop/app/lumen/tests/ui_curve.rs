//! Tonkurven-Editor (Task 18, `ToneCurvePanel.tsx`) ueber
//! `LumenApp<FakeRenderer>` in kittest. Jede Eingabe laeuft ueber
//! `common::step_with_hook` (Ruling 16).

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{TempDir, by_test_id, query_by_test_id, step_with_hook};
use egui::accesskit::{Orientation, Role};
use egui::{Event, Modifiers, Pos2, RawInput, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::{FakeHandle, FakeRenderer, RenderCall, Target};
use lumen::session::Stage;
use lumen::strings;
use lumen::ui::ids;
use lumen::ui::panels::{Gesture, PanelHost};
use lumen_core::adjustments::ToneCurve;
use lumen_core::editor::AdjustmentsInput;

type App = LumenApp<FakeRenderer>;

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(400, 300, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

// ----- Harness -----

struct T {
    h: Harness<'static, App>,
    fake: FakeHandle,
    uhr: Arc<FakeClock>,
}

fn app() -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let mut fake = None;
    let u = uhr.clone();
    let h = Harness::builder()
        .with_size(vec2(1200.0, 1400.0))
        // Doppelklick braucht < 0,3 s Eingabezeit zwischen zwei Klicks.
        .with_step_dt(1.0 / 60.0)
        .build_eframe(|cc| {
            let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
            fake = Some(handle);
            LumenApp::new(cc, AppDeps::test(r, u))
        });
    let mut t = T {
        h,
        fake: fake.unwrap(),
        uhr,
    };
    t.h.step();
    t
}

impl T {
    fn app(&mut self) -> &mut App {
        self.h.state_mut()
    }

    fn step(&mut self) {
        self.h.step();
    }

    fn schritt(&mut self, f: impl FnOnce(&mut RawInput)) {
        step_with_hook(&mut self.h, f);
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

    /// Frames mit fortschreitender Uhr: der Verlauf committet seinen Schub.
    fn ruhe(&mut self) {
        for _ in 0..2 {
            self.uhr.advance(400);
            for _ in 0..3 {
                self.step();
            }
        }
    }

    fn zeiger(&mut self, p: Pos2) {
        self.schritt(|i| i.events.push(Event::PointerMoved(p)));
    }

    fn knopf(&mut self, p: Pos2, gedrueckt: bool) {
        self.schritt(|i| {
            i.events.push(Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: gedrueckt,
                modifiers: Modifiers::NONE,
            })
        });
    }

    fn klick(&mut self, p: Pos2) {
        self.zeiger(p);
        self.knopf(p, true);
        self.knopf(p, false);
        self.step();
    }

    fn klick_id(&mut self, id: &str) {
        let p = by_test_id(&self.h, id).rect().center();
        self.klick(p);
    }

    fn taste(&mut self, key: egui::Key, mods: Modifiers) {
        for gedrueckt in [true, false] {
            self.schritt(|i| {
                i.events.push(Event::ModifiersChanged(mods));
                i.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed: gedrueckt,
                    repeat: false,
                    modifiers: mods,
                });
            });
        }
        self.schritt(|i| i.events.push(Event::ModifiersChanged(Modifiers::NONE)));
        self.step();
    }

    fn da(&self, id: &str) -> bool {
        query_by_test_id(&self.h, id).is_some()
    }

    fn past(&self) -> usize {
        self.h.state().state().past_len()
    }

    fn kurve(&self) -> Option<ToneCurve> {
        self.h.state().state().adjustments.tone_curve.clone()
    }

    /// Punkte der wirksamen Kurve (`None` = Identitaet).
    fn punkte(&self) -> Vec<(f64, f64)> {
        self.kurve()
            .unwrap_or_else(ToneCurve::identity)
            .points
            .iter()
            .map(|p| (p.x, p.y))
            .collect()
    }

    fn flaeche(&self) -> egui::Rect {
        by_test_id(&self.h, ids::TONE_CURVE_SVG).rect()
    }

    /// Kurvenkoordinate (0..1, y nach oben) -> Bildschirm.
    fn bei(&self, x: f32, y: f32) -> Pos2 {
        let r = self.flaeche();
        pos2(r.left() + x * r.width(), r.top() + (1.0 - y) * r.height())
    }

    fn punkt(&self, i: usize) -> Pos2 {
        by_test_id(&self.h, &ids::tone_curve_point(i))
            .rect()
            .center()
    }

    fn fokussiert(&self, i: usize) -> bool {
        by_test_id(&self.h, &ids::tone_curve_point(i)).is_focused()
    }

    fn fokus(&mut self, i: usize) {
        by_test_id(&self.h, &ids::tone_curve_point(i)).focus();
        self.step();
        // egui setzt den Sperrfilter erst ab dem zweiten Frame mit Fokus.
        self.step();
        assert!(self.fokussiert(i), "Punkt {i} fokussiert");
    }

    /// Setzt die Kurve ueber `apply_adjustments` (ein Schritt) und wartet,
    /// bis der Verlauf ruht.
    fn setze_kurve(&mut self, pts: &[(f64, f64)]) {
        let punkte: Vec<_> = pts
            .iter()
            .map(|(x, y)| serde_json::json!({ "x": x, "y": y }))
            .collect();
        let input =
            AdjustmentsInput::from_json(&serde_json::json!({ "toneCurve": { "points": punkte } }));
        self.app().apply_adjustments(&input);
        self.ruhe();
        assert_eq!(self.punkte(), pts.to_vec());
    }
}

/// Bild offen und bearbeitbar, Tonkurven-Sektion offen, Licht zu, Verlauf leer.
fn bearbeitbar(name: &str) -> (T, TempDir) {
    let d = TempDir::new(name);
    jpeg(&d.join("a.jpg"));
    jpeg(&d.join("b.jpg"));
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);
    t.warte("erster Render", |a| a.image_rect().is_some());
    t.klick_id(ids::SECTION_LIGHT_TOGGLE);
    t.klick_id(ids::SECTION_CURVE_TOGGLE);
    assert!(t.da(ids::TONE_CURVE_PANEL), "Tonkurve offen");
    assert!(t.da(ids::TONE_CURVE_SVG));
    t.ruhe();
    assert_eq!(t.past(), 0);
    (t, d)
}

fn nahe(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
}

// ----- Zeiger -----

#[test]
fn klick_fuegt_punkt_ein() {
    let (mut t, _d) = bearbeitbar("kv-klick");
    let mitte = t.flaeche().center();
    t.klick(mitte);
    t.ruhe();
    let p = t.punkte();
    assert_eq!(p.len(), 3, "{p:?}");
    assert!(nahe(p[1], (0.5, 0.5)), "neuer Punkt {:?}", p[1]);
    assert_eq!(t.past(), 1);
    // Nicht auf die Kurve gezogen: Klick unter der Diagonale.
    let q = t.bei(0.25, 0.1);
    t.klick(q);
    t.ruhe();
    let p = t.punkte();
    assert_eq!(p.len(), 4, "{p:?}");
    assert!(
        nahe(p[1], (0.25, 0.1)),
        "geklemmt, nicht gefangen {:?}",
        p[1]
    );
    assert!(
        t.h.query(by().label(&format!(
            "4{}8{}",
            strings::CURVE_POINTS_MID,
            strings::CURVE_POINTS_END
        )))
        .is_some(),
        "Fusszeile zaehlt"
    );
    assert!(
        t.h.query(by().label(strings::CURVE_HELP)).is_some(),
        "Hilfetext"
    );
}

#[test]
fn klick_nach_punktgeste_nichts() {
    let (mut t, _d) = bearbeitbar("kv-geste");
    // Druck und Loslassen auf dem Schwarzpunkt: kein neuer Punkt.
    let p0 = t.punkt(0);
    t.klick(p0);
    t.ruhe();
    assert_eq!(t.punkte().len(), 2);
    assert_eq!(t.past(), 0, "Druck ohne Bewegung aendert nichts");
    assert!(t.fokussiert(0), "Klick fokussiert den Punkt");
    // Weisspunkt ziehen und ueber freier Flaeche loslassen: kein neuer Punkt.
    let p1 = t.punkt(1);
    let ziel = t.bei(0.3, 0.7);
    t.zeiger(p1);
    t.knopf(p1, true);
    t.zeiger(pos2(p1.x - 20.0, p1.y + 20.0));
    t.zeiger(ziel);
    t.knopf(ziel, false);
    t.step();
    t.ruhe();
    let p = t.punkte();
    assert_eq!(p.len(), 2, "{p:?}");
    assert_eq!(p[1].0, 1.0, "Weisspunkt bleibt bei x = 1");
    assert!((p[1].1 - 0.7).abs() < 0.01, "y folgt dem Zeiger {p:?}");
}

#[test]
fn volle_kurve_kein_punkt() {
    let (mut t, _d) = bearbeitbar("kv-voll");
    let pts: Vec<(f64, f64)> = (0..8)
        .map(|i| {
            let x = f64::from(i) / 7.0;
            (x, x)
        })
        .collect();
    t.setze_kurve(&pts);
    assert!(
        by_test_id(&t.h, ids::TONE_CURVE_ADD_POINT)
            .accesskit_node()
            .is_disabled(),
        "Hinzufuegen aus bei 8 Punkten"
    );
    let q = t.bei(0.3, 0.8);
    t.klick(q);
    t.ruhe();
    assert_eq!(t.punkte(), pts, "Klick bei voller Kurve");
    t.klick_id(ids::TONE_CURVE_ADD_POINT);
    t.ruhe();
    assert_eq!(t.punkte(), pts, "Knopf bei voller Kurve");
}

#[test]
fn doppelklick_entfernt_inneren() {
    let (mut t, _d) = bearbeitbar("kv-doppel");
    t.setze_kurve(&[(0.0, 0.0), (0.25, 0.4), (0.75, 0.6), (1.0, 1.0)]);
    let p = t.punkt(1);
    t.zeiger(p);
    t.knopf(p, true);
    t.knopf(p, false);
    t.knopf(p, true);
    t.knopf(p, false);
    t.step();
    t.ruhe();
    assert_eq!(t.punkte(), vec![(0.0, 0.0), (0.75, 0.6), (1.0, 1.0)]);
    assert_eq!(t.past(), 2, "ein Schritt");
    // Doppelklick auf einen Endpunkt entfernt nichts.
    let p = t.punkt(0);
    t.zeiger(p);
    t.knopf(p, true);
    t.knopf(p, false);
    t.knopf(p, true);
    t.knopf(p, false);
    t.step();
    t.ruhe();
    assert_eq!(t.punkte(), vec![(0.0, 0.0), (0.75, 0.6), (1.0, 1.0)]);
}

#[test]
fn endpunkt_nur_senkrecht() {
    let (mut t, _d) = bearbeitbar("kv-endpunkt");
    let p0 = t.punkt(0);
    let ziel = t.bei(0.4, 0.3);
    t.zeiger(p0);
    t.knopf(p0, true);
    t.zeiger(pos2(p0.x + 10.0, p0.y - 10.0));
    t.zeiger(ziel);
    t.knopf(ziel, false);
    t.step();
    t.ruhe();
    let p = t.punkte();
    assert_eq!(p.len(), 2, "{p:?}");
    assert_eq!(p[0].0, 0.0, "x bleibt 0");
    assert!((p[0].1 - 0.3).abs() < 0.01, "y folgt {p:?}");
}

#[test]
fn zug_ein_undo_schritt_und_drag_proxy() {
    let (mut t, _d) = bearbeitbar("kv-zug");
    let p1 = t.punkt(1);
    t.zeiger(p1);
    t.knopf(p1, true);
    let vor = t.fake.calls().len();
    for k in 1..=10 {
        t.uhr.advance(30);
        t.zeiger(pos2(p1.x, p1.y + 6.0 * k as f32));
    }
    let beim_loslassen = t.fake.calls().len();
    let waehrend: Vec<RenderCall> = t.fake.calls()[vor..beim_loslassen].to_vec();
    assert!(t.h.state().drag_active(), "Drag-Proxy beim Ziehen");
    t.knopf(pos2(p1.x, p1.y + 60.0), false);
    t.step();
    t.step();
    let nach: Vec<RenderCall> = t.fake.calls()[beim_loslassen..].to_vec();
    t.uhr.advance(300);
    t.step();
    t.step();
    assert_eq!(t.past(), 1, "ein Undo-Schritt");
    let p = t.punkte();
    assert!(p[1].1 < 0.75, "Weisspunkt gezogen {p:?}");
    assert!(!waehrend.is_empty(), "Renders beim Ziehen");
    assert!(
        waehrend.iter().all(|c| c.target == Target::Drag),
        "waehrend des Ziehens nur Drag: {waehrend:?}"
    );
    let voll = nach.iter().filter(|c| c.target == Target::Full).count();
    assert_eq!(voll, 1, "nach dem Loslassen: {nach:?}");
    assert_eq!(nach.last().map(|c| c.target), Some(Target::Full));
    assert!(!t.h.state().drag_active(), "Drag-Proxy aus");
}

/// Review Task 9: eine abgelaufene Entrauschen-Geste laesst kein
/// Entrauschen-Ziehbild zurueck: der Kurvenzug danach rendert auf das
/// N4-Ziehbild (Ruling 15).
#[test]
fn zug_nach_entrauschen_geste_nutzt_drag_proxy() {
    let (mut t, _d) = bearbeitbar("kv-zug-nach-nr");
    t.app().set("noiseReduction", 0.3, Gesture::Key);
    t.step();
    t.uhr.advance(250);
    for _ in 0..3 {
        t.step();
    }
    assert!(!t.h.state().drag_active(), "Entrauschen-Geste vorbei");
    t.ruhe();
    let p1 = t.punkt(1);
    t.zeiger(p1);
    t.knopf(p1, true);
    let vor = t.fake.calls().len();
    for k in 1..=5 {
        t.uhr.advance(30);
        t.zeiger(pos2(p1.x, p1.y + 6.0 * k as f32));
    }
    assert!(t.h.state().drag_active(), "Drag-Proxy beim Ziehen");
    let waehrend: Vec<RenderCall> = t.fake.calls()[vor..].to_vec();
    assert!(
        !waehrend.is_empty() && waehrend.iter().all(|c| c.target == Target::Drag),
        "waehrend des Ziehens nur Drag: {waehrend:?}"
    );
    t.knopf(pos2(p1.x, p1.y + 30.0), false);
    t.ruhe();
    assert!(!t.h.state().drag_active(), "Drag-Proxy aus");
}

// ----- Tasten und Fokus -----

#[test]
fn entf_auf_endpunkt_ohne_wirkung() {
    let (mut t, _d) = bearbeitbar("kv-entf-ende");
    let pts = [(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)];
    t.setze_kurve(&pts);
    t.fokus(0);
    t.taste(egui::Key::Delete, Modifiers::NONE);
    t.taste(egui::Key::Backspace, Modifiers::NONE);
    t.ruhe();
    assert_eq!(t.punkte(), pts.to_vec());
    assert!(t.fokussiert(0), "Fokus bleibt");
    assert_eq!(t.past(), 1, "kein Schritt");
}

#[test]
fn entf_innen_fokus_auf_vorigen() {
    let (mut t, _d) = bearbeitbar("kv-entf-innen");
    t.setze_kurve(&[(0.0, 0.0), (0.25, 0.4), (0.75, 0.6), (1.0, 1.0)]);
    t.fokus(2);
    t.taste(egui::Key::Delete, Modifiers::NONE);
    t.ruhe();
    assert_eq!(t.punkte(), vec![(0.0, 0.0), (0.25, 0.4), (1.0, 1.0)]);
    assert!(t.fokussiert(1), "Fokus auf dem vorigen Punkt");
    // Ruecktaste wie Entf.
    t.taste(egui::Key::Backspace, Modifiers::NONE);
    t.ruhe();
    assert_eq!(t.punkte(), vec![(0.0, 0.0), (1.0, 1.0)]);
    assert!(t.kurve().is_none(), "Identitaet -> None");
    assert!(t.fokussiert(0));
}

#[test]
fn tasten_verschieben() {
    let (mut t, _d) = bearbeitbar("kv-tasten");
    t.setze_kurve(&[(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)]);
    t.fokus(1);
    t.taste(egui::Key::ArrowUp, Modifiers::NONE);
    t.taste(egui::Key::ArrowRight, Modifiers::SHIFT);
    let p = t.punkte()[1];
    assert!((p.1 - (0.6 + 1.0 / 255.0)).abs() < 1e-12, "{p:?}");
    assert!((p.0 - (0.5 + 10.0 / 255.0)).abs() < 1e-12, "{p:?}");
    assert!(t.fokussiert(1), "Fokus bleibt");
    // Endpunkt: oben/unten wirkt.
    t.fokus(0);
    t.taste(egui::Key::ArrowUp, Modifiers::SHIFT);
    assert_eq!(t.punkte()[0], (0.0, 10.0 / 255.0));
}

#[test]
fn pfeile_links_rechts_am_endpunkt_wirkungslos() {
    let (mut t, d) = bearbeitbar("kv-pfeile-ende");
    let pts = [(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)];
    t.setze_kurve(&pts);
    t.fokus(0);
    t.taste(egui::Key::ArrowLeft, Modifiers::NONE);
    t.taste(egui::Key::ArrowRight, Modifiers::NONE);
    t.step();
    t.step();
    assert_eq!(t.punkte(), pts.to_vec(), "keine Aenderung");
    assert!(t.fokussiert(0), "kein Fokuswechsel");
    assert_eq!(
        t.h.state().session().map(|s| s.path.clone()),
        Some(d.join("a.jpg")),
        "kein Blaettern"
    );
    assert_eq!(t.past(), 1);
}

#[test]
fn punkt_hinzufuegen_fokussiert() {
    let (mut t, _d) = bearbeitbar("kv-hinzu");
    t.klick_id(ids::TONE_CURVE_ADD_POINT);
    t.step();
    t.ruhe();
    let p = t.punkte();
    assert_eq!(p.len(), 3, "{p:?}");
    assert!(
        nahe(p[1], (0.5, 0.5)),
        "Mitte der Luecke auf der Kurve {p:?}"
    );
    assert!(t.fokussiert(1), "neuer Punkt fokussiert");
    assert!(
        t.h.query(by().label(&format!(
            "3{}8{}",
            strings::CURVE_POINTS_MID,
            strings::CURVE_POINTS_END
        )))
        .is_some()
    );
    // Groesste Luecke ist jetzt 0,5..1 (erste bei Gleichstand: 0..0,5).
    t.klick_id(ids::TONE_CURVE_ADD_POINT);
    t.step();
    t.ruhe();
    let p = t.punkte();
    assert_eq!(p.len(), 4, "{p:?}");
    assert!(nahe(p[1], (0.25, 0.25)), "{p:?}");
    assert!(t.fokussiert(1));
}

#[test]
fn accesskit_labels() {
    let (mut t, _d) = bearbeitbar("kv-a11y");
    t.setze_kurve(&[(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)]);
    let erwartet = [
        (
            strings::CURVE_POINT_BLACK.to_owned(),
            0.0,
            "Eingang 0, Ausgang 0",
        ),
        (
            format!("{}1", strings::CURVE_POINT_PREFIX),
            153.0,
            "Eingang 128, Ausgang 153",
        ),
        (
            strings::CURVE_POINT_WHITE.to_owned(),
            255.0,
            "Eingang 255, Ausgang 255",
        ),
    ];
    for (i, (label, wert, text)) in erwartet.iter().enumerate() {
        let id = ids::tone_curve_point(i);
        let n = by_test_id(&t.h, &id);
        let a = n.accesskit_node();
        assert_eq!(a.role(), Role::Slider, "{i}");
        assert_eq!(a.label().as_deref(), Some(label.as_str()), "{i}");
        assert_eq!(a.numeric_value(), Some(*wert), "{i}");
        assert_eq!(a.min_numeric_value(), Some(0.0));
        assert_eq!(a.max_numeric_value(), Some(255.0));
        assert_eq!(a.value().as_deref(), Some(*text), "{i}");
        assert_eq!(a.orientation(), Some(Orientation::Vertical));
    }
}

#[test]
fn zuruecksetzen_null() {
    let (mut t, _d) = bearbeitbar("kv-reset");
    t.setze_kurve(&[(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)]);
    t.klick_id(ids::TONE_CURVE_RESET);
    t.ruhe();
    assert!(t.kurve().is_none(), "toneCurve == None");
    assert_eq!(t.past(), 2, "ein Schritt");
}
