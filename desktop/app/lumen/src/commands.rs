//! Befehlsbus (Spec „Plugin-Nahtstellen“, Plugin-Spec „Befehle und Menüs“).
//!
//! Jede Aktion aus Werkzeugleiste, Menue, Tasten und Bannern laeuft als
//! Befehls-ID ueber `CommandBus::dispatch`; die App matcht auf die
//! zurueckgegebene ID. Die eingebauten IDs stehen in
//! `lumen_core::editor::keys::cmd` (Builder-Ruling 6).
//!
//! Freischaltung (`is_enabled`), in dieser Reihenfolge:
//! 1. Kontext `Editor` braucht die Editor-Ansicht (`CommandEnv::editor`),
//!    Kontext `Library` die Bibliothek (`CommandEnv::library`, N6).
//! 2. `needs_editable` (nur eingebaute Befehle, Ruling 14) braucht ein
//!    bearbeitbares Bild; bei HE ist `selection = 1`, aber `editable = false`.
//!    `builtin.import.card` braucht eine erkannte Karte (`CommandEnv::card`),
//!    `builtin.file.export` ein exportierbares Ziel (`CommandEnv::export`, N8),
//!    `builtin.file.move_lumen_folder` einen offenen Katalog ohne Wurzel aus
//!    der Umgebung (`CommandEnv::move_lumen_folder`, N11),
//!    `builtin.library.sharpness_check` einen Katalog ohne laufende
//!    Schaerfe-Pruefung (`CommandEnv::sharpness_check`, N11).
//! 3. Masken-Kontingent (nur eingebaute Add-Befehle, Spec „Tastenbelegung“):
//!    aus, wenn die Art schon `max_count` Masken hat.
//! 4. `enabled_when` ueber den Ausdrucks-Auswerter aus
//!    `lumen-plugin-manifest` mit `editor`, `library`, `selection`.

use std::collections::BTreeMap;

use lumen_core::editor::keys::{Overlay, cmd};
use lumen_core::mask::{MaskInstance, MaskKind, count_by_kind};
use lumen_plugin_manifest::ParamDecl;
use lumen_plugin_manifest::expr::{EvalEnv, Expr, ExprContext, eval, parse_expr, typecheck};

use crate::builtin_panels::panel_cmd;
use crate::keymap::Keymap;
use crate::session::banner_cmd;
use crate::strings;

/// Wo ein Befehl gilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandContext {
    /// Datei, Hilfe, Beenden: auch ohne Bild.
    Global,
    /// Braucht die Editor-Ansicht.
    Editor,
    /// Braucht die Bibliothek (N6); ausserhalb der Bibliothek aus.
    Library,
}

/// Herkunft eines Befehls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandSource {
    Builtin,
    /// Plugin-ID; die Befehls-ID muss mit `<plugin-id>.` beginnen.
    Plugin(String),
}

#[derive(Clone, Debug)]
pub struct Command {
    pub id: &'static str,
    /// Titel, auch der Text des Menueeintrags.
    pub title: &'static str,
    /// Menue der Menueleiste (`strings::MENU_*`), `None` = in keinem Menue.
    pub menu_path: Option<&'static str>,
    pub context: CommandContext,
    pub enabled_when: Option<Expr>,
    /// Nur eingebaut (Ruling 14), fuer Plugin-Ausdruecke unsichtbar.
    pub needs_editable: bool,
    pub source: CommandSource,
}

