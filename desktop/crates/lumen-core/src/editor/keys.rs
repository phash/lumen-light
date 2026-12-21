//! Tastenbelegung von Editor und Bibliothek als reine Logik: Taste + Kontext
//! -> Befehls-ID.
//!
//! Port der Sperrlogik aus `frontend/src/editor/useKeyboardShortcuts.ts:21-140`
//! (Spec N3 „Tastenbelegung“). `BINDINGS` ist die einzige Liste der Tasten
//! (Builder-Ruling 15): `key_action`, die Keymap der App und der
//! Hilfe-Dialog (`shortcut_table`) werden daraus abgeleitet.
//!
//! N6 (Spec N6 „Tastenbelegung“, A39): jede Bindung gilt in einer Menge
//! von Flaechen (N7 Ruling 3: `ScopeSet` statt eines `Scope`).
//! Bibliotheks-Einzeltasten sperrt `library::shortcut_gate::is_shortcut_blocked`
//! (Port von `isShortcutBlocked`).
//!
//! N7 (Spec N7 „lumen-core im Detail“, „Tastenbelegung (neu in N7)“): die
//! Flaeche ist `KeyContext::surface` — Lupe bzw. Vergleich (`overlay`) vor
//! der Ansicht. In Lupe und Vergleich gelten nur Bindungen mit `LOUPE` bzw.
//! `COMPARE` (Global- und Bibliotheks-Bindungen ruhen). Buchstaben der
//! Bibliothek und der Lupe ignorieren Umschalt und Feststelltaste
//! (`Binding::shift_any`, Web `key.toLowerCase()`), Ziffern gelten nur ohne
//! Umschalt. `library::keys::library_key_action` (vektorgeprueft) ist das
//! Orakel im Test `keys_library.rs`.
//!
//! Reihenfolge der Pruefung in `key_action`:
//! 1. `\` losgelassen: nie gesperrt (`onKeyUp`, :135-140).
//! 2. Sperrregel 1, Texteingabe fokussiert: alles gesperrt (`isTextInput`, :21-30, :74).
//! 3. Sperrregeln 2 und 3, Dialog oder Menue/Popup offen: nur Esc (`isModalOpen`, :32-38, :75);
//!    N7: `Overlay::Dialog` ebenso.
//! 4. Sperrregel 5 (Teil): ein fokussierter Regler, Kurvenpunkt oder
//!    Split-Balken verbraucht alle Pfeiltasten selbst.
//! 5. Erste Bindung der Flaeche, deren Taste, Ausloeser und Tor passen; das
//!    Tor enthaelt Sperrregel 4 fuer Einzeltasten (`isSingleKeyShortcut`/
//!    `isSliderFocused`, :46-64, :77-82), in Bibliothek, Lupe und Vergleich
//!    stattdessen `is_shortcut_blocked`.

