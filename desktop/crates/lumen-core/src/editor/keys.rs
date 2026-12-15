//! Tastenbelegung von Editor und Bibliothek als reine Logik: Taste + Kontext
//! -> Befehls-ID.
//!
//! Port der Sperrlogik aus `frontend/src/editor/useKeyboardShortcuts.ts:21-140`
//! (Spec N3 „Tastenbelegung“). `BINDINGS` ist die einzige Liste der Tasten
//! (Builder-Ruling 15): `key_action`, die Keymap der App und der
//! Hilfe-Dialog (`shortcut_table`) werden daraus abgeleitet.
//!
//! N6 (Spec N6 „Tastenbelegung“, A39): jede Bindung hat einen `Scope`; sie
//! zaehlt nur bei `Scope::Global` oder `scope == KeyContext::view`.
//! Bibliotheks-Einzeltasten sperrt `library::shortcut_gate::is_shortcut_blocked`
//! (Port von `isShortcutBlocked`) und sie liefern ihre ID nur, wenn
//! `library::keys::library_key_action` (vektorgeprueft, unveraendert) dieselbe
//! Wirkung meldet; `LibraryKeyAction::Loupe` (`Enter`) zaehlt in N6 als
//! `open_editor` (Plan-Ruling 12, A21).
//!
//! Reihenfolge der Pruefung in `key_action`:
//! 1. `\` losgelassen: nie gesperrt (`onKeyUp`, :135-140).
//! 2. Sperrregel 1, Texteingabe fokussiert: alles gesperrt (`isTextInput`, :21-30, :74).
//! 3. Sperrregeln 2 und 3, Dialog oder Menue/Popup offen: nur Esc (`isModalOpen`, :32-38, :75).
//! 4. Sperrregel 5 (Teil): ein fokussierter Regler, Kurvenpunkt oder
//!    Split-Balken verbraucht alle Pfeiltasten selbst.
//! 5. Erste Bindung der Ansicht, deren Taste, Ausloeser und Tor passen; das
//!    Tor enthaelt Sperrregel 4 fuer Einzeltasten (`isSingleKeyShortcut`/
//!    `isSliderFocused`, :46-64, :77-82), in der Bibliothek stattdessen
//!    `is_shortcut_blocked`.

use crate::library::keys::{KeyInput, LibraryKeyAction, library_key_action};
use crate::library::meta::{ColorLabel, ImageFlag};
use crate::library::shortcut_gate::is_shortcut_blocked;

