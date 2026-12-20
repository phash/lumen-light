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
    // Detail-Kopf da, Panel standardmaessig zu; „Lichter retten“ im offenen
    // Licht-Panel, die uebrigen N5-Regler erst nach Aufklappen von Detail.
    assert!(t.da(ids::SECTION_DETAIL_TOGGLE), "Detail-Kopf");
    assert_eq!(
        by_test_id(&t.h, ids::SECTION_DETAIL_TOGGLE)
            .accesskit_node()
            .data()
            .is_expanded(),
        Some(false),
        "Detail zu"
    );
    assert_eq!(
        by_test_id(&t.h, ids::SECTION_DETAIL_TOGGLE)
            .accesskit_node()
            .label()
            .as_deref(),
        Some(strings::SECTION_DETAIL)
    );
    assert!(
        t.da(&ids::slider(AdjustmentKey::HighlightRecovery)),
        "Lichter retten im Licht-Panel"
    );
    let detail_regler = [
        AdjustmentKey::Sharpness,
        AdjustmentKey::LocalContrast,
        AdjustmentKey::NoiseReduction,
        AdjustmentKey::NoiseReductionDetail,
        AdjustmentKey::NoiseReductionColor,
    ];
    for k in detail_regler {
        assert!(!t.da(&ids::slider(k)), "{k:?} bei zugeklapptem Detail");
    }
    t.sektion_auf(ids::SECTION_DETAIL_TOGGLE);
    for k in detail_regler {
        assert!(t.da(&ids::slider(k)), "{k:?} nach Aufklappen");
    }
    t.klick_id(ids::SECTION_LIGHT_TOGGLE);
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
    let mut t = app_mit(move |deps| {
        common::onboarding_fertig(&p);
        deps.settings_path = Some(p)
    });
    t.klick_id(ids::SECTION_LIGHT_TOGGLE);
    assert_eq!(
        t.h.state().settings.sections.get("builtin.light"),
        Some(&false)
    );
    assert!(!t.da(&ids::slider(AdjustmentKey::Exposure)));
    t.app().settings_writer.flush_now().unwrap();
    drop(t);
    let p = pfad.clone();
    let mut t = app_mit(move |deps| {
        common::onboarding_fertig(&p);
        deps.settings_path = Some(p)
    });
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

// ----- N4: sieben Panels, Maskenliste, Lokal-Panel, Geometrie, Objektiv -----

use lumen::builtin_panels::{SectionChrome, panel_id, param};
use lumen::ui::panels::PanelHost;
use lumen_core::mask::{LocalAdjKey, MaskKind};
use lumen_core::transform::{AspectRatio, CropRect};

/// Begleitdatei mit passendem Fingerabdruck; `extra` aendert den Stand.
fn begleitdatei_mit(foto: &Path, extra: impl FnOnce(&mut serde_json::Value)) {
    let size = std::fs::metadata(foto).unwrap().len();
    let adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    let mut v = serde_json::json!({ "adjustments": adj });
    extra(&mut v);
    let edit: lumen_core::edit_state::ImageEditState = serde_json::from_value(v).unwrap();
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

/// Bild mit Begleitdatei offen, Stand aus der Datei, Verlauf leer.
fn mit_datei(name: &str, extra: impl FnOnce(&mut serde_json::Value)) -> (T, TempDir) {
    let d = TempDir::new(name);
    let foto = d.join("a.jpg");
    jpeg(&foto);
    begleitdatei_mit(&foto, extra);
    let mut t = app();
    t.app().open(foto);
    t.warte("bearbeitbar", |a| {
        a.stage() == Stage::Editable && a.session().is_some_and(|s| s.fingerprint.is_some())
    });
    t.warte("erster Render", |a| a.image_rect().is_some());
    t.ruhe();
    assert_eq!(t.past(), 0);
    (t, d)
}

impl T {
    fn wert(&self, id: &str) -> Option<String> {
        by_test_id(&self.h, id).accesskit_node().value()
    }

    fn label(&self, id: &str) -> Option<String> {
        by_test_id(&self.h, id).accesskit_node().label()
    }

    /// Text eines Text-Knotens (egui legt ihn bei `Label` als Wert ab).
    fn text(&self, id: &str) -> Option<String> {
        let n = by_test_id(&self.h, id);
        n.value().or_else(|| n.accesskit_node().label())
    }

    fn oben(&self, id: &str) -> f32 {
        by_test_id(&self.h, id).rect().top()
    }

    /// Klappt eine Sektion auf (Licht vorher zu, damit alles ohne Bildlauf
    /// passt).
    fn sektion_auf(&mut self, toggle: &str) {
        if self.da(&ids::slider(AdjustmentKey::Exposure)) {
            self.klick_id(ids::SECTION_LIGHT_TOGGLE);
        }
        self.klick_id(toggle);
    }

    /// Doppelklick bei 80 % der Spur. Vorher 0,4 s egui-Zeit ohne Klick:
    /// sonst zaehlt egui einen Klick kurz davor (z. B. Sektionskopf) als
    /// ersten eines Dreifachklicks (`click_count` prueft beim dritten den
    /// Abstand nicht).
    fn doppelklick_id(&mut self, id: &str) {
        for _ in 0..24 {
            self.step();
        }
        let r = by_test_id(&self.h, id).rect();
        let p = pos2(r.left() + r.width() * 0.8, r.center().y);
        self.zeiger(p);
        self.knopf(p, true);
        self.knopf(p, false);
        self.knopf(p, true);
        self.knopf(p, false);
        self.step();
    }

    fn masken(&self) -> usize {
        self.h.state().state().masks.len()
    }

    fn gewaehlt(&self) -> Option<MaskKind> {
        self.h.state().state().selected_mask().map(|m| m.kind())
    }
}

#[test]
fn acht_panels_reihenfolge() {
    let (mut t, _d) = bearbeitbar("sb-acht");
    let ids_: Vec<String> =
        t.h.state()
            .panel_cache()
            .descs()
            .map(|d| d.id.clone())
            .collect();
    assert_eq!(ids_, panel_id::ALL);
    for id in panel_id::ALL {
        let v = t.h.state().panel_cache().section(id).unwrap();
        let bare = id == panel_id::MASKS_LOCAL;
        assert_eq!(v.chrome == SectionChrome::Bare, bare, "{id}");
        assert_eq!(v.shown, !bare, "{id} ohne Auswahl");
    }
    // Gezeichnete Reihenfolge mit Maske, Auswahl und offenen Sektionen.
    t.app().add_mask(MaskKind::Linear);
    t.klick_id(ids::SECTION_LIGHT_TOGGLE);
    t.klick_id(ids::GEOMETRY_SECTION_TOGGLE);
    t.klick_id(ids::LENS_SECTION_TOGGLE);
    t.klick_id(ids::SECTION_DETAIL_TOGGLE);
    // Behaelter haben kein eigenes Rechteck: ihr erstes Element steht fuer sie.
    for id in [
        ids::MASK_LIST,
        ids::LOCAL_MASK_SECTION,
        ids::GEOMETRY_SECTION,
        ids::LENS_SECTION,
    ] {
        assert!(t.da(id), "{id}");
    }
    let lokal = ids::local_slider(MaskKind::Linear, Some(LocalAdjKey::Exposure));
    let zeile0 = ids::mask_list_item(0);
    let sharp = ids::slider(AdjustmentKey::Sharpness);
    let nr_farbe = ids::slider(AdjustmentKey::NoiseReductionColor);
    let folge = [
        ids::SECTION_COLOR_TOGGLE,
        zeile0.as_str(),
        lokal.as_str(),
        ids::SECTION_HSL_TOGGLE,
        ids::SECTION_CURVE_TOGGLE,
        ids::SECTION_DETAIL_TOGGLE,
        sharp.as_str(),
        nr_farbe.as_str(),
        ids::GEOMETRY_SECTION_TOGGLE,
        ids::ASPECT_SELECT,
        ids::LENS_SECTION_TOGGLE,
        ids::LENS_PROFILE_STATUS,
        ids::EDITOR_RESET_ALL,
    ];
    let y: Vec<f32> = folge.iter().map(|id| t.oben(id)).collect();
    for (w, id) in y.windows(2).zip(folge.windows(2)) {
        assert!(w[0] < w[1], "{} vor {}: {y:?}", id[0], id[1]);
    }
    assert_eq!(
        t.label(ids::GEOMETRY_SECTION_TOGGLE).as_deref(),
        Some(strings::SECTION_GEOMETRY)
    );
    assert_eq!(
        t.label(ids::LENS_SECTION_TOGGLE).as_deref(),
        Some(strings::SECTION_LENS)
    );
}

#[test]
fn lokal_panel_nur_mit_auswahl() {
    let d = TempDir::new("sb-lokal-auswahl");
    let pfad = d.join("settings.toml");
    jpeg(&d.join("a.jpg"));
    let p = pfad.clone();
    let mut t = app_mit(move |deps| {
        common::onboarding_fertig(&p);
        deps.settings_path = Some(p)
    });
    t.app().open(d.join("a.jpg"));
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);
    t.warte("erster Render", |a| a.image_rect().is_some());
    t.app().add_mask(MaskKind::Linear);
    t.step();
    t.step();
    assert!(t.da(ids::LOCAL_MASK_SECTION));
    assert!(t.h.query_all(by().label("Lokal · Verlauf")).count() > 0);
    t.app().select_mask(None);
    t.step();
    t.step();
    assert!(
        !t.da(ids::LOCAL_MASK_SECTION),
        "ohne Auswahl nicht gezeichnet"
    );
    assert!(!t.da(ids::RADIAL_MASK_SECTION));
    assert!(
        t.h.query(by().label("Lokal · Verlauf")).is_none(),
        "keine Ueberschrift"
    );
    assert!(!t.da(&ids::local_slider(
        MaskKind::Linear,
        Some(LocalAdjKey::Exposure)
    )));
    // Das Lokal-Panel hat keine Kopfzeile und keinen Eintrag.
    t.app().toggle_section(panel_id::MASKS_LOCAL);
    t.step();
    assert!(
        !t.h.state()
            .settings
            .sections
            .contains_key(panel_id::MASKS_LOCAL)
    );
    assert!(
        !t.h.state()
            .panel_cache()
            .section(panel_id::MASKS_LOCAL)
            .unwrap()
            .shown
    );
    t.app().settings_writer.flush_now().unwrap();
    let text = std::fs::read_to_string(&pfad).unwrap_or_default();
    assert!(!text.contains("masks.local"), "{text}");
}