use crate::library::meta::GridKey;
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
    /// N10: Einfuehrung (Onboarding) erneut zeigen.
    pub const HELP_ONBOARDING: &str = "builtin.help.onboarding";
    /// N10: „Hilfe → Nach Updates suchen …“ (sofort, auch ohne Opt-in).
    pub const HELP_CHECK_UPDATE: &str = "builtin.help.check_update";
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
    // N9: Hauptbereich Marketplace (ohne Taste).
    pub const VIEW_MARKETPLACE: &str = "builtin.view.marketplace";
    // N9 Task 13: Konto im Marketplace (Knoepfe der Konto-Leiste, ohne Taste).
    pub const ACCOUNT_LOGIN: &str = "builtin.account.login";
    pub const ACCOUNT_LOGOUT: &str = "builtin.account.logout";
    // N8 (Spec N8 „Einstieg“).
    pub const FILE_EXPORT: &str = "builtin.file.export";
    // N11: „Datei → Lumen-Ordner verschieben …“ (ohne Taste).
    pub const FILE_MOVE_LUMEN_FOLDER: &str = "builtin.file.move_lumen_folder";
    // N7 Task 4: Lupe (Tasten dazu bringt Task 8).
    pub const LIBRARY_LOUPE_OPEN: &str = "builtin.library.loupe_open";
    pub const LIBRARY_AUTO_ADVANCE: &str = "builtin.library.auto_advance";
    // N11 Task 10: „Bibliothek → Schärfe prüfen“ (ohne Taste).
    pub const LIBRARY_SHARPNESS_CHECK: &str = "builtin.library.sharpness_check";
    pub const LOUPE_PREV: &str = "builtin.loupe.prev";
    pub const LOUPE_NEXT: &str = "builtin.loupe.next";
    pub const LOUPE_CLOSE: &str = "builtin.loupe.close";
    // N7 Task 6: 1:1-Zoom der Lupe (Taste `Z` bringt Task 8).
    pub const LOUPE_ZOOM_TOGGLE: &str = "builtin.loupe.zoom_toggle";
    // N7 Task 15 (Manuel O4 = a): aus dem Editor gezoomt in die Lupe,
    // Menue „Ansicht“ und Knopf `editor-loupe-1to1` (keine Taste).
    pub const VIEW_LOUPE_1TO1: &str = "builtin.view.loupe_1to1";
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
    // N7 Task 12: Preset-Dialog im Editor (Taste `P`, Knopf `editor-presets`,
    // Menue „Presets → Presets verwalten …“); erneut ausgeloest schliesst er.
    pub const PRESETS_OPEN: &str = "builtin.presets.open";
    // N7 Task 13: YAML-Profile (nur Menue „Presets“): Import auch in der
    // Bibliothek, Export fuer das geladene Preset der Editor-Sitzung.
    pub const PRESETS_IMPORT_YAML: &str = "builtin.presets.import_yaml";
    pub const PRESETS_EXPORT_YAML: &str = "builtin.presets.export_yaml";
    // N7 Task 14: Batch-Apply (Knopf `batch-apply-open`, Menue „Bibliothek →
    // Preset auf Auswahl anwenden …“) und Rueckgaengig der letzten
    // Anwendung (Menue „Bearbeiten“, Toast `batch-toast-undo`); keine Taste.
    pub const PRESETS_BATCH_APPLY: &str = "builtin.presets.batch_apply";
    pub const PRESETS_BATCH_UNDO: &str = "builtin.presets.batch_undo";
}

/// Oberste Flaeche ueber der Hauptansicht (N7): Lupe, Vergleich oder ein
/// anderer Dialog. In der Lupe gelten nur Bindungen mit `ScopeSet::LOUPE`,
/// im Vergleich nur `ScopeSet::COMPARE`, in einem Dialog nur Esc
/// (Sperrregeln 4 und 5); im Esc-Stapel schliesst Esc die Ebene
/// (`EscStep::CloseOverlay`), im Zoom erst den Zoom (`EscStep::LeaveZoom`).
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

/// Eine Flaeche, in der Tasten gelten (A39: eine Tabelle fuer alle). Die
/// Ansicht (`KeyContext::view`) ist `Editor` oder `Library`; `Loupe` und
/// `Compare` (N7) ergeben sich aus `KeyContext::overlay`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Scope {
    /// In Editor und Bibliothek (nicht in Lupe und Vergleich).
    Global,
    #[default]
    Editor,
    Library,
    /// Lupe der Bibliothek (N7).
    Loupe,
    /// Vergleich zweier Bilder (N7).
    Compare,
}

/// Menge von Flaechen einer Bindung (N7 Ruling 3, Bitmaske), damit eine
/// Taste wie `0` oder `P` nicht je Flaeche doppelt in `BINDINGS` steht.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ScopeSet(u8);

impl ScopeSet {
    pub const GLOBAL: ScopeSet = ScopeSet(1);
    pub const EDITOR: ScopeSet = ScopeSet(1 << 1);
    pub const LIBRARY: ScopeSet = ScopeSet(1 << 2);
    pub const LOUPE: ScopeSet = ScopeSet(1 << 3);
    pub const COMPARE: ScopeSet = ScopeSet(1 << 4);

    /// Vereinigung zweier Mengen.
    pub const fn union(self, other: ScopeSet) -> ScopeSet {
        ScopeSet(self.0 | other.0)
    }

    /// Enthaelt diese Menge alle Flaechen von `other`?
    pub const fn contains(self, other: ScopeSet) -> bool {
        self.0 & other.0 == other.0
    }

    /// Haben beide Mengen eine Flaeche gemeinsam?
    pub const fn intersects(self, other: ScopeSet) -> bool {
        self.0 & other.0 != 0
    }

