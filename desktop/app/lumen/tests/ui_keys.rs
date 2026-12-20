//! Tastenkuerzel vor egui, Esc-Reihenfolge, Hilfe- und Ueber-Dialog
//! (Task 19, Spec „Tastenbelegung“, „Barrierefreiheit“) ueber
//! `LumenApp<FakeRenderer>` in kittest. Jede Taste laeuft ueber
//! `common::step_with_hook` (Ruling 16), also durch `raw_input_hook` wie in
//! eframe.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::library::{Aufbau, L, bibliothek, bibliothek_mit};
use common::{TempDir, by_test_id, query_by_test_id, step_with_hook};
use egui::{Event, Key, Modifiers, Pos2, RawInput, vec2};
use egui_kittest::kittest::{AccessKitNode, NodeT, Queryable, by};
use egui_kittest::{Harness, Node};
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::{FakeHandle, FakeRenderer, Target};
use lumen::session::Stage;
use lumen::strings;
use lumen::ui::{Menu, ids};
use lumen_catalog::ImageId;
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::editor::keys::{
    LIBRARY_HELP_WEB, Scope, cmd, compare_help_rows, library_help_rows, shortcut_table,
};
use lumen_core::library::meta::ImageFlag;
use lumen_core::library::view_prefs::LibraryView;

type App = LumenApp<FakeRenderer>;

/// Strg wie unter Linux von egui-winit gemeldet (`ctrl` und `command`).
const STRG: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(400, 300, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

fn ordner(name: &str, dateien: &[&str]) -> TempDir {
    let d = TempDir::new(&format!("keys-{name}"));
    for f in dateien {
        jpeg(&d.join(f));
    }
    d
}

struct T {
    h: Harness<'static, App>,
    uhr: Arc<FakeClock>,
    fake: FakeHandle,
}

fn app_mit(f: impl FnOnce(&mut AppDeps<FakeRenderer>)) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let u = uhr.clone();
    let mut fake = None;
    let h = Harness::builder()
        .with_size(vec2(1420.0, 1400.0))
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
        uhr,
        fake: fake.unwrap(),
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

    fn a(&self) -> &App {
        self.h.state()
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

    fn warte_offen(&mut self, p: &Path) {
        let p = p.to_path_buf();
        self.warte("bearbeitbar", move |a| {
            a.stage() == Stage::Editable && a.session().is_some_and(|s| s.path == p)
        });
        self.step();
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

    /// Ein Tastenereignis (gedrueckt/losgelassen, Wiederholung).
    fn ereignis(&mut self, key: Key, mods: Modifiers, pressed: bool, repeat: bool) {
        self.schritt(|i| {
            i.events.push(Event::ModifiersChanged(mods));
            i.events.push(Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat,
                modifiers: mods,
            });
        });
    }

    /// Druecken und Loslassen.
    fn taste(&mut self, key: Key, mods: Modifiers) {
        self.ereignis(key, mods, true, false);
        self.ereignis(key, mods, false, false);
        self.schritt(|i| i.events.push(Event::ModifiersChanged(Modifiers::NONE)));
    }

    /// Fokus per AccessKit; egui setzt Sperrfilter und Regler-Merker im
    /// Frame mit Fokus, die Tasten lesen den Fokus des vorigen Frames.
    fn fokus(&mut self, id: &str) {
        by_test_id(&self.h, id).focus();
        self.step();
        self.step();
    }

    fn fokussiert(&self, id: &str) -> bool {
        by_test_id(&self.h, id).is_focused()
    }

    /// Test-ID des fokussierten Knotens (falls er eine hat).
    fn fokus_id(&self) -> Option<String> {
        self.h
            .query(by().predicate(|n| n.is_focused()))
            .and_then(|n| n.accesskit_node().author_id().map(str::to_owned))
    }

    fn klick_id(&mut self, id: &str) {
        let p = by_test_id(&self.h, id).rect().center();
        self.klick(p);
    }

    fn klick(&mut self, p: Pos2) {
        self.schritt(|i| i.events.push(Event::PointerMoved(p)));
        for pressed in [true, false] {
            self.schritt(|i| {
                i.events.push(Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                })
            });
        }
        self.step();
    }

    fn belichtung(&self) -> f64 {
        self.a().state().adjustments.exposure
    }

    fn anzahl(&self, c: &str) -> usize {
        self.a().dispatch_log().iter().filter(|x| **x == c).count()
    }

    fn bypass(&self) -> bool {
        self.a().state().bypass
    }
}

/// Bild `a.jpg` eines Ordners offen und bearbeitbar, Ordnerliste da.
fn bearbeitbar_in(name: &str, dateien: &[&str]) -> (T, TempDir) {
    let d = ordner(name, dateien);
    let mut t = app();
    t.app().open(d.join(dateien[0]));
    t.warte_offen(&d.join(dateien[0]));
    let n = dateien.len();
    t.warte("Ordnerliste", move |a| {
        a.position_text()
            .ends_with(&format!("{}{n}", strings::POSITION_OF))
    });
    t.ruhe();
    (t, d)
}

fn bearbeitbar(name: &str) -> (T, TempDir) {
    bearbeitbar_in(name, &["a.jpg", "b.jpg"])
}

/// Text eines Knotens: Labels tragen ihn als Wert, Knoepfe als Label.
fn text(n: &Node<'_>) -> String {
    n.value()
        .or_else(|| n.accesskit_node().label())
        .unwrap_or_default()
}

