//! `library::shortcut_gate`: Port von `isShortcutBlocked`
//! (`frontend/src/library/libraryKeys.ts:91-96`) plus Einzeltasten-Schalter
//! (`getSingleKeyShortcutsEnabled`, `pages/Library.tsx:336`) und Dialog.

use lumen_core::editor::keys::{KeyContext, Scope};
use lumen_core::library::shortcut_gate::is_shortcut_blocked;

/// Web-Wahrheitstabelle: frei nur, wenn Einzeltasten an sind und weder
/// Eingabefeld (`isTypingTarget`) noch Menue (`data-popup-open`) noch
/// Dialog den Fokus haben. Spalten: (Einzeltasten an, Texteingabe, Popup,
/// Dialog) -> gesperrt.
const TABELLE: [((bool, bool, bool, bool), bool); 16] = [
    ((false, false, false, false), true),
    ((false, false, false, true), true),
    ((false, false, true, false), true),
    ((false, false, true, true), true),
    ((false, true, false, false), true),
    ((false, true, false, true), true),
    ((false, true, true, false), true),
    ((false, true, true, true), true),
    ((true, false, false, false), false),
    ((true, false, false, true), true),
    ((true, false, true, false), true),
    ((true, false, true, true), true),
    ((true, true, false, false), true),
    ((true, true, false, true), true),
    ((true, true, true, false), true),
    ((true, true, true, true), true),
];

#[test]
fn alle_16_kombinationen() {
    for ((single, text, popup, modal), gesperrt) in TABELLE {
        let c = KeyContext {
            single_keys_enabled: single,
            text_input: text,
            popup_open: popup,
            modal_open: modal,
            view: Scope::Library,
            ..KeyContext::default()
        };
        assert_eq!(
            is_shortcut_blocked(&c),
            gesperrt,
            "single={single} text={text} popup={popup} modal={modal}"
        );
    }
}

#[test]
fn regler_fokus_sperrt_nicht() {
    // Checkbox, Knopf, Regler zaehlen nicht als Texteingabe (`isTypingTarget`).
    let c = KeyContext {
        single_keys_enabled: true,
        slider_focused: true,
        view: Scope::Library,
        ..KeyContext::default()
    };
    assert!(!is_shortcut_blocked(&c));
}

#[test]
fn dialog_ebene_sperrt_lupe_und_vergleich_nicht() {
    use lumen_core::editor::keys::Overlay;
    let frei = KeyContext {
        single_keys_enabled: true,
        view: Scope::Library,
        ..KeyContext::default()
    };
    for (overlay, gesperrt) in [
        (Overlay::None, false),
        (Overlay::Loupe { zoomed: false }, false),
        (Overlay::Loupe { zoomed: true }, false),
        (Overlay::Compare, false),
        (Overlay::Dialog, true),
    ] {
        let c = KeyContext { overlay, ..frei };
        assert_eq!(is_shortcut_blocked(&c), gesperrt, "{overlay:?}");
    }
}
