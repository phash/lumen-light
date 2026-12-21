//! Werkzeugleiste, Banner, Menueleiste, Oeffnen per Dialog und Ablegen
//! (Task 16b) ueber `LumenApp<FakeRenderer>` in kittest. Jede Eingabe laeuft
//! ueber `common::step_with_hook` (Ruling 16).

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::{TempDir, by_test_id, query_by_test_id, step_with_hook};
use egui::accesskit::{Live, Toggled};
use egui::vec2;
use egui::{
    DroppedFile, Event, HoveredFile, Modifiers, MouseWheelUnit, Pos2, RawInput, TouchPhase,
};
use egui_kittest::kittest::{NodeT, Queryable, by};
use egui_kittest::{Harness, Node};
use lumen::app::{AppDeps, DialogMissing, FileDialogPort, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::{FakeHandle, FakeRenderer};
use lumen::session::{BannerKind, Stage};
use lumen::settings::Settings;
use lumen::strings;
use lumen::ui::{Menu, ids};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::editor::keys::cmd;
use lumen_core::mask::{MaskKind, count_by_kind};
use lumen_raw::{
    Claim, DecodeMode, Decoder, DecoderRegistry, ImageSink, PixelFormat, RawError, RawMeta,
    RawSource, TaskCx,
};

type App = LumenApp<FakeRenderer>;

// ----- Angehaltener Test-Decoder (Vorschau sofort, Decode wartet) -----

const KENNUNG: &[u8] = b"LUMENCHROME";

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
        "lumen-chrome-test"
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

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(400, 300, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

/// Ordner mit JPEGs dieser Namen.
fn ordner(name: &str, dateien: &[&str]) -> TempDir {
    let d = TempDir::new(name);
    for f in dateien {
        jpeg(&d.join(f));
    }
    d
}

// ----- Dateidialog-Attrappe -----

#[derive(Clone)]
struct FakeDialog {
    starts: Arc<Mutex<Vec<Option<PathBuf>>>>,
    antwort: Result<Option<PathBuf>, DialogMissing>,
}

impl FakeDialog {
    fn neu(antwort: Result<Option<PathBuf>, DialogMissing>) -> Self {
        FakeDialog {
            starts: Arc::default(),
            antwort,
        }
    }
}

impl FileDialogPort for FakeDialog {
    fn pick(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        self.starts.lock().unwrap().push(start);
        self.antwort.clone()
    }
}

// ----- Harness -----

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
        // Viewport 1100 px breit neben der Seitenleiste (320 px).
        .with_size(vec2(1420.0, 760.0))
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

    fn rad(&mut self, p: Pos2, dy: f32) {
        self.schritt(|i| {
            i.events.push(Event::PointerMoved(p));
            i.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, dy),
                phase: TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            });
        });
    }

    /// Menue oeffnen (Klick auf den Menuekopf).
    fn menue(&mut self, m: Menu) {
        self.klick_id(m.test_id());
        self.step();
    }

    fn text_von(&self, id: &str) -> String {
        text(&by_test_id(&self.h, id))
    }
}

/// Text eines Knotens: Labels tragen ihn als Wert, Knoepfe als Label.
fn text(n: &Node<'_>) -> String {
    n.value()
        .or_else(|| n.accesskit_node().label())
        .unwrap_or_default()
}

/// Menueeintrag (ohne Test-ID), dessen Label mit `titel` beginnt.
fn menueeintrag<'t>(h: &'t Harness<'_, App>, titel: &'t str) -> Node<'t> {
    h.get(by().predicate(move |n| {
        n.author_id().is_none() && n.label().is_some_and(|l| l.starts_with(titel))
    }))
}

