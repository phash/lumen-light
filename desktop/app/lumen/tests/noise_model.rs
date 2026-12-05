//! N5 Task 9: Lebenszyklus des Rauschmodells (Proxy vor `Editable`, voller
//! Decode nach `Full`), Entrauschen-Ziehbild (Ruling 15) und Fehler des
//! `Noise`-Auftrags ueber `LumenApp<FakeRenderer>` in kittest. Die Attrappe
//! liefert je Art und Generation ein eigenes Modell (`FakeHandle::set_noise`),
//! `hold_noise` haelt den `Noise`-Auftrag auf `lumen-prepare` an.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::TempDir;
use egui::vec2;
use egui_kittest::Harness;
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::{FakeHandle, FakeRenderer, PreparedKind, RenderCall, Renderer, Target};
use lumen::session::{BannerKind, Stage};
use lumen::ui::panels::{Gesture, PanelHost};
use lumen_gpu::{NOISE_CLASSES, NoiseModel};

type App = LumenApp<FakeRenderer>;

/// Modell der Attrappe: Proxy und voller Decode je Generation verschieden.
fn modell(kind: PreparedKind, generation: u64) -> NoiseModel {
    let basis = match kind {
        PreparedKind::Noise => 0.02,
        _ => 0.01,
    };
    #[allow(clippy::cast_precision_loss)]
    let s = basis + generation as f32 * 1e-4;
    NoiseModel {
        sigma: [[s; NOISE_CLASSES]; 3],
        ref_long_edge: 1000 + u32::try_from(generation).unwrap(),
    }
}

fn proxy_modell(generation: u64) -> NoiseModel {
    modell(PreparedKind::Proxy, generation)
}

fn voll_modell(generation: u64) -> NoiseModel {
    modell(PreparedKind::Noise, generation)
}

