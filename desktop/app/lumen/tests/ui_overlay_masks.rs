//! Masken-Overlays (Plan N4 Task 16, Spec „Masken“ → „Overlays“) ueber
//! `LumenApp<FakeRenderer>` in kittest. Jede Eingabe laeuft ueber
//! `common::step_with_hook` (Ruling 16 N3).

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{TempDir, by_test_id, query_by_test_id, step_with_hook};
use egui::accesskit::Role;
use egui::{Event, Modifiers, Pos2, RawInput, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::{FakeHandle, FakeRenderer, Target};
use lumen::session::Stage;
use lumen::ui::panels::{Gesture, PanelHost};
use lumen::ui::{ids, viewport};
use lumen_core::editor::LinearPoint;
use lumen_core::editor::keys::cmd;
use lumen_core::editor::overlay::{HandleId, OverlayCtx, OverlayEdit, mask_handles};
use lumen_core::mask::{
    LinearMask, MaskId, MaskInstance, MaskKind, MaskShape, PointUv, RadialMask,
};
use lumen_core::transform::{CropHandle, CropRect};

type App = LumenApp<FakeRenderer>;

/// Groesse des Testbildes (= Proxy, kein Verkleinern).
const QUELLE: [u32; 2] = [400, 300];

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(QUELLE[0], QUELLE[1], |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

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
        .with_size(vec2(900.0, 700.0))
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
            assert!(Instant::now() < bis, "Zeit abgelaufen: {was}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Frames mit fortschreitender Uhr: der Verlauf committet offene Schuebe.
    fn ruhe(&mut self) {
        for _ in 0..2 {
            self.uhr.advance(400);
            for _ in 0..3 {
                self.step();
            }
        }
    }

    fn bild(&self) -> egui::Rect {
        self.h.state().image_rect().expect("kein Bildrechteck")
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
    }

    /// Ziehen in 10 Schritten zu je 30 ms; `pause` = nach dem 5. Schritt
    /// 300 ms Ruhe (der Verlauf teilt den Zug).
    fn ziehen(&mut self, von: Pos2, weg: Vec2, pause: bool) {
        self.zeiger(von);
        self.knopf(von, true);
        for k in 1..=10 {
            self.uhr.advance(30);
            if pause && k == 6 {
                self.uhr.advance(300);
                self.step();
            }
            self.zeiger(von + weg * (k as f32 / 10.0));
        }
        self.knopf(von + weg, false);
        self.step();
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
    }

    fn fokus(&mut self, id: &str) {
        by_test_id(&self.h, id).focus();
        self.step();
        // egui setzt den Sperrfilter erst ab dem zweiten Frame mit Fokus.
        self.step();
    }

    fn mitte(&self, id: &str) -> Pos2 {
        by_test_id(&self.h, id).rect().center()
    }

    fn da(&self, id: &str) -> bool {
        query_by_test_id(&self.h, id).is_some()
    }

    fn crop(&self) -> CropRect {
        self.h.state().state().crop_rect
    }

    fn past(&self) -> usize {
        self.h.state().state().past_len()
    }

    /// Crop-Modus an, Overlay gezeichnet.
    fn crop_modus(&mut self) {
        self.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE).unwrap();
        self.step();
        self.step();
        assert!(self.h.state().view_ui().crop_mode);
    }
}

/// Bild `a.jpg` (und `b.jpg`) offen und bearbeitbar, Verlauf leer.
fn bearbeitbar(name: &str) -> (T, TempDir) {
    let d = TempDir::new(&format!("masken-{name}"));
    jpeg(&d.join("a.jpg"));
    jpeg(&d.join("b.jpg"));
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);
    t.warte("erster Render", |a| a.image_rect().is_some());
    t.ruhe();
    assert_eq!(t.past(), 0);
    (t, d)
}

impl T {
    /// Neue Maske (gewaehlt) und committet.
    fn maske(&mut self, kind: MaskKind) -> MaskId {
        let id = self.app().add_mask(kind).expect("Maske");
        self.ruhe();
        id
    }

