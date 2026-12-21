//! Onboarding-Dialog (N10 Task 4): erscheint nur bei echten
//! Nutzereinstellungen, drei Seiten, Esc = Ueberspringen, `done` in den
//! Einstellungen, Wiederoeffnen ueber das Hilfe-Menue. N11 Task 4: erste
//! Seite „Lumen-Ordner“ beim Start ohne Katalog (`AwaitFolder`).

mod common;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::TempDir;
use common::fake_catalog::{FakeCatalog, FakeCatalogOpener};
use common::library::*;
use egui::{Key, Modifiers};
use lumen::app::{DialogMissing, FileDialogPort};
use lumen::strings;
use lumen::ui::ids;
use lumen_catalog::volumes::FakeVolumes;
use lumen_catalog::{OpenMode, VolumeInfo, VolumeKind};
use lumen_core::editor::keys::cmd;
use lumen_sidecar::app_dirs::{RootSource, StorageRoots};

/// Ordnerdialog, der die Aufrufe zaehlt.
struct ZaehlDialog(Arc<AtomicUsize>);

impl FileDialogPort for ZaehlDialog {
    fn pick(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(None)
    }
    fn pick_folder(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    }
}

/// Bibliothek mit Einstellungsdatei in `dir`; `inhalt` = vorhandene Datei.
fn mit(dir: &TempDir, inhalt: Option<&str>, pfad: bool) -> (L, Arc<AtomicUsize>) {
    let datei = dir.join("settings.toml");
    if let Some(t) = inhalt {
        std::fs::write(&datei, t).unwrap();
    }
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = Arc::clone(&n);
    let l = bibliothek_mit(
        2,
        Aufbau {
            deps: Box::new(move |d| {
                if pfad {
                    d.settings_path = Some(datei);
                }
                d.data_dir = Some(PathBuf::from("/daten/lumen"));
                d.file_dialog = Some(Box::new(ZaehlDialog(n2)));
            }),
            ..Aufbau::default()
        },
    );
    (l, n)
}

#[test]
fn erster_start_zeigt_dialog() {
    let d = TempDir::new("onb-erster");
    let (mut l, _) = mit(&d, None, true);
    assert!(l.a().onboarding_open());
    assert!(l.gibt(ids::ONBOARDING_DIALOG));
    assert!(l.gibt(ids::ONBOARDING_NEXT));
    assert!(l.gibt(ids::ONBOARDING_SKIP));
    assert!(!l.gibt(ids::ONBOARDING_BACK));
    assert!(
        l.text(ids::ONBOARDING_CATALOG_PATH)
            .contains("catalog.sqlite")
    );
    assert!(l.app().dialog_open());
}

#[test]
fn einstellungen_ohne_pfad_zeigen_keinen_dialog() {
    let d = TempDir::new("onb-ohne-pfad");
    let (l, _) = mit(&d, None, false);
    assert!(!l.a().onboarding_open());
    assert!(!l.gibt(ids::ONBOARDING_DIALOG));
}

#[test]
fn done_true_zeigt_keinen_dialog() {
    let d = TempDir::new("onb-done");
    let (l, _) = mit(&d, Some("[onboarding]\ndone = true\n"), true);
    assert!(!l.a().onboarding_open());
}

#[test]
fn weiter_zurueck_blaettert() {
    let d = TempDir::new("onb-blaettern");
    let (mut l, _) = mit(&d, None, true);
    l.klick_id(ids::ONBOARDING_NEXT);
    assert!(l.gibt(ids::ONBOARDING_BACK));
    assert!(l.gibt(ids::ONBOARDING_ADD_FOLDER));
    assert!(!l.gibt(ids::ONBOARDING_CATALOG_PATH));
    l.klick_id(ids::ONBOARDING_BACK);
    assert!(!l.gibt(ids::ONBOARDING_BACK));
    assert!(l.gibt(ids::ONBOARDING_CATALOG_PATH));
}

#[test]
fn ueberspringen_setzt_done_nicht_update() {
    let d = TempDir::new("onb-skip");
    let (mut l, _) = mit(&d, None, true);
    l.klick_id(ids::ONBOARDING_SKIP);
    assert!(!l.a().onboarding_open());
    assert!(l.a().settings.onboarding.done);
    assert_eq!(l.a().settings.update.check, None);
    assert!(!l.app().dialog_open());
}

