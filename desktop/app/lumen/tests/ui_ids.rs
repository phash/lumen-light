//! Jede statische Test-ID kommt in einem Szenario vor und traegt dort einen
//! nicht leeren AccessKit-Namen (Spec „Barrierefreiheit“, Plan Task 19).
//! `ids_vollstaendig_abgedeckt` sorgt dafuer, dass eine neue ID ohne
//! Szenario auffaellt.

mod common;

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::{TempDir, by_test_id, step_with_hook};
use egui::{HoveredFile, RawInput, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;
use lumen::app::{AppDeps, LumenApp};
use lumen::builtin_panels::panel_id;
use lumen::clock::FakeClock;
use lumen::render::{FakeHandle, FakeRenderer};
use lumen::session::{BannerKind, Stage};
use lumen::ui::{Menu, ids};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::keys::cmd;
use lumen_plugin_api::ui::Widget;
use lumen_raw::{
    Claim, DecodeMode, Decoder, DecoderRegistry, ImageSink, OpenOptions, PixelFormat, RawError,
    RawMeta, RawSource, TaskCx,
};
use lumen_sidecar::{Fingerprint, ImageRef, SidecarFile, beside_path, to_bytes};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type App = LumenApp<FakeRenderer>;

// ----- Szenario-Listen -----

const LEERZUSTAND: &[&str] = &[
    ids::EDITOR_OPEN_FILE,
    ids::MENU_FILE,
    ids::MENU_EDIT,
    ids::MENU_VIEW,
    ids::MENU_PLUGINS,
    ids::MENU_HELP,
    ids::EDITOR_DROP_ZONE,
];

const BEARBEITBAR: &[&str] = &[
    ids::EDITOR_CANVAS,
    ids::EDITOR_BYPASS,
    ids::EDITOR_AUTO_TONE,
    ids::EDITOR_AUTO_WB,
    ids::EDITOR_COMPARE_TOGGLE,
    ids::EDITOR_WB_PICKER,
    ids::EDITOR_RESET_VIEW,
    ids::EDITOR_UNDO,
    ids::EDITOR_REDO,
    ids::EDITOR_HELP,
    ids::SECTION_LIGHT_TOGGLE,
    ids::SECTION_COLOR_TOGGLE,
    ids::SECTION_HSL_TOGGLE,
    ids::SECTION_CURVE_TOGGLE,
    ids::SECTION_DETAIL_TOGGLE,
    ids::HSL_PANEL,
    ids::HSL_RESET,
    ids::TONE_CURVE_PANEL,
    ids::TONE_CURVE_SVG,
    ids::TONE_CURVE_ADD_POINT,
    ids::TONE_CURVE_RESET,
    ids::EDITOR_RESET_ALL,
    ids::HISTOGRAM,
    ids::COMPARE_OVERLAY,
    ids::COMPARE_BAR,
    ids::EDITOR_FOLDER_POSITION,
];

const PV1: &[&str] = &[ids::PROCESS_VERSION_NOTICE, ids::PROCESS_VERSION_UPGRADE];
const HE: &[&str] = &[ids::EDITOR_HE_NOTICE];
const BEGLEITDATEI: &[&str] = &[
    ids::EDITOR_SIDECAR_NOTICE,
    ids::SIDECAR_APPLY_ANYWAY,
    ids::SIDECAR_KEEP_ANYWAY,
    ids::SIDECAR_DISCARD,
    ids::SIDECAR_TAKE_FOREIGN,
];
const FEHLER: &[&str] = &[ids::EDITOR_ERROR, ids::EDITOR_ERROR_DISMISS];
const DEKODIEREN: &[&str] = &[ids::EDITOR_DECODING];
const KAMERA: &[&str] = &[ids::EDITOR_CAMERA_INFO];
const SPEICHERSTATUS: &[&str] = &[ids::AUTOSAVE_STATUS];
const DIALOGE: &[&str] = &[
    ids::HELP_DIALOG,
    ids::HELP_CLOSE,
    ids::HELP_SINGLE_KEYS,
    ids::ABOUT_DIALOG,
    ids::ABOUT_CLOSE,
];
const NEUSTART: &[&str] = &[ids::EDITOR_RESTART_NOTICE];
const SOFTWARE: &[&str] = &[ids::EDITOR_SOFTWARE_NOTICE];
const BEENDEN: &[&str] = &[ids::QUIT_DIALOG, ids::QUIT_ANYWAY, ids::QUIT_CANCEL];
/// N4 Werkzeugleiste (Crop-Knopf, Gruppe 2).
const N4_LEISTE: &[&str] = &[
    ids::EDITOR_CROP_TOGGLE,
    ids::EDITOR_LINEAR_MASK_TOGGLE,
    ids::EDITOR_RADIAL_MASK_TOGGLE,
];
/// Ansage-Region (nach einer Ansage).
const ANSAGE: &[&str] = &[ids::EDITOR_ANNOUNCE];
/// N4 Seitenleiste: Geometrie und Objektiv (Sektionen offen).
const GEOMETRIE_OBJEKTIV: &[&str] = &[
    ids::GEOMETRY_SECTION,
    ids::GEOMETRY_SECTION_TOGGLE,
    ids::ASPECT_SELECT,
    ids::STRAIGHTEN_SLIDER,
    ids::AUTO_STRAIGHTEN,
    ids::EDITOR_RESET_GEOMETRY,
    ids::LENS_SECTION,
    ids::LENS_SECTION_TOGGLE,
    ids::LENS_PROFILE_STATUS,
    ids::LENS_DISTORTION_SLIDER,
    ids::LENS_VIGNETTE_SLIDER,
    ids::LENS_TCA_R_SLIDER,
    ids::LENS_TCA_B_SLIDER,
];
/// N4 Maskenliste und Lokal-Panel (Verlauf gewaehlt bzw. Radial gewaehlt).
/// Mit Overlay der gewaehlten Maske (Task 16).
const MASKEN_VERLAUF: &[&str] = &[
    ids::MASK_LIST,
    ids::LOCAL_MASK_SECTION,
    ids::EDITOR_RESET_MASK,
    ids::LINEAR_MASK_OVERLAY,
    ids::LINEAR_MASK_HANDLE_P1,
    ids::LINEAR_MASK_HANDLE_P2,
];
const MASKEN_RADIAL: &[&str] = &[
    ids::RADIAL_MASK_SECTION,
    ids::EDITOR_RESET_RADIAL,
    ids::RADIAL_MASK_OVERLAY,
    ids::RADIAL_MASK_HANDLE_CENTER,
    ids::RADIAL_MASK_HANDLE_RX,
    ids::RADIAL_MASK_HANDLE_RY,
];
/// N4 Crop-Overlay (Crop-Modus an).
const CROP: &[&str] = &[ids::CROP_OVERLAY, ids::CROP_MOVE];
/// N6 Hauptansicht mit Katalog: laden, dann geoeffnet.
const BIBLIOTHEK: &[&str] = &[
    ids::VIEW_LIBRARY,
    ids::VIEW_EDITOR,
    ids::LIBRARY_LOADING,
    ids::LIBRARY_HEADING,
];
/// N6 Raster mit Ansage und Fehlerzeile, Liste (Task 14).
const RASTER_LISTE: &[&str] = &[
    ids::IMAGE_GRID,
    ids::LIBRARY_ANNOUNCE,
    ids::LIBRARY_ERROR,
    ids::IMAGE_LIST,
];
/// N6 Katalog-Fehlerseiten und der Dialog „beschädigt“.
const KATALOG_SEITEN: &[&str] = &[
    ids::CATALOG_LOCKED,
    ids::CATALOG_QUIT,
    ids::CATALOG_NEWER,
    ids::CATALOG_FOREIGN,
    ids::CATALOG_MIGRATION_FAILED,
    ids::CATALOG_OPEN_FAILED,
    ids::CATALOG_CORRUPT,
    ids::CATALOG_RESTORE_BACKUP,
    ids::CATALOG_RECREATE,
];

#[test]
fn ids_vollstaendig_abgedeckt() {
    let mut abgedeckt: BTreeSet<&str> = BTreeSet::new();
    for liste in [
        LEERZUSTAND,
        BEARBEITBAR,
        PV1,
        HE,
        BEGLEITDATEI,
        FEHLER,
        DEKODIEREN,
        KAMERA,
        SPEICHERSTATUS,
        DIALOGE,
        NEUSTART,
        SOFTWARE,
        BEENDEN,
        N4_LEISTE,
        ANSAGE,
        GEOMETRIE_OBJEKTIV,
        MASKEN_VERLAUF,
        MASKEN_RADIAL,
        CROP,
        BIBLIOTHEK,
        RASTER_LISTE,
        KATALOG_SEITEN,
    ] {
        for id in liste {
            assert!(abgedeckt.insert(id), "{id} doppelt in den Szenarien");
        }
    }
    let alle: BTreeSet<&str> = ids::all_static().iter().copied().collect();
    assert_eq!(abgedeckt, alle);
    // Die N4-IDs, deren UI erst mit Task 14-16 kommt, stehen nicht in
    // `all_static` (sonst verlangte dieser Test ein Szenario dafuer).
    for id in ids::pending_ui() {
        assert!(!alle.contains(id), "{id} schon statisch");
    }
}

// ----- Angehaltener Test-Decoder (Vorschau sofort, Decode wartet) -----

const KENNUNG: &[u8] = b"LUMENIDSTEST";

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
        "lumen-ids-test"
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

// ----- Harness -----

struct T {
    h: Harness<'static, App>,
    uhr: Arc<FakeClock>,
}

fn app_mit(f: impl FnOnce(&mut AppDeps<FakeRenderer>, &FakeHandle)) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let u = uhr.clone();
    let h = Harness::builder()
        .with_size(vec2(1420.0, 1400.0))
        .with_step_dt(1.0 / 60.0)
        .build_eframe(|cc| {
            let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, u);
            deps.registry = registry();
            f(&mut deps, &handle);
            LumenApp::new(cc, deps)
        });
    let mut t = T { h, uhr };
    t.h.step();
    t
}

