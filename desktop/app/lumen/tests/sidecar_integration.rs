//! Autosave in die Begleitdatei durch `LumenApp<FakeRenderer>` mit echten
//! Dateien (Plan Task 15, Spec „Begleitdatei `.lumen`“). Die Testuhr
//! steuert Entprellung und Wiederholung, Lesen und Schreiben laufen echt auf
//! `lumen-io`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::TempDir;
use egui_kittest::Harness;
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::folder::NavDir;
use lumen::render::FakeRenderer;
use lumen::session::{BannerKind, Stage};
use lumen::strings;
use lumen::ui::ids;
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::edit_state::ImageEditState;
use lumen_raw::OpenOptions;
use lumen_sidecar::{Fingerprint, ImageRef, SidecarFile, beside_path, to_bytes};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type App = LumenApp<FakeRenderer>;

struct T {
    h: Harness<'static, App>,
    uhr: Arc<FakeClock>,
}

fn app_mit(f: impl FnOnce(&mut AppDeps<FakeRenderer>)) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let u = uhr.clone();
    let h = Harness::builder()
        .with_size(egui::vec2(960.0, 600.0))
        .build_eframe(|cc| {
            let (r, _handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, u);
            f(&mut deps);
            LumenApp::new(cc, deps)
        });
    let mut t = T { h, uhr };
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

    /// Bild `p` offen und bearbeitbar.
    fn warte_offen(&mut self, p: &Path) {
        let p = p.to_path_buf();
        self.warte(&format!("{} bearbeitbar", p.display()), |a| {
            a.stage() == Stage::Editable && a.session().is_some_and(|s| s.path == p)
        });
    }

    fn warte_fingerabdruck(&mut self) {
        self.warte("Fingerabdruck", |a| {
            a.session().is_some_and(|s| s.fingerprint.is_some())
        });
    }

    /// Entprellung ablaufen lassen und warten, bis nichts mehr offen ist.
    fn speichern(&mut self, p: &Path) {
        self.uhr.advance(1_300);
        let p = p.to_path_buf();
        self.warte("gespeichert", |a| {
            a.autosave().get(&p).is_none_or(|e| !e.has_pending_work())
        });
    }

    fn exposure(&self) -> f64 {
        self.h.state().state().adjustments.exposure
    }

    fn banner_text(&self, k: BannerKind) -> Option<String> {
        self.h.state().banner(k).map(|b| b.text.clone())
    }

    fn klick(&mut self, id: &str) {
        self.step();
        common::by_test_id(&self.h, id).click();
        self.step();
        self.step();
    }

    /// Ein Verlaufsschub ist committet (Testuhr ueber 250 ms).
    fn verlauf_committen(&mut self) {
        self.uhr.advance(300);
        self.step();
    }
}

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(40, 30, |x, y| {
        image::Rgb([(x * 6) as u8, (y * 8) as u8, ((x + y) * 3) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

fn ordner(name: &str, dateien: &[&str]) -> TempDir {
    let d = TempDir::new(&format!("autosave-{name}"));
    for n in dateien {
        jpeg(&d.join(n));
    }
    d
}

fn fingerabdruck(p: &Path) -> Fingerprint {
    Fingerprint(Sha256::digest(std::fs::read(p).unwrap()).into())
}

/// Stand mit Belichtung `e`; `extra` aendert das JSON davor.
fn stand(e: f64, extra: impl FnOnce(&mut Value)) -> ImageEditState {
    let mut adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    adj["exposure"] = json!(e);
    let mut v = json!({ "adjustments": adj });
    extra(&mut v);
    serde_json::from_value(v).unwrap()
}

/// Schreibt eine Begleitdatei neben `foto` und liefert ihre Bytes.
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

fn passende_begleitdatei(foto: &Path, e: f64) -> Vec<u8> {
    let size = std::fs::metadata(foto).unwrap().len();
    begleitdatei(foto, size, fingerabdruck(foto), stand(e, |_| {}))
}

fn gelesen(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

fn belichtung_in(p: &Path) -> f64 {
    gelesen(p)["editState"]["adjustments"]["exposure"]
        .as_f64()
        .unwrap()
}

fn bak(p: &Path) -> PathBuf {
    let mut s = beside_path(p).into_os_string();
    s.push(".bak");
    PathBuf::from(s)
}

#[cfg(unix)]
fn ist_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[cfg(unix)]
fn chmod(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn hash_500(o: &mut OpenOptions) {
    o.__hash_delay = Duration::from_millis(500);
}

fn hash_3000(o: &mut OpenOptions) {
    o.__hash_delay = Duration::from_millis(3_000);
}

// ----- Tests -----

#[test]
fn bearbeitung_ueberlebt_bildwechsel() {
    let d = ordner("ueberlebt", &["A.jpg", "B.jpg"]);
    let (a, b) = (d.join("A.jpg"), d.join("B.jpg"));
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.warte("Ordnerliste", |x| x.position_text().ends_with("1 von 2"));
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    t.app().navigate(NavDir::Next, false);
    t.warte_offen(&b);
    assert_eq!(t.exposure(), 0.0, "B hat den Standard");
    t.warte("A gespeichert", |_| beside_path(&a).exists());
    assert_eq!(belichtung_in(&beside_path(&a)), 0.5);
    assert!(!beside_path(&b).exists(), "B nur angesehen");
    t.app().navigate(NavDir::Prev, false);
    t.warte_offen(&a);
    assert_eq!(t.exposure(), 0.5, "aus A.jpg.lumen");
}

/// Review Focus 3.
#[test]
fn wiederoeffnen_liest_nach_schreiben() {
    let d = ordner("wiederoeffnen", &["A.jpg"]);
    let a = d.join("A.jpg");
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    t.step();
    let g = t.h.state().generation();
    // Vor Ablauf der Entprellung dasselbe Bild erneut oeffnen.
    t.app().open(a.clone());
    assert_eq!(t.h.state().generation(), g + 1);
    t.warte_offen(&a);
    assert_eq!(t.exposure(), 0.7, "neu geladen = die Bearbeitung");
    assert_eq!(belichtung_in(&beside_path(&a)), 0.7);
    t.speichern(&a);
    assert_eq!(belichtung_in(&beside_path(&a)), 0.7);
}

/// Wie Review Focus 3, aber der Fingerabdruck kommt erst nach dem erneuten
/// Oeffnen: der Auftrag wartet, der eigene Stand bleibt trotzdem.
#[test]
fn wiederoeffnen_vor_dem_fingerabdruck() {
    let d = ordner("wiederoeffnen-hash", &["A.jpg"]);
    let a = d.join("A.jpg");
    let mut t = app_mit(|deps| deps.open_tweak = Some(hash_500));
    t.app().open(a.clone());
    t.warte_offen(&a);
    assert!(t.h.state().session().unwrap().fingerprint.is_none());
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    t.step();
    t.app().open(a.clone());
    t.warte_offen(&a);
    assert_eq!(t.exposure(), 0.7);
    t.warte("geschrieben", |_| beside_path(&a).exists());
    assert_eq!(belichtung_in(&beside_path(&a)), 0.7);
}

#[test]
fn konflikt_ohne_eigene_aenderung_laedt_neu() {
    let d = ordner("konflikt-neu", &["A.jpg"]);
    let a = d.join("A.jpg");
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.step();
    t.speichern(&a);
    assert_eq!(belichtung_in(&beside_path(&a)), 0.3);
    t.verlauf_committen();
    let p0 = t.h.state().state().past_len();
    // Fremdes Programm schreibt die Datei neu.
    passende_begleitdatei(&a, -0.8);
    t.h.event(egui::Event::WindowFocused(false));
    t.step();
    t.h.event(egui::Event::WindowFocused(true));
    t.warte("fremder Stand", |x| x.state().adjustments.exposure == -0.8);
    assert_eq!(
        t.banner_text(BannerKind::Sidecar).as_deref(),
        Some(strings::SIDECAR_CHANGED_RELOADED)
    );
    t.verlauf_committen();
    assert_eq!(t.h.state().state().past_len(), p0 + 1, "ein Undo-Schritt");
    t.app().undo();
    assert_eq!(t.exposure(), 0.3, "Strg+Z holt den eigenen Stand");
}

#[test]
fn konflikt_mit_eigener_aenderung_eigene_gewinnt() {
    let d = ordner("konflikt-eigen", &["A.jpg"]);
    let a = d.join("A.jpg");
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.step();
    t.speichern(&a);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.6);
    t.step();
    passende_begleitdatei(&a, -0.8);
    t.speichern(&a);
    assert_eq!(
        belichtung_in(&beside_path(&a)),
        0.6,
        "eigener Stand gewinnt"
    );
    assert_eq!(t.exposure(), 0.6);
    let b = t.h.state().banner(BannerKind::Sidecar).cloned().unwrap();
    assert_eq!(b.text, strings::SIDECAR_CHANGED_KEPT);
    assert_eq!(b.actions.len(), 1);
    assert_eq!(b.actions[0].label, strings::SIDECAR_TAKE_FOREIGN);
    t.klick(ids::SIDECAR_TAKE_FOREIGN);
    assert_eq!(t.exposure(), -0.8, "fremde Version uebernommen");
    assert!(t.h.state().banner(BannerKind::Sidecar).is_none());
    t.speichern(&a);
    assert_eq!(
        belichtung_in(&beside_path(&a)),
        -0.8,
        "danach normal gespeichert"
    );
}

#[test]
fn verborgene_werte_bleiben_beim_schreiben() {
    let d = ordner("verborgen", &["A.jpg"]);
    let a = d.join("A.jpg");
    let size = std::fs::metadata(&a).unwrap().len();
    let s = stand(0.1, |v| {
        v["adjustments"]["sharpness"] = json!(0.5);
        v["masks"] = json!([{"type": "linear",
            "mask": {"p1": {"u": 0.1, "v": 0.2}, "p2": {"u": 0.9, "v": 0.8}, "feather": 0.3},
            "localAdj": {"exposure": 0.5, "contrast": 0, "saturation": 0, "temperature": 0}}]);
        v["crop"] = json!({"x0": 0.1, "y0": 0.1, "x1": 0.8, "y1": 0.8});
    });
    let alt = begleitdatei(&a, size, fingerabdruck(&a), s);
    let alt: Value = serde_json::from_slice(&alt).unwrap();
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.step();
    t.speichern(&a);
    let neu = gelesen(&beside_path(&a));
    let (ae, ne) = (&alt["editState"], &neu["editState"]);
    assert_eq!(ne["adjustments"]["exposure"], json!(0.4));
    assert_eq!(
        ne["adjustments"]["sharpness"],
        ae["adjustments"]["sharpness"]
    );
    assert_eq!(ne["masks"], ae["masks"]);
    assert_eq!(ne["crop"], ae["crop"]);
    // Bytegleich: die Teilbaeume ergeben dieselbe Serialisierung.
    for k in ["masks", "crop"] {
        assert_eq!(
            serde_json::to_string(&ne[k]).unwrap(),
            serde_json::to_string(&ae[k]).unwrap()
        );
    }
}

#[cfg(unix)]
#[test]
fn nicht_lesbar_nie_ueberschreiben() {
    if ist_root() {
        eprintln!("SKIP nicht_lesbar_nie_ueberschreiben (root)");
        return;
    }
    let d = ordner("nicht-lesbar", &["A.jpg", "B.jpg"]);
    let daten = TempDir::new("autosave-nicht-lesbar-daten");
    let a = d.join("A.jpg");
    let vorher = passende_begleitdatei(&a, 0.2);
    chmod(&beside_path(&a), 0o000);
    let dd = daten.path().to_path_buf();
    let mut t = app_mit(move |deps| deps.data_dir = Some(dd));
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.warte_fingerabdruck();
    assert_eq!(
        t.banner_text(BannerKind::Sidecar).as_deref(),
        Some(strings::SIDECAR_UNREADABLE)
    );
    t.step();
    assert!(common::query_by_test_id(&t.h, ids::EDITOR_SIDECAR_NOTICE).is_some());
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.9);
    t.step();
    t.uhr.advance(5_000);
    t.step();
    t.warte("Ordnerliste", |x| x.position_text().ends_with("1 von 2"));
    t.app().navigate(NavDir::Next, false);
    t.warte_offen(&d.join("B.jpg"));
    let n = t.app().write_all_now();
    for _ in 0..20 {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    chmod(&beside_path(&a), 0o644);
    assert_eq!(n, 0, "beim Beenden nichts zu schreiben");
    assert_eq!(std::fs::read(beside_path(&a)).unwrap(), vorher);
    let ausweich = daten.join("sidecars");
    assert!(
        !ausweich.exists() || std::fs::read_dir(&ausweich).unwrap().next().is_none(),
        "nichts im Ausweichordner"
    );
    assert!(!bak(&a).exists());
}

#[cfg(not(unix))]
#[test]
fn nicht_lesbar_nie_ueberschreiben() {
    eprintln!("SKIP nicht_lesbar_nie_ueberschreiben (Windows)");
}

/// Begleitdatei mit falscher Groesse: „anderes Bild“.
fn anderes_bild(name: &str) -> (TempDir, PathBuf, Vec<u8>) {
    let d = ordner(name, &["A.jpg"]);
    let a = d.join("A.jpg");
    let size = std::fs::metadata(&a).unwrap().len();
    let b = begleitdatei(&a, size + 1, fingerabdruck(&a), stand(0.2, |_| {}));
    (d, a, b)
}

#[test]
fn anderes_bild_bak_beim_ersten_aendern() {
    let (_d, a, alt) = anderes_bild("anderes-bild");
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    assert_eq!(
        t.banner_text(BannerKind::Sidecar).as_deref(),
        Some(strings::SIDECAR_OTHER_IMAGE)
    );
    assert_eq!(t.exposure(), 0.0, "nicht angewendet");
    t.warte_fingerabdruck();
    t.uhr.advance(5_000);
    t.step();
    assert!(!bak(&a).exists(), "ohne Aenderung nichts");
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.step();
    t.speichern(&a);
    assert_eq!(std::fs::read(bak(&a)).unwrap(), alt);
    assert_eq!(belichtung_in(&beside_path(&a)), 0.3);
}

#[test]
fn knopf_trotzdem_anwenden() {
    let (_d, a, _alt) = anderes_bild("trotzdem-anwenden");
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.verlauf_committen();
    let p0 = t.h.state().state().past_len();
    t.klick(ids::SIDECAR_APPLY_ANYWAY);
    assert_eq!(t.exposure(), 0.2, "Stand der Begleitdatei");
    assert!(t.h.state().banner(BannerKind::Sidecar).is_none());
    t.verlauf_committen();
    assert_eq!(t.h.state().state().past_len(), p0 + 1);
    t.app().undo();
    assert_eq!(t.exposure(), 0.0);
}

/// Begleitdatei mit richtiger Groesse, aber fremdem Fingerabdruck; der
/// Nutzer aendert, bevor der Hash da ist.
fn fremd_mit_aenderung(name: &str) -> (TempDir, PathBuf, Vec<u8>, T) {
    let d = ordner(name, &["A.jpg"]);
    let a = d.join("A.jpg");
    let size = std::fs::metadata(&a).unwrap().len();
    let alt = begleitdatei(&a, size, Fingerprint([7; 32]), stand(0.2, |_| {}));
    let mut t = app_mit(|deps| deps.open_tweak = Some(hash_500));
    t.app().open(a.clone());
    t.warte_offen(&a);
    assert!(
        t.h.state().session().unwrap().fingerprint.is_none(),
        "Hash zu frueh"
    );
    assert_eq!(t.exposure(), 0.2, "vorlaeufig angewendet");
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.step();
    t.warte_fingerabdruck();
    t.step();
    let b = t.h.state().banner(BannerKind::Sidecar).cloned().unwrap();
    assert_eq!(b.text, strings::SIDECAR_MAYBE_OTHER_FILE);
    let labels: Vec<_> = b.actions.iter().map(|x| x.label).collect();
    assert_eq!(
        labels,
        [strings::SIDECAR_KEEP_ANYWAY, strings::SIDECAR_DISCARD]
    );
    // Bis zur Antwort wird nicht geschrieben.
    t.uhr.advance(5_000);
    for _ in 0..10 {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(std::fs::read(beside_path(&a)).unwrap(), alt);
    (d, a, alt, t)
}

#[test]
fn knopf_trotzdem_behalten() {
    let (_d, a, alt, mut t) = fremd_mit_aenderung("trotzdem-behalten");
    t.klick(ids::SIDECAR_KEEP_ANYWAY);
    t.warte("gesichert und geschrieben", |_| bak(&a).exists());
    t.speichern(&a);
    assert_eq!(std::fs::read(bak(&a)).unwrap(), alt);
    let neu = gelesen(&beside_path(&a));
    assert_eq!(neu["editState"]["adjustments"]["exposure"], json!(0.4));
    assert_eq!(
        neu["image"]["fingerprint"],
        json!(fingerabdruck(&a).to_string())
    );
    assert!(t.h.state().banner(BannerKind::Sidecar).is_none());
}

#[test]
fn knopf_verwerfen() {
    let (_d, a, alt, mut t) = fremd_mit_aenderung("verwerfen");
    t.verlauf_committen();
    let p0 = t.h.state().state().past_len();
    t.klick(ids::SIDECAR_DISCARD);
    assert_eq!(t.exposure(), 0.0, "Standard");
    t.verlauf_committen();
    assert_eq!(t.h.state().state().past_len(), p0 + 1);
    assert_eq!(
        t.banner_text(BannerKind::Sidecar).as_deref(),
        Some(strings::SIDECAR_OTHER_IMAGE)
    );
    t.uhr.advance(5_000);
    t.step();
    assert_eq!(std::fs::read(beside_path(&a)).unwrap(), alt, "noch nichts");
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.25);
    t.step();
    t.speichern(&a);
    assert_eq!(std::fs::read(bak(&a)).unwrap(), alt);
    assert_eq!(belichtung_in(&beside_path(&a)), 0.25);
}

#[cfg(unix)]
#[test]
fn schreibgeschuetzt_landet_im_ausweichordner() {
    if ist_root() {
        eprintln!("SKIP schreibgeschuetzt_landet_im_ausweichordner (root)");
        return;
    }
    let d = ordner("schreibgeschuetzt", &["A.jpg"]);
    let daten = TempDir::new("autosave-schreibgeschuetzt-daten");
    let a = d.join("A.jpg");
    chmod(d.path(), 0o555);
    let dd = daten.path().to_path_buf();
    let mut t = app_mit(move |deps| deps.data_dir = Some(dd));
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    t.speichern(&a);
    let daneben = beside_path(&a).exists();
    let ausweich: Vec<_> = std::fs::read_dir(daten.join("sidecars"))
        .map(|r| r.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    t.app().open(a.clone());
    t.warte_offen(&a);
    let wieder = t.exposure();
    chmod(d.path(), 0o755);
    assert!(!daneben, "nichts neben dem Foto");
    assert_eq!(ausweich.len(), 1, "eine Datei im Ausweichordner");
    assert_eq!(belichtung_in(&ausweich[0]), 0.5);
    assert_eq!(wieder, 0.5, "beim Wiederoeffnen gefunden");
    assert!(t.h.state().autosave().status() == lumen::autosave::SaveStatus::Idle);
}

#[cfg(not(unix))]
#[test]
fn schreibgeschuetzt_landet_im_ausweichordner() {
    eprintln!("SKIP schreibgeschuetzt_landet_im_ausweichordner (Windows)");
}

/// Review Task 15: dasselbe Bild erneut geoeffnet, bevor der Hash der ersten
/// Ladung da ist; Begleitdatei mit fremdem Fingerabdruck und eigene
/// Aenderung. Der Fingerabdruck der ersten Ladung darf die Frage nicht
/// still verbrauchen: das Banner erscheint mit dem der zweiten.
#[test]
fn wiederoeffnen_fremder_fingerabdruck_fragt() {
    let d = ordner("wiederoeffnen-fremd", &["A.jpg"]);
    let a = d.join("A.jpg");
    let size = std::fs::metadata(&a).unwrap().len();
    let alt = begleitdatei(&a, size, Fingerprint([7; 32]), stand(0.2, |_| {}));
    let mut t = app_mit(|deps| deps.open_tweak = Some(hash_500));
    t.app().open(a.clone());
    t.warte_offen(&a);
    assert!(t.h.state().session().unwrap().fingerprint.is_none());
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.step();
    let g = t.h.state().generation();
    t.app().open(a.clone());
    t.warte_offen(&a);
    assert_eq!(t.h.state().generation(), g + 1);
    assert!(
        t.h.state().session().unwrap().fingerprint.is_none(),
        "Hash der zweiten Ladung zu frueh"
    );
    assert_eq!(t.exposure(), 0.4, "eigener Stand bleibt");
    t.warte_fingerabdruck();
    t.step();
    assert_eq!(
        t.banner_text(BannerKind::Sidecar).as_deref(),
        Some(strings::SIDECAR_MAYBE_OTHER_FILE),
        "Frage sichtbar"
    );
    // Bis zur Antwort nichts geschrieben; „Trotzdem behalten“ schreibt.
    t.uhr.advance(5_000);
    t.step();
    assert_eq!(std::fs::read(beside_path(&a)).unwrap(), alt);
    t.klick(ids::SIDECAR_KEEP_ANYWAY);
    t.speichern(&a);
    assert_eq!(std::fs::read(bak(&a)).unwrap(), alt);
    assert_eq!(belichtung_in(&beside_path(&a)), 0.4);
}

/// Review Task 15: schreibgeschuetzter Ordner mit einer Begleitdatei
/// „anderes Bild“. Die Sicherung nach `.bak` scheitert am Schreibschutz;
/// geschrieben wird trotzdem, und zwar in den Ausweichordner. Die Datei
/// daneben bleibt unberuehrt.
#[cfg(unix)]
#[test]
fn schreibgeschuetzt_mit_anderem_bild_weicht_aus() {
    if ist_root() {
        eprintln!("SKIP schreibgeschuetzt_mit_anderem_bild_weicht_aus (root)");
        return;
    }
    let d = ordner("schreibgeschuetzt-anderes", &["A.jpg"]);
    let daten = TempDir::new("autosave-schreibgeschuetzt-anderes-daten");
    let a = d.join("A.jpg");
    let size = std::fs::metadata(&a).unwrap().len();
    // Alt genug, damit die neue Ausweichdatei beim Lesen gewinnt.
    let file = SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2020-01-01T00:00:00.000Z".into(),
        image: ImageRef::for_photo(&a, size + 1, fingerabdruck(&a), None),
        edit_state: stand(0.2, |_| {}),
    };
    let alt = to_bytes(&file);
    std::fs::write(beside_path(&a), &alt).unwrap();
    chmod(d.path(), 0o555);
    let dd = daten.path().to_path_buf();
    let mut t = app_mit(move |deps| deps.data_dir = Some(dd));
    t.app().open(a.clone());
    t.warte_offen(&a);
    let banner = t.banner_text(BannerKind::Sidecar);
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    // Ohne Panik warten: der Ordner muss vor jedem Assert wieder frei sein.
    t.uhr.advance(1_300);
    let bis = Instant::now() + Duration::from_secs(10);
    while Instant::now() < bis
        && t.h
            .state()
            .autosave()
            .get(&a)
            .is_some_and(|e| e.has_pending_work())
    {
        t.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let status = t.h.state().autosave().status();
    let daneben = std::fs::read(beside_path(&a)).unwrap();
    let bak_da = bak(&a).exists();
    let ausweich: Vec<_> = std::fs::read_dir(daten.join("sidecars"))
        .map(|r| r.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    chmod(d.path(), 0o755);
    assert_eq!(banner.as_deref(), Some(strings::SIDECAR_OTHER_IMAGE));
    assert_eq!(status, lumen::autosave::SaveStatus::Idle, "gespeichert");
    assert_eq!(daneben, alt, "Datei daneben unberuehrt");
    assert!(!bak_da, "keine Sicherung moeglich");
    assert_eq!(ausweich.len(), 1, "eine Datei im Ausweichordner");
    assert_eq!(belichtung_in(&ausweich[0]), 0.5);
}

#[cfg(not(unix))]
#[test]
fn schreibgeschuetzt_mit_anderem_bild_weicht_aus() {
    eprintln!("SKIP schreibgeschuetzt_mit_anderem_bild_weicht_aus (Windows)");
}

// ----- Final-Review 5: fremd geaenderte Begleitdatei eines anderen Bildes -----

/// Bild `A.jpg` offen, Belichtung 0,3 gespeichert; dann schreibt ein fremdes
/// Programm eine Begleitdatei mit `size`/`fp` und Belichtung -0,8, und das
/// Fenster bekommt den Fokus zurueck.
fn fremd_geaendert(
    name: &str,
    size_delta: u64,
    fp: Option<Fingerprint>,
) -> (TempDir, PathBuf, Vec<u8>, T) {
    let d = ordner(name, &["A.jpg"]);
    let a = d.join("A.jpg");
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.step();
    t.speichern(&a);
    assert_eq!(belichtung_in(&beside_path(&a)), 0.3);
    t.verlauf_committen();
    let size = std::fs::metadata(&a).unwrap().len() + size_delta;
    let fremd = begleitdatei(
        &a,
        size,
        fp.unwrap_or_else(|| fingerabdruck(&a)),
        stand(-0.8, |_| {}),
    );
    t.h.event(egui::Event::WindowFocused(false));
    t.step();
    t.h.event(egui::Event::WindowFocused(true));
    t.warte("Begleitdatei-Banner", |x| {
        x.banner(BannerKind::Sidecar).is_some()
    });
    (d, a, fremd, t)
}

/// Gemeinsame Erwartung: nicht still uebernommen, sondern Fall „anderes
/// Bild“ (Banner, „Trotzdem anwenden“, `.bak` vor dem ersten Schreiben).
fn nicht_still_uebernommen(a: &Path, fremd: &[u8], t: &mut T) {
    assert_eq!(
        t.banner_text(BannerKind::Sidecar).as_deref(),
        Some(strings::SIDECAR_OTHER_IMAGE)
    );
    assert_eq!(t.exposure(), 0.3, "fremder Stand nicht angewendet");
    t.klick(ids::SIDECAR_APPLY_ANYWAY);
    assert_eq!(t.exposure(), -0.8, "auf Wunsch uebernommen");
    t.speichern(a);
    assert_eq!(
        std::fs::read(bak(a)).unwrap(),
        fremd,
        "fremde Datei gesichert"
    );
    assert_eq!(belichtung_in(&beside_path(a)), -0.8);
}

#[test]
fn fremd_geaendert_andere_groesse_nicht_uebernommen() {
    let (_d, a, fremd, mut t) = fremd_geaendert("fremd-groesse", 1, None);
    nicht_still_uebernommen(&a, &fremd, &mut t);
}

#[test]
fn fremd_geaendert_anderer_fingerabdruck_nicht_uebernommen() {
    let (_d, a, fremd, mut t) = fremd_geaendert("fremd-fp", 0, Some(Fingerprint([7; 32])));
    nicht_still_uebernommen(&a, &fremd, &mut t);
}

/// Final-Review 2. Runde: fremd geaendert mit passender Groesse, der Hash
/// des Fotos fehlt noch (Stand wird vorlaeufig uebernommen); passt der Hash
/// dann nicht, bietet „Trotzdem anwenden“ den fremden Stand an, nicht den
/// beim Oeffnen gelesenen.
#[test]
fn fremd_geaendert_vor_dem_hash_bietet_fremden_stand_an() {
    let d = ordner("fremd-vor-hash", &["A.jpg"]);
    let a = d.join("A.jpg");
    passende_begleitdatei(&a, 0.2);
    let mut t = app_mit(|deps| deps.open_tweak = Some(hash_3000));
    t.app().open(a.clone());
    t.warte_offen(&a);
    assert_eq!(t.exposure(), 0.2, "Begleitdatei beim Oeffnen");
    let size = std::fs::metadata(&a).unwrap().len();
    begleitdatei(&a, size, Fingerprint([7; 32]), stand(-0.8, |_| {}));
    t.h.event(egui::Event::WindowFocused(false));
    t.step();
    t.h.event(egui::Event::WindowFocused(true));
    t.warte("vorlaeufig uebernommen", |x| {
        x.state().adjustments.exposure == -0.8
    });
    assert!(
        t.h.state().session().unwrap().fingerprint.is_none(),
        "Hash zu frueh"
    );
    t.warte_fingerabdruck();
    t.step();
    assert_eq!(
        t.banner_text(BannerKind::Sidecar).as_deref(),
        Some(strings::SIDECAR_OTHER_IMAGE)
    );
    assert_eq!(t.exposure(), 0.0, "Standard");
    t.klick(ids::SIDECAR_APPLY_ANYWAY);
    assert_eq!(t.exposure(), -0.8, "fremder Stand, nicht der beim Oeffnen");
}
