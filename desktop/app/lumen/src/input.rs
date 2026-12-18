//! Tasten vor egui (Spec „Tastenbelegung“, „Fokus und Pfeiltasten in egui“).
//!
//! `LumenApp::raw_input_hook` ruft `preprocess` mit dem Fokus des vorigen
//! Frames auf, bevor egui die Eingabe sieht. Die Zuordnung Taste -> Befehl
//! und die Sperrlogik kommen allein aus `lumen_core::editor::keys`
//! (`key_action`, `escape_step`, Builder-Ruling 15); hier steht nur,
//! welche Ereignisse egui danach noch bekommt:
//!
//! - ←/→ ohne Modifikator, die zu `builtin.nav.*` werden, fallen weg
//!   (Blaettern gewinnt bei fokussiertem Knopf oder Sektionskopf ueber das
//!   Fokuswandern von egui).
//! - Hat ein Overlay-Griff oder die Crop-Flaeche den Fokus (N4,
//!   `note_handle_focus`), gehoeren alle Pfeile (auch mit Umschalt) dem
//!   Widget: kein Befehl, das Ereignis bleibt fuer das Schubsen. Einzeltasten
//!   wie `R` sperrt der Griff nicht (Spec „Fokus und Pfeile“).
//! - Esc (Esc-Stapel, Builder-Ruling 17): Stufe 1 (Menue/Popup offen)
//!   bleibt bei egui, das es schliesst; jede andere Stufe (Feld, Zoom,
//!   Lupe/Vergleich/Dialog, Dialog, Pipette, Crop-Modus, Auswahl) wird
//!   `builtin.escape` und faellt weg; Esc ohne Wirkung faellt ebenfalls weg
//!   (egui loescht sonst den Fokus).
//! - Alle anderen Tasten bleiben in der Eingabe; ihr Befehl wird trotzdem
//!   ausgeloest (Fokus-Widgets verbrauchen ihre eigenen Tasten selbst, die
//!   Sperrregeln 4/5 sorgen dafuer, dass sich das nicht ueberschneidet).
//! - Fensterfokus verloren -> `builtin.view.bypass_off`.

use egui::{Event, Id, Key, Modifiers, RawInput};
use lumen_core::editor::keys::{
    EdKey, EscInput, EscStep, KeyContext, KeyEvent, Mods, Overlay, Scope, cmd, escape_step,
    key_action,
};

/// Zustand der App fuer die Tasten, je Frame aus `LumenApp` gebaut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppFlags {
    /// Hilfe, „Über Lumen“, Beenden-, Export- oder Bibliotheks-Dialog offen
    /// (N7: Lupe und Vergleich nicht, die stehen in `overlay`).
    pub modal_open: bool,
    /// Ebene ueber der Ansicht (N7): Lupe, Vergleich, Dialog.
    pub overlay: Overlay,
    /// Ein egui-Menue oder -Popup ist offen.
    pub popup_open: bool,
    pub picker_active: bool,
    /// Crop-Modus an (Esc-Stufe 4).
    pub crop_mode: bool,
    pub compare: bool,
    pub has_image: bool,
    pub editable: bool,
    pub viewport_focused: bool,
    pub single_keys_enabled: bool,
    /// Ein Overlay-Griff oder die Crop-Flaeche hat den Fokus (Pfeile
    /// gehoeren dem Widget).
    pub handle_focused: bool,
}

/// Ein Befehl aus einem Tastenereignis; `repeat` = gehaltene Taste
/// (Blaettern oeffnet dann verzoegert).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyCommand {
    pub command: &'static str,
    pub repeat: bool,
}