fn app() -> T {
    app_mit(|_, _| {})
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
                "Zeit abgelaufen: {was} (Stufe {:?}, Banner {:?})",
                self.h.state().stage(),
                self.h.state().banners()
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

    fn warte_fingerabdruck(&mut self) {
        self.warte("Fingerabdruck", |a| {
            a.session().is_some_and(|s| s.fingerprint.is_some())
        });
    }

    fn ruhe(&mut self) {
        for _ in 0..2 {
            self.uhr.advance(400);
            for _ in 0..3 {
                self.step();
            }
        }
    }

    /// Jede ID gibt es genau einmal, mit nicht leerem Namen (Label oder
    /// bei Text-Knoten der Wert); meldet alle Verstoesse auf einmal.
    fn pruefe<S: AsRef<str>>(&self, liste: &[S]) {
        let ohne: Vec<&str> = liste
            .iter()
            .map(AsRef::as_ref)
            .filter(|id| !self.hat_namen(id))
            .collect();
        assert!(ohne.is_empty(), "ohne AccessKit-Namen: {ohne:?}");
    }

    fn hat_namen(&self, id: &str) -> bool {
        let n = by_test_id(&self.h, id);
        n.accesskit_node()
            .label()
            .filter(|l| !l.trim().is_empty())
            .or_else(|| n.value().filter(|v| !v.trim().is_empty()))
            .is_some()
    }
}

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(400, 300, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

fn ordner(name: &str, dateien: &[&str]) -> TempDir {
    let d = TempDir::new(&format!("ids-{name}"));
    for f in dateien {
        jpeg(&d.join(f));
    }
    d
}

fn fingerabdruck(p: &Path) -> Fingerprint {
    Fingerprint(Sha256::digest(std::fs::read(p).unwrap()).into())
}

fn stand(extra: impl FnOnce(&mut Value)) -> ImageEditState {
    let adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    let mut v = json!({ "adjustments": adj });
    extra(&mut v);
    serde_json::from_value(v).unwrap()
}

/// Begleitdatei neben `foto`; liefert ihre Bytes.
fn begleitdatei(foto: &Path, size: u64, fp: Fingerprint, s: ImageEditState) -> Vec<u8> {
    let file = SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-11-30T10:00:00.000Z".into(),
        image: ImageRef::for_photo(foto, size, fp, None),
        edit_state: s,
    };
    let b = to_bytes(&file);
    std::fs::write(beside_path(foto), &b).unwrap();
    b
}