/// Befehls-IDs (Builder-Ruling 6). Die App registriert sie im Befehlsbus.
pub mod cmd {
    pub const ESCAPE: &str = "builtin.escape";
    pub const EDIT_RESET_ALL: &str = "builtin.edit.reset_all";
    pub const VIEW_BYPASS_ON: &str = "builtin.view.bypass_on";
    pub const VIEW_BYPASS_OFF: &str = "builtin.view.bypass_off";
    pub const FILE_OPEN: &str = "builtin.file.open";
    pub const EDIT_UNDO: &str = "builtin.edit.undo";
    pub const EDIT_REDO: &str = "builtin.edit.redo";
    pub const HELP_SHORTCUTS: &str = "builtin.help.shortcuts";
    pub const VIEW_ZOOM_IN: &str = "builtin.view.zoom_in";
    pub const VIEW_ZOOM_OUT: &str = "builtin.view.zoom_out";
    pub const VIEW_RESET: &str = "builtin.view.reset";
    pub const NAV_PREV: &str = "builtin.nav.prev";
    pub const NAV_NEXT: &str = "builtin.nav.next";
    pub const VIEW_PAN_LEFT: &str = "builtin.view.pan_left";
    pub const VIEW_PAN_RIGHT: &str = "builtin.view.pan_right";
    pub const VIEW_PAN_UP: &str = "builtin.view.pan_up";
    pub const VIEW_PAN_DOWN: &str = "builtin.view.pan_down";
    pub const VIEW_COMPARE: &str = "builtin.view.compare";
    pub const VIEW_WB_PICKER: &str = "builtin.view.wb_picker";
    pub const EDIT_AUTO_TONE: &str = "builtin.edit.auto_tone";
    pub const EDIT_AUTO_WB: &str = "builtin.edit.auto_wb";
    pub const EDIT_UPGRADE_PROCESS_VERSION: &str = "builtin.edit.upgrade_process_version";
    pub const FILE_QUIT: &str = "builtin.file.quit";
    pub const HELP_ABOUT: &str = "builtin.help.about";
    // N4 (Plan N4, Builder-Ruling 6).
    pub const GEOMETRY_CROP_TOGGLE: &str = "builtin.geometry.crop_toggle";
    pub const GEOMETRY_AUTO_STRAIGHTEN: &str = "builtin.geometry.auto_straighten";
    pub const GEOMETRY_RESET: &str = "builtin.geometry.reset";
    pub const MASK_ADD_LINEAR: &str = "builtin.mask.add_linear";
    pub const MASK_ADD_RADIAL: &str = "builtin.mask.add_radial";
    pub const MASK_REMOVE_SELECTED: &str = "builtin.mask.remove_selected";
    // N6 (Spec N6 „Tastenbelegung“, Plan N6 Task 11).
    pub const LIBRARY_TOGGLE_SELECT: &str = "builtin.library.toggle_select";
    pub const LIBRARY_RATE_0: &str = "builtin.library.rate_0";
    pub const LIBRARY_RATE_1: &str = "builtin.library.rate_1";
    pub const LIBRARY_RATE_2: &str = "builtin.library.rate_2";
    pub const LIBRARY_RATE_3: &str = "builtin.library.rate_3";
    pub const LIBRARY_RATE_4: &str = "builtin.library.rate_4";
    pub const LIBRARY_RATE_5: &str = "builtin.library.rate_5";
    /// `rate_0` … `rate_5`, Index = Bewertung.
    pub const LIBRARY_RATE: [&str; 6] = [
        LIBRARY_RATE_0,
        LIBRARY_RATE_1,
        LIBRARY_RATE_2,
        LIBRARY_RATE_3,
        LIBRARY_RATE_4,
        LIBRARY_RATE_5,
    ];
    pub const LIBRARY_LABEL_RED: &str = "builtin.library.label_red";
    pub const LIBRARY_LABEL_YELLOW: &str = "builtin.library.label_yellow";
    pub const LIBRARY_LABEL_GREEN: &str = "builtin.library.label_green";
    pub const LIBRARY_LABEL_BLUE: &str = "builtin.library.label_blue";
    /// Labels der Tasten 6–9 in Tastenreihenfolge (Lila hat keine Taste).
    pub const LIBRARY_LABEL: [&str; 4] = [
        LIBRARY_LABEL_RED,
        LIBRARY_LABEL_YELLOW,
        LIBRARY_LABEL_GREEN,
        LIBRARY_LABEL_BLUE,
    ];
    pub const LIBRARY_FLAG_PICK: &str = "builtin.library.flag_pick";
    pub const LIBRARY_FLAG_REJECT: &str = "builtin.library.flag_reject";
    pub const LIBRARY_FLAG_NONE: &str = "builtin.library.flag_none";
    pub const LIBRARY_OPEN_EDITOR: &str = "builtin.library.open_editor";
    pub const LIBRARY_SELECT_ALL: &str = "builtin.library.select_all";
    pub const LIBRARY_RESCAN: &str = "builtin.library.rescan";
    pub const LIBRARY_REMOVE_SELECTED: &str = "builtin.library.remove_selected";
    pub const LIBRARY_REBUILD_THUMBS: &str = "builtin.library.rebuild_thumbs";
    pub const LIBRARY_TOGGLE_XMP_WRITE: &str = "builtin.library.toggle_xmp_write";
    pub const IMPORT_ADD_FOLDER: &str = "builtin.import.add_folder";
    pub const IMPORT_CARD: &str = "builtin.import.card";
    pub const VIEW_LIBRARY: &str = "builtin.view.library";
    pub const VIEW_EDITOR: &str = "builtin.view.editor";
    // N8 (Spec N8 „Einstieg“).
    pub const FILE_EXPORT: &str = "builtin.file.export";
    // N7 Task 4: Lupe (Tasten dazu bringt Task 8).
    pub const LIBRARY_LOUPE_OPEN: &str = "builtin.library.loupe_open";
    pub const LIBRARY_AUTO_ADVANCE: &str = "builtin.library.auto_advance";
    pub const LOUPE_PREV: &str = "builtin.loupe.prev";
    pub const LOUPE_NEXT: &str = "builtin.loupe.next";
    pub const LOUPE_CLOSE: &str = "builtin.loupe.close";
    // N7 Task 6: 1:1-Zoom der Lupe (Taste `Z` bringt Task 8).
    pub const LOUPE_ZOOM_TOGGLE: &str = "builtin.loupe.zoom_toggle";
    // N7 Task 7: Vergleich zweier ausgewaehlter Bilder (Taste `C` bringt
    // Task 8).
    pub const LIBRARY_COMPARE_OPEN: &str = "builtin.library.compare_open";
    pub const COMPARE_CLOSE: &str = "builtin.compare.close";
    // N7 Task 7c: Schaerfe-Overlay in Lupe und Vergleich (Taste `S` bringt
    // Task 8); die drei `set`-Befehle stehen als Radio im Menue „Ansicht“.
    pub const LOUPE_SHARPNESS_CYCLE: &str = "builtin.loupe.sharpness_cycle";
    pub const LOUPE_SHARPNESS_SET_OFF: &str = "builtin.loupe.sharpness_set_off";
    pub const LOUPE_SHARPNESS_SET_EDGES: &str = "builtin.loupe.sharpness_set_edges";
    pub const LOUPE_SHARPNESS_SET_HEATMAP: &str = "builtin.loupe.sharpness_set_heatmap";
}

/// Oberste Flaeche ueber der Hauptansicht (N7): Lupe, Vergleich oder ein
/// anderer Dialog. Task 4 legt den Typ an, die Tastenwirkung kommt mit
/// Task 8.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Overlay {
    #[default]
    None,
    Loupe {
        zoomed: bool,
    },
    Compare,
    Dialog,
}

