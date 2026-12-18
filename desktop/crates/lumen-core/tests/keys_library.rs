//! N7 Task 8: Tastentabelle mit Scope `Loupe`/`Compare`, Umschalt-Regel,
//! Sperren, Esc-Stapel (Ruling 17) und Bibliotheks-Hilfe (Spec „lumen-core
//! im Detail“, „Tastenbelegung (neu in N7)“, „Hilfe-Dialog“).
//!
//! `library_key_action` (N1, vektorgeprueft) ist hier das Orakel: die
//! DOM-Taste baut eine feste Tabelle fuer das deutsche Layout.

use std::collections::BTreeSet;

use lumen_core::editor::keys::{
    BINDINGS, EdKey, EscInput, EscStep, HELP_EXCEPTIONS, KeyContext, KeyEvent, LIBRARY_HELP_WEB,
    Mods, Overlay, RESERVED, Scope, ScopeSet, ShortcutRow, Trigger, cmd, compare_help_rows,
    escape_step, key_action, library_help_rows,
};
use lumen_core::library::keys::{KeyInput, LibraryKeyAction, library_key_action};
use lumen_core::library::meta::{ColorLabel, GridKey, ImageFlag, next_grid_index};

// ----- Helfer -----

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

fn plain(key: EdKey) -> KeyEvent {
    druck(key, Mods::default())
}

fn umschalt(key: EdKey) -> KeyEvent {
    druck(key, mods(false, true, false))
}

/// Bibliothek, Kachel fokussiert, keine Sperre.
fn bib() -> KeyContext {
    KeyContext {
        single_keys_enabled: true,
        tile_focused: true,
        view: Scope::Library,
        ..KeyContext::default()
    }
}

/// Lupe offen (aus der Bibliothek), keine Sperre. Der Kachelfokus liegt
/// hinter dem Dialog und zaehlt nicht.
fn lupe() -> KeyContext {
    KeyContext {
        tile_focused: false,
        overlay: Overlay::Loupe { zoomed: false },
        ..bib()
    }
}

fn vergleich() -> KeyContext {
    KeyContext {
        tile_focused: false,
        overlay: Overlay::Compare,
        ..bib()
    }
}

fn dialog() -> KeyContext {
    KeyContext {
        overlay: Overlay::Dialog,
        ..bib()
    }
}

fn editor() -> KeyContext {
    KeyContext {
        single_keys_enabled: true,
        has_image: true,
        editable: true,
        viewport_focused: true,
        ..KeyContext::default()
    }
}

/// Modifikator-Varianten des Orakels.
#[derive(Clone, Copy, Debug)]
enum Variante {
    Ohne,
    Umschalt,
    Feststell,
    Strg,
    Alt,
    StrgAlt,
}

const VARIANTEN: [Variante; 6] = [
    Variante::Ohne,
    Variante::Umschalt,
    Variante::Feststell,
    Variante::Strg,
    Variante::Alt,
    Variante::StrgAlt,
];

impl Variante {
    /// Modifikatoren aus egui (die Feststelltaste setzt kein Umschalt).
    fn mods(self) -> Mods {
        match self {
            Variante::Ohne | Variante::Feststell => mods(false, false, false),
            Variante::Umschalt => mods(false, true, false),
            Variante::Strg => mods(true, false, false),
            Variante::Alt => mods(false, false, true),
            Variante::StrgAlt => mods(true, false, true),
        }
    }

    fn gross(self) -> bool {
        matches!(self, Variante::Umschalt | Variante::Feststell)
    }
}