#[test]
fn maskenliste_vor_lokal_auch_ohne_auswahl() {
    let (mut t, _d) = bearbeitbar("sb-liste-ohne");
    assert!(!t.da(ids::MASK_LIST), "ohne Masken keine Liste");
    t.app().add_mask(MaskKind::Linear);
    t.app().add_mask(MaskKind::Radial);
    t.app().select_mask(None);
    t.step();
    t.step();
    assert!(t.da(ids::MASK_LIST));
    assert!(!t.da(ids::LOCAL_MASK_SECTION));
    assert!(!t.da(ids::RADIAL_MASK_SECTION));
    let zeile = ids::mask_list_item(0);
    assert!(t.oben(ids::SECTION_COLOR_TOGGLE) < t.oben(&zeile));
    assert!(t.oben(&ids::mask_list_item(1)) < t.oben(ids::SECTION_HSL_TOGGLE));
}

#[test]
fn maskenliste_texte() {
    let (mut t, _d) = bearbeitbar("sb-liste-texte");
    t.app().add_mask(MaskKind::Linear);
    t.app().add_mask(MaskKind::Radial);
    t.step();
    t.step();
    assert_eq!(t.label(ids::MASK_LIST).as_deref(), Some("Masken (2)"));
    let zeile = |t: &T, i: usize| {
        let id = ids::mask_list_item(i);
        let n = by_test_id(&t.h, &id);
        let a = n.accesskit_node();
        (a.label(), a.toggled(), a.description())
    };
    use egui::accesskit::Toggled;
    assert_eq!(
        zeile(&t, 0),
        (
            Some("Verlauf 1".to_owned()),
            Some(Toggled::False),
            Some("linear".to_owned())
        )
    );
    assert_eq!(
        zeile(&t, 1),
        (
            Some("Radial 1".to_owned()),
            Some(Toggled::True),
            Some("radial".to_owned())
        )
    );
    assert_eq!(
        t.label(&ids::mask_list_delete(0)).as_deref(),
        Some("Verlauf 1 löschen")
    );
    assert_eq!(
        t.label(&ids::mask_list_delete(1)).as_deref(),
        Some("Radial 1 löschen")
    );
    // Zweiter Verlauf: Nummer je Art.
    t.app().add_mask(MaskKind::Linear);
    t.step();
    t.step();
    assert_eq!(zeile(&t, 2).0.as_deref(), Some("Verlauf 2"));
    assert_eq!(t.label(ids::MASK_LIST).as_deref(), Some("Masken (3)"));
}

#[test]
fn klick_auf_gewaehlte_bleibt_gewaehlt() {
    let (mut t, _d) = bearbeitbar("sb-liste-klick");
    t.app().add_mask(MaskKind::Linear);
    t.app().add_mask(MaskKind::Radial);
    t.step();
    assert_eq!(t.gewaehlt(), Some(MaskKind::Radial));
    t.klick_id(&ids::mask_list_item(1));
    assert_eq!(t.gewaehlt(), Some(MaskKind::Radial), "bleibt gewaehlt");
    t.klick_id(&ids::mask_list_item(0));
    assert_eq!(t.gewaehlt(), Some(MaskKind::Linear));
    t.step();
    assert!(t.da(ids::LOCAL_MASK_SECTION));
    t.ruhe();
    assert_eq!(t.past(), 1, "Auswahl ohne Verlauf (nur das Hinzufuegen)");
}