    fn gewaehlt(&self) -> Option<MaskInstance> {
        self.h.state().state().selected_mask().cloned()
    }

    fn verlauf(&self) -> LinearMask {
        match self.gewaehlt().expect("keine Auswahl").shape {
            MaskShape::Linear(l) => l,
            MaskShape::Radial(_) => panic!("Radial gewaehlt"),
        }
    }

    fn radial(&self) -> RadialMask {
        match self.gewaehlt().expect("keine Auswahl").shape {
            MaskShape::Radial(r) => r,
            MaskShape::Linear(_) => panic!("Verlauf gewaehlt"),
        }
    }

    fn ctx(&self) -> OverlayCtx {
        let s = self.h.state().state();
        OverlayCtx {
            image: viewport::to_core(self.bild()),
            crop: s.crop_rect,
            angle: s.straighten_angle,
            aspect: f64::from(QUELLE[0]) / f64::from(QUELLE[1]),
            crop_mode: self.h.state().view_ui().crop_mode,
        }
    }

    /// Haelt `key` gedrueckt (Druck, `n` Wiederholungen zu je 30 ms,
    /// Loslassen) und laesst danach die Uhr ueber die Entprellung laufen.
    /// Liefert die Render-Ziele waehrend des Haltens und danach.
    fn halten(&mut self, key: egui::Key, n: usize) -> (Vec<Target>, Vec<Target>) {
        let n0 = self.fake.calls().len();
        for k in 0..=n {
            if k > 0 {
                self.uhr.advance(30);
            }
            self.schritt(|i| {
                i.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: k > 0,
                    modifiers: Modifiers::NONE,
                })
            });
        }
        self.uhr.advance(30);
        self.schritt(|i| {
            i.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
        });
        self.step();
        assert!(
            self.h.state().drag_active(),
            "Drag-Proxy direkt nach dem Halten"
        );
        let n1 = self.fake.calls().len();
        let waehrend = self.fake.calls()[n0..n1].iter().map(|c| c.target).collect();
        self.uhr.advance(400);
        for _ in 0..3 {
            self.step();
        }
        let nach = self.fake.calls()[n1..].iter().map(|c| c.target).collect();
        (waehrend, nach)
    }

    fn fokus_id(&self) -> Option<String> {
        self.h
            .query(by().predicate(|n| n.is_focused()))
            .and_then(|n| n.accesskit_node().author_id().map(str::to_owned))
    }
}

fn nah(a: f64, b: f64, was: &str) {
    assert!((a - b).abs() < 1e-4, "{was}: {a} != {b}");
}

const VERLAUF_IDS: [&str; 3] = [
    ids::LINEAR_MASK_OVERLAY,
    ids::LINEAR_MASK_HANDLE_P1,
    ids::LINEAR_MASK_HANDLE_P2,
];
const RADIAL_IDS: [&str; 4] = [
    ids::RADIAL_MASK_OVERLAY,
    ids::RADIAL_MASK_HANDLE_CENTER,
    ids::RADIAL_MASK_HANDLE_RX,
    ids::RADIAL_MASK_HANDLE_RY,
];

#[test]
fn overlay_nur_fuer_gewaehlte() {
    let (mut t, _d) = bearbeitbar("nur-gewaehlte");
    for id in VERLAUF_IDS.iter().chain(&RADIAL_IDS) {
        assert!(!t.da(id), "{id} ohne Maske");
    }
    let verlauf = t.maske(MaskKind::Linear);
    t.maske(MaskKind::Radial);
    for id in RADIAL_IDS {
        assert!(t.da(id), "{id} fehlt");
    }
    for id in VERLAUF_IDS {
        assert!(!t.da(id), "{id} ohne Auswahl gezeichnet");
    }
    t.app().select_mask(Some(&verlauf));
    t.step();
    t.step();
    for id in VERLAUF_IDS {
        assert!(t.da(id), "{id} fehlt");
    }
    for id in RADIAL_IDS {
        assert!(!t.da(id), "{id} ohne Auswahl gezeichnet");
    }
    // Auch im Crop-Modus.
    t.crop_modus();
    for id in VERLAUF_IDS {
        assert!(t.da(id), "{id} fehlt im Crop-Modus");
    }
    t.app().select_mask(None);
    t.step();
    t.step();
    for id in VERLAUF_IDS.iter().chain(&RADIAL_IDS) {
        assert!(!t.da(id), "{id} ohne Auswahl");
    }
}

