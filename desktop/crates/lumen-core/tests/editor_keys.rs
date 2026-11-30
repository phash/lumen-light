//! `editor::keys`: Tastenbelegung des Editors mit Sperrlogik
//! (`useKeyboardShortcuts.ts:21-85`, Spec „Tastenbelegung“) und Esc-Reihenfolge.

use std::collections::BTreeSet;

use lumen_core::editor::keys::{
    BINDINGS, Chord, EdKey, EscStep, KeyContext, KeyEvent, Mods, Need, RESERVED, Trigger, cmd,
    editor_key_action, escape_step, shortcut_table,
};

/// Kontext ohne jede Sperre, mit bearbeitbarem Bild und fokussiertem Viewport.
fn frei() -> KeyContext {
    KeyContext {
        text_input: false,
        modal_open: false,
        popup_open: false,
        slider_focused: false,
        single_keys_enabled: true,
        has_image: true,
        editable: true,
        viewport_focused: true,
    }
}

/// Kontext ohne Bild (Leerzustand), sonst frei.
fn leer() -> KeyContext {
    KeyContext {
        has_image: false,
        editable: false,
        viewport_focused: false,
        ..frei()
    }
}

fn mods(ctrl: bool, shift: bool, alt: bool) -> Mods {
    Mods { ctrl, shift, alt }
}

fn druck(key: EdKey, m: Mods) -> KeyEvent {
    KeyEvent {
        key,
        pressed: true,
        repeat: false,
        mods: m,
    }
}

fn wiederholt(key: EdKey, m: Mods) -> KeyEvent {
    KeyEvent {
        repeat: true,
        ..druck(key, m)
    }
}

fn los(key: EdKey, m: Mods) -> KeyEvent {
    KeyEvent {
        pressed: false,
        ..druck(key, m)
    }
}

fn plain(key: EdKey) -> KeyEvent {
    druck(key, Mods::default())
}

fn strg(key: EdKey) -> KeyEvent {
    druck(key, mods(true, false, false))
}

fn umschalt(key: EdKey) -> KeyEvent {
    druck(key, mods(false, true, false))
}

/// Alle Einzeltasten-Ereignisse aus Sperrregel 4 (`0 \ ? + = -`).
fn einzeltasten() -> Vec<KeyEvent> {
    vec![
        plain(EdKey::Num0),
        plain(EdKey::Backslash),
        umschalt(EdKey::Questionmark),
        plain(EdKey::Plus),
        plain(EdKey::Equals),
        plain(EdKey::Minus),
    ]
}

/// Kontext, der das Tor einer Bindung erfuellt, ohne jede Sperre.
fn kontext_fuer(need: Need) -> KeyContext {
    match need {
        Need::Always => leer(),
        Need::Editable => KeyContext {
            viewport_focused: false,
            ..frei()
        },
        Need::HasImage => KeyContext {
            editable: false,
            viewport_focused: false,
            ..frei()
        },
        Need::ViewportAndImage => KeyContext {
            editable: false,
            ..frei()
        },
    }
}

fn ereignis_fuer(chord: Chord, trigger: Trigger) -> KeyEvent {
    match trigger {
        Trigger::Press | Trigger::PressNoRepeat => druck(chord.key, chord.mods),
        Trigger::Release => los(chord.key, chord.mods),
    }
}

#[test]
fn jede_zeile_loest_auf() {
    for b in BINDINGS {
        let e = ereignis_fuer(b.chord, b.trigger);
        let c = kontext_fuer(b.gate.need);
        assert_eq!(
            editor_key_action(&e, &c),
            Some(b.command),
            "Zeile {:?} {:?}",
            b.chord,
            b.trigger
        );
    }
}