/// DOM-`key` des deutschen Layouts fuer eine Taste (feste Tabelle).
fn dom_taste(key: EdKey, v: Variante) -> String {
    let buchstabe = |c: char| {
        if v.gross() {
            c.to_ascii_uppercase().to_string()
        } else {
            c.to_string()
        }
    };
    // Umschalt+Ziffer liefert im deutschen Layout ein Zeichen (Web: kein Kuerzel).
    let ziffer = |d: char, mit_umschalt: &str| {
        if matches!(v, Variante::Umschalt) {
            mit_umschalt.to_owned()
        } else {
            d.to_string()
        }
    };
    match key {
        EdKey::Num0 => ziffer('0', "="),
        EdKey::Num1 => ziffer('1', "!"),
        EdKey::Num2 => ziffer('2', "\""),
        EdKey::Num3 => ziffer('3', "§"),
        EdKey::Num4 => ziffer('4', "$"),
        EdKey::Num5 => ziffer('5', "%"),
        EdKey::Num6 => ziffer('6', "&"),
        EdKey::Num7 => ziffer('7', "/"),
        EdKey::Num8 => ziffer('8', "("),
        EdKey::Num9 => ziffer('9', ")"),
        EdKey::O => buchstabe('o'),
        EdKey::Z => buchstabe('z'),
        EdKey::Y => buchstabe('y'),
        EdKey::R => buchstabe('r'),
        EdKey::P => buchstabe('p'),
        EdKey::E => buchstabe('e'),
        EdKey::G => buchstabe('g'),
        EdKey::X => buchstabe('x'),
        EdKey::U => buchstabe('u'),
        EdKey::I => buchstabe('i'),
        EdKey::K => buchstabe('k'),
        EdKey::A => buchstabe('a'),
        EdKey::C => buchstabe('c'),
        EdKey::S => buchstabe('s'),
        // egui meldet `Questionmark` nur fuer das Zeichen „?“ (deutsch:
        // Umschalt+ß).
        EdKey::Questionmark => "?".to_owned(),
        EdKey::Enter => "Enter".to_owned(),
        EdKey::Space => " ".to_owned(),
        EdKey::Escape => "Escape".to_owned(),
        EdKey::Backslash => "\\".to_owned(),
        EdKey::Plus => "+".to_owned(),
        EdKey::Equals => "=".to_owned(),
        EdKey::Minus => "-".to_owned(),
        EdKey::ArrowLeft => "ArrowLeft".to_owned(),
        EdKey::ArrowRight => "ArrowRight".to_owned(),
        EdKey::ArrowUp => "ArrowUp".to_owned(),
        EdKey::ArrowDown => "ArrowDown".to_owned(),
        EdKey::Home => "Home".to_owned(),
        EdKey::End => "End".to_owned(),
        EdKey::F1 => "F1".to_owned(),
        EdKey::F5 => "F5".to_owned(),
        EdKey::Other => "Unidentified".to_owned(),
    }
}

/// Befehl zur Web-Wirkung im Scope `Library` (`Z` tut dort nichts,
/// Sperrregel 6).
fn web_befehl(a: LibraryKeyAction) -> Option<&'static str> {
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
        LibraryKeyAction::Loupe => Some(cmd::LIBRARY_LOUPE_OPEN),
        LibraryKeyAction::Editor => Some(cmd::LIBRARY_OPEN_EDITOR),
        LibraryKeyAction::Compare => Some(cmd::LIBRARY_COMPARE_OPEN),
        LibraryKeyAction::Zoom => None,
        LibraryKeyAction::Help => Some(cmd::HELP_SHORTCUTS),
    }
}

/// Alle Befehle, die eine Web-Einzeltaste meinen kann.
fn web_befehle() -> BTreeSet<&'static str> {
    let mut s: BTreeSet<&str> = cmd::LIBRARY_RATE.into_iter().collect();
    s.extend(cmd::LIBRARY_LABEL);
    s.extend([
        cmd::LIBRARY_FLAG_PICK,
        cmd::LIBRARY_FLAG_REJECT,
        cmd::LIBRARY_FLAG_NONE,
        cmd::LIBRARY_LOUPE_OPEN,
        cmd::LIBRARY_OPEN_EDITOR,
        cmd::LIBRARY_COMPARE_OPEN,
        cmd::HELP_SHORTCUTS,
    ]);
    s
}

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

/// Flaeche, in der eine Bindung gilt -> Tastenkontext dafuer.
fn kontext_fuer(s: Scope) -> KeyContext {
    match s {
        Scope::Global | Scope::Editor => editor(),
        Scope::Library => bib(),
        Scope::Loupe => lupe(),
        Scope::Compare => vergleich(),
    }
}

const FLAECHEN: [Scope; 4] = [Scope::Editor, Scope::Library, Scope::Loupe, Scope::Compare];

// ----- Orakel und Umschalt-Regel -----

#[test]
fn orakel_library_key_action() {
    let web = web_befehle();
    for &key in EdKey::ALL {
        // F1 ist eine Desktop-Zeile („? oder F1“), im Web kein Kuerzel.
        if key == EdKey::F1 {
            continue;
        }
        for v in VARIANTEN {
            let m = v.mods();
            let dom = dom_taste(key, v);
            let erwartet = library_key_action(&KeyInput {
                key: &dom,
                alt: m.alt,
                ctrl: m.ctrl,
                meta: false,
            })
            .and_then(web_befehl);
            // Nur Web-Befehle vergleichen (Strg+A, Leertaste, F5 … sind N6).
            let ist = key_action(&druck(key, m), &bib()).filter(|c| web.contains(c));
            assert_eq!(ist, erwartet, "{key:?} {v:?} (DOM {dom:?})");
        }
    }
}

