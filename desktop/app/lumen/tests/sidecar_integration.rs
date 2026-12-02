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

/// RAW-Decode im Debug-Test mit parallelen Tests dauert ueber 3 s.
fn hash_15000(o: &mut OpenOptions) {
    o.__hash_delay = Duration::from_millis(15_000);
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

// ----- N4 Task 17: Profil-Automatik beim Oeffnen, Rastermaske -----

use lumen::builtin_panels::lens_status_text;
use lumen_core::lens::LensCorrection;
use lumen_core::lens_profile::auto_lens;
use lumen_raw::{
    Claim, DecodeMode, Decoder, DecoderRegistry, ImageSink, LibRawDecoder, RawError, RawMeta,
    RawSource, TaskCx,
};

/// LibRaw mit Verzoegerung vor dem Decode: der Fingerabdruck kommt sicher
/// vor `Editable` (Fall d).
struct LangsamesLibRaw;

impl Decoder for LangsamesLibRaw {
    fn id(&self) -> &str {
        "langsam"
    }
    fn probe(&self, head: &[u8], ext: &str) -> Claim {
        LibRawDecoder.probe(head, ext)
    }
    fn embedded_preview(&self, src: &RawSource, min: u32) -> Result<Option<Vec<u8>>, RawError> {
        LibRawDecoder.embedded_preview(src, min)
    }
    fn decode(
        &self,
        src: &RawSource,
        mode: DecodeMode,
        cx: &TaskCx,
        out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        std::thread::sleep(Duration::from_millis(2_000));
        LibRawDecoder.decode(src, mode, cx, out)
    }
}

fn langsam(deps: &mut AppDeps<FakeRenderer>) {
    let mut r = DecoderRegistry::with_builtin();
    r.register(Arc::new(LangsamesLibRaw), 100);
    deps.registry = Arc::new(r);
}

/// Kopie eines Korpus-Bildes in einen eigenen Ordner (Begleitdateien landen
/// nie im Korpus); `None` = Fixture fehlt (SKIP).
fn korpus_kopie(name: &str, fixture: &str) -> Option<(TempDir, PathBuf)> {
    let quelle = lumen_raw::testutil::fixture(fixture)?;
    let d = TempDir::new(&format!("profil-{name}"));
    let ziel = d.join(fixture);
    std::fs::copy(quelle, &ziel).unwrap();
    Some((d, ziel))
}

/// Dateinamen im Ordner, sortiert.
fn dateien(d: &TempDir) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn lumen_name(foto: &Path) -> String {
    beside_path(foto)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// Erwartetes Profil fuer die Metadaten des offenen Bildes.
fn profil_fuer(t: &T) -> Option<(LensCorrection, &'static str)> {
    let m = t.h.state().session()?.meta.clone()?;
    auto_lens(Some(&m.make), Some(&m.model), m.focal_len.map(f64::from))
}

impl T {
    fn status(&self) -> String {
        lens_status_text(self.h.state().state())
    }

    fn past(&self) -> usize {
        self.h.state().state().past_len()
    }

    /// Entprellung und Wiederholungen ablaufen lassen (es darf nichts
    /// geschrieben werden).
    fn abwarten(&mut self) {
        for _ in 0..3 {
            self.uhr.advance(5_000);
            for _ in 0..10 {
                self.step();
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Profil der Automatik angewendet, ohne Override.
    fn pruefe_auto(&self, p: (LensCorrection, &'static str)) {
        let s = self.h.state().state();
        assert_eq!(s.lens_correction, p.0);
        assert_eq!(s.lens_profile_id.as_deref(), Some(p.1));
        assert!(!s.manual_lens_override);
        assert_eq!(self.status(), format!("{} (auto)", p.1));
    }
}

fn korpus_ende(test: &str, checked: usize, soll: usize) {
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, soll, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("{test}: Korpus geprueft {checked}");
}

/// (a) RAW ohne Begleitdatei: Automatik, nichts geschrieben, kein Undo.
#[test]
fn profil_ohne_datei_auto() {
    let mut checked = 0;
    if let Some((d, nef)) = korpus_kopie("a", "Nikon_D7100.NEF") {
        let nef = lumen::cli::absolute(nef);
        let mut t = app();
        t.app().open(nef.clone());
        t.warte_offen(&nef);
        let p = profil_fuer(&t).expect("D7100 hat ein Profil");
        assert!(p.1.starts_with("nikon-d7100-dx-"), "{}", p.1);
        t.pruefe_auto(p);
        t.warte_fingerabdruck();
        t.abwarten();
        t.pruefe_auto(p);
        assert_eq!(t.past(), 0, "kein Undo-Schritt");
        assert!(t.h.state().banner(BannerKind::Sidecar).is_none());
        assert_eq!(dateien(&d), ["Nikon_D7100.NEF"], "nichts geschrieben");
        assert!(!t.h.state().state().can_undo());
        checked += 1;
    }
    korpus_ende("profil_ohne_datei_auto", checked, 1);
}

/// (b) Passende Begleitdatei ohne Linse: die Datei gewinnt.
#[test]
fn profil_passende_datei_gewinnt() {
    let mut checked = 0;
    if let Some((d, nef)) = korpus_kopie("b", "Nikon_D7100.NEF") {
        let nef = lumen::cli::absolute(nef);
        let alt = passende_begleitdatei(&nef, 0.3);
        let mut t = app();
        t.app().open(nef.clone());
        t.warte_offen(&nef);
        t.warte_fingerabdruck();
        t.abwarten();
        assert!(profil_fuer(&t).is_some());
        assert_eq!(t.exposure(), 0.3);
        assert_eq!(t.status(), strings::LENS_NO_PROFILE);
        assert_eq!(
            t.h.state().state().lens_correction,
            LensCorrection::default()
        );
        assert_eq!(t.past(), 0);
        assert_eq!(std::fs::read(beside_path(&nef)).unwrap(), alt);
        assert_eq!(
            dateien(&d),
            ["Nikon_D7100.NEF".to_owned(), lumen_name(&nef)]
        );
        checked += 1;
    }
    korpus_ende("profil_passende_datei_gewinnt", checked, 1);
}

/// Begleitdatei mit passender Groesse, aber fremdem Fingerabdruck.
fn fremde_datei(nef: &Path) -> Vec<u8> {
    let size = std::fs::metadata(nef).unwrap().len();
    begleitdatei(nef, size, Fingerprint([7; 32]), stand(0.2, |_| {}))
}

/// Gemeinsames Ende von (c) und (d): `ForeignUnchanged` setzt den Stand mit
/// Automatik als Baseline, nichts wird geschrieben.
fn pruefe_fremd_unveraendert(t: &mut T, d: &TempDir, nef: &Path, alt: &[u8]) {
    t.step();
    let p = profil_fuer(t).unwrap();
    t.pruefe_auto(p);
    assert_eq!(t.exposure(), 0.0, "Standard statt fremdem Stand");
    assert_eq!(
        t.banner_text(BannerKind::Sidecar).as_deref(),
        Some(strings::SIDECAR_OTHER_IMAGE)
    );
    t.abwarten();
    t.pruefe_auto(p);
    assert_eq!(t.past(), 0);
    assert!(
        t.h.state()
            .autosave()
            .get(nef)
            .is_none_or(|e| !e.has_pending_work()),
        "Baseline = Stand mit Automatik"
    );
    assert_eq!(std::fs::read(beside_path(nef)).unwrap(), alt);
    assert_eq!(dateien(d), ["Nikon_D7100.NEF".to_owned(), lumen_name(nef)]);
}

/// (c) `Editable` vor dem Fingerabdruck, dann `ForeignUnchanged`.
#[test]
fn profil_editable_vor_fingerabdruck_fremd() {
    let mut checked = 0;
    if let Some((d, nef)) = korpus_kopie("c", "Nikon_D7100.NEF") {
        let nef = lumen::cli::absolute(nef);
        let alt = fremde_datei(&nef);
        let mut t = app_mit(|deps| deps.open_tweak = Some(hash_15000));
        t.app().open(nef.clone());
        t.warte_offen(&nef);
        assert!(
            t.h.state().session().unwrap().fingerprint.is_none(),
            "Hash zu frueh"
        );
        assert_eq!(t.exposure(), 0.2, "vorlaeufig der Dateistand");
        assert_eq!(t.status(), strings::LENS_NO_PROFILE);
        t.warte_fingerabdruck();
        pruefe_fremd_unveraendert(&mut t, &d, &nef, &alt);
        checked += 1;
    }
    korpus_ende("profil_editable_vor_fingerabdruck_fremd", checked, 1);
}

/// (d) Fingerabdruck vor `Editable` mit fremder Datei: wie (c).
#[test]
fn profil_fingerabdruck_vor_editable_fremd() {
    let mut checked = 0;
    if let Some((d, nef)) = korpus_kopie("d", "Nikon_D7100.NEF") {
        let nef = lumen::cli::absolute(nef);
        let alt = fremde_datei(&nef);
        let mut t = app_mit(langsam);
        t.app().open(nef.clone());
        t.warte("Fingerabdruck vor Editable", |a| {
            let s = a.session().unwrap();
            assert_ne!(s.stage, Stage::Editable, "Editable vor dem Hash");
            s.fingerprint.is_some()
        });
        t.warte_offen(&nef);
        pruefe_fremd_unveraendert(&mut t, &d, &nef, &alt);
        checked += 1;
    }
    korpus_ende("profil_fingerabdruck_vor_editable_fremd", checked, 1);
}

/// (e) „Verwerfen“ nach `ForeignChanged`: Stand mit Automatik, ein Schritt.
#[test]
fn profil_verwerfen_ein_undo() {
    let mut checked = 0;
    if let Some((_d, nef)) = korpus_kopie("e", "Nikon_D7100.NEF") {
        let nef = lumen::cli::absolute(nef);
        fremde_datei(&nef);
        let mut t = app_mit(|deps| deps.open_tweak = Some(hash_15000));
        t.app().open(nef.clone());
        t.warte_offen(&nef);
        assert!(t.h.state().session().unwrap().fingerprint.is_none());
        t.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
        t.step();
        t.warte_fingerabdruck();
        t.step();
        assert_eq!(
            t.banner_text(BannerKind::Sidecar).as_deref(),
            Some(strings::SIDECAR_MAYBE_OTHER_FILE)
        );
        t.verlauf_committen();
        let p0 = t.past();
        t.klick(ids::SIDECAR_DISCARD);
        let p = profil_fuer(&t).unwrap();
        t.pruefe_auto(p);
        assert_eq!(t.exposure(), 0.0);
        t.verlauf_committen();
        assert_eq!(t.past(), p0 + 1, "ein Undo-Schritt");
        t.app().undo();
        assert_eq!(t.exposure(), 0.4);
        checked += 1;
    }
    korpus_ende("profil_verwerfen_ein_undo", checked, 1);
}

/// (f) „Trotzdem anwenden“ nimmt den Dateistand komplett, auch das Fehlen
/// der Linse.
#[test]
fn profil_trotzdem_anwenden_nimmt_datei() {
    let mut checked = 0;
    if let Some((_d, nef)) = korpus_kopie("f", "Nikon_D7100.NEF") {
        let nef = lumen::cli::absolute(nef);
        let size = std::fs::metadata(&nef).unwrap().len();
        begleitdatei(&nef, size + 1, fingerabdruck(&nef), stand(0.2, |_| {}));
        let mut t = app();
        t.app().open(nef.clone());
        t.warte_offen(&nef);
        assert_eq!(
            t.banner_text(BannerKind::Sidecar).as_deref(),
            Some(strings::SIDECAR_OTHER_IMAGE)
        );
        let p = profil_fuer(&t).unwrap();
        t.pruefe_auto(p);
        assert_eq!(t.past(), 0);
        t.verlauf_committen();
        t.klick(ids::SIDECAR_APPLY_ANYWAY);
        assert_eq!(t.exposure(), 0.2);
        assert_eq!(t.status(), strings::LENS_NO_PROFILE);
        assert_eq!(
            t.h.state().state().lens_correction,
            LensCorrection::default()
        );
        checked += 1;
    }
    korpus_ende("profil_trotzdem_anwenden_nimmt_datei", checked, 1);
}

/// JPEG mit EXIF-Segment (nur Make und Model).
fn jpeg_mit_exif(path: &Path, make: &str, model: &str) {
    jpeg(path);
    let jpg = std::fs::read(path).unwrap();
    let mut daten = Vec::new();
    let mut eintraege = Vec::new();
    // TIFF-Kopf 8 + Zahl 2 + 2 Eintraege a 12 + naechstes IFD 4.
    let mut offset = 8 + 2 + 2 * 12 + 4;
    for (tag, s) in [(0x010f_u16, make), (0x0110, model)] {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        eintraege.extend_from_slice(&tag.to_le_bytes());
        eintraege.extend_from_slice(&2u16.to_le_bytes());
        eintraege.extend_from_slice(&(b.len() as u32).to_le_bytes());
        eintraege.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += b.len();
        daten.extend_from_slice(&b);
    }
    let mut tiff = b"II*\0".to_vec();
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&eintraege);
    tiff.extend_from_slice(&0u32.to_le_bytes());
    tiff.extend_from_slice(&daten);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&tiff);
    let mut neu = jpg[..2].to_vec();
    neu.extend_from_slice(&[0xff, 0xe1]);
    neu.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
    neu.extend_from_slice(&app1);
    neu.extend_from_slice(&jpg[2..]);
    std::fs::write(path, neu).unwrap();
}

/// (g) JPEG mit EXIF-Kamera D7100: nie Automatik (Format, nicht `RawMeta`).
#[test]
fn profil_jpeg_mit_d7100_exif_nie() {
    let d = ordner("profil-g", &[]);
    let a = d.join("A.jpg");
    jpeg_mit_exif(&a, "Nikon", "NIKON D7100");
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    let m = t.h.state().session().unwrap().meta.clone().unwrap();
    assert_eq!(
        (m.make.as_str(), m.model.as_str()),
        ("Nikon", "NIKON D7100")
    );
    assert!(profil_fuer(&t).is_some(), "EXIF allein wuerde passen");
    t.warte_fingerabdruck();
    t.abwarten();
    assert_eq!(t.status(), strings::LENS_NO_PROFILE);
    assert_eq!(
        t.h.state().state().lens_correction,
        LensCorrection::default()
    );
    assert_eq!(t.past(), 0);
    assert_eq!(dateien(&d), ["A.jpg"]);
}

/// Review Focus 4: Bildwechsel, bevor `Editable` des D7100 behandelt ist.
#[test]
fn bildwechsel_waehrend_profilautomatik() {
    let mut checked = 0;
    let (Some(quelle_d), Some(quelle_z)) = (
        lumen_raw::testutil::fixture("Nikon_D7100.NEF"),
        lumen_raw::testutil::fixture("Nikon_Z6III_lossless.NEF"),
    ) else {
        korpus_ende("bildwechsel_waehrend_profilautomatik", checked, 1);
        return;
    };
    let d = TempDir::new("profil-wechsel");
    let (d7100, z6) = (
        lumen::cli::absolute(d.join("Nikon_D7100.NEF")),
        lumen::cli::absolute(d.join("Nikon_Z6III_lossless.NEF")),
    );
    std::fs::copy(quelle_d, &d7100).unwrap();
    std::fs::copy(quelle_z, &z6).unwrap();
    let mut t = app();
    t.app().open(d7100.clone());
    t.step();
    assert_ne!(t.h.state().stage(), Stage::Editable);
    t.app().open(z6.clone());
    t.warte_offen(&z6);
    assert_eq!(profil_fuer(&t), None, "Z6III ohne Profil");
    t.warte_fingerabdruck();
    t.abwarten();
    assert_eq!(t.status(), strings::LENS_NO_PROFILE);
    assert_eq!(
        t.h.state().state().lens_correction,
        LensCorrection::default()
    );
    assert_eq!(t.past(), 0);
    let mut soll = vec![
        "Nikon_D7100.NEF".to_owned(),
        "Nikon_Z6III_lossless.NEF".to_owned(),
    ];
    soll.sort();
    assert_eq!(dateien(&d), soll, "nichts geschrieben");
    checked += 1;
    korpus_ende("bildwechsel_waehrend_profilautomatik", checked, 1);
}

/// Review Focus 3 auf App-Ebene: Rastermaske = neuere Version, Datei
/// unberuehrt, kein `.bak`.
#[test]
fn raster_begleitdatei_unberuehrt() {
    let d = ordner("raster", &["A.jpg"]);
    let a = d.join("A.jpg");
    let mut v: Value = serde_json::from_slice(&passende_begleitdatei(&a, 0.2)).unwrap();
    v["editState"]["masks"] = json!([{
        "type": "raster",
        "id": "r1",
        "mask": { "texture": "subject" },
        "localAdj": { "exposure": 0.5 }
    }]);
    let bytes = serde_json::to_vec_pretty(&v).unwrap();
    std::fs::write(beside_path(&a), &bytes).unwrap();
    let mtime = std::fs::metadata(beside_path(&a))
        .unwrap()
        .modified()
        .unwrap();
    let mut t = app();
    t.app().open(a.clone());
    t.warte_offen(&a);
    t.warte_fingerabdruck();
    assert_eq!(
        t.banner_text(BannerKind::Sidecar).as_deref(),
        Some(strings::SIDECAR_NEWER)
    );
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    t.abwarten();
    assert_eq!(std::fs::read(beside_path(&a)).unwrap(), bytes);
    assert_eq!(
        std::fs::metadata(beside_path(&a))
            .unwrap()
            .modified()
            .unwrap(),
        mtime
    );
    assert!(!bak(&a).exists());
    assert_eq!(dateien(&d), ["A.jpg".to_owned(), lumen_name(&a)]);
}