#[test]
fn loeschen_ueber_liste_angesagt() {
    let (mut t, _d) = bearbeitbar("sb-liste-loeschen");
    t.app().add_mask(MaskKind::Linear);
    t.app().add_mask(MaskKind::Radial);
    t.step();
    t.klick_id(&ids::mask_list_delete(1));
    assert_eq!(t.masken(), 1);
    assert_eq!(t.h.state().announcement(), "Radial 1 entfernt");
    t.step();
    assert_eq!(
        t.text(ids::EDITOR_ANNOUNCE).as_deref(),
        Some("Radial 1 entfernt")
    );
}

#[test]
fn undo_nach_loeschen_ohne_auswahl() {
    let (mut t, _d) = bearbeitbar("sb-liste-undo");
    t.app().add_mask(MaskKind::Radial);
    t.ruhe();
    assert!(t.da(ids::RADIAL_MASK_SECTION));
    t.klick_id(&ids::mask_list_delete(0));
    t.ruhe();
    assert_eq!(t.masken(), 0);
    assert!(!t.da(ids::MASK_LIST));
    t.app().undo();
    t.step();
    t.step();
    assert_eq!(t.masken(), 1, "Maske zurueck");
    assert_eq!(t.gewaehlt(), None, "Auswahl bleibt leer");
    assert!(t.da(ids::MASK_LIST));
    assert!(!t.da(ids::RADIAL_MASK_SECTION), "Lokal-Panel weg");
}

#[test]
fn lokal_regler_und_uebergang() {
    let (mut t, _d) = bearbeitbar("sb-lokal-regler");
    t.klick_id(ids::SECTION_LIGHT_TOGGLE);
    for (kind, sektion, reset, titel, knopf) in [
        (
            MaskKind::Linear,
            ids::LOCAL_MASK_SECTION,
            ids::EDITOR_RESET_MASK,
            "Lokal · Verlauf",
            strings::LOCAL_REMOVE_LINEAR,
        ),
        (
            MaskKind::Radial,
            ids::RADIAL_MASK_SECTION,
            ids::EDITOR_RESET_RADIAL,
            "Lokal · Radial",
            strings::LOCAL_REMOVE_RADIAL,
        ),
    ] {
        let id = t.app().add_mask(kind).unwrap();
        t.step();
        t.step();
        assert_eq!(t.label(sektion).as_deref(), Some(titel));
        let regler = |k| ids::local_slider(kind, k);
        for (k, label) in [
            (Some(LocalAdjKey::Exposure), strings::LOCAL_EXPOSURE),
            (Some(LocalAdjKey::Contrast), strings::LOCAL_CONTRAST),
            (Some(LocalAdjKey::Saturation), strings::LOCAL_SATURATION),
            (Some(LocalAdjKey::Temperature), strings::LOCAL_TEMPERATURE),
            (None, strings::LOCAL_FEATHER),
        ] {
            assert_eq!(
                t.label(&regler(k)).as_deref(),
                Some(label),
                "{kind:?} {k:?}"
            );
        }
        t.app()
            .set_mask_local_adjustment(&id, LocalAdjKey::Exposure, 0.5);
        t.app()
            .set_mask_local_adjustment(&id, LocalAdjKey::Contrast, 0.254);
        t.app().set_mask_feather(&id, 0.3);
        t.step();
        t.step();
        assert_eq!(
            t.wert(&regler(Some(LocalAdjKey::Exposure))).as_deref(),
            Some("0.50")
        );
        assert_eq!(
            t.wert(&regler(Some(LocalAdjKey::Contrast))).as_deref(),
            Some("25")
        );
        assert_eq!(t.wert(&regler(None)).as_deref(), Some("30"));
        let belichtung = regler(Some(LocalAdjKey::Exposure));
        let n = by_test_id(&t.h, &belichtung);
        assert_eq!(n.accesskit_node().numeric_value_step(), Some(0.05));
        assert_eq!(n.accesskit_node().min_numeric_value(), Some(-3.0));
        // Doppelklick: 0.
        t.doppelklick_id(&regler(Some(LocalAdjKey::Exposure)));
        t.doppelklick_id(&regler(None));
        let m = t.h.state().state().selected_mask().unwrap().clone();
        assert_eq!(m.local_adj.get(LocalAdjKey::Exposure), 0.0);
        assert_eq!(lumen::builtin_panels::mask_feather(&m.shape), 0.0);
        // Entfernen-Knopf.
        assert_eq!(t.label(reset).as_deref(), Some(knopf));
        t.klick_id(reset);
        assert!(
            t.h.state().state().masks.iter().all(|m| m.id != id),
            "{kind:?} entfernt"
        );
        t.step();
        assert!(!t.da(sektion));
    }
}

#[test]
fn begradigen_gradanzeige() {
    let (mut t, _d) = bearbeitbar("sb-begradigen");
    t.sektion_auf(ids::GEOMETRY_SECTION_TOGGLE);
    let grad = |g: f64| g * std::f64::consts::PI / 180.0;
    for (g, text) in [(2.5, "2.5°"), (-0.3, "-0.3°"), (0.0, "0°")] {
        t.app().set_straighten_angle(grad(g));
        t.step();
        t.step();
        assert_eq!(t.wert(ids::STRAIGHTEN_SLIDER).as_deref(), Some(text), "{g}");
    }
    assert_eq!(
        t.label(ids::STRAIGHTEN_SLIDER).as_deref(),
        Some(strings::STRAIGHTEN)
    );
    t.app().set_straighten_angle(grad(4.0));
    t.step();
    t.doppelklick_id(ids::STRAIGHTEN_SLIDER);
    assert_eq!(t.h.state().state().straighten_angle, 0.0, "Doppelklick 0");
    // Auto-Knopf: AccessKit-Label weicht vom Text ab.
    assert_eq!(
        t.label(ids::AUTO_STRAIGHTEN).as_deref(),
        Some(strings::AUTO_STRAIGHTEN_LABEL)
    );
}

#[test]
fn seitenverhaeltnis_combo() {
    let (mut t, _d) = bearbeitbar("sb-seitenverhaeltnis");
    t.app().set_crop_rect(CropRect {
        x0: 0.1,
        y0: 0.1,
        x1: 0.6,
        y1: 0.7,
    });
    t.ruhe();
    let past = t.past();
    let crop = t.h.state().state().crop_rect;
    t.sektion_auf(ids::GEOMETRY_SECTION_TOGGLE);
    let view = t.app().value(param::ASPECT);
    let namen: Vec<&str> = view.choices.unwrap().iter().map(|c| c.label).collect();
    assert_eq!(namen, ["Frei", "1:1", "3:2", "4:3", "16:9"]);
    assert_eq!(t.wert(ids::ASPECT_SELECT).as_deref(), Some("Frei"));
    assert_eq!(
        t.label(ids::ASPECT_SELECT).as_deref(),
        Some(strings::ASPECT_LABEL)
    );
    t.klick_id(ids::ASPECT_SELECT);
    t.step();
    t.klick_id(&ids::aspect_option(AspectRatio::Square));
    t.ruhe();
    assert_eq!(t.h.state().view_ui().aspect, AspectRatio::Square);
    assert_eq!(t.h.state().state().crop_rect, crop, "Rechteck bleibt");
    assert_eq!(t.past(), past, "kein Undo-Schritt");
    assert_eq!(t.wert(ids::ASPECT_SELECT).as_deref(), Some("1:1"));
}