/// Text eines AccessKit-Knotens (Wert, sonst Label).
fn knoten_text(k: &AccessKitNode<'_>) -> String {
    k.value().or_else(|| k.label()).unwrap_or_default()
}

fn hat_text(n: &Node<'_>, s: &str) -> bool {
    n.query_all(by().predicate(move |k| knoten_text(k) == s))
        .next()
        .is_some()
}

fn enthaelt_text(n: &Node<'_>, s: &str) -> bool {
    n.query_all(by().predicate(move |k| knoten_text(k).contains(s)))
        .next()
        .is_some()
}

// ----- Tests -----

#[test]
fn strg_null_setzt_ansicht_zurueck() {
    let (mut t, _d) = bearbeitbar("strg-null");
    t.app().view_ui_mut().view.zoom = 2.0;
    t.app().view_ui_mut().view.pan = [10.0, -5.0];
    t.step();
    t.taste(Key::Num0, STRG);
    assert_eq!(t.a().view_ui().view.zoom, 1.0);
    assert_eq!(t.a().view_ui().view.pan, [0.0, 0.0]);
    assert_eq!(t.anzahl(cmd::VIEW_RESET), 1);
    assert_eq!(t.anzahl(cmd::EDIT_RESET_ALL), 0, "nicht die Einzeltaste 0");
    assert_eq!(t.h.ctx.zoom_factor(), 1.0, "kein UI-Zoom von egui");
}

#[test]
fn pfeil_bei_knopf_fokus_blaettert_ohne_fokuswandern() {
    let (mut t, d) = bearbeitbar_in("pfeil-knopf", &["a.jpg", "b.jpg", "c.jpg"]);
    // `editor-undo` ist nach dem Bildwechsel aus (leerer Verlauf), und egui
    // nimmt einem deaktivierten Widget den Fokus; darum der immer aktive
    // Hilfe-Knopf und ein Sektionskopf.
    t.fokus(ids::EDITOR_HELP);
    assert!(t.fokussiert(ids::EDITOR_HELP));
    t.taste(Key::ArrowRight, Modifiers::NONE);
    t.warte_offen(&d.join("b.jpg"));
    t.taste(Key::ArrowRight, Modifiers::NONE);
    t.warte_offen(&d.join("c.jpg"));
    assert_eq!(t.anzahl(cmd::NAV_NEXT), 2);
    assert_eq!(
        t.fokus_id().as_deref(),
        Some(ids::EDITOR_HELP),
        "Fokus bleibt auf dem Knopf"
    );
    t.fokus(ids::SECTION_LIGHT_TOGGLE);
    t.taste(Key::ArrowLeft, Modifiers::NONE);
    t.warte_offen(&d.join("b.jpg"));
    assert_eq!(
        t.fokus_id().as_deref(),
        Some(ids::SECTION_LIGHT_TOGGLE),
        "Fokus bleibt auf dem Sektionskopf"
    );
}

#[test]
fn esc_bei_regler_fokus_laesst_fokus() {
    let (mut t, _d) = bearbeitbar("esc-regler");
    let id = ids::slider(AdjustmentKey::Exposure);
    t.fokus(&id);
    assert!(t.fokussiert(&id));
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(
        t.fokussiert(&id),
        "Esc ohne Wirkung loescht den Fokus nicht"
    );
    assert_eq!(t.anzahl(cmd::ESCAPE), 0);
}

#[test]
fn backslash_bei_balken_fokus_gesperrt() {
    let (mut t, _d) = bearbeitbar("backslash-balken");
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.step();
    t.step();
    t.fokus(ids::COMPARE_BAR);
    assert!(t.fokussiert(ids::COMPARE_BAR));
    t.ereignis(Key::Backslash, Modifiers::NONE, true, false);
    assert!(!t.bypass(), "Einzeltaste bei Balken-Fokus gesperrt");
    t.ereignis(Key::Backslash, Modifiers::NONE, false, false);
    assert_eq!(t.anzahl(cmd::VIEW_BYPASS_ON), 0);
}

#[test]
fn null_bei_regler_fokus_gesperrt() {
    let (mut t, _d) = bearbeitbar("null-regler");
    t.app().set_adjustment(AdjustmentKey::Contrast, 0.5);
    t.ruhe();
    assert_eq!(t.a().state().adjustments.contrast, 0.5);
    let id = ids::slider(AdjustmentKey::Exposure);
    t.fokus(&id);
    t.taste(Key::Num0, Modifiers::NONE);
    assert_eq!(t.a().state().adjustments.contrast, 0.5);
    assert_eq!(t.anzahl(cmd::EDIT_RESET_ALL), 0);
    // Ohne Regler-Fokus setzt `0` alles zurueck.
    t.fokus(ids::EDITOR_HELP);
    t.taste(Key::Num0, Modifiers::NONE);
    assert_eq!(t.a().state().adjustments.contrast, 0.0);
}

#[test]
fn strg_z_bei_regler_fokus_geht() {
    let (mut t, _d) = bearbeitbar("strg-z-regler");
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.ruhe();
    let id = ids::slider(AdjustmentKey::Exposure);
    t.fokus(&id);
    t.taste(Key::Z, STRG);
    assert_eq!(t.belichtung(), 0.0);
    assert!(t.fokussiert(&id));
    t.taste(Key::Z, STRG | Modifiers::SHIFT);
    assert_eq!(t.belichtung(), 0.5, "Strg+Umschalt+Z");
    t.taste(Key::Z, STRG);
    t.taste(Key::Y, STRG);
    assert_eq!(t.belichtung(), 0.5, "Strg+Y");
}