/// Zustand, gegen den Befehle freigeschaltet werden. N3: `editor = true`,
/// `library = false`, `selection` = 1 solange ein Bild offen ist (auch HE).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandEnv {
    pub editor: bool,
    pub library: bool,
    pub selection: u32,
    /// Nur fuer `needs_editable`, nicht Teil von `EvalEnv`.
    pub editable: bool,
    /// Masken je Art in Reihenfolge `MaskKind::ALL` (`mask_index`), nur fuer
    /// die eingebauten Add-Befehle, nicht Teil von `EvalEnv`.
    pub mask_counts: [usize; MaskKind::ALL.len()],
    /// Eine Karte ist erkannt (`builtin.import.card`, N6 Task 17), nicht
    /// Teil von `EvalEnv`.
    pub card: bool,
    /// Export moeglich (`builtin.file.export`, N8): Export-Thread da und im
    /// Editor ein bearbeitbares Bild bzw. in der Bibliothek Bilder in der
    /// Ergebnisliste (Auswahl oder aktives Bild). Nicht Teil von `EvalEnv`.
    pub export: bool,
    /// Was ueber der Hauptansicht liegt (N7: Lupe, Vergleich, Dialog); nicht
    /// Teil von `EvalEnv`.
    pub surface: Overlay,
    /// Die Lupe hat ein Ziel: Liste nicht leer (aktives Bild, sonst das
    /// erste). Nicht Teil von `EvalEnv`.
    pub loupe_target: bool,
    /// Die Lupe zeigt irgendein Bild (Proxy oder Cache-Bild, Ruling 15):
    /// `builtin.loupe.zoom_toggle` an. Nicht Teil von `EvalEnv` (wie
    /// `loupe_target`, Task 4; ein Host-Bezeichner wuerde einen
    /// Plugin-Parameternamen reservieren).
    pub loupe_can_zoom: bool,
    /// `builtin.view.loupe_1to1` moeglich (N7 Task 15): Editor mit Bild aus
    /// dem Katalog, Datei erreichbar. Nicht Teil von `EvalEnv`.
    pub loupe_1to1: bool,
    /// Genau zwei Bilder der Ergebnisliste ausgewaehlt (`compare_pair`,
    /// Knopf `compare-open`). `builtin.library.compare_open` bleibt auch
    /// ohne Paar an (Taste C sagt dann an). Nicht Teil von `EvalEnv`
    /// (Controller-Ruling N7: Freigabe prueft die App).
    pub pair: bool,
    /// Preset-Dialog erreichbar (N7 Task 12): Editor mit offenem Bild und
    /// Katalog. Nicht Teil von `EvalEnv`.
    pub has_presets: bool,
    /// Ein Katalog ist da (`builtin.presets.import_yaml`, N7 Task 13, auch
    /// in der Bibliothek). Nicht Teil von `EvalEnv`.
    pub catalog: bool,
    /// Die Editor-Sitzung hat ein geladenes Preset
    /// (`builtin.presets.export_yaml`). Nicht Teil von `EvalEnv`.
    pub loaded_preset: bool,
    /// Batch-Apply moeglich (N7 Task 14): Bibliothek mit Katalog, Auswahl,
    /// keine andere Ebene. Nicht Teil von `EvalEnv`.
    pub batch_apply: bool,
    /// Eine Preset-Anwendung laesst sich zuruecknehmen (letzte
    /// `batch_undo_status`-Antwort, Ruling 18). Nicht Teil von `EvalEnv`.
    pub batch_undo: bool,
    /// „Lumen-Ordner verschieben …“ moeglich (N11, Pre-Flight F8): Katalog
    /// offen, keine Wurzel aus der Umgebung. Nicht Teil von `EvalEnv`.
    pub move_lumen_folder: bool,
    /// Die Lupe ist offen und ihr Bild erreichbar (`Reach::Ok`, dieselbe
    /// Bedingung wie der Knopf `loupe-edit`): `builtin.view.editor` oeffnet
    /// dann das Lupenbild (N11 Task 7). Nicht Teil von `EvalEnv`.
    pub loupe_edit: bool,
    /// „Bibliothek → Schärfe prüfen“ moeglich (N11 Task 10, Pre-Flight F8):
    /// Katalog offen, Bilder in der Ansicht, kein Lauf und keine offene
    /// Anfrage. Nicht Teil von `EvalEnv`.
    pub sharpness_check: bool,
}

/// Menuebefehle, die unter Lupe und Vergleich (`Overlay::Loupe`/
/// `Overlay::Compare`) an bleiben (N11 Task 7, Positivliste): die drei
/// Reiter (Bibliothek/Marketplace schliessen die Ebene zuerst, Editor nur
/// unter der Lupe und mit `loupe_edit`), Beenden, die Schaerfe-Anzeige,
/// Hilfe/Info und zwei Einstellungen. Jeder andere Menuebefehl und jeder
/// Plugin-Befehl ist dort aus, auch jeder spaeter hinzugefuegte.
pub const MENU_UNDER_OVERLAY: [&str; 11] = [
    cmd::VIEW_LIBRARY,
    cmd::VIEW_MARKETPLACE,
    cmd::VIEW_EDITOR,
    cmd::FILE_QUIT,
    cmd::LOUPE_SHARPNESS_SET_OFF,
    cmd::LOUPE_SHARPNESS_SET_EDGES,
    cmd::LOUPE_SHARPNESS_SET_HEATMAP,
    cmd::HELP_SHORTCUTS,
    cmd::HELP_ABOUT,
    cmd::LIBRARY_TOGGLE_XMP_WRITE,
    cmd::LIBRARY_AUTO_ADVANCE,
];

impl CommandEnv {
    /// Spalte der Art in `mask_counts` (Position in `MaskKind::ALL`).
    pub fn mask_index(kind: MaskKind) -> usize {
        MaskKind::ALL
            .iter()
            .position(|k| *k == kind)
            .expect("jede Art steht in MaskKind::ALL")
    }

    /// Zaehlt die Masken je Art fuer `mask_counts`.
    pub fn count_masks(masks: &[MaskInstance]) -> [usize; MaskKind::ALL.len()] {
        MaskKind::ALL.map(|k| count_by_kind(masks, k))
    }

