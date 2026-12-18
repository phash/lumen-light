//! `editor::keys`: Tastenbelegung des Editors mit Sperrlogik
//! (`useKeyboardShortcuts.ts:21-85`, Spec „Tastenbelegung“) und Esc-Reihenfolge.

use std::collections::BTreeSet;

use lumen_core::editor::keys::{
    BINDINGS, Binding, Chord, EdKey, EscInput, EscStep, KeyContext, KeyEvent, Mods, Need, Overlay,
    RESERVED, Scope, ScopeSet, Trigger, cmd, escape_step, help_family, key_action, shortcut_table,
};
use lumen_core::library::keys::{KeyInput, LibraryKeyAction, library_key_action};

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
        tile_focused: false,
        view: Scope::Editor,
        overlay: Overlay::None,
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

/// Alle Einzeltasten-Ereignisse aus Sperrregel 4 (`0 \ ? + = -`, N4: `R`).
fn einzeltasten() -> Vec<KeyEvent> {
    vec![
        plain(EdKey::R),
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
        Need::TileFocused => KeyContext {
            tile_focused: true,
            ..leer()
        },
    }
}

/// Flaeche, in der eine Bindung gilt (Global: Editor genuegt), als
/// Ansicht plus Ebene (N7: Lupe und Vergleich liegen ueber der Bibliothek).
fn ansicht_fuer(b: &Binding) -> (Scope, Overlay) {
    if b.applies_in(Scope::Editor) {
        (Scope::Editor, Overlay::None)
    } else if b.applies_in(Scope::Library) {
        (Scope::Library, Overlay::None)
    } else if b.applies_in(Scope::Loupe) {
        (Scope::Library, Overlay::Loupe { zoomed: false })
    } else {
        (Scope::Library, Overlay::Compare)
    }
}

fn gilt_in(b: &Binding, view: Scope) -> bool {
    b.applies_in(view)
}

/// Bibliothek ohne jede Sperre (Einzeltasten an, kein Bild im Editor noetig),
/// eine Kachel hat den Fokus.
fn bib() -> KeyContext {
    KeyContext {
        view: Scope::Library,
        tile_focused: true,
        ..leer()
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
        let (view, overlay) = ansicht_fuer(b);
        let c = KeyContext {
            view,
            overlay,
            ..kontext_fuer(b.gate.need)
        };
        assert_eq!(
            key_action(&e, &c),
            Some(b.command),
            "Zeile {:?} {:?}",
            b.chord,
            b.trigger
        );
    }
}

#[test]
fn tabelle_aus_bindungen() {
    for view in [Scope::Editor, Scope::Library] {
        // Erwartung von Hand aus BINDINGS gebaut: Druck-Zeilen der Ansicht
        // nach Befehl gruppiert (Reihenfolge des ersten Auftretens),
        // Loslassen-Zeilen gefaltet, Familien (0-5, 6-9) zu einer Zeile.
        let mut erwartet: Vec<(&'static str, Vec<String>, &'static str)> = Vec::new();
        for b in BINDINGS
            .iter()
            .filter(|b| b.trigger != Trigger::Release && gilt_in(b, view))
        {
            let schluessel = help_family(b.command).map_or(b.command, |f| f[0]);
            match erwartet.iter_mut().find(|(c, _, _)| *c == schluessel) {
                Some((_, keys, _)) => {
                    let l = b.chord.label_de();
                    if !keys.contains(&l) {
                        keys.push(l);
                    }
                }
                None => erwartet.push((schluessel, vec![b.chord.label_de()], b.condition_de)),
            }
        }
        let tabelle = shortcut_table(view);
        assert_eq!(tabelle.len(), erwartet.len(), "{view:?}");
        for (row, (command, keys, condition)) in tabelle.iter().zip(&erwartet) {
            assert_eq!(row.command, *command, "{view:?}");
            if help_family(command).is_some() {
                assert_eq!(
                    row.keys,
                    format!("{}\u{2013}{}", keys[0], keys[keys.len() - 1])
                );
            } else {
                assert_eq!(row.keys, keys.join(" oder "), "{view:?}");
            }
            assert_eq!(row.condition, *condition, "{view:?}");
        }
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
    let redo = shortcut_table(Scope::Editor)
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
    assert_eq!(key_action(&plain(EdKey::Escape), &c), Some(cmd::ESCAPE));
    assert_eq!(
        key_action(&plain(EdKey::Escape), &frei()),
        Some(cmd::ESCAPE)
    );
    assert_eq!(
        key_action(&plain(EdKey::Escape), &leer()),
        Some(cmd::ESCAPE)
    );
    // Modifikatoren egal (Web: e.key === "Escape").
    assert_eq!(
        key_action(&umschalt(EdKey::Escape), &frei()),
        Some(cmd::ESCAPE)
    );
}

#[test]
fn null_setzt_zurueck() {
    assert_eq!(
        key_action(&plain(EdKey::Num0), &frei()),
        Some(cmd::EDIT_RESET_ALL)
    );
    let he = KeyContext {
        editable: false,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::Num0), &he), None);
    assert_eq!(key_action(&plain(EdKey::Num0), &leer()), None);
}

#[test]
fn umschalt_null_kein_reset() {
    assert_eq!(key_action(&umschalt(EdKey::Num0), &frei()), None);
    assert_eq!(
        key_action(&druck(EdKey::Num0, mods(false, false, true)), &frei()),
        None
    );
}