#[test]
fn backslash_halten_loslassen() {
    let (mut t, _d) = bearbeitbar("backslash-halten");
    let n0 = t.fake.calls().len();
    t.ereignis(Key::Backslash, Modifiers::NONE, true, false);
    assert!(t.bypass());
    t.step();
    let calls = t.fake.calls();
    let neu = &calls[n0..];
    assert!(
        neu.iter()
            .any(|c| c.target == Target::Full && c.params.bypass),
        "mit Bypass gerendert: {neu:?}"
    );
    // Wiederholung loest nicht erneut aus.
    t.ereignis(Key::Backslash, Modifiers::NONE, true, true);
    assert_eq!(t.anzahl(cmd::VIEW_BYPASS_ON), 1);
    // AltGr+ss (Strg+Alt) loslassen: Modifikatoren egal.
    t.ereignis(Key::Backslash, STRG | Modifiers::ALT, false, false);
    assert!(!t.bypass());
    t.step();
    let letzter = t.fake.calls().last().cloned().unwrap();
    assert!(!letzter.params.bypass, "wieder ohne Bypass gerendert");
}

#[test]
fn fokusverlust_loest_bypass() {
    let (mut t, _d) = bearbeitbar("fokusverlust");
    t.ereignis(Key::Backslash, Modifiers::NONE, true, false);
    assert!(t.bypass());
    t.schritt(|i| i.events.push(Event::WindowFocused(false)));
    assert!(!t.bypass());
    assert!(t.anzahl(cmd::VIEW_BYPASS_OFF) >= 1);
}

#[test]
fn esc_reihenfolge_ui() {
    let (mut t, _d) = bearbeitbar("esc-reihenfolge");
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    t.taste(Key::Questionmark, Modifiers::SHIFT);
    assert!(t.a().help_open());
    assert!(query_by_test_id(&t.h, ids::HELP_DIALOG).is_some());
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.a().help_open(), "erstes Esc schliesst die Hilfe");
    assert!(t.a().view_ui().wb_picker, "Pipette bleibt");
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(
        !t.a().view_ui().wb_picker,
        "zweites Esc beendet die Pipette"
    );
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(t.a().view_ui().compare, "Esc beendet den Vergleich nicht");
}

#[test]
fn fragezeichen_und_f1_oeffnen_hilfe() {
    let mut t = app();
    t.taste(Key::Questionmark, Modifiers::SHIFT);
    assert!(t.a().help_open(), "auch ohne Bild");
    t.step();
    assert!(query_by_test_id(&t.h, ids::HELP_DIALOG).is_some());
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.a().help_open());
    t.step();
    assert!(query_by_test_id(&t.h, ids::HELP_DIALOG).is_none());
    t.taste(Key::F1, Modifiers::NONE);
    assert!(t.a().help_open());
    t.step();
    t.klick_id(ids::HELP_CLOSE);
    assert!(!t.a().help_open(), "Knopf Schließen");
}

#[test]
fn einzeltasten_aus_im_dialog() {
    let cfg = TempDir::new("keys-einzeltasten-cfg");
    let pfad = cfg.join("settings.toml");
    // Einfuehrung (N10) erscheint nur bei fehlendem `done`.
    std::fs::write(&pfad, "[onboarding]\ndone = true\n").unwrap();
    let d = ordner("einzeltasten", &["a.jpg", "b.jpg"]);
    let p = pfad.clone();
    let mut t = app_mit(move |deps| deps.settings_path = Some(p));
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.ruhe();
    t.taste(Key::Questionmark, Modifiers::SHIFT);
    t.step();
    let schalter = by_test_id(&t.h, ids::HELP_SINGLE_KEYS);
    assert_eq!(text(&schalter), strings::HELP_SINGLE_KEYS);
    t.klick_id(ids::HELP_SINGLE_KEYS);
    assert!(!t.a().settings.single_key_shortcuts);
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.a().help_open());
    t.taste(Key::Num0, Modifiers::NONE);
    assert_eq!(t.belichtung(), 0.5, "`0` tut nichts");
    t.taste(Key::Questionmark, Modifiers::SHIFT);
    assert!(!t.a().help_open(), "`?` ist Einzeltaste");
    t.taste(Key::F1, Modifiers::NONE);
    assert!(t.a().help_open(), "F1 bleibt");
    t.taste(Key::Escape, Modifiers::NONE);
    t.taste(Key::Z, STRG);
    assert_eq!(t.belichtung(), 0.0, "Strg-Kuerzel bleiben");
    // Entprellt geschrieben.
    t.uhr.advance(2_000);
    t.warte("settings.toml", |_| {
        std::fs::read_to_string(&pfad).is_ok_and(|s| s.contains("single_key_shortcuts = false"))
    });
}

#[test]
fn blaettern_gesperrt_bei_regler_fokus() {
    let (mut t, d) = bearbeitbar("blaettern-regler");
    let id = ids::slider(AdjustmentKey::Exposure);
    t.fokus(&id);
    t.taste(Key::ArrowRight, Modifiers::NONE);
    t.taste(Key::ArrowLeft, Modifiers::NONE);
    for _ in 0..5 {
        t.step();
    }
    assert_eq!(t.anzahl(cmd::NAV_NEXT) + t.anzahl(cmd::NAV_PREV), 0);
    assert_eq!(t.a().session().unwrap().path, d.join("a.jpg"));
    assert!(t.fokussiert(&id), "der Regler behaelt den Fokus");
}