#[test]
fn objektiv_status() {
    // Ohne Profil.
    let (mut t, _d) = bearbeitbar("sb-objektiv-kein");
    t.sektion_auf(ids::LENS_SECTION_TOGGLE);
    assert_eq!(
        t.text(ids::LENS_PROFILE_STATUS).as_deref(),
        Some("Kein Profil")
    );
    drop(t);

    // Profil aus der Datei (auto), danach ein Regler: manuell ueberschrieben.
    let (mut t, _d) = mit_datei("sb-objektiv-auto", |v| {
        v["lensProfileId"] = serde_json::json!("nikon-d7100-dx-wide");
        v["lensCorrection"] =
            serde_json::json!({"distortion": -0.7, "vignette": 0.3, "tcaR": 0, "tcaB": 0});
    });
    t.sektion_auf(ids::LENS_SECTION_TOGGLE);
    assert_eq!(
        t.text(ids::LENS_PROFILE_STATUS).as_deref(),
        Some("nikon-d7100-dx-wide (auto)")
    );
    t.fokus(ids::LENS_VIGNETTE_SLIDER);
    t.taste(egui::Key::ArrowRight, Modifiers::NONE);
    t.step();
    t.step();
    assert!(t.h.state().state().manual_lens_override);
    assert_eq!(
        t.text(ids::LENS_PROFILE_STATUS).as_deref(),
        Some("nikon-d7100-dx-wide (manuell überschrieben)")
    );
    drop(t);

    // Unbekannte ID: roh angezeigt, Korrektur gilt wie gespeichert.
    let (mut t, _d) = mit_datei("sb-objektiv-unbekannt", |v| {
        v["lensProfileId"] = serde_json::json!("unbekannt-xyz");
        v["lensCorrection"] =
            serde_json::json!({"distortion": -0.3, "vignette": 0.2, "tcaR": 0.1, "tcaB": 0});
    });
    t.sektion_auf(ids::LENS_SECTION_TOGGLE);
    assert_eq!(
        t.text(ids::LENS_PROFILE_STATUS).as_deref(),
        Some("unbekannt-xyz (auto)")
    );
    let letzter = t.fake.calls().last().cloned().unwrap();
    assert_eq!(letzter.params.geometry.lens.distortion, -0.3);
    assert_eq!(letzter.params.geometry.lens.vignette, 0.2);
    assert_eq!(letzter.params.geometry.lens.tca_r, 0.1);
}

#[test]
fn objektiv_wertetexte() {
    let (mut t, _d) = bearbeitbar("sb-objektiv-werte");
    t.sektion_auf(ids::LENS_SECTION_TOGGLE);
    for id in [
        ids::LENS_DISTORTION_SLIDER,
        ids::LENS_VIGNETTE_SLIDER,
        ids::LENS_TCA_R_SLIDER,
        ids::LENS_TCA_B_SLIDER,
    ] {
        assert_eq!(t.wert(id).as_deref(), Some("0 % (keine Korrektur)"), "{id}");
    }
    t.app()
        .set_lens_correction(lumen_core::editor::LensPartial {
            distortion: Some(-0.7),
            vignette: Some(0.3),
            tca_r: Some(0.25),
            tca_b: Some(-0.1),
        });
    t.step();
    t.step();
    assert_eq!(
        t.wert(ids::LENS_DISTORTION_SLIDER).as_deref(),
        Some("-70 % (Tonnenverzeichnung ausgleichen)")
    );
    assert_eq!(
        t.wert(ids::LENS_VIGNETTE_SLIDER).as_deref(),
        Some("+30 % (Ränder aufhellen)")
    );
    assert_eq!(
        t.wert(ids::LENS_TCA_R_SLIDER).as_deref(),
        Some("+25 % (Korrektur roter Saum)")
    );
    assert_eq!(
        t.wert(ids::LENS_TCA_B_SLIDER).as_deref(),
        Some("-10 % (Korrektur blauer Saum)")
    );
    for (id, label) in [
        (ids::LENS_DISTORTION_SLIDER, strings::LENS_DISTORTION),
        (ids::LENS_VIGNETTE_SLIDER, strings::LENS_VIGNETTE),
        (ids::LENS_TCA_R_SLIDER, strings::LENS_TCA_R),
        (ids::LENS_TCA_B_SLIDER, strings::LENS_TCA_B),
    ] {
        assert_eq!(t.label(id).as_deref(), Some(label));
    }
    // Sichtbare Anzeige round(v·100) (Web „Verzeichnung (-70)“).
    assert!(t.h.query(by().label("-70")).is_some());
    // CA-Tooltip als Beschreibung.
    assert_eq!(
        by_test_id(&t.h, ids::LENS_TCA_R_SLIDER)
            .accesskit_node()
            .description()
            .as_deref(),
        Some(strings::LENS_TCA_R_TOOLTIP)
    );
}

#[test]
fn geometrie_zuruecksetzen() {
    let (mut t, _d) = mit_datei("sb-geometrie-reset", |v| {
        v["lensProfileId"] = serde_json::json!("nikon-d7100-dx-wide");
        v["lensCorrection"] =
            serde_json::json!({"distortion": -0.7, "vignette": 0.3, "tcaR": 0, "tcaB": 0});
        v["crop"] = serde_json::json!({"x0": 0.1, "y0": 0.1, "x1": 0.7, "y1": 0.8});
        v["straightenAngle"] = serde_json::json!(0.05);
    });
    t.sektion_auf(ids::GEOMETRY_SECTION_TOGGLE);
    t.klick_id(ids::LENS_SECTION_TOGGLE);
    assert_eq!(
        t.text(ids::LENS_PROFILE_STATUS).as_deref(),
        Some("nikon-d7100-dx-wide (auto)")
    );
    t.klick_id(ids::EDITOR_RESET_GEOMETRY);
    t.ruhe();
    let pruefe = |t: &T| {
        let s = t.h.state().state();
        assert_eq!(s.crop_rect, CropRect::default());
        assert_eq!(s.straighten_angle, 0.0);
        assert_eq!(
            s.lens_correction,
            lumen_core::lens::LensCorrection::default()
        );
        assert_eq!(s.lens_profile_id, None);
        assert!(!s.manual_lens_override);
    };
    pruefe(&t);
    assert_eq!(t.past(), 1, "ein Schritt");
    assert_eq!(
        t.text(ids::LENS_PROFILE_STATUS).as_deref(),
        Some("Kein Profil")
    );
    // Die Automatik greift nicht erneut: weitere logic()-Frames aendern nichts.
    t.ruhe();
    t.ruhe();
    pruefe(&t);
    assert_eq!(t.past(), 1);
}