/// Wo eine Bindung gilt (A39: eine Tabelle fuer Editor und Bibliothek).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Scope {
    /// In beiden Ansichten.
    Global,
    #[default]
    Editor,
    Library,
}

/// Logische Taste (Tastaturlayout beachtet), nur die fuer den Editor relevanten.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum EdKey {
    Escape,
    Backslash,
    Num0,
    Questionmark,
    Plus,
    Equals,
    Minus,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    F1,
    O,
    Z,
    Y,
    R,
    P,
    E,
    // N6
    G,
    X,
    U,
    I,
    K,
    A,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    F5,
    Enter,
    Space,
    Other,
}

impl EdKey {
    /// Alle Varianten (fuer Vollstaendigkeitstests).
    pub const ALL: &'static [EdKey] = &[
        EdKey::Escape,
        EdKey::Backslash,
        EdKey::Num0,
        EdKey::Questionmark,
        EdKey::Plus,
        EdKey::Equals,
        EdKey::Minus,
        EdKey::ArrowLeft,
        EdKey::ArrowRight,
        EdKey::ArrowUp,
        EdKey::ArrowDown,
        EdKey::F1,
        EdKey::O,
        EdKey::Z,
        EdKey::Y,
        EdKey::R,
        EdKey::P,
        EdKey::E,
        EdKey::G,
        EdKey::X,
        EdKey::U,
        EdKey::I,
        EdKey::K,
        EdKey::A,
        EdKey::Num1,
        EdKey::Num2,
        EdKey::Num3,
        EdKey::Num4,
        EdKey::Num5,
        EdKey::Num6,
        EdKey::Num7,
        EdKey::Num8,
        EdKey::Num9,
        EdKey::F5,
        EdKey::Enter,
        EdKey::Space,
        EdKey::Other,
    ];

    /// Deutsche Beschriftung der Taste ohne Modifikatoren.
    pub fn label_de(self) -> &'static str {
        match self {
            EdKey::Escape => "Esc",
            EdKey::Backslash => "\\",
            EdKey::Num0 => "0",
            EdKey::Questionmark => "?",
            EdKey::Plus => "+",
            EdKey::Equals => "=",
            EdKey::Minus => "-",
            EdKey::ArrowLeft => "Pfeil links",
            EdKey::ArrowRight => "Pfeil rechts",
            EdKey::ArrowUp => "Pfeil oben",
            EdKey::ArrowDown => "Pfeil unten",
            EdKey::F1 => "F1",
            EdKey::O => "O",
            EdKey::Z => "Z",
            EdKey::Y => "Y",
            EdKey::R => "R",
            EdKey::P => "P",
            EdKey::E => "E",
            EdKey::G => "G",
            EdKey::X => "X",
            EdKey::U => "U",
            EdKey::I => "I",
            EdKey::K => "K",
            EdKey::A => "A",
            EdKey::Num1 => "1",
            EdKey::Num2 => "2",
            EdKey::Num3 => "3",
            EdKey::Num4 => "4",
            EdKey::Num5 => "5",
            EdKey::Num6 => "6",
            EdKey::Num7 => "7",
            EdKey::Num8 => "8",
            EdKey::Num9 => "9",
            EdKey::F5 => "F5",
            EdKey::Enter => "Enter",
            EdKey::Space => "Leertaste",
            EdKey::Other => "andere Taste",
        }
    }

    /// DOM-`key` der Web-Bibliothek fuer `library_key_action`: Ziffern nur
    /// ohne Umschalt (sonst liefert das Layout ein anderes Zeichen, § bzw. #),
    /// Buchstaben mit Umschalt gross (TS prueft `key.toLowerCase()`).
    fn dom_key(self, shift: bool) -> Option<&'static str> {
        let (klein, gross) = match self {
            EdKey::Num0 => ("0", None),
            EdKey::Num1 => ("1", None),
            EdKey::Num2 => ("2", None),
            EdKey::Num3 => ("3", None),
            EdKey::Num4 => ("4", None),
            EdKey::Num5 => ("5", None),
            EdKey::Num6 => ("6", None),
            EdKey::Num7 => ("7", None),
            EdKey::Num8 => ("8", None),
            EdKey::Num9 => ("9", None),
            EdKey::P => ("p", Some("P")),
            EdKey::X => ("x", Some("X")),
            EdKey::U => ("u", Some("U")),
            EdKey::E => ("e", Some("E")),
            EdKey::Z => ("z", Some("Z")),
            EdKey::Enter => ("Enter", Some("Enter")),
            EdKey::Questionmark => ("?", Some("?")),
            _ => return None,
        };
        if shift { gross } else { Some(klein) }
    }

    fn is_arrow(self) -> bool {
        matches!(
            self,
            EdKey::ArrowLeft | EdKey::ArrowRight | EdKey::ArrowUp | EdKey::ArrowDown
        )
    }
}

/// Modifikatoren. `ctrl` = `Modifiers::command` (Windows/Linux: Strg).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Taste plus Modifikatoren.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Chord {
    pub key: EdKey,
    pub mods: Mods,
}

impl Chord {
    pub const fn plain(key: EdKey) -> Self {
        Chord {
            key,
            mods: Mods {
                ctrl: false,
                shift: false,
                alt: false,
            },
        }
    }