#[test]
fn backslash_mit_altgr() {
    let altgr = mods(true, false, true);
    assert_eq!(
        key_action(&druck(EdKey::Backslash, altgr), &frei()),
        Some(cmd::VIEW_BYPASS_ON)
    );
    assert_eq!(
        key_action(&plain(EdKey::Backslash), &frei()),
        Some(cmd::VIEW_BYPASS_ON)
    );
    assert_eq!(
        key_action(&wiederholt(EdKey::Backslash, altgr), &frei()),
        None
    );
    assert_eq!(
        key_action(&wiederholt(EdKey::Backslash, Mods::default()), &frei()),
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
        key_action(&los(EdKey::Backslash, Mods::default()), &alles),
        Some(cmd::VIEW_BYPASS_OFF)
    );
    assert_eq!(
        key_action(&los(EdKey::Backslash, mods(true, false, true)), &alles),
        Some(cmd::VIEW_BYPASS_OFF)
    );
    // Andere Tasten loslassen loest nichts aus.
    assert_eq!(
        key_action(&los(EdKey::Num0, Mods::default()), &frei()),
        None
    );
}

#[test]
fn strg_o() {
    assert_eq!(key_action(&strg(EdKey::O), &leer()), Some(cmd::FILE_OPEN));
    assert_eq!(key_action(&strg(EdKey::O), &frei()), Some(cmd::FILE_OPEN));
    assert_eq!(key_action(&plain(EdKey::O), &frei()), None);
}

#[test]
fn strg_z_bei_regler_fokus() {
    let c = KeyContext {
        slider_focused: true,
        ..frei()
    };
    assert_eq!(key_action(&strg(EdKey::Z), &c), Some(cmd::EDIT_UNDO));
    assert_eq!(key_action(&plain(EdKey::Z), &c), None);
}

#[test]
fn redo_beide_kuerzel() {
    let c = KeyContext {
        slider_focused: true,
        ..frei()
    };
    let strg_umschalt_z = druck(EdKey::Z, mods(true, true, false));
    assert_eq!(key_action(&strg_umschalt_z, &c), Some(cmd::EDIT_REDO));
    assert_eq!(key_action(&strg(EdKey::Y), &c), Some(cmd::EDIT_REDO));
    assert_eq!(key_action(&strg_umschalt_z, &frei()), Some(cmd::EDIT_REDO));
}

#[test]
fn fragezeichen_einzeltaste_f1_nicht() {
    let c = KeyContext {
        slider_focused: true,
        ..frei()
    };
    assert_eq!(key_action(&umschalt(EdKey::Questionmark), &c), None);
    assert_eq!(key_action(&plain(EdKey::F1), &c), Some(cmd::HELP_SHORTCUTS));
    // Ohne Fokus: ? mit und ohne Umschalt (Layout-abhaengig).
    assert_eq!(
        key_action(&umschalt(EdKey::Questionmark), &leer()),
        Some(cmd::HELP_SHORTCUTS)
    );
    assert_eq!(
        key_action(&plain(EdKey::Questionmark), &leer()),
        Some(cmd::HELP_SHORTCUTS)
    );
    assert_eq!(
        key_action(&plain(EdKey::F1), &leer()),
        Some(cmd::HELP_SHORTCUTS)
    );
}

#[test]
fn plus_gleich_minus_ohne_strg() {
    let c = frei();
    assert_eq!(key_action(&plain(EdKey::Plus), &c), Some(cmd::VIEW_ZOOM_IN));
    // US-Layout: + = Umschalt+=; logische Taste Plus mit Umschalt.
    assert_eq!(
        key_action(&umschalt(EdKey::Plus), &c),
        Some(cmd::VIEW_ZOOM_IN)
    );
    assert_eq!(
        key_action(&plain(EdKey::Equals), &c),
        Some(cmd::VIEW_ZOOM_IN)
    );
    assert_eq!(
        key_action(&plain(EdKey::Minus), &c),
        Some(cmd::VIEW_ZOOM_OUT)
    );
    assert_eq!(key_action(&strg(EdKey::Plus), &c), None);
    assert_eq!(key_action(&strg(EdKey::Equals), &c), None);
    assert_eq!(key_action(&strg(EdKey::Minus), &c), None);
}

#[test]
fn strg_null_mit_bild() {
    let he = KeyContext {
        editable: false,
        ..frei()
    };
    assert_eq!(key_action(&strg(EdKey::Num0), &he), Some(cmd::VIEW_RESET));
    assert_eq!(key_action(&strg(EdKey::Num0), &leer()), None);
    // Strg-Kuerzel bleiben bei Regler-Fokus aktiv.
    let regler = KeyContext {
        slider_focused: true,
        ..frei()
    };
    assert_eq!(
        key_action(&strg(EdKey::Num0), &regler),
        Some(cmd::VIEW_RESET)
    );
}

#[test]
fn pfeile_blaettern() {
    assert_eq!(
        key_action(&plain(EdKey::ArrowLeft), &frei()),
        Some(cmd::NAV_PREV)
    );
    assert_eq!(
        key_action(&plain(EdKey::ArrowRight), &frei()),
        Some(cmd::NAV_NEXT)
    );
    let regler = KeyContext {
        slider_focused: true,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::ArrowLeft), &regler), None);
    assert_eq!(key_action(&plain(EdKey::ArrowRight), &regler), None);
    let popup = KeyContext {
        popup_open: true,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::ArrowLeft), &popup), None);
    assert_eq!(key_action(&plain(EdKey::ArrowRight), &popup), None);
    // Gehaltene Taste blaettert weiter (Verzoegerung macht die App).
    assert_eq!(
        key_action(&wiederholt(EdKey::ArrowRight, Mods::default()), &frei()),
        Some(cmd::NAV_NEXT)
    );
    // Blaettern ist keine Einzeltaste (Regel 4 nennt nur 0 \ ? + = -).
    let aus = KeyContext {
        single_keys_enabled: false,
        ..frei()
    };
    assert_eq!(
        key_action(&plain(EdKey::ArrowRight), &aus),
        Some(cmd::NAV_NEXT)
    );
    // Hoch/Runter bleiben egui-Fokusnavigation.
    assert_eq!(key_action(&plain(EdKey::ArrowUp), &frei()), None);
    assert_eq!(key_action(&plain(EdKey::ArrowDown), &frei()), None);
    // Strg+Pfeil ist nicht belegt.
    assert_eq!(key_action(&strg(EdKey::ArrowRight), &frei()), None);
}