/// Logische egui-Taste -> Editor-Taste.
pub fn map_key(k: Key) -> EdKey {
    match k {
        Key::Escape => EdKey::Escape,
        Key::Backslash => EdKey::Backslash,
        Key::Num0 => EdKey::Num0,
        Key::Questionmark => EdKey::Questionmark,
        Key::Plus => EdKey::Plus,
        Key::Equals => EdKey::Equals,
        Key::Minus => EdKey::Minus,
        Key::ArrowLeft => EdKey::ArrowLeft,
        Key::ArrowRight => EdKey::ArrowRight,
        Key::ArrowUp => EdKey::ArrowUp,
        Key::ArrowDown => EdKey::ArrowDown,
        Key::F1 => EdKey::F1,
        Key::O => EdKey::O,
        Key::Z => EdKey::Z,
        Key::Y => EdKey::Y,
        Key::R => EdKey::R,
        Key::P => EdKey::P,
        Key::E => EdKey::E,
        // N6 (Bibliothek und `G` im Editor).
        Key::G => EdKey::G,
        Key::X => EdKey::X,
        Key::U => EdKey::U,
        Key::I => EdKey::I,
        Key::K => EdKey::K,
        Key::A => EdKey::A,
        Key::Num1 => EdKey::Num1,
        Key::Num2 => EdKey::Num2,
        Key::Num3 => EdKey::Num3,
        Key::Num4 => EdKey::Num4,
        Key::Num5 => EdKey::Num5,
        Key::Num6 => EdKey::Num6,
        Key::Num7 => EdKey::Num7,
        Key::Num8 => EdKey::Num8,
        Key::Num9 => EdKey::Num9,
        Key::F5 => EdKey::F5,
        Key::Enter => EdKey::Enter,
        Key::Space => EdKey::Space,
        // N7: Vergleich, Schaerfe; Pos1/Ende (auch Ziffernblock ohne NumLock).
        Key::C => EdKey::C,
        Key::S => EdKey::S,
        Key::Home => EdKey::Home,
        Key::End => EdKey::End,
        _ => EdKey::Other,
    }
}

/// egui-Modifikatoren -> Editor-Modifikatoren (Strg = `command` oder `ctrl`;
/// egui-winit setzt unter Linux und Windows beide).
pub fn mods_from(m: Modifiers) -> Mods {
    Mods {
        ctrl: m.command || m.ctrl,
        shift: m.shift,
        alt: m.alt,
    }
}

/// Schluessel des Regler-Merkers in den egui-Daten.
fn slider_focus_key() -> Id {
    Id::unique("lumen-slider-focus")
}

/// Merkt, dass `id` ein Regler, Kurvenpunkt oder Split-Balken
/// (`Role::Slider`) mit Fokus ist. Aufgerufen in `ui()` bei `has_focus`.
pub fn note_slider_focus(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.insert_temp(slider_focus_key(), id));
}

/// Hat ein Regler-artiges Widget (`note_slider_focus`) den Fokus noch? Im
/// `raw_input_hook` ist das der Fokus des vorigen Frames.
pub fn slider_focused(ctx: &egui::Context) -> bool {
    let Some(f) = ctx.memory(|m| m.focused()) else {
        return false;
    };
    ctx.data(|d| d.get_temp::<Id>(slider_focus_key())) == Some(f)
}

/// Schluessel des Griff-Merkers in den egui-Daten.
fn handle_focus_key() -> Id {
    Id::unique("lumen-handle-focus")
}

/// Merkt, dass `id` ein Overlay-Griff bzw. die Crop-Flaeche mit Fokus ist
/// (`Role::Group`, Pfeile schubsen). Aufgerufen in `ui()` bei `has_focus`.
pub fn note_handle_focus(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.insert_temp(handle_focus_key(), id));
}

/// Hat ein Overlay-Griff (`note_handle_focus`) den Fokus noch? Im
/// `raw_input_hook` ist das der Fokus des vorigen Frames.
pub fn handle_focused(ctx: &egui::Context) -> bool {
    let Some(f) = ctx.memory(|m| m.focused()) else {
        return false;
    };
    ctx.data(|d| d.get_temp::<Id>(handle_focus_key())) == Some(f)
}

/// Tasten-Kontext aus egui und App. Texteingabe = ein fokussiertes
/// `TextEdit` (nicht `egui_wants_keyboard_input`, das bei jedem
/// fokussierten Knopf wahr ist).
pub fn context_from(ctx: &egui::Context, app: &AppFlags) -> KeyContext {
    KeyContext {
        text_input: ctx.text_edit_focused(),
        modal_open: app.modal_open,
        popup_open: app.popup_open || egui::Popup::is_any_open(ctx),
        slider_focused: slider_focused(ctx),
        single_keys_enabled: app.single_keys_enabled,
        has_image: app.has_image,
        editable: app.editable,
        viewport_focused: app.viewport_focused,
        // Kachel-/Zeilenfokus (Plan N6 Task 14, `note_tile_focus`).
        tile_focused: crate::library::navigation::tile_focused(ctx),
        // Die App setzt die Ansicht (`MainView::scope`).
        view: Scope::Editor,
        overlay: app.overlay,
    }
}