    /// Die Menge aus genau dieser Flaeche.
    pub const fn of(s: Scope) -> ScopeSet {
        match s {
            Scope::Global => ScopeSet::GLOBAL,
            Scope::Editor => ScopeSet::EDITOR,
            Scope::Library => ScopeSet::LIBRARY,
            Scope::Loupe => ScopeSet::LOUPE,
            Scope::Compare => ScopeSet::COMPARE,
        }
    }

    /// Bindungsmengen, die in der Flaeche `s` gelten: Editor und Bibliothek
    /// zusaetzlich `GLOBAL`, Lupe und Vergleich nur sich selbst
    /// (Sperrregeln 4 und 5: dort ruhen Global- und Bibliotheks-Bindungen).
    pub const fn active_in(s: Scope) -> ScopeSet {
        match s {
            Scope::Editor | Scope::Library => ScopeSet::GLOBAL.union(ScopeSet::of(s)),
            Scope::Global | Scope::Loupe | Scope::Compare => ScopeSet::of(s),
        }
    }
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
    // N7
    C,
    S,
    Home,
    End,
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
        EdKey::C,
        EdKey::S,
        EdKey::Home,
        EdKey::End,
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
            EdKey::C => "C",
            EdKey::S => "S",
            EdKey::Home => "Pos1",
            EdKey::End => "Ende",
            EdKey::Other => "andere Taste",
        }
    }

    /// Rastertaste der N6-Fokusnavigation (Pfeile, Pos1, Ende). Der
    /// Ziffernblock ohne NumLock liefert in egui genau diese Tasten und
    /// wirkt darum wie sie.
    pub fn grid_key(self) -> Option<GridKey> {
        match self {
            EdKey::ArrowLeft => Some(GridKey::ArrowLeft),
            EdKey::ArrowRight => Some(GridKey::ArrowRight),
            EdKey::ArrowUp => Some(GridKey::ArrowUp),
            EdKey::ArrowDown => Some(GridKey::ArrowDown),
            EdKey::Home => Some(GridKey::Home),
            EdKey::End => Some(GridKey::End),
            _ => None,
        }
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
/// (`cmd::FILE_EXPORT`), `P` im Editor seit N7 (`cmd::PRESETS_OPEN`; in der
/// Bibliothek „Ausgewählt“). Derzeit ist nichts reserviert.
pub const RESERVED: &[(Scope, Chord, &str)] = &[];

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
    /// Modaler Dialog offen (Sperrregel 2). N7: Lupe und Vergleich zaehlen
    /// nicht dazu, sie stehen in `overlay`.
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
    /// Ebene ueber der Ansicht (N7): Lupe, Vergleich, anderer Dialog.
    pub overlay: Overlay,
}

impl KeyContext {
    /// Flaeche, deren Bindungen gelten: Lupe bzw. Vergleich vor der Ansicht.
    pub fn surface(&self) -> Scope {
        match self.overlay {
            Overlay::Loupe { .. } => Scope::Loupe,
            Overlay::Compare => Scope::Compare,
            Overlay::None | Overlay::Dialog => self.view,
        }
    }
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
    /// Bibliothek: Kachel oder Zeile fokussiert (`KeyContext::tile_focused`);
    /// in Lupe und Vergleich ist das Ziel das gezeigte Bild (immer erfuellt).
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
    /// Flaechen, in denen die Bindung gilt (Ruling 3).
    pub scopes: ScopeSet,
    pub chord: Chord,
    pub trigger: Trigger,
    pub command: &'static str,
    pub gate: Gate,
    /// Bedingung fuer den Hilfe-Dialog (UI-Text).
    pub condition_de: &'static str,
    /// Buchstabe der Bibliothek bzw. Lupe und `P` im Editor: Umschalt und
    /// Feststelltaste egal (Sperrregel 2, Web `key.toLowerCase()`), ebenso die
    /// Pfeile der Lupe (`Loupe.tsx:156-163`); Strg und Alt muessen passen.
    pub shift_any: bool,
}

impl Binding {
    /// Gilt die Bindung in der Flaeche `s`?
    pub fn applies_in(&self, s: Scope) -> bool {
        self.scopes.intersects(ScopeSet::active_in(s))
    }

