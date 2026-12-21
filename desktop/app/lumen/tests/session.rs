//! Bildsitzung, Laden in Stufen, Ordner blaettern (Task 14) ueber
//! `LumenApp<FakeRenderer>` in kittest (ohne GPU, ohne Fenster).
//!
//! Bilder sind echte Temp-Dateien: JPEGs aus dem `image`-Crate, „RAW“ als
//! TIFF-Kopf mit Kennung `LUMENTEST`, den ein Test-Decoder (`TestDecoder`,
//! Prioritaet ueber LibRaw) bedient. So lassen sich Vorschau, Panik und ein
//! angehaltener Decode steuern. HE-Bilder kommen aus dem Korpus.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::TempDir;
use egui_kittest::Harness;
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::commands::CommandEnv;
use lumen::events::{AppEvent, OpenedImage};
use lumen::folder::NavDir;
use lumen::render::{FakeHandle, FakeRenderer, PreparedKind, RenderError, Renderer, Target};
use lumen::session::{BannerKind, RebuildTimer, Stage, proxy_rebuild_needed, raw_error_text};
use lumen::strings;
use lumen::ui::ids;
use lumen_core::adjustments::AdjustmentKey;
use lumen_raw::{
    Claim, DecodeMode, Decoder, DecoderRegistry, ImageSink, OpenOptions, PixelFormat, RawError,
    RawMeta, RawSource, TaskCx,
};

type App = LumenApp<FakeRenderer>;

// ----- Test-Decoder -----

/// Kennung im TIFF-Kopf: `II*\0LUMENTEST<modus><tor>`.
const KENNUNG: &[u8] = b"LUMENTEST";

/// Tore: ein Decode mit Modus `G` wartet, bis der Test sein Tor oeffnet.
fn tore() -> &'static (Mutex<HashMap<u8, bool>>, Condvar) {
    static T: OnceLock<(Mutex<HashMap<u8, bool>>, Condvar)> = OnceLock::new();
    T.get_or_init(Default::default)
}

fn tor_oeffnen(id: u8) {
    let (m, c) = tore();
    m.lock().unwrap().insert(id, true);
    c.notify_all();
}

fn tor_warten(id: u8, cx: &TaskCx) {
    let (m, c) = tore();
    let mut g = m.lock().unwrap();
    while !g.get(&id).copied().unwrap_or(false) && !cx.is_cancelled() {
        g = c.wait_timeout(g, Duration::from_millis(20)).unwrap().0;
    }
}

/// Eintritte in `decode` im Modus `H` (nur `hoechstens_zwei_decodes`).
static DECODE_EINTRITTE: AtomicUsize = AtomicUsize::new(0);

/// Tor fuer Modus `H`: wartet, ohne auf `cancel()` zu achten (ein Decoder,
/// der den Abbruch ignoriert, haelt seinen Platz bis zum Ende).
fn tor_warten_hart(id: u8) {
    let (m, c) = tore();
    let mut g = m.lock().unwrap();
    while !g.get(&id).copied().unwrap_or(false) {
        g = c.wait_timeout(g, Duration::from_millis(20)).unwrap().0;
    }
}