#[test]
fn umschalt_pfeile_schwenken_nur_viewport() {
    let c = frei();
    assert_eq!(
        key_action(&umschalt(EdKey::ArrowRight), &c),
        Some(cmd::VIEW_PAN_RIGHT)
    );
    assert_eq!(
        key_action(&umschalt(EdKey::ArrowLeft), &c),
        Some(cmd::VIEW_PAN_LEFT)
    );
    assert_eq!(
        key_action(&umschalt(EdKey::ArrowUp), &c),
        Some(cmd::VIEW_PAN_UP)
    );
    assert_eq!(
        key_action(&umschalt(EdKey::ArrowDown), &c),
        Some(cmd::VIEW_PAN_DOWN)
    );
    let ohne_fokus = KeyContext {
        viewport_focused: false,
        ..frei()
    };
    assert_eq!(key_action(&umschalt(EdKey::ArrowRight), &ohne_fokus), None);
    let ohne_bild = KeyContext {
        has_image: false,
        editable: false,
        ..frei()
    };
    assert_eq!(key_action(&umschalt(EdKey::ArrowRight), &ohne_bild), None);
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
        assert_eq!(key_action(&e, &c), None, "{e:?}");
    }
    assert_eq!(
        key_action(&los(EdKey::Backslash, Mods::default()), &c),
        Some(cmd::VIEW_BYPASS_OFF)
    );
}

#[test]
fn sperre_dialog() {
    let c = KeyContext {
        modal_open: true,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::Escape), &c), Some(cmd::ESCAPE));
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
        assert_eq!(key_action(&e, &c), None, "{e:?}");
    }
}

#[test]
fn sperre_popup() {
    let c = KeyContext {
        popup_open: true,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::Escape), &c), Some(cmd::ESCAPE));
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
        assert_eq!(key_action(&e, &c), None, "{e:?}");
    }
}

#[test]
fn einzeltasten_bei_regler_fokus_gesperrt() {
    let c = KeyContext {
        slider_focused: true,
        ..frei()
    };
    for e in einzeltasten() {
        assert_eq!(key_action(&e, &c), None, "{e:?}");
    }
}

#[test]
fn einzeltasten_abschaltbar() {
    let c = KeyContext {
        single_keys_enabled: false,
        ..frei()
    };
    for e in einzeltasten() {
        assert_eq!(key_action(&e, &c), None, "{e:?}");
    }
    assert_eq!(key_action(&strg(EdKey::Z), &c), Some(cmd::EDIT_UNDO));
    assert_eq!(key_action(&strg(EdKey::Num0), &c), Some(cmd::VIEW_RESET));
    assert_eq!(key_action(&plain(EdKey::F1), &c), Some(cmd::HELP_SHORTCUTS));
    assert_eq!(key_action(&plain(EdKey::Escape), &c), Some(cmd::ESCAPE));
    // Gegenprobe: eingeschaltet loesen alle sieben aus.
    for e in einzeltasten() {
        assert!(key_action(&e, &frei()).is_some(), "{e:?}");
    }
}

#[test]
fn esc_reihenfolge() {
    for popup in [false, true] {
        for modal in [false, true] {
            for picker in [false, true] {
                for crop in [false, true] {
                    let erwartet = if popup {
                        EscStep::ClosePopup
                    } else if modal {
                        EscStep::CloseModal
                    } else if picker {
                        EscStep::EndPicker
                    } else if crop {
                        EscStep::LeaveCrop
                    } else {
                        EscStep::Nothing
                    };
                    let e = EscInput {
                        popup_open: popup,
                        modal_open: modal,
                        picker_active: picker,
                        crop_mode: crop,
                        ..EscInput::default()
                    };
                    assert_eq!(
                        escape_step(&e),
                        erwartet,
                        "popup={popup} modal={modal} picker={picker} crop={crop}"
                    );
                }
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
    // Alles, was key_action ueber irgendeine Taste liefern kann.
    let mut moeglich = BTreeSet::new();
    for &key in EdKey::ALL {
        for m in alle_mods() {
            for e in [druck(key, m), wiederholt(key, m), los(key, m)] {
                if let Some(c) = key_action(&e, &frei()) {
                    moeglich.insert(c);
                }
            }
        }
    }
    let tabelle = shortcut_table(Scope::Editor);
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
        cmd::GEOMETRY_CROP_TOGGLE,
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
    // N4 (Builder-Ruling 6).
    assert_eq!(cmd::GEOMETRY_CROP_TOGGLE, "builtin.geometry.crop_toggle");
    assert_eq!(
        cmd::GEOMETRY_AUTO_STRAIGHTEN,
        "builtin.geometry.auto_straighten"
    );
    assert_eq!(cmd::GEOMETRY_RESET, "builtin.geometry.reset");
    assert_eq!(cmd::MASK_ADD_LINEAR, "builtin.mask.add_linear");
    assert_eq!(cmd::MASK_ADD_RADIAL, "builtin.mask.add_radial");
    assert_eq!(cmd::MASK_REMOVE_SELECTED, "builtin.mask.remove_selected");
}

#[test]
fn andere_taste_nichts() {
    for m in alle_mods() {
        assert_eq!(key_action(&druck(EdKey::Other, m), &frei()), None);
    }
}

// ----- N4: Taste R und Esc-Stufe 4 (Spec N4 „Tastenbelegung“) -----

#[test]
fn r_schaltet_crop() {
    assert_eq!(
        key_action(&plain(EdKey::R), &frei()),
        Some(cmd::GEOMETRY_CROP_TOGGLE)
    );
    // Nur ohne Modifikator: Strg/Umschalt/Alt+R loesen nichts aus.
    for m in alle_mods().into_iter().filter(|m| *m != Mods::default()) {
        assert_eq!(key_action(&druck(EdKey::R, m), &frei()), None, "{m:?}");
    }
    // Einzeltaste: abschaltbar und bei Regler-Fokus gesperrt (Sperrregel 4).
    let aus = KeyContext {
        single_keys_enabled: false,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::R), &aus), None);
    let regler = KeyContext {
        slider_focused: true,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::R), &regler), None);
    // Ein Umschalter feuert nicht bei Tastenwiederholung, Loslassen tut nichts.
    assert_eq!(
        key_action(&wiederholt(EdKey::R, Mods::default()), &frei()),
        None
    );
    assert_eq!(key_action(&los(EdKey::R, Mods::default()), &frei()), None);
}