    /// Passt eine gedrueckte Taste mit `mods`? Wie `Chord::matches`, bei
    /// `shift_any` ohne Umschalt-Vergleich.
    pub fn matches(&self, key: EdKey, mods: Mods) -> bool {
        if self.shift_any {
            self.chord.key == key
                && self.chord.mods.ctrl == mods.ctrl
                && self.chord.mods.alt == mods.alt
        } else {
            self.chord.matches(key, mods)
        }
    }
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
        ScopeSet::EDITOR,
        chord,
        trigger,
        command,
        need,
        single_key,
        false,
        condition_de,
    )
}

#[allow(clippy::too_many_arguments)]
const fn scoped(
    scopes: ScopeSet,
    chord: Chord,
    trigger: Trigger,
    command: &'static str,
    need: Need,
    single_key: bool,
    shift_any: bool,
    condition_de: &'static str,
) -> Binding {
    Binding {
        scopes,
        chord,
        trigger,
        command,
        gate: Gate { need, single_key },
        condition_de,
        shift_any,
    }
}

const COND_ESC: &str = "Menü, Dialog oder Pipette schließen";
const COND_GLOBAL_ESC: &str = "Dialog oder Seitenfenster schließen";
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
// N7 Task 12: Web-Text der Hilfe (`ShortcutCheatsheet.tsx:65`).
const COND_PRESETS: &str = "Preset-Dialog ein/aus";
// N6 Bibliothek (Spec N6 „Tastenbelegung“).
const COND_LIB_ESC: &str = "Popup, Zoom, Lupe oder Vergleich schließen, sonst Auswahl aufheben";
const COND_LIB_SPACE: &str = "Kachel oder Zeile fokussiert";
const COND_LIB_META: &str = "Einzeltaste, fokussiertes Bild bzw. Bild der Lupe";
// N7 (Spec „Tastenbelegung (neu in N7)“, Builder-Ruling 1).
const COND_LIB_ENTER: &str = "fokussiertes Bild, auch ohne Einzeltasten";
const COND_LIB_COMPARE: &str =
    "Einzeltaste, fokussiertes Bild; ohne genau zwei ausgewählte Bilder nur eine Ansage";
const COND_LOUPE_NAV: &str = "in der Lupe, auch ohne Einzeltasten";
const COND_LOUPE_ZOOM: &str = "Einzeltaste, in der Lupe";
const COND_SHARPNESS: &str = "Einzeltaste, in Lupe und Vergleich";
const COND_LIB_SELECT_ALL: &str = "Bibliothek, außer Texteingabe";
const COND_LIB_RESCAN: &str = "Bibliothek";
const COND_IMPORT_FOLDER: &str = "außer Texteingabe und Dialog";
const COND_IMPORT_CARD: &str = "Karte erkannt";
const COND_VIEW_LIBRARY: &str = "Einzeltaste";
// N8 Export (Spec N8 „Einstieg“).
const COND_EXPORT: &str = "Editor: bearbeitbares Bild; Bibliothek: Auswahl oder aktives Bild";

/// Bibliothek und Lupe (N7: dieselben Befehle, Ziel ist das gezeigte Bild).
const LIB_LOUPE: ScopeSet = ScopeSet::LIBRARY.union(ScopeSet::LOUPE);

/// Bindung auf der fokussierten Kachel/Zeile bzw. dem Bild der Lupe
/// (Leertaste, Meta-Tasten, E, Enter, C; Spec N6/N7 „Tastenbelegung“).
const fn lib_tile(
    scopes: ScopeSet,
    chord: Chord,
    trigger: Trigger,
    command: &'static str,
    single_key: bool,
    shift_any: bool,
    condition_de: &'static str,
) -> Binding {
    scoped(
        scopes,
        chord,
        trigger,
        command,
        Need::TileFocused,
        single_key,
        shift_any,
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
        ScopeSet::LIBRARY,
        chord,
        trigger,
        command,
        Need::Always,
        single_key,
        false,
        condition_de,
    )
}