    pub const fn ctrl(key: EdKey) -> Self {
        Chord {
            key,
            mods: Mods {
                ctrl: true,
                shift: false,
                alt: false,
            },
        }
    }

    pub const fn ctrl_shift(key: EdKey) -> Self {
        Chord {
            key,
            mods: Mods {
                ctrl: true,
                shift: true,
                alt: false,
            },
        }
    }

    pub const fn shift(key: EdKey) -> Self {
        Chord {
            key,
            mods: Mods {
                ctrl: false,
                shift: true,
                alt: false,
            },
        }
    }

    /// „Strg+Umschalt+Z“, „Pfeil links“, „Umschalt+Pfeil rechts“ …
    pub fn label_de(&self) -> String {
        let mut s = String::new();
        if self.mods.ctrl {
            s.push_str("Strg+");
        }
        if self.mods.alt {
            s.push_str("Alt+");
        }
        if self.mods.shift {
            s.push_str("Umschalt+");
        }
        s.push_str(self.key.label_de());
        s
    }

    /// Passt ein gedrueckter `key` mit `mods` auf diesen Akkord?
    ///
    /// - Esc und `\`: Modifikatoren egal (Web: `e.key === "Escape"` ohne
    ///   Modifikator-Pruefung, :86; `\` per AltGr = Strg+Alt unter Windows, :50-52).
    /// - `? + = -`: Umschalt egal, weil das Zeichen je nach Layout Umschalt
    ///   braucht (`?` = Umschalt+ss, US `+` = Umschalt+=); Strg und Alt muessen
    ///   passen (`plain`-Pruefung :84, :125-131).
    /// - sonst: Modifikatoren exakt (`0` ohne Strg/Umschalt/Alt, Spec-Tabelle).
    pub fn matches(&self, key: EdKey, mods: Mods) -> bool {
        if self.key != key {
            return false;
        }
        match key {
            EdKey::Escape | EdKey::Backslash => true,
            EdKey::Questionmark | EdKey::Plus | EdKey::Equals | EdKey::Minus => {
                self.mods.ctrl == mods.ctrl && self.mods.alt == mods.alt
            }
            _ => self.mods == mods,
        }
    }
}

/// Reservierte Tasten je Scope (Konfliktschicht), noch ohne Befehl. `R` ist
/// seit N4 echte Belegung (`cmd::GEOMETRY_CROP_TOGGLE`), Strg+E seit N8
/// (`cmd::FILE_EXPORT`); `P` ist nur im Editor reserviert, in der
/// Bibliothek „Ausgewählt“ (Spec N6).
pub const RESERVED: &[(Scope, Chord, &str)] =
    &[(Scope::Editor, Chord::plain(EdKey::P), "N7 Presets")];

/// Ein Tastenereignis (gedrueckt mit/ohne Wiederholung oder losgelassen).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEvent {
    pub key: EdKey,
    pub pressed: bool,
    pub repeat: bool,
    pub mods: Mods,
}

/// Zustand der App, der ueber Sperren und Tore entscheidet.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct KeyContext {
    /// Texteingabe fokussiert (Sperrregel 1).
    pub text_input: bool,
    /// Modaler Dialog offen (Sperrregel 2).
    pub modal_open: bool,
    /// Menue oder Popup offen (Sperrregel 3).
    pub popup_open: bool,
    /// Regler, Kurvenpunkt oder Split-Balken fokussiert (`Role::Slider`, Sperrregel 4/5).
    pub slider_focused: bool,
    /// `settings.toml: single_key_shortcuts` (Sperrregel 4).
    pub single_keys_enabled: bool,
    pub has_image: bool,
    pub editable: bool,
    pub viewport_focused: bool,
    /// Bibliothek: die Kachel bzw. Listenzeile selbst hat den Fokus, kein
    /// Knopf, keine Checkbox und kein Filter darin (Web `LibraryGrid.tsx:85`
    /// `event.target !== event.currentTarget` -> keine Bibliotheks-Taste).
    pub tile_focused: bool,
    /// Aktive Ansicht (`Editor` oder `Library`; Standard Editor).
    pub view: Scope,
}

/// Wann eine Bindung ausloest.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trigger {
    /// Druck, auch Wiederholung bei gehaltener Taste.
    Press,
    /// Druck ohne Wiederholung.
    PressNoRepeat,
    /// Loslassen.
    Release,
}

/// Was die App fuer eine Bindung braucht.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Need {
    Always,
    Editable,
    HasImage,
    ViewportAndImage,
    /// Bibliothek: Kachel oder Zeile fokussiert (`KeyContext::tile_focused`).
    TileFocused,
}

/// Tor einer Bindung.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Gate {
    pub need: Need,
    /// Einzeltaste: zusaetzlich gesperrt bei Regler-Fokus (Sperrregel 4) und
    /// bei `single_keys_enabled: false`.
    pub single_key: bool,
}

/// Eine Zeile der Tastenbelegung.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Binding {
    pub scope: Scope,
    pub chord: Chord,
    pub trigger: Trigger,
    pub command: &'static str,
    pub gate: Gate,
    /// Bedingung fuer den Hilfe-Dialog (UI-Text).
    pub condition_de: &'static str,
}