#[test]
fn verlauf_punkt_ziehen() {
    let (mut t, _d) = bearbeitbar("verlauf-ziehen");
    t.maske(MaskKind::Linear);
    let p0 = t.past();
    let b = t.bild();
    let vor = t.verlauf();
    // Griff p2 (unten Mitte) nach oben links.
    let p = t.mitte(ids::LINEAR_MASK_HANDLE_P2);
    t.ziehen(p, vec2(-40.0, -30.0), false);
    t.ruhe();
    assert_eq!(t.past(), p0 + 1, "ein Undo-Schritt");
    let l = t.verlauf();
    nah(l.p2.u, 0.5 - 40.0 / f64::from(b.width()), "p2.u");
    nah(l.p2.v, 1.0 - 30.0 / f64::from(b.height()), "p2.v");
    assert_eq!(l.p1, vor.p1, "p1 bleibt");
    t.app().dispatch(cmd::EDIT_UNDO).unwrap();
    t.step();
    assert_eq!(t.verlauf(), vor);
}

#[test]
fn radial_zentrum_und_radien_ziehen() {
    let (mut t, _d) = bearbeitbar("radial-ziehen");
    t.maske(MaskKind::Radial);
    let b = t.bild();
    let (w, h) = (f64::from(b.width()), f64::from(b.height()));
    let p0 = t.past();
    // Zentrum: Greifversatz ohne Sprung, Weg = Zeigerweg.
    let p = t.mitte(ids::RADIAL_MASK_HANDLE_CENTER) + vec2(3.0, -2.0);
    t.ziehen(p, vec2(40.0, 30.0), false);
    t.ruhe();
    let r = t.radial();
    nah(r.center.u, 0.5 + 40.0 / w, "center.u");
    nah(r.center.v, 0.5 + 30.0 / h, "center.v");
    assert_eq!(t.past(), p0 + 1);
    // rx: Griff 20 px nach rechts.
    let p = t.mitte(ids::RADIAL_MASK_HANDLE_RX);
    t.ziehen(p, vec2(20.0, 0.0), false);
    t.ruhe();
    let r = t.radial();
    nah(r.rx, 0.25 + 20.0 / w, "rx");
    nah(r.ry, 0.25, "ry bleibt");
    // ry: Griff 15 px nach unten.
    let p = t.mitte(ids::RADIAL_MASK_HANDLE_RY);
    t.ziehen(p, vec2(0.0, 15.0), false);
    t.ruhe();
    let r = t.radial();
    nah(r.ry, 0.25 + 15.0 / h, "ry");
    nah(r.rx, 0.25 + 20.0 / w, "rx bleibt");
    assert_eq!(t.past(), p0 + 3);
    assert_eq!(t.h.state().view_ui().view.pan, [0.0, 0.0], "Griff schwenkt");
}

/// Neben den Griffen schwenkt Ziehen weiter das Bild (die Overlay-Gruppe
/// ueber dem Bild nimmt keinen Zug an).
#[test]
fn ziehen_neben_griff_schwenkt() {
    let (mut t, _d) = bearbeitbar("schwenk");
    t.maske(MaskKind::Radial);
    let b = t.bild();
    let p = Pos2::new(b.min.x + 20.0, b.center().y);
    let vor = t.radial();
    t.ziehen(p, vec2(0.0, 40.0), false);
    t.ruhe();
    // Etwas weniger als 40 px: egui zaehlt den Weg bis zur Zug-Schwelle nicht.
    let pan = t.h.state().view_ui().view.pan;
    assert!(pan[1] > 20.0 && pan[0] == 0.0, "{pan:?}");
    assert_eq!(t.radial(), vor);
}

