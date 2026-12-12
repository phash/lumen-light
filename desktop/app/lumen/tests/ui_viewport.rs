//! Viewport, Vergleich, Pipette, Auto-Ton/WB (Task 16a) ueber
//! `LumenApp<FakeRenderer>` in kittest. Jede Eingabe laeuft ueber
//! `common::step_with_hook` (Ruling 16).

mod common;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::{TempDir, by_test_id, step_with_hook};
use egui::{Event, Modifiers, MouseWheelUnit, Pos2, RawInput, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::events::AppEvent;
use lumen::render::{
    FakeHandle, FakeRenderer, ReadbackRequest, RenderCall, RenderError, Renderer, Target,
};
use lumen::session::{BannerKind, Stage};
use lumen::strings;
use lumen::ui::ids;
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::editor::keys::cmd;
use lumen_core::editor::{AdjustmentsInput, LensPartial};
use lumen_core::mask::{LocalAdjKey, MaskKind};
use lumen_core::transform::{AspectRatio, CropRect, crop_output_size};
use lumen_gpu::ReadbackData;
use lumen_raw::{
    Claim, DecodeMode, Decoder, DecoderRegistry, ImageSink, PixelFormat, RawError, RawMeta,
    RawSource, TaskCx,
};

type App = LumenApp<FakeRenderer>;

// ----- Angehaltener Test-Decoder (Vorschau sofort, Decode wartet) -----

const KENNUNG: &[u8] = b"LUMENVIEW";

fn tore() -> &'static (Mutex<HashMap<u8, bool>>, Condvar) {
    static T: OnceLock<(Mutex<HashMap<u8, bool>>, Condvar)> = OnceLock::new();
    T.get_or_init(Default::default)
}

fn tor_oeffnen(id: u8) {
    let (m, c) = tore();
    m.lock().unwrap().insert(id, true);
    c.notify_all();
}