#[test]
fn sektionen_auf_zu_gespeichert() {
    let d = TempDir::new("sb-n4-sektionen");
    let pfad = d.join("settings.toml");
    let p = pfad.clone();
    let mut t = app_mit(move |deps| {
        common::onboarding_fertig(&p);
        deps.settings_path = Some(p)
    });
    t.step();
    // Standard zu.
    assert!(t.da(ids::GEOMETRY_SECTION_TOGGLE));
    assert!(t.da(ids::LENS_SECTION_TOGGLE));
    assert!(!t.da(ids::STRAIGHTEN_SLIDER));
    assert!(!t.da(ids::LENS_DISTORTION_SLIDER));
    assert_eq!(
        by_test_id(&t.h, ids::GEOMETRY_SECTION_TOGGLE)
            .accesskit_node()
            .data()
            .is_expanded(),
        Some(false)
    );
    t.klick_id(ids::SECTION_LIGHT_TOGGLE);
    t.klick_id(ids::GEOMETRY_SECTION_TOGGLE);
    t.klick_id(ids::LENS_SECTION_TOGGLE);
    let s = &t.h.state().settings.sections;
    assert_eq!(s.get(panel_id::GEOMETRY), Some(&true));
    assert_eq!(s.get(panel_id::LENS), Some(&true));
    assert!(t.da(ids::STRAIGHTEN_SLIDER));
    assert!(t.da(ids::LENS_DISTORTION_SLIDER));
    t.app().settings_writer.flush_now().unwrap();
    drop(t);
    let text = std::fs::read_to_string(&pfad).unwrap();
    assert!(text.contains("\"builtin.geometry\" = true"), "{text}");
    assert!(text.contains("\"builtin.lens\" = true"), "{text}");
    let p = pfad.clone();
    let mut t = app_mit(move |deps| {
        common::onboarding_fertig(&p);
        deps.settings_path = Some(p)
    });
    t.step();
    assert!(t.da(ids::STRAIGHTEN_SLIDER), "gespeichert offen");
    assert!(t.da(ids::LENS_DISTORTION_SLIDER));
    t.klick_id(ids::GEOMETRY_SECTION_TOGGLE);
    assert_eq!(
        t.h.state().settings.sections.get(panel_id::GEOMETRY),
        Some(&false)
    );
    assert!(!t.da(ids::STRAIGHTEN_SLIDER));
}

