//! Befehlsbus (Spec „Plugin-Nahtstellen“, Plan Task 12).

mod common;

use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::builtin_panels::panel_cmd;
use lumen::commands::{
    Command, CommandBus, CommandContext, CommandEnv, CommandSource, MENU_UNDER_OVERLAY,
};
use lumen::session::banner_cmd;
use lumen::strings;
use lumen::ui::{self, HistoryAvail, Menu, MenuModel};
use lumen_core::editor::keys::{Overlay, cmd};

/// Alle `cmd`-Konstanten (lumen-core, Builder-Ruling 6).
const ALLE: [&str; 46] = [
    cmd::ESCAPE,
    cmd::EDIT_RESET_ALL,
    cmd::VIEW_BYPASS_ON,
    cmd::VIEW_BYPASS_OFF,
    cmd::FILE_OPEN,
    cmd::EDIT_UNDO,
    cmd::EDIT_REDO,
    cmd::HELP_SHORTCUTS,
    cmd::VIEW_ZOOM_IN,
    cmd::VIEW_ZOOM_OUT,
    cmd::VIEW_RESET,
    cmd::NAV_PREV,
    cmd::NAV_NEXT,
    cmd::VIEW_PAN_LEFT,
    cmd::VIEW_PAN_RIGHT,
    cmd::VIEW_PAN_UP,
    cmd::VIEW_PAN_DOWN,
    cmd::VIEW_COMPARE,
    cmd::VIEW_WB_PICKER,
    cmd::EDIT_AUTO_TONE,
    cmd::EDIT_AUTO_WB,
    cmd::EDIT_UPGRADE_PROCESS_VERSION,
    cmd::FILE_QUIT,
    cmd::HELP_ABOUT,
    cmd::HELP_ONBOARDING,
    cmd::HELP_CHECK_UPDATE,
    cmd::GEOMETRY_CROP_TOGGLE,
    cmd::GEOMETRY_AUTO_STRAIGHTEN,
    cmd::GEOMETRY_RESET,
    cmd::MASK_ADD_LINEAR,
    cmd::MASK_ADD_RADIAL,
    cmd::MASK_REMOVE_SELECTED,
    // N6 (Plan N6 Task 11): Ansichtswechsel, Taste G.
    cmd::VIEW_LIBRARY,
    cmd::VIEW_EDITOR,
    cmd::VIEW_MARKETPLACE,
    // N9 Task 13: Konto-Leiste.
    cmd::ACCOUNT_LOGIN,
    cmd::ACCOUNT_LOGOUT,
    // N6 Task 15: „Datei → Ordner hinzufügen …“.
    cmd::IMPORT_ADD_FOLDER,
    // N6 Task 17: „Datei → Von Karte importieren …“.
    cmd::IMPORT_CARD,
    // N8: „Datei → Exportieren …“ (Strg+E).
    cmd::FILE_EXPORT,
    // N11 Task 5: „Datei → Lumen-Ordner verschieben …“.
    cmd::FILE_MOVE_LUMEN_FOLDER,
    // N7 Task 12: „Presets → Presets verwalten …“ (Taste P).
    cmd::PRESETS_OPEN,
    // N7 Task 13: „Presets → Profil importieren …“ / „Als YAML exportieren …“.
    cmd::PRESETS_IMPORT_YAML,
    cmd::PRESETS_EXPORT_YAML,
    // N7 Task 14: „Bearbeiten → Preset-Anwendung rückgängig“.
    cmd::PRESETS_BATCH_UNDO,
    // N7 Task 15: „Ansicht → In der Lupe 1:1 prüfen“.
    cmd::VIEW_LOUPE_1TO1,
];

/// Menue „Bibliothek“ (Plan N6 Task 15/20): Kontext Bibliothek.
const MENU_BIBLIOTHEK: [&str; 5] = [
    cmd::LIBRARY_RESCAN,
    cmd::LIBRARY_REMOVE_SELECTED,
    cmd::LIBRARY_REBUILD_THUMBS,
    // N7 Task 14: „Bibliothek → Preset auf Auswahl anwenden …“.
    cmd::PRESETS_BATCH_APPLY,
    // N11 Task 10: „Bibliothek → Schärfe prüfen“.
    cmd::LIBRARY_SHARPNESS_CHECK,
];

/// Bibliotheks-Befehle (Plan N6 Task 14): ohne Menue, Kontext Bibliothek.
const BIBLIOTHEK: [&str; 16] = [
    cmd::LIBRARY_TOGGLE_SELECT,
    cmd::LIBRARY_SELECT_ALL,
    cmd::LIBRARY_OPEN_EDITOR,
    cmd::LIBRARY_FLAG_PICK,
    cmd::LIBRARY_FLAG_REJECT,
    cmd::LIBRARY_FLAG_NONE,
    cmd::LIBRARY_RATE_0,
    cmd::LIBRARY_RATE_1,
    cmd::LIBRARY_RATE_2,
    cmd::LIBRARY_RATE_3,
    cmd::LIBRARY_RATE_4,
    cmd::LIBRARY_RATE_5,
    cmd::LIBRARY_LABEL_RED,
    cmd::LIBRARY_LABEL_YELLOW,
    cmd::LIBRARY_LABEL_GREEN,
    cmd::LIBRARY_LABEL_BLUE,
];

/// Lupe (N7 Task 4, Zoom Task 6).
const LUPE: [&str; 6] = [
    cmd::LIBRARY_LOUPE_OPEN,
    cmd::LOUPE_PREV,
    cmd::LOUPE_NEXT,
    cmd::LOUPE_CLOSE,
    cmd::LOUPE_ZOOM_TOGGLE,
    cmd::LIBRARY_AUTO_ADVANCE,
];

/// Vergleich (N7 Task 7).
const VERGLEICH: [&str; 2] = [cmd::LIBRARY_COMPARE_OPEN, cmd::COMPARE_CLOSE];