#[test]
fn radial_tasten_rueckfall() {
    let (mut t, _d) = bearbeitbar("radial-tasten");
    t.maske(MaskKind::Radial);
    let p0 = t.past();
    t.fokus(ids::RADIAL_MASK_HANDLE_RX);
    // rx: hoch waechst (dx = 0 -> -dy).
    t.taste(egui::Key::ArrowUp, Modifiers::NONE);
    nah(t.radial().rx, 0.26, "rx ArrowUp");
    t.taste(egui::Key::ArrowRight, Modifiers::SHIFT);
    nah(t.radial().rx, 0.31, "rx Shift+ArrowRight");
    t.taste(egui::Key::ArrowDown, Modifiers::NONE);
    nah(t.radial().rx, 0.30, "rx ArrowDown");
    nah(t.radial().ry, 0.25, "ry bleibt");
    t.fokus(ids::RADIAL_MASK_HANDLE_RY);
    // ry: runter waechst, rechts (dy = 0 -> dx) waechst.
    t.taste(egui::Key::ArrowDown, Modifiers::NONE);
    nah(t.radial().ry, 0.26, "ry ArrowDown");
    t.taste(egui::Key::ArrowLeft, Modifiers::NONE);
    nah(t.radial().ry, 0.25, "ry ArrowLeft");
    // Zentrum: Pfeile verschieben.
    t.fokus(ids::RADIAL_MASK_HANDLE_CENTER);
    t.taste(egui::Key::ArrowRight, Modifiers::NONE);
    t.taste(egui::Key::ArrowDown, Modifiers::SHIFT);
    let c = t.radial().center;
    nah(c.u, 0.51, "center.u");
    nah(c.v, 0.55, "center.v");
    t.ruhe();
    assert_eq!(t.past(), p0 + 1, "ein Undo-Schritt innerhalb 250 ms");
}

#[test]
fn maskengriff_vor_cropgriff() {
    let (mut t, _d) = bearbeitbar("vor-crop");
    // Standard-Verlauf: p1 = (0.5, 0) liegt genau auf `crop-handle-n`.
    t.maske(MaskKind::Linear);
    t.crop_modus();
    let n = t.mitte(&ids::crop_handle(CropHandle::N));
    let p1 = t.mitte(ids::LINEAR_MASK_HANDLE_P1);
    assert!((n - p1).length() < 0.5, "{n:?} {p1:?}");
    let b = t.bild();
    t.ziehen(p1, vec2(0.0, 30.0), false);
    t.ruhe();
    assert_eq!(t.crop(), CropRect::default(), "Crop bleibt");
    nah(t.verlauf().p1.v, 30.0 / f64::from(b.height()), "p1.v");
}

#[test]
fn griffe_mit_drehung_auf_ellipse() {
    let (mut t, _d) = bearbeitbar("drehung");
    t.app().set_straighten_angle(0.1);
    t.ruhe();
    let radial = t.maske(MaskKind::Radial);
    t.app().apply_overlay_edit(OverlayEdit::RadialRadii {
        id: radial,
        rx: 0.3,
        ry: 0.2,
    });
    t.ruhe();
    let m = t.gewaehlt().unwrap();
    let soll = mask_handles(&t.ctx(), &m);
    assert_eq!(soll.len(), 3);
    for (h, p) in soll {
        let id = match h {
            HandleId::RadialCenter => ids::RADIAL_MASK_HANDLE_CENTER,
            HandleId::RadialRx => ids::RADIAL_MASK_HANDLE_RX,
            HandleId::RadialRy => ids::RADIAL_MASK_HANDLE_RY,
            _ => unreachable!(),
        };
        let ist = t.mitte(id);
        let d = (ist - Pos2::new(p.0 as f32, p.1 as f32)).length();
        assert!(d < 0.5, "{id}: {ist:?} != {p:?}");
    }
    // Bei Drehung liegt rx nicht mehr waagrecht neben dem Zentrum.
    let c = t.mitte(ids::RADIAL_MASK_HANDLE_CENTER);
    let rx = t.mitte(ids::RADIAL_MASK_HANDLE_RX);
    assert!((rx.y - c.y).abs() > 1.0, "{c:?} {rx:?}");
}