fn passend(foto: &Path, s: ImageEditState) -> Vec<u8> {
    let size = std::fs::metadata(foto).unwrap().len();
    begleitdatei(foto, size, fingerabdruck(foto), s)
}

fn hash_500(o: &mut OpenOptions) {
    o.__hash_delay = Duration::from_millis(500);
}

// ----- Szenarien -----

#[test]
fn ids_leerzustand() {
    let d = ordner("leer", &["a.jpg"]);
    let mut t = app();
    let a = d.join("a.jpg");
    t.schritt(|i| {
        i.hovered_files.push(HoveredFile {
            path: Some(a.clone()),
            ..Default::default()
        })
    });
    t.pruefe(LEERZUSTAND);
    for m in Menu::ALL {
        assert!(LEERZUSTAND.contains(&m.test_id()));
    }
}

#[test]
fn ids_bearbeitbar() {
    let d = ordner("bearbeitbar", &["a.jpg", "b.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.warte("Ordnerliste", |a| !a.position_text().is_empty());
    for p in panel_id::ALL {
        let bare =
            t.h.state()
                .panel_cache()
                .section(p)
                .is_some_and(|v| v.chrome == lumen::builtin_panels::SectionChrome::Bare);
        if !bare && !t.h.state().settings.section_open(p) {
            t.app().toggle_section(p);
        }
    }
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.ruhe();
    // Erzeugte IDs: jeder sichtbare Regler der Panels, HSL-Achsen, Punkte.
    let params: Vec<String> =
        t.h.state()
            .panel_cache()
            .descs()
            .flat_map(|d| d.nodes.iter())
            .filter(|n| n.visible)
            .filter_map(|n| match &n.widget {
                Widget::Slider { param, .. } => Some(param.clone()),
                _ => None,
            })
            .collect();
    assert_eq!(
        params.len(),
        11 + 8 + 5 + 1 + 4,
        "Licht, Farbe, HSL-Achse, Detail, Begradigen, Objektiv (Lokal leer): {params:?}"
    );
    let mut alle: Vec<String> = BEARBEITBAR
        .iter()
        .chain(GEOMETRIE_OBJEKTIV)
        .map(|s| s.to_string())
        .collect();
    for p in &params {
        let i = ids::param_ids(p);
        let slider = i.slider.unwrap_or_else(|| panic!("{p} ohne Test-ID"));
        alle.push(slider);
        alle.extend([i.value, i.thumb, i.row].into_iter().flatten());
    }
    for a in lumen_core::adjustments::HslAxisKind::ALL {
        alle.push(ids::hsl_axis(a));
    }
    alle.push(ids::tone_curve_point(0));
    alle.push(ids::tone_curve_point(1));
    assert!(alle.contains(&ids::slider(AdjustmentKey::Exposure)));
    // N5: alle Detail-Regler und „Lichter retten“, auch die zwei Desktop-Regler.
    for k in [
        AdjustmentKey::HighlightRecovery,
        AdjustmentKey::Sharpness,
        AdjustmentKey::LocalContrast,
        AdjustmentKey::NoiseReduction,
        AdjustmentKey::NoiseReductionDetail,
        AdjustmentKey::NoiseReductionColor,
    ] {
        for id in [ids::slider(k), ids::slider_value(k), ids::slider_thumb(k)] {
            assert!(alle.contains(&id), "{id}");
        }
    }
    t.pruefe(&alle);
}

#[test]
fn ids_pv1() {
    let d = ordner("pv1", &["a.jpg"]);
    let foto = d.join("a.jpg");
    passend(
        &foto,
        stand(|v| v["adjustments"]["processVersion"] = json!(1)),
    );
    let mut t = app();
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.ruhe();
    t.pruefe(PV1);
}

#[test]
fn ids_he() {
    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_Z6III_HE.NEF") {
        let mut t = app();
        t.app().open(path);
        t.warte("HE", |a| a.stage() == Stage::He);
        t.step();
        t.pruefe(HE);
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 1, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("ids_he: geprueft {checked}");
}

#[test]
fn ids_begleitdatei() {
    // Neuere Version: Hinweis ohne Knopf.
    let d = ordner("begleit-neuer", &["a.jpg"]);
    let foto = d.join("a.jpg");
    let b = passend(&foto, stand(|_| {}));
    let neu = String::from_utf8(b)
        .unwrap()
        .replace("\"lumenSidecar\": 1", "\"lumenSidecar\": 2");
    assert!(neu.contains("\"lumenSidecar\": 2"));
    std::fs::write(beside_path(&foto), neu).unwrap();
    let mut t = app();
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.warte("Banner", |a| a.banner(BannerKind::Sidecar).is_some());
    t.step();
    t.pruefe(&[ids::EDITOR_SIDECAR_NOTICE]);

    // Anderes Bild (falsche Groesse): „Trotzdem anwenden“.
    let d = ordner("begleit-anderes", &["a.jpg"]);
    let foto = d.join("a.jpg");
    let size = std::fs::metadata(&foto).unwrap().len();
    begleitdatei(&foto, size + 1, fingerabdruck(&foto), stand(|_| {}));
    let mut t = app();
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.warte("Banner", |a| a.banner(BannerKind::Sidecar).is_some());
    t.step();
    t.pruefe(&[ids::EDITOR_SIDECAR_NOTICE, ids::SIDECAR_APPLY_ANYWAY]);

    // Fremder Fingerabdruck nach eigener Aenderung: behalten/verwerfen.
    let d = ordner("begleit-fremd", &["a.jpg"]);
    let foto = d.join("a.jpg");
    let size = std::fs::metadata(&foto).unwrap().len();
    begleitdatei(&foto, size, Fingerprint([7; 32]), stand(|_| {}));
    let mut t = app_mit(|deps, _| deps.open_tweak = Some(hash_500));
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.step();
    t.warte_fingerabdruck();
    t.warte("Banner", |a| {
        a.banner(BannerKind::Sidecar)
            .is_some_and(|b| b.actions.len() == 2)
    });
    t.step();
    t.pruefe(&[
        ids::EDITOR_SIDECAR_NOTICE,
        ids::SIDECAR_KEEP_ANYWAY,
        ids::SIDECAR_DISCARD,
    ]);

    // Konflikt mit eigener Aenderung: „Fremde Version übernehmen“.
    let d = ordner("begleit-konflikt", &["a.jpg"]);
    let foto = d.join("a.jpg");
    let mut t = app();
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.step();
    t.uhr.advance(1_300);
    t.warte("gespeichert", |_| beside_path(&foto).exists());
    t.warte("nichts offen", |a| {
        a.autosave()
            .get(&d.join("a.jpg"))
            .is_none_or(|e| !e.has_pending_work())
    });
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.6);
    t.step();
    passend(&foto, stand(|v| v["adjustments"]["exposure"] = json!(-0.8)));
    t.uhr.advance(1_300);
    t.warte("Konflikt", |a| {
        a.banner(BannerKind::Sidecar)
            .is_some_and(|b| b.actions.len() == 1)
    });
    t.step();
    t.pruefe(&[ids::EDITOR_SIDECAR_NOTICE, ids::SIDECAR_TAKE_FOREIGN]);
}

#[test]
fn ids_fehler() {
    let d = ordner("fehler", &[]);
    let foto = d.join("leer.jpg");
    std::fs::write(&foto, b"").unwrap();
    let mut t = app();
    t.app().open(foto);
    t.warte("Fehler", |a| a.banner(BannerKind::Error).is_some());
    t.step();
    t.pruefe(FEHLER);
}

#[test]
fn ids_dekodieren() {
    let d = ordner("dekodieren", &[]);
    let foto = d.join("x.NEF");
    halte_raw(&foto, 61);
    let mut t = app();
    t.app().open(foto);
    t.warte("Vorschau", |a| a.stage() == Stage::Preview);
    t.step();
    t.pruefe(DEKODIEREN);
    tor_oeffnen(61);
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);
}