    /// Die Art hat noch Platz (`count_by_kind < max_count`).
    pub fn mask_room(&self, kind: MaskKind) -> bool {
        self.mask_counts[Self::mask_index(kind)] < kind.max_count()
    }
}

/// Add-Befehl einer Maskenart (eine Zeile je Art; der `match` erzwingt sie).
pub const fn add_mask_command(kind: MaskKind) -> &'static str {
    match kind {
        MaskKind::Linear => cmd::MASK_ADD_LINEAR,
        MaskKind::Radial => cmd::MASK_ADD_RADIAL,
    }
}

/// Art eines Add-Befehls, `None` fuer alle anderen Befehle.
pub fn mask_kind_of_add(id: &str) -> Option<MaskKind> {
    MaskKind::ALL
        .into_iter()
        .find(|k| add_mask_command(*k) == id)
}

#[derive(Clone, Debug)]
pub struct CommandBus {
    commands: Vec<Command>,
    keymap: Keymap,
}

/// Zeile der eingebauten Befehlstabelle: (id, Titel, Menue, Kontext,
/// braucht Bild, braucht bearbeitbares Bild).
type Zeile = (
    &'static str,
    &'static str,
    Option<&'static str>,
    CommandContext,
    bool,
    bool,
);

/// Bedingung „Bild offen“ der eingebauten Befehle.
const MIT_BILD: &str = "selection > 0";

impl CommandBus {
    /// Leerer Bus mit der eingebauten Tastenbelegung.
    pub fn new() -> Self {
        CommandBus {
            commands: Vec::new(),
            keymap: Keymap::builtin(),
        }
    }