#[test]
fn kein_abwaehlen_per_klick() {
    let (mut t, _d) = bearbeitbar("kein-abwaehlen");
    let verlauf = t.maske(MaskKind::Linear);
    let radial = t.maske(MaskKind::Radial);
    let b = t.bild();
    // Klick weit weg von allen Griffen.
    t.klick(b.min + vec2(15.0, 15.0));
    t.ruhe();
    assert_eq!(t.gewaehlt().map(|m| m.id), Some(radial.clone()));
    // Klick auf die Linie des (nicht gewaehlten) Verlaufs waehlt nicht.
    t.klick(b.center_top() + vec2(0.0, 20.0));
    t.ruhe();
    assert_eq!(t.gewaehlt().map(|m| m.id), Some(radial));
    assert!(t.h.state().state().masks.iter().any(|m| m.id == verlauf));
}

#[test]
fn entf_wirkt_nicht() {
    let (mut t, _d) = bearbeitbar("entf");
    t.maske(MaskKind::Radial);
    let vor = t.h.state().state().masks.clone();
    let gew = t.gewaehlt().map(|m| m.id);
    for fokus in [ids::EDITOR_CANVAS, ids::RADIAL_MASK_HANDLE_CENTER] {
        t.fokus(fokus);
        t.taste(egui::Key::Delete, Modifiers::NONE);
        t.taste(egui::Key::Backspace, Modifiers::NONE);
        t.taste(egui::Key::Escape, Modifiers::NONE);
        t.ruhe();
        assert_eq!(t.h.state().state().masks, vor, "Fokus {fokus}");
        assert_eq!(t.gewaehlt().map(|m| m.id), gew, "Fokus {fokus}");
        assert!(t.da(ids::RADIAL_MASK_OVERLAY));
    }
}

#[test]
fn maskengriff_zug_nutzt_drag_proxy() {
    let (mut t, _d) = bearbeitbar("drag-proxy");
    t.maske(MaskKind::Radial);
    let n0 = t.fake.calls().len();
    let p = t.mitte(ids::RADIAL_MASK_HANDLE_CENTER);
    t.zeiger(p);
    t.knopf(p, true);
    for k in 1..=5 {
        t.uhr.advance(30);
        t.zeiger(p + vec2(6.0 * k as f32, -5.0 * k as f32));
    }
    // Ein Frame mit gehaltenem Zeiger: der Render des letzten Schritts
    // laeuft im naechsten `logic()` (noch im Zug, also Drag-Proxy).
    t.step();
    assert!(t.h.state().interacting(), "interaction-Flag beim Ziehen");
    assert!(t.h.state().drag_active(), "Drag-Proxy beim Ziehen");
    let waehrend: Vec<Target> = t.fake.calls()[n0..].iter().map(|c| c.target).collect();
    assert!(
        waehrend.contains(&Target::Drag) && !waehrend.contains(&Target::Full),
        "waehrend: {waehrend:?}"
    );
    let n1 = t.fake.calls().len();
    t.knopf(p + vec2(30.0, -25.0), false);
    t.step();
    t.step();
    assert!(!t.h.state().interacting(), "Flag nach dem Loslassen");
    assert!(!t.h.state().drag_active());
    let nach: Vec<Target> = t.fake.calls()[n1..].iter().map(|c| c.target).collect();
    assert_eq!(nach, vec![Target::Full], "nach dem Loslassen");
}