/// N7 Task 7c: Schaerfe-Overlay (global, immer an).
const SCHAERFE: [&str; 4] = [
    cmd::LOUPE_SHARPNESS_CYCLE,
    cmd::LOUPE_SHARPNESS_SET_OFF,
    cmd::LOUPE_SHARPNESS_SET_EDGES,
    cmd::LOUPE_SHARPNESS_SET_HEATMAP,
];

/// Die N4-Befehle (Spec „Tastenbelegung“): ID, Titel, Menue.
const N4: [(&str, &str, Option<&str>); 6] = [
    (
        cmd::GEOMETRY_CROP_TOGGLE,
        "Beschneiden",
        Some(strings::MENU_EDIT),
    ),
    (
        cmd::GEOMETRY_AUTO_STRAIGHTEN,
        "Automatisch begradigen",
        None,
    ),
    (
        cmd::GEOMETRY_RESET,
        "Geometrie zurücksetzen",
        Some(strings::MENU_EDIT),
    ),
    (
        cmd::MASK_ADD_LINEAR,
        "Verlauf hinzufügen",
        Some(strings::MENU_EDIT),
    ),
    (
        cmd::MASK_ADD_RADIAL,
        "Radialmaske hinzufügen",
        Some(strings::MENU_EDIT),
    ),
    (cmd::MASK_REMOVE_SELECTED, "Maske entfernen", None),
];

