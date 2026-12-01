//! Eingebettete Schriften (Spec „Schriften, Umlaute, Symbole“).
//!
//! `default_fonts` ist aus; alle Schriften liegen unter `assets/fonts/`
//! (OFL-1.1, Lizenztext `OFL.txt`, Pruefsummen `SHA256SUMS`). Noto Sans
//! Symbols 2 und Noto Sans Symbols sind Rueckfall in jeder Familie: Symbols 2
//! traegt ★ ✖ ✕, Symbols traegt ⚑ und die Pfeile (Ruling Task 11).

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily, FontId};

/// Name der Familie fuer halbfette Ueberschriften.
pub const SEMIBOLD: &str = "semibold";

const REGULAR: &str = "noto-sans";
const SEMIBOLD_DATA: &str = "noto-sans-semibold";
const MONO: &str = "noto-sans-mono";
const SYMBOLS2: &str = "noto-sans-symbols2";
const SYMBOLS: &str = "noto-sans-symbols";

static REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
static SEMIBOLD_TTF: &[u8] = include_bytes!("../assets/fonts/NotoSans-SemiBold.ttf");
static MONO_TTF: &[u8] = include_bytes!("../assets/fonts/NotoSansMono-Regular.ttf");
static SYMBOLS2_TTF: &[u8] = include_bytes!("../assets/fonts/NotoSansSymbols2-Regular.ttf");
static SYMBOLS_TTF: &[u8] = include_bytes!("../assets/fonts/NotoSansSymbols-Regular.ttf");

/// Lizenztext der Schriften (fuer „Über Lumen“ und das Paket).
pub static OFL_TEXT: &str = include_str!("../assets/fonts/OFL.txt");

/// Schriftdefinitionen der App: Proportional = Noto Sans, Monospace = Noto
/// Sans Mono, `Name("semibold")` = Noto Sans SemiBold, jeweils mit Symbols 2
/// und Symbols als Rueckfall.
pub fn font_definitions() -> FontDefinitions {
    let mut d = FontDefinitions::empty();
    for (name, bytes) in [
        (REGULAR, REGULAR_TTF),
        (SEMIBOLD_DATA, SEMIBOLD_TTF),
        (MONO, MONO_TTF),
        (SYMBOLS2, SYMBOLS2_TTF),
        (SYMBOLS, SYMBOLS_TTF),
    ] {
        d.font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    let familie = |erste: &str| vec![erste.to_owned(), SYMBOLS2.to_owned(), SYMBOLS.to_owned()];
    d.families
        .insert(FontFamily::Proportional, familie(REGULAR));
    d.families.insert(FontFamily::Monospace, familie(MONO));
    d.families
        .insert(FontFamily::Name(SEMIBOLD.into()), familie(SEMIBOLD_DATA));
    d
}

/// Halbfette Schrift in dieser Groesse.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}
