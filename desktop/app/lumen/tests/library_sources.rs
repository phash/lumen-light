//! Quellenleiste und Kopf der Bibliothek (Plan N6 Task 15, Spec
//! „Bibliothek: Aufbau“).

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::fake_catalog::Call;
use common::library::{Aufbau, bibliothek, bibliothek_mit, ordner};
use lumen::app::FolderRevealPort;
use lumen::settings::{LibrarySource, Settings};
use lumen::ui::ids;
use lumen_catalog::query::Source;
use lumen_catalog::{CardId, CardInfo, CatalogEvent, FolderId, ImportId};
use lumen_core::editor::keys::library_help_rows;

/// Merkt sich die gezeigten Ordner.
#[derive(Default)]
struct FakeReveal(Mutex<Vec<PathBuf>>);

impl FolderRevealPort for FakeReveal {
    fn reveal(&self, path: &Path) {
        self.0.lock().unwrap().push(path.to_path_buf());
    }
}

fn zaehler(l: &mut common::library::L, all: u64, last: Option<u64>, missing: u64) {
    l.fake.push(CatalogEvent::SourceCounts {
        all,
        last_import: last.map(|n| (ImportId(4), n)),
        missing,
    });
    l.laufen(1);
}

fn baum(l: &mut common::library::L) {
    l.fake.push(CatalogEvent::Folders(vec![
        ordner(1, None, "Fotos", 10_300, false),
        ordner(2, Some(1), "2026", 9_800, false),
        ordner(3, None, "Archiv", 40, true),
    ]));
    l.laufen(1);
}

#[test]
fn quellen_sichtbarkeit() {
    let mut l = bibliothek(3);
    assert!(l.gibt(ids::LIBRARY_SOURCES));
    assert!(l.gibt(ids::SOURCE_ALL));
    assert!(!l.gibt(ids::SOURCE_LAST_IMPORT), "ohne Import");
    assert!(!l.gibt(ids::SOURCE_MISSING), "ohne fehlende");
    zaehler(&mut l, 10, Some(4), 2);
    assert!(l.gibt(ids::SOURCE_LAST_IMPORT));
    assert!(l.gibt(ids::SOURCE_MISSING));
    // Einklappen ueber den Umschalter.
    l.klick_id(ids::LIBRARY_SOURCES_TOGGLE);
    assert!(!l.gibt(ids::LIBRARY_SOURCES));
    l.klick_id(ids::LIBRARY_SOURCES_TOGGLE);
    assert!(l.gibt(ids::LIBRARY_SOURCES));
}

#[test]
fn ordnerbaum_zaehler_und_offline() {
    let mut l = bibliothek(3);
    baum(&mut l);
    let f1 = ids::source_folder(FolderId(1));
    assert_eq!(l.text(&f1), "Fotos 10 300");
    assert!(!l.gibt(&ids::source_folder(FolderId(2))), "zugeklappt");
    l.klick_id(&ids::source_folder_toggle(FolderId(1)));
    assert_eq!(l.text(&ids::source_folder(FolderId(2))), "2026 9 800");
    assert_eq!(l.text(&ids::source_folder(FolderId(3))), "Archiv (offline)");
    // Ordner zeigt Bilder inkl. Unterordner.
    l.klick_id(&ids::source_folder(FolderId(2)));
    assert_eq!(
        l.letzte_query().source,
        Source::Folder {
            id: FolderId(2),
            recursive: true
        }
    );
    assert_eq!(l.a().settings.library.source, LibrarySource::Folder(2));
}

#[test]
fn ordner_menue_rescan_reveal_remove() {
    let reveal = Arc::new(FakeReveal::default());
    let r2 = Arc::clone(&reveal);
    let mut l = bibliothek_mit(
        3,
        Aufbau {
            deps: Box::new(move |d| d.reveal = Some(r2)),
            ..Aufbau::default()
        },
    );
    baum(&mut l);
    l.klick_id(&ids::folder_menu(FolderId(1)));
    assert!(l.gibt(&ids::folder_rescan(FolderId(1))));
    assert!(l.gibt(&ids::folder_remove(FolderId(1))), "Wurzel");
    l.klick_id(&ids::folder_rescan(FolderId(1)));
    assert_eq!(l.fake.count(|c| *c == Call::RescanFolder(FolderId(1))), 1);
    l.klick_id(&ids::folder_menu(FolderId(1)));
    l.klick_id(&ids::folder_reveal(FolderId(1)));
    assert_eq!(
        *reveal.0.lock().unwrap(),
        vec![PathBuf::from("/fotos/Fotos")]
    );
    // Unterordner: kein Entfernen.
    l.klick_id(&ids::source_folder_toggle(FolderId(1)));
    l.klick_id(&ids::folder_menu(FolderId(2)));
    assert!(l.gibt(&ids::folder_rescan(FolderId(2))));
    assert!(!l.gibt(&ids::folder_remove(FolderId(2))));
}

