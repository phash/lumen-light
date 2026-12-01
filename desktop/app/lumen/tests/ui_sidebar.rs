//! Seitenleiste aus `PanelDesc` (Task 17): `LumenSlider`, HSL, Sektionen,
//! Histogramm, PV1-Hinweis ueber `LumenApp<FakeRenderer>` in kittest. Jede
//! Eingabe laeuft ueber `common::step_with_hook` (Ruling 16).

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{TempDir, by_test_id, query_by_test_id, step_with_hook};
use egui::accesskit::Role;
use egui::{Event, Modifiers, Pos2, RawInput, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::{FakeHandle, FakeRenderer, RenderCall, Target};
use lumen::session::Stage;
use lumen::strings;
use lumen::ui::ids;
use lumen_core::adjustments::{
    AdjustmentKey, HslAxisKind, HslChannel, ProcessVersion, format_adjustment_value,
};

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

fn app_mit(f: impl FnOnce(&mut AppDeps<FakeRenderer>)) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let mut fake = None;
    let u = uhr.clone();
    // Hoch genug, dass Licht und HSL zusammen ohne Bildlauf passen.
    let h = Harness::builder()
        .with_size(vec2(1200.0, 1400.0))
        // Doppelklick braucht < 0,3 s Eingabezeit zwischen zwei Klicks.
        .with_step_dt(1.0 / 60.0)
        .build_eframe(|cc| {
            let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
            fake = Some(handle);
            let mut deps = AppDeps::test(r, u);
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

fn app() -> T {
    app_mit(|_| {})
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
    }

    fn klick_id(&mut self, id: &str) {
        let p = by_test_id(&self.h, id).rect().center();
        self.klick(p);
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

    fn deaktiviert(&self, id: &str) -> bool {
        by_test_id(&self.h, id).accesskit_node().is_disabled()
    }

    fn da(&self, id: &str) -> bool {
        query_by_test_id(&self.h, id).is_some()
    }

    fn belichtung(&self) -> f64 {
        self.h.state().state().adjustments.exposure
    }

    fn past(&self) -> usize {
        self.h.state().state().past_len()
    }

    fn spur(&self, key: AdjustmentKey) -> egui::Rect {
        by_test_id(&self.h, &ids::slider(key)).rect()
    }

    fn fokus(&mut self, id: &str) {
        by_test_id(&self.h, id).focus();
        self.step();
        // egui setzt den Sperrfilter erst ab dem zweiten Frame mit Fokus.
        self.step();
    }
}

/// Bild `a.jpg` (und `b.jpg`) offen und bearbeitbar, Verlauf leer.
fn bearbeitbar(name: &str) -> (T, TempDir) {
    let d = TempDir::new(name);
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

fn hsl_oeffnen(t: &mut T) {
    t.klick_id(ids::SECTION_HSL_TOGGLE);
    assert!(t.da(ids::HSL_PANEL), "HSL-Sektion offen");
}

// ----- Regler: Zeiger -----

/// Ziehen ueber die Belichtung in 10 Schritten zu je 30 ms; `pause` = nach
/// dem 5. Schritt 300 ms Ruhe. Liefert die Render-Aufrufe waehrend des
/// Ziehens und die nach dem Loslassen.
fn ziehen(t: &mut T, pause: bool) -> (Vec<RenderCall>, Vec<RenderCall>) {
    let r = t.spur(AdjustmentKey::Exposure);
    let y = r.center().y;
    let x0 = r.center().x;
    t.zeiger(pos2(x0, y));
    t.knopf(pos2(x0, y), true);
    let vor = t.fake.calls().len();
    for k in 1..=10 {
        t.uhr.advance(30);
        if pause && k == 6 {
            t.uhr.advance(300);
            t.step();
        }
        t.zeiger(pos2(x0 + 6.0 * k as f32, y));
    }
    let beim_loslassen = t.fake.calls().len();
    let waehrend = t.fake.calls()[vor..beim_loslassen].to_vec();
    t.knopf(pos2(x0 + 60.0, y), false);
    t.step();
    t.step();
    let nach = t.fake.calls()[beim_loslassen..].to_vec();
    (waehrend, nach)
}

#[test]
fn regler_zug_ohne_pause_ein_schritt() {
    let (mut t, _d) = bearbeitbar("sb-zug");
    let (waehrend, nach) = ziehen(&mut t, false);
    t.uhr.advance(300);
    t.step();
    t.step();
    assert_eq!(t.past(), 1, "ein Undo-Schritt");
    assert!(
        t.belichtung() > 0.0,
        "Wert folgt dem Zeiger: {}",
        t.belichtung()
    );
    // Drag-Proxy beim Ziehen: nach dem Druck (voller Proxy) nur noch Drag.
    let ab_ziehen: Vec<Target> = waehrend
        .iter()
        .map(|c| c.target)
        .skip_while(|z| *z == Target::Full)
        .collect();
    assert!(!ab_ziehen.is_empty(), "kein Drag-Render: {waehrend:?}");
    assert!(
        ab_ziehen.iter().all(|z| *z == Target::Drag),
        "waehrend des Ziehens nur Drag: {waehrend:?}"
    );
    // Nach dem Loslassen genau ein voller Render, und der zuletzt.
    let voll = nach.iter().filter(|c| c.target == Target::Full).count();
    assert_eq!(voll, 1, "nach dem Loslassen: {nach:?}");
    assert_eq!(nach.last().map(|c| c.target), Some(Target::Full));
    assert!(!t.h.state().drag_active(), "Drag-Proxy aus");
}

#[test]
fn regler_zug_mit_pause_zwei_schritte() {
    let (mut t, _d) = bearbeitbar("sb-zug-pause");
    ziehen(&mut t, true);
    t.uhr.advance(300);
    t.step();
    t.step();
    assert_eq!(t.past(), 2, "Pause teilt den Zug");
}

#[test]
fn druck_ohne_bewegung_ein_schritt_ohne_aenderung() {
    let (mut t, _d) = bearbeitbar("sb-druck");
    // Mitte der Spur = 0 (Bereich -5..5).
    let p = t.spur(AdjustmentKey::Exposure).center();
    t.klick(p);
    t.ruhe();
    assert_eq!(t.belichtung(), 0.0);
    assert_eq!(t.past(), 1, "Druck nimmt den Snapshot wie im Web");
}

#[test]
fn doppelklick_standard() {
    let (mut t, _d) = bearbeitbar("sb-doppel");
    t.app().set_adjustment(AdjustmentKey::Exposure, 1.0);
    t.ruhe();
    assert_eq!(t.past(), 1);
    let r = t.spur(AdjustmentKey::Exposure);
    let p = pos2(r.left() + r.width() * 0.8, r.center().y);
    t.zeiger(p);
    t.knopf(p, true);
    t.knopf(p, false);
    t.knopf(p, true);
    t.knopf(p, false);
    t.ruhe();
    assert_eq!(t.belichtung(), 0.0, "Doppelklick setzt den Standard");
    assert_eq!(t.past(), 2, "ein Schritt");
}

// ----- Regler: Tasten und Fokus -----

#[test]
fn tastenschritte() {
    let (mut t, _d) = bearbeitbar("sb-tasten");
    t.fokus(&ids::slider(AdjustmentKey::Exposure));
    t.taste(egui::Key::ArrowRight, Modifiers::NONE);
    assert_eq!(t.belichtung(), 0.01);
    t.taste(egui::Key::ArrowRight, Modifiers::SHIFT);
    assert_eq!(t.belichtung(), 0.11);
    t.taste(egui::Key::End, Modifiers::NONE);
    assert_eq!(t.belichtung(), 5.0);
}

#[test]
fn pfeile_bleiben_beim_regler() {
    let (mut t, d) = bearbeitbar("sb-pfeile");
    let id = ids::slider(AdjustmentKey::Exposure);
    t.fokus(&id);
    assert!(by_test_id(&t.h, &id).is_focused());
    t.taste(egui::Key::ArrowRight, Modifiers::NONE);
    t.step();
    t.step();
    assert!(by_test_id(&t.h, &id).is_focused(), "Fokus bleibt");
    assert_eq!(t.belichtung(), 0.01);
    assert_eq!(
        t.h.state().session().map(|s| s.path.clone()),
        Some(d.join("a.jpg")),
        "kein Blaettern"
    );
}

// ----- HSL -----

#[test]
fn hsl_achse_wechseln() {
    let (mut t, _d) = bearbeitbar("sb-hsl-achse");
    hsl_oeffnen(&mut t);
    let hue = ids::hsl_slider(HslAxisKind::Hue, HslChannel::Red);
    let lum = ids::hsl_slider(HslAxisKind::Luminance, HslChannel::Red);
    assert!(t.da(&hue));
    assert!(!t.da(&lum));
    t.klick_id(&ids::hsl_axis(HslAxisKind::Luminance));
    assert!(t.da(&lum), "Luminanz-Regler da");
    assert!(t.da(&ids::hsl_row(HslAxisKind::Luminance, HslChannel::Red)));
    assert!(!t.da(&hue), "Farbton-Regler weg");
}

#[test]
fn hsl_achse_zurueck_beim_wiederoeffnen() {
    let (mut t, _d) = bearbeitbar("sb-hsl-zurueck");
    hsl_oeffnen(&mut t);
    t.klick_id(&ids::hsl_axis(HslAxisKind::Luminance));
    assert!(t.da(&ids::hsl_slider(HslAxisKind::Luminance, HslChannel::Red)));
    t.klick_id(ids::SECTION_HSL_TOGGLE);
    assert!(!t.da(ids::HSL_PANEL));
    t.klick_id(ids::SECTION_HSL_TOGGLE);
    assert!(t.da(&ids::hsl_slider(HslAxisKind::Hue, HslChannel::Red)));
    let hue_id = ids::hsl_axis(HslAxisKind::Hue);
    let farbton = by_test_id(&t.h, &hue_id);
    assert_eq!(farbton.accesskit_node().is_selected(), Some(true));
    assert_eq!(
        farbton.accesskit_node().label().as_deref(),
        Some(strings::HSL_AXIS_HUE)
    );
}

#[test]
fn hsl_wert_mit_vorzeichen() {
    let (mut t, _d) = bearbeitbar("sb-hsl-wert");
    hsl_oeffnen(&mut t);
    let id = ids::hsl_slider(HslAxisKind::Hue, HslChannel::Red);
    for (v, text) in [(0.23, "+23"), (0.0, "0"), (-0.23, "-23")] {
        t.app()
            .set_hsl_channel(HslAxisKind::Hue, HslChannel::Red, v);
        t.step();
        t.step();
        let n = by_test_id(&t.h, &id);
        assert_eq!(n.accesskit_node().value().as_deref(), Some(text), "{v}");
        assert_eq!(
            n.accesskit_node().label().as_deref(),
            Some(strings::HSL_RED)
        );
    }
}

#[test]
fn hsl_zuruecksetzen() {
    let (mut t, _d) = bearbeitbar("sb-hsl-reset");
    t.app()
        .set_hsl_channel(HslAxisKind::Hue, HslChannel::Red, 0.4);
    t.app()
        .set_hsl_channel(HslAxisKind::Saturation, HslChannel::Blue, -0.2);
    t.ruhe();
    assert_eq!(t.past(), 1);
    hsl_oeffnen(&mut t);
    t.klick_id(ids::HSL_RESET);
    t.ruhe();
    assert!(t.h.state().state().adjustments.hsl.is_none());
    assert_eq!(t.past(), 2, "ein Schritt");
}

// ----- Alles zuruecksetzen, Regler-AccessKit, Histogramm -----

#[test]
fn alles_zuruecksetzen_ein_schritt() {
    let (mut t, _d) = bearbeitbar("sb-alles");
    t.app().set_adjustment(AdjustmentKey::Exposure, 1.0);
    t.app().set_adjustment(AdjustmentKey::Contrast, 0.5);
    t.ruhe();
    assert_eq!(t.past(), 1);
    t.klick_id(ids::EDITOR_RESET_ALL);
    t.ruhe();
    let a = &t.h.state().state().adjustments;
    assert_eq!((a.exposure, a.contrast), (0.0, 0.0));
    assert_eq!(t.past(), 2);
}

#[test]
fn regler_accesskit() {
    let (mut t, _d) = bearbeitbar("sb-a11y");
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    t.step();
    let id = ids::slider(AdjustmentKey::Exposure);
    let n = by_test_id(&t.h, &id);
    let a = n.accesskit_node();
    assert_eq!(a.role(), Role::Slider);
    assert_eq!(a.numeric_value(), Some(0.5));
    assert_eq!(a.min_numeric_value(), Some(-5.0));
    assert_eq!(a.max_numeric_value(), Some(5.0));
    assert_eq!(a.numeric_value_step(), Some(0.01));
    assert_eq!(
        a.value(),
        Some(format_adjustment_value(AdjustmentKey::Exposure, 0.5))
    );
    assert_eq!(a.label().as_deref(), Some("Belichtung"));
    // Wertanzeige und Griff haben ihre IDs.
    let wert_id = ids::slider_value(AdjustmentKey::Exposure);
    let wert = by_test_id(&t.h, &wert_id);
    assert_eq!(wert.accesskit_node().value().as_deref(), Some("+0.50"));
    assert!(t.da(&ids::slider_thumb(AdjustmentKey::Exposure)));
}

#[test]
fn histogramm_label() {
    let mut t = app();
    t.step();
    let n = by_test_id(&t.h, ids::HISTOGRAM);
    assert_eq!(n.accesskit_node().role(), Role::Image);
    assert_eq!(
        n.accesskit_node().label().as_deref(),
        Some(strings::HISTOGRAM_LABEL)
    );
}

// ----- Sektionen -----

#[test]
fn sektionen_standard() {
    let mut t = app();
    t.step();
    assert!(t.da(&ids::slider(AdjustmentKey::Exposure)), "Licht offen");
    for toggle in [
        ids::SECTION_LIGHT_TOGGLE,
        ids::SECTION_COLOR_TOGGLE,
        ids::SECTION_HSL_TOGGLE,
        ids::SECTION_CURVE_TOGGLE,
    ] {
        assert!(t.da(toggle), "{toggle}");
    }
    assert!(!t.da(&ids::slider(AdjustmentKey::Temperature)), "Farbe zu");
    assert!(!t.da(ids::HSL_PANEL), "HSL zu");
    assert!(!t.da(ids::TONE_CURVE_PANEL), "Tonkurve zu");
    // Keine N5-Regler, keine Detail-/Geometrie-/Objektiv-Sektion.
    for k in [
        AdjustmentKey::HighlightRecovery,
        AdjustmentKey::Sharpness,
        AdjustmentKey::NoiseReduction,
        AdjustmentKey::LocalContrast,
    ] {
        assert!(!t.da(&ids::slider(k)), "{k:?}");
    }
    assert_eq!(
        by_test_id(&t.h, ids::SECTION_LIGHT_TOGGLE)
            .accesskit_node()
            .label()
            .as_deref(),
        Some(strings::SECTION_LIGHT)
    );
}

#[test]
fn sektion_zustand_gespeichert() {
    let d = TempDir::new("sb-sektion-gespeichert");
    let pfad = d.join("settings.toml");
    let p = pfad.clone();
    let mut t = app_mit(move |deps| deps.settings_path = Some(p));
    t.klick_id(ids::SECTION_LIGHT_TOGGLE);
    assert_eq!(
        t.h.state().settings.sections.get("builtin.light"),
        Some(&false)
    );
    assert!(!t.da(&ids::slider(AdjustmentKey::Exposure)));
    t.app().settings_writer.flush_now().unwrap();
    drop(t);
    let p = pfad.clone();
    let mut t = app_mit(move |deps| deps.settings_path = Some(p));
    t.step();
    assert!(
        !t.da(&ids::slider(AdjustmentKey::Exposure)),
        "gespeicherter Wert schlaegt den Standard"
    );
    assert!(t.da(ids::SECTION_LIGHT_TOGGLE));
}

#[test]
fn geschlossene_sektion_zeichnet_nichts() {
    let (mut t, _d) = bearbeitbar("sb-zu");
    hsl_oeffnen(&mut t);
    t.klick_id(ids::SECTION_HSL_TOGGLE);
    t.klick_id(ids::SECTION_LIGHT_TOGGLE);
    for a in HslAxisKind::ALL {
        assert!(!t.da(&ids::hsl_axis(a)));
        for c in HslChannel::ALL {
            assert!(!t.da(&ids::hsl_slider(a, c)));
            assert!(!t.da(&ids::hsl_row(a, c)));
        }
    }
    for k in AdjustmentKey::ALL {
        assert!(!t.da(&ids::slider(k)), "{k:?}");
        assert!(!t.da(&ids::slider_value(k)), "{k:?}");
        assert!(!t.da(&ids::slider_thumb(k)), "{k:?}");
    }
    assert!(!t.da(ids::HSL_PANEL));
    assert!(!t.da(ids::HSL_RESET));
    // Ohne Inhalt bleibt die Seitenleiste bedienbar.
    assert!(t.da(ids::EDITOR_RESET_ALL));
}

#[test]
fn he_sektionen_aus_mit_text() {
    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_Z6III_HE.NEF") {
        let mut t = app();
        t.app().open(path);
        t.warte("HE", |a| a.stage() == Stage::He);
        t.step();
        assert!(t.h.query(by().label(strings::NOT_EDITABLE)).is_some());
        for id in [
            ids::SECTION_LIGHT_TOGGLE,
            ids::SECTION_COLOR_TOGGLE,
            ids::SECTION_HSL_TOGGLE,
            ids::SECTION_CURVE_TOGGLE,
            ids::EDITOR_RESET_ALL,
        ] {
            assert!(t.deaktiviert(id), "{id} bei HE");
        }
        assert!(t.deaktiviert(&ids::slider(AdjustmentKey::Exposure)));
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 1, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("he_sektionen_aus_mit_text: HE geprueft {checked}");
}

// ----- Prozessversion 1 -----

/// Begleitdatei mit Prozessversion 1 neben `foto` (passender Fingerabdruck).
fn begleitdatei_pv1(foto: &Path) {
    let size = std::fs::metadata(foto).unwrap().len();
    let mut adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    adj["processVersion"] = serde_json::json!(1);
    let edit: lumen_core::edit_state::ImageEditState =
        serde_json::from_value(serde_json::json!({ "adjustments": adj })).unwrap();
    let fp: [u8; 32] = sha2::Digest::finalize(sha2::Digest::chain_update(
        <sha2::Sha256 as sha2::Digest>::new(),
        std::fs::read(foto).unwrap(),
    ))
    .into();
    let file = lumen_sidecar::SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-11-30T10:00:00.000Z".into(),
        image: lumen_sidecar::ImageRef::for_photo(foto, size, lumen_sidecar::Fingerprint(fp), None),
        edit_state: edit,
    };
    std::fs::write(
        lumen_sidecar::beside_path(foto),
        lumen_sidecar::to_bytes(&file),
    )
    .unwrap();
}

#[test]
fn pv1_knopf_hebt_an() {
    let d = TempDir::new("sb-pv1");
    let foto = d.join("a.jpg");
    jpeg(&foto);
    begleitdatei_pv1(&foto);
    let mut t = app();
    t.app().open(foto);
    t.warte("PV1 geladen", |a| {
        a.stage() == Stage::Editable
            && a.state().adjustments.process_version == Some(ProcessVersion::V1)
    });
    t.ruhe();
    assert_eq!(t.past(), 0);
    assert!(t.da(ids::PROCESS_VERSION_NOTICE));
    assert!(t.da(ids::PROCESS_VERSION_UPGRADE));
    t.klick_id(ids::PROCESS_VERSION_UPGRADE);
    t.ruhe();
    assert_eq!(
        t.h.state().state().adjustments.process_version,
        Some(ProcessVersion::V2)
    );
    assert_eq!(t.past(), 1, "ein Undo-Schritt");
    assert!(!t.da(ids::PROCESS_VERSION_NOTICE));
    assert!(!t.da(ids::PROCESS_VERSION_UPGRADE));
}