#[test]
fn umschalt_pfeile_schwenken() {
    let (mut t, _d) = bearbeitbar("umschalt-pfeile");
    // Ohne Viewport-Fokus: nichts.
    t.fokus(ids::EDITOR_HELP);
    t.taste(Key::ArrowRight, Modifiers::SHIFT);
    assert_eq!(t.a().view_ui().view.pan, [0.0, 0.0]);
    t.fokus(ids::EDITOR_CANVAS);
    assert!(t.fokussiert(ids::EDITOR_CANVAS));
    t.taste(Key::ArrowRight, Modifiers::SHIFT);
    assert_eq!(t.a().view_ui().view.pan, [40.0, 0.0]);
    t.taste(Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(t.a().view_ui().view.pan, [40.0, 40.0]);
    t.taste(Key::ArrowLeft, Modifiers::SHIFT);
    t.taste(Key::ArrowUp, Modifiers::SHIFT);
    assert_eq!(t.a().view_ui().view.pan, [0.0, 0.0]);
    assert!(t.fokussiert(ids::EDITOR_CANVAS), "Fokus bleibt im Viewport");
}

#[test]
fn fokus_reihenfolge() {
    let (mut t, _d) = bearbeitbar("fokus-reihenfolge");
    let mut folge: Vec<String> = Vec::new();
    for _ in 0..400 {
        t.taste(Key::Tab, Modifiers::NONE);
        if let Some(id) = t.fokus_id()
            && folge.last() != Some(&id)
        {
            folge.push(id);
        }
        if folge.last().map(String::as_str) == Some(ids::EDITOR_HELP) {
            break;
        }
    }
    let pos = |id: &str| {
        folge
            .iter()
            .position(|x| x == id)
            .unwrap_or_else(|| panic!("{id} nie fokussiert: {folge:?}"))
    };
    let menues: Vec<usize> = Menu::ALL.iter().map(|m| pos(m.test_id())).collect();
    assert!(menues.windows(2).all(|w| w[0] < w[1]), "{folge:?}");
    let canvas = pos(ids::EDITOR_CANVAS);
    assert!(
        menues.iter().all(|m| *m < canvas),
        "Menue vor Viewport: {folge:?}"
    );
    let seite = [
        ids::SECTION_LIGHT_TOGGLE.to_owned(),
        ids::slider(AdjustmentKey::Exposure),
        ids::SECTION_COLOR_TOGGLE.to_owned(),
        ids::SECTION_HSL_TOGGLE.to_owned(),
        ids::SECTION_CURVE_TOGGLE.to_owned(),
        ids::EDITOR_RESET_ALL.to_owned(),
    ];
    let seite: Vec<usize> = seite.iter().map(|s| pos(s)).collect();
    assert!(canvas < seite[0], "Viewport vor Seitenleiste: {folge:?}");
    assert!(
        seite.windows(2).all(|w| w[0] < w[1]),
        "Seitenleiste von oben: {folge:?}"
    );
    let leiste = [
        ids::EDITOR_BYPASS,
        ids::EDITOR_AUTO_TONE,
        ids::EDITOR_AUTO_WB,
        ids::EDITOR_COMPARE_TOGGLE,
        ids::EDITOR_WB_PICKER,
        ids::EDITOR_HELP,
    ];
    let leiste: Vec<usize> = leiste.iter().map(|s| pos(s)).collect();
    assert!(
        seite.iter().all(|s| *s < leiste[0]),
        "Seitenleiste vor Werkzeugleiste: {folge:?}"
    );
    assert!(leiste.windows(2).all(|w| w[0] < w[1]), "{folge:?}");
}

#[test]
fn bypass_knopf_leertaste_halten() {
    let (mut t, _d) = bearbeitbar("bypass-leertaste");
    t.fokus(ids::EDITOR_BYPASS);
    for k in [Key::Space, Key::Enter] {
        let n0 = t.anzahl(cmd::VIEW_BYPASS_ON);
        t.ereignis(k, Modifiers::NONE, true, false);
        assert!(t.bypass(), "{k:?} gedrueckt");
        for _ in 0..3 {
            t.ereignis(k, Modifiers::NONE, true, true);
        }
        assert_eq!(t.anzahl(cmd::VIEW_BYPASS_ON), n0 + 1, "keine Wiederholung");
        assert!(t.bypass());
        t.ereignis(k, Modifiers::NONE, false, false);
        assert!(!t.bypass(), "{k:?} losgelassen");
    }
    // Fensterfokus verloren.
    t.ereignis(Key::Space, Modifiers::NONE, true, false);
    assert!(t.bypass());
    t.schritt(|i| i.events.push(Event::WindowFocused(false)));
    t.step();
    assert!(!t.bypass(), "Fensterfokus verloren");
    t.schritt(|i| i.events.push(Event::WindowFocused(true)));
    t.step();
    // Fokus verlaesst den Knopf (Tab).
    assert!(t.fokussiert(ids::EDITOR_BYPASS));
    t.ereignis(Key::Space, Modifiers::NONE, true, false);
    assert!(t.bypass());
    t.ereignis(Key::Tab, Modifiers::NONE, true, false);
    t.step();
    t.step();
    assert!(!t.fokussiert(ids::EDITOR_BYPASS));
    assert!(!t.bypass(), "Fokus weg");
    t.ereignis(Key::Space, Modifiers::NONE, false, false);
    assert!(!t.bypass());
}

#[test]
fn hilfe_aus_bindungen() {
    let mut t = app();
    t.app().dispatch(cmd::HELP_SHORTCUTS).unwrap();
    t.step();
    t.step();
    let dialog = by_test_id(&t.h, ids::HELP_DIALOG);
    assert_eq!(
        dialog.accesskit_node().label().as_deref(),
        Some(strings::HELP_TITLE)
    );
    // N7: Abschnitt „Editor“ = Tabelle aus `BINDINGS` (Taste | Befehl |
    // Wann); „Bibliothek“ und „Vergleich“ pruefen die Bibliotheks-Tests.
    let editor = by_test_id(&t.h, ids::HELP_SECTION_EDITOR);
    assert_eq!(
        editor.accesskit_node().label().as_deref(),
        Some(strings::HELP_SECTION_EDITOR)
    );
    let zeilen = shortcut_table(Scope::Editor);
    assert!(zeilen.len() >= 10);
    for z in &zeilen {
        assert!(hat_text(&editor, &z.keys), "Taste {:?} fehlt", z.keys);
        assert!(
            hat_text(&editor, z.condition),
            "Bedingung {:?}",
            z.condition
        );
        let titel = t.a().commands.get(z.command).unwrap().title;
        assert!(hat_text(&editor, titel), "Befehl {titel:?} fehlt");
    }
    // Spec „Tastenbelegung“: genau die Tabelle plus Einzeltasten-Schalter,
    // keine Platzhalter fuer spaetere Meilensteine (Anti-Ziele). Reserviert
    // ist `P` nur im Editor (in der Bibliothek „Ausgewählt“).
    for (_, chord, _) in lumen_core::editor::keys::RESERVED {
        assert!(
            !hat_text(&editor, &chord.label_de()),
            "reservierte Taste {chord:?} sichtbar"
        );
    }
    for meilenstein in ["N4", "N7", "N8"] {
        assert!(
            !enthaelt_text(&dialog, meilenstein),
            "Meilenstein {meilenstein} sichtbar"
        );
    }
}

#[test]
fn ueber_lumen_nennt_version_und_ofl() {
    let mut t = app();
    t.klick_id(Menu::Help.test_id());
    t.step();
    let p =
        t.h.get(by().predicate(|n| {
            n.author_id().is_none()
                && n.label()
                    .is_some_and(|l| l.starts_with(strings::MENU_HELP_ABOUT))
        }))
        .rect()
        .center();
    t.klick(p);
    t.step();
    assert!(t.a().about_open());
    assert_eq!(t.anzahl(cmd::HELP_ABOUT), 1);
    let dialog = by_test_id(&t.h, ids::ABOUT_DIALOG);
    assert!(enthaelt_text(&dialog, env!("CARGO_PKG_VERSION")));
    assert!(enthaelt_text(&dialog, "SIL Open Font License"));
    assert!(enthaelt_text(&dialog, "LGPL-2.1"));
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.a().about_open());
    t.step();
    assert!(query_by_test_id(&t.h, ids::ABOUT_DIALOG).is_none());
}

