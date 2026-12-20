//! Onboarding-Dialog (N10 Task 4): erscheint nur bei echten
//! Nutzereinstellungen, drei Seiten, Esc = Ueberspringen, `done` in den
//! Einstellungen, Wiederoeffnen ueber das Hilfe-Menue.

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::TempDir;
use common::library::*;
use egui::{Key, Modifiers};
use lumen::app::{DialogMissing, FileDialogPort};
use lumen::ui::ids;
use lumen_core::editor::keys::cmd;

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