/// Bild `a.jpg` (und `b.jpg`) offen und bearbeitbar.
fn bearbeitbar(name: &str) -> (T, TempDir) {
    let d = ordner(name, &["a.jpg", "b.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.ruhe();
    (t, d)
}

const WERKZEUGE: [&str; 12] = [
    ids::EDITOR_BYPASS,
    ids::EDITOR_CROP_TOGGLE,
    ids::EDITOR_LINEAR_MASK_TOGGLE,
    ids::EDITOR_RADIAL_MASK_TOGGLE,
    ids::EDITOR_AUTO_TONE,
    ids::EDITOR_AUTO_WB,
    ids::EDITOR_COMPARE_TOGGLE,
    ids::EDITOR_WB_PICKER,
    ids::EDITOR_RESET_VIEW,
    ids::EDITOR_UNDO,
    ids::EDITOR_REDO,
    ids::EDITOR_HELP,
];

// ----- Werkzeugleiste -----

#[test]
fn bypass_knopf_halten() {
    let (mut t, _d) = bearbeitbar("chrome-bypass");
    let p = by_test_id(&t.h, ids::EDITOR_BYPASS).rect().center();
    t.zeiger(p);
    t.knopf(p, true);
    assert!(t.h.state().state().bypass, "Zeiger runter = Original");
    t.step();
    assert!(t.h.state().state().bypass, "bleibt, solange gehalten");
    let weg = p + vec2(0.0, -250.0);
    t.zeiger(weg);
    assert!(!t.h.state().state().bypass, "Zeiger verlaesst den Knopf");
    t.knopf(weg, false);
    assert!(!t.h.state().state().bypass);
    // Zeiger hoch auf dem Knopf.
    t.zeiger(p);
    t.knopf(p, true);
    assert!(t.h.state().state().bypass);
    t.knopf(p, false);
    assert!(!t.h.state().state().bypass, "Zeiger hoch");
    // Tastatur: Leertaste bei Fokus haelt, Loslassen loest.
    by_test_id(&t.h, ids::EDITOR_BYPASS).focus();
    t.step();
    t.schritt(|i| {
        i.events.push(Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
    });
    t.step();
    assert!(t.h.state().state().bypass, "Leertaste gehalten");
    t.schritt(|i| {
        i.events.push(Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
    });
    t.step();
    assert!(!t.h.state().state().bypass, "Leertaste los");
}

#[test]
fn he_alles_aus_ausser_zoom() {
    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_Z6III_HE.NEF") {
        let mut t = app();
        t.app().open(path);
        t.warte("HE", |a| a.stage() == Stage::He);
        t.step();
        for id in [
            ids::EDITOR_BYPASS,
            ids::EDITOR_AUTO_TONE,
            ids::EDITOR_AUTO_WB,
            ids::EDITOR_COMPARE_TOGGLE,
            ids::EDITOR_WB_PICKER,
            ids::EDITOR_UNDO,
            ids::EDITOR_REDO,
            ids::EDITOR_RESET_VIEW,
        ] {
            assert!(t.deaktiviert(id), "{id} bei HE");
        }
        assert!(!t.deaktiviert(ids::EDITOR_HELP));
        t.app().view_ui_mut().view.zoom = 2.0;
        t.step();
        t.step();
        assert!(!t.deaktiviert(ids::EDITOR_RESET_VIEW), "Zoom bleibt bei HE");
        t.klick_id(ids::EDITOR_RESET_VIEW);
        assert_eq!(t.h.state().view_ui().view.zoom, 1.0);
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 1, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("he_alles_aus_ausser_zoom: HE geprueft {checked}");
}

#[test]
fn leerzustand_texte() {
    let mut t = app();
    t.step();
    assert_eq!(t.text_von(ids::EDITOR_OPEN_FILE), strings::EMPTY_OPEN_FILE);
    assert!(t.h.query(by().label(strings::EMPTY_CLI_HINT)).is_some());
    for id in WERKZEUGE {
        assert!(query_by_test_id(&t.h, id).is_none(), "{id} ohne Bild");
    }
    assert!(query_by_test_id(&t.h, ids::EDITOR_FOLDER_POSITION).is_none());
}

#[test]
fn zoom_knopf_deaktiviert_bei_ruhe() {
    let (mut t, _d) = bearbeitbar("chrome-zoom");
    assert!(t.deaktiviert(ids::EDITOR_RESET_VIEW));
    assert_eq!(t.text_von(ids::EDITOR_RESET_VIEW), "100 %");
    let c = t.h.state().image_rect().unwrap().center();
    t.rad(c, 120.0);
    t.step();
    assert!(!t.deaktiviert(ids::EDITOR_RESET_VIEW));
    assert_eq!(t.text_von(ids::EDITOR_RESET_VIEW), "110 %");
    t.klick_id(ids::EDITOR_RESET_VIEW);
    t.step();
    assert_eq!(t.h.state().view_ui().view.zoom, 1.0);
    assert!(t.deaktiviert(ids::EDITOR_RESET_VIEW));
    // Nur Schwenk: ebenfalls freigeschaltet.
    t.app().view_ui_mut().view.pan = [10.0, 0.0];
    t.step();
    t.step();
    assert!(!t.deaktiviert(ids::EDITOR_RESET_VIEW));
}

#[test]
fn fenstertitel() {
    let d = ordner("chrome-titel", &["a.jpg"]);
    let mut t = app();
    assert_eq!(t.h.state().window_title(), "Lumen");
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    assert_eq!(t.h.state().window_title(), "a.jpg – Lumen");
}

#[test]
fn keine_preset_export_knoepfe() {
    let (mut t, _d) = bearbeitbar("chrome-keine-knoepfe");
    t.step();
    for id in WERKZEUGE {
        assert!(query_by_test_id(&t.h, id).is_some(), "{id} fehlt");
    }
    // `editor-presets` gibt es seit N7 Task 12 mit Katalog (hier keiner,
    // `tests/preset_dialog.rs`); Export nicht. Marketplace ist ein eigener
    // Bereich (N9, Test `marketplace_ist_eigener_bereich`).
    for id in ["editor-presets", "editor-export"] {
        assert!(
            query_by_test_id(&t.h, id).is_none(),
            "{id} darf es nicht geben"
        );
    }
}

/// N9 (Spec „App: UI“): Marketplace ist ein Hauptbereich neben Bibliothek
/// und Editor, kein Knopf der Editor-Werkzeugleiste.
#[test]
fn marketplace_ist_eigener_bereich() {
    use lumen::commands::{CommandBus, CommandContext};
    use lumen::view::View;
    use lumen_core::editor::keys::{Scope, cmd};
    let (mut t, _d) = bearbeitbar("chrome-marketplace");
    t.step();
    assert!(query_by_test_id(&t.h, "editor-marketplace-link").is_none());
    let bus = CommandBus::builtin();
    let c = bus.get(cmd::VIEW_MARKETPLACE).expect("Befehl registriert");
    assert_eq!(c.context, CommandContext::Global);
    assert_eq!(c.menu_path, Some(lumen::strings::MENU_VIEW));
    assert_eq!(c.title, "Zum Marketplace");
    // Im Bereich gelten nur globale Tasten.
    assert_eq!(View::Marketplace.scope(), Scope::Global);
}

// ----- N4: Crop-Modus, Gruppe 2, Ansagen -----

/// Spec „Werkzeugleiste“: Crop-Knopf direkt nach Bypass in Gruppe 1,
/// Gruppe 2 = eine Zeile je `MaskKind::ALL`, Texte und Tooltips aus
/// `strings`, Freischaltung aus dem Bus (Kontingent je Art).
#[test]
fn werkzeugleiste_n4_modell() {
    use lumen::commands::{CommandBus, CommandEnv};
    use lumen::ui::HistoryAvail;
    use lumen::ui::toolbar::ToolbarModel;
    use lumen::ui::viewport::ViewUi;
    let bus = CommandBus::builtin();
    let env = |linear: usize, radial: usize, editable: bool| CommandEnv {
        editor: true,
        library: false,
        selection: 1,
        editable,
        mask_counts: [linear, radial],
        card: false,
        export: false,
        surface: Default::default(),
        loupe_target: false,
        loupe_can_zoom: false,
        loupe_1to1: false,
        pair: false,
        has_presets: false,
        catalog: false,
        loaded_preset: false,
        batch_apply: false,
        batch_undo: false,
        move_lumen_folder: false,
        loupe_edit: false,
        sharpness_check: false,
    };
    let modell = |e: CommandEnv, crop: bool| {
        ToolbarModel::new(
            &bus,
            &e,
            HistoryAvail::default(),
            &ViewUi {
                crop_mode: crop,
                ..Default::default()
            },
            false,
            false,
        )
    };
    let m = modell(env(0, 0, true), false);
    assert_eq!(m.view[0].test_id, ids::EDITOR_BYPASS);
    let c = &m.view[1];
    assert_eq!(c.test_id, ids::EDITOR_CROP_TOGGLE);
    assert_eq!(c.command, cmd::GEOMETRY_CROP_TOGGLE);
    assert_eq!(c.text, strings::TOOLBAR_CROP);
    assert_eq!(c.tooltip, strings::TOOLBAR_CROP_TOOLTIP);
    assert_eq!(c.selected, Some(false));
    assert!(c.enabled);
    let m2 = modell(env(0, 0, true), true);
    assert_eq!(m2.view[1].text, strings::TOOLBAR_CROP_DONE);
    assert_eq!(m2.view[1].selected, Some(true));
    let zeilen: Vec<_> = m
        .masks
        .iter()
        .map(|k| (k.command, k.text.as_str(), k.tooltip, k.test_id, k.enabled))
        .collect();
    assert_eq!(
        zeilen,
        [
            (
                cmd::MASK_ADD_LINEAR,
                strings::TOOLBAR_LINEAR_MASK,
                strings::TOOLBAR_LINEAR_MASK_TOOLTIP,
                ids::EDITOR_LINEAR_MASK_TOGGLE,
                true
            ),
            (
                cmd::MASK_ADD_RADIAL,
                strings::TOOLBAR_RADIAL_MASK,
                strings::TOOLBAR_RADIAL_MASK_TOOLTIP,
                ids::EDITOR_RADIAL_MASK_TOGGLE,
                true
            ),
        ]
    );
    assert_eq!(m.masks.len(), MaskKind::ALL.len());
    let voll = modell(env(4, 0, true), false);
    assert!(!voll.masks[0].enabled && voll.masks[1].enabled);
    let voll = modell(env(0, 4, true), false);
    assert!(voll.masks[0].enabled && !voll.masks[1].enabled);
    let he = modell(env(0, 0, false), false);
    assert!(!he.view[1].enabled);
    assert!(he.masks.iter().all(|k| !k.enabled));
    // Zeichenreihenfolge: Gruppe 1, Gruppe 2, Gruppe 3.
    let ids_alle: Vec<&str> = m.buttons().map(|k| k.test_id).collect();
    let pos = |id: &str| ids_alle.iter().position(|x| *x == id).unwrap();
    assert!(pos(ids::EDITOR_REDO) < pos(ids::EDITOR_LINEAR_MASK_TOGGLE));
    assert!(pos(ids::EDITOR_RADIAL_MASK_TOGGLE) < pos(ids::EDITOR_HELP));
}

/// Gruppe 2 liegt zwischen Gruppe 1 und 3, ohne Ueberlappung.
#[test]
fn gruppe_2_zwischen_den_gruppen() {
    let (mut t, _d) = bearbeitbar("chrome-gruppe-2");
    t.step();
    t.step();
    let r = |id: &str| by_test_id(&t.h, id).rect();
    let redo = r(ids::EDITOR_REDO);
    let linear = r(ids::EDITOR_LINEAR_MASK_TOGGLE);
    let radial = r(ids::EDITOR_RADIAL_MASK_TOGGLE);
    let hilfe = r(ids::EDITOR_HELP);
    assert!(redo.right() < linear.left(), "{redo:?} {linear:?}");
    assert!(linear.right() <= radial.left(), "{linear:?} {radial:?}");
    assert!(radial.right() < hilfe.left(), "{radial:?} {hilfe:?}");
    assert!((linear.center().y - redo.center().y).abs() < 1.0);
}

/// Ziehen von `p` um (100, 60) mit gedruecktem Zeiger.
fn ziehen(t: &mut T, p: Pos2) {
    t.zeiger(p);
    t.knopf(p, true);
    for k in 1..=5 {
        t.zeiger(p + vec2(20.0 * k as f32, 12.0 * k as f32));
    }
    t.knopf(p + vec2(100.0, 60.0), false);
    t.ruhe();
}

#[test]
fn schwenken_im_crop_modus_aus() {
    let (mut t, _d) = bearbeitbar("chrome-crop-schwenk");
    t.app().view_ui_mut().view.zoom = 2.0;
    t.step();
    t.step();
    let mitte = t.h.state().image_rect().unwrap().center();
    t.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE).unwrap();
    t.step();
    assert!(t.h.state().view_ui().crop_mode);
    let vorher = t.h.state().view_ui().view;
    ziehen(&mut t, mitte - vec2(50.0, 30.0));
    assert_eq!(
        t.h.state().view_ui().view,
        vorher,
        "Ziehen schwenkt im Crop-Modus nicht"
    );
    // Zoom bleibt moeglich.
    t.rad(mitte, 120.0);
    t.step();
    assert!(t.h.state().view_ui().view.zoom > 2.0, "Mausrad zoomt");
    // Ohne Crop-Modus schwenkt dasselbe Ziehen.
    t.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE).unwrap();
    t.ruhe();
    let vorher = t.h.state().view_ui().view;
    ziehen(&mut t, mitte - vec2(50.0, 30.0));
    assert_ne!(t.h.state().view_ui().view.pan, vorher.pan, "schwenkt");
}

/// Anzahl der Masken einer Art im Zustand.
fn masken(t: &T, kind: MaskKind) -> usize {
    count_by_kind(&t.h.state().state().masks, kind)
}

#[test]
fn verlauf_viermal_fuenfter_deaktiviert() {
    let (mut t, _d) = bearbeitbar("chrome-masken-voll");
    for (kind, knopf, andere) in [
        (
            MaskKind::Linear,
            ids::EDITOR_LINEAR_MASK_TOGGLE,
            ids::EDITOR_RADIAL_MASK_TOGGLE,
        ),
        (
            MaskKind::Radial,
            ids::EDITOR_RADIAL_MASK_TOGGLE,
            ids::EDITOR_LINEAR_MASK_TOGGLE,
        ),
    ] {
        assert!(!text(&by_test_id(&t.h, knopf)).is_empty());
        for n in 1..=kind.max_count() {
            assert!(!t.deaktiviert(knopf), "{kind:?} vor Nummer {n}");
            t.klick_id(knopf);
            t.step();
            assert_eq!(masken(&t, kind), n, "{kind:?}");
        }
        t.step();
        assert!(t.deaktiviert(knopf), "{kind:?}: der fuenfte ist aus");
        // Menue und Befehl ebenso aus, nichts passiert.
        let befehl = match kind {
            MaskKind::Linear => cmd::MASK_ADD_LINEAR,
            MaskKind::Radial => cmd::MASK_ADD_RADIAL,
        };
        assert_eq!(t.app().dispatch(befehl), None);
        assert_eq!(masken(&t, kind), kind.max_count());
        t.menue(Menu::Edit);
        let titel = match kind {
            MaskKind::Linear => strings::CMD_ADD_LINEAR_MASK,
            MaskKind::Radial => strings::CMD_ADD_RADIAL_MASK,
        };
        assert!(menueeintrag(&t.h, titel).accesskit_node().is_disabled());
        t.schritt(|i| {
            i.events.push(Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
        });
        t.step();
        if kind == MaskKind::Linear {
            assert!(!t.deaktiviert(andere), "die andere Art bleibt frei");
        }
    }
    // Rueckgaengig gibt den Platz wieder frei.
    t.ruhe();
    t.app().undo();
    t.step();
    t.step();
    assert!(!t.deaktiviert(ids::EDITOR_RADIAL_MASK_TOGGLE));
}

#[test]
fn he_alles_deaktiviert() {
    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_Z6III_HE.NEF") {
        let mut t = app();
        t.app().open(path);
        t.warte("HE", |a| a.stage() == Stage::He);
        t.step();
        for id in [
            ids::EDITOR_CROP_TOGGLE,
            ids::EDITOR_LINEAR_MASK_TOGGLE,
            ids::EDITOR_RADIAL_MASK_TOGGLE,
        ] {
            assert!(t.deaktiviert(id), "{id} bei HE");
        }
        for c in [
            cmd::GEOMETRY_CROP_TOGGLE,
            cmd::GEOMETRY_AUTO_STRAIGHTEN,
            cmd::GEOMETRY_RESET,
            cmd::MASK_ADD_LINEAR,
            cmd::MASK_ADD_RADIAL,
            cmd::MASK_REMOVE_SELECTED,
        ] {
            assert_eq!(t.app().dispatch(c), None, "{c} bei HE");
        }
        assert!(!t.h.state().view_ui().crop_mode);
        assert!(t.h.state().state().masks.is_empty());
        t.menue(Menu::Edit);
        for titel in [
            strings::CMD_CROP_TOGGLE,
            strings::CMD_GEOMETRY_RESET,
            strings::CMD_ADD_LINEAR_MASK,
            strings::CMD_ADD_RADIAL_MASK,
        ] {
            assert!(
                menueeintrag(&t.h, titel).accesskit_node().is_disabled(),
                "{titel} bei HE"
            );
        }
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 1, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("he_alles_deaktiviert: HE geprueft {checked}");
}

/// Text der Ansage-Region (Live `Polite`).
fn ansage(t: &T) -> String {
    let n = by_test_id(&t.h, ids::EDITOR_ANNOUNCE);
    assert_eq!(n.accesskit_node().live(), Live::Polite);
    text(&n)
}

#[test]
fn ansagen_crop_und_masken() {
    let (mut t, _d) = bearbeitbar("chrome-ansagen");
    t.klick_id(ids::EDITOR_CROP_TOGGLE);
    t.step();
    assert!(t.h.state().view_ui().crop_mode);
    assert_eq!(ansage(&t), strings::ANNOUNCE_CROP_ON);
    assert_eq!(
        t.text_von(ids::EDITOR_CROP_TOGGLE),
        strings::TOOLBAR_CROP_DONE
    );
    assert_eq!(
        by_test_id(&t.h, ids::EDITOR_CROP_TOGGLE)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True),
        "AccessKit toggled"
    );
    t.klick_id(ids::EDITOR_CROP_TOGGLE);
    t.step();
    assert!(!t.h.state().view_ui().crop_mode);
    assert_eq!(ansage(&t), strings::ANNOUNCE_CROP_OFF);
    assert_eq!(t.text_von(ids::EDITOR_CROP_TOGGLE), strings::TOOLBAR_CROP);
    assert_eq!(
        by_test_id(&t.h, ids::EDITOR_CROP_TOGGLE)
            .accesskit_node()
            .toggled(),
        Some(Toggled::False)
    );

    t.klick_id(ids::EDITOR_LINEAR_MASK_TOGGLE);
    t.step();
    assert_eq!(ansage(&t), "Verlauf 1 hinzugefügt");
    t.klick_id(ids::EDITOR_LINEAR_MASK_TOGGLE);
    t.step();
    assert_eq!(ansage(&t), "Verlauf 2 hinzugefügt");
    t.klick_id(ids::EDITOR_RADIAL_MASK_TOGGLE);
    t.step();
    assert_eq!(ansage(&t), "Radial 1 hinzugefügt");
    // Die neue Maske ist gewaehlt: Entfernen sagt ihren Namen an.
    t.app().dispatch(cmd::MASK_REMOVE_SELECTED).unwrap();
    t.step();
    assert_eq!(ansage(&t), "Radial 1 entfernt");
    assert_eq!(masken(&t, MaskKind::Radial), 0);
    assert_eq!(masken(&t, MaskKind::Linear), 2);
    // Ohne Auswahl: nichts entfernt, keine neue Ansage.
    assert!(t.h.state().state().selected_mask().is_none());
    t.app().dispatch(cmd::MASK_REMOVE_SELECTED).unwrap();
    t.step();
    assert_eq!(masken(&t, MaskKind::Linear), 2);
    assert_eq!(ansage(&t), "Radial 1 entfernt");
    // Gewaehlt Verlauf 1 (erste Maske): Nummer je Art vor dem Entfernen.
    let erste = t.h.state().state().masks[0].id.clone();
    t.app().select_mask(Some(&erste));
    t.app().dispatch(cmd::MASK_REMOVE_SELECTED).unwrap();
    t.step();
    assert_eq!(ansage(&t), "Verlauf 1 entfernt");
}

/// Begleitdatei einer neueren Version neben `foto`: das Bild oeffnet mit dem
/// Begleitdatei-Hinweis (ohne Knopf). Bis N5 Task 9 war das hier der Banner
/// „ausstehende Stufen“, den es nicht mehr gibt.
fn begleitdatei_neuere_version(foto: &Path) {
    let size = std::fs::metadata(foto).unwrap().len();
    let adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    let edit: lumen_core::edit_state::ImageEditState =
        serde_json::from_value(serde_json::json!({ "adjustments": adj })).unwrap();
    let file = lumen_sidecar::SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-11-30T10:00:00.000Z".into(),
        image: lumen_sidecar::ImageRef::for_photo(
            foto,
            size,
            lumen_sidecar::Fingerprint(
                sha2::Digest::finalize(sha2::Digest::chain_update(
                    <sha2::Sha256 as sha2::Digest>::new(),
                    std::fs::read(foto).unwrap(),
                ))
                .into(),
            ),
            None,
        ),
        edit_state: edit,
    };
    let neu = String::from_utf8(lumen_sidecar::to_bytes(&file))
        .unwrap()
        .replace("\"lumenSidecar\": 1", "\"lumenSidecar\": 2");
    assert!(neu.contains("\"lumenSidecar\": 2"));
    std::fs::write(lumen_sidecar::beside_path(foto), neu).unwrap();
}

/// Rand und Luecken der Knopfgruppen und Banner gehoeren nicht dem
/// Viewport darunter (Spec „WB-Pipette“: nicht auf Werkzeugleiste oder
/// Banner): kein Pipetten-Klick, kein Schwenk.
#[test]
fn leiste_und_banner_schlucken_zeiger() {
    let d = ordner("chrome-schlucken", &["a.jpg"]);
    let foto = d.join("a.jpg");
    begleitdatei_neuere_version(&foto);
    let mut t = app();
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.warte("Banner", |a| a.banner(BannerKind::Sidecar).is_some());
    t.ruhe();
    let bild = t.h.state().image_rect().expect("kein Bildrechteck");

    // Luecke zwischen Rueckgaengig und Wiederholen (Gruppenhintergrund).
    let undo = by_test_id(&t.h, ids::EDITOR_UNDO).rect();
    let redo = by_test_id(&t.h, ids::EDITOR_REDO).rect();
    assert!(
        undo.right() < redo.left(),
        "keine Luecke: {undo:?} {redo:?}"
    );
    let luecke = Pos2::new((undo.right() + redo.left()) / 2.0, undo.center().y);
    // Polster links neben dem Bannertext.
    let text = by_test_id(&t.h, ids::EDITOR_SIDECAR_NOTICE).rect();
    let polster = Pos2::new(text.left() - 4.0, text.center().y);
    for p in [luecke, polster] {
        assert!(
            bild.contains(p),
            "Punkt {p:?} nicht ueber dem Bild {bild:?}"
        );
    }

    // Pipette an: Klicks treffen nichts im Bild.
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    t.step();
    let p0 = t.h.state().state().past_len();
    for p in [luecke, polster] {
        t.klick(p);
        t.ruhe();
        assert!(t.h.state().view_ui().wb_picker, "Pipette aus nach {p:?}");
        assert!(
            t.fake.readback_requests().is_empty(),
            "Pipette las bei {p:?}"
        );
    }
    assert_eq!(t.h.state().state().past_len(), p0);

    // Pipette aus: Ziehen vom Rand schwenkt nicht.
    t.app().dispatch(cmd::VIEW_WB_PICKER).unwrap();
    t.step();
    assert!(!t.h.state().view_ui().wb_picker);
    let vorher = t.h.state().view_ui().view;
    for p in [luecke, polster] {
        t.zeiger(p);
        t.knopf(p, true);
        for k in 1..=5 {
            t.zeiger(p + vec2(20.0 * k as f32, 12.0 * k as f32));
        }
        t.knopf(p + vec2(100.0, 60.0), false);
        t.ruhe();
        assert_eq!(t.h.state().view_ui().view, vorher, "geschwenkt von {p:?}");
    }
}

// ----- Ablegen -----

/// Abgelegte Datei, wie egui-winit sie liefert.
#[derive(Debug)]
struct Abgelegt(PathBuf);

impl DroppedFile for Abgelegt {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn abgelegt(p: &Path) -> egui::DroppedFileHandle {
    Arc::new(Abgelegt(p.to_path_buf()))
}

#[test]
fn ablegen_oeffnet_erste_datei() {
    let d = ordner("chrome-ablegen", &["a.jpg", "b.jpg"]);
    let mut t = app();
    let a = d.join("a.jpg");
    t.schritt(|i| i.dropped_files.push(abgelegt(&a)));
    t.warte_offen(&a);
}

#[test]
fn mehrere_ablegen_erste() {
    let d = ordner("chrome-mehrere", &["a.jpg", "b.jpg"]);
    let mut t = app();
    let (a, b) = (d.join("a.jpg"), d.join("b.jpg"));
    t.schritt(|i| {
        i.dropped_files.push(abgelegt(&b));
        i.dropped_files.push(abgelegt(&a));
    });
    t.warte_offen(&b);
    // Nur einmal geoeffnet, auch wenn weitere Frames folgen.
    let g = t.h.state().generation();
    for _ in 0..5 {
        t.step();
    }
    assert_eq!(t.h.state().generation(), g);
}

#[test]
fn ordner_ablegen_oeffnet_erstes_bild() {
    let d = ordner("chrome-ordner-ablegen", &["b10.jpg", "b2.jpg"]);
    std::fs::write(d.join("x.txt"), b"kein Bild").unwrap();
    let mut t = app();
    let dir = d.path().to_path_buf();
    t.schritt(|i| i.dropped_files.push(abgelegt(&dir)));
    t.warte_offen(&d.join("b2.jpg"));
}

#[test]
fn ziehen_hebt_hervor() {
    let d = ordner("chrome-ziehen", &["a.jpg"]);
    let mut t = app();
    let a = d.join("a.jpg");
    assert!(query_by_test_id(&t.h, ids::EDITOR_DROP_ZONE).is_none());
    t.schritt(|i| {
        i.hovered_files.push(HoveredFile {
            path: Some(a.clone()),
            ..Default::default()
        })
    });
    assert!(query_by_test_id(&t.h, ids::EDITOR_DROP_ZONE).is_some());
    t.schritt(|i| i.hovered_files.clear());
    assert!(query_by_test_id(&t.h, ids::EDITOR_DROP_ZONE).is_none());
}

// ----- Positionszeile -----

#[test]
fn ordnerposition_text() {
    let d = ordner("chrome-position", &["a.jpg", "b.jpg", "c.jpg"]);
    let mut t = app();
    t.app().open(d.join("b.jpg"));
    t.warte_offen(&d.join("b.jpg"));
    t.warte("Ordner gelesen", |a| a.position_text().contains(" von 3"));
    t.step();
    assert_eq!(t.text_von(ids::EDITOR_FOLDER_POSITION), "b.jpg · 2 von 3");
}

#[cfg(unix)]
#[test]
fn ordnerposition_nicht_lesbar() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("SKIP ordnerposition_nicht_lesbar (root)");
        return;
    }
    let d = ordner("chrome-position-nicht-lesbar", &["a.jpg", "b.jpg"]);
    // 0300: Dateien per Pfad erreichbar, Auflisten verboten.
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o300)).unwrap();
    let mut t = app();
    t.app().open(d.join("b.jpg"));
    t.warte_offen(&d.join("b.jpg"));
    for _ in 0..20 {
        t.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    let text = t.text_von(ids::EDITOR_FOLDER_POSITION);
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(text, "b.jpg · – von –");
}