#[test]
fn pfeile_bei_maskengriff_fokus_blaettern_nicht() {
    let (mut t, _d) = bearbeitbar("pfeile");
    t.warte("Ordner gelesen", |a| a.position_text().contains(" von 2"));
    t.maske(MaskKind::Linear);
    t.fokus(ids::LINEAR_MASK_HANDLE_P1);
    let log0 = t.h.state().dispatch_log().len();
    t.taste(egui::Key::ArrowRight, Modifiers::NONE);
    t.taste(egui::Key::ArrowLeft, Modifiers::NONE);
    t.taste(egui::Key::ArrowLeft, Modifiers::NONE);
    let log = t.h.state().dispatch_log()[log0..].to_vec();
    assert!(
        !log.contains(&cmd::NAV_NEXT) && !log.contains(&cmd::NAV_PREV),
        "geblaettert: {log:?}"
    );
    assert!(t.h.state().position_text().starts_with("a.jpg"));
    nah(t.verlauf().p1.u, 0.49, "Pfeile schubsen den Griff");
}

#[test]
fn tab_reihenfolge_griffe() {
    let (mut t, _d) = bearbeitbar("tab");
    t.maske(MaskKind::Radial);
    t.crop_modus();
    t.fokus(ids::EDITOR_CANVAS);
    let mut folge: Vec<String> = Vec::new();
    for _ in 0..16 {
        t.taste(egui::Key::Tab, Modifiers::NONE);
        folge.push(t.fokus_id().unwrap_or_default());
    }
    let mut soll: Vec<String> = vec![ids::CROP_MOVE.to_owned()];
    soll.extend(CropHandle::ALL.into_iter().map(ids::crop_handle));
    soll.extend(
        [
            ids::RADIAL_MASK_HANDLE_CENTER,
            ids::RADIAL_MASK_HANDLE_RX,
            ids::RADIAL_MASK_HANDLE_RY,
            ids::SECTION_LIGHT_TOGGLE,
        ]
        .map(str::to_owned),
    );
    assert_eq!(folge[..soll.len()], soll[..], "{folge:?}");
}

#[test]
fn masken_griff_labels_und_werte() {
    let (mut t, _d) = bearbeitbar("labels");
    let verlauf = t.maske(MaskKind::Linear);
    t.app().apply_overlay_edit(OverlayEdit::LinearPoint {
        id: verlauf.clone(),
        which: LinearPoint::P1,
        uv: PointUv { u: 0.5, v: 0.25 },
    });
    t.ruhe();
    let pruefe = |t: &T, id: &str, label: &str, wert: &str| {
        let n = by_test_id(&t.h, id);
        let a = n.accesskit_node();
        assert_eq!(a.role(), Role::Group, "{id}");
        assert_eq!(a.label().as_deref(), Some(label), "{id}");
        assert_eq!(a.role_description(), Some("Ziehpunkt"), "{id}");
        assert_eq!(n.value().as_deref(), Some(wert), "{id}");
    };
    pruefe(
        &t,
        ids::LINEAR_MASK_HANDLE_P1,
        "Verlaufsfilter Startpunkt verschieben (Pfeiltasten, Shift für größere Schritte)",
        "x 50 %, y 25 %",
    );
    pruefe(
        &t,
        ids::LINEAR_MASK_HANDLE_P2,
        "Verlaufsfilter Endpunkt verschieben (Pfeiltasten, Shift für größere Schritte)",
        "x 50 %, y 100 %",
    );
    t.maske(MaskKind::Radial);
    pruefe(
        &t,
        ids::RADIAL_MASK_HANDLE_CENTER,
        "Radialmaske Zentrum verschieben (Pfeiltasten, Shift für größere Schritte)",
        "x 50 %, y 50 %",
    );
    pruefe(
        &t,
        ids::RADIAL_MASK_HANDLE_RX,
        "Radialmaske horizontaler Radius (Pfeiltasten, Shift für größere Schritte)",
        "Radius 25 %",
    );
    pruefe(
        &t,
        ids::RADIAL_MASK_HANDLE_RY,
        "Radialmaske vertikaler Radius (Pfeiltasten, Shift für größere Schritte)",
        "Radius 25 %",
    );
    for id in [ids::LINEAR_MASK_OVERLAY, ids::RADIAL_MASK_OVERLAY] {
        if let Some(n) = query_by_test_id(&t.h, id) {
            let a = n.accesskit_node();
            assert_eq!(a.role(), Role::Group, "{id}");
            assert!(a.label().is_some_and(|l| !l.is_empty()), "{id}");
        }
    }
    assert!(t.da(ids::RADIAL_MASK_OVERLAY));
}