/// Zieht ueber den Regler `id` (10 Schritte zu 30 ms); liefert die
/// Render-Aufrufe waehrend des Ziehens und nach dem Loslassen.
fn ziehen_id(t: &mut T, id: &str) -> (Vec<RenderCall>, Vec<RenderCall>) {
    let r = by_test_id(&t.h, id).rect();
    let y = r.center().y;
    let x0 = r.left() + r.width() * 0.3;
    t.zeiger(pos2(x0, y));
    t.knopf(pos2(x0, y), true);
    let vor = t.fake.calls().len();
    for k in 1..=10 {
        t.uhr.advance(30);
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
fn regler_zug_nutzt_drag_proxy() {
    let (mut t, _d) = bearbeitbar("sb-n4-drag");
    t.app().add_mask(MaskKind::Radial);
    t.sektion_auf(ids::GEOMETRY_SECTION_TOGGLE);
    t.klick_id(ids::LENS_SECTION_TOGGLE);
    for id in [
        ids::STRAIGHTEN_SLIDER.to_owned(),
        ids::LENS_DISTORTION_SLIDER.to_owned(),
        ids::local_slider(MaskKind::Radial, Some(LocalAdjKey::Exposure)),
        ids::local_slider(MaskKind::Radial, None),
    ] {
        let (waehrend, nach) = ziehen_id(&mut t, &id);
        let ab_ziehen: Vec<Target> = waehrend
            .iter()
            .map(|c| c.target)
            .skip_while(|z| *z == Target::Full)
            .collect();
        assert!(!ab_ziehen.is_empty(), "{id}: kein Drag-Render {waehrend:?}");
        assert!(
            ab_ziehen.iter().all(|z| *z == Target::Drag),
            "{id}: waehrend des Ziehens nur Drag: {waehrend:?}"
        );
        assert_eq!(nach.last().map(|c| c.target), Some(Target::Full), "{id}");
        assert!(!t.h.state().drag_active(), "{id}: Drag-Proxy aus");
        t.ruhe();
    }
}

/// Haelt `key` am fokussierten Regler `id` (Druck, 8 Wiederholungen zu je
/// 30 ms, Loslassen), dann Uhr ueber die Entprellung; liefert die
/// Render-Ziele waehrend des Haltens und danach.
fn halten_id(t: &mut T, id: &str, key: egui::Key) -> (Vec<Target>, Vec<Target>) {
    t.fokus(id);
    let n0 = t.fake.calls().len();
    for k in 0..=8 {
        if k > 0 {
            t.uhr.advance(30);
        }
        t.schritt(|i| {
            i.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: k > 0,
                modifiers: Modifiers::NONE,
            })
        });
    }
    t.uhr.advance(30);
    t.schritt(|i| {
        i.events.push(Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
    });
    t.step();
    assert!(
        t.h.state().drag_active(),
        "{id}: Drag-Proxy nach dem Halten"
    );
    let n1 = t.fake.calls().len();
    let waehrend = t.fake.calls()[n0..n1].iter().map(|c| c.target).collect();
    t.uhr.advance(400);
    for _ in 0..3 {
        t.step();
    }
    let nach = t.fake.calls()[n1..].iter().map(|c| c.target).collect();
    (waehrend, nach)
}

#[test]
fn regler_tasten_masken_und_geometrie_nutzen_drag_proxy() {
    let (mut t, _d) = bearbeitbar("sb-n4-tasten-drag");
    t.app().add_mask(MaskKind::Radial);
    t.sektion_auf(ids::GEOMETRY_SECTION_TOGGLE);
    t.ruhe();
    for id in [
        ids::local_slider(MaskKind::Radial, Some(LocalAdjKey::Exposure)),
        ids::local_slider(MaskKind::Radial, None),
        ids::STRAIGHTEN_SLIDER.to_owned(),
    ] {
        let (waehrend, nach) = halten_id(&mut t, &id, egui::Key::ArrowRight);
        assert!(
            !waehrend.is_empty() && waehrend.iter().all(|z| *z == Target::Drag),
            "{id}: waehrend {waehrend:?}"
        );
        assert_eq!(nach, vec![Target::Full], "{id}: ein scharfer Render danach");
        assert!(!t.h.state().drag_active(), "{id}: Drag-Proxy aus");
        t.ruhe();
    }
}

// ----- N4 Task 17: Auto-Begradigen per Readback -----

use lumen::app::straighten_analysis_input;
use lumen::render::ReadbackRequest;
use lumen::render::fake::tilted_horizon;
use lumen_core::auto_straighten::{ANALYSIS_SIZE, analyze_straighten_angle, next_straighten_angle};
use lumen_core::editor::keys::cmd;
use lumen_gpu::ReadbackData;

/// Erwarteter Winkel nach „Auto“ bei Startwinkel `aktuell` (die
/// Rust-Funktionen, nicht der Browser, Spec „Begradigen“).
fn erwartet(aktuell: f64, d: &ReadbackData) -> Option<f64> {
    let r = analyze_straighten_angle(&straighten_analysis_input(d));
    next_straighten_angle(aktuell, r.as_ref())
}

fn grau(w: u32, h: u32) -> ReadbackData {
    ReadbackData {
        width: w,
        height: h,
        rgba: [90, 90, 90, 255].repeat((w * h) as usize),
    }
}

fn winkel(t: &T) -> f64 {
    t.h.state().state().straighten_angle
}

#[test]
fn analysepuffer_256() {
    for (w, h) in [(600, 400), (300, 900), (256, 256), (1, 1)] {
        let n = straighten_analysis_input(&grau(w, h)).len();
        assert_eq!(n, ANALYSIS_SIZE * ANALYSIS_SIZE * 4, "{w}x{h}");
    }
    assert_eq!(ANALYSIS_SIZE, 256);
    // Ein Horizont im gestauchten Puffer ist noch erkennbar.
    let d = tilted_horizon(600, 400, 3.0);
    assert!(analyze_straighten_angle(&straighten_analysis_input(&d)).is_some());
}

#[test]
fn auto_begradigen_wendet_an() {
    let (mut t, _d) = bearbeitbar("sb-auto-begradigen");
    let d = tilted_horizon(600, 400, 3.0);
    let soll = erwartet(0.0, &d).expect("Horizont erkannt");
    assert!(soll.abs() > 0.03, "etwa 3 Grad: {soll}");
    t.fake.script_readback(Ok(d));
    t.app().dispatch(cmd::GEOMETRY_AUTO_STRAIGHTEN).unwrap();
    t.ruhe();
    assert_eq!(
        t.fake.readback_requests(),
        [(Target::Full, ReadbackRequest::Whole)]
    );
    assert_eq!(winkel(&t), soll);
    assert_eq!(t.past(), 1, "ein Undo-Schritt");
    assert!(!t.h.state().auto_busy());
    t.app().undo();
    assert_eq!(winkel(&t), 0.0);
}

#[test]
fn auto_begradigen_schwelle() {
    // `confidence` ist mit Ergebnis nie < 0,25 (geglaetteter Peak >= 1,5/40
    // des Gewichts, mal 40/6); erreichbar ist nur „kein Ergebnis“. Die
    // Schwelle selbst pruefen die lumen-core-Tests.
    let (mut t, _d) = bearbeitbar("sb-auto-schwelle");
    let banner_vor = t.h.state().banners().to_vec();
    let d = grau(600, 400);
    assert_eq!(erwartet(0.0, &d), None);
    t.fake.script_readback(Ok(d));
    t.app().dispatch(cmd::GEOMETRY_AUTO_STRAIGHTEN).unwrap();
    t.ruhe();
    assert_eq!(t.fake.readback_requests().len(), 1);
    assert_eq!(winkel(&t), 0.0);
    assert_eq!(t.past(), 0);
    assert_eq!(t.h.state().announcement(), strings::STRAIGHTEN_NO_RESULT);
    assert_eq!(t.h.state().banners(), banner_vor, "keine sichtbare Meldung");
    t.step();
    let n = by_test_id(&t.h, ids::EDITOR_ANNOUNCE);
    assert_eq!(
        n.accesskit_node().value().as_deref(),
        Some(strings::STRAIGHTEN_NO_RESULT)
    );
}

#[test]
fn auto_begradigen_verworfen_nach_aenderung() {
    let (mut t, _d) = bearbeitbar("sb-auto-verworfen");
    t.app().dispatch(cmd::GEOMETRY_AUTO_STRAIGHTEN).unwrap();
    t.step();
    t.step();
    assert_eq!(t.fake.readback_requests().len(), 1);
    // Zwischen Anforderung und Ergebnis aendert der Nutzer den Winkel.
    t.app().set_straighten_angle(0.05);
    t.ruhe();
    assert_eq!(t.past(), 1);
    t.fake.script_readback(Ok(tilted_horizon(600, 400, 3.0)));
    t.ruhe();
    assert_eq!(winkel(&t), 0.05, "Ergebnis verworfen");
    assert_eq!(t.past(), 1);
    assert!(!t.h.state().auto_busy());
    assert!(t.h.state().announcement().is_empty());
}

#[test]
fn auto_knopf_waehrend_readback_aus() {
    let (mut t, _d) = bearbeitbar("sb-auto-knopf");
    t.sektion_auf(ids::GEOMETRY_SECTION_TOGGLE);
    assert!(!t.deaktiviert(ids::AUTO_STRAIGHTEN));
    t.klick_id(ids::AUTO_STRAIGHTEN);
    t.step();
    t.step();
    assert_eq!(
        t.fake.readback_requests(),
        [(Target::Full, ReadbackRequest::Whole)]
    );
    assert!(t.deaktiviert(ids::AUTO_STRAIGHTEN));
    // Zweiter Klick und Befehl zaehlen nicht.
    t.klick_id(ids::AUTO_STRAIGHTEN);
    t.app().dispatch(cmd::GEOMETRY_AUTO_STRAIGHTEN);
    t.step();
    assert_eq!(t.fake.readback_requests().len(), 1, "zweiter Klick zaehlt");
    let d = tilted_horizon(600, 400, 3.0);
    let soll = erwartet(0.0, &d).unwrap();
    t.fake.script_readback(Ok(d));
    t.step();
    t.step();
    assert!(!t.deaktiviert(ids::AUTO_STRAIGHTEN));
    assert_eq!(winkel(&t), soll);
}

#[test]
fn auto_begradigen_mit_bypass_rendert_zuerst() {
    let (mut t, _d) = bearbeitbar("sb-auto-bypass");
    t.app().set_bypass(true);
    t.step();
    let n0 = t.fake.calls().len();
    assert!(t.fake.calls()[n0 - 1].params.bypass);
    t.app().dispatch(cmd::GEOMETRY_AUTO_STRAIGHTEN).unwrap();
    t.step();
    let neu = t.fake.calls()[n0..].to_vec();
    assert_eq!(t.fake.readback_requests().len(), 1);
    assert_eq!(neu.len(), 1, "{neu:?}");
    assert_eq!(neu[0].target, Target::Full);
    assert!(!neu[0].params.bypass, "Readback liest Bypass");
    t.step();
    assert!(t.fake.calls().last().unwrap().params.bypass);
}

#[test]
fn auto_begradigen_readback_fehler() {
    let (mut t, _d) = bearbeitbar("sb-auto-fehler");
    let banner_vor = t.h.state().banners().to_vec();
    t.fake
        .script_readback(Err(lumen::render::RenderError::new("kaputt")));
    t.app().dispatch(cmd::GEOMETRY_AUTO_STRAIGHTEN).unwrap();
    t.ruhe();
    assert_eq!(t.fake.readback_requests().len(), 1);
    assert_eq!(winkel(&t), 0.0);
    assert_eq!(t.past(), 0);
    assert_eq!(t.h.state().banners(), banner_vor, "kein Banner");
    assert!(!t.h.state().auto_busy());
    assert_eq!(
        t.h.state().stderr_lines(),
        [format!(
            "{}kaputt",
            strings::AUTO_STRAIGHTEN_READBACK_FAILED_PREFIX
        )]
    );
}

// ----- N5 Task 10: Panel Detail, Lichter retten -----

impl T {
    /// Entprellung des Autosave ablaufen lassen und warten, bis nichts mehr
    /// offen ist.
    fn speichern(&mut self, p: &Path) {
        self.uhr.advance(1_300);
        let p = p.to_path_buf();
        self.warte("gespeichert", |a| {
            a.autosave().get(&p).is_none_or(|e| !e.has_pending_work())
        });
    }

    fn regler(&self, k: AdjustmentKey) -> f64 {
        self.h.state().state().adjustments.get(k)
    }
}

/// Aufklappen; Luminanz mit App-Text, Detail aus ohne Luminanz (Wert 50),
/// Luminanz 0,3 -> Detail aktiv, Taste auf 80, Doppelklick zurueck auf 50,
/// Undo/Redo, Autosave schreibt die Desktop-Felder.
#[test]
fn detail_panel_regler() {
    let (mut t, d) = bearbeitbar("sb-detail");
    let foto = d.join("a.jpg");
    t.warte("Fingerabdruck", |a| {
        a.session().is_some_and(|s| s.fingerprint.is_some())
    });
    t.sektion_auf(ids::SECTION_DETAIL_TOGGLE);
    let nr = ids::slider(AdjustmentKey::NoiseReduction);
    let detail = ids::slider(AdjustmentKey::NoiseReductionDetail);
    let farbe = ids::slider(AdjustmentKey::NoiseReductionColor);
    assert_eq!(t.label(&nr).as_deref(), Some(strings::NR_LUMA));
    assert_eq!(
        t.label(&detail).as_deref(),
        Some(AdjustmentKey::NoiseReductionDetail.definition().label)
    );
    assert_eq!(
        t.label(&farbe).as_deref(),
        Some(AdjustmentKey::NoiseReductionColor.definition().label)
    );
    assert!(t.deaktiviert(&detail), "Detail aus ohne Luminanz");
    assert!(!t.deaktiviert(&farbe), "Farbe immer aktiv");
    assert_eq!(
        t.text(&ids::slider_value(AdjustmentKey::NoiseReductionDetail))
            .as_deref(),
        Some("50")
    );

    t.app()
        .set("noiseReduction", 0.3, lumen::ui::panels::Gesture::Press);
    t.ruhe();
    assert_eq!(t.past(), 1);
    assert!(!t.deaktiviert(&detail), "Detail aktiv mit Luminanz");
    t.fokus(&detail);
    for _ in 0..3 {
        t.taste(egui::Key::ArrowRight, Modifiers::SHIFT);
    }
    t.ruhe();
    assert!(
        (t.regler(AdjustmentKey::NoiseReductionDetail) - 0.8).abs() < 1e-9,
        "{}",
        t.regler(AdjustmentKey::NoiseReductionDetail)
    );
    assert_eq!(
        t.text(&ids::slider_value(AdjustmentKey::NoiseReductionDetail))
            .as_deref(),
        Some("80")
    );
    let nach_taste = t.past();
    t.doppelklick_id(&detail);
    t.ruhe();
    assert_eq!(t.regler(AdjustmentKey::NoiseReductionDetail), 0.5);
    assert_eq!(t.past(), nach_taste + 1, "Doppelklick ein Schritt");
    t.app()
        .dispatch(lumen_core::editor::keys::cmd::EDIT_UNDO)
        .unwrap();
    t.step();
    assert!((t.regler(AdjustmentKey::NoiseReductionDetail) - 0.8).abs() < 1e-9);
    t.app()
        .dispatch(lumen_core::editor::keys::cmd::EDIT_REDO)
        .unwrap();
    t.step();
    assert_eq!(t.regler(AdjustmentKey::NoiseReductionDetail), 0.5);

    // Farbe aendern: die Begleitdatei traegt die Desktop-Felder.
    t.app().set(
        "noiseReductionColor",
        0.4,
        lumen::ui::panels::Gesture::Press,
    );
    t.ruhe();
    t.speichern(&foto);
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(lumen_sidecar::beside_path(&foto)).unwrap()).unwrap();
    let adj = &v["editState"]["adjustments"];
    assert_eq!(adj["noiseReductionColor"].as_f64(), Some(0.4), "{adj}");
    assert_eq!(adj["noiseReductionDetail"].as_f64(), Some(0.5), "{adj}");
    assert_eq!(adj["noiseReduction"].as_f64(), Some(0.3), "{adj}");
}