/// Bindung der Lupe bzw. des Vergleichs ohne Fokusbedingung (N7).
const fn loupe(
    scopes: ScopeSet,
    chord: Chord,
    trigger: Trigger,
    command: &'static str,
    single_key: bool,
    shift_any: bool,
    condition_de: &'static str,
) -> Binding {
    scoped(
        scopes,
        chord,
        trigger,
        command,
        Need::Always,
        single_key,
        shift_any,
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
        ScopeSet::GLOBAL,
        chord,
        trigger,
        command,
        need,
        single_key,
        false,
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
    // N7 Task 12: P im Editor oeffnet bzw. schliesst den Preset-Dialog
    // (Web `togglePresetDialog`); ohne Wiederholung wie R. Umschalt egal wie
    // Web `e.key.toLowerCase() === "p" && plain` (`useKeyboardShortcuts.ts:108`,
    // Review R1); R bleibt laut N4-Spec ohne Modifikator.
    scoped(
        ScopeSet::EDITOR,
        Chord::plain(EdKey::P),
        Trigger::PressNoRepeat,
        cmd::PRESETS_OPEN,
        Need::HasImage,
        true,
        true,
        COND_PRESETS,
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
    // N6 Bibliothek in der Reihenfolge der Spec-Tabelle; N7: Meta-Tasten
    // und E auch in der Lupe, Buchstaben ignorieren Umschalt.
    lib_tile(
        ScopeSet::LIBRARY,
        Chord::plain(EdKey::Space),
        Trigger::Press,
        cmd::LIBRARY_TOGGLE_SELECT,
        false,
        false,
        COND_LIB_SPACE,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num0),
        Trigger::Press,
        cmd::LIBRARY_RATE_0,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num1),
        Trigger::Press,
        cmd::LIBRARY_RATE_1,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num2),
        Trigger::Press,
        cmd::LIBRARY_RATE_2,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num3),
        Trigger::Press,
        cmd::LIBRARY_RATE_3,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num4),
        Trigger::Press,
        cmd::LIBRARY_RATE_4,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num5),
        Trigger::Press,
        cmd::LIBRARY_RATE_5,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num6),
        Trigger::Press,
        cmd::LIBRARY_LABEL_RED,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num7),
        Trigger::Press,
        cmd::LIBRARY_LABEL_YELLOW,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num8),
        Trigger::Press,
        cmd::LIBRARY_LABEL_GREEN,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::Num9),
        Trigger::Press,
        cmd::LIBRARY_LABEL_BLUE,
        true,
        false,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::P),
        Trigger::Press,
        cmd::LIBRARY_FLAG_PICK,
        true,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::X),
        Trigger::Press,
        cmd::LIBRARY_FLAG_REJECT,
        true,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::U),
        Trigger::Press,
        cmd::LIBRARY_FLAG_NONE,
        true,
        true,
        COND_LIB_META,
    ),
    lib_tile(
        LIB_LOUPE,
        Chord::plain(EdKey::E),
        Trigger::PressNoRepeat,
        cmd::LIBRARY_OPEN_EDITOR,
        true,
        true,
        COND_LIB_META,
    ),
    // N7: Enter oeffnet die Lupe (statt des Editors) und ist keine
    // Einzeltaste (Builder-Ruling 1).
    lib_tile(
        ScopeSet::LIBRARY,
        Chord::plain(EdKey::Enter),
        Trigger::PressNoRepeat,
        cmd::LIBRARY_LOUPE_OPEN,
        false,
        true,
        COND_LIB_ENTER,
    ),
    lib_tile(
        ScopeSet::LIBRARY,
        Chord::plain(EdKey::C),
        Trigger::PressNoRepeat,
        cmd::LIBRARY_COMPARE_OPEN,
        true,
        true,
        COND_LIB_COMPARE,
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
    // Esc in Bibliothek, Lupe und Vergleich: der Esc-Stapel entscheidet.
    loupe(
        ScopeSet::LIBRARY
            .union(ScopeSet::LOUPE)
            .union(ScopeSet::COMPARE),
        Chord::plain(EdKey::Escape),
        Trigger::Press,
        cmd::ESCAPE,
        false,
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
    // N7 Lupe (Spec „Tastenbelegung (neu in N7)“): Pfeile immer, Umschalt
    // egal (Web `Loupe.tsx:156-163` bricht nur bei Alt/Strg/Meta ab).
    loupe(
        ScopeSet::LOUPE,
        Chord::plain(EdKey::ArrowLeft),
        Trigger::Press,
        cmd::LOUPE_PREV,
        false,
        true,
        COND_LOUPE_NAV,
    ),
    loupe(
        ScopeSet::LOUPE,
        Chord::plain(EdKey::ArrowRight),
        Trigger::Press,
        cmd::LOUPE_NEXT,
        false,
        true,
        COND_LOUPE_NAV,
    ),
    loupe(
        ScopeSet::LOUPE,
        Chord::plain(EdKey::Z),
        Trigger::PressNoRepeat,
        cmd::LOUPE_ZOOM_TOGGLE,
        true,
        true,
        COND_LOUPE_ZOOM,
    ),
    // Spec-Nachtrag 2026-12-14: S in Lupe und Vergleich (die einzige
    // Bindung mit `COMPARE` ausser Esc).
    loupe(
        ScopeSet::LOUPE.union(ScopeSet::COMPARE),
        Chord::plain(EdKey::S),
        Trigger::PressNoRepeat,
        cmd::LOUPE_SHARPNESS_CYCLE,
        true,
        true,
        COND_SHARPNESS,
    ),
    // N9: Esc in Ansichten nur mit globalen Tasten (Marketplace: Detail
    // schliessen ueber den Esc-Stapel). In Editor und Bibliothek greifen
    // vorher deren eigene Esc-Zeilen mit demselben Befehl.
    scoped(
        ScopeSet::GLOBAL,
        Chord::plain(EdKey::Escape),
        Trigger::Press,
        cmd::ESCAPE,
        Need::Always,
        false,
        false,
        COND_GLOBAL_ESC,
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
    let surface = c.surface();
    let need = match g.need {
        Need::Always => true,
        Need::Editable => c.editable,
        Need::HasImage => c.has_image,
        Need::ViewportAndImage => c.viewport_focused && c.has_image,
        // In Lupe und Vergleich ist das Ziel das gezeigte Bild.
        Need::TileFocused => c.tile_focused || matches!(surface, Scope::Loupe | Scope::Compare),
    };
    let single_ok = !g.single_key
        || if matches!(surface, Scope::Library | Scope::Loupe | Scope::Compare) {
            // Bibliothek, Lupe, Vergleich: Port von `isShortcutBlocked`
            // (Regler sperren nicht).
            !is_shortcut_blocked(c)
        } else {
            // Sperrregel 4: Einzeltasten abschaltbar und nie auf Slidern (:77-82).
            c.single_keys_enabled && !c.slider_focused
        };
    need && single_ok
}

/// Befehl fuer ein Tastenereignis oder `None` (Taste geht an egui weiter).
/// Eine Bindung zaehlt nur, wenn sie in `c.surface()` gilt
/// (`Binding::applies_in`).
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
    // Sperrregeln 2 und 3: Dialog (:75) bzw. Menue/Popup offen, nur Esc;
    // N7 Sperrregel 4: ein anderer Dialog ueber der Bibliothek ebenso.
    if (c.modal_open || c.popup_open || c.overlay == Overlay::Dialog) && e.key != EdKey::Escape {
        return None;
    }
    // Sperrregel 5 (Teil): fokussierte Slider-Widgets verbrauchen alle Pfeile
    // (Regler :80-118 in Slider.tsx, Kurvenpunkt, Split-Balken).
    if c.slider_focused && e.key.is_arrow() {
        return None;
    }
    let surface = c.surface();
    BINDINGS
        .iter()
        .find(|b| {
            b.trigger != Trigger::Release
                && b.applies_in(surface)
                && trigger_matches(b.trigger, e)
                && b.matches(e.key, e.mods)
                && gate_open(b.gate, c)
        })
        .map(|b| b.command)
}

/// Eingang des Esc-Stapels (Builder-Ruling 17).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct EscInput {
    /// Menue/Popup offen (egui schliesst es selbst).
    pub popup_open: bool,
    /// Feld oder Leiste in der Ansicht offen (Bibliothek: Entfernen-Rueckfrage).
    pub panel_open: bool,
    /// Ebene ueber der Ansicht: Lupe (mit Zoom), Vergleich, anderer Dialog.
    pub overlay: Overlay,
    /// Modaler Dialog ohne eigene Ebene (Editor: Hilfe, Info, Rueckfragen).
    pub modal_open: bool,
    pub picker_active: bool,
    pub crop_mode: bool,
    /// Bibliothek: Auswahl nicht leer.
    pub selection_nonempty: bool,
}