fn env(selection: u32, editable: bool) -> CommandEnv {
    CommandEnv {
        editor: true,
        library: false,
        selection,
        editable,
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
}

fn plugin_befehl(id: &'static str) -> Command {
    Command {
        id,
        title: "Foo",
        menu_path: None,
        context: CommandContext::Editor,
        enabled_when: None,
        needs_editable: false,
        source: CommandSource::Plugin("x".into()),
    }
}

#[test]
fn alle_builtins_registriert() {
    let bus = CommandBus::builtin();
    let ids: Vec<&str> = bus.commands().iter().map(|c| c.id).collect();
    let alle: Vec<&str> = ALLE
        .iter()
        .chain(banner_cmd::ALL.iter())
        .chain(panel_cmd::ALL.iter())
        .chain(BIBLIOTHEK.iter())
        .chain(MENU_BIBLIOTHEK.iter())
        .chain([cmd::LIBRARY_TOGGLE_XMP_WRITE].iter())
        .chain(LUPE.iter())
        .chain(VERGLEICH.iter())
        .chain(SCHAERFE.iter())
        .copied()
        .collect();
    for id in MENU_BIBLIOTHEK {
        let c = bus.get(id).unwrap();
        assert_eq!(c.context, CommandContext::Library, "{id}");
        assert_eq!(c.menu_path, Some(strings::MENU_LIBRARY), "{id}");
    }
    assert_eq!(
        bus.get(cmd::IMPORT_ADD_FOLDER).unwrap().context,
        CommandContext::Global
    );
    // XMP-Haekchen (Task 19): Einstellung im Menue „Bibliothek“, global.
    let xmp = bus.get(cmd::LIBRARY_TOGGLE_XMP_WRITE).unwrap();
    assert_eq!(xmp.context, CommandContext::Global);
    assert_eq!(xmp.menu_path, Some(strings::MENU_LIBRARY));
    assert_eq!(xmp.title, "Bewertungen in XMP schreiben");
    // Kamera-Import: global, aber nur mit erkannter Karte.
    assert_eq!(
        bus.get(cmd::IMPORT_CARD).unwrap().context,
        CommandContext::Global
    );
    let ohne = env(0, false);
    let mit = CommandEnv { card: true, ..ohne };
    assert!(!bus.is_enabled(cmd::IMPORT_CARD, &ohne));
    assert!(bus.is_enabled(cmd::IMPORT_CARD, &mit));
    // Export (N8): global, nur mit exportierbarem Ziel.
    assert_eq!(
        bus.get(cmd::FILE_EXPORT).unwrap().context,
        CommandContext::Global
    );
    let mit = CommandEnv {
        export: true,
        ..ohne
    };
    assert!(!bus.is_enabled(cmd::FILE_EXPORT, &ohne));
    assert!(bus.is_enabled(cmd::FILE_EXPORT, &mit));
    // Preset-Dialog (N7 Task 12): Editor, nur mit `has_presets`.
    let p = bus.get(cmd::PRESETS_OPEN).unwrap();
    assert_eq!(p.context, CommandContext::Editor);
    assert_eq!(p.menu_path, Some(strings::MENU_PRESETS));
    assert_eq!(p.title, "Presets verwalten …");
    let bild = env(1, true);
    assert!(!bus.is_enabled(cmd::PRESETS_OPEN, &bild));
    assert!(bus.is_enabled(
        cmd::PRESETS_OPEN,
        &CommandEnv {
            has_presets: true,
            ..bild
        }
    ));
    // YAML (N7 Task 13): Import global mit Katalog (auch Bibliothek),
    // Export im Editor mit geladenem Preset.
    let i = bus.get(cmd::PRESETS_IMPORT_YAML).unwrap();
    assert_eq!(i.context, CommandContext::Global);
    assert_eq!(i.menu_path, Some(strings::MENU_PRESETS));
    assert!(!bus.is_enabled(cmd::PRESETS_IMPORT_YAML, &ohne));
    let bib = CommandEnv {
        editor: false,
        library: true,
        catalog: true,
        ..ohne
    };
    assert!(bus.is_enabled(cmd::PRESETS_IMPORT_YAML, &bib));
    let x = bus.get(cmd::PRESETS_EXPORT_YAML).unwrap();
    assert_eq!(x.context, CommandContext::Editor);
    assert_eq!(x.menu_path, Some(strings::MENU_PRESETS));
    let mit_katalog = CommandEnv {
        catalog: true,
        ..bild
    };
    assert!(!bus.is_enabled(cmd::PRESETS_EXPORT_YAML, &mit_katalog));
    assert!(bus.is_enabled(
        cmd::PRESETS_EXPORT_YAML,
        &CommandEnv {
            loaded_preset: true,
            ..mit_katalog
        }
    ));
    assert!(!bus.is_enabled(
        cmd::PRESETS_EXPORT_YAML,
        &CommandEnv {
            loaded_preset: true,
            catalog: true,
            ..bib
        }
    ));
    // Schaerfe (N7 Task 7c): global und ohne Bedingung an.
    for id in SCHAERFE {
        assert_eq!(bus.get(id).unwrap().context, CommandContext::Global, "{id}");
        assert!(bus.is_enabled(id, &ohne), "{id}");
    }
    for id in BIBLIOTHEK {
        let c = bus.get(id).unwrap();
        assert_eq!(c.context, CommandContext::Library, "{id}");
        assert_eq!(c.menu_path, None, "{id}");
    }
    for id in alle.iter().copied() {
        assert_eq!(
            ids.iter().filter(|i| **i == id).count(),
            1,
            "{id} nicht genau einmal registriert"
        );
    }
    assert_eq!(ids.len(), alle.len(), "unbekannte Befehle: {ids:?}");
    for c in bus.commands() {
        assert_eq!(c.source, CommandSource::Builtin, "{}", c.id);
        assert!(c.id.starts_with("builtin."), "{}", c.id);
        assert!(!c.title.is_empty(), "{} ohne Titel", c.id);
        assert!(
            strings::all().contains(&c.title),
            "{} Titel nicht aus strings.rs",
            c.id
        );
    }
}

#[test]
fn doppelte_id_abgelehnt() {
    let mut bus = CommandBus::builtin();
    let mut doppelt = plugin_befehl(cmd::EDIT_UNDO);
    doppelt.source = CommandSource::Builtin;
    let e = bus.register(doppelt).unwrap_err();
    assert!(e.contains(cmd::EDIT_UNDO), "{e}");
    assert!(bus.register(plugin_befehl("x.foo")).is_ok());
    assert!(bus.register(plugin_befehl("x.foo")).is_err());
    // Praefix = Plugin-ID (Plugin-Spec „Befehle und Menüs“); builtin.* nur eingebaut.
    assert!(bus.register(plugin_befehl("y.foo")).is_err());
    assert!(bus.register(plugin_befehl("builtin.edit.boese")).is_err());
}

#[test]
fn enabled_when_wertet_selection() {
    let mut bus = CommandBus::builtin();
    assert!(!bus.is_enabled(cmd::EDIT_RESET_ALL, &env(0, true)));
    assert_eq!(bus.dispatch(cmd::EDIT_RESET_ALL, &env(0, true)), None);
    assert!(bus.is_enabled(cmd::EDIT_RESET_ALL, &env(1, true)));
    assert_eq!(
        bus.dispatch(cmd::EDIT_RESET_ALL, &env(1, true)),
        Some(cmd::EDIT_RESET_ALL)
    );
    // Unbekannte ID: nie aktiv.
    assert!(!bus.is_enabled("builtin.gibtsnicht", &env(1, true)));
    assert_eq!(bus.dispatch("builtin.gibtsnicht", &env(1, true)), None);
    // Plugin-Ausdruck mit editor/library.
    let mut c = plugin_befehl("x.bib");
    c.enabled_when = Some(lumen_plugin_manifest::expr::parse_expr("library").unwrap());
    bus.register(c).unwrap();
    assert!(!bus.is_enabled("x.bib", &env(1, true)));
    // Kontext Editor braucht die Editor-Ansicht.
    let ohne_editor = CommandEnv {
        editor: false,
        ..env(1, true)
    };
    assert!(!bus.is_enabled(cmd::VIEW_ZOOM_IN, &ohne_editor));
    assert!(bus.is_enabled(cmd::FILE_OPEN, &ohne_editor));
}

#[test]
fn he_bild_bearbeiten_aus_zoom_an() {
    let bus = CommandBus::builtin();
    let he = env(1, false);
    for id in [
        cmd::EDIT_RESET_ALL,
        cmd::EDIT_UNDO,
        cmd::EDIT_REDO,
        cmd::EDIT_AUTO_TONE,
        cmd::EDIT_AUTO_WB,
        cmd::EDIT_UPGRADE_PROCESS_VERSION,
        cmd::VIEW_BYPASS_ON,
        cmd::VIEW_COMPARE,
        cmd::VIEW_WB_PICKER,
    ] {
        assert!(!bus.is_enabled(id, &he), "{id} bei HE aktiv");
    }
    for id in [
        cmd::VIEW_ZOOM_IN,
        cmd::VIEW_ZOOM_OUT,
        cmd::VIEW_RESET,
        cmd::VIEW_PAN_LEFT,
        cmd::NAV_NEXT,
        cmd::FILE_OPEN,
        cmd::VIEW_BYPASS_OFF,
    ] {
        assert!(bus.is_enabled(id, &he), "{id} bei HE aus");
    }
}

#[test]
fn globale_befehle_ohne_bild() {
    let bus = CommandBus::builtin();
    let leer = env(0, false);
    for id in [
        cmd::FILE_OPEN,
        cmd::FILE_QUIT,
        cmd::HELP_SHORTCUTS,
        cmd::HELP_ABOUT,
        cmd::ESCAPE,
        cmd::VIEW_BYPASS_OFF,
    ] {
        assert!(bus.is_enabled(id, &leer), "{id} ohne Bild aus");
    }
    for id in [
        cmd::FILE_OPEN,
        cmd::FILE_QUIT,
        cmd::HELP_SHORTCUTS,
        cmd::HELP_ABOUT,
    ] {
        assert_eq!(bus.get(id).unwrap().context, CommandContext::Global, "{id}");
    }
    for id in [
        cmd::VIEW_ZOOM_IN,
        cmd::VIEW_RESET,
        cmd::NAV_PREV,
        cmd::EDIT_UNDO,
    ] {
        assert!(!bus.is_enabled(id, &leer), "{id} ohne Bild aktiv");
    }
}

#[test]
fn menue_pfade() {
    let bus = CommandBus::builtin();
    let menu = |m: &str| bus.menu(m).iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(
        menu(strings::MENU_FILE),
        [
            cmd::FILE_OPEN,
            cmd::IMPORT_ADD_FOLDER,
            cmd::IMPORT_CARD,
            cmd::FILE_EXPORT,
            cmd::FILE_MOVE_LUMEN_FOLDER,
            cmd::FILE_QUIT
        ]
    );
    assert_eq!(
        menu(strings::MENU_EDIT),
        [
            cmd::EDIT_UNDO,
            cmd::EDIT_REDO,
            cmd::EDIT_RESET_ALL,
            cmd::GEOMETRY_CROP_TOGGLE,
            cmd::GEOMETRY_RESET,
            cmd::MASK_ADD_LINEAR,
            cmd::MASK_ADD_RADIAL,
            // N7 Task 14.
            cmd::PRESETS_BATCH_UNDO,
        ]
    );
    // N6: Ansichtswechsel im Menue „Ansicht“ (Spec „Bibliothek ↔ Editor“).
    assert_eq!(
        menu(strings::MENU_VIEW),
        [
            cmd::VIEW_RESET,
            cmd::VIEW_COMPARE,
            // N7 Task 15.
            cmd::VIEW_LOUPE_1TO1,
            cmd::VIEW_LIBRARY,
            cmd::VIEW_EDITOR,
            // N9 Task 12: „Ansicht → Zum Marketplace“.
            cmd::VIEW_MARKETPLACE,
            // N7 Task 4: „Ansicht → Lupe“.
            cmd::LIBRARY_LOUPE_OPEN,
            // N7 Task 7c: „Ansicht → Schärfe-Anzeige“ (Radio).
            cmd::LOUPE_SHARPNESS_SET_OFF,
            cmd::LOUPE_SHARPNESS_SET_EDGES,
            cmd::LOUPE_SHARPNESS_SET_HEATMAP,
        ]
    );
    // N6 Task 15: Menue „Bibliothek“.
    assert_eq!(
        menu(strings::MENU_LIBRARY),
        [
            cmd::LIBRARY_RESCAN,
            cmd::LIBRARY_REMOVE_SELECTED,
            cmd::LIBRARY_REBUILD_THUMBS,
            cmd::PRESETS_BATCH_APPLY,
            cmd::LIBRARY_SHARPNESS_CHECK,
            cmd::LIBRARY_TOGGLE_XMP_WRITE,
            // Abschluss-Review R1: Auto-Weiter als Haekchen (Spec
            // „Tastenbelegung“, Menue-only-Umschalter).
            cmd::LIBRARY_AUTO_ADVANCE
        ]
    );
    assert_eq!(
        menu(strings::MENU_PRESETS),
        [
            cmd::PRESETS_OPEN,
            cmd::PRESETS_IMPORT_YAML,
            cmd::PRESETS_EXPORT_YAML
        ]
    );
    assert!(menu(strings::MENU_PLUGINS).is_empty());
    assert_eq!(
        menu(strings::MENU_HELP),
        [
            cmd::HELP_SHORTCUTS,
            cmd::HELP_ONBOARDING,
            cmd::HELP_CHECK_UPDATE,
            cmd::HELP_ABOUT
        ]
    );
    // Menueeintraege zeigen ihren Titel (Spec „Layout“).
    let titel = |id: &str| bus.get(id).unwrap().title;
    assert_eq!(titel(cmd::FILE_OPEN), strings::MENU_FILE_OPEN);
    assert_eq!(titel(cmd::FILE_QUIT), strings::MENU_FILE_QUIT);
    assert_eq!(titel(cmd::EDIT_UNDO), strings::MENU_EDIT_UNDO);
    assert_eq!(titel(cmd::EDIT_REDO), strings::MENU_EDIT_REDO);
    assert_eq!(titel(cmd::EDIT_RESET_ALL), strings::MENU_EDIT_RESET_ALL);
    assert_eq!(titel(cmd::VIEW_RESET), strings::MENU_VIEW_RESET);
    assert_eq!(titel(cmd::VIEW_COMPARE), strings::MENU_VIEW_COMPARE);
    assert_eq!(titel(cmd::HELP_SHORTCUTS), strings::MENU_HELP_SHORTCUTS);
    assert_eq!(titel(cmd::HELP_ABOUT), strings::MENU_HELP_ABOUT);
    assert_eq!(titel(cmd::HELP_ONBOARDING), strings::MENU_HELP_ONBOARDING);
    assert_eq!(
        titel(cmd::HELP_CHECK_UPDATE),
        strings::MENU_HELP_CHECK_UPDATE
    );
    assert_eq!(strings::MENU_HELP_CHECK_UPDATE, "Nach Updates suchen …");
    // Kein anderer eingebauter Befehl steht in einem Menue.
    let im_menue = bus
        .commands()
        .iter()
        .filter(|c| c.menu_path.is_some())
        .count();
    assert_eq!(titel(cmd::VIEW_LIBRARY), strings::CMD_VIEW_LIBRARY);
    assert_eq!(titel(cmd::VIEW_EDITOR), strings::CMD_VIEW_EDITOR);
    assert_eq!(titel(cmd::IMPORT_ADD_FOLDER), strings::MENU_FILE_ADD_FOLDER);
    assert_eq!(titel(cmd::IMPORT_CARD), strings::MENU_FILE_IMPORT_CARD);
    assert_eq!(titel(cmd::FILE_EXPORT), strings::MENU_FILE_EXPORT);
    // N7 Task 4: „Ansicht → Lupe“ dazu, Task 7c die drei Radio-Eintraege
    // „Ansicht → Schärfe-Anzeige“, Task 12 „Presets → Presets verwalten …“,
    // Task 13 „Presets → Profil importieren …“ und „Als YAML exportieren …“.
    assert_eq!(titel(cmd::PRESETS_IMPORT_YAML), "Profil importieren …");
    assert_eq!(titel(cmd::PRESETS_EXPORT_YAML), "Als YAML exportieren …");
    // Task 14: „Bearbeiten → Preset-Anwendung rückgängig“ und „Bibliothek →
    // Preset auf Auswahl anwenden …“.
    assert_eq!(
        titel(cmd::PRESETS_BATCH_UNDO),
        "Preset-Anwendung rückgängig"
    );
    assert_eq!(
        titel(cmd::PRESETS_BATCH_APPLY),
        "Preset auf Auswahl anwenden …"
    );
    // Task 15: „Ansicht → In der Lupe 1:1 prüfen“.
    assert_eq!(titel(cmd::VIEW_LOUPE_1TO1), "In der Lupe 1:1 prüfen");
    // Abschluss-Review R1: „Bibliothek → Nach Bewertung automatisch weiter“.
    assert_eq!(
        titel(cmd::LIBRARY_AUTO_ADVANCE),
        "Nach Bewertung automatisch weiter"
    );
    // N9 Task 12: „Ansicht → Zum Marketplace“.
    assert_eq!(titel(cmd::VIEW_MARKETPLACE), "Zum Marketplace");
    // N9 Task 13: Konto-Leiste (in keinem Menue).
    assert_eq!(titel(cmd::ACCOUNT_LOGIN), "Anmelden");
    assert_eq!(titel(cmd::ACCOUNT_LOGOUT), "Abmelden");
    // N11 Task 5: „Datei → Lumen-Ordner verschieben …“.
    assert_eq!(
        titel(cmd::FILE_MOVE_LUMEN_FOLDER),
        strings::MENU_FILE_MOVE_LUMEN_FOLDER
    );
    assert_eq!(
        strings::MENU_FILE_MOVE_LUMEN_FOLDER,
        "Lumen-Ordner verschieben …"
    );
    // N11 Task 10: „Bibliothek → Schärfe prüfen“.
    assert_eq!(
        titel(cmd::LIBRARY_SHARPNESS_CHECK),
        strings::CMD_LIBRARY_SHARPNESS_CHECK
    );
    assert_eq!(strings::CMD_LIBRARY_SHARPNESS_CHECK, "Schärfe prüfen");
    assert_eq!(im_menue, 38);
}

#[test]
fn kuerzel_im_menue() {
    let bus = CommandBus::builtin();
    assert_eq!(
        bus.shortcut_label(cmd::EDIT_UNDO).as_deref(),
        Some("Strg+Z")
    );
    assert_eq!(
        bus.shortcut_label(cmd::EDIT_REDO).as_deref(),
        Some("Strg+Umschalt+Z oder Strg+Y")
    );
    assert_eq!(
        bus.shortcut_label(cmd::FILE_OPEN).as_deref(),
        Some("Strg+O")
    );
    assert_eq!(bus.shortcut_label(cmd::FILE_QUIT), None);
    assert_eq!(bus.shortcut_label(cmd::HELP_ABOUT), None);
}

/// Review Task 12: die Menueleiste kommt aus dem Bus (Eintraege, Titel,
/// Reihenfolge, Kuerzel, Freischaltung), nicht aus einer zweiten Liste. Der
/// Verlauf (Rueckgaengig/Wiederherstellen moeglich) kommt nur obendrauf.
#[test]
fn menue_folgt_dem_bus() {
    let bus = CommandBus::builtin();
    let beide = HistoryAvail {
        can_undo: true,
        can_redo: true,
    };
    let faelle = [
        (env(0, false), beide),
        // HE: Bild offen, nicht bearbeitbar; Verlauf allein schaltet nichts frei.
        (env(1, false), beide),
        (
            env(1, true),
            HistoryAvail {
                can_undo: true,
                can_redo: false,
            },
        ),
        (env(1, true), HistoryAvail::default()),
    ];
    for (e, verlauf) in faelle {
        let modell = MenuModel::new(&bus, &e, verlauf);
        let mut erwartet = Vec::new();
        let mut gesamt = 0;
        for m in Menu::ALL {
            let ids: Vec<&str> = modell.entries(m).iter().map(|x| x.id).collect();
            let vom_bus: Vec<&str> = bus.menu(m.label()).iter().map(|c| c.id).collect();
            assert_eq!(ids, vom_bus, "{m:?}");
            for x in modell.entries(m) {
                let c = bus.get(x.id).unwrap();
                assert_eq!(x.title, c.title, "{}", x.id);
                assert_eq!(x.shortcut, bus.shortcut_label(x.id), "{}", x.id);
                let verlauf_ok = match x.id {
                    cmd::EDIT_UNDO => verlauf.can_undo,
                    cmd::EDIT_REDO => verlauf.can_redo,
                    _ => true,
                };
                assert_eq!(
                    x.enabled,
                    bus.is_enabled(x.id, &e) && verlauf_ok,
                    "{} bei {e:?}/{verlauf:?}",
                    x.id
                );
                // Eintraege eines Untermenues (Schaerfe-Anzeige, Task 7c)
                // sind erst nach dem Aufklappen gezeichnet; geprueft wird
                // der Untermenue-Knopf.
                match x.submenu {
                    None => erwartet.push((x.title, x.enabled)),
                    Some(t) if !erwartet.contains(&(t, true)) => erwartet.push((t, true)),
                    Some(_) => {}
                }
                gesamt += 1;
            }
        }
        assert_eq!(gesamt, 38);
        assert_eq!(erwartet.len(), 36);
        // Gezeichnet: genau diese Eintraege mit dieser Freischaltung.
        let mut harness = common::harness_ui(|ui| {
            for m in Menu::ALL {
                let _ = ui::menu_items(ui, m, &modell);
            }
        });
        harness.run();
        for (titel, an) in erwartet {
            let knoten = harness
                .get(by().predicate(move |n| n.label().is_some_and(|l| l.starts_with(titel))));
            assert_eq!(
                !knoten.accesskit_node().is_disabled(),
                an,
                "{titel} bei {e:?}/{verlauf:?}"
            );
        }
        let leer = harness.get(by().label(strings::MENU_PLUGINS_NONE));
        assert!(leer.accesskit_node().is_disabled());
    }
}

/// N4-Befehle: Titel und Menue wie in der Spec, alle `needs_editable`,
/// Kontext Editor, aus bei HE und ohne Bild.
#[test]
fn n4_befehle_titel_menue_freischaltung() {
    let bus = CommandBus::builtin();
    for (id, titel, menue) in N4 {
        let c = bus.get(id).unwrap_or_else(|| panic!("{id} fehlt"));
        assert_eq!(c.title, titel, "{id}");
        assert_eq!(c.menu_path, menue, "{id}");
        assert!(c.needs_editable, "{id}");
        assert_eq!(c.context, CommandContext::Editor, "{id}");
        assert!(bus.is_enabled(id, &env(1, true)), "{id} bearbeitbar aus");
        assert!(!bus.is_enabled(id, &env(1, false)), "{id} bei HE an");
        assert!(!bus.is_enabled(id, &env(0, false)), "{id} ohne Bild an");
    }
    // Hilfe und Menue zeigen R am Beschneiden.
    assert_eq!(
        bus.shortcut_label(cmd::GEOMETRY_CROP_TOGGLE).as_deref(),
        Some("R")
    );
}

/// Spec „Tastenbelegung“: die Add-Befehle sind bei vollem Kontingent ihrer
/// Art aus, die andere Art bleibt frei.
#[test]
fn maskenbefehle_bei_vollem_kontingent_aus() {
    use lumen_core::mask::MaskKind;
    let mut bus = CommandBus::builtin();
    let mit = |linear: usize, radial: usize| CommandEnv {
        mask_counts: [linear, radial],
        card: false,
        ..env(1, true)
    };
    for n in 0..MaskKind::Linear.max_count() {
        assert!(bus.is_enabled(cmd::MASK_ADD_LINEAR, &mit(n, 0)), "{n}");
    }
    assert!(!bus.is_enabled(cmd::MASK_ADD_LINEAR, &mit(4, 0)));
    assert_eq!(bus.dispatch(cmd::MASK_ADD_LINEAR, &mit(4, 0)), None);
    assert!(bus.is_enabled(cmd::MASK_ADD_RADIAL, &mit(4, 0)));
    assert!(!bus.is_enabled(cmd::MASK_ADD_RADIAL, &mit(0, 4)));
    assert!(bus.is_enabled(cmd::MASK_ADD_LINEAR, &mit(0, 4)));
    // Entfernen und die Geometrie haengen nicht am Kontingent.
    for id in [
        cmd::MASK_REMOVE_SELECTED,
        cmd::GEOMETRY_CROP_TOGGLE,
        cmd::GEOMETRY_RESET,
    ] {
        assert!(bus.is_enabled(id, &mit(4, 4)), "{id}");
    }
    // Die Spalte folgt `MaskKind::ALL` (eine spaetere Art = eine Zeile).
    assert_eq!(
        CommandEnv::mask_index(MaskKind::Linear),
        0,
        "Reihenfolge von MaskKind::ALL"
    );
    assert_eq!(CommandEnv::mask_index(MaskKind::Radial), 1);
}

/// N6: Befehle mit Kontext `Library` sind ausserhalb der Bibliothek aus.
#[test]
fn bibliotheks_kontext_nur_in_bibliothek() {
    let mut bus = CommandBus::builtin();
    let mut b = plugin_befehl("x.lib");
    b.context = CommandContext::Library;
    bus.register(b).unwrap();
    let editor = env(1, true);
    let bibliothek = CommandEnv {
        editor: false,
        library: true,
        ..env(1, true)
    };
    assert!(!bus.is_enabled("x.lib", &editor));
    assert!(bus.is_enabled("x.lib", &bibliothek));
    assert_eq!(bus.dispatch("x.lib", &editor), None);
    assert_eq!(bus.dispatch("x.lib", &bibliothek), Some("x.lib"));
    // Editor-Befehle sind in der Bibliothek aus, globale in beiden an.
    assert!(!bus.is_enabled(cmd::EDIT_UNDO, &bibliothek));
    assert!(bus.is_enabled(cmd::HELP_SHORTCUTS, &bibliothek));
    // Ansichtswechsel: G-Befehl global, „Zum Editor“ nur mit Bild.
    assert_eq!(
        bus.get(cmd::VIEW_LIBRARY).unwrap().title,
        strings::CMD_VIEW_LIBRARY
    );
    assert!(bus.is_enabled(cmd::VIEW_LIBRARY, &env(0, false)));
    assert!(!bus.is_enabled(cmd::VIEW_EDITOR, &env(0, false)));
    assert!(bus.is_enabled(cmd::VIEW_EDITOR, &bibliothek));
    assert_eq!(bus.shortcut_label(cmd::VIEW_LIBRARY).as_deref(), Some("G"));
}

#[test]
fn lupen_befehle_nur_mit_ziel_bzw_in_der_lupe() {
    let bus = CommandBus::builtin();
    let lupe = bus.get(cmd::LIBRARY_LOUPE_OPEN).unwrap();
    assert_eq!(lupe.menu_path, Some(strings::MENU_VIEW));
    assert_eq!(lupe.title, "Lupe");
    assert_eq!(lupe.context, CommandContext::Library);
    let basis = CommandEnv {
        editor: false,
        library: true,
        ..env(0, false)
    };
    assert!(
        !bus.is_enabled(cmd::LIBRARY_LOUPE_OPEN, &basis),
        "leere Liste"
    );
    let mit = CommandEnv {
        loupe_target: true,
        ..basis
    };
    assert!(bus.is_enabled(cmd::LIBRARY_LOUPE_OPEN, &mit));
    for c in [cmd::LOUPE_PREV, cmd::LOUPE_NEXT, cmd::LOUPE_CLOSE] {
        assert!(!bus.is_enabled(c, &mit), "{c} ohne Lupe");
    }
    let offen = CommandEnv {
        surface: Overlay::Loupe { zoomed: false },
        ..mit
    };
    assert!(
        !bus.is_enabled(cmd::LIBRARY_LOUPE_OPEN, &offen),
        "schon offen"
    );
    for c in [cmd::LOUPE_PREV, cmd::LOUPE_NEXT, cmd::LOUPE_CLOSE] {
        assert!(bus.is_enabled(c, &offen), "{c} in der Lupe");
    }
    assert!(bus.is_enabled(cmd::LIBRARY_AUTO_ADVANCE, &env(0, false)));
    // Zoom (N7 Task 6): nur in der Lupe mit sichtbarem Bild; im Zoom immer
    // (ausschalten).
    assert!(!bus.is_enabled(cmd::LOUPE_ZOOM_TOGGLE, &offen), "ohne Bild");
    let bild = CommandEnv {
        loupe_can_zoom: true,
        ..offen
    };
    assert!(bus.is_enabled(cmd::LOUPE_ZOOM_TOGGLE, &bild));
    let gezoomt = CommandEnv {
        surface: Overlay::Loupe { zoomed: true },
        ..offen
    };
    assert!(bus.is_enabled(cmd::LOUPE_ZOOM_TOGGLE, &gezoomt));
    let ohne_lupe = CommandEnv {
        loupe_can_zoom: true,
        ..mit
    };
    assert!(
        !bus.is_enabled(cmd::LOUPE_ZOOM_TOGGLE, &ohne_lupe),
        "ohne Lupe"
    );
}

#[test]
fn vergleich_befehle_ohne_menue() {
    let bus = CommandBus::builtin();
    let auf = bus.get(cmd::LIBRARY_COMPARE_OPEN).unwrap();
    assert_eq!(auf.title, "Vergleichen");
    assert_eq!(auf.menu_path, None);
    assert_eq!(auf.context, CommandContext::Library);
    let zu = bus.get(cmd::COMPARE_CLOSE).unwrap();
    assert_eq!(zu.title, "Vergleich schließen");
    assert_eq!(zu.context, CommandContext::Global);
    let bibliothek = CommandEnv {
        editor: false,
        library: true,
        ..env(0, false)
    };
    // Ohne Paar an: der Befehl sagt dann an (Taste C).
    assert!(bus.is_enabled(cmd::LIBRARY_COMPARE_OPEN, &bibliothek));
    assert!(bus.is_enabled(
        cmd::LIBRARY_COMPARE_OPEN,
        &CommandEnv {
            pair: true,
            ..bibliothek
        }
    ));
    assert!(
        !bus.is_enabled(cmd::LIBRARY_COMPARE_OPEN, &env(0, false)),
        "Editor"
    );
    assert!(!bus.is_enabled(cmd::COMPARE_CLOSE, &bibliothek));
    for ebene in [
        Overlay::Compare,
        Overlay::Loupe { zoomed: false },
        Overlay::Dialog,
    ] {
        let e = CommandEnv {
            surface: ebene,
            pair: true,
            ..bibliothek
        };
        assert!(!bus.is_enabled(cmd::LIBRARY_COMPARE_OPEN, &e), "{ebene:?}");
        assert_eq!(
            bus.is_enabled(cmd::COMPARE_CLOSE, &e),
            ebene == Overlay::Compare,
            "{ebene:?}"
        );
    }
}

/// N7 Task 14: Batch-Apply nur mit Freigabe der App (Bibliothek, Auswahl,
/// Katalog), Rueckgaengig nur mit gueltigem Datensatz (auch im Editor).
#[test]
fn batch_befehle_folgen_der_freigabe() {
    let bus = CommandBus::builtin();
    let bib = CommandEnv {
        editor: false,
        library: true,
        ..env(2, false)
    };
    assert!(!bus.is_enabled(cmd::PRESETS_BATCH_APPLY, &bib));
    assert!(bus.is_enabled(
        cmd::PRESETS_BATCH_APPLY,
        &CommandEnv {
            batch_apply: true,
            ..bib
        }
    ));
    assert!(
        !bus.is_enabled(
            cmd::PRESETS_BATCH_APPLY,
            &CommandEnv {
                batch_apply: true,
                ..env(1, true)
            }
        ),
        "nicht im Editor"
    );
    let a = bus.get(cmd::PRESETS_BATCH_UNDO).unwrap();
    assert_eq!(a.context, CommandContext::Global);
    assert_eq!(a.menu_path, Some(strings::MENU_EDIT));
    assert!(!bus.is_enabled(cmd::PRESETS_BATCH_UNDO, &env(1, true)));
    assert!(bus.is_enabled(
        cmd::PRESETS_BATCH_UNDO,
        &CommandEnv {
            batch_undo: true,
            ..env(1, true)
        }
    ));
}

/// N11 Task 5 (Pre-Flight F8): „Lumen-Ordner verschieben …“ nur mit
/// `move_lumen_folder` (Katalog offen, keine Wurzel aus der Umgebung), in
/// Editor und Bibliothek.
#[test]
fn lumen_ordner_verschieben_freischaltung() {
    let bus = CommandBus::builtin();
    let c = bus.get(cmd::FILE_MOVE_LUMEN_FOLDER).unwrap();
    assert_eq!(c.context, CommandContext::Global);
    assert_eq!(c.menu_path, Some(strings::MENU_FILE));
    assert_eq!(
        cmd::FILE_MOVE_LUMEN_FOLDER,
        "builtin.file.move_lumen_folder"
    );
    let ohne = env(0, false);
    assert!(!bus.is_enabled(cmd::FILE_MOVE_LUMEN_FOLDER, &ohne));
    let bib = CommandEnv {
        editor: false,
        library: true,
        catalog: true,
        ..ohne
    };
    assert!(!bus.is_enabled(cmd::FILE_MOVE_LUMEN_FOLDER, &bib));
    for e in [bib, ohne] {
        assert!(bus.is_enabled(
            cmd::FILE_MOVE_LUMEN_FOLDER,
            &CommandEnv {
                move_lumen_folder: true,
                ..e
            }
        ));
    }
}

/// N11 Task 10 (Pre-Flight F8): „Bibliothek → Schärfe prüfen“ nur in der
/// Bibliothek mit `sharpness_check` (Katalog offen, kein Lauf aktiv).
#[test]
fn schaerfe_pruefen_freischaltung() {
    let bus = CommandBus::builtin();
    let c = bus.get(cmd::LIBRARY_SHARPNESS_CHECK).unwrap();
    assert_eq!(
        cmd::LIBRARY_SHARPNESS_CHECK,
        "builtin.library.sharpness_check"
    );
    assert_eq!(c.context, CommandContext::Library);
    assert_eq!(c.menu_path, Some(strings::MENU_LIBRARY));
    assert_eq!(c.title, strings::CMD_LIBRARY_SHARPNESS_CHECK);
    let bib = CommandEnv {
        editor: false,
        library: true,
        catalog: true,
        ..env(0, false)
    };
    assert!(!bus.is_enabled(cmd::LIBRARY_SHARPNESS_CHECK, &bib));
    let an = CommandEnv {
        sharpness_check: true,
        ..bib
    };
    assert!(bus.is_enabled(cmd::LIBRARY_SHARPNESS_CHECK, &an));
    // Nur in der Bibliothek.
    assert!(!bus.is_enabled(
        cmd::LIBRARY_SHARPNESS_CHECK,
        &CommandEnv {
            library: false,
            editor: true,
            ..an
        }
    ));
    // Unter Lupe/Vergleich aus (Positivliste, Task 7).
    for surface in [Overlay::Loupe { zoomed: false }, Overlay::Compare] {
        assert!(!bus.is_enabled(cmd::LIBRARY_SHARPNESS_CHECK, &CommandEnv { surface, ..an }));
    }
}

/// N11 Task 7: unter Lupe und Vergleich sind nur die Menuebefehle der
/// Positivliste `MENU_UNDER_OVERLAY` an (`VIEW_EDITOR` nur unter der Lupe,
/// mit `loupe_edit`); jeder andere Menuebefehl und jeder Plugin-Befehl ist
/// aus. Die Zahl der Menuebefehle kommt aus der Registry, nicht aus einer
/// festen Konstante.
#[test]
fn menue_unter_lupe_und_vergleich() {
    let mut bus = CommandBus::builtin();
    bus.register(plugin_befehl("x.foo")).unwrap();
    let voll = CommandEnv {
        editor: true,
        library: true,
        selection: 1,
        editable: true,
        mask_counts: [0; 2],
        card: true,
        export: true,
        surface: Overlay::None,
        loupe_target: true,
        loupe_can_zoom: true,
        loupe_1to1: true,
        pair: true,
        has_presets: true,
        catalog: true,
        loaded_preset: true,
        batch_apply: true,
        batch_undo: true,
        move_lumen_folder: true,
        loupe_edit: true,
        sharpness_check: true,
    };
    let menue: Vec<&'static str> = bus
        .commands()
        .iter()
        .filter(|c| c.menu_path.is_some())
        .map(|c| c.id)
        .collect();
    assert!(menue.contains(&cmd::FILE_MOVE_LUMEN_FOLDER));
    assert!(menue.contains(&cmd::LIBRARY_SHARPNESS_CHECK));
    for id in MENU_UNDER_OVERLAY {
        assert!(menue.contains(&id), "{id} ist ein Menuebefehl");
    }
    for surface in [Overlay::Loupe { zoomed: false }, Overlay::Compare] {
        let e = CommandEnv { surface, ..voll };
        for &id in &menue {
            let erwartet = MENU_UNDER_OVERLAY.contains(&id)
                && !(id == cmd::VIEW_EDITOR && surface == Overlay::Compare);
            assert_eq!(bus.is_enabled(id, &e), erwartet, "{id} unter {surface:?}");
        }
        assert!(!bus.is_enabled("x.foo", &e), "Plugin unter {surface:?}");
    }
    let lupe = CommandEnv {
        surface: Overlay::Loupe { zoomed: true },
        ..voll
    };
    assert!(!bus.is_enabled(cmd::FILE_MOVE_LUMEN_FOLDER, &lupe));
    // VIEW_EDITOR unter der Lupe ohne Sitzung: nur mit `loupe_edit`.
    let ohne_bild = CommandEnv {
        selection: 0,
        ..lupe
    };
    assert!(!bus.is_enabled(
        cmd::VIEW_EDITOR,
        &CommandEnv {
            loupe_edit: false,
            ..ohne_bild
        }
    ));
    assert!(bus.is_enabled(cmd::VIEW_EDITOR, &ohne_bild));
    // Gegenprobe ohne Ebene.
    for id in [cmd::VIEW_LIBRARY, cmd::FILE_OPEN, cmd::EDIT_UNDO] {
        assert!(bus.is_enabled(id, &voll), "{id} ohne Ebene");
    }
}
