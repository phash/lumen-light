//! Port von `libraryKeyAction` aus `frontend/src/library/libraryKeys.ts`:
//! Lightroom-nahe Einzeltasten der Bibliothek.
//!
//! 0-5 Sterne, 6-9 Labels rot/gelb/gruen/blau (Lila hat keine Taste), P/X/U
//! Markierung, Enter Lupe, E Editor, C Vergleich, Z Zoom, ? Hilfe. Shift wird
//! nicht geprueft (`?` und `X` kommen mit Shift). Ob Kuerzel gerade gesperrt
//! sind (Eingabefeld, offenes Menue, Einstellung aus), entscheidet die App.

use super::meta::{ColorLabel, ImageFlag, ImageMetaPatch};

/// Minimales Tastenereignis; `key` in DOM-Schreibweise (`"Enter"`, `"6"`, `" "`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyInput<'a> {
    pub key: &'a str,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
}

/// Ergebnis einer Einzeltaste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryKeyAction {
    Meta(ImageMetaPatch),
    Loupe,
    Editor,
    Compare,
    Zoom,
    Help,
}

/// Tasten 6..9 -> Labels (`LABEL_KEYS`).
pub const LABEL_KEYS: [(&str, ColorLabel); 4] = [
    ("6", ColorLabel::Red),
    ("7", ColorLabel::Yellow),
    ("8", ColorLabel::Green),
    ("9", ColorLabel::Blue),
];

fn meta(patch: ImageMetaPatch) -> Option<LibraryKeyAction> {
    Some(LibraryKeyAction::Meta(patch))
}

fn flag(f: ImageFlag) -> Option<LibraryKeyAction> {
    meta(ImageMetaPatch {
        flag: Some(f),
        ..ImageMetaPatch::default()
    })
}

/// Tastenbelegung wie TS, gleiche Reihenfolge der Pruefungen.
pub fn library_key_action(ev: &KeyInput) -> Option<LibraryKeyAction> {
    if ev.alt || ev.ctrl || ev.meta {
        return None;
    }
    let key = ev.key;
    // TS: key.length === 1 && "0" <= key <= "5" (ein UTF-16-Zeichen; ausserhalb
    // von ASCII liegt keins im Bereich, daher genuegt ein Byte).
    if let [b @ b'0'..=b'5'] = key.as_bytes() {
        return meta(ImageMetaPatch {
            rating: Some(b - b'0'),
            ..ImageMetaPatch::default()
        });
    }
    if let Some((_, l)) = LABEL_KEYS.iter().find(|(k, _)| *k == key) {
        return meta(ImageMetaPatch {
            color_label: Some(Some(*l)),
            ..ImageMetaPatch::default()
        });
    }
    // TS: key.toLowerCase(). Kein Nicht-ASCII-Zeichen wird zu einem dieser
    // ASCII-Woerter (Kelvin-Zeichen -> "k" ist nicht belegt).
    let is = |w: &str| key.eq_ignore_ascii_case(w);
    if is("p") {
        flag(ImageFlag::Pick)
    } else if is("x") {
        flag(ImageFlag::Reject)
    } else if is("u") {
        flag(ImageFlag::None)
    } else if is("enter") {
        Some(LibraryKeyAction::Loupe)
    } else if is("e") {
        Some(LibraryKeyAction::Editor)
    } else if is("c") {
        Some(LibraryKeyAction::Compare)
    } else if is("z") {
        Some(LibraryKeyAction::Zoom)
    } else if key == "?" {
        Some(LibraryKeyAction::Help)
    } else {
        None
    }
}