#[test]
fn r_nicht_bei_texteingabe() {
    let c = KeyContext {
        text_input: true,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::R), &c), None);
    for c in [
        KeyContext {
            modal_open: true,
            ..frei()
        },
        KeyContext {
            popup_open: true,
            ..frei()
        },
    ] {
        assert_eq!(key_action(&plain(EdKey::R), &c), None, "{c:?}");
    }
}

#[test]
fn r_nicht_ohne_bearbeitbares_bild() {
    assert_eq!(key_action(&plain(EdKey::R), &leer()), None);
    let he = KeyContext {
        editable: false,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::R), &he), None);
    // Viewport-Fokus ist kein Tor.
    let ohne_fokus = KeyContext {
        viewport_focused: false,
        ..frei()
    };
    assert_eq!(
        key_action(&plain(EdKey::R), &ohne_fokus),
        Some(cmd::GEOMETRY_CROP_TOGGLE)
    );
}

#[test]
fn r_nicht_reserviert() {
    assert!(
        RESERVED.iter().all(|(_, c, _)| c.key != EdKey::R),
        "R steht noch in RESERVED"
    );
    assert!(RESERVED.iter().all(|(_, _, grund)| !grund.contains("N4")));
    let r: Vec<_> = BINDINGS
        .iter()
        .filter(|b| b.chord == Chord::plain(EdKey::R))
        .collect();
    assert_eq!(r.len(), 1);
    let b = r[0];
    assert_eq!(b.command, cmd::GEOMETRY_CROP_TOGGLE);
    assert_eq!(b.trigger, Trigger::PressNoRepeat);
    assert_eq!(b.gate.need, Need::Editable);
    assert!(b.gate.single_key);
}

/// N3/N4-Teil des Esc-Stapels (popup, modal, picker, crop); N7 erweitert
/// die Eingabe (`EscInput`), die alten Stufen bleiben in dieser Reihenfolge.
fn esc_alt(popup: bool, modal: bool, picker: bool, crop: bool) -> EscStep {
    escape_step(&EscInput {
        popup_open: popup,
        modal_open: modal,
        picker_active: picker,
        crop_mode: crop,
        ..EscInput::default()
    })
}

#[test]
fn esc_reihenfolge_mit_crop() {
    // Pipette und Crop: erst die Pipette, beim naechsten Druck der Crop-Modus.
    assert_eq!(esc_alt(false, false, true, true), EscStep::EndPicker);
    assert_eq!(esc_alt(false, false, false, true), EscStep::LeaveCrop);
    assert_eq!(esc_alt(false, false, false, false), EscStep::Nothing);
    // Dialog und Popup gehen dem Crop-Modus vor.
    assert_eq!(esc_alt(false, true, false, true), EscStep::CloseModal);
    assert_eq!(esc_alt(true, false, false, true), EscStep::ClosePopup);
}

#[test]
fn hilfe_zeigt_r() {
    let tabelle = shortcut_table(Scope::Editor);
    let zeile = tabelle
        .iter()
        .find(|r| r.command == cmd::GEOMETRY_CROP_TOGGLE)
        .expect("Zeile fuer Beschneiden fehlt");
    assert_eq!(zeile.keys, "R");
    assert!(zeile.condition.contains("Einzeltaste"), "{zeile:?}");
}

// ----- N6: Scopes Editor/Bibliothek (Spec N6 „Tastenbelegung“, Plan Task 11) -----