#[test]
fn tabelle_aus_bindungen() {
    // Erwartung von Hand aus BINDINGS gebaut: Druck-Zeilen nach Befehl
    // gruppiert (Reihenfolge des ersten Auftretens), Loslassen-Zeilen gefaltet.
    let mut erwartet: Vec<(&'static str, Vec<String>, &'static str)> = Vec::new();
    for b in BINDINGS.iter().filter(|b| b.trigger != Trigger::Release) {
        match erwartet.iter_mut().find(|(c, _, _)| *c == b.command) {
            Some((_, keys, _)) => keys.push(b.chord.label_de()),
            None => erwartet.push((b.command, vec![b.chord.label_de()], b.condition_de)),
        }
    }
    let tabelle = shortcut_table();
    assert_eq!(tabelle.len(), erwartet.len());
    for (row, (command, keys, condition)) in tabelle.iter().zip(&erwartet) {
        assert_eq!(row.command, *command);
        assert_eq!(row.keys, keys.join(" oder "));
        assert_eq!(row.condition, *condition);
    }
    // Jede Loslassen-Zeile hat eine Druck-Zeile mit gleicher Taste.
    for b in BINDINGS.iter().filter(|b| b.trigger == Trigger::Release) {
        assert!(
            BINDINGS
                .iter()
                .any(|p| p.trigger != Trigger::Release && p.chord.key == b.chord.key),
            "Loslassen ohne Druck-Zeile: {:?}",
            b.chord
        );
    }
}

#[test]
fn beschriftungen_deutsch() {
    assert_eq!(Chord::ctrl_shift(EdKey::Z).label_de(), "Strg+Umschalt+Z");
    assert_eq!(Chord::ctrl(EdKey::Y).label_de(), "Strg+Y");
    assert_eq!(Chord::plain(EdKey::ArrowLeft).label_de(), "Pfeil links");
    assert_eq!(
        Chord::shift(EdKey::ArrowRight).label_de(),
        "Umschalt+Pfeil rechts"
    );
    assert_eq!(Chord::plain(EdKey::Escape).label_de(), "Esc");
    assert_eq!(Chord::plain(EdKey::Backslash).label_de(), "\\");
    assert_eq!(Chord::ctrl(EdKey::Num0).label_de(), "Strg+0");
    let redo = shortcut_table()
        .into_iter()
        .find(|r| r.command == cmd::EDIT_REDO)
        .expect("Redo-Zeile");
    assert_eq!(redo.keys, "Strg+Umschalt+Z oder Strg+Y");
}

#[test]
fn esc_immer() {
    let c = KeyContext {
        modal_open: true,
        popup_open: true,
        slider_focused: true,
        single_keys_enabled: false,
        ..leer()
    };
    assert_eq!(
        editor_key_action(&plain(EdKey::Escape), &c),
        Some(cmd::ESCAPE)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::Escape), &frei()),
        Some(cmd::ESCAPE)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::Escape), &leer()),
        Some(cmd::ESCAPE)
    );
    // Modifikatoren egal (Web: e.key === "Escape").
    assert_eq!(
        editor_key_action(&umschalt(EdKey::Escape), &frei()),
        Some(cmd::ESCAPE)
    );
}

#[test]
fn null_setzt_zurueck() {
    assert_eq!(
        editor_key_action(&plain(EdKey::Num0), &frei()),
        Some(cmd::EDIT_RESET_ALL)
    );
    let he = KeyContext {
        editable: false,
        ..frei()
    };
    assert_eq!(editor_key_action(&plain(EdKey::Num0), &he), None);
    assert_eq!(editor_key_action(&plain(EdKey::Num0), &leer()), None);
}

#[test]
fn umschalt_null_kein_reset() {
    assert_eq!(editor_key_action(&umschalt(EdKey::Num0), &frei()), None);
    assert_eq!(
        editor_key_action(&druck(EdKey::Num0, mods(false, false, true)), &frei()),
        None
    );
}

#[test]
fn backslash_mit_altgr() {
    let altgr = mods(true, false, true);
    assert_eq!(
        editor_key_action(&druck(EdKey::Backslash, altgr), &frei()),
        Some(cmd::VIEW_BYPASS_ON)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::Backslash), &frei()),
        Some(cmd::VIEW_BYPASS_ON)
    );
    assert_eq!(
        editor_key_action(&wiederholt(EdKey::Backslash, altgr), &frei()),
        None
    );
    assert_eq!(
        editor_key_action(&wiederholt(EdKey::Backslash, Mods::default()), &frei()),
        None
    );
}