// ----- N4: Crop-Modus -----

fn crop(t: &T) -> bool {
    t.a().view_ui().crop_mode
}

/// Menueeintrag „Bearbeiten → Beschneiden“ anklicken.
fn menue_beschneiden(t: &mut T) {
    t.klick_id(Menu::Edit.test_id());
    t.step();
    let p =
        t.h.get(by().predicate(|n| {
            n.author_id().is_none()
                && n.label()
                    .is_some_and(|l| l.starts_with(strings::CMD_CROP_TOGGLE))
        }))
        .rect()
        .center();
    t.klick(p);
    t.step();
}

#[test]
fn crop_per_knopf_taste_menue() {
    let (mut t, _d) = bearbeitbar("crop-wege");
    // Knopf.
    t.klick_id(ids::EDITOR_CROP_TOGGLE);
    assert!(crop(&t), "Knopf schaltet ein");
    t.klick_id(ids::EDITOR_CROP_TOGGLE);
    assert!(!crop(&t), "Knopf schaltet aus");
    // Taste R (Einzeltaste).
    t.fokus(ids::EDITOR_CANVAS);
    t.taste(Key::R, Modifiers::NONE);
    assert!(crop(&t), "R schaltet ein");
    t.taste(Key::R, Modifiers::NONE);
    assert!(!crop(&t), "R schaltet aus");
    // Strg+R ist nicht belegt.
    t.taste(Key::R, STRG);
    assert!(!crop(&t), "Strg+R");
    // Menue.
    menue_beschneiden(&mut t);
    assert!(crop(&t), "Menue schaltet ein");
    menue_beschneiden(&mut t);
    assert!(!crop(&t), "Menue schaltet aus");
    assert_eq!(t.anzahl(cmd::GEOMETRY_CROP_TOGGLE), 6);
    // Esc verlaesst (Stufe 4).
    t.taste(Key::R, Modifiers::NONE);
    assert!(crop(&t));
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(!crop(&t), "Esc verlaesst den Crop-Modus");
    // Pipette zuerst: Esc beendet erst sie, dann den Crop-Modus.
    t.taste(Key::R, Modifiers::NONE);
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    assert!(crop(&t) && t.a().view_ui().wb_picker);
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.a().view_ui().wb_picker, "erstes Esc: Pipette");
    assert!(crop(&t), "Crop bleibt beim ersten Esc");
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(!crop(&t), "zweites Esc: Crop");
    // Dialog zuerst.
    t.taste(Key::R, Modifiers::NONE);
    t.taste(Key::F1, Modifiers::NONE);
    assert!(t.a().help_open());
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(
        !t.a().help_open() && crop(&t),
        "Esc schliesst erst die Hilfe"
    );
    // Einzeltasten aus: R tut nichts.
    t.taste(Key::Escape, Modifiers::NONE);
    assert!(!crop(&t));
    t.app().update_settings(|s| s.single_key_shortcuts = false);
    t.taste(Key::R, Modifiers::NONE);
    assert!(!crop(&t), "R ist Einzeltaste");
    // Bei Regler-Fokus sperrt Sperrregel 4 die Einzeltaste.
    t.app().update_settings(|s| s.single_key_shortcuts = true);
    let regler = ids::slider(AdjustmentKey::Exposure);
    t.fokus(&regler);
    t.taste(Key::R, Modifiers::NONE);
    assert!(!crop(&t), "R bei Regler-Fokus");
}