/// Gehaltene Pfeiltaste an `slider-noiseReduction`: Entrauschen-Ziehbild,
/// 250 ms nach der letzten Taste ein scharfer Render (ergaenzt den
/// Host-Test `regler_tasten_entrauschen_nutzen_drag_proxy`).
#[test]
fn entrauschen_tasten_ueber_slider() {
    let (mut t, _d) = bearbeitbar("sb-entrauschen-tasten");
    t.sektion_auf(ids::SECTION_DETAIL_TOGGLE);
    t.ruhe();
    for k in [
        AdjustmentKey::NoiseReduction,
        AdjustmentKey::NoiseReductionColor,
    ] {
        let id = ids::slider(k);
        t.fokus(&id);
        let n0 = t.fake.calls().len();
        for i in 0..=8 {
            if i > 0 {
                t.uhr.advance(30);
            }
            t.schritt(|r| {
                r.events.push(Event::Key {
                    key: egui::Key::ArrowRight,
                    physical_key: None,
                    pressed: true,
                    repeat: i > 0,
                    modifiers: Modifiers::NONE,
                })
            });
        }
        t.schritt(|r| {
            r.events.push(Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
        });
        assert!(t.h.state().drag_active(), "{id}: Ziehbild nach dem Halten");
        let n1 = t.fake.calls().len();
        let waehrend: Vec<Target> = t.fake.calls()[n0..n1].iter().map(|c| c.target).collect();
        assert!(
            !waehrend.is_empty() && waehrend.iter().all(|z| *z == Target::DenoiseDrag),
            "{id}: waehrend {waehrend:?}"
        );
        assert!(t.regler(k) > 0.0, "{id}: Wert");
        // Vor Ablauf der 250 ms noch kein scharfer Render.
        t.uhr.advance(200);
        t.step();
        assert!(
            t.fake.calls()[n1..]
                .iter()
                .all(|c| c.target != Target::Full),
            "{id}: zu frueh scharf"
        );
        t.uhr.advance(60);
        for _ in 0..3 {
            t.step();
        }
        let nach: Vec<Target> = t.fake.calls()[n1..].iter().map(|c| c.target).collect();
        assert_eq!(
            nach.iter().filter(|z| **z == Target::Full).count(),
            1,
            "{id}: ein scharfer Render danach {nach:?}"
        );
        assert_eq!(nach.last(), Some(&Target::Full), "{id}: {nach:?}");
        assert!(!t.h.state().drag_active(), "{id}: Ziehbild aus");
        t.ruhe();
    }
}

/// Begleitdatei im N4-Format (ohne die zwei Desktop-Felder, mit erkennbaren
/// Werten): sie wird angewandt (nicht ignoriert, nicht defekt); Oeffnen mit
/// Beenden bzw. Bildwechsel ohne Aenderung lassen sie bytegleich, mtime
/// unveraendert, ohne `.bak`; nach einer Aenderung an der Belichtung traegt
/// sie beide Felder und behaelt die Schaerfe der Datei (Abnahmepunkt 8).
#[test]
fn n4_begleitdatei_bleibt_bis_aenderung() {
    let d = TempDir::new("sb-n4-begleit");
    let foto = d.join("a.jpg");
    jpeg(&foto);
    jpeg(&d.join("b.jpg"));
    // Erkennbare Werte: beweisen, dass die N4-Datei gelesen und angewandt
    // (nicht ignoriert oder als defekt verworfen) wird.
    begleitdatei_mit(&foto, |v| {
        v["adjustments"]["exposure"] = serde_json::json!(0.7);
        v["adjustments"]["sharpness"] = serde_json::json!(0.4);
    });
    let pfad = lumen_sidecar::beside_path(&foto);
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&pfad).unwrap()).unwrap();
    let adj = v["editState"]["adjustments"].as_object_mut().unwrap();
    assert!(adj.remove("noiseReductionColor").is_some());
    assert!(adj.remove("noiseReductionDetail").is_some());
    std::fs::write(&pfad, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    let vorher = std::fs::read(&pfad).unwrap();
    let mtime = std::fs::metadata(&pfad).unwrap().modified().unwrap();
    let kein_bak = || {
        let baks: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".bak"))
            .collect();
        assert!(baks.is_empty(), "Sicherung angelegt: {baks:?}");
    };
    let unveraendert = |was: &str| {
        assert_eq!(std::fs::read(&pfad).unwrap(), vorher, "bytegleich ({was})");
        assert_eq!(
            std::fs::metadata(&pfad).unwrap().modified().unwrap(),
            mtime,
            "mtime ({was})"
        );
    };
    let oeffne = |t: &mut T| {
        t.app().open(foto.clone());
        t.warte("bearbeitbar", |a| {
            a.stage() == Stage::Editable && a.session().is_some_and(|s| s.fingerprint.is_some())
        });
        t.warte("Ordnerliste", |a| a.position_text().ends_with("1 von 2"));
        t.ruhe();
        assert_eq!(t.past(), 0);
        assert_eq!(t.regler(AdjustmentKey::Exposure), 0.7);
        assert_eq!(t.regler(AdjustmentKey::Sharpness), 0.4);
        assert_eq!(t.regler(AdjustmentKey::NoiseReductionColor), 0.0);
        assert_eq!(t.regler(AdjustmentKey::NoiseReductionDetail), 0.5);
    };

    // Oeffnen und Beenden ohne Aenderung: das letzte Netz schreibt nichts.
    {
        let mut t = app();
        oeffne(&mut t);
        t.uhr.advance(2_000);
        t.ruhe();
        let fehler = t.app().exit_sync();
        assert!(fehler.is_empty(), "{fehler:?}");
    }
    unveraendert("nach Beenden");
    kein_bak();

    // Oeffnen und Bild wechseln ohne Aenderung.
    let mut t = app();
    oeffne(&mut t);
    t.uhr.advance(2_000);
    t.ruhe();
    t.app().navigate(lumen::folder::NavDir::Next, false);
    t.warte("b offen", |a| {
        a.stage() == Stage::Editable && a.session().is_some_and(|s| s.path.ends_with("b.jpg"))
    });
    t.uhr.advance(2_000);
    t.ruhe();
    unveraendert("nach Bildwechsel");
    kein_bak();

    t.app().navigate(lumen::folder::NavDir::Prev, false);
    t.warte("a wieder offen", |a| {
        a.stage() == Stage::Editable
            && a.session()
                .is_some_and(|s| s.path == foto && s.fingerprint.is_some())
    });
    assert_eq!(t.regler(AdjustmentKey::Exposure), 0.7);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.ruhe();
    t.speichern(&foto);
    // Gueltige N4-Datei wird ersetzt, nicht als defekt gesichert.
    kein_bak();
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&pfad).unwrap()).unwrap();
    let adj = &v["editState"]["adjustments"];
    assert_eq!(adj["exposure"].as_f64(), Some(0.3), "{adj}");
    assert_eq!(adj["sharpness"].as_f64(), Some(0.4), "{adj}");
    assert_eq!(adj["noiseReductionColor"].as_f64(), Some(0.0), "{adj}");
    assert_eq!(adj["noiseReductionDetail"].as_f64(), Some(0.5), "{adj}");
}

