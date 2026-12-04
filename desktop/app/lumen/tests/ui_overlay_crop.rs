//! Crop-Overlay (Plan N4 Task 15, Spec „Crop“ → „Overlay“) ueber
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
use egui_kittest::kittest::NodeT;
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::{FakeHandle, FakeRenderer, ReadbackRequest, Target};
use lumen::session::Stage;
use lumen::ui::{ids, viewport};
use lumen_core::editor::keys::cmd;
use lumen_core::editor::overlay::{HandleId, OverlayCtx, position_text, position_value};
use lumen_core::transform::{AspectRatio, CropHandle, CropRect};
use lumen_gpu::ReadbackData;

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

    /// Setzt den Zuschnitt und committet ihn.
    fn zuschnitt(&mut self, c: CropRect) {
        self.app().set_crop_rect(c);
        self.ruhe();
    }
}

/// Bild `a.jpg` (und `b.jpg`) offen und bearbeitbar, Verlauf leer.
fn bearbeitbar(name: &str) -> (T, TempDir) {
    let d = TempDir::new(&format!("crop-{name}"));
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

fn rechteck(x0: f64, y0: f64, x1: f64, y1: f64) -> CropRect {
    CropRect { x0, y0, x1, y1 }
}

fn griff(h: CropHandle) -> String {
    ids::crop_handle(h)
}

fn nah(a: f64, b: f64, was: &str) {
    assert!((a - b).abs() < 1e-4, "{was}: {a} != {b}");
}

fn nah_crop(c: CropRect, soll: CropRect) {
    nah(c.x0, soll.x0, "x0");
    nah(c.y0, soll.y0, "y0");
    nah(c.x1, soll.x1, "x1");
    nah(c.y1, soll.y1, "y1");
}

#[test]
fn crop_overlay_nur_im_modus() {
    let (mut t, _d) = bearbeitbar("nur-im-modus");
    assert!(!t.da(ids::CROP_OVERLAY));
    assert!(!t.da(ids::CROP_MOVE));
    t.crop_modus();
    assert!(t.da(ids::CROP_OVERLAY));
    assert!(t.da(ids::CROP_MOVE));
    for h in CropHandle::ALL {
        assert!(t.da(&griff(h)), "{h:?} fehlt");
    }
    // Ecken sitzen auf den Ecken des Bildrechtecks (ganzer Zuschnitt).
    let b = t.bild();
    let nw = t.mitte(&griff(CropHandle::Nw));
    let se = t.mitte(&griff(CropHandle::Se));
    assert!((nw - b.min).length() < 0.5, "{nw:?} {b:?}");
    assert!((se - b.max).length() < 0.5, "{se:?} {b:?}");
    t.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE).unwrap();
    t.step();
    t.step();
    assert!(!t.da(ids::CROP_OVERLAY));
    assert!(!t.da(&griff(CropHandle::Nw)));
}

#[test]
fn griff_ziehen_ein_undo_schritt() {
    let (mut t, _d) = bearbeitbar("ein-schritt");
    t.crop_modus();
    let b = t.bild();
    let p = t.mitte(&griff(CropHandle::Se));
    t.ziehen(p, vec2(-40.0, -30.0), false);
    t.ruhe();
    assert_eq!(t.past(), 1, "ein Undo-Schritt");
    let soll = rechteck(
        0.0,
        0.0,
        1.0 - 40.0 / f64::from(b.width()),
        1.0 - 30.0 / f64::from(b.height()),
    );
    nah_crop(t.crop(), soll);
    t.app().dispatch(cmd::EDIT_UNDO).unwrap();
    t.step();
    assert_eq!(t.crop(), CropRect::default());
}

#[test]
fn griff_ziehen_mit_pause_zwei() {
    let (mut t, _d) = bearbeitbar("pause");
    t.crop_modus();
    let p = t.mitte(&griff(CropHandle::Se));
    t.ziehen(p, vec2(-40.0, -30.0), true);
    t.ruhe();
    assert_eq!(t.past(), 2, "Pause teilt den Zug");
}