fn vorschau_jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_fn(32, 24, |x, y| image::Rgb([x as u8 * 8, y as u8 * 8, 90]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

struct HalteDecoder;

impl Decoder for HalteDecoder {
    fn id(&self) -> &str {
        "lumen-view-test"
    }

    fn probe(&self, head: &[u8], _ext: &str) -> Claim {
        if head.len() > 4 + KENNUNG.len() && &head[4..4 + KENNUNG.len()] == KENNUNG {
            Claim::Primary
        } else {
            Claim::No
        }
    }

    fn embedded_preview(&self, _src: &RawSource, _min: u32) -> Result<Option<Vec<u8>>, RawError> {
        Ok(Some(vorschau_jpeg()))
    }

    fn decode(
        &self,
        src: &RawSource,
        _mode: DecodeMode,
        cx: &TaskCx,
        out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        let tor = src.head()[4 + KENNUNG.len()];
        let (m, c) = tore();
        let mut g = m.lock().unwrap();
        while !g.get(&tor).copied().unwrap_or(false) && !cx.is_cancelled() {
            g = c.wait_timeout(g, Duration::from_millis(20)).unwrap().0;
        }
        drop(g);
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        let buf = out.alloc(64, 48, PixelFormat::Rgb16)?;
        buf.fill(20_000);
        Ok(RawMeta::default())
    }
}

fn halte_raw(path: &Path, tor: u8) {
    let mut b = b"II*\0".to_vec();
    b.extend_from_slice(KENNUNG);
    b.push(tor);
    b.resize(256, 0);
    std::fs::write(path, b).unwrap();
}

fn registry() -> Arc<DecoderRegistry> {
    let mut r = DecoderRegistry::with_builtin();
    r.register(Arc::new(HalteDecoder), 10);
    Arc::new(r)
}

fn jpeg(path: &Path, w: u32, h: u32) {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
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

fn app_mit(f: impl FnOnce(&mut AppDeps<FakeRenderer>)) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let mut fake = None;
    let u = uhr.clone();
    let h = Harness::builder()
        .with_size(vec2(900.0, 700.0))
        .build_eframe(|cc| {
            let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
            fake = Some(handle);
            let mut deps = AppDeps::test(r, u);
            deps.registry = registry();
            f(&mut deps);
            LumenApp::new(cc, deps)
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

    /// Frames mit fortschreitender Uhr: eine Aktion laeuft durch, danach
    /// committet der Verlauf ihren Schub (250 ms nach der Aenderung).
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

    fn klick_id(&mut self, id: &str) {
        let p = by_test_id(&self.h, id).rect().center();
        self.klick(p);
    }

    fn deaktiviert(&self, id: &str) -> bool {
        by_test_id(&self.h, id).accesskit_node().is_disabled()
    }

    /// Ziehen in `n` Zwischenschritten.
    fn ziehen(&mut self, von: Pos2, nach: Pos2, n: u32) {
        self.zeiger(von);
        self.knopf(von, true);
        for k in 1..=n {
            let t = k as f32 / n as f32;
            self.zeiger(von + (nach - von) * t);
        }
        self.knopf(nach, false);
    }

    fn rad(&mut self, p: Pos2, dy: f32, mods: Modifiers) {
        self.schritt(|i| {
            i.events.push(Event::ModifiersChanged(mods));
            i.events.push(Event::PointerMoved(p));
            i.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, dy),
                phase: TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: mods,
            });
        });
        self.schritt(|i| i.events.push(Event::ModifiersChanged(Modifiers::NONE)));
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

    fn interaktionen(&mut self) -> usize {
        self.app()
            .events()
            .iter()
            .filter(|e| matches!(e, AppEvent::Interaction(_)))
            .count()
    }
}

/// Bild `a.jpg` (und `b.jpg`) offen und bearbeitbar, ein Render durch.
fn bearbeitbar(name: &str) -> (T, TempDir) {
    let d = TempDir::new(name);
    jpeg(&d.join("a.jpg"), 400, 300);
    jpeg(&d.join("b.jpg"), 400, 300);
    let mut t = app_mit(|_| {});
    t.app().open(d.join("a.jpg"));
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);
    t.warte("erster Render", |a| a.image_rect().is_some());
    t.ruhe();
    t.app().events();
    (t, d)
}

fn readback(w: u32, h: u32, px: [u8; 4]) -> ReadbackData {
    ReadbackData {
        width: w,
        height: h,
        rgba: px.repeat((w * h) as usize),
    }
}

// ----- Zoom und Schwenken -----

#[test]
fn ein_mausrad_ereignis_ein_zoomschritt() {
    let (mut t, _d) = bearbeitbar("vp-rad");
    let c = t.bild().center();
    // egui: delta.y > 0 = Rad nach oben (Web: deltaY < 0) = hinein.
    t.rad(c, 120.0, Modifiers::NONE);
    assert_eq!(t.h.state().view_ui().view.zoom, 1.1);
    t.rad(c, -120.0, Modifiers::NONE);
    assert!((t.h.state().view_ui().view.zoom - 1.0).abs() < 1e-12);
}

#[test]
fn strg_rad_zoomt_gleich() {
    let (mut t, _d) = bearbeitbar("vp-strg-rad");
    let c = t.bild().center();
    t.rad(c, 120.0, Modifiers::CTRL);
    assert_eq!(t.h.state().view_ui().view.zoom, 1.1);
}

#[test]
fn ziehen_schwenkt_nicht_auf_balken() {
    let (mut t, _d) = bearbeitbar("vp-balken-ziehen");
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.step();
    t.step();
    let balken = by_test_id(&t.h, ids::COMPARE_BAR).rect().center();
    t.ziehen(balken, balken + vec2(60.0, 0.0), 4);
    let v = t.h.state().view_ui();
    assert_eq!(v.view.pan, [0.0, 0.0], "Balken schwenkt");
    assert!(v.split_x > 0.5, "Split bewegt sich nicht: {}", v.split_x);
    // Daneben schwenkt Ziehen das Bild.
    let b = t.bild();
    let p = pos2(b.min.x + 20.0, b.center().y);
    t.ziehen(p, p + vec2(0.0, 40.0), 4);
    assert!((t.h.state().view_ui().view.pan[1] - 40.0).abs() < 1e-3);
}

#[test]
fn mehrere_aenderungen_ein_render() {
    let (mut t, _d) = bearbeitbar("vp-ein-render");
    let n0 = t.fake.calls().len();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.app().set_adjustment(AdjustmentKey::Contrast, 0.2);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.step();
    let neu = t.fake.calls()[n0..].to_vec();
    assert_eq!(neu.len(), 1, "{neu:?}");
    assert_eq!(neu[0].target, Target::Full);
}

#[test]
fn zoom_und_schwenk_rendern_nicht() {
    let (mut t, _d) = bearbeitbar("vp-kein-render");
    let n0 = t.fake.calls().len();
    let r0 = t.bild();
    let c = r0.center();
    for _ in 0..5 {
        t.rad(c, 1.0, Modifiers::NONE);
    }
    t.ziehen(c, c + vec2(100.0, 0.0), 5);
    t.ruhe();
    assert_eq!(t.fake.calls().len(), n0, "Zoom/Schwenk hat gerendert");
    let r1 = t.bild();
    assert_ne!(r0, r1);
    assert!(r1.width() > r0.width() * 1.5);
    // Ziehen summiert f32-Deltas.
    assert!((t.h.state().view_ui().view.pan[0] - 100.0).abs() < 1e-3);
}

#[test]
fn ohne_ui_wird_geladen_und_gerendert() {
    let d = TempDir::new("vp-ohne-ui");
    jpeg(&d.join("a.jpg"), 400, 300);
    let mut t = app_mit(|_| {});
    let ctx = t.h.ctx.clone();
    t.app().open(d.join("a.jpg"));
    let bis = Instant::now() + Duration::from_secs(60);
    loop {
        t.app().tick_logic(&ctx);
        let gerendert = t.fake.calls().iter().any(|c| c.target == Target::Full);
        if t.h.state().stage() == Stage::Editable && gerendert {
            break;
        }
        assert!(
            Instant::now() < bis,
            "ohne ui() nicht fertig: {:?}",
            t.h.state().stage()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn interaktion_bei_rad_und_schwenk() {
    let (mut t, _d) = bearbeitbar("vp-interaktion");
    let c = t.bild().center();
    t.zeiger(c);
    t.interaktionen();
    t.rad(c, 120.0, Modifiers::NONE);
    assert_eq!(t.interaktionen(), 1, "Rad");
    t.knopf(c, true);
    assert_eq!(t.interaktionen(), 0, "Druecken allein");
    t.zeiger(c + vec2(30.0, 0.0));
    assert_eq!(t.interaktionen(), 1, "Schwenk-Schritt");
    t.knopf(c + vec2(30.0, 0.0), false);
}

// ----- Pipette -----

#[test]
fn pipette_klick_ausserhalb_bleibt_aktiv() {
    let (mut t, _d) = bearbeitbar("vp-pipette-aussen");
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    assert!(t.h.state().view_ui().wb_picker);
    t.step();
    let b = t.bild();
    t.klick(pos2(b.min.x - 10.0, b.center().y));
    t.ruhe();
    assert!(t.h.state().view_ui().wb_picker, "Pipette aus");
    assert!(t.fake.readback_requests().is_empty());
}

#[test]
fn pipette_klick_innerhalb_ein_schritt() {
    let (mut t, _d) = bearbeitbar("vp-pipette-innen");
    let p0 = t.h.state().state().past_len();
    let vor = t.h.state().state().adjustments.clone();
    t.fake
        .script_readback(Ok(readback(1, 1, [200, 150, 100, 255])));
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    t.step();
    let c = t.bild().center();
    t.klick(c);
    t.ruhe();
    let anfragen = t.fake.readback_requests();
    assert_eq!(anfragen.len(), 1);
    assert!(matches!(
        anfragen[0],
        (Target::Full, ReadbackRequest::Texel(_))
    ));
    let a = &t.h.state().state().adjustments;
    assert_ne!(a.temperature, vor.temperature);
    assert_ne!(a.tint, vor.tint);
    assert!(a.temperature < 0.0, "warmes Pixel -> kaelter");
    assert!(!t.h.state().view_ui().wb_picker, "Pipette bleibt an");
    assert_eq!(t.h.state().state().past_len(), p0 + 1);
}

#[test]
fn pipette_lesefehler_aus_ohne_aenderung() {
    let (mut t, _d) = bearbeitbar("vp-pipette-fehler");
    let vor = t.h.state().state().adjustments.clone();
    t.fake.script_readback(Err(RenderError::new("kaputt")));
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    t.step();
    let c = t.bild().center();
    t.klick(c);
    t.ruhe();
    assert_eq!(t.fake.readback_requests().len(), 1);
    assert!(!t.h.state().view_ui().wb_picker);
    assert_eq!(t.h.state().state().adjustments, vor);
}

// ----- Auto-Ton / Auto-WB -----

#[test]
fn auto_ton_knopf_waehrend_readback_aus() {
    let (mut t, _d) = bearbeitbar("vp-auto-knopf");
    assert!(!t.deaktiviert(ids::EDITOR_AUTO_TONE));
    t.klick_id(ids::EDITOR_AUTO_TONE);
    t.step();
    t.step();
    assert_eq!(
        t.fake.readback_requests(),
        [(Target::Full, ReadbackRequest::Whole)]
    );
    assert!(t.deaktiviert(ids::EDITOR_AUTO_TONE));
    assert!(t.deaktiviert(ids::EDITOR_AUTO_WB));
    t.klick_id(ids::EDITOR_AUTO_TONE);
    t.step();
    t.app().dispatch(cmd::EDIT_AUTO_WB);
    t.step();
    assert_eq!(t.fake.readback_requests().len(), 1, "zweiter Klick zaehlt");
    t.fake
        .script_readback(Ok(readback(8, 8, [60, 60, 60, 255])));
    t.step();
    t.step();
    assert!(!t.deaktiviert(ids::EDITOR_AUTO_TONE));
    assert!(!t.deaktiviert(ids::EDITOR_AUTO_WB));
}

#[test]
fn auto_ton_ein_undo_schritt() {
    let (mut t, _d) = bearbeitbar("vp-auto-undo");
    let p0 = t.h.state().state().past_len();
    t.fake
        .script_readback(Ok(readback(16, 16, [40, 40, 40, 255])));
    t.app().dispatch(cmd::EDIT_AUTO_TONE).unwrap();
    t.ruhe();
    assert!(t.h.state().state().adjustments.exposure > 0.0, "zu dunkel");
    assert_eq!(t.h.state().state().past_len(), p0 + 1);
    t.app().undo();
    assert_eq!(t.h.state().state().adjustments.exposure, 0.0);
}

fn golden_set(id: &str) -> serde_json::Value {
    let p = common::repo_root().join("tests-fixtures/goldens/sets.json");
    let sets: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    sets.into_iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt"))["adjustments"]
        .clone()
}

#[test]
fn auto_ton_behaelt_hsl_kurve_pv() {
    let (mut t, _d) = bearbeitbar("vp-auto-behaelt");
    let mut adj = golden_set("hsl-mix");
    adj["toneCurve"] = golden_set("curve-s")["toneCurve"].clone();
    adj["processVersion"] = serde_json::json!(1);
    assert!(!adj["hsl"].is_null() && !adj["toneCurve"].is_null());
    t.app()
        .apply_adjustments(&AdjustmentsInput::from_json(&adj));
    t.ruhe();
    let vor = t.h.state().state().adjustments.clone();
    t.fake
        .script_readback(Ok(readback(16, 16, [40, 40, 40, 255])));
    t.app().dispatch(cmd::EDIT_AUTO_TONE).unwrap();
    t.ruhe();
    let nach = &t.h.state().state().adjustments;
    assert_ne!(nach.exposure, vor.exposure);
    assert_eq!(nach.hsl, vor.hsl);
    assert_eq!(nach.tone_curve, vor.tone_curve);
    assert_eq!(nach.process_version, vor.process_version);
}

#[test]
fn auto_wb_ein_schritt() {
    let (mut t, _d) = bearbeitbar("vp-auto-wb");
    let p0 = t.h.state().state().past_len();
    t.fake
        .script_readback(Ok(readback(16, 16, [180, 150, 110, 255])));
    t.app().dispatch(cmd::EDIT_AUTO_WB).unwrap();
    t.ruhe();
    assert!(t.h.state().state().adjustments.temperature < 0.0);
    assert_eq!(t.h.state().state().past_len(), p0 + 1);
}

#[test]
fn auto_wb_zweiter_klick_ignoriert() {
    let (mut t, _d) = bearbeitbar("vp-auto-wb-zwei");
    t.app().dispatch(cmd::EDIT_AUTO_WB).unwrap();
    t.step();
    t.app().dispatch(cmd::EDIT_AUTO_WB);
    t.step();
    t.klick_id(ids::EDITOR_AUTO_WB);
    t.step();
    assert_eq!(t.fake.readback_requests().len(), 1);
}

/// `analyze_pixels` liefert `None` nur fuer einen leeren bzw. kaputten
/// Puffer (ein schwarzes Bild hat eine Statistik); der Readback ohne Pixel
/// ist der Fall, in dem nichts passieren darf.
#[test]
fn auto_analyse_none_nichts() {
    let (mut t, _d) = bearbeitbar("vp-auto-none");
    let p0 = t.h.state().state().past_len();
    let vor = t.h.state().state().adjustments.clone();
    t.fake.script_readback(Ok(ReadbackData {
        width: 0,
        height: 0,
        rgba: Vec::new(),
    }));
    t.app().dispatch(cmd::EDIT_AUTO_TONE).unwrap();
    t.ruhe();
    assert_eq!(t.fake.readback_requests().len(), 1);
    assert_eq!(t.h.state().state().adjustments, vor);
    assert_eq!(t.h.state().state().past_len(), p0);
    assert!(!t.h.state().auto_busy(), "Knoepfe bleiben aus");
}

#[test]
fn auto_bei_bypass_erst_normal_rendern() {
    let (mut t, _d) = bearbeitbar("vp-auto-bypass");
    t.app().set_bypass(true);
    t.step();
    let n0 = t.fake.calls().len();
    assert!(t.fake.calls()[n0 - 1].params.bypass);
    t.app().dispatch(cmd::EDIT_AUTO_TONE).unwrap();
    t.step();
    let neu = t.fake.calls()[n0..].to_vec();
    assert_eq!(t.fake.readback_requests().len(), 1);
    assert_eq!(neu.len(), 1, "{neu:?}");
    assert_eq!(neu[0].target, Target::Full);
    assert!(!neu[0].params.bypass, "Readback liest Bypass");
    // Danach zeigt out_full wieder den gehaltenen Bypass.
    t.step();
    let letzter = t.fake.calls().last().cloned().unwrap();
    assert!(letzter.params.bypass);
}

// ----- Vergleich -----

#[test]
fn vergleich_an_split_halb_vorher_gerendert() {
    let (mut t, _d) = bearbeitbar("vp-vergleich-an");
    t.app().view_ui_mut().split_x = 0.3;
    let n0 = t.fake.calls().len();
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.step();
    assert!(t.h.state().compare());
    assert_eq!(t.h.state().view_ui().split_x, 0.5);
    let vorher: Vec<_> = t.fake.calls()[n0..]
        .iter()
        .filter(|c| c.target == Target::Before)
        .cloned()
        .collect();
    assert_eq!(vorher.len(), 1);
    assert!(vorher[0].params.bypass);
    // Weitere Aenderungen rendern die Vorher-Seite nicht neu.
    let n1 = t.fake.calls().len();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    let neu = t.fake.calls()[n1..].to_vec();
    assert_eq!(neu.len(), 1);
    assert_eq!(neu[0].target, Target::Full);
    t.step();
    assert!(common::query_by_test_id(&t.h, ids::COMPARE_OVERLAY).is_some());
}

#[test]
fn bypass_und_vergleich_beide_quelle() {
    let (mut t, _d) = bearbeitbar("vp-bypass-vergleich");
    t.app().set_bypass(true);
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    let n0 = t.fake.calls().len();
    t.step();
    let neu = t.fake.calls()[n0..].to_vec();
    let full = neu.iter().find(|c| c.target == Target::Full).unwrap();
    let vorher = neu.iter().find(|c| c.target == Target::Before).unwrap();
    assert!(full.params.bypass);
    assert!(vorher.params.bypass);
}

#[test]
fn balken_mit_pfeilen() {
    let (mut t, _d) = bearbeitbar("vp-balken-pfeile");
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.step();
    t.step();
    by_test_id(&t.h, ids::COMPARE_BAR).focus();
    t.step();
    // egui setzt den Fokus-Filter (Pfeile bleiben beim Balken) erst ab dem
    // zweiten Frame mit Fokus; davor wandert ein Pfeil zum naechsten Widget
    // rechts (seit Task 16b die Werkzeugleiste).
    t.step();
    assert!(by_test_id(&t.h, ids::COMPARE_BAR).is_focused());
    t.taste(egui::Key::ArrowRight, Modifiers::NONE);
    assert!((t.h.state().view_ui().split_x - 0.51).abs() < 1e-12);
    t.taste(egui::Key::ArrowRight, Modifiers::SHIFT);
    assert!((t.h.state().view_ui().split_x - 0.56).abs() < 1e-12);
    let knoten = by_test_id(&t.h, ids::COMPARE_BAR);
    assert!(knoten.is_focused(), "Fokus wandert mit dem Pfeil");
    assert_eq!(knoten.accesskit_node().numeric_value(), Some(56.0));
    assert_eq!(knoten.value().as_deref(), Some("56 % Vorher"));
    t.taste(egui::Key::End, Modifiers::NONE);
    assert_eq!(t.h.state().view_ui().split_x, 1.0);
    t.taste(egui::Key::Home, Modifiers::NONE);
    assert_eq!(t.h.state().view_ui().split_x, 0.0);
    assert_eq!(t.h.state().view_ui().view.pan, [0.0, 0.0]);
}

// ----- Histogramm -----

#[test]
fn histogramm_ziel() {
    let (mut t, _d) = bearbeitbar("vp-histogramm");
    let h0 = t.fake.histogram_requests().len();
    assert!(h0 > 0, "nach dem ersten Render kein Histogramm");
    t.app().set_drag(true);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.2);
    t.step();
    assert_eq!(t.fake.histogram_requests().last(), Some(&Target::Drag));
    assert_eq!(t.fake.calls().last().unwrap().target, Target::Drag);
    t.app().set_drag(false);
    t.step();
    assert_eq!(t.fake.calls().last().unwrap().target, Target::Full);
    assert_eq!(t.fake.histogram_requests().last(), Some(&Target::Full));
    t.app().set_bypass(true);
    let h1 = t.fake.histogram_requests().len();
    t.step();
    let letzter = t.fake.calls().last().cloned().unwrap();
    assert_eq!(letzter.target, Target::Full);
    assert!(letzter.params.bypass);
    assert_eq!(t.fake.histogram_requests()[h1..], [Target::Full]);

    // Nur Vorschau: kein Histogramm.
    let d = TempDir::new("vp-histogramm-vorschau");
    halte_raw(&d.join("x.NEF"), 41);
    let mut t = app_mit(|_| {});
    t.app().open(d.join("x.NEF"));
    t.warte("Vorschau", |a| a.stage() == Stage::Preview);
    for _ in 0..5 {
        t.step();
    }
    assert!(t.fake.histogram_requests().is_empty());
    tor_oeffnen(41);
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);

    // HE: kein Histogramm (Korpus).
    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_Z6III_HE.NEF") {
        let mut t = app_mit(|_| {});
        t.app().open(path);
        t.warte("HE", |a| a.stage() == Stage::He);
        for _ in 0..5 {
            t.step();
        }
        assert!(t.fake.histogram_requests().is_empty());
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 1, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("histogramm_ziel: HE geprueft {checked}");
}

fn bins(k: u32) -> lumen_core::histogram::HistogramBins {
    lumen_core::histogram::HistogramBins {
        r: vec![k],
        g: vec![k],
        b: vec![k],
        max: k,
    }
}

/// Review 16a: zwei Renders in aufeinanderfolgenden Frames (Regler los:
/// Drag, dann Full). Die Full-Anfrage wartet hinter dem Drag-Lauf; nach
/// dessen Abholung muss die App weiter Frames bestellen, bis das
/// Histogramm des Full-Renders da ist – ohne anderen Weckruf.
#[test]
fn histogramm_letzte_gewinnt_ohne_weckruf() {
    let (mut t, _d) = bearbeitbar("vp-histogramm-letzte");
    // Offene Laeufe der ersten Renders abholen.
    let mut k = 1;
    while t.fake.histogram_pending() {
        t.fake.script_histogram(bins(k));
        t.step();
        k += 1;
        assert!(k < 20, "Histogramm-Laeufe enden nicht");
    }
    t.app().set_drag(true);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.step();
    t.app().set_drag(false);
    t.step();
    let n = t.fake.histogram_requests().len();
    assert_eq!(
        t.fake.histogram_requests()[n - 2..],
        [Target::Drag, Target::Full]
    );
    t.fake.script_histogram(bins(100));
    t.fake.script_histogram(bins(200));

    // Ereignisschleife nachstellen: ein Frame nur auf sofortigen Wunsch.
    let ctx = t.h.ctx.clone();
    let wuensche: Arc<Mutex<Vec<Duration>>> = Arc::default();
    let w = wuensche.clone();
    ctx.set_repaint_observer(move |i| w.lock().unwrap().push(i.delay));
    for runde in 0.. {
        assert!(runde < 10, "App bestellt endlos Frames");
        wuensche.lock().unwrap().clear();
        t.app().tick_logic(&ctx);
        if !wuensche.lock().unwrap().contains(&Duration::ZERO) {
            break;
        }
    }
    assert_eq!(
        t.app().histogram(),
        Some(&bins(200)),
        "Histogramm des letzten Renders fehlt"
    );
    assert!(!t.fake.histogram_pending());
}

// ----- Bildwechsel -----

#[test]
fn bildwechsel_setzt_ansicht_zurueck() {
    let (mut t, _d) = bearbeitbar("vp-bildwechsel");
    t.warte("Ordner gelesen", |a| a.position_text().contains(" von 2"));
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    {
        let v = t.app().view_ui_mut();
        v.view.zoom = 2.0;
        v.view.pan = [30.0, -20.0];
        v.split_x = 0.3;
    }
    t.step();
    t.app().dispatch(cmd::NAV_NEXT).unwrap();
    let v = t.h.state().view_ui().clone();
    assert_eq!(v.view.zoom, 1.0);
    assert_eq!(v.view.pan, [0.0, 0.0]);
    assert!(!v.wb_picker);
    assert!(!v.compare);
    assert_eq!(v.split_x, 0.3);
}

#[test]
fn vergleich_nur_bearbeitbar() {
    let d = TempDir::new("vp-vergleich-bearbeitbar");
    halte_raw(&d.join("x.NEF"), 42);
    let mut t = app_mit(|_| {});
    t.app().open(d.join("x.NEF"));
    assert_eq!(t.h.state().stage(), Stage::Opening);
    assert!(t.app().dispatch(cmd::VIEW_COMPARE).is_none());
    t.warte("Vorschau", |a| a.stage() == Stage::Preview);
    t.step();
    assert!(t.deaktiviert(ids::EDITOR_COMPARE_TOGGLE));
    assert!(t.deaktiviert(ids::EDITOR_AUTO_TONE));
    assert!(t.deaktiviert(ids::EDITOR_WB_PICKER));
    assert!(t.app().dispatch(cmd::VIEW_COMPARE).is_none());
    assert!(!t.h.state().compare());
    tor_oeffnen(42);
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);
    t.step();
    assert!(!t.deaktiviert(ids::EDITOR_COMPARE_TOGGLE));
    t.klick_id(ids::EDITOR_COMPARE_TOGGLE);
    t.step();
    assert!(t.h.state().compare());

    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_Z6III_HE.NEF") {
        let mut t = app_mit(|_| {});
        t.app().open(path);
        t.warte("HE", |a| a.stage() == Stage::He);
        t.step();
        assert!(t.deaktiviert(ids::EDITOR_COMPARE_TOGGLE));
        assert!(t.app().dispatch(cmd::VIEW_COMPARE).is_none());
        assert!(!t.h.state().compare());
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 1, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("vergleich_nur_bearbeitbar: HE geprueft {checked}");
}

// ----- Geometrie und Masken im Render-Pfad (N4 Task 12) -----

fn zuschnitt(x0: f64, y0: f64, x1: f64, y1: f64) -> CropRect {
    CropRect { x0, y0, x1, y1 }
}

/// Ziel-Textur (ID, Groesse) der Attrappe.
fn ziel(t: &T, z: Target) -> (egui::TextureId, [u32; 2]) {
    t.h.state()
        .renderer()
        .texture(z)
        .unwrap_or_else(|| panic!("kein Ziel {z:?}"))
}

/// Erwartete Ausgabegroesse eines Zuschnitts auf `quelle`.
fn ausgabe(quelle: [u32; 2], c: &CropRect) -> [u32; 2] {
    let s = crop_output_size(quelle[0], quelle[1], c);
    [s.width, s.height]
}

fn neue_aufrufe(t: &T, n0: usize) -> Vec<RenderCall> {
    t.fake.calls()[n0..].to_vec()
}

#[test]
fn crop_modus_rendert_identitaet() {
    let (mut t, _d) = bearbeitbar("vp-crop-identitaet");
    let (id, proxy) = ziel(&t, Target::Full);
    let c = zuschnitt(0.1, 0.2, 0.6, 0.7);
    t.app().set_crop_rect(c);
    t.ruhe();
    assert_eq!(ziel(&t, Target::Full), (id, ausgabe(proxy, &c)));
    let n0 = t.fake.calls().len();
    t.app().set_crop_mode(true);
    t.step();
    let neu = neue_aufrufe(&t, n0);
    assert_eq!(neu.len(), 1, "{neu:?}");
    assert_eq!(neu[0].target, Target::Full);
    assert_eq!(neu[0].params.geometry.crop, CropRect::default());
    assert_eq!(neu[0].size, proxy);
    assert_eq!(ziel(&t, Target::Full), (id, proxy));
    assert_eq!(
        t.h.state().develop_params(false).geometry.crop,
        CropRect::default()
    );
    // Der gespeicherte Zuschnitt bleibt.
    assert_eq!(t.h.state().state().crop_rect, c);
}

#[test]
fn verlassen_aendert_zielgroesse() {
    let (mut t, _d) = bearbeitbar("vp-crop-verlassen");
    let (id, proxy) = ziel(&t, Target::Full);
    t.app().set_crop_mode(true);
    t.step();
    let c = zuschnitt(0.0, 0.0, 0.5, 0.8);
    t.app().set_crop_rect(c);
    t.ruhe();
    assert_eq!(
        ziel(&t, Target::Full).1,
        proxy,
        "Crop im Modus aendert die Groesse"
    );
    let n0 = t.fake.calls().len();
    t.app().set_crop_mode(false);
    t.step();
    let neu = neue_aufrufe(&t, n0);
    assert_eq!(neu.len(), 1, "{neu:?}");
    assert_eq!(neu[0].params.geometry.crop, c);
    assert_eq!(neu[0].size, ausgabe(proxy, &c));
    assert_eq!(ziel(&t, Target::Full), (id, ausgabe(proxy, &c)));
    // Das Bildrechteck folgt dem Seitenverhaeltnis der neuen Groesse.
    t.step();
    let b = t.bild();
    let s = ausgabe(proxy, &c);
    let soll = f64::from(s[0]) / f64::from(s[1]);
    assert!((f64::from(b.width() / b.height()) - soll).abs() < 0.02);
}

#[test]
fn undo_crop_wechselt_zielgroesse_und_vorher() {
    let (mut t, _d) = bearbeitbar("vp-crop-undo");
    let (id, proxy) = ziel(&t, Target::Full);
    let (vorher_id, _) = ziel(&t, Target::Before);
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.step();
    let c = zuschnitt(0.2, 0.1, 0.9, 0.6);
    t.app().set_crop_rect(c);
    t.ruhe();
    assert_eq!(ziel(&t, Target::Full).1, ausgabe(proxy, &c));
    assert_eq!(ziel(&t, Target::Before), (vorher_id, ausgabe(proxy, &c)));
    let n0 = t.fake.calls().len();
    t.app().undo();
    t.step();
    let neu = neue_aufrufe(&t, n0);
    let full = neu.iter().find(|c| c.target == Target::Full).expect("Full");
    assert_eq!(full.size, proxy);
    let vorher = neu
        .iter()
        .find(|c| c.target == Target::Before)
        .expect("Vorher nach Undo nicht neu gerendert");
    assert!(vorher.params.bypass);
    assert_eq!(vorher.params.geometry.crop, CropRect::default());
    assert_eq!(vorher.size, proxy);
    assert_eq!(ziel(&t, Target::Full), (id, proxy));
    assert_eq!(ziel(&t, Target::Before), (vorher_id, proxy));
    assert!(!t.h.state().before_dirty());
}

#[test]
fn undo_waehrend_zug_im_crop_modus() {
    let (mut t, _d) = bearbeitbar("vp-crop-undo-zug");
    let (id, proxy) = ziel(&t, Target::Full);
    let (vorher_id, _) = ziel(&t, Target::Before);
    let a = zuschnitt(0.1, 0.1, 0.7, 0.9);
    let b = zuschnitt(0.3, 0.2, 0.8, 0.6);
    t.app().set_crop_rect(a);
    t.ruhe();
    t.app().set_crop_rect(b);
    t.ruhe();
    t.app().set_crop_mode(true);
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.step();
    t.step();
    assert_eq!(ziel(&t, Target::Full), (id, proxy));
    assert!(!t.h.state().before_dirty());
    // Zug an der Belichtung laeuft (Zeiger bleibt unten).
    let spur = by_test_id(&t.h, &ids::slider(AdjustmentKey::Exposure)).rect();
    let p = spur.center();
    t.zeiger(p);
    t.knopf(p, true);
    for k in 1..=3 {
        t.zeiger(p + vec2(6.0 * k as f32, 0.0));
    }
    assert!(t.h.state().drag_active(), "Testaufbau: kein Zug");
    assert_ne!(t.h.state().state().adjustments.exposure, 0.0);
    let n0 = t.fake.calls().len();
    // Strg+Z zweimal: erst der laufende Schub, dann der Zuschnitt B.
    t.taste(egui::Key::Z, Modifiers::CTRL);
    t.taste(egui::Key::Z, Modifiers::CTRL);
    assert!(t.h.state().drag_active(), "Zug laeuft nach Undo weiter");
    assert_eq!(t.h.state().state().adjustments.exposure, 0.0);
    assert_eq!(t.h.state().state().crop_rect, a);
    let neu = neue_aufrufe(&t, n0);
    let vorher = neu
        .iter()
        .find(|c| c.target == Target::Before)
        .expect("Vorher nach Undo nicht neu gerendert");
    assert!(vorher.params.bypass);
    assert_eq!(vorher.size, proxy, "Crop-Modus: Vorher in Proxy-Groesse");
    assert!(
        neu.iter()
            .all(|c| c.params.geometry.crop == CropRect::default()),
        "Crop-Modus rendert mit Identitaet: {neu:?}"
    );
    assert!(!t.h.state().before_dirty());
    assert_eq!(
        ziel(&t, Target::Full),
        (id, proxy),
        "ID oder Groesse gewechselt"
    );
    assert_eq!(ziel(&t, Target::Before), (vorher_id, proxy));
    // Zug zu Ende, Modus verlassen: Groesse nach dem wiederhergestellten Crop.
    t.knopf(p + vec2(18.0, 0.0), false);
    t.step();
    t.app().set_crop_mode(false);
    t.step();
    assert!(!t.h.state().drag_active());
    assert_eq!(ziel(&t, Target::Full), (id, ausgabe(proxy, &a)));
    assert_eq!(ziel(&t, Target::Before), (vorher_id, ausgabe(proxy, &a)));
}

#[test]
fn pipette_nach_crop_trifft_texel() {
    let (mut t, _d) = bearbeitbar("vp-crop-pipette");
    let (_, proxy) = ziel(&t, Target::Full);
    let c = zuschnitt(0.5, 0.5, 1.0, 1.0);
    t.app().set_crop_rect(c);
    t.ruhe();
    let groesse = ausgabe(proxy, &c);
    assert_eq!(ziel(&t, Target::Full).1, groesse);
    t.fake
        .script_readback(Ok(readback(1, 1, [120, 120, 120, 255])));
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    t.step();
    let b = t.bild();
    // Rechte untere Ecke des Bildrechtecks (knapp innen) = letzter Texel.
    t.klick(pos2(b.max.x - 0.25, b.max.y - 0.25));
    t.ruhe();
    let anfragen = t.fake.readback_requests();
    assert_eq!(anfragen.len(), 1);
    let (ziel_t, ReadbackRequest::Texel([x, y])) = anfragen[0] else {
        panic!("kein Texel: {anfragen:?}");
    };
    assert_eq!(ziel_t, Target::Full);
    assert_eq!([x, y], [groesse[0] - 1, groesse[1] - 1]);
}

#[test]
fn gleiche_parameter_kein_render() {
    let (mut t, _d) = bearbeitbar("vp-gleich-kein-render");
    let n0 = t.fake.calls().len();
    t.app().set_bypass(true);
    t.app().set_bypass(false);
    t.step();
    t.step();
    assert_eq!(neue_aufrufe(&t, n0), vec![], "gleiche Parameter");
    // Crop-Ziehen im Crop-Modus aendert die Parameter nicht.
    t.app().set_crop_mode(true);
    t.step();
    let n1 = t.fake.calls().len();
    t.app().set_crop_rect(zuschnitt(0.1, 0.1, 0.5, 0.5));
    t.step();
    t.app().set_crop_rect(zuschnitt(0.2, 0.1, 0.6, 0.5));
    t.ruhe();
    assert_eq!(neue_aufrufe(&t, n1), vec![], "Crop-Ziehen im Modus");
}

#[test]
fn maskenauswahl_kein_render() {
    let (mut t, _d) = bearbeitbar("vp-maskenauswahl");
    let a = t.app().add_mask(MaskKind::Linear).unwrap();
    t.app().add_mask(MaskKind::Radial).unwrap();
    t.ruhe();
    let letzte = t.fake.calls().last().cloned().unwrap();
    assert_eq!(letzte.params.masks.len(), 2, "Masken im Render");
    let n0 = t.fake.calls().len();
    t.app().select_mask(Some(&a));
    t.step();
    t.app().select_mask(None);
    t.ruhe();
    assert_eq!(neue_aufrufe(&t, n0), vec![]);
}

#[test]
fn seitenverhaeltnis_kein_render() {
    let (mut t, _d) = bearbeitbar("vp-seitenverhaeltnis");
    t.app().set_crop_mode(true);
    t.step();
    let n0 = t.fake.calls().len();
    t.app().set_aspect(AspectRatio::Square);
    t.ruhe();
    assert_eq!(t.h.state().view_ui().aspect, AspectRatio::Square);
    assert_eq!(neue_aufrufe(&t, n0), vec![]);
}

#[test]
fn maskenaenderung_ohne_vorher_dirty() {
    let (mut t, _d) = bearbeitbar("vp-maske-vorher");
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.step();
    assert!(!t.h.state().before_dirty());
    let n0 = t.fake.calls().len();
    let id = t.app().add_mask(MaskKind::Radial).unwrap();
    t.step();
    t.app()
        .set_mask_local_adjustment(&id, LocalAdjKey::Exposure, 0.5);
    t.step();
    let neu = neue_aufrufe(&t, n0);
    assert_eq!(neu.len(), 2, "{neu:?}");
    assert!(neu.iter().all(|c| c.target == Target::Full));
    assert_eq!(neu[1].params.masks[0].local_adj.exposure, 0.5);
    assert!(!t.h.state().before_dirty());
    // Eine Geometrie-Aenderung rendert die Vorher-Seite neu.
    let n1 = t.fake.calls().len();
    t.app().set_lens_correction(LensPartial {
        distortion: Some(-0.3),
        ..LensPartial::default()
    });
    t.step();
    let neu = neue_aufrufe(&t, n1);
    let vorher = neu.iter().find(|c| c.target == Target::Before).unwrap();
    assert_eq!(vorher.params.geometry.lens.distortion, -0.3);
}

#[test]
fn schwenk_nach_crop_geklemmt() {
    let (mut t, _d) = bearbeitbar("vp-schwenk-klemmen");
    t.app().set_crop_mode(true);
    t.app().set_crop_rect(zuschnitt(0.0, 0.0, 0.3, 1.0));
    t.app().view_ui_mut().view.zoom = 3.0;
    t.ruhe();
    let alt = t.bild();
    // Schwenk an den rechten Rand des grossen Bildes.
    let pan_alt = f64::from(alt.width() / 2.0) - 2.0;
    t.app().view_ui_mut().view.pan = [pan_alt, 0.0];
    t.step();
    t.app().set_crop_mode(false);
    t.step();
    t.step();
    let neu = t.bild();
    let v = t.h.state().view_ui().view;
    assert_eq!(v.zoom, 3.0, "Zoom bleibt");
    let grenze = f64::from(neu.width() / 2.0);
    assert!(grenze < pan_alt, "Testaufbau: neues Bild nicht schmaler");
    assert!(
        (v.pan[0] - grenze).abs() < 1e-3,
        "Schwenk {} nicht auf {grenze} geklemmt",
        v.pan[0]
    );
    assert_eq!(v.pan[1], 0.0);
}

#[test]
fn oom_banner_bei_zielanlage() {
    let (mut t, _d) = bearbeitbar("vp-oom");
    let (id, proxy) = ziel(&t, Target::Full);
    t.app().set_crop_mode(true);
    t.app().set_crop_rect(zuschnitt(0.1, 0.1, 0.6, 0.6));
    t.ruhe();
    t.fake.script_target_oom();
    t.app().set_crop_mode(false);
    t.step();
    let fehler: Vec<_> =
        t.h.state()
            .banners()
            .iter()
            .filter(|b| b.kind == BannerKind::Error)
            .collect();
    assert_eq!(fehler.len(), 1, "{fehler:?}");
    assert!(
        fehler[0].text.starts_with(strings::CROP_OOM),
        "{}",
        fehler[0].text
    );
    assert!(t.h.state().view_ui().crop_mode, "Crop-Modus bleibt an");
    assert_eq!(ziel(&t, Target::Full), (id, proxy), "alte Ziele bleiben");
    // Kein Dauerversuch: ohne Aenderung kein weiterer Render.
    let n0 = t.fake.calls().len();
    t.ruhe();
    assert_eq!(neue_aufrufe(&t, n0), vec![]);
    // Der echte Renderer meldet den Fehlerbereich als `GpuError::OutOfMemory`.
    let e = RenderError::from(lumen_gpu::GpuError::OutOfMemory("weg".into()));
    assert!(e.oom);
    assert_eq!(
        e.text,
        format!(
            "{}{}weg{}",
            strings::CROP_OOM,
            strings::DETAILS_PREFIX,
            strings::DETAILS_SUFFIX
        )
    );
}

/// APPEDITOR-8: Handaenderung, waehrend der Auto-Ton-Readback laeuft: das
/// veraltete Ergebnis wird verworfen.
#[test]
fn auto_ton_nach_handaenderung_verworfen() {
    let (mut t, _d) = bearbeitbar("vp-auto-veraltet");
    t.app().dispatch(cmd::EDIT_AUTO_TONE).unwrap();
    t.step();
    t.step();
    assert_eq!(t.fake.readback_requests().len(), 1);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    t.step();
    t.fake
        .script_readback(Ok(readback(16, 16, [40, 40, 40, 255])));
    t.ruhe();
    assert_eq!(t.h.state().state().adjustments.exposure, 0.7);
    assert!(!t.h.state().auto_busy());
}