#[cfg(not(unix))]
#[test]
fn ordnerposition_nicht_lesbar() {
    eprintln!("SKIP ordnerposition_nicht_lesbar (Windows)");
}

// ----- Dateidialog -----

#[test]
fn dialog_fehlt_banner() {
    let dialog = FakeDialog::neu(Err(DialogMissing));
    let fake = dialog.clone();
    let mut t = app_mit(move |deps| deps.file_dialog = Some(Box::new(fake)));
    t.klick_id(ids::EDITOR_OPEN_FILE);
    t.warte("Banner", |a| a.banner(BannerKind::DialogMissing).is_some());
    t.step();
    assert_eq!(
        t.h.state().banner(BannerKind::DialogMissing).unwrap().text,
        strings::ERR_DIALOG_MISSING
    );
    assert_eq!(t.text_von(ids::EDITOR_ERROR), strings::ERR_DIALOG_MISSING);
    assert_eq!(dialog.starts.lock().unwrap().len(), 1);
}

#[test]
fn dialog_startordner_letzter_ordner() {
    let d = ordner("chrome-dialog-start", &["a.jpg", "b.jpg"]);
    let dialog = FakeDialog::neu(Ok(Some(d.join("b.jpg"))));
    let fake = dialog.clone();
    let mut t = app_mit(move |deps| deps.file_dialog = Some(Box::new(fake)));
    let start = d.path().to_path_buf();
    t.app().update_settings(|s| s.set_last_folder(&start));
    t.klick_id(ids::EDITOR_OPEN_FILE);
    t.warte_offen(&d.join("b.jpg"));
    assert_eq!(*dialog.starts.lock().unwrap(), vec![Some(start)]);
    // Abbrechen (`None`) oeffnet nichts.
    let abbruch = FakeDialog::neu(Ok(None));
    let fake = abbruch.clone();
    let mut t = app_mit(move |deps| deps.file_dialog = Some(Box::new(fake)));
    t.klick_id(ids::EDITOR_OPEN_FILE);
    t.warte("Dialog gefragt", |_| {
        abbruch.starts.lock().unwrap().len() == 1
    });
    for _ in 0..5 {
        t.step();
    }
    assert_eq!(t.h.state().stage(), Stage::Empty);
    assert_eq!(*abbruch.starts.lock().unwrap(), vec![None]);
}