#[test]
fn entfernen_bestaetigung_text_mit_zahl() {
    let mut l = bibliothek(3);
    baum(&mut l);
    l.klick_id(&ids::folder_menu(FolderId(1)));
    l.klick_id(&ids::folder_remove(FolderId(1)));
    let text = "Ordner „Fotos“ mit 10 300 Bildern aus dem Katalog entfernen? Dateien und \
                Bearbeitungsdateien bleiben auf der Platte. Bewertungen gehen verloren, wenn sie \
                nicht in XMP stehen.";
    assert!(l.hat_text(text));
    // Abbrechen: nichts entfernt.
    l.klick_id(&ids::folder_remove_cancel(FolderId(1)));
    assert!(!l.gibt(&ids::folder_remove_confirm(FolderId(1))));
    assert_eq!(l.fake.count(|c| matches!(c, Call::RemoveFolder(..))), 0);
    // Esc ebenso (Esc-Stapel, Task 8).
    l.klick_id(&ids::folder_menu(FolderId(1)));
    l.klick_id(&ids::folder_remove(FolderId(1)));
    assert!(l.gibt(&ids::folder_remove_confirm(FolderId(1))));
    l.taste(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!l.gibt(&ids::folder_remove_confirm(FolderId(1))));
    assert!(l.a().library().dialog().is_none());
    assert_eq!(l.fake.count(|c| matches!(c, Call::RemoveFolder(..))), 0);
    // Bestaetigen.
    l.klick_id(&ids::folder_menu(FolderId(1)));
    l.klick_id(&ids::folder_remove(FolderId(1)));
    l.klick_id(&ids::folder_remove_confirm(FolderId(1)));
    assert_eq!(
        l.fake
            .count(|c| matches!(c, Call::RemoveFolder(FolderId(1), _))),
        1
    );
}

#[test]
fn karte_knopf_aus_ohne_karte() {
    let mut l = bibliothek(2);
    assert!(l.gibt(ids::IMPORT_FOLDER_OPEN));
    assert!(l.aus(ids::CARD_IMPORT_OPEN));
    l.fake.push(CatalogEvent::CardDetected(CardInfo {
        id: CardId("k1".into()),
        label: "NIKON Z6III".into(),
        root: PathBuf::from("/media/karte"),
    }));
    l.laufen(1);
    assert!(!l.aus(ids::CARD_IMPORT_OPEN));
    l.fake.push(CatalogEvent::CardGone(CardId("k1".into())));
    l.laufen(1);
    assert!(l.aus(ids::CARD_IMPORT_OPEN));
}

#[test]
fn quellenwechsel_leert_sticky() {
    let mut l = bibliothek(4);
    zaehler(&mut l, 4, Some(2), 1);
    l.klick_kachel(2, egui::Modifiers::NONE);
    l.taste(egui::Key::Num3, egui::Modifiers::NONE);
    assert!(!l.a().library().sticky().is_empty());
    let g = l.letzte_generation();
    l.klick_id(ids::SOURCE_LAST_IMPORT);
    assert_eq!(l.letzte_query().source, Source::LastImport);
    assert!(l.letzte_query().sticky.is_empty());
    assert!(l.a().library().sticky().is_empty());
    assert!(l.letzte_generation() > g);
    l.klick_id(ids::SOURCE_MISSING);
    assert_eq!(l.letzte_query().source, Source::Missing);
}

#[test]
fn gespeicherter_ordner_fehlt_faellt_auf_alle() {
    let mut l = bibliothek_mit(
        3,
        Aufbau {
            einstellungen: Box::new(|s: &mut Settings| {
                s.library.source = LibrarySource::Folder(99);
            }),
            ..Aufbau::default()
        },
    );
    baum(&mut l);
    assert_eq!(l.a().settings.library.source, LibrarySource::All);
    assert_eq!(l.letzte_query().source, Source::All);
    assert!(l.gedrueckt(ids::SOURCE_ALL));
}

#[test]
fn quellen_zaehler_aus_source_counts() {
    let mut l = bibliothek(3);
    zaehler(&mut l, 10_412, Some(612), 3);
    assert_eq!(l.text(ids::SOURCE_ALL), "Alle Fotos 10 412");
    assert_eq!(l.text(ids::SOURCE_LAST_IMPORT), "Letzter Import 612");
    assert_eq!(l.text(ids::SOURCE_MISSING), "Fehlende Dateien 3");
}