#[test]
fn backslash_loslassen_nie_gesperrt() {
    let alles = KeyContext {
        text_input: true,
        modal_open: true,
        popup_open: true,
        slider_focused: true,
        single_keys_enabled: false,
        ..leer()
    };
    assert_eq!(
        editor_key_action(&los(EdKey::Backslash, Mods::default()), &alles),
        Some(cmd::VIEW_BYPASS_OFF)
    );
    assert_eq!(
        editor_key_action(&los(EdKey::Backslash, mods(true, false, true)), &alles),
        Some(cmd::VIEW_BYPASS_OFF)
    );
    // Andere Tasten loslassen loest nichts aus.
    assert_eq!(
        editor_key_action(&los(EdKey::Num0, Mods::default()), &frei()),
        None
    );
}

#[test]
fn strg_o() {
    assert_eq!(
        editor_key_action(&strg(EdKey::O), &leer()),
        Some(cmd::FILE_OPEN)
    );
    assert_eq!(
        editor_key_action(&strg(EdKey::O), &frei()),
        Some(cmd::FILE_OPEN)
    );
    assert_eq!(editor_key_action(&plain(EdKey::O), &frei()), None);
}

#[test]
fn strg_z_bei_regler_fokus() {
    let c = KeyContext {
        slider_focused: true,
        ..frei()
    };
    assert_eq!(editor_key_action(&strg(EdKey::Z), &c), Some(cmd::EDIT_UNDO));
    assert_eq!(editor_key_action(&plain(EdKey::Z), &c), None);
}

#[test]
fn redo_beide_kuerzel() {
    let c = KeyContext {
        slider_focused: true,
        ..frei()
    };
    let strg_umschalt_z = druck(EdKey::Z, mods(true, true, false));
    assert_eq!(
        editor_key_action(&strg_umschalt_z, &c),
        Some(cmd::EDIT_REDO)
    );
    assert_eq!(editor_key_action(&strg(EdKey::Y), &c), Some(cmd::EDIT_REDO));
    assert_eq!(
        editor_key_action(&strg_umschalt_z, &frei()),
        Some(cmd::EDIT_REDO)
    );
}

#[test]
fn fragezeichen_einzeltaste_f1_nicht() {
    let c = KeyContext {
        slider_focused: true,
        ..frei()
    };
    assert_eq!(editor_key_action(&umschalt(EdKey::Questionmark), &c), None);
    assert_eq!(
        editor_key_action(&plain(EdKey::F1), &c),
        Some(cmd::HELP_SHORTCUTS)
    );
    // Ohne Fokus: ? mit und ohne Umschalt (Layout-abhaengig).
    assert_eq!(
        editor_key_action(&umschalt(EdKey::Questionmark), &leer()),
        Some(cmd::HELP_SHORTCUTS)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::Questionmark), &leer()),
        Some(cmd::HELP_SHORTCUTS)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::F1), &leer()),
        Some(cmd::HELP_SHORTCUTS)
    );
}

#[test]
fn plus_gleich_minus_ohne_strg() {
    let c = frei();
    assert_eq!(
        editor_key_action(&plain(EdKey::Plus), &c),
        Some(cmd::VIEW_ZOOM_IN)
    );
    // US-Layout: + = Umschalt+=; logische Taste Plus mit Umschalt.
    assert_eq!(
        editor_key_action(&umschalt(EdKey::Plus), &c),
        Some(cmd::VIEW_ZOOM_IN)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::Equals), &c),
        Some(cmd::VIEW_ZOOM_IN)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::Minus), &c),
        Some(cmd::VIEW_ZOOM_OUT)
    );
    assert_eq!(editor_key_action(&strg(EdKey::Plus), &c), None);
    assert_eq!(editor_key_action(&strg(EdKey::Equals), &c), None);
    assert_eq!(editor_key_action(&strg(EdKey::Minus), &c), None);
}

#[test]
fn strg_null_mit_bild() {
    let he = KeyContext {
        editable: false,
        ..frei()
    };
    assert_eq!(
        editor_key_action(&strg(EdKey::Num0), &he),
        Some(cmd::VIEW_RESET)
    );
    assert_eq!(editor_key_action(&strg(EdKey::Num0), &leer()), None);
    // Strg-Kuerzel bleiben bei Regler-Fokus aktiv.
    let regler = KeyContext {
        slider_focused: true,
        ..frei()
    };
    assert_eq!(
        editor_key_action(&strg(EdKey::Num0), &regler),
        Some(cmd::VIEW_RESET)
    );
}