#[test]
fn bildwechsel_beendet_crop() {
    let (mut t, d) = bearbeitbar("crop-bildwechsel");
    t.app()
        .set_aspect(lumen_core::transform::AspectRatio::Square);
    t.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE).unwrap();
    assert!(crop(&t));
    t.fokus(ids::EDITOR_CANVAS);
    t.taste(Key::ArrowRight, Modifiers::NONE);
    t.warte_offen(&d.join("b.jpg"));
    assert!(!crop(&t), "Bildwechsel beendet den Crop-Modus");
    assert_eq!(
        t.a().view_ui().aspect,
        lumen_core::transform::AspectRatio::Square,
        "Seitenverhaeltnis bleibt"
    );
    t.step();
    assert_eq!(
        text(&by_test_id(&t.h, ids::EDITOR_CROP_TOGGLE)),
        strings::TOOLBAR_CROP
    );
}

// ----- Bibliothek, Lupe, Vergleich (N7 Task 8) -----

/// Strg-Klick auf Kachel bzw. Zeile (Auswahl umschalten).
fn klick_strg(l: &mut L, id: i64, liste: bool) {
    if liste {
        let r = by_test_id(&l.h, &ids::image_row(ImageId(id))).rect();
        l.klick_mit(egui::pos2(r.min.x + 120.0, r.center().y), STRG, false);
    } else {
        l.klick_kachel(id, STRG);
    }
}

fn bild_id(id: i64, liste: bool) -> String {
    if liste {
        ids::image_row(ImageId(id))
    } else {
        ids::image_tile(ImageId(id))
    }
}

/// Kachel `id` per Klick fokussieren (Raster) bzw. Zeile (Liste).
fn fokus_bild(l: &mut L, id: i64, liste: bool) {
    if liste {
        let zeile = ids::image_row(ImageId(id));
        let r = by_test_id(&l.h, &zeile).rect();
        l.klick_mit(
            egui::pos2(r.min.x + 120.0, r.center().y),
            Modifiers::NONE,
            false,
        );
        assert_eq!(l.fokus_id(), Some(zeile));
    } else {
        l.klick_kachel(id, Modifiers::NONE);
        assert_eq!(l.fokus_id(), Some(ids::image_tile(ImageId(id))));
    }
}

fn liste_oder_raster(liste: bool) -> L {
    bibliothek_mit(
        8,
        Aufbau {
            einstellungen: Box::new(move |s| {
                s.library.view = if liste {
                    LibraryView::List
                } else {
                    LibraryView::Grid
                }
            }),
            ..Aufbau::default()
        },
    )
}

#[test]
fn bibliothek_tasten_auf_kachel_und_zeile() {
    for liste in [false, true] {
        let mut l = liste_oder_raster(liste);
        fokus_bild(&mut l, 2, liste);
        // Enter oeffnet die Lupe, Esc schliesst sie.
        l.taste(Key::Enter, Modifiers::NONE);
        assert_eq!(l.a().loupe().map(|v| v.state.current), Some(2), "{liste}");
        l.taste(Key::Escape, Modifiers::NONE);
        l.laufen(2);
        assert!(!l.a().loupe_is_open());
        // Fokus zurueck auf Kachel bzw. Zeile (ein neuer Klick waere hier ein
        // Doppelklick und oeffnete die Lupe).
        assert_eq!(l.fokus_id(), Some(bild_id(2, liste)));
        // Ziffern und Umschalt+P auf das fokussierte Bild.
        l.taste(Key::Num3, Modifiers::NONE);
        l.taste(Key::P, Modifiers::SHIFT);
        let meta = &l.a().library().rows.peek(ImageId(2)).unwrap().meta;
        assert_eq!(meta.rating, 3);
        assert_eq!(meta.flag, ImageFlag::Pick);
        // Umschalt+3 ist im deutschen Layout „§“: nichts.
        l.taste(Key::Num5, Modifiers::SHIFT);
        assert_eq!(
            l.a().library().rows.peek(ImageId(2)).unwrap().meta.rating,
            3
        );
        // C ohne Paar: nur die Ansage.
        l.taste(Key::C, Modifiers::NONE);
        assert!(l.a().library_compare().is_none());
        assert_eq!(l.ansage(), strings::COMPARE_NEED_TWO);
        // ? oeffnet die Hilfe, Esc schliesst sie.
        l.taste(Key::Questionmark, Modifiers::SHIFT);
        assert!(l.a().help_open());
        l.taste(Key::Escape, Modifiers::NONE);
        assert!(!l.a().help_open());
        // C mit Paar: Vergleich.
        klick_strg(&mut l, 4, liste);
        klick_strg(&mut l, 6, liste);
        fokus_bild(&mut l, 2, liste);
        assert_eq!(l.a().library().selection().len(), 2);
        l.taste(Key::C, Modifiers::NONE);
        assert!(l.a().library_compare().is_some(), "Vergleich {liste}");
        l.taste(Key::Escape, Modifiers::NONE);
        l.laufen(2);
        assert!(l.a().library_compare().is_none());
        assert_eq!(l.fokus_id(), Some(bild_id(2, liste)), "Fokus zurueck");
        // E oeffnet den Editor.
        l.taste(Key::E, Modifiers::NONE);
        assert_eq!(
            l.a().session().and_then(|s| s.image_id),
            Some(ImageId(2)),
            "{liste}"
        );
    }
}