const fn bind(
    chord: Chord,
    trigger: Trigger,
    command: &'static str,
    need: Need,
    single_key: bool,
    condition_de: &'static str,
) -> Binding {
    scoped(
        Scope::Editor,
        chord,
        trigger,
        command,
        need,
        single_key,
        condition_de,
    )
}

const fn scoped(
    scope: Scope,
    chord: Chord,
    trigger: Trigger,
    command: &'static str,
    need: Need,
    single_key: bool,
    condition_de: &'static str,
) -> Binding {
    Binding {
        scope,
        chord,
        trigger,
        command,
        gate: Gate { need, single_key },
        condition_de,
    }
}

const COND_ESC: &str = "Menü, Dialog oder Pipette schließen";
const COND_RESET: &str = "Einzeltaste, mit bearbeitbarem Bild";
const COND_BYPASS: &str = "Einzeltaste, gedrückt halten; Loslassen ist nie gesperrt";
const COND_OPEN: &str = "immer außer Texteingabe und Dialog";
const COND_UNDO: &str = "auch bei fokussiertem Regler";
const COND_HELP: &str = "„?“ ist Einzeltaste, F1 nicht";
const COND_ZOOM: &str = "Einzeltaste, ohne Strg";
const COND_VIEW_RESET: &str = "mit Bild";
const COND_NAV: &str =
    "nicht bei Fokus auf Regler, Kurvenpunkt oder Split-Balken und nicht bei offenem Menü";
const COND_PAN: &str = "Bildfläche fokussiert, mit Bild";
const COND_CROP: &str = "Einzeltaste, mit bearbeitbarem Bild; Esc verlässt den Modus";
// N6 Bibliothek (Spec N6 „Tastenbelegung“).
const COND_LIB_ESC: &str = "Menü oder Popup schließen, sonst Auswahl aufheben";
const COND_LIB_SPACE: &str = "Kachel oder Zeile fokussiert";
const COND_LIB_META: &str = "Einzeltaste, fokussiertes Bild";
const COND_LIB_OPEN: &str = "Einzeltaste, fokussiertes Bild; Enter mit derselben Sperre";
const COND_LIB_SELECT_ALL: &str = "Bibliothek, außer Texteingabe";
const COND_LIB_RESCAN: &str = "Bibliothek";
const COND_IMPORT_FOLDER: &str = "außer Texteingabe und Dialog";
const COND_IMPORT_CARD: &str = "Karte erkannt";
const COND_VIEW_LIBRARY: &str = "Einzeltaste";
// N8 Export (Spec N8 „Einstieg“).
const COND_EXPORT: &str = "Editor: bearbeitbares Bild; Bibliothek: Auswahl oder aktives Bild";

/// Bibliotheks-Bindung auf der fokussierten Kachel/Zeile (Leertaste,
/// Meta-Tasten, E/Enter; Spec N6 „Tastenbelegung“).
const fn lib_tile(
    chord: Chord,
    trigger: Trigger,
    command: &'static str,
    single_key: bool,
    condition_de: &'static str,
) -> Binding {
    scoped(
        Scope::Library,
        chord,
        trigger,
        command,
        Need::TileFocused,
        single_key,
        condition_de,
    )
}

/// Bibliotheks-Bindung ohne Fokusbedingung.
const fn lib(
    chord: Chord,
    trigger: Trigger,
    command: &'static str,
    single_key: bool,
    condition_de: &'static str,
) -> Binding {
    scoped(
        Scope::Library,
        chord,
        trigger,
        command,
        Need::Always,
        single_key,
        condition_de,
    )
}

/// Bindung fuer beide Ansichten.
const fn global(
    chord: Chord,
    trigger: Trigger,
    command: &'static str,
    need: Need,
    single_key: bool,
    condition_de: &'static str,
) -> Binding {
    scoped(
        Scope::Global,
        chord,
        trigger,
        command,
        need,
        single_key,
        condition_de,
    )
}