#[test]
fn bibliothek_tasten() {
    let c = bib();
    let erwartet: [(KeyEvent, &str); 24] = [
        (plain(EdKey::Num0), cmd::LIBRARY_RATE_0),
        (plain(EdKey::Num1), cmd::LIBRARY_RATE_1),
        (plain(EdKey::Num2), cmd::LIBRARY_RATE_2),
        (plain(EdKey::Num3), cmd::LIBRARY_RATE_3),
        (plain(EdKey::Num4), cmd::LIBRARY_RATE_4),
        (plain(EdKey::Num5), cmd::LIBRARY_RATE_5),
        (plain(EdKey::Num6), cmd::LIBRARY_LABEL_RED),
        (plain(EdKey::Num7), cmd::LIBRARY_LABEL_YELLOW),
        (plain(EdKey::Num8), cmd::LIBRARY_LABEL_GREEN),
        (plain(EdKey::Num9), cmd::LIBRARY_LABEL_BLUE),
        (plain(EdKey::P), cmd::LIBRARY_FLAG_PICK),
        (plain(EdKey::X), cmd::LIBRARY_FLAG_REJECT),
        (plain(EdKey::U), cmd::LIBRARY_FLAG_NONE),
        (plain(EdKey::E), cmd::LIBRARY_OPEN_EDITOR),
        // N7: Enter oeffnet die Lupe (statt des Editors), C vergleicht.
        (plain(EdKey::Enter), cmd::LIBRARY_LOUPE_OPEN),
        (plain(EdKey::Space), cmd::LIBRARY_TOGGLE_SELECT),
        (strg(EdKey::A), cmd::LIBRARY_SELECT_ALL),
        (plain(EdKey::F5), cmd::LIBRARY_RESCAN),
        (
            druck(EdKey::I, mods(true, true, false)),
            cmd::IMPORT_ADD_FOLDER,
        ),
        (druck(EdKey::K, mods(true, true, false)), cmd::IMPORT_CARD),
        (plain(EdKey::Escape), cmd::ESCAPE),
        (umschalt(EdKey::Questionmark), cmd::HELP_SHORTCUTS),
        (plain(EdKey::F1), cmd::HELP_SHORTCUTS),
        (plain(EdKey::C), cmd::LIBRARY_COMPARE_OPEN),
    ];
    for (e, id) in erwartet {
        assert_eq!(key_action(&e, &c), Some(id), "{e:?}");
    }
    // Taste 3 setzt die Bewertung (kein Umschalten, das macht die App nie).
    assert_eq!(
        key_action(&plain(EdKey::Num3), &c),
        Some("builtin.library.rate_3")
    );
    // Web: key.toLowerCase(), Umschalt+P ist auch „Ausgewählt“; Umschalt+3
    // liefert im Web ein anderes Zeichen (§ bzw. #) und damit nichts.
    assert_eq!(
        key_action(&umschalt(EdKey::P), &c),
        Some(cmd::LIBRARY_FLAG_PICK)
    );
    assert_eq!(key_action(&umschalt(EdKey::Num3), &c), None);
    assert_eq!(key_action(&strg(EdKey::P), &c), None);
    assert_eq!(
        key_action(&druck(EdKey::Num3, mods(false, false, true)), &c),
        None
    );
    // Z gilt nur in der Lupe (N7), G nur im Editor.
    for k in [EdKey::Z, EdKey::G, EdKey::R, EdKey::Backslash, EdKey::Other] {
        assert_eq!(key_action(&plain(k), &c), None, "{k:?}");
    }
    // Editor-Befehle wirken in der Bibliothek nicht.
    for e in [
        strg(EdKey::Z),
        strg(EdKey::Num0),
        plain(EdKey::ArrowLeft),
        umschalt(EdKey::ArrowLeft),
        plain(EdKey::Plus),
    ] {
        assert_eq!(
            key_action(
                &e,
                &KeyContext {
                    view: Scope::Library,
                    ..frei()
                }
            ),
            None,
            "{e:?}"
        );
    }
    // Im Editor-Scope: 0 = alles zuruecksetzen, 3 nichts, G zur Bibliothek.
    assert_eq!(
        key_action(&plain(EdKey::Num0), &frei()),
        Some(cmd::EDIT_RESET_ALL)
    );
    assert_eq!(key_action(&plain(EdKey::Num3), &frei()), None);
    assert_eq!(
        key_action(&plain(EdKey::G), &frei()),
        Some(cmd::VIEW_LIBRARY)
    );
    assert_eq!(key_action(&plain(EdKey::Enter), &frei()), None);
    assert_eq!(key_action(&plain(EdKey::Space), &frei()), None);
    assert_eq!(key_action(&strg(EdKey::A), &frei()), None);
    assert_eq!(key_action(&plain(EdKey::F5), &frei()), None);
    // Strg+O gilt in beiden Ansichten.
    assert_eq!(key_action(&strg(EdKey::O), &c), Some(cmd::FILE_OPEN));
}

#[test]
fn bibliothek_wirkung_wie_library_key_action() {
    // Jede Einzeltaste der Bibliothek liefert nur dann eine ID, wenn die
    // vektorgepruefte Zuordnung dieselbe Wirkung meldet.
    let c = bib();
    for b in BINDINGS
        .iter()
        .filter(|b| b.scopes.contains(ScopeSet::LIBRARY) && b.gate.single_key)
    {
        let e = ereignis_fuer(b.chord, b.trigger);
        assert_eq!(key_action(&e, &c), Some(b.command), "{:?}", b.chord);
        let key = match b.chord.key {
            EdKey::Enter => "Enter".to_string(),
            k => k.label_de().to_lowercase(),
        };
        let wirkung = library_key_action(&KeyInput {
            key: &key,
            alt: false,
            ctrl: false,
            meta: false,
        })
        .unwrap_or_else(|| panic!("{key}: library_key_action ohne Wirkung"));
        // N7: Vergleich ist belegt, Zoom gilt nur in der Lupe.
        assert!(
            !matches!(wirkung, LibraryKeyAction::Zoom),
            "{key}: Zoom in der Bibliothek"
        );
    }
}

/// Builder-Ruling 1 (N7): Enter oeffnet die Lupe auch bei ausgeschalteten
/// Einzeltasten (N6 `enter_durch_sperre` sperrte es).
#[test]
fn enter_immer_auch_ohne_einzeltasten() {
    let aus = KeyContext {
        single_keys_enabled: false,
        ..bib()
    };
    assert_eq!(
        key_action(&plain(EdKey::Enter), &aus),
        Some(cmd::LIBRARY_LOUPE_OPEN)
    );
    for k in [EdKey::E, EdKey::Num3, EdKey::P, EdKey::Num6, EdKey::C] {
        assert_eq!(key_action(&plain(k), &aus), None, "{k:?}");
    }
    assert_eq!(key_action(&umschalt(EdKey::Questionmark), &aus), None);
    for c in [
        KeyContext {
            popup_open: true,
            ..bib()
        },
        KeyContext {
            modal_open: true,
            ..bib()
        },
        KeyContext {
            text_input: true,
            ..bib()
        },
    ] {
        assert_eq!(key_action(&plain(EdKey::Enter), &c), None, "{c:?}");
    }
    // Regler, Knopf, Checkbox sperren nicht (`isTypingTarget`).
    let regler = KeyContext {
        slider_focused: true,
        ..bib()
    };
    assert_eq!(
        key_action(&plain(EdKey::Enter), &regler),
        Some(cmd::LIBRARY_LOUPE_OPEN)
    );
    // Leertaste ist wie im Web keine Einzeltaste (`onTileKey` vor `onImageKey`).
    assert_eq!(
        key_action(&plain(EdKey::Space), &aus),
        Some(cmd::LIBRARY_TOGGLE_SELECT)
    );
    // Kein Doppel-Oeffnen bei gehaltener Taste.
    assert_eq!(
        key_action(&wiederholt(EdKey::Enter, Mods::default()), &bib()),
        None
    );
    assert_eq!(
        key_action(&wiederholt(EdKey::Enter, Mods::default()), &aus),
        None
    );
}