#[test]
fn einstellung_aus_nur_pfeile_und_enter() {
    let mut l = bibliothek_mit(
        8,
        Aufbau {
            einstellungen: Box::new(|s| s.single_key_shortcuts = false),
            ..Aufbau::default()
        },
    );
    fokus_bild(&mut l, 2, false);
    let vorher = l.a().dispatch_log().len();
    for (k, m) in [
        (Key::Num3, Modifiers::NONE),
        (Key::P, Modifiers::NONE),
        (Key::E, Modifiers::NONE),
        (Key::C, Modifiers::NONE),
        (Key::Questionmark, Modifiers::SHIFT),
    ] {
        l.taste(k, m);
    }
    assert!(l.a().dispatch_log()[vorher..].is_empty());
    assert!(!l.a().help_open());
    // Pfeile wandern weiter.
    l.taste(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(ids::image_tile(ImageId(3))));
    // Enter oeffnet die Lupe (Builder-Ruling 1), Pfeile blaettern dort.
    l.taste(Key::Enter, Modifiers::NONE);
    assert_eq!(l.a().loupe().map(|v| v.state.current), Some(3));
    l.taste(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(l.a().loupe().map(|v| v.state.current), Some(4));
    l.taste(Key::Z, Modifiers::NONE);
    assert!(
        l.a().loupe().is_some_and(|v| v.state.zoom.is_none()),
        "Z aus"
    );
}

#[test]
fn textfeld_fokussiert_nichts() {
    // Echtes Textfeld: Namensfeld `preset-save-name` im Preset-Dialog
    // (Task 12; vorher simuliert).
    let dir = TempDir::new("ui-keys-textfeld");
    let mut l = common::library::echte_bibliothek(&dir, 2, |_| {});
    l.oeffne_editor(1);
    l.preset_namensfeld();
    let belichtung = l.a().state().adjustments.exposure;
    let vorher = l.a().dispatch_log().len();
    for (k, m) in [
        (Key::Num3, Modifiers::NONE),
        (Key::Num0, Modifiers::NONE),
        (Key::Space, Modifiers::NONE),
        (Key::C, Modifiers::NONE),
        (Key::G, Modifiers::NONE),
        (Key::R, Modifiers::NONE),
        (Key::P, Modifiers::NONE),
        (Key::Backslash, Modifiers::NONE),
        (Key::E, Modifiers::SHIFT),
        (Key::Escape, Modifiers::NONE),
    ] {
        l.taste(k, m);
        if k != Key::Escape {
            assert_eq!(
                l.fokus_id().as_deref(),
                Some(ids::PRESET_SAVE_NAME),
                "{k:?}: Fokus bleibt im Feld"
            );
        }
    }
    // Loslassen von `\` (Vorher aus) ist nie gesperrt (`BINDINGS`), damit
    // der Vorher-Zustand nie haengen bleibt; alles andere bleibt stumm.
    let log: Vec<&str> = l.a().dispatch_log()[vorher..]
        .iter()
        .copied()
        .filter(|c| *c != cmd::VIEW_BYPASS_OFF)
        .collect();
    assert!(log.is_empty(), "{log:?}");
    assert!(!l.a().state().bypass, "Vorher bleibt aus");
    assert!(l.a().preset_dialog_open(), "P schliesst nicht");
    assert_eq!(l.a().view(), lumen::view::View::Editor, "G wechselt nicht");
    assert_eq!(l.a().state().adjustments.exposure, belichtung);
}

#[test]
fn label_palette_esc_schliesst_nur_sie() {
    let mut l = bibliothek(8);
    l.klick_kachel(1, Modifiers::COMMAND);
    l.klick_kachel(2, Modifiers::COMMAND);
    l.laufen(1);
    assert_eq!(l.a().library().selection().len(), 2);
    l.klick_id(&ids::meta_label("tile-2"));
    assert!(l.gibt(&ids::meta_label_menu("tile-2")));
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.gibt(&ids::meta_label_menu("tile-2")), "Palette zu");
    assert_eq!(l.a().library().selection().len(), 2, "Auswahl bleibt");
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(l.a().library().selection().is_empty(), "zweites Esc");
}

/// Test-IDs der drei Abschnitte in Baumreihenfolge.
fn abschnitte(h: &Harness<'static, App>) -> Vec<String> {
    h.query_all(by().predicate(|n| {
        n.author_id()
            .is_some_and(|i| i.starts_with("shortcut-section-"))
    }))
    .filter_map(|n| n.accesskit_node().author_id().map(str::to_owned))
    .collect()
}