#[test]
fn buchstaben_ignorieren_umschalt_ziffern_nicht() {
    for (k, c) in [
        (EdKey::P, cmd::LIBRARY_FLAG_PICK),
        (EdKey::X, cmd::LIBRARY_FLAG_REJECT),
        (EdKey::U, cmd::LIBRARY_FLAG_NONE),
        (EdKey::E, cmd::LIBRARY_OPEN_EDITOR),
        (EdKey::C, cmd::LIBRARY_COMPARE_OPEN),
        (EdKey::Enter, cmd::LIBRARY_LOUPE_OPEN),
    ] {
        assert_eq!(key_action(&plain(k), &bib()), Some(c), "{k:?}");
        assert_eq!(key_action(&umschalt(k), &bib()), Some(c), "Umschalt+{k:?}");
    }
    for (k, c) in [
        (EdKey::P, cmd::LIBRARY_FLAG_PICK),
        (EdKey::Z, cmd::LOUPE_ZOOM_TOGGLE),
        (EdKey::S, cmd::LOUPE_SHARPNESS_CYCLE),
        (EdKey::E, cmd::LIBRARY_OPEN_EDITOR),
    ] {
        assert_eq!(key_action(&umschalt(k), &lupe()), Some(c), "Lupe {k:?}");
    }
    assert_eq!(
        key_action(&umschalt(EdKey::S), &vergleich()),
        Some(cmd::LOUPE_SHARPNESS_CYCLE)
    );
    for k in [
        EdKey::Num0,
        EdKey::Num1,
        EdKey::Num2,
        EdKey::Num3,
        EdKey::Num4,
        EdKey::Num5,
        EdKey::Num6,
        EdKey::Num7,
        EdKey::Num8,
        EdKey::Num9,
    ] {
        assert!(key_action(&plain(k), &bib()).is_some(), "{k:?}");
        assert_eq!(key_action(&umschalt(k), &bib()), None, "Umschalt+{k:?}");
        assert_eq!(
            key_action(&umschalt(k), &lupe()),
            None,
            "Lupe Umschalt+{k:?}"
        );
    }
    // Die Umschalt-Freiheit gilt fuer die Bibliotheks-Buchstaben und im
    // Editor nur fuer P (Web `useKeyboardShortcuts.ts:108` schreibt klein):
    // Umschalt+G bleibt frei, R ist laut N4-Spec nur ohne Modifikator.
    assert_eq!(key_action(&umschalt(EdKey::G), &editor()), None);
    assert_eq!(key_action(&umschalt(EdKey::R), &editor()), None);
    let mit: Vec<_> = BINDINGS.iter().filter(|b| b.shift_any).collect();
    for b in &mit {
        assert!(!b.chord.mods.shift && !b.chord.mods.ctrl && !b.chord.mods.alt);
        assert!(!b.scopes.contains(ScopeSet::GLOBAL), "{:?}", b.chord);
        assert!(
            !b.scopes.contains(ScopeSet::EDITOR) || b.command == cmd::PRESETS_OPEN,
            "{:?}",
            b.chord
        );
        assert!(
            !matches!(
                b.chord.key,
                EdKey::Num0
                    | EdKey::Num1
                    | EdKey::Num2
                    | EdKey::Num3
                    | EdKey::Num4
                    | EdKey::Num5
                    | EdKey::Num6
                    | EdKey::Num7
                    | EdKey::Num8
                    | EdKey::Num9
            ),
            "Ziffer mit shift_any"
        );
    }
}

#[test]
fn altgr_sperrt() {
    // AltGr = Strg+Alt (Windows): keine Einzeltaste, in keiner Flaeche.
    let altgr = mods(true, false, true);
    for c in [bib(), lupe(), vergleich()] {
        for &key in EdKey::ALL {
            if key == EdKey::Escape {
                continue;
            }
            assert_eq!(key_action(&druck(key, altgr), &c), None, "{key:?} {c:?}");
        }
    }
}

// ----- Lupe und Vergleich -----