#[test]
fn bibliothek_tasten_nur_mit_kachelfokus() {
    // Web `LibraryGrid.tsx:85`: `event.target !== event.currentTarget` -> return.
    // Leertaste/Enter auf Knopf, Checkbox oder Filter behalten ihre eigene
    // Wirkung, Ziffern auf einem anderen Widget bewerten kein Bild.
    let ohne = KeyContext {
        tile_focused: false,
        ..bib()
    };
    for k in [
        EdKey::Space,
        EdKey::Enter,
        EdKey::E,
        EdKey::Num0,
        EdKey::Num3,
        EdKey::Num6,
        EdKey::P,
        EdKey::X,
        EdKey::U,
        EdKey::C,
    ] {
        assert_eq!(key_action(&plain(k), &ohne), None, "{k:?}");
    }
    // Mit Kachelfokus der Befehl.
    assert_eq!(
        key_action(&plain(EdKey::Space), &bib()),
        Some(cmd::LIBRARY_TOGGLE_SELECT)
    );
    assert_eq!(
        key_action(&plain(EdKey::Enter), &bib()),
        Some(cmd::LIBRARY_LOUPE_OPEN)
    );
    assert_eq!(
        key_action(&plain(EdKey::Num3), &bib()),
        Some(cmd::LIBRARY_RATE_3)
    );
    assert_eq!(
        key_action(&plain(EdKey::P), &bib()),
        Some(cmd::LIBRARY_FLAG_PICK)
    );
    // Ohne Fokusbedingung (Spec-Tabelle): Esc, Strg+A, F5, Import, Hilfe.
    for (e, id) in [
        (plain(EdKey::Escape), cmd::ESCAPE),
        (strg(EdKey::A), cmd::LIBRARY_SELECT_ALL),
        (plain(EdKey::F5), cmd::LIBRARY_RESCAN),
        (
            druck(EdKey::I, mods(true, true, false)),
            cmd::IMPORT_ADD_FOLDER,
        ),
        (umschalt(EdKey::Questionmark), cmd::HELP_SHORTCUTS),
        (plain(EdKey::F1), cmd::HELP_SHORTCUTS),
    ] {
        assert_eq!(key_action(&e, &ohne), Some(id), "{e:?}");
    }
    // Die Hilfe-Bedingung dieser Zeilen nennt den Fokus.
    for b in BINDINGS.iter().filter(|b| b.gate.need == Need::TileFocused) {
        assert!(b.scopes.contains(ScopeSet::LIBRARY), "{:?}", b.chord);
        assert!(b.condition_de.contains("fokussiert"), "{:?}", b.chord);
    }
    let anzahl = BINDINGS
        .iter()
        .filter(|b| b.gate.need == Need::TileFocused)
        .count();
    // Leertaste, 0-9, P/X/U, E, Enter, C (N7).
    assert_eq!(anzahl, 17);
}

#[test]
fn strg_a_nicht_in_texteingabe() {
    let text = KeyContext {
        text_input: true,
        ..bib()
    };
    assert_eq!(key_action(&strg(EdKey::A), &text), None);
    let aus = KeyContext {
        single_keys_enabled: false,
        ..bib()
    };
    assert_eq!(
        key_action(&strg(EdKey::A), &aus),
        Some(cmd::LIBRARY_SELECT_ALL)
    );
    assert_eq!(key_action(&plain(EdKey::A), &bib()), None);
    assert_eq!(key_action(&strg(EdKey::A), &frei()), None);
}

#[test]
fn konfliktfrei_je_scope() {
    // Je Ansicht passt auf jede Taste mit jeden Modifikatoren hoechstens ein
    // Befehl (Druck-Zeilen), und kein reservierter Akkord ist belegt.
    for view in [Scope::Editor, Scope::Library] {
        for &key in EdKey::ALL {
            for m in alle_mods() {
                let befehle: BTreeSet<&str> = BINDINGS
                    .iter()
                    .filter(|b| b.trigger != Trigger::Release && gilt_in(b, view))
                    .filter(|b| b.matches(key, m))
                    .map(|b| b.command)
                    .collect();
                assert!(befehle.len() <= 1, "{view:?} {key:?} {m:?}: {befehle:?}");
            }
        }
    }
}