#[test]
fn esc_ueberspringt() {
    let d = TempDir::new("onb-esc");
    let (mut l, _) = mit(&d, None, true);
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.a().onboarding_open());
    assert!(l.a().settings.onboarding.done);
    assert_eq!(l.a().settings.update.check, None);
}

#[test]
fn fertig_mit_haken_setzt_check_true() {
    let d = TempDir::new("onb-fertig");
    let (mut l, _) = mit(&d, None, true);
    l.klick_id(ids::ONBOARDING_NEXT);
    l.klick_id(ids::ONBOARDING_NEXT);
    assert!(l.gibt(ids::ONBOARDING_FINISH));
    assert!(!l.gibt(ids::ONBOARDING_NEXT));
    l.klick_id(ids::ONBOARDING_UPDATE_CHECK);
    assert_eq!(l.a().settings.update.check, Some(true));
    assert!(l.a().onboarding_open());
    l.klick_id(ids::ONBOARDING_FINISH);
    assert!(!l.a().onboarding_open());
    assert!(l.a().settings.onboarding.done);
    assert_eq!(l.a().settings.update.check, Some(true));
}

#[test]
fn ordner_knopf_dispatcht_import_und_bleibt_offen() {
    let d = TempDir::new("onb-ordner");
    let (mut l, n) = mit(&d, None, true);
    l.klick_id(ids::ONBOARDING_NEXT);
    l.klick_id(ids::ONBOARDING_ADD_FOLDER);
    for _ in 0..50 {
        if n.load(Ordering::SeqCst) > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        l.laufen(1);
    }
    assert_eq!(n.load(Ordering::SeqCst), 1, "Ordnerdialog nicht gestartet");
    l.laufen(2);
    assert!(l.a().onboarding_open());
}

#[test]
fn menue_oeffnet_wieder() {
    let d = TempDir::new("onb-menue");
    let (mut l, _) = mit(&d, Some("[onboarding]\ndone = true\n"), true);
    assert!(!l.a().onboarding_open());
    l.app().dispatch(cmd::HELP_ONBOARDING).unwrap();
    l.laufen(2);
    assert!(l.a().onboarding_open());
    assert!(l.gibt(ids::ONBOARDING_DIALOG));
    assert!(!l.gibt(ids::ONBOARDING_BACK), "beginnt auf Seite 1");
}

#[test]
fn tastenkuerzel_blockiert() {
    let d = TempDir::new("onb-tasten");
    let (mut l, _) = mit(&d, None, true);
    l.taste(Key::A, Modifiers::COMMAND);
    assert!(l.a().library().selection().is_empty());
    assert!(l.a().onboarding_open());
}

// ----- N11: Seite „Lumen-Ordner“ -----

/// Ordnerdialog mit eingelegten Antworten (sonst „abgebrochen“).
#[derive(Clone, Default)]
struct OrdnerDialog(Arc<Mutex<VecDeque<PathBuf>>>);

impl OrdnerDialog {
    fn naechster(&self, p: PathBuf) {
        self.0.lock().unwrap().push_back(p);
    }
}

impl FileDialogPort for OrdnerDialog {
    fn pick(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(None)
    }
    fn pick_folder(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(self.0.lock().unwrap().pop_front())
    }
}

fn volume(mount: &Path, kind: VolumeKind) -> VolumeInfo {
    VolumeInfo {
        identity: format!("path:{}", mount.display()),
        kind,
        is_card: false,
        case_insensitive: false,
        label: None,
        mount_path: mount.to_path_buf(),
    }
}

/// Erster Start: Plattform-Wurzeln ohne Katalog, Einstellungen im
/// Temp-Ordner, `FakeCatalogOpener`, Ordnerdialog und Volumes als Attrappen.
struct Erst {
    l: L,
    opener: FakeCatalogOpener,
    dialog: OrdnerDialog,
    plattform: PathBuf,
    datei: PathBuf,
    d: TempDir,
}