#[test]
fn kopf_tastenkuerzel_oeffnet_hilfe() {
    let mut l = bibliothek(3);
    assert_eq!(l.text(ids::LIBRARY_HEADING), "Bibliothek");
    assert_eq!(l.text(ids::LIBRARY_SHORTCUTS_OPEN), "Tastenkürzel");
    l.klick_id(ids::LIBRARY_SHORTCUTS_OPEN);
    assert!(l.a().dispatch_log().contains(&"builtin.help.shortcuts"));
    // Bibliotheks-Zeilen (N7: Abschnitt „Bibliothek“ wie im Web): Sterne
    // 0 – 5, Markierung P/X/U, Esc.
    let tabelle: Vec<String> = library_help_rows().into_iter().map(|r| r.keys).collect();
    for zeile in ["0 – 5", "P", "X", "U", "Esc"] {
        assert!(
            tabelle.iter().any(|k| k == zeile),
            "{zeile:?} nicht in {tabelle:?}"
        );
        assert!(l.hat_text(zeile), "Hilfezeile {zeile:?} fehlt");
    }
}

/// N6 Task 19 (O1 = b, A74): Menue „Bibliothek → Bewertungen in XMP
/// schreiben“ ist ein Haekchen mit Test-ID `settings-xmp-write`; Standard an,
/// jeder Klick schaltet `import.xmp_write` um und reicht es an den Katalog.
/// Die Labelsprache geht beim Start und bei Aenderung an den Katalog.
#[test]
fn xmp_menue_haekchen() {
    use lumen::ui::Menu;
    use lumen_catalog::xmp::LabelLang;
    use lumen_core::editor::keys::cmd;
    let mut l = bibliothek(3);
    // Beim Start: Einstellung und Sprache an den Katalog.
    let calls = l.fake.calls();
    assert!(calls.contains(&Call::SetXmpWrite(true)), "{calls:?}");
    assert!(calls.contains(&Call::SetXmpLabelLang(LabelLang::De)));
    let haekchen = |l: &common::library::L| {
        l.a()
            .menu_model()
            .entries(Menu::Library)
            .iter()
            .find(|e| e.id == cmd::LIBRARY_TOGGLE_XMP_WRITE)
            .map(|e| (e.title, e.checked, e.enabled))
    };
    assert_eq!(
        haekchen(&l),
        Some(("Bewertungen in XMP schreiben", Some(true), true))
    );
    l.fake.clear_calls();
    // Menue oeffnen: Haekchen gesetzt.
    l.klick_id(ids::MENU_LIBRARY);
    l.laufen(1);
    assert!(l.gibt(ids::SETTINGS_XMP_WRITE));
    assert!(l.gedrueckt(ids::SETTINGS_XMP_WRITE), "Standard an");
    assert_eq!(
        l.text(ids::SETTINGS_XMP_WRITE),
        "Bewertungen in XMP schreiben"
    );
    // Klick: aus, Menue zu, Katalog bekommt `set_xmp_write(false)`.
    l.klick_id(ids::SETTINGS_XMP_WRITE);
    l.laufen(2);
    assert!(!l.gibt(ids::SETTINGS_XMP_WRITE), "Menue geschlossen");
    assert!(!l.a().settings.import.xmp_write);
    assert_eq!(l.fake.calls(), vec![Call::SetXmpWrite(false)]);
    assert_eq!(haekchen(&l).map(|h| h.1), Some(Some(false)));
    l.klick_id(ids::MENU_LIBRARY);
    l.laufen(1);
    assert!(!l.gedrueckt(ids::SETTINGS_XMP_WRITE), "jetzt aus");
    l.klick_id(ids::SETTINGS_XMP_WRITE);
    l.laufen(2);
    assert!(l.a().settings.import.xmp_write);
    assert_eq!(
        l.fake.calls(),
        vec![Call::SetXmpWrite(false), Call::SetXmpWrite(true)]
    );
    // Auch ohne Bibliothek schaltbar (Einstellung, Kontext global; der
    // Editor-Fall steht in `tests/commands.rs`).
    let mut env = l.a().command_env();
    env.library = false;
    env.editor = true;
    assert!(
        l.a()
            .commands
            .is_enabled(cmd::LIBRARY_TOGGLE_XMP_WRITE, &env)
    );
    assert!(l.app().dispatch(cmd::LIBRARY_TOGGLE_XMP_WRITE).is_some());
    assert!(!l.a().settings.import.xmp_write);
    // Labelsprache aendern: an den Katalog, sonst nichts.
    l.fake.clear_calls();
    l.app()
        .update_settings(|s| s.import.xmp_label_lang = LabelLang::En);
    assert_eq!(l.fake.calls(), vec![Call::SetXmpLabelLang(LabelLang::En)]);
    l.app()
        .update_settings(|s| s.import.card_prompt = !s.import.card_prompt);
    assert_eq!(l.fake.calls().len(), 1, "unveraendert: kein Aufruf");
}