/// APPEDITOR-6: Winkel seit der Anforderung geaendert: das Ergebnis wird
/// verworfen (kein weiterer Undo-Schritt).
#[test]
fn auto_begradigen_nach_winkelaenderung_verworfen() {
    let (mut t, _d) = bearbeitbar("sb-auto-veraltet");
    t.app().dispatch(cmd::GEOMETRY_AUTO_STRAIGHTEN).unwrap();
    t.step();
    t.step();
    assert_eq!(t.fake.readback_requests().len(), 1);
    t.app().set_straighten_angle(0.02);
    // Verlaufsschritt der Handaenderung abwarten (entprellt).
    t.ruhe();
    assert!(t.h.state().auto_busy(), "Readback laeuft noch");
    let p = t.past();
    t.fake.script_readback(Ok(tilted_horizon(600, 400, 3.0)));
    t.ruhe();
    assert_eq!(winkel(&t), 0.02);
    assert_eq!(t.past(), p, "kein weiterer Undo-Schritt");
}

/// APPEDITOR-6: Bildwechsel zwischen Anforderung und Ergebnis: der Winkel
/// des neuen Bildes bleibt.
#[test]
fn auto_begradigen_nach_bildwechsel_verworfen() {
    let (mut t, d) = bearbeitbar("sb-auto-wechsel");
    t.app().dispatch(cmd::GEOMETRY_AUTO_STRAIGHTEN).unwrap();
    t.step();
    t.step();
    assert_eq!(t.fake.readback_requests().len(), 1);
    let b = d.join("b.jpg");
    t.app().open(b.clone());
    t.warte("b bearbeitbar", move |a| {
        a.stage() == Stage::Editable && a.session().is_some_and(|s| s.path == b)
    });
    t.fake.script_readback(Ok(tilted_horizon(600, 400, 3.0)));
    t.ruhe();
    assert_eq!(winkel(&t), 0.0);
    assert_eq!(t.past(), 0);
}