/// Zeichen, das eine gedrueckte Taste ohne Ebenenwechsel tippt (`None` =
/// Taste ohne Text oder ohne Einzeltaste). Buchstaben ohne Gross-/
/// Kleinschreibung (Feststelltaste, Umschalt), siehe `fremdes_zeichen`.
fn eigener_text(k: Key) -> Option<&'static str> {
    match k {
        Key::Space => Some(" "),
        Key::Plus => Some("+"),
        Key::Minus => Some("-"),
        Key::Equals => Some("="),
        Key::Questionmark => Some("?"),
        Key::Backslash => Some("\\"),
        _ => {
            let n = k.name();
            (n.len() == 1 && n.chars().all(|c| c.is_ascii_alphanumeric())).then_some(n)
        }
    }
}

/// Je Ereignis: eine gedrueckte Taste, deren Text im selben Frame (egui-winit
/// schickt ihn direkt hinter `Event::Key`) nicht zur Taste passt. Das ist eine
/// AltGr-/Ebenen-Kombination wie AltGr+3 = „³“ oder AltGr+E = „€“: unter
/// Linux ist AltGr kein Alt (ISO_Level3_Shift), und egui-winit faellt fuer
/// Zeichen ohne egui-Taste auf die physische Taste zurueck. Solche Tasten
/// loesen keine Einzeltaste aus (Spec „Tasten: AltGr … keine Einzeltaste“,
/// Web `e.key`); egui bekommt sie unveraendert. Taste ohne folgenden Text
/// (Tests, Strg-Kombinationen) gilt als passend.
pub fn fremdes_zeichen(events: &[Event]) -> Vec<bool> {
    let mut out = vec![false; events.len()];
    for (i, e) in events.iter().enumerate() {
        let Event::Key {
            key, pressed: true, ..
        } = e
        else {
            continue;
        };
        let Some(Event::Text(t)) = events.get(i + 1) else {
            continue;
        };
        out[i] = match eigener_text(*key) {
            Some(eigen) => !t.eq_ignore_ascii_case(eigen),
            // Taste ohne eigenes Zeichen, die trotzdem Text tippt.
            None => map_key(*key) != EdKey::Other,
        };
    }
    out
}

/// Wie `preprocess`, mit Wiederholungs-Flag je Befehl; `esc` = Zustand des
/// Esc-Stapels (das Popup kommt aus `kc`), `handle_focused` = ein
/// Overlay-Griff hat den Fokus (Pfeile bleiben ohne Befehl bei egui).
pub fn preprocess_keys(
    raw: &mut RawInput,
    kc: &KeyContext,
    esc: &EscInput,
    handle_focused: bool,
) -> Vec<KeyCommand> {
    let esc = EscInput {
        popup_open: esc.popup_open || kc.popup_open,
        ..*esc
    };
    let mut out = Vec::new();
    let fremd = fremdes_zeichen(&raw.events);
    let mut i = 0;
    raw.events.retain(|e| {
        let fremd = fremd.get(i).copied().unwrap_or(false);
        i += 1;
        if fremd {
            return true;
        }
        match e {
            Event::WindowFocused(false) => {
                out.push(KeyCommand {
                    command: cmd::VIEW_BYPASS_OFF,
                    repeat: false,
                });
                true
            }
            Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } => {
                let ev = KeyEvent {
                    key: map_key(*key),
                    pressed: *pressed,
                    repeat: *repeat,
                    mods: mods_from(*modifiers),
                };
                if ev.key == EdKey::Other {
                    return true;
                }
                let pfeil = matches!(
                    ev.key,
                    EdKey::ArrowLeft | EdKey::ArrowRight | EdKey::ArrowUp | EdKey::ArrowDown
                );
                if handle_focused && pfeil && !ev.mods.ctrl && !ev.mods.alt {
                    return true;
                }
                let befehl = |command| KeyCommand {
                    command,
                    repeat: *repeat,
                };
                match key_action(&ev, kc) {
                    None => true,
                    Some(cmd::ESCAPE) => match escape_step(&esc) {
                        // egui schliesst das Menue selbst.
                        EscStep::ClosePopup => true,
                        // Ohne Wirkung: egui wuerde sonst den Fokus loeschen.
                        EscStep::Nothing => false,
                        // Jede andere Stufe verbraucht die Taste.
                        _ => {
                            out.push(befehl(cmd::ESCAPE));
                            false
                        }
                    },
                    Some(c @ (cmd::NAV_PREV | cmd::NAV_NEXT)) => {
                        out.push(befehl(c));
                        false
                    }
                    // Bibliotheks- und Lupen-Befehle verbrauchen die Taste (sonst
                    // klickt egui die fokussierte Kachel per Leertaste/Enter an
                    // bzw. wandert der Fokus mit den Pfeilen).
                    Some(c)
                        if c.starts_with("builtin.library.") || c.starts_with("builtin.loupe.") =>
                    {
                        out.push(befehl(c));
                        false
                    }
                    Some(c) => {
                        out.push(befehl(c));
                        true
                    }
                }
            }
            _ => true,
        }
    });
    out
}