#[test]
fn eins_zu_eins_haelt_verhaeltnis() {
    let (mut t, _d) = bearbeitbar("eins-zu-eins");
    t.app().set_aspect(AspectRatio::Square);
    t.zuschnitt(rechteck(0.1, 0.1, 0.9, 0.9));
    t.crop_modus();
    let p = t.mitte(&griff(CropHandle::E));
    t.ziehen(p, vec2(-60.0, 0.0), false);
    t.ruhe();
    let c = t.crop();
    let breite = (c.x1 - c.x0) * f64::from(QUELLE[0]);
    let hoehe = (c.y1 - c.y0) * f64::from(QUELLE[1]);
    assert!(c.x1 < 0.9, "Griff bewegt nichts: {c:?}");
    assert!(
        (breite - hoehe).abs() < 1e-6,
        "1:1 gebrochen: {breite} x {hoehe} ({c:?})"
    );
}

#[test]
fn flaeche_verschieben() {
    let (mut t, _d) = bearbeitbar("flaeche");
    t.zuschnitt(rechteck(0.2, 0.2, 0.6, 0.6));
    t.crop_modus();
    let b = t.bild();
    // Mitte der Flaeche liegt zwischen den Griffen.
    let p = t.mitte(ids::CROP_MOVE);
    let p0 = t.past();
    t.ziehen(p, vec2(40.0, 30.0), false);
    t.ruhe();
    let du = 40.0 / f64::from(b.width());
    let dv = 30.0 / f64::from(b.height());
    nah_crop(t.crop(), rechteck(0.2 + du, 0.2 + dv, 0.6 + du, 0.6 + dv));
    assert_eq!(t.past(), p0 + 1);
    // Kein Schwenk im Crop-Modus.
    assert_eq!(t.h.state().view_ui().view.pan, [0.0, 0.0]);
}

#[test]
fn griff_tasten_schubsen() {
    let (mut t, _d) = bearbeitbar("tasten");
    t.zuschnitt(rechteck(0.2, 0.2, 0.6, 0.6));
    t.crop_modus();
    let p0 = t.past();
    t.fokus(&griff(CropHandle::E));
    t.taste(egui::Key::ArrowRight, Modifiers::NONE);
    nah(t.crop().x1, 0.61, "ArrowRight");
    t.taste(egui::Key::ArrowRight, Modifiers::SHIFT);
    nah(t.crop().x1, 0.66, "Shift+ArrowRight");
    nah(t.crop().x0, 0.2, "x0 bleibt");
    t.ruhe();
    assert_eq!(t.past(), p0 + 1, "ein Undo-Schritt innerhalb 250 ms");
}

#[test]
fn pfeile_bei_griff_fokus_blaettern_nicht() {
    let (mut t, _d) = bearbeitbar("pfeile");
    t.warte("Ordner gelesen", |a| a.position_text().contains(" von 2"));
    t.zuschnitt(rechteck(0.2, 0.2, 0.6, 0.6));
    t.crop_modus();
    t.fokus(&griff(CropHandle::Nw));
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
    nah(t.crop().x0, 0.19, "Pfeile schubsen den Griff");
    assert!(t.h.state().view_ui().crop_mode);
}

#[test]
fn r_bei_fokus_auf_griff_beendet_crop() {
    let (mut t, _d) = bearbeitbar("r-fokus");
    t.crop_modus();
    t.fokus(&griff(CropHandle::Ne));
    t.taste(egui::Key::R, Modifiers::NONE);
    t.step();
    assert!(!t.h.state().view_ui().crop_mode, "R beendet den Modus");
    assert!(!t.da(ids::CROP_OVERLAY));
    assert_eq!(
        t.h.ctx.memory(|m| m.focused()),
        Some(viewport::id()),
        "Fokus faellt auf den Viewport"
    );
}

fn pixel() -> ReadbackData {
    ReadbackData {
        width: 1,
        height: 1,
        rgba: vec![200, 150, 100, 255],
    }
}

#[test]
fn pipette_klick_auf_griff_setzt_wb() {
    let (mut t, _d) = bearbeitbar("pipette-klick");
    t.zuschnitt(rechteck(0.2, 0.2, 0.6, 0.6));
    t.crop_modus();
    t.fake.script_readback(Ok(pixel()));
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    t.step();
    let vor = t.crop();
    let p = t.mitte(&griff(CropHandle::N));
    t.klick(p);
    t.ruhe();
    let anfragen = t.fake.readback_requests();
    assert_eq!(anfragen.len(), 1, "{anfragen:?}");
    assert!(matches!(
        anfragen[0],
        (Target::Full, ReadbackRequest::Texel(_))
    ));
    assert_eq!(t.crop(), vor, "Klick ohne Weg aendert den Zuschnitt nicht");
    assert!(t.h.state().state().adjustments.temperature < 0.0);
}