fn erster_start_mit(
    name: &str,
    inhalt: Option<&str>,
    katalog_da: bool,
    extra_vols: impl FnOnce(&Path) -> Vec<VolumeInfo>,
) -> Erst {
    let d = TempDir::new(name);
    let basis = std::fs::canonicalize(d.path()).unwrap();
    let datei = basis.join("config/settings.toml");
    std::fs::create_dir_all(datei.parent().unwrap()).unwrap();
    if let Some(t) = inhalt {
        std::fs::write(&datei, t).unwrap();
    }
    let plattform = basis.join("plattform/lumen");
    if katalog_da {
        std::fs::create_dir_all(&plattform).unwrap();
        std::fs::write(plattform.join("catalog.sqlite"), b"").unwrap();
    }
    let roots = StorageRoots {
        data_dir: plattform.clone(),
        cache_dir: basis.join("plattform-cache/lumen"),
        data_source: RootSource::Platform,
        cache_source: RootSource::Platform,
    };
    let mut vols = vec![volume(Path::new("/"), VolumeKind::Fixed)];
    vols.extend(extra_vols(&basis));
    let opener = FakeCatalogOpener::new(FakeCatalog::new());
    let dialog = OrdnerDialog::default();
    let (o, dl, dt) = (opener.clone(), dialog.clone(), datei.clone());
    let l = bibliothek_mit(
        2,
        Aufbau {
            deps: Box::new(move |deps| {
                if !katalog_da {
                    deps.catalog = None;
                }
                deps.catalog_opener = Some(o.boxed());
                deps.roots = Some(roots);
                deps.settings_path = Some(dt);
                deps.file_dialog = Some(Box::new(dl));
                deps.volumes = Some(Box::new(FakeVolumes::new(vols)));
            }),
            ohne_katalog: !katalog_da,
            ..Aufbau::default()
        },
    );
    Erst {
        l,
        opener,
        dialog,
        plattform,
        datei,
        d,
    }
}

fn erster_start(name: &str) -> Erst {
    erster_start_mit(name, None, false, |_| Vec::new())
}

fn seite(e: &Erst, n: u8, von: u8) -> bool {
    e.l.hat_text(&format!("Seite {n} von {von}"))
}

impl Erst {
    /// „Anderen Ordner wählen …“ mit `ziel` und warten, bis die Pruefung
    /// fertig ist.
    fn waehle(&mut self, ziel: PathBuf) {
        self.dialog.naechster(ziel.clone());
        self.l.klick_id(ids::ONBOARDING_FOLDER_CHOOSE);
        self.l.warte("Ordnerpruefung", |l| {
            let p = l.a().__folder_pick();
            p.chosen.as_ref() == Some(&ziel) && !p.checking
        });
        self.l.laufen(2);
    }