#[test]
fn lupe_pfeile_immer() {
    let aus = KeyContext {
        single_keys_enabled: false,
        ..lupe()
    };
    for c in [lupe(), aus] {
        assert_eq!(
            key_action(&plain(EdKey::ArrowLeft), &c),
            Some(cmd::LOUPE_PREV)
        );
        assert_eq!(
            key_action(&plain(EdKey::ArrowRight), &c),
            Some(cmd::LOUPE_NEXT)
        );
        // Gehaltene Pfeile blaettern weiter.
        let halten = KeyEvent {
            repeat: true,
            ..plain(EdKey::ArrowRight)
        };
        assert_eq!(key_action(&halten, &c), Some(cmd::LOUPE_NEXT));
    }
    assert_eq!(key_action(&plain(EdKey::Num3), &aus), None);
    assert_eq!(
        key_action(&plain(EdKey::Num3), &lupe()),
        Some(cmd::LIBRARY_RATE_3)
    );
    // Zoom aendert nichts daran.
    let zoom = KeyContext {
        overlay: Overlay::Loupe { zoomed: true },
        ..aus
    };
    assert_eq!(
        key_action(&plain(EdKey::ArrowLeft), &zoom),
        Some(cmd::LOUPE_PREV)
    );
    // Web `Loupe.tsx:156-163` bricht nur bei Alt/Strg/Meta ab: Umschalt+Pfeil
    // blaettert wie der Pfeil, Strg+Pfeil und Alt+Pfeil tun nichts.
    for c in [lupe(), aus] {
        assert_eq!(
            key_action(&umschalt(EdKey::ArrowLeft), &c),
            Some(cmd::LOUPE_PREV)
        );
        assert_eq!(
            key_action(&umschalt(EdKey::ArrowRight), &c),
            Some(cmd::LOUPE_NEXT)
        );
        for m in [
            mods(true, false, false),
            mods(false, false, true),
            mods(true, true, false),
        ] {
            for k in [EdKey::ArrowLeft, EdKey::ArrowRight] {
                assert_eq!(key_action(&druck(k, m), &c), None, "{k:?} {m:?}");
            }
        }
    }
    // Hoch/runter, Pos1/Ende tun in der Lupe nichts.
    for k in [EdKey::ArrowUp, EdKey::ArrowDown, EdKey::Home, EdKey::End] {
        assert_eq!(key_action(&plain(k), &lupe()), None, "{k:?}");
    }
}

#[test]
fn lupe_enter_c_fragezeichen_nichts() {
    let c = lupe();
    for e in [
        plain(EdKey::Enter),
        plain(EdKey::C),
        umschalt(EdKey::Questionmark),
        plain(EdKey::Questionmark),
        // Global- und Bibliotheks-Bindungen ruhen in der Lupe.
        plain(EdKey::F1),
        plain(EdKey::F5),
        plain(EdKey::Space),
        druck(EdKey::A, mods(true, false, false)),
        druck(EdKey::O, mods(true, false, false)),
        druck(EdKey::E, mods(true, false, false)),
        druck(EdKey::I, mods(true, true, false)),
        plain(EdKey::G),
    ] {
        assert_eq!(key_action(&e, &c), None, "{e:?}");
    }
    // Die Einzeltasten der Lupe.
    for (e, id) in [
        (plain(EdKey::Num0), cmd::LIBRARY_RATE_0),
        (plain(EdKey::Num5), cmd::LIBRARY_RATE_5),
        (plain(EdKey::Num6), cmd::LIBRARY_LABEL_RED),
        (plain(EdKey::Num9), cmd::LIBRARY_LABEL_BLUE),
        (plain(EdKey::P), cmd::LIBRARY_FLAG_PICK),
        (plain(EdKey::X), cmd::LIBRARY_FLAG_REJECT),
        (plain(EdKey::U), cmd::LIBRARY_FLAG_NONE),
        (plain(EdKey::E), cmd::LIBRARY_OPEN_EDITOR),
        (plain(EdKey::Z), cmd::LOUPE_ZOOM_TOGGLE),
        (plain(EdKey::S), cmd::LOUPE_SHARPNESS_CYCLE),
        (plain(EdKey::Escape), cmd::ESCAPE),
    ] {
        assert_eq!(key_action(&e, &c), Some(id), "{e:?}");
    }
}

#[test]
fn lupe_z_nur_in_lupe() {
    assert_eq!(
        key_action(&plain(EdKey::Z), &lupe()),
        Some(cmd::LOUPE_ZOOM_TOGGLE)
    );
    assert_eq!(
        key_action(
            &plain(EdKey::Z),
            &KeyContext {
                overlay: Overlay::Loupe { zoomed: true },
                ..lupe()
            }
        ),
        Some(cmd::LOUPE_ZOOM_TOGGLE),
        "Z verlaesst den Zoom"
    );
    for c in [bib(), vergleich(), dialog(), editor()] {
        assert_eq!(key_action(&plain(EdKey::Z), &c), None, "{c:?}");
    }
    // Ohne Wiederholung: ein gehaltenes Z schaltet nur einmal.
    let halten = KeyEvent {
        repeat: true,
        ..plain(EdKey::Z)
    };
    assert_eq!(key_action(&halten, &lupe()), None);
}

