//! Port von `frontend/src/library/meta.ts`: Sterne, Farblabel, Markierung,
//! Ansagetexte (Bildschirmleser) und die Pfeiltasten-Navigation im Raster.
//!
//! Texte byte-gleich zu TS (echte Umlaute). `ImageMetaPatch.color_label` ist
//! dreiwertig: fehlt (`None`), `null` loescht (`Some(None)`), Wert
//! (`Some(Some(_))`).

use serde::{Deserialize, Deserializer, Serialize};

/// Hoechste Sternzahl.
pub const MAX_RATING: u8 = 5;

/// Farblabel (Wire: kleingeschrieben). Reihenfolge = Palette (Tasten 6..9 + Lila).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorLabel {
    Red,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl ColorLabel {
    /// Palettenreihenfolge wie `COLOR_LABELS`.
    pub const ALL: [ColorLabel; 5] = [
        ColorLabel::Red,
        ColorLabel::Yellow,
        ColorLabel::Green,
        ColorLabel::Blue,
        ColorLabel::Purple,
    ];

    /// Wire-Name (`red`, ...).
    pub fn wire_name(self) -> &'static str {
        match self {
            ColorLabel::Red => "red",
            ColorLabel::Yellow => "yellow",
            ColorLabel::Green => "green",
            ColorLabel::Blue => "blue",
            ColorLabel::Purple => "purple",
        }
    }

    /// Sichtbarer Name (`COLOR_LABELS[].name`).
    pub fn name(self) -> &'static str {
        match self {
            ColorLabel::Red => "Rot",
            ColorLabel::Yellow => "Gelb",
            ColorLabel::Green => "Grün",
            ColorLabel::Blue => "Blau",
            ColorLabel::Purple => "Lila",
        }
    }
}

/// Sichtbarer Name eines Farblabels (`colorLabelDef(key).name`).
pub fn color_label_name(label: ColorLabel) -> &'static str {
    label.name()
}

/// Markierung eines Bildes (Wire: kleingeschrieben).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFlag {
    #[default]
    None,
    Pick,
    Reject,
}

impl ImageFlag {
    /// Wire-Name (`none`, `pick`, `reject`).
    pub fn wire_name(self) -> &'static str {
        match self {
            ImageFlag::None => "none",
            ImageFlag::Pick => "pick",
            ImageFlag::Reject => "reject",
        }
    }

    /// Sichtbarer Name (`FLAG_NAMES`).
    pub fn name(self) -> &'static str {
        match self {
            ImageFlag::None => "Keine Markierung",
            ImageFlag::Pick => "Ausgewählt",
            ImageFlag::Reject => "Abgelehnt",
        }
    }
}

// Feld vorhanden, aber null ist ein Fehler (Backend: „rating/flag darf nicht
// null sein"); fehlendes Feld liefert ueber `default` None.
fn present_not_null<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

// Dreiwertig: Feld vorhanden -> Some(Wert oder None fuer null).
fn present_nullable<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// PATCH-Body fuer Bewertung/Label/Markierung (`ImageMetaPatch` im Client).
/// Nur gesetzte Felder aendern sich.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageMetaPatch {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_not_null"
    )]
    pub rating: Option<u8>,
    /// `None` = fehlt, `Some(None)` = `null` (Label loeschen).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_nullable"
    )]
    pub color_label: Option<Option<ColorLabel>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_not_null"
    )]
    pub flag: Option<ImageFlag>,
}

/// Normierte Metadaten eines Bildes (`metaOf`: fehlend -> 0 / kein Label / none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageMeta {
    pub rating: u8,
    pub color_label: Option<ColorLabel>,
    pub flag: ImageFlag,
}

impl ImageMeta {
    /// Patch anwenden (optimistisches Update der Bibliothek).
    pub fn apply(&mut self, patch: &ImageMetaPatch) {
        if let Some(r) = patch.rating {
            self.rating = r;
        }
        if let Some(l) = patch.color_label {
            self.color_label = l;
        }
        if let Some(f) = patch.flag {
            self.flag = f;
        }
    }
}

/// „Keine Sterne" / „1 Stern" / „n Sterne" (ohne Obergrenze, wie TS).
pub fn rating_text(rating: u8) -> String {
    match rating {
        0 => "Keine Sterne".to_owned(),
        1 => "1 Stern".to_owned(),
        n => format!("{n} Sterne"),
    }
}

/// Zugaenglicher Name einer Kachel/Zeile: „Datei, n Sterne[, Label X][, Markierung]".
pub fn image_aria_label(filename: &str, meta: &ImageMeta) -> String {
    let mut parts = vec![filename.to_owned(), rating_text(meta.rating)];
    if let Some(l) = meta.color_label {
        parts.push(format!("Label {}", l.name()));
    }
    if meta.flag != ImageFlag::None {
        parts.push(meta.flag.name().to_owned());
    }
    parts.join(", ")
}

/// aria-live-Ansage nach einer Aenderung; `count` > 1 stellt „n Bilder: " voran
/// (TS-Default ist 1).
pub fn announce_patch(patch: &ImageMetaPatch, count: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(r) = patch.rating {
        parts.push(rating_text(r));
    }
    if let Some(l) = patch.color_label {
        parts.push(match l {
            None => "Label entfernt".to_owned(),
            Some(l) => format!("Label {}", l.name()),
        });
    }
    if let Some(f) = patch.flag {
        parts.push(
            match f {
                ImageFlag::Pick => "Als ausgewählt markiert",
                ImageFlag::Reject => "Als abgelehnt markiert",
                ImageFlag::None => "Markierung entfernt",
            }
            .to_owned(),
        );
    }
    let text = parts.join(", ");
    if count > 1 {
        format!("{count} Bilder: {text}")
    } else {
        text
    }
}

/// Pfeiltasten im Raster (DOM-Schreibweise von `KeyboardEvent.key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GridKey {
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Home,
    End,
}

impl GridKey {
    /// `isGridKey`: exakter Vergleich, Gross-/Kleinschreibung zaehlt.
    pub fn parse(key: &str) -> Option<GridKey> {
        match key {
            "ArrowLeft" => Some(GridKey::ArrowLeft),
            "ArrowRight" => Some(GridKey::ArrowRight),
            "ArrowUp" => Some(GridKey::ArrowUp),
            "ArrowDown" => Some(GridKey::ArrowDown),
            "Home" => Some(GridKey::Home),
            "End" => Some(GridKey::End),
            _ => None,
        }
    }
}

/// Ziel-Index fuer Pfeiltasten im Raster; `None` = TS -1 (leeres Raster).
///
/// Links/Rechts klemmen auf 0..count-1. Hoch/Runter liefern `current`
/// unveraendert, wenn der Schritt das Raster verlassen wuerde — auch ein
/// `current` >= count bleibt dann stehen (nicht geklemmt, Ruling 10).
/// `columns` 0 zaehlt wie 1. Kein Umlauf.
pub fn next_grid_index(
    current: usize,
    key: GridKey,
    count: usize,
    columns: usize,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let cols = columns.max(1);
    let last = count - 1;
    Some(match key {
        GridKey::ArrowLeft => current.saturating_sub(1).min(last),
        GridKey::ArrowRight => current.saturating_add(1).min(last),
        GridKey::ArrowUp => current.checked_sub(cols).unwrap_or(current),
        GridKey::ArrowDown => match current.checked_add(cols) {
            Some(n) if n < count => n,
            _ => current,
        },
        GridKey::Home => 0,
        GridKey::End => last,
    })
}