/// Die Tastenbelegung in der Reihenfolge der Spec-Tabelle (Builder-Ruling 15).
pub const BINDINGS: &[Binding] = &[
    bind(
        Chord::plain(EdKey::Escape),
        Trigger::Press,
        cmd::ESCAPE,
        Need::Always,
        false,
        COND_ESC,
    ),
    bind(
        Chord::plain(EdKey::Num0),
        Trigger::Press,
        cmd::EDIT_RESET_ALL,
        Need::Editable,
        true,
        COND_RESET,
    ),
    bind(
        Chord::plain(EdKey::Backslash),
        Trigger::PressNoRepeat,
        cmd::VIEW_BYPASS_ON,
        Need::Always,
        true,
        COND_BYPASS,
    ),
    bind(
        Chord::plain(EdKey::Backslash),
        Trigger::Release,
        cmd::VIEW_BYPASS_OFF,
        Need::Always,
        false,
        COND_BYPASS,
    ),
    global(
        Chord::ctrl(EdKey::O),
        Trigger::Press,
        cmd::FILE_OPEN,
        Need::Always,
        false,
        COND_OPEN,
    ),
    // N8: Strg+E in beiden Ansichten (frueher in `RESERVED`); ob der Befehl
    // aktiv ist, entscheidet der Befehlsbus (Bild bearbeitbar bzw. Auswahl).
    global(
        Chord::ctrl(EdKey::E),
        Trigger::PressNoRepeat,
        cmd::FILE_EXPORT,
        Need::Always,
        false,
        COND_EXPORT,
    ),
    bind(
        Chord::ctrl(EdKey::Z),
        Trigger::Press,
        cmd::EDIT_UNDO,
        Need::Editable,
        false,
        COND_UNDO,
    ),
    bind(
        Chord::ctrl_shift(EdKey::Z),
        Trigger::Press,
        cmd::EDIT_REDO,
        Need::Editable,
        false,
        COND_UNDO,
    ),
    bind(
        Chord::ctrl(EdKey::Y),
        Trigger::Press,
        cmd::EDIT_REDO,
        Need::Editable,
        false,
        COND_UNDO,
    ),
    global(
        Chord::plain(EdKey::Questionmark),
        Trigger::Press,
        cmd::HELP_SHORTCUTS,
        Need::Always,
        true,
        COND_HELP,
    ),
    global(
        Chord::plain(EdKey::F1),
        Trigger::Press,
        cmd::HELP_SHORTCUTS,
        Need::Always,
        false,
        COND_HELP,
    ),
    bind(
        Chord::plain(EdKey::Plus),
        Trigger::Press,
        cmd::VIEW_ZOOM_IN,
        Need::Always,
        true,
        COND_ZOOM,
    ),
    bind(
        Chord::plain(EdKey::Equals),
        Trigger::Press,
        cmd::VIEW_ZOOM_IN,
        Need::Always,
        true,
        COND_ZOOM,
    ),
    bind(
        Chord::plain(EdKey::Minus),
        Trigger::Press,
        cmd::VIEW_ZOOM_OUT,
        Need::Always,
        true,
        COND_ZOOM,
    ),
    bind(
        Chord::ctrl(EdKey::Num0),
        Trigger::Press,
        cmd::VIEW_RESET,
        Need::HasImage,
        false,
        COND_VIEW_RESET,
    ),
    bind(
        Chord::plain(EdKey::ArrowLeft),
        Trigger::Press,
        cmd::NAV_PREV,
        Need::HasImage,
        false,
        COND_NAV,
    ),
    bind(
        Chord::plain(EdKey::ArrowRight),
        Trigger::Press,
        cmd::NAV_NEXT,
        Need::HasImage,
        false,
        COND_NAV,
    ),
    bind(
        Chord::shift(EdKey::ArrowLeft),
        Trigger::Press,
        cmd::VIEW_PAN_LEFT,
        Need::ViewportAndImage,
        false,
        COND_PAN,
    ),
    bind(
        Chord::shift(EdKey::ArrowRight),
        Trigger::Press,
        cmd::VIEW_PAN_RIGHT,
        Need::ViewportAndImage,
        false,
        COND_PAN,
    ),
    bind(
        Chord::shift(EdKey::ArrowUp),
        Trigger::Press,
        cmd::VIEW_PAN_UP,
        Need::ViewportAndImage,
        false,
        COND_PAN,
    ),
    bind(
        Chord::shift(EdKey::ArrowDown),
        Trigger::Press,
        cmd::VIEW_PAN_DOWN,
        Need::ViewportAndImage,
        false,
        COND_PAN,
    ),
    // N4-Ergaenzung der Tabelle (`useKeyboardShortcuts.ts:105-107`). Ohne
    // Wiederholung: ein gehaltenes R schaltet den Modus nur einmal um.
    bind(
        Chord::plain(EdKey::R),
        Trigger::PressNoRepeat,
        cmd::GEOMETRY_CROP_TOGGLE,
        Need::Editable,
        true,
        COND_CROP,
    ),
    // N6: G im Editor zur Bibliothek (Lightroom „Raster“).
    bind(
        Chord::plain(EdKey::G),
        Trigger::PressNoRepeat,
        cmd::VIEW_LIBRARY,
        Need::Always,
        true,
        COND_VIEW_LIBRARY,
    ),
    // N6 Bibliothek in der Reihenfolge der Spec-Tabelle.
    lib_tile(
        Chord::plain(EdKey::Space),
        Trigger::Press,
        cmd::LIBRARY_TOGGLE_SELECT,
        false,
        COND_LIB_SPACE,
    ),
    lib_tile(
        Chord::plain(EdKey::Num0),
        Trigger::Press,
        cmd::LIBRARY_RATE_0,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::Num1),
        Trigger::Press,
        cmd::LIBRARY_RATE_1,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::Num2),
        Trigger::Press,
        cmd::LIBRARY_RATE_2,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::Num3),
        Trigger::Press,
        cmd::LIBRARY_RATE_3,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::Num4),
        Trigger::Press,
        cmd::LIBRARY_RATE_4,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::Num5),
        Trigger::Press,
        cmd::LIBRARY_RATE_5,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::Num6),
        Trigger::Press,
        cmd::LIBRARY_LABEL_RED,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::Num7),
        Trigger::Press,
        cmd::LIBRARY_LABEL_YELLOW,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::Num8),
        Trigger::Press,
        cmd::LIBRARY_LABEL_GREEN,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::Num9),
        Trigger::Press,
        cmd::LIBRARY_LABEL_BLUE,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::P),
        Trigger::Press,
        cmd::LIBRARY_FLAG_PICK,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::X),
        Trigger::Press,
        cmd::LIBRARY_FLAG_REJECT,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::U),
        Trigger::Press,
        cmd::LIBRARY_FLAG_NONE,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        Chord::plain(EdKey::E),
        Trigger::PressNoRepeat,
        cmd::LIBRARY_OPEN_EDITOR,
        true,
        COND_LIB_OPEN,
    ),
    lib_tile(
        Chord::plain(EdKey::Enter),
        Trigger::PressNoRepeat,
        cmd::LIBRARY_OPEN_EDITOR,
        true,
        COND_LIB_OPEN,
    ),
    lib(
        Chord::ctrl_shift(EdKey::I),
        Trigger::PressNoRepeat,
        cmd::IMPORT_ADD_FOLDER,
        false,
        COND_IMPORT_FOLDER,
    ),
    lib(
        Chord::ctrl_shift(EdKey::K),
        Trigger::PressNoRepeat,
        cmd::IMPORT_CARD,
        false,
        COND_IMPORT_CARD,
    ),
    lib(
        Chord::plain(EdKey::F5),
        Trigger::PressNoRepeat,
        cmd::LIBRARY_RESCAN,
        false,
        COND_LIB_RESCAN,
    ),
    lib(
        Chord::plain(EdKey::Escape),
        Trigger::Press,
        cmd::ESCAPE,
        false,
        COND_LIB_ESC,
    ),
    lib(
        Chord::ctrl(EdKey::A),
        Trigger::Press,
        cmd::LIBRARY_SELECT_ALL,
        false,
        COND_LIB_SELECT_ALL,
    ),
];

