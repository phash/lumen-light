//! Tasten-Navigation in Raster und Liste (Spec N6 „Raster“, „Liste“,
//! „Barrierefreiheit und Test-IDs“): Pfeile/Pos1/Ende laufen nur ueber
//! `next_grid_index` (lumen-core) im `raw_input_hook`, egui sieht sie nicht
//! (und die Fokus-Sperre der Kachel haelt egui davon ab, den Fokus selbst zu
//! verschieben). Die Liste kennt nur Hoch/Runter/Pos1/Ende.

use egui::{Id, Key};
use lumen_core::library::meta::GridKey;
use lumen_core::library::selection::selection_announce;

use crate::strings;

/// egui-Taste -> Rastertaste.
pub fn grid_key(k: Key) -> Option<GridKey> {
    match k {
        Key::ArrowLeft => Some(GridKey::ArrowLeft),
        Key::ArrowRight => Some(GridKey::ArrowRight),
        Key::ArrowUp => Some(GridKey::ArrowUp),
        Key::ArrowDown => Some(GridKey::ArrowDown),
        Key::Home => Some(GridKey::Home),
        Key::End => Some(GridKey::End),
        _ => None,
    }
}

/// Gilt die Taste in der Liste? (nur vertikal)
pub fn list_key(k: GridKey) -> bool {
    !matches!(k, GridKey::ArrowLeft | GridKey::ArrowRight)
}

/// Positionsansage nur bei grossen Spruengen: Pos1/Ende immer, Hoch/Runter
/// nur im Raster mit mehr als einer Spalte (Liste: nie).
pub fn announce_position(k: GridKey, cols: usize, list: bool) -> bool {
    match k {
        GridKey::Home | GridKey::End => true,
        GridKey::ArrowUp | GridKey::ArrowDown => !list && cols > 1,
        GridKey::ArrowLeft | GridKey::ArrowRight => false,
    }
}

/// Zahl mit Leerzeichen als Tausendertrenner („10 412“).
fn group(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// „Bild 312 von 10 412“ fuer Index `i` (0-basiert) von `n`.
pub fn position_text(i: usize, n: usize) -> String {
    format!(
        "{}{}{}{}",
        strings::POSITION_PREFIX,
        group(i + 1),
        strings::POSITION_MIDDLE,
        group(n)
    )
}

/// Ansage nach einer Bereichsauswahl (Umschalt+Klick, Umschalt+Taste):
/// „n Bilder ausgewählt“; loest dieselbe Taste auch die Positionsansage aus
/// (Ruling 9), steht die Position zuerst: „Bild i von n, k Bilder ausgewählt“.
pub fn range_text(position: Option<String>, selected: usize) -> String {
    let auswahl = selection_announce(selected);
    match position {
        Some(p) => format!("{p}{}{auswahl}", strings::LIST_SEPARATOR),
        None => auswahl,
    }
}

/// Schluessel des Kachel-Merkers in den egui-Daten.
fn tile_focus_key() -> Id {
    Id::unique("lumen-tile-focus")
}

/// Merkt, dass `id` eine Kachel bzw. Listenzeile mit Fokus ist (`ui()`).
pub fn note_tile_focus(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.insert_temp(tile_focus_key(), id));
}

/// Hat eine Kachel/Zeile (`note_tile_focus`) den Fokus noch? Im
/// `raw_input_hook` ist das der Fokus des vorigen Frames.
pub fn tile_focused(ctx: &egui::Context) -> bool {
    let Some(f) = ctx.memory(|m| m.focused()) else {
        return false;
    };
    ctx.data(|d| d.get_temp::<Id>(tile_focus_key())) == Some(f)
}
