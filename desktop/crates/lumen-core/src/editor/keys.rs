//! Tastenbelegung des Editors als reine Logik: Taste + Kontext -> Befehls-ID.
//!
//! Port der Sperrlogik aus `frontend/src/editor/useKeyboardShortcuts.ts:21-140`
//! (Spec N3 „Tastenbelegung“). `BINDINGS` ist die einzige Liste der Tasten
//! (Builder-Ruling 15): `editor_key_action`, die Keymap der App und der
//! Hilfe-Dialog (`shortcut_table`) werden daraus abgeleitet.
//!
//! Reihenfolge der Pruefung in `editor_key_action`:
//! 1. `\` losgelassen: nie gesperrt (`onKeyUp`, :135-140).
//! 2. Sperrregel 1, Texteingabe fokussiert: alles gesperrt (`isTextInput`, :21-30, :74).
//! 3. Sperrregeln 2 und 3, Dialog oder Menue/Popup offen: nur Esc (`isModalOpen`, :32-38, :75).
//! 4. Sperrregel 5 (Teil): ein fokussierter Regler, Kurvenpunkt oder
//!    Split-Balken verbraucht alle Pfeiltasten selbst.
//! 5. Erste Bindung, deren Taste, Ausloeser und Tor passen; das Tor enthaelt
//!    Sperrregel 4 fuer Einzeltasten (`isSingleKeyShortcut`/`isSliderFocused`, :46-64, :77-82).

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
            EdKey::Other => "andere Taste",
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

/// Reservierte Tasten (Konfliktschicht), noch ohne Befehl. `R` ist seit N4
/// echte Belegung (`cmd::GEOMETRY_CROP_TOGGLE`).
pub const RESERVED: [(Chord, &str); 2] = [
    (Chord::plain(EdKey::P), "N7 Presets"),
    (Chord::ctrl(EdKey::E), "N8 Export"),
];

/// Ein Tastenereignis (gedrueckt mit/ohne Wiederholung oder losgelassen).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEvent {
    pub key: EdKey,
    pub pressed: bool,
    pub repeat: bool,
    pub mods: Mods,
}

/// Zustand der App, der ueber Sperren und Tore entscheidet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
    Binding {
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
    bind(
        Chord::ctrl(EdKey::O),
        Trigger::Press,
        cmd::FILE_OPEN,
        Need::Always,
        false,
        COND_OPEN,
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
    bind(
        Chord::plain(EdKey::Questionmark),
        Trigger::Press,
        cmd::HELP_SHORTCUTS,
        Need::Always,
        true,
        COND_HELP,
    ),
    bind(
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
    };
    // Sperrregel 4: Einzeltasten abschaltbar und nie auf Slidern (:77-82).
    let single_ok = !g.single_key || (c.single_keys_enabled && !c.slider_focused);
    need && single_ok
}

/// Befehl fuer ein Tastenereignis oder `None` (Taste geht an egui weiter).
pub fn editor_key_action(e: &KeyEvent, c: &KeyContext) -> Option<&'static str> {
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
                && trigger_matches(b.trigger, e)
                && b.chord.matches(e.key, e.mods)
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

/// Hilfe-Tabelle aus `BINDINGS`: eine Zeile je Befehl (Reihenfolge des ersten
/// Auftretens), Loslassen-Zeilen in ihre Druck-Zeile gefaltet.
pub fn shortcut_table() -> Vec<ShortcutRow> {
    let mut rows: Vec<ShortcutRow> = Vec::new();
    for b in BINDINGS.iter().filter(|b| b.trigger != Trigger::Release) {
        let label = b.chord.label_de();
        match rows.iter_mut().find(|r| r.command == b.command) {
            Some(r) => {
                r.keys.push_str(" oder ");
                r.keys.push_str(&label);
            }
            None => rows.push(ShortcutRow {
                keys: label,
                command: b.command,
                condition: b.condition_de,
            }),
        }
    }
    rows
}