#[test]
fn vergleich_nur_s_dialog_nichts() {
    for &key in EdKey::ALL {
        // Esc behandelt der Esc-Stapel.
        if key == EdKey::Escape {
            continue;
        }
        for m in alle_mods() {
            let e = druck(key, m);
            let ist = key_action(&e, &vergleich());
            let s = key == EdKey::S && !m.ctrl && !m.alt;
            if s {
                assert_eq!(ist, Some(cmd::LOUPE_SHARPNESS_CYCLE), "{e:?}");
            } else {
                assert_eq!(ist, None, "Vergleich {e:?}");
            }
            assert_eq!(key_action(&e, &dialog()), None, "Dialog {e:?}");
        }
    }
    assert_eq!(
        key_action(&plain(EdKey::Escape), &vergleich()),
        Some(cmd::ESCAPE)
    );
    assert_eq!(
        key_action(&plain(EdKey::Escape), &dialog()),
        Some(cmd::ESCAPE)
    );
}

#[test]
fn s_in_lupe_und_vergleich_gesperrt_wie_einzeltasten() {
    for basis in [lupe(), vergleich()] {
        assert_eq!(
            key_action(&plain(EdKey::S), &basis),
            Some(cmd::LOUPE_SHARPNESS_CYCLE)
        );
        for c in [
            KeyContext {
                single_keys_enabled: false,
                ..basis
            },
            KeyContext {
                text_input: true,
                ..basis
            },
            KeyContext {
                popup_open: true,
                ..basis
            },
            KeyContext {
                modal_open: true,
                ..basis
            },
        ] {
            assert_eq!(key_action(&plain(EdKey::S), &c), None, "{c:?}");
        }
    }
    // In Bibliothek und Editor ist S frei.
    assert_eq!(key_action(&plain(EdKey::S), &bib()), None);
    assert_eq!(key_action(&plain(EdKey::S), &editor()), None);
}

#[test]
fn typing_und_popup_sperren() {
    for basis in [bib(), lupe(), vergleich()] {
        let text = KeyContext {
            text_input: true,
            ..basis
        };
        let popup = KeyContext {
            popup_open: true,
            ..basis
        };
        for &key in EdKey::ALL {
            for m in alle_mods() {
                let e = druck(key, m);
                // Texteingabe sperrt alles, auch Enter, Pfeile und Esc.
                assert_eq!(key_action(&e, &text), None, "Text {e:?} {basis:?}");
                // Popup: nur Esc (schliesst das Popup).
                let p = key_action(&e, &popup);
                if key == EdKey::Escape {
                    assert_eq!(p, Some(cmd::ESCAPE));
                } else {
                    assert_eq!(p, None, "Popup {e:?} {basis:?}");
                }
            }
        }
    }
}

#[test]
fn konfliktfrei_je_scope() {
    for flaeche in FLAECHEN {
        for &key in EdKey::ALL {
            for m in alle_mods() {
                let befehle: BTreeSet<&str> = BINDINGS
                    .iter()
                    .filter(|b| b.trigger != Trigger::Release && b.applies_in(flaeche))
                    .filter(|b| b.matches(key, m))
                    .map(|b| b.command)
                    .collect();
                assert!(befehle.len() <= 1, "{flaeche:?} {key:?} {m:?}: {befehle:?}");
            }
        }
        // Reservierte Akkorde sind in ihrer Flaeche nicht belegt.
        for &(scope, chord, _) in RESERVED {
            if !ScopeSet::active_in(flaeche).contains(ScopeSet::of(scope)) {
                continue;
            }
            assert!(
                BINDINGS
                    .iter()
                    .filter(|b| b.applies_in(flaeche))
                    .all(|b| !b.matches(chord.key, chord.mods)),
                "{chord:?} in {flaeche:?} reserviert und belegt"
            );
        }
    }
    // Gleicher Akkord in verschiedenen Flaechen ist erlaubt (Spec).
    assert_eq!(
        key_action(&druck(EdKey::Z, mods(true, false, false)), &editor()),
        Some(cmd::EDIT_UNDO)
    );
    assert_eq!(
        key_action(&plain(EdKey::Num0), &editor()),
        Some(cmd::EDIT_RESET_ALL)
    );
    assert_eq!(
        key_action(&plain(EdKey::Num0), &bib()),
        Some(cmd::LIBRARY_RATE_0)
    );
    // Jede Druck-Bindung gilt in mindestens einer Flaeche und loest dort aus.
    for b in BINDINGS.iter().filter(|b| b.trigger != Trigger::Release) {
        let flaeche = *FLAECHEN
            .iter()
            .find(|s| b.applies_in(**s))
            .unwrap_or_else(|| panic!("{:?} gilt nirgends", b.chord));
        assert_eq!(
            key_action(&druck(b.chord.key, b.chord.mods), &kontext_fuer(flaeche)),
            Some(b.command),
            "{:?} in {flaeche:?}",
            b.chord
        );
    }
}