fn trigger_matches(t: Trigger, e: &KeyEvent) -> bool {
    match t {
        Trigger::Press => e.pressed,
        Trigger::PressNoRepeat => e.pressed && !e.repeat,
        Trigger::Release => !e.pressed,
    }
}

fn gate_open(g: Gate, c: &KeyContext) -> bool {
    let need = match g.need {
        Need::Always => true,
        Need::Editable => c.editable,
        Need::HasImage => c.has_image,
        Need::ViewportAndImage => c.viewport_focused && c.has_image,
        Need::TileFocused => c.tile_focused,
    };
    let single_ok = !g.single_key
        || if c.view == Scope::Library {
            // Bibliothek: Port von `isShortcutBlocked` (Regler sperren nicht).
            !is_shortcut_blocked(c)
        } else {
            // Sperrregel 4: Einzeltasten abschaltbar und nie auf Slidern (:77-82).
            c.single_keys_enabled && !c.slider_focused
        };
    need && single_ok
}

/// Befehls-ID einer Wirkung von `library_key_action` (N6: Lupe = Editor,
/// Ruling 12; Vergleich und Zoom gehoeren N7).
fn library_command(a: LibraryKeyAction) -> Option<&'static str> {
    match a {
        LibraryKeyAction::Meta(p) => {
            if let Some(r) = p.rating {
                cmd::LIBRARY_RATE.get(usize::from(r)).copied()
            } else if let Some(Some(l)) = p.color_label {
                match l {
                    ColorLabel::Red => Some(cmd::LIBRARY_LABEL_RED),
                    ColorLabel::Yellow => Some(cmd::LIBRARY_LABEL_YELLOW),
                    ColorLabel::Green => Some(cmd::LIBRARY_LABEL_GREEN),
                    ColorLabel::Blue => Some(cmd::LIBRARY_LABEL_BLUE),
                    ColorLabel::Purple => None,
                }
            } else {
                match p.flag {
                    Some(ImageFlag::Pick) => Some(cmd::LIBRARY_FLAG_PICK),
                    Some(ImageFlag::Reject) => Some(cmd::LIBRARY_FLAG_REJECT),
                    Some(ImageFlag::None) => Some(cmd::LIBRARY_FLAG_NONE),
                    None => None,
                }
            }
        }
        LibraryKeyAction::Loupe | LibraryKeyAction::Editor => Some(cmd::LIBRARY_OPEN_EDITOR),
        LibraryKeyAction::Help => Some(cmd::HELP_SHORTCUTS),
        LibraryKeyAction::Compare | LibraryKeyAction::Zoom => None,
    }
}

/// Passt das Ereignis auf die Bindung? Bibliotheks-Einzeltasten fragen die
/// vektorgepruefte Zuordnung (Umschalt egal wie im Web), alle anderen den
/// Akkord.
fn binding_matches(b: &Binding, e: &KeyEvent) -> bool {
    if b.scope == Scope::Library && b.gate.single_key {
        b.chord.key == e.key
            && !e.mods.ctrl
            && !e.mods.alt
            && e.key
                .dom_key(e.mods.shift)
                .and_then(|key| {
                    library_key_action(&KeyInput {
                        key,
                        alt: false,
                        ctrl: false,
                        meta: false,
                    })
                })
                .and_then(library_command)
                == Some(b.command)
    } else {
        b.chord.matches(e.key, e.mods)
    }
}