#[test]
fn pipette_zug_setzt_kein_wb() {
    let (mut t, _d) = bearbeitbar("pipette-zug");
    t.crop_modus();
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    t.step();
    let p = t.mitte(&griff(CropHandle::Se));
    t.ziehen(p, vec2(-40.0, -30.0), false);
    t.ruhe();
    assert!(
        t.fake.readback_requests().is_empty(),
        "Zug loest Pipette aus"
    );
    assert!(t.crop().x1 < 1.0, "Griff bleibt bei Pipette bedienbar");
    assert!(t.h.state().view_ui().wb_picker, "Pipette bleibt aktiv");
}

#[test]
fn crop_zug_nutzt_drag_proxy() {
    let (mut t, _d) = bearbeitbar("drag-proxy");
    t.crop_modus();
    t.ruhe();
    let n0 = t.fake.calls().len();
    let p = t.mitte(&griff(CropHandle::Sw));
    t.zeiger(p);
    t.knopf(p, true);
    for k in 1..=5 {
        t.uhr.advance(30);
        t.zeiger(p + vec2(6.0 * k as f32, -5.0 * k as f32));
    }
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
fn griff_labels_und_werte() {
    let (mut t, _d) = bearbeitbar("labels");
    let c = rechteck(0.1, 0.15, 0.6, 0.7);
    t.zuschnitt(c);
    t.crop_modus();
    let ctx = OverlayCtx {
        image: viewport::to_core(t.bild()),
        crop: c,
        angle: 0.0,
        aspect: f64::from(QUELLE[0]) / f64::from(QUELLE[1]),
        crop_mode: true,
    };
    let labels = [
        (
            CropHandle::Nw,
            "Zuschnitt-Ecke oben links verschieben (Pfeiltasten)",
        ),
        (
            CropHandle::N,
            "Zuschnitt-Kante oben verschieben (Pfeiltasten)",
        ),
        (
            CropHandle::Ne,
            "Zuschnitt-Ecke oben rechts verschieben (Pfeiltasten)",
        ),
        (
            CropHandle::E,
            "Zuschnitt-Kante rechts verschieben (Pfeiltasten)",
        ),
        (
            CropHandle::Se,
            "Zuschnitt-Ecke unten rechts verschieben (Pfeiltasten)",
        ),
        (
            CropHandle::S,
            "Zuschnitt-Kante unten verschieben (Pfeiltasten)",
        ),
        (
            CropHandle::Sw,
            "Zuschnitt-Ecke unten links verschieben (Pfeiltasten)",
        ),
        (
            CropHandle::W,
            "Zuschnitt-Kante links verschieben (Pfeiltasten)",
        ),
    ];
    for (h, label) in labels {
        let id = griff(h);
        let n = by_test_id(&t.h, &id);
        let a = n.accesskit_node();
        assert_eq!(a.role(), Role::Group, "{id}");
        assert_eq!(a.label().as_deref(), Some(label), "{id}");
        assert_eq!(a.role_description(), Some("Ziehpunkt"), "{id}");
        let soll = position_text(&position_value(&ctx, HandleId::Crop(h), None).unwrap());
        assert_eq!(n.value().as_deref(), Some(soll.as_str()), "{id}");
    }
    assert_eq!(
        by_test_id(&t.h, &griff(CropHandle::Nw)).value().as_deref(),
        Some("x 10 %, y 15 %")
    );
    let m = by_test_id(&t.h, ids::CROP_MOVE);
    let a = m.accesskit_node();
    assert_eq!(a.role(), Role::Group);
    assert_eq!(
        a.label().as_deref(),
        Some("Zuschnitt verschieben (Pfeiltasten, Shift für größere Schritte)")
    );
    assert_eq!(a.role_description(), Some("Zuschnittfläche"));
    assert_eq!(m.value().as_deref(), Some("x 35 %, y 43 %"));
    assert!(
        by_test_id(&t.h, ids::CROP_OVERLAY)
            .accesskit_node()
            .label()
            .is_some_and(|l| !l.is_empty())
    );
}