#[test]
fn ids_kamera() {
    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_D7100.NEF") {
        // Die App entfernt `..` aus dem Fixture-Pfad (`cli::absolute`).
        let path = lumen::cli::absolute(path);
        let mut t = app();
        t.app().open(path.clone());
        t.warte_offen(&path);
        t.pruefe(KAMERA);
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 1, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("ids_kamera: geprueft {checked}");
}

#[cfg(unix)]
#[test]
fn ids_speicherstatus() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("SKIP ids_speicherstatus (root)");
        return;
    }
    let d = ordner("speicherstatus", &["a.jpg"]);
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.ruhe();
    t.uhr.advance(5_000);
    t.warte("Fehler", |a| {
        a.autosave().status() != lumen::autosave::SaveStatus::Idle
    });
    t.step();
    let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.pruefe(SPEICHERSTATUS)));
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    if let Err(e) = ok {
        std::panic::resume_unwind(e);
    }
}

#[cfg(not(unix))]
#[test]
fn ids_speicherstatus() {
    eprintln!("SKIP ids_speicherstatus (Windows)");
}

#[test]
fn ids_dialoge() {
    let mut t = app();
    t.app().dispatch(cmd::HELP_SHORTCUTS).unwrap();
    t.step();
    t.step();
    t.pruefe(&[ids::HELP_DIALOG, ids::HELP_CLOSE, ids::HELP_SINGLE_KEYS]);
    t.app().dispatch(cmd::ESCAPE).unwrap();
    t.app().dispatch(cmd::HELP_ABOUT).unwrap();
    t.step();
    t.step();
    t.pruefe(&[ids::ABOUT_DIALOG, ids::ABOUT_CLOSE]);
    for id in DIALOGE {
        assert!(id.starts_with("shortcut-") || id.starts_with("about-"));
    }
}