#[test]
fn hilfe_je_ansicht() {
    let bib_tab = shortcut_table(Scope::Library);
    let ed_tab = shortcut_table(Scope::Editor);
    let keys = |t: &[lumen_core::editor::keys::ShortcutRow]| -> Vec<String> {
        t.iter().map(|r| r.keys.clone()).collect()
    };
    let b = keys(&bib_tab);
    let e = keys(&ed_tab);
    for k in [
        "0\u{2013}5",
        "6\u{2013}9",
        "P",
        "X",
        "U",
        "E",
        "Enter",
        "C",
        "Esc",
        "Leertaste",
        "Strg+A",
        "F5",
    ] {
        assert!(b.iter().any(|x| x == k), "Bibliothek ohne {k}: {b:?}");
    }
    assert!(!b.iter().any(|x| x == "G"), "G in der Bibliothek: {b:?}");
    assert!(e.iter().any(|x| x == "G"), "G fehlt im Editor: {e:?}");
    assert!(e.iter().any(|x| x == "0"), "0 fehlt im Editor: {e:?}");
    assert!(!e.iter().any(|x| x.contains('\u{2013}')), "{e:?}");
    // Familienzeile: Befehl = erstes Mitglied, Familie bekannt.
    let r = bib_tab.iter().find(|r| r.keys == "0\u{2013}5").unwrap();
    assert_eq!(r.command, cmd::LIBRARY_RATE_0);
    assert_eq!(help_family(r.command).unwrap().len(), 6);
    assert_eq!(help_family(cmd::LIBRARY_LABEL_BLUE).unwrap().len(), 4);
    assert_eq!(help_family(cmd::LIBRARY_FLAG_PICK), None);
    // Esc: je Ansicht eigene Bedingung.
    let esc_b = bib_tab.iter().find(|r| r.command == cmd::ESCAPE).unwrap();
    let esc_e = ed_tab.iter().find(|r| r.command == cmd::ESCAPE).unwrap();
    assert_eq!(esc_b.keys, "Esc");
    assert_eq!(esc_e.keys, "Esc");
    assert_ne!(esc_b.condition, esc_e.condition);
    // Hilfe ist in beiden Ansichten erreichbar.
    assert!(bib_tab.iter().any(|r| r.command == cmd::HELP_SHORTCUTS));
    assert!(ed_tab.iter().any(|r| r.command == cmd::HELP_SHORTCUTS));
}

#[test]
fn tabelle_vollstaendig_bibliothek() {
    let mut moeglich = BTreeSet::new();
    for &key in EdKey::ALL {
        for m in alle_mods() {
            for e in [druck(key, m), wiederholt(key, m), los(key, m)] {
                if let Some(c) = key_action(&e, &bib()) {
                    moeglich.insert(c);
                }
            }
        }
    }
    let tabelle = shortcut_table(Scope::Library);
    for c in &moeglich {
        let schluessel = help_family(c).map_or(*c, |f| f[0]);
        assert!(
            tabelle.iter().any(|r| r.command == schluessel) || *c == cmd::VIEW_BYPASS_OFF,
            "{c} fehlt in der Bibliotheks-Hilfe"
        );
    }
    for c in [
        cmd::LIBRARY_TOGGLE_SELECT,
        cmd::LIBRARY_RATE_0,
        cmd::LIBRARY_RATE_5,
        cmd::LIBRARY_LABEL_RED,
        cmd::LIBRARY_LABEL_BLUE,
        cmd::LIBRARY_FLAG_PICK,
        cmd::LIBRARY_FLAG_REJECT,
        cmd::LIBRARY_FLAG_NONE,
        cmd::LIBRARY_OPEN_EDITOR,
        cmd::LIBRARY_LOUPE_OPEN,
        cmd::LIBRARY_COMPARE_OPEN,
        cmd::LIBRARY_SELECT_ALL,
        cmd::LIBRARY_RESCAN,
        cmd::IMPORT_ADD_FOLDER,
        cmd::IMPORT_CARD,
        cmd::ESCAPE,
        cmd::HELP_SHORTCUTS,
    ] {
        assert!(moeglich.contains(c), "{c} ueber keine Taste erreichbar");
    }
}

#[test]
fn enter_ist_lupe() {
    // Die vektorgepruefte Zuordnung bleibt (Enter = Lupe); N6 bildete sie
    // auf den Editor ab (Ruling 12, A21), N7 oeffnet die Lupe.
    let enter = KeyInput {
        key: "Enter",
        alt: false,
        ctrl: false,
        meta: false,
    };
    assert_eq!(library_key_action(&enter), Some(LibraryKeyAction::Loupe));
    assert_eq!(
        key_action(&plain(EdKey::Enter), &bib()),
        Some(cmd::LIBRARY_LOUPE_OPEN)
    );
}

#[test]
fn esc_ohne_fokusbedingung() {
    for c in [
        bib(),
        KeyContext {
            slider_focused: true,
            ..bib()
        },
        KeyContext {
            viewport_focused: true,
            has_image: true,
            ..bib()
        },
        KeyContext {
            popup_open: true,
            ..bib()
        },
        KeyContext {
            modal_open: true,
            ..bib()
        },
        KeyContext {
            single_keys_enabled: false,
            ..bib()
        },
    ] {
        assert_eq!(
            key_action(&plain(EdKey::Escape), &c),
            Some(cmd::ESCAPE),
            "{c:?}"
        );
    }
}

#[test]
fn reserviert_je_scope() {
    // N7 Task 12: P ist im Editor echte Belegung (Preset-Dialog), nichts
    // mehr reserviert; in der Bibliothek „Ausgewählt“.
    assert!(RESERVED.is_empty());
    assert_eq!(
        key_action(&plain(EdKey::P), &frei()),
        Some(cmd::PRESETS_OPEN)
    );
    assert_eq!(
        key_action(&wiederholt(EdKey::P, Mods::default()), &frei()),
        None,
        "ohne Wiederholung"
    );
    let ohne_bild = KeyContext {
        has_image: false,
        editable: false,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::P), &ohne_bild), None);
    let aus = KeyContext {
        single_keys_enabled: false,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::P), &aus), None, "Einzeltaste");
    let tippen = KeyContext {
        text_input: true,
        ..frei()
    };
    assert_eq!(key_action(&plain(EdKey::P), &tippen), None);
    assert_eq!(
        key_action(&plain(EdKey::P), &bib()),
        Some(cmd::LIBRARY_FLAG_PICK)
    );
    // Web `e.key.toLowerCase() === "p" && plain` (`useKeyboardShortcuts.ts:108`):
    // Umschalt bzw. Feststelltaste egal, Strg/Alt nicht.
    assert_eq!(
        key_action(&umschalt(EdKey::P), &frei()),
        Some(cmd::PRESETS_OPEN),
        "Umschalt+P"
    );
    assert_eq!(key_action(&strg(EdKey::P), &frei()), None, "Strg+P");
    assert_eq!(
        key_action(&druck(EdKey::P, mods(false, false, true)), &frei()),
        None,
        "Alt+P"
    );
    assert_eq!(
        key_action(&druck(EdKey::P, mods(true, true, false)), &frei()),
        None,
        "Strg+Umschalt+P"
    );
    let b = BINDINGS
        .iter()
        .find(|b| b.command == cmd::PRESETS_OPEN)
        .expect("Bindung P");
    assert_eq!(b.scopes, ScopeSet::EDITOR);
    assert!(b.shift_any, "P im Editor ignoriert Umschalt");
    assert_eq!(b.gate.need, Need::HasImage);
    assert!(b.gate.single_key);
    assert_eq!(b.condition_de, "Preset-Dialog ein/aus");
    for &(scope, chord, _) in RESERVED {
        for view in [Scope::Editor, Scope::Library] {
            if scope != Scope::Global && scope != view {
                continue;
            }
            assert!(
                BINDINGS
                    .iter()
                    .filter(|b| gilt_in(b, view))
                    .all(|b| !b.matches(chord.key, chord.mods)),
                "{chord:?} ist in {view:?} reserviert, steht aber in BINDINGS"
            );
            let c = KeyContext { view, ..frei() };
            assert_eq!(
                key_action(&druck(chord.key, chord.mods), &c),
                None,
                "{view:?} {chord:?}"
            );
        }
    }
}