#[test]
fn pfeile_blaettern() {
    assert_eq!(
        editor_key_action(&plain(EdKey::ArrowLeft), &frei()),
        Some(cmd::NAV_PREV)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::ArrowRight), &frei()),
        Some(cmd::NAV_NEXT)
    );
    let regler = KeyContext {
        slider_focused: true,
        ..frei()
    };
    assert_eq!(editor_key_action(&plain(EdKey::ArrowLeft), &regler), None);
    assert_eq!(editor_key_action(&plain(EdKey::ArrowRight), &regler), None);
    let popup = KeyContext {
        popup_open: true,
        ..frei()
    };
    assert_eq!(editor_key_action(&plain(EdKey::ArrowLeft), &popup), None);
    assert_eq!(editor_key_action(&plain(EdKey::ArrowRight), &popup), None);
    // Gehaltene Taste blaettert weiter (Verzoegerung macht die App).
    assert_eq!(
        editor_key_action(&wiederholt(EdKey::ArrowRight, Mods::default()), &frei()),
        Some(cmd::NAV_NEXT)
    );
    // Blaettern ist keine Einzeltaste (Regel 4 nennt nur 0 \ ? + = -).
    let aus = KeyContext {
        single_keys_enabled: false,
        ..frei()
    };
    assert_eq!(
        editor_key_action(&plain(EdKey::ArrowRight), &aus),
        Some(cmd::NAV_NEXT)
    );
    // Hoch/Runter bleiben egui-Fokusnavigation.
    assert_eq!(editor_key_action(&plain(EdKey::ArrowUp), &frei()), None);
    assert_eq!(editor_key_action(&plain(EdKey::ArrowDown), &frei()), None);
    // Strg+Pfeil ist nicht belegt.
    assert_eq!(editor_key_action(&strg(EdKey::ArrowRight), &frei()), None);
}

#[test]
fn umschalt_pfeile_schwenken_nur_viewport() {
    let c = frei();
    assert_eq!(
        editor_key_action(&umschalt(EdKey::ArrowRight), &c),
        Some(cmd::VIEW_PAN_RIGHT)
    );
    assert_eq!(
        editor_key_action(&umschalt(EdKey::ArrowLeft), &c),
        Some(cmd::VIEW_PAN_LEFT)
    );
    assert_eq!(
        editor_key_action(&umschalt(EdKey::ArrowUp), &c),
        Some(cmd::VIEW_PAN_UP)
    );
    assert_eq!(
        editor_key_action(&umschalt(EdKey::ArrowDown), &c),
        Some(cmd::VIEW_PAN_DOWN)
    );
    let ohne_fokus = KeyContext {
        viewport_focused: false,
        ..frei()
    };
    assert_eq!(
        editor_key_action(&umschalt(EdKey::ArrowRight), &ohne_fokus),
        None
    );
    let ohne_bild = KeyContext {
        has_image: false,
        editable: false,
        ..frei()
    };
    assert_eq!(
        editor_key_action(&umschalt(EdKey::ArrowRight), &ohne_bild),
        None
    );
}

#[test]
fn sperre_texteingabe() {
    let c = KeyContext {
        text_input: true,
        ..frei()
    };
    for e in [
        plain(EdKey::Escape),
        plain(EdKey::Num0),
        plain(EdKey::Backslash),
        strg(EdKey::O),
        strg(EdKey::Z),
        plain(EdKey::F1),
        plain(EdKey::ArrowRight),
        umschalt(EdKey::ArrowRight),
        strg(EdKey::Num0),
    ] {
        assert_eq!(editor_key_action(&e, &c), None, "{e:?}");
    }
    assert_eq!(
        editor_key_action(&los(EdKey::Backslash, Mods::default()), &c),
        Some(cmd::VIEW_BYPASS_OFF)
    );
}