#[test]
fn gehaltener_pfeil_am_maskengriff_nutzt_drag_proxy() {
    let (mut t, _d) = bearbeitbar("pfeil-drag-proxy");
    t.maske(MaskKind::Radial);
    t.fokus(ids::RADIAL_MASK_HANDLE_CENTER);
    let vor = t.radial().center;
    let (waehrend, nach) = t.halten(egui::Key::ArrowRight, 8);
    assert!(t.radial().center.u > vor.u, "Pfeile schubsen das Zentrum");
    assert!(
        !waehrend.is_empty() && waehrend.iter().all(|z| *z == Target::Drag),
        "waehrend: {waehrend:?}"
    );
    assert_eq!(nach, vec![Target::Full], "ein scharfer Render danach");
    assert!(!t.h.state().drag_active(), "Drag-Proxy aus");
}

#[test]
fn crop_verlassen_behaelt_maskengriff_fokus() {
    let (mut t, _d) = bearbeitbar("crop-maskenfokus");
    t.maske(MaskKind::Radial);
    for taste in [egui::Key::R, egui::Key::Escape] {
        t.crop_modus();
        t.fokus(ids::RADIAL_MASK_HANDLE_CENTER);
        t.taste(taste, Modifiers::NONE);
        t.step();
        t.step();
        assert!(
            !t.h.state().view_ui().crop_mode,
            "{taste:?} beendet den Modus"
        );
        assert_eq!(
            t.fokus_id().as_deref(),
            Some(ids::RADIAL_MASK_HANDLE_CENTER),
            "{taste:?}: Fokus bleibt auf dem Maskengriff"
        );
    }
}

/// Review Task 9: eine abgelaufene Entrauschen-Geste laesst kein
/// Entrauschen-Ziehbild zurueck: Griff-Tasten und Griff-Zug rendern danach
/// auf das N4-Ziehbild (Ruling 15).
#[test]
fn maskengriff_nach_entrauschen_geste_nutzt_drag_proxy() {
    let (mut t, _d) = bearbeitbar("nach-nr");
    t.maske(MaskKind::Radial);
    let entrauschen = |t: &mut T| {
        t.app().set("noiseReductionColor", 0.4, Gesture::Key);
        t.step();
        t.uhr.advance(250);
        for _ in 0..3 {
            t.step();
        }
        assert!(!t.h.state().drag_active(), "Entrauschen-Geste vorbei");
        t.ruhe();
    };
    entrauschen(&mut t);
    t.fokus(ids::RADIAL_MASK_HANDLE_CENTER);
    let (waehrend, nach) = t.halten(egui::Key::ArrowRight, 4);
    assert!(
        !waehrend.is_empty() && waehrend.iter().all(|z| *z == Target::Drag),
        "Tasten: {waehrend:?}"
    );
    assert_eq!(nach, vec![Target::Full]);
    t.ruhe();
    entrauschen(&mut t);
    let n0 = t.fake.calls().len();
    let p = t.mitte(ids::RADIAL_MASK_HANDLE_CENTER);
    t.zeiger(p);
    t.knopf(p, true);
    for k in 1..=4 {
        t.uhr.advance(30);
        t.zeiger(p + vec2(5.0 * k as f32, 4.0 * k as f32));
    }
    t.step();
    assert!(t.h.state().drag_active(), "Griff-Zug laeuft");
    let waehrend: Vec<Target> = t.fake.calls()[n0..].iter().map(|c| c.target).collect();
    assert!(
        !waehrend.is_empty() && waehrend.iter().all(|z| *z == Target::Drag),
        "Zug: {waehrend:?}"
    );
    t.knopf(p + vec2(20.0, 16.0), false);
    t.ruhe();
    assert!(!t.h.state().drag_active());
}