#[test]
fn scope_menge() {
    let lupe_und_vergleich = ScopeSet::LOUPE.union(ScopeSet::COMPARE);
    assert!(lupe_und_vergleich.contains(ScopeSet::LOUPE));
    assert!(lupe_und_vergleich.contains(ScopeSet::COMPARE));
    assert!(!lupe_und_vergleich.contains(ScopeSet::LIBRARY));
    assert!(!ScopeSet::LIBRARY.contains(lupe_und_vergleich));
    for s in [
        Scope::Global,
        Scope::Editor,
        Scope::Library,
        Scope::Loupe,
        Scope::Compare,
    ] {
        assert!(ScopeSet::of(s).contains(ScopeSet::of(s)));
    }
    // Global gilt in Editor und Bibliothek, nicht in Lupe und Vergleich
    // (Sperrregel 4/5: dort ruhen Global-Bindungen).
    assert!(ScopeSet::active_in(Scope::Editor).contains(ScopeSet::GLOBAL));
    assert!(ScopeSet::active_in(Scope::Library).contains(ScopeSet::GLOBAL));
    assert!(!ScopeSet::active_in(Scope::Loupe).contains(ScopeSet::GLOBAL));
    assert!(!ScopeSet::active_in(Scope::Compare).contains(ScopeSet::GLOBAL));
    // Genau eine Bindung mit Scope `Compare` ausser Esc: S.
    let nur_vergleich: Vec<_> = BINDINGS
        .iter()
        .filter(|b| b.scopes.contains(ScopeSet::COMPARE) && b.command != cmd::ESCAPE)
        .collect();
    assert_eq!(nur_vergleich.len(), 1);
    assert_eq!(nur_vergleich[0].command, cmd::LOUPE_SHARPNESS_CYCLE);
    assert_eq!(nur_vergleich[0].scopes, lupe_und_vergleich);
    // Der Tastenkontext kennt die Flaeche.
    assert_eq!(bib().surface(), Scope::Library);
    assert_eq!(lupe().surface(), Scope::Loupe);
    assert_eq!(vergleich().surface(), Scope::Compare);
    assert_eq!(dialog().surface(), Scope::Library);
    assert_eq!(editor().surface(), Scope::Editor);
    assert_eq!(KeyContext::default().overlay, Overlay::None);
}

// ----- Esc-Stapel (Ruling 17) -----

/// Wirkung einer Esc-Stufe auf den Zustand (was die App dann schliesst).
fn anwenden(e: &mut EscInput, s: EscStep) {
    match s {
        EscStep::ClosePopup => e.popup_open = false,
        EscStep::ClosePanel => e.panel_open = false,
        EscStep::LeaveZoom => e.overlay = Overlay::Loupe { zoomed: false },
        EscStep::CloseOverlay => e.overlay = Overlay::None,
        EscStep::CloseModal => e.modal_open = false,
        EscStep::EndPicker => e.picker_active = false,
        EscStep::LeaveCrop => e.crop_mode = false,
        EscStep::ClearSelection => e.selection_nonempty = false,
        EscStep::Nothing => {}
    }
}

/// Was offen ist, als Liste in der Schliess-Reihenfolge von Ruling 17
/// (Popup, Feld, Zoom, Ebene, Dialog, Pipette, Crop, Auswahl).
fn offen_ruling_17(e: &EscInput) -> Vec<EscStep> {
    let mut v = Vec::new();
    if e.popup_open {
        v.push(EscStep::ClosePopup);
    }
    if e.panel_open {
        v.push(EscStep::ClosePanel);
    }
    if e.overlay == (Overlay::Loupe { zoomed: true }) {
        v.push(EscStep::LeaveZoom);
    }
    if e.overlay != Overlay::None {
        v.push(EscStep::CloseOverlay);
    }
    if e.modal_open {
        v.push(EscStep::CloseModal);
    }
    if e.picker_active {
        v.push(EscStep::EndPicker);
    }
    if e.crop_mode {
        v.push(EscStep::LeaveCrop);
    }
    if e.selection_nonempty {
        v.push(EscStep::ClearSelection);
    }
    v
}