    /// Alle eingebauten Befehle. Die Reihenfolge ist die der Menues.
    pub fn builtin() -> Self {
        use CommandContext::{Editor, Global};
        // (id, Titel, Menue, Kontext, braucht Bild, braucht bearbeitbares Bild)
        let tabelle: [Zeile; 54] = [
            (
                cmd::FILE_OPEN,
                strings::MENU_FILE_OPEN,
                Some(strings::MENU_FILE),
                Global,
                false,
                false,
            ),
            // N6 Task 15: „Datei → Ordner hinzufügen …“ (Strg+Umschalt+I);
            // ohne Katalog tut der Befehl nichts.
            (
                cmd::IMPORT_ADD_FOLDER,
                strings::MENU_FILE_ADD_FOLDER,
                Some(strings::MENU_FILE),
                Global,
                false,
                false,
            ),
            // N6 Task 17: „Datei → Von Karte importieren …“
            // (Strg+Umschalt+K), nur mit erkannter Karte.
            (
                cmd::IMPORT_CARD,
                strings::MENU_FILE_IMPORT_CARD,
                Some(strings::MENU_FILE),
                Global,
                false,
                false,
            ),
            // N8: „Datei → Exportieren …“ (Strg+E), Editor und Bibliothek.
            (
                cmd::FILE_EXPORT,
                strings::MENU_FILE_EXPORT,
                Some(strings::MENU_FILE),
                Global,
                false,
                false,
            ),
            // N11: „Datei → Lumen-Ordner verschieben …“; aus ohne offenen
            // Katalog und bei Wurzeln aus der Umgebung
            // (`CommandEnv::move_lumen_folder`).
            (
                cmd::FILE_MOVE_LUMEN_FOLDER,
                strings::MENU_FILE_MOVE_LUMEN_FOLDER,
                Some(strings::MENU_FILE),
                Global,
                false,
                false,
            ),
            (
                cmd::FILE_QUIT,
                strings::MENU_FILE_QUIT,
                Some(strings::MENU_FILE),
                Global,
                false,
                false,
            ),
            (
                cmd::EDIT_UNDO,
                strings::MENU_EDIT_UNDO,
                Some(strings::MENU_EDIT),
                Editor,
                true,
                true,
            ),
            (
                cmd::EDIT_REDO,
                strings::MENU_EDIT_REDO,
                Some(strings::MENU_EDIT),
                Editor,
                true,
                true,
            ),
            (
                cmd::EDIT_RESET_ALL,
                strings::MENU_EDIT_RESET_ALL,
                Some(strings::MENU_EDIT),
                Editor,
                true,
                true,
            ),
            // N4 (Spec „Tastenbelegung“): Menue „Bearbeiten“ nach
            // „Alles zurücksetzen“.
            (
                cmd::GEOMETRY_CROP_TOGGLE,
                strings::CMD_CROP_TOGGLE,
                Some(strings::MENU_EDIT),
                Editor,
                true,
                true,
            ),
            (
                cmd::GEOMETRY_RESET,
                strings::CMD_GEOMETRY_RESET,
                Some(strings::MENU_EDIT),
                Editor,
                true,
                true,
            ),
            (
                cmd::MASK_ADD_LINEAR,
                strings::CMD_ADD_LINEAR_MASK,
                Some(strings::MENU_EDIT),
                Editor,
                true,
                true,
            ),
            (
                cmd::MASK_ADD_RADIAL,
                strings::CMD_ADD_RADIAL_MASK,
                Some(strings::MENU_EDIT),
                Editor,
                true,
                true,
            ),
            // N7 Task 14: letzte Preset-Anwendung zuruecknehmen (auch im
            // Editor; Titel im Menue mit Preset und Anzahl).
            (
                cmd::PRESETS_BATCH_UNDO,
                strings::CMD_PRESETS_BATCH_UNDO,
                Some(strings::MENU_EDIT),
                Global,
                false,
                false,
            ),
            (
                cmd::VIEW_RESET,
                strings::MENU_VIEW_RESET,
                Some(strings::MENU_VIEW),
                Editor,
                true,
                false,
            ),
            (
                cmd::VIEW_COMPARE,
                strings::MENU_VIEW_COMPARE,
                Some(strings::MENU_VIEW),
                Editor,
                true,
                true,
            ),
            // N7 Task 15 (Manuel O4 = a): Lupe 1:1 am Ausschnitt; immer im
            // Menue, an nur mit Katalogbild (`CommandEnv::loupe_1to1`).
            (
                cmd::VIEW_LOUPE_1TO1,
                strings::CMD_LOUPE_1TO1,
                Some(strings::MENU_VIEW),
                Editor,
                true,
                false,
            ),
            (
                cmd::HELP_SHORTCUTS,
                strings::MENU_HELP_SHORTCUTS,
                Some(strings::MENU_HELP),
                Global,
                false,
                false,
            ),
            (
                cmd::HELP_ONBOARDING,
                strings::MENU_HELP_ONBOARDING,
                Some(strings::MENU_HELP),
                Global,
                false,
                false,
            ),
            (
                cmd::HELP_CHECK_UPDATE,
                strings::MENU_HELP_CHECK_UPDATE,
                Some(strings::MENU_HELP),
                Global,
                false,
                false,
            ),
            (
                cmd::HELP_ABOUT,
                strings::MENU_HELP_ABOUT,
                Some(strings::MENU_HELP),
                Global,
                false,
                false,
            ),
            (cmd::ESCAPE, strings::CMD_ESCAPE, None, Global, false, false),
            // N6: Ansichtswechsel (Taste `G` im Editor), Menue „Ansicht“
            // (Plan N6 Task 12).
            (
                cmd::VIEW_LIBRARY,
                strings::CMD_VIEW_LIBRARY,
                Some(strings::MENU_VIEW),
                Global,
                false,
                false,
            ),
            (
                cmd::VIEW_EDITOR,
                strings::CMD_VIEW_EDITOR,
                Some(strings::MENU_VIEW),
                Global,
                true,
                false,
            ),
            // N9 Task 12: Hauptbereich Marketplace (ohne Netz tut der
            // Befehl nichts).
            (
                cmd::VIEW_MARKETPLACE,
                strings::CMD_VIEW_MARKETPLACE,
                Some(strings::MENU_VIEW),
                Global,
                false,
                false,
            ),
            // N9 Task 13: Konto-Leiste im Marketplace (ohne Menue, ohne
            // Taste; ohne Netz tun beide nichts).
            (
                cmd::ACCOUNT_LOGIN,
                strings::CMD_ACCOUNT_LOGIN,
                None,
                Global,
                false,
                false,
            ),
            (
                cmd::ACCOUNT_LOGOUT,
                strings::CMD_ACCOUNT_LOGOUT,
                None,
                Global,
                false,
                false,
            ),
            (
                cmd::VIEW_BYPASS_ON,
                strings::CMD_BYPASS_ON,
                None,
                Editor,
                true,
                true,
            ),
            // Loslassen ist nie gesperrt (Spec-Tabelle), sonst haengt der Bypass.
            (
                cmd::VIEW_BYPASS_OFF,
                strings::CMD_BYPASS_OFF,
                None,
                Global,
                false,
                false,
            ),
            (
                cmd::VIEW_ZOOM_IN,
                strings::CMD_ZOOM_IN,
                None,
                Editor,
                true,
                false,
            ),
            (
                cmd::VIEW_ZOOM_OUT,
                strings::CMD_ZOOM_OUT,
                None,
                Editor,
                true,
                false,
            ),
            (
                cmd::NAV_PREV,
                strings::CMD_NAV_PREV,
                None,
                Editor,
                true,
                false,
            ),
            (
                cmd::NAV_NEXT,
                strings::CMD_NAV_NEXT,
                None,
                Editor,
                true,
                false,
            ),
            (
                cmd::VIEW_PAN_LEFT,
                strings::CMD_PAN_LEFT,
                None,
                Editor,
                true,
                false,
            ),
            (
                cmd::VIEW_PAN_RIGHT,
                strings::CMD_PAN_RIGHT,
                None,
                Editor,
                true,
                false,
            ),
            (
                cmd::VIEW_PAN_UP,
                strings::CMD_PAN_UP,
                None,
                Editor,
                true,
                false,
            ),
            (
                cmd::VIEW_PAN_DOWN,
                strings::CMD_PAN_DOWN,
                None,
                Editor,
                true,
                false,
            ),
            (
                cmd::VIEW_WB_PICKER,
                strings::CMD_WB_PICKER,
                None,
                Editor,
                true,
                true,
            ),
            (
                cmd::EDIT_AUTO_TONE,
                strings::CMD_AUTO_TONE,
                None,
                Editor,
                true,
                true,
            ),
            (
                cmd::EDIT_AUTO_WB,
                strings::CMD_AUTO_WB,
                None,
                Editor,
                true,
                true,
            ),
            (
                cmd::EDIT_UPGRADE_PROCESS_VERSION,
                strings::CMD_UPGRADE_PROCESS_VERSION,
                None,
                Editor,
                true,
                true,
            ),
            // N4 ohne Menue: Knopf der Geometrie-Sektion (Task 14/17) und
            // Entfernen der gewaehlten Maske.
            (
                cmd::GEOMETRY_AUTO_STRAIGHTEN,
                strings::CMD_AUTO_STRAIGHTEN,
                None,
                Editor,
                true,
                true,
            ),
            (
                cmd::MASK_REMOVE_SELECTED,
                strings::CMD_REMOVE_SELECTED_MASK,
                None,
                Editor,
                true,
                true,
            ),
            // Knoepfe der Seitenleiste ohne Tastenkuerzel (Task 17).
            (
                panel_cmd::RESET_HSL,
                strings::HSL_RESET,
                None,
                Editor,
                true,
                true,
            ),
            // Knoepfe im Begleitdatei-Banner (Task 15).
            (
                banner_cmd::SIDECAR_APPLY_ANYWAY,
                strings::SIDECAR_APPLY_ANYWAY,
                None,
                Editor,
                true,
                true,
            ),
            (
                banner_cmd::SIDECAR_KEEP_ANYWAY,
                strings::SIDECAR_KEEP_ANYWAY,
                None,
                Editor,
                true,
                true,
            ),
            (
                banner_cmd::SIDECAR_DISCARD,
                strings::SIDECAR_DISCARD,
                None,
                Editor,
                true,
                true,
            ),
            (
                banner_cmd::SIDECAR_TAKE_FOREIGN,
                strings::SIDECAR_TAKE_FOREIGN,
                None,
                Editor,
                true,
                true,
            ),
            // Banner „Dieses Bild ist nicht im Katalog.“ (N6 Task 16): Bild
            // offen, auch nicht bearbeitbar.
            (
                banner_cmd::CATALOG_ADD_FOLDER,
                strings::CATALOG_ADD_FOLDER,
                None,
                Editor,
                true,
                false,
            ), // N7 Task 12: Preset-Dialog (Taste P, Knopf, Menue „Presets“)
            // und „Anwenden“ der Smart-Suggestion.
            (
                cmd::PRESETS_OPEN,
                strings::CMD_PRESETS_OPEN,
                Some(strings::MENU_PRESETS),
                Editor,
                true,
                false,
            ),
            (
                banner_cmd::SUGGESTION_APPLY,
                strings::SUGGESTION_APPLY,
                None,
                Editor,
                true,
                true,
            ),
            // N10 Task 5: Knopf im Update-Hinweis (auch in der Bibliothek).
            (
                banner_cmd::UPDATE_DOWNLOAD,
                strings::UPDATE_DOWNLOAD,
                None,
                Global,
                false,
                false,
            ),
            // N7 Task 13: YAML-Import (auch Bibliothek, mit Katalog) und
            // -Export des geladenen Presets.
            (
                cmd::PRESETS_IMPORT_YAML,
                strings::CMD_PRESETS_IMPORT_YAML,
                Some(strings::MENU_PRESETS),
                Global,
                false,
                false,
            ),
            (
                cmd::PRESETS_EXPORT_YAML,
                strings::CMD_PRESETS_EXPORT_YAML,
                Some(strings::MENU_PRESETS),
                Editor,
                false,
                false,
            ),
        ];
        let mit_bild = parse_expr(MIT_BILD).expect("eingebauter Ausdruck");
        let mut bus = CommandBus::new();
        for (id, title, menu_path, context, bild, bearbeitbar) in tabelle {
            bus.register(Command {
                id,
                title,
                menu_path,
                context,
                enabled_when: bild.then(|| mit_bild.clone()),
                needs_editable: bearbeitbar,
                source: CommandSource::Builtin,
            })
            .expect("eingebaute Befehle sind eindeutig");
        }
        // Bibliothek (Plan N6 Task 14): ohne Menue, nur in der Bibliothek.
        let mut bibliothek: Vec<(&'static str, &'static str)> = vec![
            (
                cmd::LIBRARY_TOGGLE_SELECT,
                strings::CMD_LIBRARY_TOGGLE_SELECT,
            ),
            (cmd::LIBRARY_SELECT_ALL, strings::CMD_LIBRARY_SELECT_ALL),
            (cmd::LIBRARY_OPEN_EDITOR, strings::CMD_LIBRARY_OPEN_EDITOR),
            (cmd::LIBRARY_FLAG_PICK, strings::CMD_LIBRARY_FLAG_PICK),
            (cmd::LIBRARY_FLAG_REJECT, strings::CMD_LIBRARY_FLAG_REJECT),
            (cmd::LIBRARY_FLAG_NONE, strings::CMD_LIBRARY_FLAG_NONE),
        ];
        bibliothek.extend(cmd::LIBRARY_RATE.map(|c| (c, strings::CMD_LIBRARY_RATE)));
        bibliothek.extend(cmd::LIBRARY_LABEL.map(|c| (c, strings::CMD_LIBRARY_LABEL)));
        for (id, title) in bibliothek {
            bus.register(Command {
                id,
                title,
                menu_path: None,
                context: CommandContext::Library,
                enabled_when: None,
                needs_editable: false,
                source: CommandSource::Builtin,
            })
            .expect("eingebaute Befehle sind eindeutig");
        }
        // Menue „Bibliothek“ (Plan N6 Task 15/20): F5, Stapel-Entfernen,
        // Vorschaubilder neu erzeugen.
        for (id, title) in [
            (cmd::LIBRARY_RESCAN, strings::CMD_LIBRARY_RESCAN),
            (
                cmd::LIBRARY_REMOVE_SELECTED,
                strings::CMD_LIBRARY_REMOVE_SELECTED,
            ),
            // N6 Task 20: Auswahl, sonst aktuelle Quelle.
            (
                cmd::LIBRARY_REBUILD_THUMBS,
                strings::CMD_LIBRARY_REBUILD_THUMBS,
            ),
            // N7 Task 14: Batch-Apply auf die Auswahl.
            (cmd::PRESETS_BATCH_APPLY, strings::CMD_PRESETS_BATCH_APPLY),
            // N11 Task 10: Schaerfe der angezeigten Bilder pruefen.
            (
                cmd::LIBRARY_SHARPNESS_CHECK,
                strings::CMD_LIBRARY_SHARPNESS_CHECK,
            ),
        ] {
            bus.register(Command {
                id,
                title,
                menu_path: Some(strings::MENU_LIBRARY),
                context: CommandContext::Library,
                enabled_when: None,
                needs_editable: false,
                source: CommandSource::Builtin,
            })
            .expect("eingebaute Befehle sind eindeutig");
        }
        // Lupe (N7 Task 4): Menue „Ansicht → Lupe“, Blaettern und Schliessen
        // ohne Menue; Auto-Weiter steht unten beim XMP-Haekchen.
        let lupe: [(
            &'static str,
            &'static str,
            Option<&'static str>,
            CommandContext,
        ); 5] = [
            (
                cmd::LIBRARY_LOUPE_OPEN,
                strings::CMD_LIBRARY_LOUPE_OPEN,
                Some(strings::MENU_VIEW),
                CommandContext::Library,
            ),
            (
                cmd::LOUPE_PREV,
                strings::CMD_LOUPE_PREV,
                None,
                CommandContext::Global,
            ),
            (
                cmd::LOUPE_NEXT,
                strings::CMD_LOUPE_NEXT,
                None,
                CommandContext::Global,
            ),
            (
                cmd::LOUPE_CLOSE,
                strings::CMD_LOUPE_CLOSE,
                None,
                CommandContext::Global,
            ),
            (
                cmd::LOUPE_ZOOM_TOGGLE,
                strings::LOUPE_ZOOM_TITLE,
                None,
                CommandContext::Global,
            ),
        ];
        for (id, title, menu_path, context) in lupe {
            bus.register(Command {
                id,
                title,
                menu_path,
                context,
                enabled_when: None,
                needs_editable: false,
                source: CommandSource::Builtin,
            })
            .expect("eingebaute Befehle sind eindeutig");
        }
        // Vergleich (N7 Task 7): ohne Menue (Web: Knopf `compare-open`,
        // Taste C ab Task 8).
        for (id, title, context) in [
            (
                cmd::LIBRARY_COMPARE_OPEN,
                strings::COMPARE_OPEN,
                CommandContext::Library,
            ),
            (
                cmd::COMPARE_CLOSE,
                strings::COMPARE_CLOSE,
                CommandContext::Global,
            ),
        ] {
            bus.register(Command {
                id,
                title,
                menu_path: None,
                context,
                enabled_when: None,
                needs_editable: false,
                source: CommandSource::Builtin,
            })
            .expect("eingebaute Befehle sind eindeutig");
        }
        // Schaerfe-Overlay (N7 Task 7c): ein Zustand fuer Lupe und
        // Vergleich, darum global und immer an (der Knopf bleibt bedienbar,
        // auch wenn nicht gemessen werden kann). Umschalten ohne Menue, die
        // drei Zustaende als Radio in „Ansicht → Schärfe-Anzeige“.
        for (id, title, menu_path) in [
            (
                cmd::LOUPE_SHARPNESS_CYCLE,
                strings::SHARPNESS_TOGGLE_TITLE,
                None,
            ),
            (
                cmd::LOUPE_SHARPNESS_SET_OFF,
                strings::SHARPNESS_OFF,
                Some(strings::MENU_VIEW),
            ),
            (
                cmd::LOUPE_SHARPNESS_SET_EDGES,
                strings::SHARPNESS_EDGES,
                Some(strings::MENU_VIEW),
            ),
            (
                cmd::LOUPE_SHARPNESS_SET_HEATMAP,
                strings::SHARPNESS_HEATMAP,
                Some(strings::MENU_VIEW),
            ),
        ] {
            bus.register(Command {
                id,
                title,
                menu_path,
                context: CommandContext::Global,
                enabled_when: None,
                needs_editable: false,
                source: CommandSource::Builtin,
            })
            .expect("eingebaute Befehle sind eindeutig");
        }
        // Menue „Bibliothek“ (Plan N6 Task 19): Haekchen „Bewertungen in XMP
        // schreiben“; eine Einstellung, darum auch ausserhalb der Bibliothek.
        bus.register(Command {
            id: cmd::LIBRARY_TOGGLE_XMP_WRITE,
            title: strings::CMD_LIBRARY_TOGGLE_XMP_WRITE,
            menu_path: Some(strings::MENU_LIBRARY),
            context: CommandContext::Global,
            enabled_when: None,
            needs_editable: false,
            source: CommandSource::Builtin,
        })
        .expect("eingebaute Befehle sind eindeutig");
        // Auto-Weiter (N7 Task 4): Einstellung, ueberall an; Haekchen
        // „Bibliothek → Nach Bewertung automatisch weiter“ mit demselben
        // Zustand wie die Checkbox der Lupe (Spec „Tastenbelegung“,
        // Menue-only-Umschalter; Abschluss-Review R1).
        bus.register(Command {
            id: cmd::LIBRARY_AUTO_ADVANCE,
            title: strings::CMD_LIBRARY_AUTO_ADVANCE,
            menu_path: Some(strings::MENU_LIBRARY),
            context: CommandContext::Global,
            enabled_when: None,
            needs_editable: false,
            source: CommandSource::Builtin,
        })
        .expect("eingebaute Befehle sind eindeutig");
        bus
    }