#[test]
fn letzter_ordner_beim_oeffnen() {
    let d = ordner("chrome-letzter-ordner", &["a.jpg"]);
    let konf = TempDir::new("chrome-letzter-ordner-konf");
    let datei = konf.join("settings.toml");
    let pfad = datei.clone();
    let mut t = app_mit(move |deps| deps.settings_path = Some(pfad));
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    assert_eq!(
        t.h.state().settings.last_folder.as_deref(),
        Some(d.path()),
        "im Speicher"
    );
    t.uhr.advance(5_000);
    t.warte("geschrieben", |_| datei.exists());
    let (gelesen, warnung) = Settings::load(Some(&datei));
    assert!(warnung.is_none());
    assert_eq!(gelesen.last_folder.as_deref(), Some(d.path()));
}

// ----- Befehle aus Knopf und Menue -----

fn undo_im_log(t: &T) -> usize {
    t.h.state()
        .dispatch_log()
        .iter()
        .filter(|c| **c == cmd::EDIT_UNDO)
        .count()
}

#[test]
fn knopf_und_menue_ueber_dispatch() {
    // Ohne Bild: keine Werkzeugleiste, Menueeintrag aus.
    let mut t = app();
    t.menue(Menu::Edit);
    assert!(
        menueeintrag(&t.h, strings::MENU_EDIT_UNDO)
            .accesskit_node()
            .is_disabled()
    );
    assert!(query_by_test_id(&t.h, ids::EDITOR_UNDO).is_none());

    // Mit Bild, ohne Bearbeitung: beides aus.
    let (mut t, _d) = bearbeitbar("chrome-dispatch");
    assert!(t.deaktiviert(ids::EDITOR_UNDO));
    assert!(t.deaktiviert(ids::EDITOR_REDO));
    t.menue(Menu::Edit);
    assert!(
        menueeintrag(&t.h, strings::MENU_EDIT_UNDO)
            .accesskit_node()
            .is_disabled()
    );
    t.schritt(|i| {
        i.events.push(Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
    });
    t.step();

    // Mit Bearbeitung: Knopf loest genau einmal aus.
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.ruhe();
    assert!(!t.deaktiviert(ids::EDITOR_UNDO));
    let n0 = undo_im_log(&t);
    t.klick_id(ids::EDITOR_UNDO);
    t.step();
    assert_eq!(undo_im_log(&t), n0 + 1);
    assert_eq!(t.h.state().state().adjustments.exposure, 0.0);

    // Menueeintrag ebenso.
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    t.ruhe();
    t.menue(Menu::Edit);
    let p = menueeintrag(&t.h, strings::MENU_EDIT_UNDO).rect().center();
    t.klick(p);
    t.step();
    assert_eq!(undo_im_log(&t), n0 + 2);
    assert_eq!(t.h.state().state().adjustments.exposure, 0.0);
}

#[test]
fn plugins_menue_leer() {
    let mut t = app();
    assert!(t.h.state().menu_model().entries(Menu::Plugins).is_empty());
    t.menue(Menu::Plugins);
    let n = t.h.get(by().label(strings::MENU_PLUGINS_NONE));
    assert!(n.accesskit_node().is_disabled());
}

#[test]
fn menue_zeigt_kuerzel() {
    let mut t = app();
    let modell = t.h.state().menu_model();
    let undo = modell
        .entries(Menu::Edit)
        .iter()
        .find(|e| e.id == cmd::EDIT_UNDO)
        .unwrap();
    assert_eq!(undo.shortcut.as_deref(), Some("Strg+Z"));
    t.menue(Menu::Edit);
    let n = menueeintrag(&t.h, strings::MENU_EDIT_UNDO);
    let label = n.accesskit_node().label().unwrap_or_default();
    assert!(label.contains("Strg+Z"), "Kuerzel im Eintrag: {label:?}");
}

// ----- Banner -----

#[test]
fn fehlerbanner_schliessen() {
    let d = ordner("chrome-fehler", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("fehlt.jpg"));
    t.warte("Fehler", |a| a.banner(BannerKind::Error).is_some());
    t.step();
    assert!(query_by_test_id(&t.h, ids::EDITOR_ERROR).is_some());
    t.klick_id(ids::EDITOR_ERROR_DISMISS);
    t.step();
    assert!(t.h.state().banner(BannerKind::Error).is_none());
    assert!(query_by_test_id(&t.h, ids::EDITOR_ERROR).is_none());
    // Ein neuer Fehler verschwindet mit dem naechsten Bild.
    t.app().open(d.join("fehlt2.jpg"));
    t.warte("Fehler", |a| a.banner(BannerKind::Error).is_some());
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    assert!(t.h.state().banner(BannerKind::Error).is_none());
    assert!(query_by_test_id(&t.h, ids::EDITOR_ERROR).is_none());
}

#[cfg(unix)]
#[test]
fn speicherstatus_text() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("SKIP speicherstatus_text (root)");
        return;
    }
    // Erfolg: kein Knoten.
    let (mut t, d) = bearbeitbar("chrome-speicher-ok");
    t.warte("Fingerabdruck", |a| {
        a.session().is_some_and(|s| s.fingerprint.is_some())
    });
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.ruhe();
    t.uhr.advance(5_000);
    let neben = d.join("a.jpg.lumen");
    t.warte("geschrieben", |_| neben.exists());
    t.step();
    assert!(query_by_test_id(&t.h, ids::AUTOSAVE_STATUS).is_none());

    // Fehler: Ordner schreibgeschuetzt, kein Ausweichordner.
    let d = ordner("chrome-speicher-fehler", &["a.jpg"]);
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.warte("Fingerabdruck", |a| {
        a.session().is_some_and(|s| s.fingerprint.is_some())
    });
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.ruhe();
    t.uhr.advance(5_000);
    t.warte("Fehler", |a| {
        a.autosave().status() != lumen::autosave::SaveStatus::Idle
    });
    t.step();
    let text = t.text_von(ids::AUTOSAVE_STATUS);
    let live = by_test_id(&t.h, ids::AUTOSAVE_STATUS)
        .accesskit_node()
        .live();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(text, strings::AUTOSAVE_FAILED);
    assert_eq!(live, Live::Polite);
}