/// Verhalten statt Spiegel: je Zustand Esc druecken, bis nichts mehr
/// geschieht. Jeder Druck schliesst genau das Oberste (eine Wirkung je
/// Druck, verbraucht), die Folge ist die Ruling-17-Reihenfolge des Offenen,
/// danach `Nothing`.
#[test]
fn escape_reihenfolge() {
    let overlays = [
        Overlay::None,
        Overlay::Loupe { zoomed: false },
        Overlay::Loupe { zoomed: true },
        Overlay::Compare,
        Overlay::Dialog,
    ];
    let mut n = 0;
    let mut gesehen = BTreeSet::new();
    for bits in 0u8..64 {
        let b = |i: u8| bits & (1 << i) != 0;
        for overlay in overlays {
            let start = EscInput {
                popup_open: b(0),
                panel_open: b(1),
                overlay,
                modal_open: b(2),
                picker_active: b(3),
                crop_mode: b(4),
                selection_nonempty: b(5),
            };
            let mut e = start;
            let mut folge = Vec::new();
            loop {
                let s = escape_step(&e);
                if s == EscStep::Nothing {
                    break;
                }
                assert!(folge.len() < 9, "Esc endet nicht: {start:?}");
                gesehen.insert(format!("{s:?}"));
                folge.push(s);
                let vorher = e;
                anwenden(&mut e, s);
                assert_ne!(e, vorher, "Stufe {s:?} ohne Wirkung: {start:?}");
            }
            assert_eq!(folge, offen_ruling_17(&start), "{start:?}");
            assert_eq!(e, EscInput::default(), "alles zu: {start:?}");
            n += 1;
        }
    }
    gesehen.insert(format!("{:?}", escape_step(&EscInput::default())));
    assert_eq!(n, 320);
    assert_eq!(gesehen.len(), 9, "alle Stufen erreichbar: {gesehen:?}");
    // Beispiele aus der Spec: Lupe gezoomt mit Auswahl -> Zoom, Lupe,
    // Auswahl.
    let e = EscInput {
        overlay: Overlay::Loupe { zoomed: true },
        selection_nonempty: true,
        ..EscInput::default()
    };
    assert_eq!(
        offen_ruling_17(&e),
        [
            EscStep::LeaveZoom,
            EscStep::CloseOverlay,
            EscStep::ClearSelection
        ]
    );
    assert_eq!(escape_step(&e), EscStep::LeaveZoom);
}

// ----- Hilfe -----

/// Spec-Tabelle „Hilfe-Dialog“ (`ShortcutCheatsheet.tsx:24-40`) wortgleich.
const WEB: [(&str, &str); 13] = [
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

#[test]
fn hilfe_13_web_zeilen_vorn() {
    assert_eq!(LIBRARY_HELP_WEB, WEB);
    let rows = library_help_rows();
    assert!(rows.len() > 13);
    for (i, (r, (k, d))) in rows.iter().zip(WEB.iter()).enumerate() {
        assert_eq!(r.keys, *k, "Zeile {i}");
        assert_eq!(r.condition, *d, "Zeile {i}");
    }
    // Danach die Desktop-Zeilen der Ausnahmeliste, in ihrer Reihenfolge.
    let rest: Vec<&str> = rows[13..].iter().map(|r| r.keys.as_str()).collect();
    assert_eq!(rest, HELP_EXCEPTIONS);
    assert_eq!(
        HELP_EXCEPTIONS,
        [
            "? oder F1",
            "Strg+Umschalt+I",
            "Strg+Umschalt+K",
            "F5",
            "Strg+A",
            "Doppelklick"
        ]
    );
    let doppel = rows.last().unwrap();
    assert_eq!(doppel.condition, "Lupe öffnen");
    assert!(doppel.commands.is_empty(), "Doppelklick ist keine Taste");
    // Abschnitt „Vergleich“: nur die Zeile S.
    let v = compare_help_rows();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].keys, "S");
    assert_eq!(v[0].commands, vec![cmd::LOUPE_SHARPNESS_CYCLE]);
    assert!(!v[0].condition.is_empty());
}