/// Befehl fuer ein Tastenereignis oder `None` (Taste geht an egui weiter).
/// Eine Bindung zaehlt nur bei `Scope::Global` oder `scope == c.view`.
pub fn key_action(e: &KeyEvent, c: &KeyContext) -> Option<&'static str> {
    // `\` loslassen bleibt ungegated, sonst haengt der Bypass (:135-140).
    if !e.pressed {
        return BINDINGS
            .iter()
            .find(|b| b.trigger == Trigger::Release && b.chord.matches(e.key, e.mods))
            .map(|b| b.command);
    }
    // Sperrregel 1: Texteingabe (:74).
    if c.text_input {
        return None;
    }
    // Sperrregeln 2 und 3: Dialog (:75) bzw. Menue/Popup offen, nur Esc.
    if (c.modal_open || c.popup_open) && e.key != EdKey::Escape {
        return None;
    }
    // Sperrregel 5 (Teil): fokussierte Slider-Widgets verbrauchen alle Pfeile
    // (Regler :80-118 in Slider.tsx, Kurvenpunkt, Split-Balken).
    if c.slider_focused && e.key.is_arrow() {
        return None;
    }
    BINDINGS
        .iter()
        .find(|b| {
            b.trigger != Trigger::Release
                && (b.scope == Scope::Global || b.scope == c.view)
                && trigger_matches(b.trigger, e)
                && binding_matches(b, e)
                && gate_open(b.gate, c)
        })
        .map(|b| b.command)
}

/// Wirkung eines Esc-Drucks (aeusseres gewinnt, eine Wirkung je Druck).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EscStep {
    ClosePopup,
    CloseModal,
    EndPicker,
    /// Stufe 4 (N4): Crop-Modus verlassen.
    LeaveCrop,
    Nothing,
}

/// Esc-Reihenfolge der Spec: Popup, Dialog, WB-Pipette, Crop-Modus; der
/// Vergleich bleibt (Web: Esc beendet ihn nicht), sonst nichts.
pub fn escape_step(
    popup_open: bool,
    modal_open: bool,
    picker_active: bool,
    crop_mode: bool,
) -> EscStep {
    if popup_open {
        EscStep::ClosePopup
    } else if modal_open {
        EscStep::CloseModal
    } else if picker_active {
        EscStep::EndPicker
    } else if crop_mode {
        EscStep::LeaveCrop
    } else {
        EscStep::Nothing
    }
}

/// Eine Zeile des Hilfe-Dialogs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ShortcutRow {
    /// Beschriftungen aller Akkorde des Befehls, mit „ oder “ verbunden.
    pub keys: String,
    pub command: &'static str,
    pub condition: &'static str,
}

/// Befehlsfamilien, die die Hilfe wie das Web in eine Zeile faltet
/// („0 – 5“, „6 / 7 / 8 / 9“, `ShortcutCheatsheet.tsx:32-33`).
const HELP_FAMILIES: [&[&str]; 2] = [&cmd::LIBRARY_RATE, &cmd::LIBRARY_LABEL];

/// Familie eines Befehls fuer die Hilfe; die gefaltete Zeile traegt als
/// `command` das erste Mitglied (die App zeigt dafuer den Familientitel).
pub fn help_family(command: &str) -> Option<&'static [&'static str]> {
    HELP_FAMILIES.into_iter().find(|f| f.contains(&command))
}

/// Hilfe-Tabelle der Ansicht `view` aus `BINDINGS` (Bindungen mit
/// `Scope::Global` oder `view`): eine Zeile je Befehl (Reihenfolge des ersten
/// Auftretens), Loslassen-Zeilen in ihre Druck-Zeile gefaltet, Familien zu
/// „erste–letzte Taste“.
pub fn shortcut_table(view: Scope) -> Vec<ShortcutRow> {
    let mut rows: Vec<ShortcutRow> = Vec::new();
    let mut family_last: Vec<(&'static str, String)> = Vec::new();
    for b in BINDINGS
        .iter()
        .filter(|b| b.trigger != Trigger::Release && (b.scope == Scope::Global || b.scope == view))
    {
        let label = b.chord.label_de();
        let family = help_family(b.command);
        let command = family.map_or(b.command, |f| f[0]);
        match rows.iter_mut().find(|r| r.command == command) {
            Some(r) => {
                if family.is_some() {
                    if let Some((_, last)) = family_last.iter_mut().find(|(c, _)| *c == command) {
                        *last = label;
                    }
                } else if !r.keys.split(" oder ").any(|k| k == label) {
                    r.keys.push_str(" oder ");
                    r.keys.push_str(&label);
                }
            }
            None => {
                if family.is_some() {
                    family_last.push((command, label.clone()));
                }
                rows.push(ShortcutRow {
                    keys: label,
                    command,
                    condition: b.condition_de,
                });
            }
        }
    }
    for (command, last) in family_last {
        if let Some(r) = rows.iter_mut().find(|r| r.command == command) {
            r.keys = format!("{}\u{2013}{last}", r.keys);
        }
    }
    rows
}