    /// Registriert einen Befehl. Fehler bei doppelter ID, bei einer ID, die
    /// nicht zur Quelle passt (`builtin.` nur eingebaut, Plugins nur mit
    /// eigenem Praefix), und bei einem Ausdruck, der nicht typprueft.
    pub fn register(&mut self, c: Command) -> Result<(), String> {
        if self.get(c.id).is_some() {
            return Err(format!("{}{}", strings::CMD_DUPLICATE_PREFIX, c.id));
        }
        let praefix_ok = match &c.source {
            CommandSource::Builtin => c.id.starts_with("builtin."),
            CommandSource::Plugin(p) => {
                !c.id.starts_with("builtin.")
                    && c.id
                        .strip_prefix(p.as_str())
                        .is_some_and(|rest| rest.len() > 1 && rest.starts_with('.'))
            }
        };
        if !praefix_ok {
            return Err(format!("{}{}", strings::CMD_FOREIGN_ID_PREFIX, c.id));
        }
        // Eingebaute Befehle haben keine Params; Plugin-Ausdruecke prueft der
        // Manifest-Validator gegen die Params des Plugins.
        if c.source == CommandSource::Builtin
            && let Some(e) = &c.enabled_when
        {
            let keine: BTreeMap<String, ParamDecl> = BTreeMap::new();
            typecheck(e, &keine, ExprContext::EnabledWhen)
                .map_err(|err| format!("{}{} ({err})", strings::CMD_BAD_EXPR_PREFIX, c.id))?;
        }
        self.commands.push(c);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Command> {
        self.commands.iter().find(|c| c.id == id)
    }

    /// Alle Befehle in Registrierungsreihenfolge.
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// Eintraege eines Menues (`strings::MENU_*`) in Reihenfolge.
    pub fn menu(&self, menu: &str) -> Vec<&Command> {
        self.commands
            .iter()
            .filter(|c| c.menu_path == Some(menu))
            .collect()
    }

    pub fn is_enabled(&self, id: &str, env: &CommandEnv) -> bool {
        let Some(c) = self.get(id) else {
            return false;
        };
        if c.context == CommandContext::Editor && !env.editor {
            return false;
        }
        if c.context == CommandContext::Library && !env.library {
            return false;
        }
        // Lupe/Vergleich (N11 Task 7): nur die Positivliste der Menuebefehle;
        // `VIEW_EDITOR` umgeht `MIT_BILD`, weil die Lupe auch ohne Sitzung in
        // den Editor fuehrt (Lupenbild).
        if matches!(env.surface, Overlay::Loupe { .. } | Overlay::Compare) {
            if c.id == cmd::VIEW_EDITOR {
                return matches!(env.surface, Overlay::Loupe { .. }) && env.loupe_edit;
            }
            if (c.menu_path.is_some() || matches!(c.source, CommandSource::Plugin(_)))
                && !MENU_UNDER_OVERLAY.contains(&c.id)
            {
                return false;
            }
        }
        if c.source == CommandSource::Builtin && c.needs_editable && !env.editable {
            return false;
        }
        if c.id == cmd::IMPORT_CARD && !env.card {
            return false;
        }
        if c.id == cmd::FILE_EXPORT && !env.export {
            return false;
        }
        if c.id == cmd::PRESETS_OPEN && !env.has_presets {
            return false;
        }
        if c.id == cmd::PRESETS_IMPORT_YAML && !env.catalog {
            return false;
        }
        if c.id == cmd::PRESETS_EXPORT_YAML && !(env.catalog && env.loaded_preset) {
            return false;
        }
        if c.id == cmd::PRESETS_BATCH_APPLY && !env.batch_apply {
            return false;
        }
        if c.id == cmd::PRESETS_BATCH_UNDO && !env.batch_undo {
            return false;
        }
        if c.id == cmd::FILE_MOVE_LUMEN_FOLDER && !env.move_lumen_folder {
            return false;
        }
        if c.id == cmd::LIBRARY_SHARPNESS_CHECK && !env.sharpness_check {
            return false;
        }
        // Lupe (N7 Task 4): Oeffnen nur mit Ziel und ohne andere Ebene,
        // Blaettern/Schliessen nur in der Lupe.
        if c.id == cmd::LIBRARY_LOUPE_OPEN && (!env.loupe_target || env.surface != Overlay::None) {
            return false;
        }
        if c.id == cmd::VIEW_LOUPE_1TO1 && (!env.loupe_1to1 || env.surface != Overlay::None) {
            return false;
        }
        if matches!(c.id, cmd::LOUPE_PREV | cmd::LOUPE_NEXT | cmd::LOUPE_CLOSE)
            && !matches!(env.surface, Overlay::Loupe { .. })
        {
            return false;
        }
        // Zoom (Task 6): nur in der Lupe und mit sichtbarem Bild; ausschalten
        // geht immer.
        if c.id == cmd::LOUPE_ZOOM_TOGGLE
            && !matches!(env.surface, Overlay::Loupe { zoomed: true })
            && !(matches!(env.surface, Overlay::Loupe { .. }) && env.loupe_can_zoom)
        {
            return false;
        }
        // Vergleich (Task 7): Oeffnen nur ohne andere Ebene (ohne Paar sagt
        // der Befehl an), Schliessen nur im Vergleich.
        if c.id == cmd::LIBRARY_COMPARE_OPEN && env.surface != Overlay::None {
            return false;
        }
        if c.id == cmd::COMPARE_CLOSE && env.surface != Overlay::Compare {
            return false;
        }
        if c.source == CommandSource::Builtin
            && let Some(kind) = mask_kind_of_add(c.id)
            && !env.mask_room(kind)
        {
            return false;
        }
        match &c.enabled_when {
            None => true,
            Some(e) => eval(
                e,
                &EvalEnv {
                    params: &|_| None,
                    selection: env.selection,
                    editor: env.editor,
                    library: env.library,
                },
            ),
        }
    }

    /// Loest einen Befehl aus: liefert seine ID, wenn er freigeschaltet ist,
    /// sonst `None` (dann passiert nichts).
    pub fn dispatch(&mut self, id: &str, env: &CommandEnv) -> Option<&'static str> {
        if self.is_enabled(id, env) {
            self.get(id).map(|c| c.id)
        } else {
            None
        }
    }

    /// Kuerzel fuer den Menueeintrag („Strg+Z“), aus der Keymap.
    pub fn shortcut_label(&self, id: &str) -> Option<String> {
        self.keymap.label(id)
    }

    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    pub fn keymap_mut(&mut self) -> &mut Keymap {
        &mut self.keymap
    }
}

impl Default for CommandBus {
    fn default() -> Self {
        Self::new()
    }
}