    fn ordner(&self, name: &str) -> PathBuf {
        let p = std::fs::canonicalize(self.d.path()).unwrap().join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
}

#[test]
fn erster_start_zeigt_ordnerseite_ohne_katalog() {
    let e = erster_start("onb-ordner-erst");
    assert!(e.l.a().onboarding_open());
    assert_eq!(
        e.l.text(ids::ONBOARDING_FOLDER_PATH),
        e.plattform.display().to_string()
    );
    assert!(seite(&e, 1, 4), "Seite 1 von 4");
    assert!(e.opener.calls().is_empty(), "{:?}", e.opener.calls());
    assert!(e.l.a().__catalog_is_none());
    assert!(e.l.gibt(ids::CATALOG_AWAIT_FOLDER));
    assert!(!e.l.gibt(ids::CATALOG_OPEN_FAILED));
    assert!(!e.l.gibt(ids::CATALOG_MISSING));
    assert!(!e.l.gibt(ids::ONBOARDING_BACK));
    assert!(!e.l.gibt(ids::ONBOARDING_CATALOG_PATH));
    assert_eq!(
        e.l.text(ids::ONBOARDING_FOLDER_CHOOSE),
        strings::FOLDER_CHOOSE
    );
    assert!(e.l.hat_text(strings::ONBOARDING_P0_HEADING));
    assert!(e.l.hat_text(strings::ONBOARDING_P0_HINT));
    assert_eq!(strings::ONBOARDING_P0_HEADING, "Lumen-Ordner");
    assert_eq!(
        strings::ONBOARDING_P0_HINT,
        "Hier liegen Katalog und Vorschaubilder. Wählen Sie eine lokale Platte; \
         Netzlaufwerke und Sync-Ordner (OneDrive, Dropbox) eignen sich nicht."
    );
    assert_eq!(strings::FOLDER_CHOOSE, "Anderen Ordner wählen …");
    assert_eq!(strings::DIALOG_LUMEN_FOLDER_TITLE, "Lumen-Ordner wählen");
    // Nichts angelegt, solange der Ort nicht feststeht.
    assert!(!e.plattform.exists());
}

#[test]
fn weiter_mit_standard_oeffnet_ohne_einstellung() {
    let mut e = erster_start("onb-ordner-standard");
    e.l.klick_id(ids::ONBOARDING_NEXT);
    e.l.laufen(2);
    assert_eq!(
        e.opener.calls(),
        vec![(e.plattform.clone(), OpenMode::CreateIfMissing)]
    );
    assert_eq!(e.l.a().settings.storage.dir, None);
    assert!(seite(&e, 2, 4), "Seite 2 von 4");
    assert!(
        e.l.text(ids::ONBOARDING_CATALOG_PATH)
            .contains(&e.plattform.join("catalog.sqlite").display().to_string())
    );
    assert!(!e.l.a().__catalog_is_none());
    assert!(!e.l.gibt(ids::CATALOG_AWAIT_FOLDER));
    // Zurueck fuehrt nicht wieder auf die Ordnerseite.
    assert!(!e.l.gibt(ids::ONBOARDING_BACK));
    e.l.klick_id(ids::ONBOARDING_SKIP);
    e.l.app().settings_writer.flush_now().unwrap();
    let text = std::fs::read_to_string(&e.datei).unwrap();
    assert!(!text.contains("[storage]"), "{text}");
    assert_eq!(e.opener.calls().len(), 1);
}

#[test]
fn anderer_ordner_schreibt_einstellung() {
    let mut e = erster_start("onb-ordner-anders");
    let ziel = e.ordner("D/Lumen");
    e.waehle(ziel.clone());
    assert_eq!(
        e.l.text(ids::ONBOARDING_FOLDER_PATH),
        ziel.display().to_string()
    );
    assert!(!e.l.gibt(ids::ONBOARDING_FOLDER_ERROR));
    assert!(!e.l.gibt(ids::ONBOARDING_FOLDER_ADOPT));
    assert!(e.opener.calls().is_empty());
    e.l.klick_id(ids::ONBOARDING_NEXT);
    e.l.laufen(2);
    assert_eq!(e.l.a().settings.storage.dir, Some(ziel.clone()));
    assert_eq!(
        e.opener.calls(),
        vec![(ziel.clone(), OpenMode::CreateIfMissing)]
    );
    assert!(seite(&e, 2, 4));
    assert!(
        e.l.text(ids::ONBOARDING_CATALOG_PATH)
            .contains(&ziel.join("catalog.sqlite").display().to_string())
    );
    e.l.app().settings_writer.flush_now().unwrap();
    let text = std::fs::read_to_string(&e.datei).unwrap();
    assert!(text.contains("[storage]"), "{text}");
}

#[test]
fn ordner_mit_fremder_datei_zeigt_fehler() {
    let mut e = erster_start("onb-ordner-fremd");
    let ziel = e.ordner("Fotos");
    std::fs::write(ziel.join("bild.jpg"), b"x").unwrap();
    e.waehle(ziel);
    assert_eq!(
        e.l.text(ids::ONBOARDING_FOLDER_ERROR),
        "Bitte einen leeren Ordner wählen."
    );
    e.l.klick_id(ids::ONBOARDING_NEXT);
    e.l.laufen(2);
    assert!(e.opener.calls().is_empty(), "{:?}", e.opener.calls());
    assert!(seite(&e, 1, 4));
    assert_eq!(e.l.a().settings.storage.dir, None);
}

#[test]
fn wechseldatentraeger_zeigt_hinweis() {
    let mut e = erster_start_mit("onb-ordner-usb", None, false, |b| {
        vec![volume(&b.join("usb"), VolumeKind::Removable)]
    });
    let usb = e.ordner("usb");
    e.waehle(usb.join("Lumen"));
    assert!(e.l.hat_text("Lumen braucht diese Platte bei jedem Start."));
    assert_eq!(
        strings::FOLDER_REMOVABLE_HINT,
        "Lumen braucht diese Platte bei jedem Start."
    );
    assert!(!e.l.gibt(ids::ONBOARDING_FOLDER_ERROR));
    // Erlaubt: Weiter oeffnet dort (neuer Ordner = anlegen).
    e.l.klick_id(ids::ONBOARDING_NEXT);
    e.l.laufen(2);
    assert_eq!(
        e.opener.calls(),
        vec![(usb.join("Lumen"), OpenMode::CreateIfMissing)]
    );
}

/// 100-Byte-Kopf eines Lumen-Katalogs (`application_id` „LUMN“, Version 1).
fn lumen_katalog(dir: &Path) {
    let mut kopf = [0u8; 100];
    kopf[..16].copy_from_slice(b"SQLite format 3\0");
    kopf[60..64].copy_from_slice(&1u32.to_be_bytes());
    kopf[68..72].copy_from_slice(&lumen_catalog::db::APPLICATION_ID.to_be_bytes());
    std::fs::write(dir.join("catalog.sqlite"), kopf).unwrap();
}

#[test]
fn vorhandener_katalog_fragt() {
    let mut e = erster_start("onb-ordner-katalog");
    let ziel = e.ordner("Lumen-alt");
    lumen_katalog(&ziel);
    e.waehle(ziel.clone());
    assert!(e.l.gibt(ids::ONBOARDING_FOLDER_ADOPT));
    assert_eq!(
        e.l.text(ids::ONBOARDING_FOLDER_ADOPT),
        "Vorhandenen Lumen-Katalog verwenden?"
    );
    assert_eq!(e.l.text(ids::ONBOARDING_NEXT), strings::FOLDER_ADOPT_YES);
    assert!(e.opener.calls().is_empty());
    e.l.klick_id(ids::ONBOARDING_NEXT);
    e.l.laufen(2);
    assert_eq!(e.opener.calls(), vec![(ziel.clone(), OpenMode::MustExist)]);
    assert_eq!(e.l.a().settings.storage.dir, Some(ziel));
}

#[test]
fn esc_auf_ordnerseite_nimmt_standard() {
    let mut e = erster_start("onb-ordner-esc");
    e.l.taste(Key::Escape, Modifiers::NONE);
    e.l.laufen(2);
    assert_eq!(
        e.opener.calls(),
        vec![(e.plattform.clone(), OpenMode::CreateIfMissing)]
    );
    assert!(e.l.a().settings.onboarding.done);
    assert!(!e.l.a().onboarding_open());
    assert_eq!(e.l.a().settings.storage.dir, None);
}

#[test]
fn ueberspringen_mit_abgelehntem_ordner_nimmt_standard() {
    let mut e = erster_start("onb-ordner-skip");
    let ziel = e.ordner("voll");
    std::fs::write(ziel.join("x"), b"x").unwrap();
    e.waehle(ziel);
    e.l.klick_id(ids::ONBOARDING_SKIP);
    e.l.laufen(2);
    assert_eq!(
        e.opener.calls(),
        vec![(e.plattform.clone(), OpenMode::CreateIfMissing)]
    );
    assert_eq!(e.l.a().settings.storage.dir, None);
}

#[test]
fn bestehende_installation_ohne_ordnerseite() {
    let e = erster_start_mit("onb-ordner-bestand", None, true, |_| Vec::new());
    assert!(e.l.a().onboarding_open());
    assert!(!e.l.gibt(ids::ONBOARDING_FOLDER_PATH));
    assert!(e.l.gibt(ids::ONBOARDING_CATALOG_PATH));
    assert!(seite(&e, 1, 3), "Seite 1 von 3");
    assert!(!seite(&e, 1, 4));
    assert!(e.opener.calls().is_empty());
    assert!(!e.l.gibt(ids::CATALOG_AWAIT_FOLDER));
}

#[test]
fn ordnerseite_auch_nach_onboarding() {
    let mut e = erster_start_mit(
        "onb-ordner-done",
        Some("[onboarding]\ndone = true\n"),
        false,
        |_| Vec::new(),
    );
    assert!(e.l.a().onboarding_open());
    assert!(e.l.gibt(ids::ONBOARDING_FOLDER_PATH));
    assert!(seite(&e, 1, 4), "Seite 1 von 4");
    e.l.klick_id(ids::ONBOARDING_NEXT);
    e.l.laufen(2);
    assert_eq!(
        e.opener.calls(),
        vec![(e.plattform.clone(), OpenMode::CreateIfMissing)]
    );
    assert!(e.l.a().settings.onboarding.done);
}

#[test]
fn menue_ohne_await_ohne_ordnerseite() {
    let mut e = erster_start("onb-ordner-menue");
    e.l.klick_id(ids::ONBOARDING_NEXT);
    e.l.laufen(2);
    e.l.klick_id(ids::ONBOARDING_SKIP);
    e.l.laufen(2);
    e.l.app().dispatch(cmd::HELP_ONBOARDING).unwrap();
    e.l.laufen(2);
    assert!(e.l.a().onboarding_open());
    assert!(!e.l.gibt(ids::ONBOARDING_FOLDER_PATH));
    assert!(seite(&e, 1, 3));
    assert_eq!(e.opener.calls().len(), 1);
}

#[cfg(unix)]
#[test]
fn nicht_utf8_ordner_abgelehnt() {
    use std::os::unix::ffi::OsStrExt;
    let mut e = erster_start("onb-ordner-utf8");
    let ziel = std::fs::canonicalize(e.d.path())
        .unwrap()
        .join(std::ffi::OsStr::from_bytes(b"lumen-\xff"));
    e.dialog.naechster(ziel.clone());
    e.l.klick_id(ids::ONBOARDING_FOLDER_CHOOSE);
    e.l.warte("Ablehnung", |l| l.a().__folder_pick().error.is_some());
    e.l.laufen(2);
    assert_eq!(
        e.l.text(ids::ONBOARDING_FOLDER_ERROR),
        strings::FOLDER_NOT_UTF8
    );
    e.l.klick_id(ids::ONBOARDING_NEXT);
    e.l.laufen(2);
    assert!(e.opener.calls().is_empty());
    assert_eq!(e.l.a().settings.storage.dir, None);
    assert!(!ziel.exists());
}

#[cfg(not(unix))]
#[test]
fn nicht_utf8_ordner_abgelehnt() {
    eprintln!("SKIP nicht_utf8_ordner_abgelehnt (Windows)");
}

/// Final-Review cross-4: das Onboarding siezt auf allen Seiten.
#[test]
fn onboarding_siezt() {
    let du = [
        " du ",
        " du.",
        "Du ",
        "Deine",
        "deine",
        "Dein ",
        "dein ",
        "Wähle ",
        "findest",
        "schließt",
    ];
    for t in [
        strings::ONBOARDING_P0_HINT,
        strings::ONBOARDING_P1_WHAT,
        strings::ONBOARDING_P1_CATALOG,
        strings::ONBOARDING_P2_FOLDER_HINT,
        strings::ONBOARDING_P2_CARD_HINT,
        strings::ONBOARDING_P3_PRIVACY,
        strings::ONBOARDING_P3_HELP,
        strings::ONBOARDING_UPDATE_CHECK,
    ] {
        for w in du {
            assert!(!t.contains(w), "{w:?} in {t:?}");
        }
    }
    assert_eq!(
        strings::ONBOARDING_P2_FOLDER_HINT,
        "Wählen Sie einen Ordner mit Fotos. Lumen liest die Bilder dort, ohne sie zu verschieben."
    );
    assert_eq!(
        strings::ONBOARDING_P3_HELP,
        "Die Tastenkürzel zeigt die Hilfe (?). Diese Einführung finden Sie unter Hilfe."
    );
}