#[test]
fn sperre_dialog() {
    let c = KeyContext {
        modal_open: true,
        ..frei()
    };
    assert_eq!(
        editor_key_action(&plain(EdKey::Escape), &c),
        Some(cmd::ESCAPE)
    );
    for e in [
        plain(EdKey::Num0),
        plain(EdKey::Backslash),
        strg(EdKey::O),
        strg(EdKey::Z),
        druck(EdKey::Z, mods(true, true, false)),
        plain(EdKey::F1),
        umschalt(EdKey::Questionmark),
        plain(EdKey::Plus),
        plain(EdKey::ArrowLeft),
        umschalt(EdKey::ArrowLeft),
        strg(EdKey::Num0),
    ] {
        assert_eq!(editor_key_action(&e, &c), None, "{e:?}");
    }
}

#[test]
fn sperre_popup() {
    let c = KeyContext {
        popup_open: true,
        ..frei()
    };
    assert_eq!(
        editor_key_action(&plain(EdKey::Escape), &c),
        Some(cmd::ESCAPE)
    );
    for e in [
        plain(EdKey::Num0),
        plain(EdKey::Backslash),
        strg(EdKey::O),
        strg(EdKey::Z),
        strg(EdKey::Y),
        plain(EdKey::F1),
        plain(EdKey::Minus),
        plain(EdKey::ArrowRight),
        umschalt(EdKey::ArrowRight),
        strg(EdKey::Num0),
    ] {
        assert_eq!(editor_key_action(&e, &c), None, "{e:?}");
    }
}

#[test]
fn einzeltasten_bei_regler_fokus_gesperrt() {
    let c = KeyContext {
        slider_focused: true,
        ..frei()
    };
    for e in einzeltasten() {
        assert_eq!(editor_key_action(&e, &c), None, "{e:?}");
    }
}

#[test]
fn einzeltasten_abschaltbar() {
    let c = KeyContext {
        single_keys_enabled: false,
        ..frei()
    };
    for e in einzeltasten() {
        assert_eq!(editor_key_action(&e, &c), None, "{e:?}");
    }
    assert_eq!(editor_key_action(&strg(EdKey::Z), &c), Some(cmd::EDIT_UNDO));
    assert_eq!(
        editor_key_action(&strg(EdKey::Num0), &c),
        Some(cmd::VIEW_RESET)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::F1), &c),
        Some(cmd::HELP_SHORTCUTS)
    );
    assert_eq!(
        editor_key_action(&plain(EdKey::Escape), &c),
        Some(cmd::ESCAPE)
    );
    // Gegenprobe: eingeschaltet loesen alle sechs aus.
    for e in einzeltasten() {
        assert!(editor_key_action(&e, &frei()).is_some(), "{e:?}");
    }
}

#[test]
fn esc_reihenfolge() {
    for popup in [false, true] {
        for modal in [false, true] {
            for picker in [false, true] {
                let erwartet = if popup {
                    EscStep::ClosePopup
                } else if modal {
                    EscStep::CloseModal
                } else if picker {
                    EscStep::EndPicker
                } else {
                    EscStep::Nothing
                };
                assert_eq!(
                    escape_step(popup, modal, picker),
                    erwartet,
                    "popup={popup} modal={modal} picker={picker}"
                );
            }
        }
    }
}

/// Alle Modifikator-Kombinationen.
fn alle_mods() -> Vec<Mods> {
    let mut v = Vec::new();
    for ctrl in [false, true] {
        for shift in [false, true] {
            for alt in [false, true] {
                v.push(mods(ctrl, shift, alt));
            }
        }
    }
    v
}