/// Wirkung eines Esc-Drucks (aeusseres gewinnt, eine Wirkung je Druck);
/// jede Stufe ausser `Nothing` verbraucht die Taste.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EscStep {
    ClosePopup,
    /// Feld/Leiste schliessen (Entfernen-Rueckfrage).
    ClosePanel,
    /// Lupe: Zoom 1:1 verlassen, die Lupe bleibt offen.
    LeaveZoom,
    /// Lupe, Vergleich bzw. Dialog ueber der Bibliothek schliessen.
    CloseOverlay,
    CloseModal,
    EndPicker,
    /// Stufe 4 (N4): Crop-Modus verlassen.
    LeaveCrop,
    /// Bibliothek: Auswahl aufheben.
    ClearSelection,
    Nothing,
}

/// Esc-Reihenfolge (Builder-Ruling 17): Popup, Feld, Zoom, Ebene (Lupe,
/// Vergleich, Dialog), Dialog, WB-Pipette, Crop-Modus, Auswahl, sonst nichts.
pub fn escape_step(e: &EscInput) -> EscStep {
    if e.popup_open {
        return EscStep::ClosePopup;
    }
    if e.panel_open {
        return EscStep::ClosePanel;
    }
    match e.overlay {
        Overlay::Loupe { zoomed: true } => return EscStep::LeaveZoom,
        Overlay::Loupe { zoomed: false } | Overlay::Compare | Overlay::Dialog => {
            return EscStep::CloseOverlay;
        }
        Overlay::None => {}
    }
    if e.modal_open {
        EscStep::CloseModal
    } else if e.picker_active {
        EscStep::EndPicker
    } else if e.crop_mode {
        EscStep::LeaveCrop
    } else if e.selection_nonempty {
        EscStep::ClearSelection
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
    /// Bedingung (Editor) bzw. Beschreibung (Bibliothek, Vergleich).
    pub condition: &'static str,
    /// Alle Befehle der Zeile (Familie bzw. „← / →“); leer bei Zeilen ohne
    /// Befehl (N6-Rasternavigation, Doppelklick).
    pub commands: Vec<&'static str>,
}

/// Befehlsfamilien, die die Hilfe wie das Web in eine Zeile faltet
/// („0 – 5“, „6 / 7 / 8 / 9“, `ShortcutCheatsheet.tsx:32-33`).
const HELP_FAMILIES: [&[&str]; 2] = [&cmd::LIBRARY_RATE, &cmd::LIBRARY_LABEL];

/// Familie eines Befehls fuer die Hilfe; die gefaltete Zeile traegt als
/// `command` das erste Mitglied (die App zeigt dafuer den Familientitel).
pub fn help_family(command: &str) -> Option<&'static [&'static str]> {
    HELP_FAMILIES.into_iter().find(|f| f.contains(&command))
}