fn jpeg(path: &Path, w: u32, h: u32) {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

/// Begleitdatei mit passendem Fingerabdruck und den Reglern `werte`.
fn begleitdatei(foto: &Path, werte: &[(&str, f64)]) {
    let size = std::fs::metadata(foto).unwrap().len();
    let mut adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    for (k, v) in werte {
        adj[*k] = serde_json::json!(v);
    }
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

struct T {
    h: Harness<'static, App>,
    fake: FakeHandle,
    uhr: Arc<FakeClock>,
}

impl Drop for T {
    /// Ein angehaltener `Noise`-Auftrag darf das Beenden von `lumen-prepare`
    /// nicht blockieren.
    fn drop(&mut self) {
        self.fake.hold_noise(false);
    }
}

fn app_mit(groesse: egui::Vec2, f: impl FnOnce(&mut AppDeps<FakeRenderer>)) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let mut fake = None;
    let u = uhr.clone();
    let h = Harness::builder().with_size(groesse).build_eframe(|cc| {
        let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
        handle.set_noise(modell);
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

fn app_kante(kante: u32) -> T {
    app_mit(vec2(1200.0, 900.0), |d| d.proxy_edge_override = Some(kante))
}

impl T {
    fn app(&mut self) -> &mut App {
        self.h.state_mut()
    }

    fn step(&mut self) {
        self.h.step();
    }

    fn warte(&mut self, was: &str, mut ok: impl FnMut(&mut App) -> bool) {
        let bis = Instant::now() + Duration::from_secs(120);
        loop {
            self.h.step();
            if ok(self.h.state_mut()) {
                return;
            }
            assert!(
                Instant::now() < bis,
                "Zeit abgelaufen: {was} (Stufe {:?}, Banner {:?})",
                self.h.state().stage(),
                self.h.state().banners()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Frames mit fortschreitender Uhr (Verlauf, Tasten-Geste vorbei).
    fn ruhe(&mut self) {
        for _ in 0..2 {
            self.uhr.advance(400);
            for _ in 0..3 {
                self.step();
            }
        }
    }

    /// Ein paar Frames mit echter Wartezeit (Ergebnisse von Threads).
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn generation(&self) -> u64 {
        self.h.state().session().unwrap().generation
    }

    fn calls_ab(&self, n: usize) -> Vec<RenderCall> {
        self.fake.calls()[n..].to_vec()
    }

    fn oeffnen_bis_editable(&mut self, foto: &Path) {
        self.app().open(foto.to_path_buf());
        self.warte("bearbeitbar", |a| {
            a.stage() == Stage::Editable && a.image_rect().is_some()
        });
    }
}

/// Nach `Editable` rendern alle Aufrufe mit dem Proxy-Modell (die
/// Schaetzung laeuft im Proxy-Auftrag vor dem Upload).
#[test]
fn editable_setzt_proxy_modell() {
    let d = TempDir::new("nm-editable");
    let foto = d.join("a.jpg");
    jpeg(&foto, 400, 300);
    let mut t = app_kante(400);
    t.fake.hold_noise(true);
    t.oeffnen_bis_editable(&foto);
    t.ruhe();
    let g = t.generation();
    let calls = t.fake.calls();
    assert!(!calls.is_empty());
    for c in &calls {
        assert_eq!(c.params.noise, Some(proxy_modell(g)), "{:?}", c.target);
    }
    let n = t.h.state().noise_state().copied().expect("Rauschmodell");
    assert_eq!((n.generation, n.model, n.full), (g, proxy_modell(g), false));
    t.fake.hold_noise(false);
}

/// Das Modell aus dem vollen Decode ersetzt das Proxy-Modell mit genau einem
/// weiteren Render; nach `Editable` rendert nie etwas ohne Modell.
#[test]
fn full_ersetzt_modell_ein_render() {
    let d = TempDir::new("nm-full");
    let foto = d.join("a.jpg");
    jpeg(&foto, 400, 300);
    begleitdatei(&foto, &[("noiseReduction", 0.5)]);
    let mut t = app_kante(400);
    t.fake.hold_noise(true);
    t.oeffnen_bis_editable(&foto);
    t.warte("Full", |a| a.session().unwrap().full_available);
    t.ruhe();
    let g = t.generation();
    assert_eq!(t.h.state().state().adjustments.noise_reduction, 0.5);
    let n0 = t.fake.calls().len();
    assert!(n0 > 0);
    assert!(
        t.fake
            .calls()
            .iter()
            .all(|c| c.params.noise == Some(proxy_modell(g))),
        "vor dem vollen Modell nur das Proxy-Modell: {:?}",
        t.fake.calls()
    );
    t.fake.hold_noise(false);
    t.warte("volles Modell", |a| a.noise_state().is_some_and(|n| n.full));
    t.frames(10);
    t.ruhe();
    let neu = t.calls_ab(n0);
    assert_eq!(neu.len(), 1, "genau ein Render: {neu:?}");
    assert_eq!(neu[0].target, Target::Full);
    assert_eq!(neu[0].params.noise, Some(voll_modell(g)));
    assert!(t.fake.calls().iter().all(|c| c.params.noise.is_some()));
}

/// Ein spaeterer Proxy derselben Generation (Neuaufbau) ersetzt das volle
/// Modell nie.
#[test]
fn proxy_ersetzt_full_nie() {
    let d = TempDir::new("nm-proxy-nie");
    let foto = d.join("a.jpg");
    jpeg(&foto, 1200, 800);
    let mut t = app_mit(vec2(400.0, 300.0), |_| {});
    t.uhr.advance(1_000);
    t.step();
    t.oeffnen_bis_editable(&foto);
    t.warte("volles Modell", |a| a.noise_state().is_some_and(|n| n.full));
    let g = t.generation();
    // Groesseres Fenster: Proxy-Neuaufbau aus dem Vollbild.
    t.h.set_size(vec2(1000.0, 750.0));
    t.step();
    t.uhr.advance(300);
    t.step();
    let bis = Instant::now() + Duration::from_secs(60);
    while t
        .fake
        .installs()
        .iter()
        .filter(|k| **k == PreparedKind::Proxy)
        .count()
        < 2
    {
        assert!(Instant::now() < bis, "kein Neuaufbau");
        t.frames(1);
    }
    t.frames(10);
    t.ruhe();
    let n = t.h.state().noise_state().copied().unwrap();
    assert_eq!((n.generation, n.model, n.full), (g, voll_modell(g), true));
    assert_eq!(
        t.fake.calls().last().unwrap().params.noise,
        Some(voll_modell(g))
    );
}

/// Bildwechsel, waehrend die Schaetzung des alten Bildes laeuft: das Modell
/// der alten Generation wird verworfen (Review Focus 4).
#[test]
fn rauschmodell_alter_generation_verworfen() {
    let d = TempDir::new("nm-generation");
    let a = d.join("a.jpg");
    let b = d.join("b.jpg");
    jpeg(&a, 400, 300);
    jpeg(&b, 300, 400);
    begleitdatei(&b, &[("noiseReduction", 0.5)]);
    let mut t = app_kante(400);
    t.fake.hold_noise(true);
    t.oeffnen_bis_editable(&a);
    t.warte("Full A", |a| a.session().unwrap().full_available);
    let ga = t.generation();
    // Der Noise-Auftrag von A steckt in der Attrappe fest.
    let bis = Instant::now() + Duration::from_secs(60);
    let fake = t.fake.clone();
    while !fake.noise_jobs().contains(&ga) {
        assert!(Instant::now() < bis, "Noise-Auftrag von A kam nie an");
        t.frames(1);
    }
    t.app().open(b.clone());
    let gb = t.generation();
    assert_ne!(ga, gb);
    t.step();
    t.fake.hold_noise(false);
    t.warte("B bearbeitbar", |a| {
        a.stage() == Stage::Editable && a.image_rect().is_some()
    });
    t.warte("volles Modell B", |a| {
        a.noise_state().is_some_and(|n| n.full)
    });
    t.frames(10);
    t.ruhe();
    let n = t.h.state().noise_state().copied().unwrap();
    assert_eq!((n.generation, n.model), (gb, voll_modell(gb)));
    assert!(
        t.fake
            .calls()
            .iter()
            .all(|c| c.params.noise != Some(voll_modell(ga))),
        "Render mit dem Modell von A"
    );
    assert!(t.fake.noise_jobs().contains(&gb));
}

/// Tasten an den drei Entrauschen-Reglern rendern auf das Entrauschen-
/// Ziehbild (lange Kante 960), 250 ms nach der letzten Taste scharf;
/// Belichtung per Taste waehrend der Geste rendert auf das N4-Ziehbild.
#[test]
fn regler_tasten_entrauschen_nutzen_drag_proxy() {
    let d = TempDir::new("nm-tasten");
    let foto = d.join("a.jpg");
    jpeg(&foto, 2400, 1600);
    let mut t = app_kante(2400);
    t.oeffnen_bis_editable(&foto);
    t.ruhe();
    assert_eq!(
        t.h.state().renderer().texture(Target::Drag).map(|x| x.1),
        Some([1200, 800])
    );
    assert_eq!(
        t.h.state()
            .renderer()
            .texture(Target::DenoiseDrag)
            .map(|x| x.1),
        Some([960, 640])
    );
    for key in [
        "noiseReduction",
        "noiseReductionColor",
        "noiseReductionDetail",
    ] {
        let n0 = t.fake.calls().len();
        for i in 1..=4 {
            t.app().set(key, 0.1 * f64::from(i), Gesture::Key);
            t.uhr.advance(30);
            t.step();
        }
        assert!(t.h.state().drag_active(), "{key}: Ziehbild an");
        let waehrend = t.calls_ab(n0);
        assert!(!waehrend.is_empty(), "{key}");
        for c in &waehrend {
            assert_eq!(
                (c.target, c.size),
                (Target::DenoiseDrag, [960, 640]),
                "{key}"
            );
        }
        let n1 = t.fake.calls().len();
        t.uhr.advance(250);
        for _ in 0..3 {
            t.step();
        }
        let nach: Vec<Target> = t.calls_ab(n1).iter().map(|c| c.target).collect();
        assert_eq!(
            nach,
            vec![Target::Full],
            "{key}: ein scharfer Render danach"
        );
        assert!(!t.h.state().drag_active(), "{key}: Ziehbild aus");
        t.ruhe();
    }
    // Belichtung per Taste waehrend einer Entrauschen-Geste: N4-Ziehbild.
    t.app().set("noiseReduction", 0.3, Gesture::Key);
    t.step();
    let n0 = t.fake.calls().len();
    t.app().set("exposure", 0.4, Gesture::Key);
    t.step();
    let neu = t.calls_ab(n0);
    assert_eq!(neu.len(), 1, "{neu:?}");
    assert_eq!((neu[0].target, neu[0].size), (Target::Drag, [1200, 800]));
    t.ruhe();
    assert_eq!(t.fake.calls().last().unwrap().target, Target::Full);
}

/// Proxy mit langer Kante <= 960: kein eigenes Entrauschen-Ziehbild, das
/// Ziehen rendert wie `Drag` (hier ohne eigene Drag-Textur `out_full`);
/// bei Proxy 1600 ist das Drag-Bild schon 960 und wird genutzt.
#[test]
fn denoise_drag_ohne_eigene_textur() {
    for (w, h, kante, erwartet) in [(900, 600, 900, [900, 600]), (1600, 1200, 1600, [960, 720])] {
        let d = TempDir::new(&format!("nm-ohne-{kante}"));
        let foto = d.join("a.jpg");
        jpeg(&foto, w, h);
        let mut t = app_kante(kante);
        t.oeffnen_bis_editable(&foto);
        t.ruhe();
        assert_eq!(t.h.state().renderer().texture(Target::DenoiseDrag), None);
        assert_eq!(
            t.h.state().renderer().texture(Target::Drag).map(|x| x.1),
            (kante > 960).then_some(erwartet)
        );
        let n0 = t.fake.calls().len();
        t.app().set("noiseReduction", 0.2, Gesture::Key);
        t.step();
        let neu = t.calls_ab(n0);
        assert_eq!(neu.len(), 1, "{neu:?}");
        assert_eq!(
            (neu[0].target, neu[0].size),
            (Target::DenoiseDrag, erwartet)
        );
        t.ruhe();
    }
}

/// Fuenf Werte zwischen zwei `logic()`: genau ein Render mit dem letzten
/// (Ruling 2, „nur der neueste Wert zaehlt“).
#[test]
fn schnelle_folge_nur_letzter_wert() {
    let d = TempDir::new("nm-folge");
    let foto = d.join("a.jpg");
    jpeg(&foto, 400, 300);
    let mut t = app_kante(400);
    t.oeffnen_bis_editable(&foto);
    t.warte("volles Modell", |a| a.noise_state().is_some_and(|n| n.full));
    t.ruhe();
    let n0 = t.fake.calls().len();
    for i in 1..=5 {
        t.app()
            .set("noiseReduction", 0.1 * f64::from(i), Gesture::Key);
    }
    t.step();
    let neu = t.calls_ab(n0);
    assert_eq!(neu.len(), 1, "{neu:?}");
    assert!((neu[0].params.adjustments.noise_reduction - 0.5).abs() < 1e-12);
    t.ruhe();
}

/// Scheitert der `Noise`-Auftrag, ist das kein Fehler des Bildes: kein
/// Banner, das Bild bleibt bearbeitbar, das Proxy-Modell bleibt.
#[test]
fn noise_fehler_ist_kein_bildfehler() {
    let d = TempDir::new("nm-fehler");
    let foto = d.join("a.jpg");
    jpeg(&foto, 400, 300);
    let mut t = app_kante(400);
    t.fake
        .script_noise_error(lumen::render::RenderError::new("Schaetzung kaputt"));
    t.oeffnen_bis_editable(&foto);
    t.warte("Full", |a| a.session().unwrap().full_available);
    let g = t.generation();
    let bis = Instant::now() + Duration::from_secs(60);
    let fake = t.fake.clone();
    while !fake.noise_jobs().contains(&g) {
        assert!(Instant::now() < bis, "Noise-Auftrag kam nie an");
        t.frames(1);
    }
    t.frames(20);
    t.ruhe();
    assert_eq!(t.h.state().stage(), Stage::Editable);
    assert!(
        t.h.state().banner(BannerKind::Error).is_none(),
        "{:?}",
        t.h.state().banners()
    );
    let n = t.h.state().noise_state().copied().unwrap();
    assert_eq!((n.generation, n.model, n.full), (g, proxy_modell(g), false));
}