#[test]
fn befehls_ids_n6() {
    assert_eq!(cmd::LIBRARY_TOGGLE_SELECT, "builtin.library.toggle_select");
    assert_eq!(cmd::LIBRARY_RATE_0, "builtin.library.rate_0");
    assert_eq!(cmd::LIBRARY_RATE_5, "builtin.library.rate_5");
    assert_eq!(cmd::LIBRARY_LABEL_RED, "builtin.library.label_red");
    assert_eq!(cmd::LIBRARY_LABEL_YELLOW, "builtin.library.label_yellow");
    assert_eq!(cmd::LIBRARY_LABEL_GREEN, "builtin.library.label_green");
    assert_eq!(cmd::LIBRARY_LABEL_BLUE, "builtin.library.label_blue");
    assert_eq!(cmd::LIBRARY_FLAG_PICK, "builtin.library.flag_pick");
    assert_eq!(cmd::LIBRARY_FLAG_REJECT, "builtin.library.flag_reject");
    assert_eq!(cmd::LIBRARY_FLAG_NONE, "builtin.library.flag_none");
    assert_eq!(cmd::LIBRARY_OPEN_EDITOR, "builtin.library.open_editor");
    assert_eq!(cmd::LIBRARY_SELECT_ALL, "builtin.library.select_all");
    assert_eq!(cmd::LIBRARY_RESCAN, "builtin.library.rescan");
    assert_eq!(
        cmd::LIBRARY_REMOVE_SELECTED,
        "builtin.library.remove_selected"
    );
    assert_eq!(
        cmd::LIBRARY_REBUILD_THUMBS,
        "builtin.library.rebuild_thumbs"
    );
    assert_eq!(
        cmd::LIBRARY_TOGGLE_XMP_WRITE,
        "builtin.library.toggle_xmp_write"
    );
    assert_eq!(cmd::IMPORT_ADD_FOLDER, "builtin.import.add_folder");
    assert_eq!(cmd::IMPORT_CARD, "builtin.import.card");
    assert_eq!(cmd::VIEW_LIBRARY, "builtin.view.library");
    assert_eq!(cmd::VIEW_EDITOR, "builtin.view.editor");
    assert_eq!(cmd::VIEW_MARKETPLACE, "builtin.view.marketplace");
    assert_eq!(cmd::ACCOUNT_LOGIN, "builtin.account.login");
    assert_eq!(cmd::ACCOUNT_LOGOUT, "builtin.account.logout");
    assert_eq!(cmd::FILE_EXPORT, "builtin.file.export");
    assert_eq!(cmd::ESCAPE, "builtin.escape");
    assert_eq!(
        cmd::LIBRARY_RATE,
        [
            "builtin.library.rate_0",
            "builtin.library.rate_1",
            "builtin.library.rate_2",
            "builtin.library.rate_3",
            "builtin.library.rate_4",
            "builtin.library.rate_5",
        ]
    );
}

#[test]
fn kontext_standard_ist_editor() {
    assert_eq!(KeyContext::default().view, Scope::Editor);
    assert_eq!(Scope::default(), Scope::Editor);
}

#[test]
fn strg_e_exportiert_in_beiden_ansichten() {
    // N8: Strg+E ist echte Belegung (frueher `RESERVED`), Scope Global.
    assert!(RESERVED.iter().all(|(_, c, _)| *c != Chord::ctrl(EdKey::E)));
    let b = BINDINGS
        .iter()
        .find(|b| b.command == cmd::FILE_EXPORT)
        .expect("Strg+E fehlt in BINDINGS");
    assert_eq!(b.scopes, ScopeSet::GLOBAL);
    assert_eq!(b.chord, Chord::ctrl(EdKey::E));
    assert_eq!(key_action(&strg(EdKey::E), &frei()), Some(cmd::FILE_EXPORT));
    assert_eq!(key_action(&strg(EdKey::E), &bib()), Some(cmd::FILE_EXPORT));
    // Dialog offen: gesperrt wie jede Taste ausser Esc.
    let modal = KeyContext {
        modal_open: true,
        ..frei()
    };
    assert_eq!(key_action(&strg(EdKey::E), &modal), None);
    // Hilfe zeigt Strg+E in beiden Ansichten.
    for view in [Scope::Editor, Scope::Library] {
        assert!(
            shortcut_table(view)
                .iter()
                .any(|r| r.command == cmd::FILE_EXPORT && r.keys == "Strg+E"),
            "{view:?}"
        );
    }
}