/// Hilfe-Tabelle der Flaeche `view` aus `BINDINGS` (Bindungen, die dort
/// gelten, `Binding::applies_in`): eine Zeile je Befehl (Reihenfolge des ersten
/// Auftretens), Loslassen-Zeilen in ihre Druck-Zeile gefaltet, Familien zu
/// „erste–letzte Taste“.
pub fn shortcut_table(view: Scope) -> Vec<ShortcutRow> {
    let mut rows: Vec<ShortcutRow> = Vec::new();
    let mut family_last: Vec<(&'static str, String)> = Vec::new();
    for b in BINDINGS
        .iter()
        .filter(|b| b.trigger != Trigger::Release && b.applies_in(view))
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
                    commands: family.map_or_else(|| vec![command], <[_]>::to_vec),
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

/// Web-Zeilen der Bibliotheks-Hilfe, wortgleich mit
/// `frontend/src/library/ShortcutCheatsheet.tsx:24-40` (Spec N7
/// „Hilfe-Dialog“): (Tasten, Beschreibung).
pub const LIBRARY_HELP_WEB: [(&str, &str); 13] = [
    ("← → ↑ ↓", "Im Raster bewegen (Liste: ↑ ↓)"),
    ("Leertaste", "Bild auswählen (Raster/Liste)"),
    ("Enter", "Lupe öffnen"),
    ("← / →", "In der Lupe blättern"),
    ("Z", "Lupe: Zoom 1:1 ein/aus"),
    ("0 – 5", "Sterne setzen (0 = keine)"),
    ("6 / 7 / 8 / 9", "Label Rot / Gelb / Grün / Blau"),
    ("P", "Als ausgewählt markieren"),
    ("X", "Als abgelehnt markieren"),
    ("U", "Markierung entfernen"),
    ("E", "Im Editor öffnen"),
    ("C", "Zwei ausgewählte Bilder vergleichen"),
    ("Esc", "Zoom verlassen, sonst Lupe / Vergleich schließen"),
];

/// Befehle je Web-Zeile (gleiche Reihenfolge wie `LIBRARY_HELP_WEB`).
const LIBRARY_HELP_WEB_COMMANDS: [&[&str]; 13] = [
    &[],
    &[cmd::LIBRARY_TOGGLE_SELECT],
    &[cmd::LIBRARY_LOUPE_OPEN],
    &[cmd::LOUPE_PREV, cmd::LOUPE_NEXT],
    &[cmd::LOUPE_ZOOM_TOGGLE],
    &cmd::LIBRARY_RATE,
    &cmd::LIBRARY_LABEL,
    &[cmd::LIBRARY_FLAG_PICK],
    &[cmd::LIBRARY_FLAG_REJECT],
    &[cmd::LIBRARY_FLAG_NONE],
    &[cmd::LIBRARY_OPEN_EDITOR],
    &[cmd::LIBRARY_COMPARE_OPEN],
    &[cmd::ESCAPE],
];

/// Desktop-Zeilen der Bibliotheks-Hilfe nach den Web-Zeilen (Tasten aus
/// `BINDINGS`): (Befehl, Beschreibung).
const LIBRARY_HELP_DESKTOP: [(&str, &str); 5] = [
    (cmd::HELP_SHORTCUTS, "Tastenhilfe"),
    (cmd::IMPORT_ADD_FOLDER, "Ordner hinzufügen"),
    (cmd::IMPORT_CARD, "Von Karte importieren"),
    (cmd::LIBRARY_RESCAN, "Neu einlesen"),
    (cmd::LIBRARY_SELECT_ALL, "Alle auswählen"),
];

/// Tasten der Bibliotheks-Hilfe ohne Web-Gegenstueck (Desktop-Zeilen, in
/// dieser Reihenfolge nach den 13 Web-Zeilen).
pub const HELP_EXCEPTIONS: &[&str] = &[
    "? oder F1",
    "Strg+Umschalt+I",
    "Strg+Umschalt+K",
    "F5",
    "Strg+A",
    "Doppelklick",
];

/// Abschnitt „Bibliothek“ der Hilfe: die 13 Web-Zeilen, dann die
/// Desktop-Zeilen (`HELP_EXCEPTIONS`). `condition` ist die Beschreibung.
pub fn library_help_rows() -> Vec<ShortcutRow> {
    let mut rows: Vec<ShortcutRow> = LIBRARY_HELP_WEB
        .iter()
        .zip(LIBRARY_HELP_WEB_COMMANDS)
        .map(|(&(keys, description), commands)| ShortcutRow {
            keys: keys.to_owned(),
            command: commands.first().copied().unwrap_or(""),
            condition: description,
            commands: commands.to_vec(),
        })
        .collect();
    let table = shortcut_table(Scope::Library);
    for (command, description) in LIBRARY_HELP_DESKTOP {
        let keys = table
            .iter()
            .find(|r| r.command == command)
            .map_or_else(String::new, |r| r.keys.clone());
        rows.push(ShortcutRow {
            keys,
            command,
            condition: description,
            commands: vec![command],
        });
    }
    rows.push(ShortcutRow {
        keys: "Doppelklick".to_owned(),
        command: "",
        condition: "Lupe öffnen",
        commands: Vec::new(),
    });
    rows
}

/// Beschreibung der Zeile S im Abschnitt „Vergleich“.
const COMPARE_HELP_SHARPNESS: &str = "Schärfe-Anzeige umschalten (Aus, Kanten, Heatmap)";

/// Abschnitt „Vergleich“ der Hilfe (Spec-Nachtrag 2026-12-14): die
/// Bindungen mit `COMPARE` ausser Esc, heute nur S.
pub fn compare_help_rows() -> Vec<ShortcutRow> {
    BINDINGS
        .iter()
        .filter(|b| {
            b.trigger != Trigger::Release
                && b.scopes.contains(ScopeSet::COMPARE)
                && b.command != cmd::ESCAPE
        })
        .map(|b| ShortcutRow {
            keys: b.chord.label_de(),
            command: b.command,
            condition: COMPARE_HELP_SHARPNESS,
            commands: vec![b.command],
        })
        .collect()
}