/// App mit `FakeCatalog` (N6): Bibliothek als Startansicht.
fn app_mit_katalog() -> (T, common::fake_catalog::FakeCatalog) {
    let fake = common::fake_catalog::FakeCatalog::new();
    let port = std::cell::RefCell::new(Some(fake.port()));
    let t = app_mit(|deps, _| deps.catalog = port.borrow_mut().take());
    (t, fake)
}

fn geoeffnet() -> lumen_catalog::CatalogEvent {
    lumen_catalog::CatalogEvent::Opened(lumen_catalog::db::OpenInfo {
        catalog_uuid: "u".into(),
        created: true,
        migrated_from: None,
        backup: None,
        was_unclean: false,
    })
}

#[test]
fn ids_bibliothek() {
    let (mut t, fake) = app_mit_katalog();
    t.step();
    t.pruefe(&[ids::VIEW_LIBRARY, ids::VIEW_EDITOR, ids::LIBRARY_LOADING]);
    fake.push(geoeffnet());
    t.step();
    t.step();
    t.pruefe(&[ids::VIEW_LIBRARY, ids::VIEW_EDITOR, ids::LIBRARY_HEADING]);
}

#[test]
fn ids_raster_liste() {
    use lumen_catalog::CatalogEvent;
    use lumen_catalog::query::QueryResult;
    let (mut t, fake) = app_mit_katalog();
    t.step();
    fake.push(geoeffnet());
    t.step();
    let generation = fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            common::fake_catalog::Call::Query(_, g) => Some(*g),
            _ => None,
        })
        .unwrap();
    fake.push(CatalogEvent::QueryDone(QueryResult {
        generation,
        ids: vec![lumen_catalog::ImageId(1), lumen_catalog::ImageId(2)],
        filtered_total: 2,
        source_total: 2,
        hidden_last_import: 0,
    }));
    // Fehlgeschlagene Meta-Aenderung: Fehlerzeile und Ansage.
    fake.push(CatalogEvent::MetaDone {
        req: 1,
        result: Err("x".into()),
    });
    t.step();
    t.step();
    t.pruefe(&[ids::IMAGE_GRID, ids::LIBRARY_ANNOUNCE, ids::LIBRARY_ERROR]);
    t.h.state_mut()
        .update_settings(|s| s.library.view = lumen_core::library::view_prefs::LibraryView::List);
    t.step();
    t.step();
    t.pruefe(&[ids::IMAGE_LIST]);
}