#[test]
fn tabelle_vollstaendig() {
    // Alles, was editor_key_action ueber irgendeine Taste liefern kann.
    let mut moeglich = BTreeSet::new();
    for &key in EdKey::ALL {
        for m in alle_mods() {
            for e in [druck(key, m), wiederholt(key, m), los(key, m)] {
                if let Some(c) = editor_key_action(&e, &frei()) {
                    moeglich.insert(c);
                }
            }
        }
    }
    let tabelle = shortcut_table();
    let in_tabelle: BTreeSet<&str> = tabelle.iter().map(|r| r.command).collect();
    // Loslassen-Zeilen sind in ihre Druck-Zeile gefaltet.
    let gefaltet: BTreeSet<&str> = BINDINGS
        .iter()
        .filter(|b| b.trigger == Trigger::Release)
        .map(|b| b.command)
        .collect();
    for c in &moeglich {
        assert!(
            in_tabelle.contains(c) || gefaltet.contains(c),
            "{c} fehlt in der Hilfe-Tabelle"
        );
    }
    // Jede Spec-Zeile der Tastentabelle ist erreichbar.
    for c in [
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
    ] {
        assert!(moeglich.contains(c), "{c} ueber keine Taste erreichbar");
    }
}

#[test]
fn befehls_ids() {
    assert_eq!(cmd::ESCAPE, "builtin.escape");
    assert_eq!(cmd::EDIT_RESET_ALL, "builtin.edit.reset_all");
    assert_eq!(cmd::VIEW_BYPASS_ON, "builtin.view.bypass_on");
    assert_eq!(cmd::VIEW_BYPASS_OFF, "builtin.view.bypass_off");
    assert_eq!(cmd::FILE_OPEN, "builtin.file.open");
    assert_eq!(cmd::EDIT_UNDO, "builtin.edit.undo");
    assert_eq!(cmd::EDIT_REDO, "builtin.edit.redo");
    assert_eq!(cmd::HELP_SHORTCUTS, "builtin.help.shortcuts");
    assert_eq!(cmd::VIEW_ZOOM_IN, "builtin.view.zoom_in");
    assert_eq!(cmd::VIEW_ZOOM_OUT, "builtin.view.zoom_out");
    assert_eq!(cmd::VIEW_RESET, "builtin.view.reset");
    assert_eq!(cmd::NAV_PREV, "builtin.nav.prev");
    assert_eq!(cmd::NAV_NEXT, "builtin.nav.next");
    assert_eq!(cmd::VIEW_PAN_LEFT, "builtin.view.pan_left");
    assert_eq!(cmd::VIEW_PAN_RIGHT, "builtin.view.pan_right");
    assert_eq!(cmd::VIEW_PAN_UP, "builtin.view.pan_up");
    assert_eq!(cmd::VIEW_PAN_DOWN, "builtin.view.pan_down");
    assert_eq!(cmd::VIEW_COMPARE, "builtin.view.compare");
    assert_eq!(cmd::VIEW_WB_PICKER, "builtin.view.wb_picker");
    assert_eq!(cmd::EDIT_AUTO_TONE, "builtin.edit.auto_tone");
    assert_eq!(cmd::EDIT_AUTO_WB, "builtin.edit.auto_wb");
    assert_eq!(
        cmd::EDIT_UPGRADE_PROCESS_VERSION,
        "builtin.edit.upgrade_process_version"
    );
    assert_eq!(cmd::FILE_QUIT, "builtin.file.quit");
    assert_eq!(cmd::HELP_ABOUT, "builtin.help.about");
}

#[test]
fn reservierte_kein_befehl() {
    assert_eq!(editor_key_action(&plain(EdKey::R), &frei()), None);
    assert_eq!(editor_key_action(&plain(EdKey::P), &frei()), None);
    assert_eq!(editor_key_action(&strg(EdKey::E), &frei()), None);
    assert_eq!(RESERVED.len(), 3);
    assert_eq!(RESERVED[0], (Chord::plain(EdKey::R), "N4 Crop"));
    assert_eq!(RESERVED[1], (Chord::plain(EdKey::P), "N7 Presets"));
    assert_eq!(RESERVED[2], (Chord::ctrl(EdKey::E), "N8 Export"));
    for (chord, _) in RESERVED {
        assert!(
            BINDINGS.iter().all(|b| b.chord != chord),
            "{chord:?} ist reserviert, steht aber in BINDINGS"
        );
        for m in alle_mods() {
            let e = druck(chord.key, m);
            assert_eq!(editor_key_action(&e, &frei()), None, "{e:?}");
        }
    }
}

#[test]
fn andere_taste_nichts() {
    for m in alle_mods() {
        assert_eq!(editor_key_action(&druck(EdKey::Other, m), &frei()), None);
    }
}