fn vorschau_jpeg() -> Vec<u8> {
    static J: OnceLock<Vec<u8>> = OnceLock::new();
    J.get_or_init(|| {
        let img =
            image::RgbImage::from_fn(32, 24, |x, y| image::Rgb([x as u8 * 8, y as u8 * 8, 90]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    })
    .clone()
}

struct TestDecoder;

impl TestDecoder {
    fn modus(src: &RawSource) -> (u8, u8, u8) {
        let h = src.head();
        let k = 4 + KENNUNG.len();
        (h[k], h[k + 1], h[k + 2])
    }
}

impl Decoder for TestDecoder {
    fn id(&self) -> &str {
        "lumen-test"
    }

    fn probe(&self, head: &[u8], _ext: &str) -> Claim {
        if head.len() >= 4 + KENNUNG.len() + 3 && &head[4..4 + KENNUNG.len()] == KENNUNG {
            Claim::Primary
        } else {
            Claim::No
        }
    }

    fn embedded_preview(&self, src: &RawSource, _min: u32) -> Result<Option<Vec<u8>>, RawError> {
        let (_, vorschau, _) = Self::modus(src);
        Ok((vorschau == b'V').then(vorschau_jpeg))
    }

    fn decode(
        &self,
        src: &RawSource,
        _mode: DecodeMode,
        cx: &TaskCx,
        out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        let (modus, _, tor) = Self::modus(src);
        match modus {
            b'P' => panic!("Test-Decoder: Panik wie bestellt"),
            b'G' => tor_warten(tor, cx),
            b'H' => {
                DECODE_EINTRITTE.fetch_add(1, Ordering::SeqCst);
                tor_warten_hart(tor);
            }
            _ => {}
        }
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        let buf = out.alloc(64, 48, PixelFormat::Rgb16)?;
        for (i, v) in buf.iter_mut().enumerate() {
            *v = (i % 4096) as u16 * 16;
        }
        Ok(RawMeta {
            make: "Lumen".to_owned(),
            model: "Testkamera".to_owned(),
            ..RawMeta::default()
        })
    }
}

fn registry() -> Arc<DecoderRegistry> {
    let mut r = DecoderRegistry::with_builtin();
    r.register(Arc::new(TestDecoder), 10);
    Arc::new(r)
}

/// „RAW“-Datei fuer den Test-Decoder: Modus (`N` normal, `G` Tor, `P` Panik,
/// `H` Tor ohne Abbruch), Vorschau (`V` ja, `-` nein), Tor-Nummer.
fn test_raw(path: &Path, modus: u8, vorschau: bool, tor: u8) {
    let mut b = b"II*\0".to_vec();
    b.extend_from_slice(KENNUNG);
    b.extend_from_slice(&[modus, if vorschau { b'V' } else { b'-' }, tor]);
    b.resize(256, 0);
    std::fs::write(path, b).unwrap();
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
    app_mit_groesse(egui::vec2(800.0, 600.0), f)
}

fn app_mit_groesse(groesse: egui::Vec2, f: impl FnOnce(&mut AppDeps<FakeRenderer>)) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let mut fake = None;
    let u = uhr.clone();
    let h = Harness::builder().with_size(groesse).build_eframe(|cc| {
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

    /// Schritte bis `ok` (echte Zeit), sonst Panik mit `was`.
    fn warte(&mut self, was: &str, max: Duration, mut ok: impl FnMut(&mut App) -> bool) {
        let bis = Instant::now() + max;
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

    fn warte_stufe(&mut self, s: Stage) {
        self.warte(&format!("Stufe {s:?}"), Duration::from_secs(60), |a| {
            a.stage() == s
        });
    }

    fn banner_text(&self, k: BannerKind) -> Option<String> {
        self.h.state().banner(k).map(|b| b.text.clone())
    }

    fn pfad(&self) -> Option<PathBuf> {
        self.h.state().session().map(|s| s.path.clone())
    }

    fn proxy_installs(&self) -> usize {
        self.fake
            .installs()
            .iter()
            .filter(|k| **k == PreparedKind::Proxy)
            .count()
    }
}

/// Ordnerinhalt (Namen) fuer Vorher/Nachher-Vergleiche.
fn inventar(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn ordner(name: &str, dateien: &[&str]) -> TempDir {
    let d = TempDir::new(name);
    for n in dateien {
        jpeg(&d.join(n), 40, 30);
    }
    d
}

// ----- Tests -----

#[test]
fn oeffnen_schreibt_nie() {
    let d = ordner("sitzung-schreibt-nie", &["a.jpg", "b.jpg"]);
    let vorher = inventar(d.path());
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_stufe(Stage::Editable);
    t.app().navigate(NavDir::Next, false);
    t.warte("b offen", Duration::from_secs(60), |a| {
        a.stage() == Stage::Editable && a.session().unwrap().path.ends_with("b.jpg")
    });
    drop(t);
    assert_eq!(inventar(d.path()), vorher);
}

fn hash_500(o: &mut OpenOptions) {
    o.__hash_delay = Duration::from_millis(500);
}

#[test]
fn bearbeitbar_ohne_fingerabdruck() {
    let d = ordner("sitzung-ohne-fp", &["a.jpg"]);
    let mut t = app_mit(|deps| deps.open_tweak = Some(hash_500));
    let start = Instant::now();
    t.app().open(d.join("a.jpg"));
    t.warte_stufe(Stage::Editable);
    assert!(
        t.h.state().session().unwrap().fingerprint.is_none(),
        "Fingerabdruck schon da nach {:?}",
        start.elapsed()
    );
    assert!(t.h.state().command_env().editable);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    assert_eq!(
        t.h.state().state().adjustments.exposure,
        0.5,
        "Regler aktiv"
    );
    t.warte("Fingerabdruck", Duration::from_secs(10), |a| {
        a.session().unwrap().fingerprint.is_some()
    });
}

#[test]
fn generation_verwirft_alte_ereignisse() {
    let d = TempDir::new("sitzung-generation");
    test_raw(&d.join("a.NEF"), b'N', true, 0);
    jpeg(&d.join("b.jpg"), 40, 30);
    let mut t = app();
    t.app().open(d.join("a.NEF"));
    t.app().open(d.join("b.jpg"));
    t.warte_stufe(Stage::Editable);
    for _ in 0..20 {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let a = t.h.state();
    assert!(a.session().unwrap().path.ends_with("b.jpg"));
    assert_eq!(a.generation(), 2);
    assert!(
        a.banner(BannerKind::CameraInfo).is_none(),
        "Kamera-Banner von a.NEF"
    );
    assert!(
        !t.fake.installs().contains(&PreparedKind::Preview),
        "Vorschau von a.NEF installiert"
    );
    assert_eq!(t.proxy_installs(), 1, "nur der Proxy von b");
}

/// Spec „Bildwechsel“ 4, Ruling 2: hoechstens ein aktiver und ein
/// auslaufender Decode; ein drittes Oeffnen wartet, es zaehlt nur das
/// zuletzt gewuenschte. Der Decoder ignoriert `cancel()`, haelt seinen Platz
/// also bis zum Tor: ein Loader ohne Platzgrenze traete hier in jeden
/// Decode ein.
#[test]
fn hoechstens_zwei_decodes() {
    const TOR: u8 = 11;
    let d = TempDir::new("sitzung-zwei-decodes");
    let pfade: Vec<PathBuf> = (0..10)
        .map(|i| {
            let p = d.join(format!("t{i}.NEF"));
            test_raw(&p, b'H', false, TOR);
            p
        })
        .collect();
    let mut t = app();
    DECODE_EINTRITTE.store(0, Ordering::SeqCst);
    let eintritte = || DECODE_EINTRITTE.load(Ordering::SeqCst);
    // Die ersten beiden belegen beide Plaetze; warten, bis ihr Decode
    // wirklich laeuft (ein vor `decode` abgebrochenes Oeffnen traete nie ein).
    for (i, p) in pfade.iter().take(2).enumerate() {
        t.app().open(p.clone());
        t.warte("Decode laeuft", Duration::from_secs(30), |_| {
            eintritte() == i + 1
        });
    }
    assert_eq!(t.h.state().loader_slots(), (true, true));
    for p in &pfade[2..] {
        t.app().open(p.clone());
        for _ in 0..5 {
            t.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            eintritte(),
            2,
            "drittes Oeffnen lief trotz belegter Plaetze"
        );
        assert_eq!(t.h.state().loader_slots(), (true, true));
        assert_eq!(
            t.h.state().loader_waiting(),
            Some(t.h.state().generation()),
            "wartend ist nicht die neueste Ladung"
        );
    }
    tor_oeffnen(TOR);
    t.warte("letztes Bild", Duration::from_secs(60), |a| {
        a.stage() == Stage::Editable && a.session().unwrap().path == pfade[9]
    });
    assert_eq!(t.h.state().loader_waiting(), None);
    assert_eq!(eintritte(), 3, "Decodes insgesamt");
}

#[test]
fn gehaltene_taste_150ms() {
    let namen = [
        "a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg", "g.jpg",
    ];
    let d = ordner("sitzung-gehalten", &namen);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte("Ordnerliste", Duration::from_secs(60), |a| {
        a.stage() == Stage::Editable && a.position_text().ends_with("1 von 7")
    });
    let g0 = t.h.state().generation();
    for _ in 0..5 {
        t.app().navigate(NavDir::Next, true);
        t.step();
        t.uhr.advance(20);
    }
    // letzter Schritt bei +80 ms, jetzt +100 ms
    assert!(t.h.state().position_text().starts_with("f.jpg"));
    assert!(t.h.state().position_text().ends_with("6 von 7"));
    assert_eq!(t.h.state().generation(), g0, "zu frueh geoeffnet");
    t.uhr.advance(129);
    t.step();
    assert_eq!(t.h.state().generation(), g0, "vor 150 ms geoeffnet");
    t.uhr.advance(1);
    t.step();
    assert_eq!(t.h.state().generation(), g0 + 1, "genau ein Oeffnen");
    assert_eq!(t.pfad(), Some(d.join("f.jpg")));
    t.uhr.advance(1_000);
    t.step();
    assert_eq!(t.h.state().generation(), g0 + 1);
    // Einzelner Druck oeffnet sofort.
    t.app().navigate(NavDir::Next, false);
    assert_eq!(t.h.state().generation(), g0 + 2);
    assert_eq!(t.pfad(), Some(d.join("g.jpg")));
}

#[test]
fn he_bild_nichts_bearbeitbar() {
    let mut checked = 0;
    for name in ["Nikon_Z6III_HE.NEF", "Nikon_Z6III_HEstar.NEF"] {
        let Some(path) = lumen_raw::testutil::fixture(name) else {
            continue;
        };
        let sidecar = lumen_sidecar::beside_path(&path);
        let vorher = sidecar.exists();
        let mut t = app();
        t.app().open(path.clone());
        t.warte(name, Duration::from_secs(120), |a| a.stage() == Stage::He);
        // Die Vorschau kommt vor dem Fehler; ihr Hochladen kann nachlaufen.
        t.warte("Vorschau", Duration::from_secs(10), |a| {
            a.renderer().preview_texture().is_some()
        });
        assert_eq!(
            t.banner_text(BannerKind::He).as_deref(),
            Some(lumen_raw::HE_UNSUPPORTED_MESSAGE)
        );
        assert!(!t.h.state().banner(BannerKind::He).unwrap().closable);
        assert!(t.h.state().banner(BannerKind::Error).is_none());
        assert_eq!(
            t.h.state().command_env(),
            CommandEnv {
                editor: true,
                library: false,
                selection: 1,
                editable: false,
                mask_counts: [0; 2],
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
            }
        );
        let vor = t.h.state().state().adjustments.clone();
        t.app().set_adjustment(AdjustmentKey::Exposure, 1.0);
        t.app().reset_all();
        assert_eq!(t.h.state().state().adjustments, vor, "{name}: bearbeitet");
        for _ in 0..10 {
            t.step();
        }
        drop(t);
        assert_eq!(sidecar.exists(), vorher, "{name}: Begleitdatei geschrieben");
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 2, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("he_bild_nichts_bearbeitbar: geprueft {checked}");
}

#[test]
fn fehlertexte_mit_umlauten() {
    use lumen_raw::RawCompression;
    let details = |basis: &str, d: &str| {
        format!(
            "{basis}{}{d}{}",
            strings::DETAILS_PREFIX,
            strings::DETAILS_SUFFIX
        )
    };
    let io = std::io::Error::other("kaputt");
    assert_eq!(
        raw_error_text(&RawError::Io(io)),
        Some(details(strings::ERR_IO, "kaputt"))
    );
    assert_eq!(
        raw_error_text(&RawError::Unsupported {
            detail: "xyz".into()
        }),
        Some(details(strings::ERR_UNSUPPORTED, "xyz"))
    );
    assert_eq!(
        raw_error_text(&RawError::Corrupt {
            code: -100009,
            detail: "abc".into()
        }),
        Some(details(strings::ERR_CORRUPT, "abc")),
        "negativer Code = kein LibRaw-Code"
    );
    assert_eq!(
        raw_error_text(&RawError::Corrupt {
            code: 4,
            detail: "abc".into()
        }),
        Some(details(strings::ERR_CORRUPT, "LibRaw 4: abc"))
    );
    assert_eq!(
        raw_error_text(&RawError::OutOfMemory),
        Some(strings::ERR_OUT_OF_MEMORY.to_owned())
    );
    assert_eq!(
        raw_error_text(&RawError::TooLarge {
            width: 20000,
            height: 10
        }),
        Some(details(strings::ERR_TOO_LARGE, "20000x10"))
    );
    assert_eq!(
        raw_error_text(&RawError::UnsupportedCompression(
            RawCompression::HighEfficiency
        )),
        Some(lumen_raw::HE_UNSUPPORTED_MESSAGE.to_owned())
    );
    assert_eq!(
        raw_error_text(&RawError::UnsupportedCompression(
            RawCompression::HighEfficiencyStar
        )),
        Some(lumen_raw::HE_UNSUPPORTED_MESSAGE.to_owned())
    );
    assert_eq!(
        raw_error_text(&RawError::UnsupportedCompression(RawCompression::Lossy)),
        Some(details(strings::ERR_COMPRESSION, "Lossy"))
    );
    assert_eq!(raw_error_text(&RawError::Cancelled), None);
    // Umlaute sind echt, nicht umschrieben.
    assert!(strings::ERR_UNSUPPORTED.contains("ü"));
    assert!(strings::ERR_CORRUPT.contains("ä"));
    assert!(strings::ERR_TOO_LARGE.contains("ß"));
}

#[test]
fn zu_grosse_textur_banner() {
    let d = TempDir::new("sitzung-textur");
    test_raw(&d.join("a.NEF"), b'G', true, 1);
    let mut t = app();
    t.app().open(d.join("a.NEF"));
    t.warte_stufe(Stage::Preview);
    let fehler = RenderError::from(lumen_gpu::GpuError::TextureTooLarge {
        width: 20000,
        height: 100,
        max: 16384,
    });
    assert!(fehler.text.starts_with(strings::ERR_TEXTURE_TOO_LARGE));
    t.fake.script_prepare_error(fehler.clone());
    tor_oeffnen(1);
    t.warte("Fehlerbanner", Duration::from_secs(30), |a| {
        a.banner(BannerKind::Error).is_some()
    });
    assert_eq!(t.banner_text(BannerKind::Error), Some(fehler.text));
    assert!(t.h.state().banner(BannerKind::Decoding).is_none());
    for _ in 0..10 {
        t.step();
    }
    assert_eq!(t.h.state().stage(), Stage::Preview);
}

#[test]
fn worker_panik_text() {
    let d = TempDir::new("sitzung-panik");
    test_raw(&d.join("a.NEF"), b'P', false, 0);
    let mut t = app();
    t.app().open(d.join("a.NEF"));
    t.warte("Panik-Banner", Duration::from_secs(30), |a| {
        a.banner(BannerKind::Error).is_some()
    });
    assert_eq!(
        t.banner_text(BannerKind::Error).as_deref(),
        Some(strings::ERR_WORKER_PANIC)
    );
    assert_eq!(t.h.state().stage(), Stage::Failed);
}

#[test]
fn dekodier_banner_texte() {
    let d = TempDir::new("sitzung-dekodier");
    test_raw(&d.join("a.NEF"), b'G', false, 2);
    jpeg(&d.join("b.jpg"), 40, 30);
    let mut t = app();
    t.app().open(d.join("a.NEF"));
    assert_eq!(
        t.banner_text(BannerKind::Decoding).as_deref(),
        Some(strings::DECODING_RAW)
    );
    for _ in 0..5 {
        t.step();
    }
    assert_eq!(t.h.state().stage(), Stage::Opening);
    assert!(common::query_by_test_id(&t.h, ids::EDITOR_DECODING).is_some());
    tor_oeffnen(2);
    t.warte_stufe(Stage::Editable);
    assert!(t.h.state().banner(BannerKind::Decoding).is_none());
    assert_eq!(
        t.banner_text(BannerKind::CameraInfo).as_deref(),
        Some("Lumen Testkamera")
    );

    t.app().open(d.join("b.jpg"));
    assert_eq!(
        t.banner_text(BannerKind::Decoding).as_deref(),
        Some(strings::DECODING_IMAGE)
    );
    t.warte_stufe(Stage::Editable);
    assert!(t.h.state().banner(BannerKind::Decoding).is_none());
    assert!(
        t.h.state().banner(BannerKind::CameraInfo).is_none(),
        "Kamera nur bei RAW"
    );
}

#[test]
fn fehlerbanner_schliessen_und_naechstes_bild() {
    let d = TempDir::new("sitzung-banner-schliessen");
    std::fs::write(d.join("a.jpg"), b"").unwrap();
    jpeg(&d.join("b.jpg"), 40, 30);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte("Fehler", Duration::from_secs(30), |a| {
        a.banner(BannerKind::Error).is_some()
    });
    assert!(t.h.state().banner(BannerKind::Error).unwrap().closable);
    assert!(common::query_by_test_id(&t.h, ids::EDITOR_ERROR_DISMISS).is_some());
    t.app().dismiss_banner(BannerKind::Error);
    assert!(t.h.state().banner(BannerKind::Error).is_none());
    // Neuer Fehler, dann naechstes Bild: weg.
    t.app().open(d.join("a.jpg"));
    t.warte("Fehler 2", Duration::from_secs(30), |a| {
        a.banner(BannerKind::Error).is_some()
    });
    t.warte("Liste", Duration::from_secs(30), |a| {
        a.position_text().ends_with("1 von 2")
    });
    t.app().navigate(NavDir::Next, false);
    assert!(t.h.state().banner(BannerKind::Error).is_none());
    t.warte_stufe(Stage::Editable);
    assert!(t.h.state().banner(BannerKind::Error).is_none());
}

#[test]
fn kaputte_datei_im_ordner_blaettern_geht_weiter() {
    let d = TempDir::new("sitzung-kaputt-einzeln");
    jpeg(&d.join("a.jpg"), 40, 30);
    std::fs::write(d.join("b.jpg"), b"").unwrap();
    jpeg(&d.join("c.jpg"), 40, 30);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte("a + Liste", Duration::from_secs(30), |a| {
        a.stage() == Stage::Editable && a.position_text().ends_with("1 von 3")
    });
    t.app().navigate(NavDir::Next, false);
    t.warte("Fehler b", Duration::from_secs(30), |a| {
        a.banner(BannerKind::Error).is_some()
    });
    assert_eq!(t.h.state().stage(), Stage::Failed);
    assert!(t.h.state().position_text().starts_with("b.jpg"));
    t.app().navigate(NavDir::Next, false);
    t.warte_stufe(Stage::Editable);
    assert_eq!(t.pfad(), Some(d.join("c.jpg")));
    assert!(t.h.state().banner(BannerKind::Error).is_none());
    drop(t);
    assert!(!d.join("b.jpg.lumen").exists());
}

#[test]
fn kaputte_datei_gehaltene_taste() {
    let d = TempDir::new("sitzung-kaputt-gehalten");
    jpeg(&d.join("a.jpg"), 40, 30);
    std::fs::write(d.join("b.jpg"), b"").unwrap();
    jpeg(&d.join("c.jpg"), 40, 30);
    let mut t = app_mit(|deps| deps.registry = Arc::new(DecoderRegistry::with_builtin()));
    t.app().open(d.join("a.jpg"));
    t.warte("a + Liste", Duration::from_secs(30), |a| {
        a.stage() == Stage::Editable && a.position_text().ends_with("1 von 3")
    });
    let g0 = t.h.state().generation();
    for _ in 0..3 {
        t.app().navigate(NavDir::Next, true);
        t.step();
        t.uhr.advance(30);
    }
    assert!(
        t.h.state().position_text().starts_with("c.jpg"),
        "{}",
        t.h.state().position_text()
    );
    assert_eq!(t.h.state().generation(), g0);
    // Schritte bei +0 und +30 ms, der dritte Druck am Rand ist keiner;
    // jetzt +90 ms, geoeffnet wird bei +180 ms.
    t.uhr.advance(89);
    t.step();
    assert_eq!(t.h.state().generation(), g0);
    t.uhr.advance(1);
    t.step();
    assert_eq!(t.h.state().generation(), g0 + 1, "genau ein Oeffnen");
    t.warte("c bearbeitbar", Duration::from_secs(5), |a| {
        a.stage() == Stage::Editable
    });
    assert_eq!(t.pfad(), Some(d.join("c.jpg")));
    assert_eq!(t.h.state().generation(), g0 + 1);
    drop(t);
    assert!(!d.join("b.jpg.lumen").exists());
}

#[test]
fn datei_verschwunden() {
    let d = ordner("sitzung-verschwunden", &["a.jpg", "b.jpg", "c.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte("a + Liste", Duration::from_secs(30), |a| {
        a.stage() == Stage::Editable && a.position_text().ends_with("1 von 3")
    });
    std::fs::remove_file(d.join("b.jpg")).unwrap();
    t.app().navigate(NavDir::Next, false);
    let erwartet = format!(
        "{}{}",
        strings::ERR_FILE_GONE_PREFIX,
        d.join("b.jpg").display()
    );
    t.warte("Banner", Duration::from_secs(30), |a| {
        a.banner(BannerKind::Error).is_some()
    });
    assert_eq!(t.banner_text(BannerKind::Error), Some(erwartet));
    t.warte("Liste neu", Duration::from_secs(30), |a| {
        a.position_text().ends_with("von 2")
    });
    // Position beim naechsten vorhandenen Nachbarn: weiter geht es mit c.
    t.app().navigate(NavDir::Next, false);
    t.warte_stufe(Stage::Editable);
    assert_eq!(t.pfad(), Some(d.join("c.jpg")));
    assert!(t.h.state().position_text().ends_with("2 von 2"));
}

#[cfg(unix)]
#[test]
fn ordner_nicht_lesbar_position_leer() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("SKIP ordner_nicht_lesbar_position_leer (root)");
        return;
    }
    let d = ordner("sitzung-nicht-lesbar", &["a.jpg", "b.jpg"]);
    // 0300: Dateien per Pfad erreichbar, Auflisten verboten.
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o300)).unwrap();
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_stufe(Stage::Editable);
    for _ in 0..20 {
        t.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    let text = t.h.state().position_text();
    let stufe = t.h.state().stage();
    t.app().navigate(NavDir::Next, false);
    let pfad = t.pfad();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(text, "a.jpg · – von –");
    assert_eq!(stufe, Stage::Editable);
    assert_eq!(pfad, Some(d.join("a.jpg")), "Blaettern ist aus");
}

#[cfg(not(unix))]
#[test]
fn ordner_nicht_lesbar_position_leer() {
    eprintln!("SKIP ordner_nicht_lesbar_position_leer (Windows)");
}

#[test]
fn start_ordner_erstes_bild() {
    let d = ordner("sitzung-start-ordner", &["b10.jpg", "b2.jpg"]);
    let p = d.path().to_path_buf();
    let mut t = app_mit(move |deps| deps.start.paths = vec![p]);
    t.warte_stufe(Stage::Editable);
    assert_eq!(t.pfad(), Some(d.join("b2.jpg")));
    t.warte("Liste", Duration::from_secs(10), |a| {
        a.position_text() == "b2.jpg · 1 von 2"
    });
}

#[test]
fn start_pfad_fehlt_leerzustand() {
    let d = TempDir::new("sitzung-start-fehlt");
    let fehlt = d.join("gibt-es-nicht.NEF");
    let f = fehlt.clone();
    let mut t = app_mit(move |deps| deps.start.paths = vec![f]);
    t.warte("Banner", Duration::from_secs(30), |a| {
        a.banner(BannerKind::Error).is_some()
    });
    assert_eq!(
        t.banner_text(BannerKind::Error),
        Some(format!(
            "{}{}",
            strings::ERR_FILE_NOT_FOUND_PREFIX,
            fehlt.display()
        ))
    );
    assert_eq!(t.h.state().command_env().selection, 0);
    assert!(t.h.state().renderer().texture(Target::Full).is_none());
    t.step();
    assert!(common::query_by_test_id(&t.h, ids::EDITOR_OPEN_FILE).is_some());

    let txt = d.join("notiz.txt");
    std::fs::write(&txt, b"kein Bild, nur Text").unwrap();
    let mut t = app_mit(move |deps| deps.start.paths = vec![txt]);
    t.warte("Banner", Duration::from_secs(30), |a| {
        a.banner(BannerKind::Error).is_some()
    });
    let text = t.banner_text(BannerKind::Error).unwrap();
    assert!(text.starts_with(strings::ERR_UNSUPPORTED), "{text}");
    assert_eq!(t.h.state().command_env().selection, 0);
    t.step();
    assert!(common::query_by_test_id(&t.h, ids::EDITOR_OPEN_FILE).is_some());
}

#[test]
fn minimiertes_fenster_baut_nicht_neu() {
    let uhr = FakeClock::new(0);
    use lumen::clock::Clock;
    let mut r = RebuildTimer::new();
    for _ in 0..=10 {
        r.on_size(uhr.now(), [0, 0], 1.0);
        assert_eq!(r.due(uhr.now()), None);
        uhr.advance(100);
    }
    r.on_size(uhr.now(), [0, 600], 1.0);
    r.on_size(uhr.now(), [800, 0], 1.0);
    assert_eq!(r.due(uhr.now()), None);
    let t0 = uhr.now();
    r.on_size(t0, [800, 600], 1.0);
    assert_eq!(r.due(t0 + 299), None);
    assert_eq!(r.due(t0 + 300), Some(800));
    assert_eq!(r.due(t0 + 600), None, "nur einmal");
    // Minimieren danach aendert nichts.
    r.on_size(t0 + 700, [0, 0], 1.0);
    assert_eq!(r.due(t0 + 2_000), None);
}

#[test]
fn dpr_wechsel_sofort() {
    let mut r = RebuildTimer::new();
    r.on_size(1_000, [800, 600], 1.0);
    assert_eq!(r.due(1_000), None);
    r.on_size(1_000, [800, 600], 2.0);
    assert_eq!(r.due(1_000), Some(1_600));
}

#[test]
fn neuaufbau_75_prozent() {
    assert!(proxy_rebuild_needed(2560, 1900));
    assert!(!proxy_rebuild_needed(2560, 1950));
    assert!(proxy_rebuild_needed(1600, 1700));
    assert!(!proxy_rebuild_needed(1600, 1600));
}

/// Haelt `Full` zurueck: der Weckruf von `lumen-open` blockiert beim
/// zweiten Aufruf (JPEG: `FileSize`, dann `Editable`), bis der Test das Tor
/// oeffnet. Der Decoder selbst kann `Full` nicht trennen (beide Stufen
/// entstehen aus demselben Decode).
fn full_zurueckhalten(o: &mut OpenOptions) {
    thread_local! {
        static AUFRUFE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    let innen = o.notify.clone();
    o.notify = Some(Arc::new(move || {
        if let Some(n) = &innen {
            n();
        }
        if std::thread::current().name() != Some("lumen-open") {
            return;
        }
        let n = AUFRUFE.with(|c| {
            c.set(c.get() + 1);
            c.get()
        });
        if n == 2 {
            tor_warten(9, &TaskCx::default());
        }
    }));
}

#[test]
fn neuaufbau_wartet_auf_full() {
    let d = TempDir::new("sitzung-neuaufbau-full");
    jpeg(&d.join("a.jpg"), 1200, 800);
    let mut t = app_mit_groesse(egui::vec2(400.0, 300.0), |deps| {
        deps.open_tweak = Some(full_zurueckhalten);
    });
    t.uhr.advance(1_000);
    t.step();
    t.app().open(d.join("a.jpg"));
    t.warte_stufe(Stage::Editable);
    assert_eq!(t.h.state().session().unwrap().proxy_edge, 400);
    assert_eq!(t.proxy_installs(), 1);
    assert!(!t.h.state().session().unwrap().full_available);
    t.h.set_size(egui::vec2(1000.0, 750.0));
    t.step();
    t.uhr.advance(300);
    t.step();
    assert_eq!(t.h.state().session().unwrap().proxy_edge, 1000);
    for _ in 0..20 {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(t.proxy_installs(), 1, "Neuaufbau ohne Full");
    tor_oeffnen(9);
    t.warte("zweiter Proxy", Duration::from_secs(30), |a| {
        a.session().unwrap().full_available
    });
    let bis = Instant::now() + Duration::from_secs(30);
    while t.proxy_installs() < 2 && Instant::now() < bis {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..20 {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(t.proxy_installs(), 2, "genau ein Neuaufbau");
}

#[test]
fn vorher_nach_neuaufbau_neu_gerendert() {
    let d = TempDir::new("sitzung-vorher-neuaufbau");
    jpeg(&d.join("a.jpg"), 1200, 800);
    let mut t = app_mit_groesse(egui::vec2(400.0, 300.0), |_| {});
    t.uhr.advance(1_000);
    t.step();
    t.app().open(d.join("a.jpg"));
    t.warte("Full", Duration::from_secs(30), |a| {
        a.stage() == Stage::Editable && a.session().unwrap().full_available
    });
    t.app().set_compare(true);
    t.step();
    let n0 = t.fake.calls().len();
    t.h.set_size(egui::vec2(1000.0, 750.0));
    t.step();
    t.uhr.advance(300);
    t.step();
    let bis = Instant::now() + Duration::from_secs(30);
    while t.proxy_installs() < 2 && Instant::now() < bis {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(t.proxy_installs(), 2);
    t.step();
    let neu: Vec<_> = t.fake.calls()[n0..].to_vec();
    assert_eq!(neu.len(), 2, "{neu:?}");
    assert_eq!(neu.iter().filter(|c| c.target == Target::Full).count(), 1);
    let vorher: Vec<_> = neu.iter().filter(|c| c.target == Target::Before).collect();
    assert_eq!(vorher.len(), 1);
    assert!(vorher[0].params.bypass);
}

/// Spec „Ansichtszustand“: Vergleich endet beim Bildwechsel (wie
/// `setCompareSnapshot(null)` im Web-Editor); das neue Bild rendert ohne
/// Vorher-Durchgang.
#[test]
fn vergleich_endet_beim_bildwechsel() {
    let d = ordner("sitzung-vergleich-wechsel", &["a.jpg", "b.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_stufe(Stage::Editable);
    t.app().set_compare(true);
    t.step();
    assert!(t.h.state().compare());
    let n0 = t.fake.calls().len();
    t.app().open(d.join("b.jpg"));
    assert!(
        !t.h.state().compare(),
        "Vergleich bleibt nach Bildwechsel an"
    );
    t.warte("b offen", Duration::from_secs(60), |a| {
        a.stage() == Stage::Editable && a.session().unwrap().path.ends_with("b.jpg")
    });
    let bis = Instant::now() + Duration::from_secs(30);
    while t.fake.calls().len() == n0 && Instant::now() < bis {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let neu: Vec<_> = t.fake.calls()[n0..].to_vec();
    assert!(!neu.is_empty(), "b nie gerendert");
    assert!(
        neu.iter().all(|c| c.target != Target::Before),
        "Vorher-Durchgang fuer b: {neu:?}"
    );
}

#[test]
fn ereignis_image_opened() {
    let d = ordner("sitzung-ereignis", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    assert!(
        !t.app()
            .events()
            .iter()
            .any(|e| matches!(e, AppEvent::ImageOpened(_)))
    );
    t.warte_stufe(Stage::Editable);
    for _ in 0..5 {
        t.step();
    }
    let geoeffnet: Vec<_> = t
        .app()
        .events()
        .into_iter()
        .filter(|e| matches!(e, AppEvent::ImageOpened(_)))
        .collect();
    assert_eq!(
        geoeffnet,
        [AppEvent::ImageOpened(OpenedImage {
            id: None,
            path: d.join("a.jpg")
        })]
    );
}

/// Begleitdatei fuer `foto` mit Standard-Reglern (ausser `regler`, Wire-
/// Namen), einer Maske, Zuschnitt, Winkel und Linse; echter Fingerabdruck
/// (ein fremder setzte den Stand ab Task 15 auf Standard zurueck).
fn begleitdatei_mit_geometrie(foto: &Path, regler: &[(&str, f64)]) {
    let size = std::fs::metadata(foto).unwrap().len();
    let mut adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    for (name, wert) in regler {
        adj[*name] = serde_json::json!(wert);
    }
    let linse = lumen_core::lens::LensCorrection {
        distortion: -0.3,
        vignette: 0.2,
        ..Default::default()
    };
    let edit: lumen_core::edit_state::ImageEditState = serde_json::from_value(serde_json::json!({
        "adjustments": adj,
        "masks": [{"type": "linear",
                   "mask": {"p1": {"u": 0.1, "v": 0.2}, "p2": {"u": 0.9, "v": 0.8}, "feather": 0.3},
                   "localAdj": {"exposure": 0.5, "contrast": 0, "saturation": 0, "temperature": 0}}],
        "crop": {"x0": 0.1, "y0": 0.1, "x1": 0.8, "y1": 0.8},
        "straightenAngle": 0.05,
        "lensCorrection": serde_json::to_value(linse).unwrap(),
        "lensProfileId": "nikon-d7100-dx-wide"
    }))
    .unwrap();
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
    std::fs::write(
        lumen_sidecar::beside_path(foto),
        lumen_sidecar::to_bytes(&file),
    )
    .unwrap();
}

#[test]
fn geometrie_und_masken_im_render_pfad() {
    // Masken, Zuschnitt, Winkel und Linse aus der Begleitdatei rendert die
    // App seit N4 selbst.
    let d = ordner("sitzung-geometrie-n4", &["a.jpg"]);
    let foto = d.join("a.jpg");
    begleitdatei_mit_geometrie(&foto, &[]);
    let mut t = app();
    t.app().open(foto);
    t.warte_stufe(Stage::Editable);
    t.step();
    let s = t.h.state().state();
    assert_eq!(s.masks.len(), 1);
    assert_eq!(s.crop_rect.x0, 0.1);
    assert_eq!(s.lens_correction.distortion, -0.3);
    let p = t.h.state().develop_params(false);
    assert_eq!(p.masks.len(), 1, "Masken im Render-Pfad");
    assert_eq!(p.geometry.crop.y1, 0.8);
    assert_eq!(p.geometry.straighten_angle, 0.05);
    assert_eq!(p.geometry.lens.vignette, 0.2);
}

#[test]
fn n5_bearbeitung_ohne_banner() {
    // N5 Task 9: Schaerfen, lokaler Kontrast und Entrauschen rendert die
    // App selbst; den Banner „ausstehende Stufen“ gibt es nicht mehr.
    let d = ordner("sitzung-n5-ohne-banner", &["a.jpg"]);
    let foto = d.join("a.jpg");
    begleitdatei_mit_geometrie(
        &foto,
        &[
            ("sharpness", 0.5),
            ("localContrast", 0.3),
            ("noiseReduction", 0.5),
        ],
    );
    let mut t = app();
    t.app().open(foto);
    t.warte_stufe(Stage::Editable);
    t.step();
    assert!(
        t.h.state().banners().is_empty(),
        "{:?}",
        t.h.state().banners()
    );
    let a = &t.h.state().state().adjustments;
    assert_eq!(
        (a.sharpness, a.local_contrast, a.noise_reduction),
        (0.5, 0.3, 0.5)
    );
}

/// Bild offen und bearbeitbar, Ereignisse geleert.
fn bearbeitbar(name: &str) -> (T, TempDir) {
    let d = ordner(name, &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_stufe(Stage::Editable);
    t.step();
    t.app().events();
    (t, d)
}

#[test]
fn edit_changed_je_schub() {
    let (mut t, _d) = bearbeitbar("sitzung-edit-changed");
    let zaehle = |t: &mut T| {
        t.app()
            .events()
            .iter()
            .filter(|e| matches!(e, AppEvent::EditChanged(_)))
            .count()
    };
    for i in 0..10 {
        t.app()
            .set_adjustment(AdjustmentKey::Exposure, f64::from(i) * 0.1);
        t.step();
        t.uhr.advance(30);
    }
    assert_eq!(zaehle(&mut t), 0, "mitten im Schub");
    t.uhr.advance(300);
    t.step();
    assert_eq!(zaehle(&mut t), 1);
    t.uhr.advance(300);
    for i in 0..3 {
        t.app()
            .set_adjustment(AdjustmentKey::Contrast, f64::from(i) * 0.1);
        t.step();
        t.uhr.advance(30);
    }
    t.uhr.advance(300);
    t.step();
    assert_eq!(zaehle(&mut t), 1, "zweiter Schub");
}

#[test]
fn interaction_je_schritt() {
    let (mut t, _d) = bearbeitbar("sitzung-interaction");
    let schritt = |t: &mut T, f: &dyn Fn(&mut App)| {
        t.uhr.advance(400);
        t.step();
        t.app().events();
        let jetzt = {
            use lumen::clock::Clock;
            t.uhr.now()
        };
        f(t.app());
        let ev: Vec<_> = t
            .app()
            .events()
            .into_iter()
            .filter(|e| matches!(e, AppEvent::Interaction(_)))
            .collect();
        assert_eq!(ev, [AppEvent::Interaction(jetzt)]);
    };
    schritt(&mut t, &|a| a.set_adjustment(AdjustmentKey::Exposure, 0.7));
    schritt(&mut t, &|a| a.undo());
    schritt(&mut t, &|a| a.redo());
    schritt(&mut t, &|a| a.reset_adjustment(AdjustmentKey::Exposure));
    assert_eq!(t.h.state().state().adjustments.exposure, 0.0);
}

/// APPEDITOR-9: Panik des Lade-Workers nach `Editable` laesst das Bild
/// bearbeitbar (Hinweis statt Fehlerzustand).
#[test]
fn panik_nach_bearbeitbar_bleibt_bearbeitbar() {
    let d = TempDir::new("sitzung-panik-spaet");
    jpeg(&d.join("a.jpg"), 64, 48);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_stufe(Stage::Editable);
    t.app().__loader_panic_end();
    t.step();
    assert_eq!(t.h.state().stage(), Stage::Editable);
    assert_eq!(
        t.banner_text(BannerKind::Error).as_deref(),
        Some(strings::ERR_WORKER_PANIC)
    );
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.step();
    assert_eq!(t.h.state().state().adjustments.exposure, 0.4);
}

/// APPEDITOR-4: nach einer Panik in `lumen-io` werden Bilder weiter
/// bearbeitbar (die Begleitdatei kommt).
#[test]
fn io_panik_oeffnen_geht_weiter() {
    let d = TempDir::new("sitzung-io-panik");
    jpeg(&d.join("a.jpg"), 64, 48);
    let mut t = app();
    t.app().__io_panic();
    t.step();
    t.app().open(d.join("a.jpg"));
    t.warte_stufe(Stage::Editable);
}

/// APPEDITOR-14: ein `Load`-Ergebnis einer alten Generation (verzoegertes
/// Lesen von `a`) kommt erst nach dem Wechsel zu `b` an; die App verwirft es
/// anhand der Generation. `b` ist eine Kopie von `a` (gleicher
/// Fingerabdruck), die Begleitdatei von `a` passte sonst auch zu `b`.
#[test]
fn alte_begleitdatei_nach_wechsel_ignoriert() {
    use lumen_sidecar::{Fingerprint, ImageRef, SidecarFile, beside_path};
    use sha2::{Digest, Sha256};
    let d = TempDir::new("sitzung-alte-begleitdatei");
    let a = d.join("a.jpg");
    let b = d.join("b.jpg");
    jpeg(&a, 40, 30);
    std::fs::copy(&a, &b).unwrap();
    let inhalt = std::fs::read(&a).unwrap();
    let mut stand = lumen_core::editor::EditorState::new();
    stand.adjustments.exposure = 1.0;
    let file = SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-12-01T10:00:00.000Z".into(),
        image: ImageRef::for_photo(
            &a,
            inhalt.len() as u64,
            Fingerprint(Sha256::digest(&inhalt).into()),
            None,
        ),
        edit_state: stand.to_edit_state(),
    };
    std::fs::write(beside_path(&a), lumen_sidecar::to_bytes(&file)).unwrap();
    let mut t = app();
    t.app().open(a.clone());
    t.warte_stufe(Stage::Editable);
    let alt = t.h.state().generation();
    let b2 = b.clone();
    t.app().open(b.clone());
    t.warte(
        "b bearbeitbar mit Begleitdatei-Antwort",
        Duration::from_secs(10),
        move |a| {
            a.stage() == Stage::Editable
                && a.session()
                    .is_some_and(|s| s.path == b2 && s.sidecar.is_some())
        },
    );
    for _ in 0..10 {
        t.step();
    }
    let vorher = format!("{:?}", t.h.state().session().unwrap().sidecar);
    // Verzoegertes Ergebnis fuer `a` (alte Generation) trifft jetzt ein.
    assert!(t.app().__io_send(lumen::io_worker::IoJob::Load {
        generation: alt,
        photo: a.clone(),
    }));
    for _ in 0..40 {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let app = t.h.state();
    let s = app.session().unwrap();
    assert!(s.path.ends_with("b.jpg"));
    assert_eq!(
        format!("{:?}", s.sidecar),
        vorher,
        "Begleitdatei von a uebernommen"
    );
    assert_eq!(app.state().adjustments.exposure, 0.0, "Stand von a auf b");
}

/// R2-APPEDITOR-7 (Ruling CORE-2): nicht endliche Werte an der
/// Aktionsgrenze verwerfen: Stand unveraendert, kein Verlaufsschritt.
#[test]
fn nan_wird_nicht_uebernommen() {
    let d = ordner("sitzung-nan", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_stufe(Stage::Editable);
    t.step();
    assert!(!t.h.state().state().can_undo());
    t.app().set_straighten_angle(f64::NAN);
    t.app()
        .set_adjustment(AdjustmentKey::Exposure, f64::INFINITY);
    t.app().set_crop_rect(lumen_core::transform::CropRect {
        x0: f64::NAN,
        y0: 0.0,
        x1: 1.0,
        y1: 1.0,
    });
    t.app()
        .set_lens_correction(lumen_core::editor::LensPartial {
            distortion: Some(f64::NEG_INFINITY),
            ..Default::default()
        });
    t.step();
    let s = t.h.state().state();
    assert_eq!(s.straighten_angle, 0.0);
    assert_eq!(s.adjustments.exposure, 0.0);
    assert_eq!(s.crop_rect.x0, 0.0);
    assert_eq!(s.lens_correction.distortion, 0.0);
    assert!(!s.can_undo(), "Verlaufsschritt fuer NaN");
    assert!(lumen_core::validate::Validate::validate(&s.to_edit_state()).is_ok());
}