#[test]
fn hilfe_bibliothek_zuerst_editor_zuletzt() {
    let mut l = bibliothek(4);
    l.app().dispatch(cmd::HELP_SHORTCUTS).unwrap();
    l.laufen(2);
    assert_eq!(
        abschnitte(&l.h),
        [
            ids::HELP_SECTION_LIBRARY,
            ids::HELP_SECTION_COMPARE,
            ids::HELP_SECTION_EDITOR
        ]
    );
    let bib = by_test_id(&l.h, ids::HELP_SECTION_LIBRARY);
    assert_eq!(
        bib.accesskit_node().label().as_deref(),
        Some(strings::HELP_SECTION_LIBRARY)
    );
    for (k, d) in LIBRARY_HELP_WEB {
        assert!(hat_text(&bib, k), "Taste {k:?}");
        assert!(hat_text(&bib, d), "Beschreibung {d:?}");
    }
    for z in library_help_rows() {
        assert!(hat_text(&bib, &z.keys), "Taste {:?}", z.keys);
        assert!(hat_text(&bib, z.condition), "{:?}", z.condition);
    }
    let vgl = by_test_id(&l.h, ids::HELP_SECTION_COMPARE);
    for z in compare_help_rows() {
        assert!(hat_text(&vgl, &z.keys), "Taste {:?}", z.keys);
        assert!(hat_text(&vgl, z.condition), "{:?}", z.condition);
    }
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.a().help_open());
    // Im Editor: Editor zuerst, Bibliothek zuletzt.
    let mut t = app();
    assert_eq!(t.a().view(), lumen::view::View::Editor);
    t.app().dispatch(cmd::HELP_SHORTCUTS).unwrap();
    t.step();
    t.step();
    assert_eq!(
        abschnitte(&t.h),
        [
            ids::HELP_SECTION_EDITOR,
            ids::HELP_SECTION_COMPARE,
            ids::HELP_SECTION_LIBRARY
        ]
    );
}

#[test]
fn esc_hebt_auswahl_auf() {
    let mut l = bibliothek(8);
    for id in [1, 3, 5] {
        l.klick_kachel(id, Modifiers::COMMAND);
    }
    l.laufen(1);
    assert_eq!(l.a().library().selection().len(), 3);
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(l.a().library().selection().is_empty());
    assert_eq!(l.ansage(), strings::SELECTION_CLEARED);
    // Ohne Auswahl: Esc ohne Wirkung, keine neue Ansage.
    let log = l.a().dispatch_log().len();
    l.taste(Key::Escape, Modifiers::NONE);
    assert_eq!(l.a().dispatch_log().len(), log, "Esc ohne Wirkung");
}

/// Esc schliesst jeden Dialog unter `dialog_open` (Fix-Runde Task 8):
/// Import-Ergebnis, Stapel-Entfernen, Karten-Hinweis, „Über Lumen“; die
/// Auswahl bleibt dabei. (Hilfe: `esc_reihenfolge_ui`; Export, Rueckfrage,
/// Ergebnisliste: `export_ui.rs`; Ordner entfernen: `library_sources.rs`;
/// Kartendialog: `library_card.rs`; Beenden: `lifecycle.rs`.)
#[test]
fn esc_schliesst_bibliotheks_dialoge() {
    use lumen::library::state::LibraryDialog;
    use lumen_catalog::{CatalogEvent, ImportId, JobId, JobKind, JobSummary};
    let mut l = bibliothek(3);
    // Import mit Fehlern.
    let mut s = JobSummary {
        import_id: Some(ImportId(1)),
        added: 1,
        failed: 1,
        ..JobSummary::default()
    };
    s.errors.push(("/fotos/x.NEF".into(), "kaputt".into()));
    l.fake.push(CatalogEvent::JobDone {
        job: JobId(1),
        kind: JobKind::Import,
        summary: s,
    });
    l.laufen(2);
    assert!(l.gibt(ids::IMPORT_RESULT));
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.gibt(ids::IMPORT_RESULT), "Import-Ergebnis");
    // Stapel-Entfernen: Esc schliesst nur den Dialog.
    l.app().dispatch(cmd::LIBRARY_SELECT_ALL).unwrap();
    l.app().dispatch(cmd::LIBRARY_REMOVE_SELECTED).unwrap();
    l.laufen(2);
    assert!(l.gibt(ids::REMOVE_SELECTED_DIALOG));
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.gibt(ids::REMOVE_SELECTED_DIALOG), "Stapel-Entfernen");
    assert_eq!(l.a().library().selection().len(), 3, "Auswahl bleibt");
    // Karten-Hinweis.
    l.app()
        .__library_mut()
        .set_dialog(Some(LibraryDialog::CardHint("/media/karte/DCIM".into())));
    l.laufen(2);
    assert!(l.gibt(ids::IMPORT_CARD_HINT));
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.gibt(ids::IMPORT_CARD_HINT), "Karten-Hinweis");
    assert!(l.a().library().dialog().is_none());
    // „Über Lumen“.
    l.app().dispatch(cmd::HELP_ABOUT).unwrap();
    l.laufen(1);
    assert!(l.a().about_open());
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.a().about_open(), "Über Lumen");
    assert_eq!(l.a().library().selection().len(), 3, "Auswahl bleibt");
    // Erst jetzt hebt Esc die Auswahl auf.
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(l.a().library().selection().is_empty());
}