#[cfg(not(unix))]
#[test]
fn speicherstatus_text() {
    eprintln!("SKIP speicherstatus_text (Windows)");
}

#[test]
fn banner_live_regionen() {
    // Fehler: Assertive.
    let d = ordner("chrome-live", &[]);
    let mut t = app();
    t.app().open(d.join("fehlt.jpg"));
    t.warte("Fehler", |a| a.banner(BannerKind::Error).is_some());
    t.step();
    assert_eq!(
        by_test_id(&t.h, ids::EDITOR_ERROR).accesskit_node().live(),
        Live::Assertive
    );

    // Dekodieren: Polite.
    halte_raw(&d.join("x.NEF"), 51);
    let mut t = app();
    t.app().open(d.join("x.NEF"));
    t.warte("Vorschau", |a| a.stage() == Stage::Preview);
    t.step();
    assert_eq!(t.text_von(ids::EDITOR_DECODING), strings::DECODING_RAW);
    assert_eq!(
        by_test_id(&t.h, ids::EDITOR_DECODING)
            .accesskit_node()
            .live(),
        Live::Polite
    );
    tor_oeffnen(51);
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);

    // HE und Kamera (Korpus): Polite.
    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_Z6III_HE.NEF") {
        let mut t = app();
        t.app().open(path);
        t.warte("HE", |a| a.stage() == Stage::He);
        t.step();
        let n = by_test_id(&t.h, ids::EDITOR_HE_NOTICE);
        assert_eq!(text(&n), strings::HE_NOTICE);
        assert_eq!(n.accesskit_node().live(), Live::Polite);
        assert!(query_by_test_id(&t.h, ids::EDITOR_CAMERA_INFO).is_none());
        checked += 1;
    }
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_D7100.NEF") {
        // Die App entfernt `..` aus dem Fixture-Pfad (`cli::absolute`).
        let path = lumen::cli::absolute(path);
        let mut t = app();
        t.app().open(path.clone());
        t.warte_offen(&path);
        let n = by_test_id(&t.h, ids::EDITOR_CAMERA_INFO);
        assert!(text(&n).contains("D7100"), "Kamera: {:?}", text(&n));
        assert_eq!(n.accesskit_node().live(), Live::Polite);
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 2, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("banner_live_regionen: Korpus geprueft {checked}");
}