#[test]
fn ids_katalog_seiten() {
    use lumen_catalog::{CatalogEvent, OpenError};
    let faelle: [(OpenError, &[&str]); 6] = [
        (OpenError::Locked, &[ids::CATALOG_LOCKED, ids::CATALOG_QUIT]),
        (
            OpenError::Newer { found: 2, known: 1 },
            &[ids::CATALOG_NEWER],
        ),
        (OpenError::Foreign, &[ids::CATALOG_FOREIGN]),
        (
            OpenError::Migration {
                step: 2,
                backup: "/d/backups/catalog-v1-20261205-101500.sqlite".into(),
                cause: "x".into(),
            },
            &[ids::CATALOG_MIGRATION_FAILED],
        ),
        (
            OpenError::Io("Zugriff verweigert".into()),
            &[ids::CATALOG_OPEN_FAILED],
        ),
        (
            OpenError::Corrupt {
                backup: Some("/d/backups/catalog-v1-20261205-101500.sqlite".into()),
            },
            &[
                ids::CATALOG_CORRUPT,
                ids::CATALOG_RESTORE_BACKUP,
                ids::CATALOG_RECREATE,
            ],
        ),
    ];
    for (fehler, liste) in faelle {
        let (mut t, fake) = app_mit_katalog();
        fake.push(CatalogEvent::OpenFailed(fehler));
        t.step();
        t.step();
        t.pruefe(liste);
    }
}