#[test]
fn jede_bindung_genau_eine_hilfezeile() {
    let mut zeilen: Vec<ShortcutRow> = library_help_rows();
    zeilen.extend(compare_help_rows());
    let geprueft: Vec<_> = BINDINGS
        .iter()
        .filter(|b| {
            b.trigger != Trigger::Release
                && (b.scopes.contains(ScopeSet::LIBRARY) || b.scopes.contains(ScopeSet::LOUPE))
        })
        .collect();
    assert!(geprueft.len() >= 25, "{}", geprueft.len());
    for b in geprueft {
        let n = zeilen
            .iter()
            .filter(|r| r.commands.contains(&b.command))
            .count();
        assert_eq!(n, 1, "{} ({:?}) in {n} Hilfezeilen", b.command, b.chord);
    }
    // Jeder Befehl einer Hilfezeile hat eine Bindung (Bibliothek, Lupe
    // oder global fuer „? oder F1“), Zeilen ohne Befehl nur „← → ↑ ↓“
    // (N6-Navigation) und „Doppelklick“.
    for r in &zeilen {
        if r.commands.is_empty() {
            assert!(
                r.keys == "← → ↑ ↓" || r.keys == "Doppelklick",
                "{:?} ohne Befehl",
                r.keys
            );
        }
        for c in &r.commands {
            assert!(BINDINGS.iter().any(|b| b.command == *c), "{c} ohne Bindung");
        }
    }
    // Desktop-Zeilen: Tasten aus BINDINGS.
    let f = zeilen.iter().find(|r| r.keys == "? oder F1").unwrap();
    assert_eq!(f.commands, vec![cmd::HELP_SHORTCUTS]);
}

// ----- Ziffernblock -----

#[test]
fn ziffernblock_wie_hauptreihe() {
    // egui-winit liefert Ziffern des Ziffernblocks (mit NumLock) als
    // dieselbe logische Taste wie die Hauptreihe (Web `e.key`).
    let ziffern = [
        EdKey::Num0,
        EdKey::Num1,
        EdKey::Num2,
        EdKey::Num3,
        EdKey::Num4,
        EdKey::Num5,
        EdKey::Num6,
        EdKey::Num7,
        EdKey::Num8,
        EdKey::Num9,
    ];
    let erwartet: Vec<&str> = cmd::LIBRARY_RATE
        .into_iter()
        .chain(cmd::LIBRARY_LABEL)
        .collect();
    for c in [bib(), lupe()] {
        let ist: Vec<_> = ziffern
            .iter()
            .map(|k| key_action(&plain(*k), &c).unwrap_or("-"))
            .collect();
        assert_eq!(ist, erwartet, "{c:?}");
    }
}

#[test]
fn ziffernblock_ohne_numlock_wie_pfeile() {
    // Ohne NumLock meldet egui die Ziffernblock-Tasten als Pfeile bzw.
    // Pos1/Ende: sie wirken genau wie diese.
    assert_eq!(
        key_action(&plain(EdKey::ArrowLeft), &lupe()),
        Some(cmd::LOUPE_PREV)
    );
    assert_eq!(
        key_action(&plain(EdKey::ArrowRight), &lupe()),
        Some(cmd::LOUPE_NEXT)
    );
    // Im Raster sind Pfeile und Pos1/Ende Fokus-Tasten der N6-Flaeche (kein
    // Befehl); Pos1 fuehrt auf Index 0.
    for k in [EdKey::Home, EdKey::End, EdKey::ArrowLeft, EdKey::ArrowUp] {
        assert_eq!(key_action(&plain(k), &bib()), None, "{k:?}");
    }
    assert_eq!(EdKey::Home.grid_key(), Some(GridKey::Home));
    assert_eq!(EdKey::End.grid_key(), Some(GridKey::End));
    assert_eq!(EdKey::ArrowLeft.grid_key(), Some(GridKey::ArrowLeft));
    assert_eq!(EdKey::Num1.grid_key(), None);
    let g = EdKey::Home.grid_key().unwrap();
    assert_eq!(next_grid_index(7, g, 20, 5), Some(0));
    assert_eq!(EdKey::Home.label_de(), "Pos1");
    assert_eq!(EdKey::End.label_de(), "Ende");
}

#[test]
fn esc_in_globaler_ansicht() {
    // N9 Marketplace (Scope Global): Esc laeuft ueber den Esc-Stapel.
    let c = KeyContext {
        view: Scope::Global,
        ..KeyContext::default()
    };
    assert_eq!(key_action(&plain(EdKey::Escape), &c), Some(cmd::ESCAPE));
    // Andere Bibliotheks-/Editor-Tasten ruhen dort.
    assert_eq!(key_action(&plain(EdKey::Num1), &c), None);
}