/// Wertet die Tasten der Eingabe aus (vor egui) und liefert die Befehle in
/// Reihenfolge; entfernt ←/→-Blaettern und Esc-Stufen 2–4 aus `raw.events`.
pub fn preprocess(
    raw: &mut RawInput,
    kc: &KeyContext,
    picker_active: bool,
    crop_mode: bool,
) -> Vec<&'static str> {
    let esc = EscInput {
        popup_open: kc.popup_open,
        overlay: kc.overlay,
        modal_open: kc.modal_open,
        picker_active,
        crop_mode,
        ..EscInput::default()
    };
    preprocess_keys(raw, kc, &esc, false)
        .into_iter()
        .map(|k| k.command)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taste(key: Key, pressed: bool, repeat: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers,
        }
    }

    fn kontext() -> KeyContext {
        KeyContext {
            text_input: false,
            modal_open: false,
            popup_open: false,
            slider_focused: false,
            single_keys_enabled: true,
            has_image: true,
            editable: true,
            viewport_focused: false,
            tile_focused: false,
            view: Scope::Editor,
            overlay: Overlay::None,
        }
    }

    fn eingabe(events: Vec<Event>) -> RawInput {
        RawInput {
            events,
            ..Default::default()
        }
    }

    fn hat_taste(raw: &RawInput, k: Key) -> bool {
        raw.events
            .iter()
            .any(|e| matches!(e, Event::Key { key, .. } if *key == k))
    }

    fn drei() -> Vec<Event> {
        vec![
            taste(Key::ArrowRight, true, false, Modifiers::NONE),
            taste(Key::Escape, true, false, Modifiers::NONE),
            taste(Key::Backslash, true, false, Modifiers::NONE),
        ]
    }

    #[test]
    fn vorverarbeitung_rein() {
        let mut raw = eingabe(drei());
        let c = preprocess(&mut raw, &kontext(), false, false);
        assert_eq!(c, vec![cmd::NAV_NEXT, cmd::VIEW_BYPASS_ON]);
        assert!(!hat_taste(&raw, Key::ArrowRight), "Blaettern faellt weg");
        assert!(!hat_taste(&raw, Key::Escape), "Esc ohne Wirkung faellt weg");
        assert!(hat_taste(&raw, Key::Backslash), "Einzeltaste bleibt");

        // Offenes Menue: Esc bleibt bei egui, sonst nichts.
        let mut raw = eingabe(drei());
        let kc = KeyContext {
            popup_open: true,
            ..kontext()
        };
        assert!(preprocess(&mut raw, &kc, false, false).is_empty());
        assert!(hat_taste(&raw, Key::Escape));
        assert!(hat_taste(&raw, Key::ArrowRight), "Menue-Navigation");

        // Fensterfokus verloren: Bypass los.
        let mut raw = eingabe(vec![Event::WindowFocused(false)]);
        assert_eq!(
            preprocess(&mut raw, &kontext(), false, false),
            vec![cmd::VIEW_BYPASS_OFF]
        );
        assert_eq!(raw.events, vec![Event::WindowFocused(false)]);
    }

    #[test]
    fn esc_stufen() {
        // Dialog offen: Esc schliesst ihn (Befehl), egui sieht es nicht.
        let kc = KeyContext {
            modal_open: true,
            ..kontext()
        };
        let mut raw = eingabe(vec![taste(Key::Escape, true, false, Modifiers::NONE)]);
        assert_eq!(preprocess(&mut raw, &kc, true, false), vec![cmd::ESCAPE]);
        assert!(raw.events.is_empty());
        // Pipette aktiv.
        let mut raw = eingabe(vec![taste(Key::Escape, true, false, Modifiers::NONE)]);
        assert_eq!(
            preprocess(&mut raw, &kontext(), true, false),
            vec![cmd::ESCAPE]
        );
        assert!(raw.events.is_empty());
        // Esc loslassen bleibt.
        let mut raw = eingabe(vec![taste(Key::Escape, false, false, Modifiers::NONE)]);
        assert!(preprocess(&mut raw, &kontext(), true, false).is_empty());
        assert_eq!(raw.events.len(), 1);
    }

    #[test]
    fn esc_verlaesst_crop_modus() {
        // Stufe 4: Crop-Modus verlassen ist ein Befehl, egui sieht Esc nicht.
        let mut raw = eingabe(vec![taste(Key::Escape, true, false, Modifiers::NONE)]);
        assert_eq!(
            preprocess(&mut raw, &kontext(), false, true),
            vec![cmd::ESCAPE]
        );
        assert!(raw.events.is_empty());
        // Ohne Crop-Modus: ohne Wirkung, faellt weg.
        let mut raw = eingabe(vec![taste(Key::Escape, true, false, Modifiers::NONE)]);
        assert!(preprocess(&mut raw, &kontext(), false, false).is_empty());
        assert!(raw.events.is_empty());
        // R ohne Modifikator = Crop umschalten, bleibt in der Eingabe.
        let mut raw = eingabe(vec![taste(Key::R, true, false, Modifiers::NONE)]);
        assert_eq!(
            preprocess(&mut raw, &kontext(), false, true),
            vec![cmd::GEOMETRY_CROP_TOGGLE]
        );
        assert_eq!(raw.events.len(), 1);
    }

    #[test]
    fn griff_fokus_laesst_pfeile_bei_egui() {
        let mut raw = eingabe(vec![
            taste(Key::ArrowRight, true, false, Modifiers::NONE),
            taste(Key::ArrowLeft, true, false, Modifiers::SHIFT),
            taste(Key::R, true, false, Modifiers::NONE),
        ]);
        let esc = EscInput {
            crop_mode: true,
            ..EscInput::default()
        };
        let k: Vec<&str> = preprocess_keys(&mut raw, &kontext(), &esc, true)
            .into_iter()
            .map(|k| k.command)
            .collect();
        assert_eq!(k, vec![cmd::GEOMETRY_CROP_TOGGLE], "R bleibt Einzeltaste");
        assert_eq!(raw.events.len(), 3, "der Griff verbraucht die Pfeile");
    }

    #[test]
    fn griff_fokus_merker() {
        let ctx = egui::Context::default();
        let id = Id::unique("griff");
        assert!(!handle_focused(&ctx));
        ctx.memory_mut(|m| m.request_focus(id));
        note_handle_focus(&ctx, id);
        assert!(handle_focused(&ctx));
        assert!(!slider_focused(&ctx), "kein Regler");
        ctx.memory_mut(|m| m.request_focus(Id::unique("knopf")));
        assert!(!handle_focused(&ctx), "Fokus woanders");
    }

    #[test]
    fn regler_fokus_laesst_pfeile_bei_egui() {
        let kc = KeyContext {
            slider_focused: true,
            ..kontext()
        };
        let mut raw = eingabe(vec![
            taste(Key::ArrowLeft, true, false, Modifiers::NONE),
            taste(Key::Num0, true, false, Modifiers::NONE),
            taste(Key::Z, true, false, Modifiers::COMMAND),
        ]);
        assert_eq!(
            preprocess(&mut raw, &kc, false, false),
            vec![cmd::EDIT_UNDO]
        );
        assert_eq!(raw.events.len(), 3, "der Regler verbraucht die Pfeile");
    }

    #[test]
    fn wiederholung_und_loslassen() {
        let mut raw = eingabe(vec![
            taste(Key::ArrowLeft, true, true, Modifiers::NONE),
            taste(Key::Backslash, true, true, Modifiers::NONE),
            taste(
                Key::Backslash,
                false,
                false,
                Modifiers::CTRL | Modifiers::ALT,
            ),
        ]);
        let k = preprocess_keys(&mut raw, &kontext(), &EscInput::default(), false);
        assert_eq!(
            k,
            vec![
                KeyCommand {
                    command: cmd::NAV_PREV,
                    repeat: true
                },
                KeyCommand {
                    command: cmd::VIEW_BYPASS_OFF,
                    repeat: false
                },
            ],
            "`\\` mit Wiederholung loest nicht erneut aus"
        );
    }

    #[test]
    fn tasten_logisch() {
        assert_eq!(map_key(Key::Questionmark), EdKey::Questionmark);
        assert_eq!(map_key(Key::Backslash), EdKey::Backslash);
        assert_eq!(map_key(Key::Num0), EdKey::Num0);
        assert_eq!(map_key(Key::F1), EdKey::F1);
        // N6: Leertaste, Enter, Ziffern und Bibliotheks-Buchstaben sind belegt.
        assert_eq!(map_key(Key::Space), EdKey::Space);
        assert_eq!(map_key(Key::Enter), EdKey::Enter);
        assert_eq!(map_key(Key::Num3), EdKey::Num3);
        assert_eq!(map_key(Key::G), EdKey::G);
        assert_eq!(map_key(Key::F5), EdKey::F5);
        assert_eq!(map_key(Key::Tab), EdKey::Other);
        // N7: C, S, Pos1, Ende.
        assert_eq!(map_key(Key::C), EdKey::C);
        assert_eq!(map_key(Key::S), EdKey::S);
        assert_eq!(map_key(Key::Home), EdKey::Home);
        assert_eq!(map_key(Key::End), EdKey::End);
        assert_eq!(map_key(Key::Q), EdKey::Other);
        let m = mods_from(Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(m.ctrl && m.shift && !m.alt);
        assert!(mods_from(Modifiers::CTRL).ctrl);
    }

    #[test]
    fn lupe_esc_stapel_und_tasten_verbraucht() {
        let lupe = KeyContext {
            view: Scope::Library,
            overlay: Overlay::Loupe { zoomed: true },
            ..kontext()
        };
        let esc = EscInput {
            overlay: lupe.overlay,
            selection_nonempty: true,
            ..EscInput::default()
        };
        let mut raw = eingabe(vec![
            taste(Key::ArrowRight, true, false, Modifiers::NONE),
            taste(Key::Z, true, false, Modifiers::NONE),
            taste(Key::Num3, true, false, Modifiers::NONE),
            taste(Key::Escape, true, false, Modifiers::NONE),
        ]);
        let k: Vec<&str> = preprocess_keys(&mut raw, &lupe, &esc, false)
            .into_iter()
            .map(|k| k.command)
            .collect();
        assert_eq!(
            k,
            vec![
                cmd::LOUPE_NEXT,
                cmd::LOUPE_ZOOM_TOGGLE,
                cmd::LIBRARY_RATE_3,
                cmd::ESCAPE
            ]
        );
        assert!(raw.events.is_empty(), "alles verbraucht: {:?}", raw.events);
        // Offenes Popup in der Lupe: Esc bleibt bei egui.
        let mut raw = eingabe(vec![taste(Key::Escape, true, false, Modifiers::NONE)]);
        let popup = KeyContext {
            popup_open: true,
            ..lupe
        };
        assert!(preprocess_keys(&mut raw, &popup, &esc, false).is_empty());
        assert!(hat_taste(&raw, Key::Escape));
        // Bibliothek ohne Auswahl: Esc ohne Wirkung faellt weg.
        let bib = KeyContext {
            view: Scope::Library,
            ..kontext()
        };
        let mut raw = eingabe(vec![taste(Key::Escape, true, false, Modifiers::NONE)]);
        assert!(preprocess_keys(&mut raw, &bib, &EscInput::default(), false).is_empty());
        assert!(raw.events.is_empty());
    }

    #[test]
    fn altgr_zeichen_loest_keine_einzeltaste_aus() {
        // Linux: AltGr = ISO_Level3_Shift, keine Modifikatoren; egui-winit
        // faellt fuer „³“/„€“/„»“/„²“ auf die physische Taste zurueck und
        // schickt danach den Text (Review R2 app-loupe, Finding 1).
        let lupe = KeyContext {
            view: Scope::Library,
            overlay: Overlay::Loupe { zoomed: false },
            ..kontext()
        };
        let esc = EscInput {
            overlay: lupe.overlay,
            ..EscInput::default()
        };
        let mut raw = eingabe(vec![
            taste(Key::Num3, true, false, Modifiers::NONE),
            Event::Text("\u{b3}".into()),
            taste(Key::Num2, true, false, Modifiers::NONE),
            Event::Text("\u{b2}".into()),
            taste(Key::E, true, false, Modifiers::NONE),
            Event::Text("\u{20ac}".into()),
            taste(Key::X, true, false, Modifiers::NONE),
            Event::Text("\u{bb}".into()),
        ]);
        let k = preprocess_keys(&mut raw, &lupe, &esc, false);
        assert!(k.is_empty(), "keine Einzeltaste: {k:?}");
        assert_eq!(raw.events.len(), 8, "egui bekommt alles unveraendert");

        // Gegenprobe: passender Text (auch Grossbuchstabe per Feststelltaste)
        // und Taste ohne Text loesen weiter aus.
        let bib = KeyContext {
            view: Scope::Library,
            tile_focused: true,
            ..kontext()
        };
        let mut raw = eingabe(vec![
            taste(Key::Num3, true, false, Modifiers::NONE),
            Event::Text("3".into()),
            taste(Key::X, true, false, Modifiers::NONE),
            Event::Text("X".into()),
            taste(Key::Num2, true, false, Modifiers::NONE),
        ]);
        let k: Vec<&str> = preprocess_keys(&mut raw, &bib, &EscInput::default(), false)
            .into_iter()
            .map(|k| k.command)
            .collect();
        assert_eq!(
            k,
            vec![
                cmd::LIBRARY_RATE_3,
                cmd::LIBRARY_FLAG_REJECT,
                cmd::LIBRARY_RATE_2
            ]
        );
        // `\` per AltGr+ss: das Zeichen passt, bleibt also `\`.
        let mut raw = eingabe(vec![
            taste(Key::Backslash, true, false, Modifiers::NONE),
            Event::Text("\\".into()),
        ]);
        assert_eq!(
            preprocess(&mut raw, &kontext(), false, false),
            vec![cmd::VIEW_BYPASS_ON]
        );
        let mut raw = eingabe(vec![
            taste(Key::Num3, true, false, Modifiers::NONE),
            Event::Text("\u{b3}".into()),
        ]);
        assert!(fremdes_zeichen(&raw.events)[0]);
        assert!(!fremdes_zeichen(&raw.events)[1]);
        raw.events.truncate(1);
        assert!(!fremdes_zeichen(&raw.events)[0], "ohne Text kein Befund");
    }

    #[test]
    fn regler_fokus_aus_dem_vorigen_frame() {
        let ctx = egui::Context::default();
        let id = Id::unique("regler");
        assert!(!slider_focused(&ctx));
        ctx.memory_mut(|m| m.request_focus(id));
        note_slider_focus(&ctx, id);
        assert!(slider_focused(&ctx));
        ctx.memory_mut(|m| m.request_focus(Id::unique("knopf")));
        assert!(!slider_focused(&ctx), "Fokus woanders");
        let kc = context_from(
            &ctx,
            &AppFlags {
                modal_open: true,
                single_keys_enabled: true,
                has_image: true,
                ..Default::default()
            },
        );
        assert!(kc.modal_open && kc.single_keys_enabled && kc.has_image);
        assert!(!kc.editable && !kc.slider_focused && !kc.text_input);
    }
}