#[test]
fn ids_neustart() {
    let mut t = app_mit(|deps, _| deps.restarted = Some(1));
    t.step();
    t.pruefe(NEUSTART);
}

#[test]
fn ids_software() {
    let mut t = app_mit(|_, h| {
        h.set_adapter(lumen_gpu::AdapterSummary {
            name: "Microsoft Basic Render Driver".into(),
            device_type: wgpu::DeviceType::Cpu,
            backend: wgpu::Backend::Dx12,
            software: true,
        })
    });
    t.step();
    t.pruefe(SOFTWARE);
}

#[test]
fn ids_beenden() {
    let d = ordner("beenden", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.warte("Fingerabdruck und Ende", |a| {
        a.session()
            .is_some_and(|s| s.fingerprint.is_some() && s.finished)
    });
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    // Ordner weg: das Schreiben beim Beenden scheitert.
    std::fs::remove_dir_all(d.path()).unwrap();
    t.app().dispatch(cmd::FILE_QUIT).unwrap();
    t.warte("Dialog", |a| a.quit_dialog().is_some());
    t.step();
    t.pruefe(BEENDEN);
}

/// Maskenliste, Lokal-Panel und lokale Regler beider Arten.
#[test]
fn ids_masken() {
    use lumen_core::mask::{LocalAdjKey, MaskKind};
    let d = ordner("masken", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    let verlauf = t.app().add_mask(MaskKind::Linear).unwrap();
    t.app().add_mask(MaskKind::Radial).unwrap();
    t.app().select_mask(Some(&verlauf));
    t.ruhe();
    let regler = |k: MaskKind| -> Vec<String> {
        LocalAdjKey::ALL
            .map(Some)
            .into_iter()
            .chain([None])
            .map(|key| ids::local_slider(k, key))
            .collect()
    };
    let mut alle: Vec<String> = MASKEN_VERLAUF.iter().map(|s| s.to_string()).collect();
    alle.extend(regler(MaskKind::Linear));
    for i in 0..2 {
        alle.push(ids::mask_list_item(i));
        alle.push(ids::mask_list_delete(i));
    }
    t.pruefe(&alle);
    t.app().dispatch(cmd::MASK_ADD_RADIAL).unwrap();
    t.ruhe();
    let mut alle: Vec<String> = MASKEN_RADIAL.iter().map(|s| s.to_string()).collect();
    alle.extend(regler(MaskKind::Radial));
    t.pruefe(&alle);
}

/// Crop-Overlay mit Flaeche und acht Griffen (Task 15).
#[test]
fn ids_crop() {
    use lumen_core::transform::CropHandle;
    let d = ordner("crop", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE).unwrap();
    t.ruhe();
    let mut alle: Vec<String> = CROP.iter().map(|s| s.to_string()).collect();
    alle.extend(CropHandle::ALL.into_iter().map(ids::crop_handle));
    t.pruefe(&alle);
}

/// Plan Task 13: jede neue N4-ID der Werkzeugleiste und die Ansage-Region
/// stehen im AccessKit-Baum und tragen einen Namen; die Ansage ist `Polite`.
#[test]
fn alle_neuen_ids_mit_label() {
    let d = ordner("n4", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.ruhe();
    t.pruefe(N4_LEISTE);
    t.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE).unwrap();
    t.step();
    t.step();
    t.pruefe(ANSAGE);
    t.pruefe(N4_LEISTE);
    assert_eq!(
        by_test_id(&t.h, ids::EDITOR_ANNOUNCE)
            .accesskit_node()
            .live(),
        egui::accesskit::Live::Polite
    );
    t.app().dispatch(cmd::MASK_ADD_RADIAL).unwrap();
    t.step();
    t.step();
    t.pruefe(ANSAGE);
}
