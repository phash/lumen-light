//! Einzeltasten-Sperre der Bibliothek: Port von `isShortcutBlocked`
//! (`frontend/src/library/libraryKeys.ts:91-96`) samt Einstellung
//! (`getSingleKeyShortcutsEnabled`, `pages/Library.tsx:336`).
//!
//! Gesperrt bei abgeschalteten Einzeltasten (WCAG 2.1.4), fokussierter
//! Texteingabe (`isTypingTarget`: Checkbox, Knopf, Regler zaehlen nicht),
//! offenem Menue/Popup (`data-popup-open`) und offenem Dialog (N7 auch
//! `Overlay::Dialog` ueber der Bibliothek; Lupe und Vergleich sperren nicht,
//! dort gelten ihre eigenen Einzeltasten). Die Editor-Sperrregeln (N3)
//! bleiben in `editor::keys`.

use crate::editor::keys::{KeyContext, Overlay};

/// `true` = Einzeltaste nicht auswerten.
pub fn is_shortcut_blocked(c: &KeyContext) -> bool {
    !c.single_keys_enabled
        || c.text_input
        || c.popup_open
        || c.modal_open
        || c.overlay == Overlay::Dialog
}
