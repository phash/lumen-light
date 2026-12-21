//! Port von `frontend/src/library/filterUrl.ts` (plus `isFilterActive` und
//! den Konstanten aus `FilterBar.tsx`): Filter/Sortierung der Bibliothek als
//! Schluessel-Wert-Paare (`minRating`, `colorLabel` mehrfach, `flag`, `sort`,
//! N11 `sharpness`).
//!
//! Die Paare sind bereits dekodiert; URL-Kodierung (form-urlencoded) macht der
//! Aufrufer. Ungueltige Werte fallen still auf den Default zurueck,
//! Default-Werte werden nicht geschrieben.

use serde::{Deserialize, Serialize};

use super::meta::MAX_RATING;
use super::sharpness::SharpnessFilter;

/// Farblabel-Filter: die 5 Farben plus `none` (Bilder ohne Label).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorLabelFilter {
    Red,
    Yellow,
    Green,
    Blue,
    Purple,
    None,
}

impl ColorLabelFilter {
    /// Wire-Name (`red`, ..., `none`).
    pub fn wire_name(self) -> &'static str {
        match self {
            ColorLabelFilter::Red => "red",
            ColorLabelFilter::Yellow => "yellow",
            ColorLabelFilter::Green => "green",
            ColorLabelFilter::Blue => "blue",
            ColorLabelFilter::Purple => "purple",
            ColorLabelFilter::None => "none",
        }
    }
}

/// Stabile Reihenfolge: Farben wie in der Palette, `none` zuletzt.
pub const COLOR_LABEL_FILTER_ORDER: [ColorLabelFilter; 6] = [
    ColorLabelFilter::Red,
    ColorLabelFilter::Yellow,
    ColorLabelFilter::Green,
    ColorLabelFilter::Blue,
    ColorLabelFilter::Purple,
    ColorLabelFilter::None,
];

/// Sortierung (Wire: snake_case), Reihenfolge wie `SORT_VALUES`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageSort {
    #[default]
    CreatedDesc,
    CreatedAsc,
    RatingDesc,
    NameAsc,
}

impl ImageSort {
    /// Alle Werte in `SORT_VALUES`-Reihenfolge.
    pub const ALL: [ImageSort; 4] = [
        ImageSort::CreatedDesc,
        ImageSort::CreatedAsc,
        ImageSort::RatingDesc,
        ImageSort::NameAsc,
    ];

    /// Wire-Name (`created_desc`, ...).
    pub fn wire_name(self) -> &'static str {
        match self {
            ImageSort::CreatedDesc => "created_desc",
            ImageSort::CreatedAsc => "created_asc",
            ImageSort::RatingDesc => "rating_desc",
            ImageSort::NameAsc => "name_asc",
        }
    }
}

/// Markierungs-Filter (`ImageFlag | "all"`), Reihenfolge wie `FLAG_FILTER_VALUES`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlagFilter {
    #[default]
    All,
    Pick,
    None,
    Reject,
}

impl FlagFilter {
    /// Alle Werte in `FLAG_FILTER_VALUES`-Reihenfolge.
    pub const ALL: [FlagFilter; 4] = [
        FlagFilter::All,
        FlagFilter::Pick,
        FlagFilter::None,
        FlagFilter::Reject,
    ];

    /// Wire-Name (`all`, `pick`, `none`, `reject`).
    pub fn wire_name(self) -> &'static str {
        match self {
            FlagFilter::All => "all",
            FlagFilter::Pick => "pick",
            FlagFilter::None => "none",
            FlagFilter::Reject => "reject",
        }
    }
}

/// Filter der Bibliothek; `Default` = `DEFAULT_FILTER`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryFilter {
    pub min_rating: u8,
    pub color_labels: Vec<ColorLabelFilter>,
    pub flag: FlagFilter,
    pub sort: ImageSort,
    /// N11: entfaellt im JSON bei „alle“ (eingefrorene Vektoren bytegleich).
    #[serde(default, skip_serializing_if = "SharpnessFilter::is_all")]
    pub sharpness: SharpnessFilter,
}

impl LibraryFilter {
    /// `isFilterActive`: die Sortierung zaehlt nicht.
    pub fn is_active(&self) -> bool {
        self.min_rating > 0
            || !self.color_labels.is_empty()
            || self.flag != FlagFilter::All
            || !self.sharpness.is_all()
    }
}

/// Die Filter-Schluessel (`FILTER_PARAM_KEYS`, N11: `sharpness` am Ende).
pub const FILTER_PARAM_KEYS: [&str; 5] = ["minRating", "colorLabel", "flag", "sort", "sharpness"];

/// `filterFromParams` auf dekodierten Paaren. Skalare Schluessel: der erste
/// Wert zaehlt. `minRating` muss genau eine ASCII-Ziffer sein (`/^\d$/`) und
/// <= `MAX_RATING`; `colorLabel` mehrfach, unbekannte und doppelte fallen
/// weg, Reihenfolge normiert. `flag`/`sort` exakt (Gross-/Kleinschreibung).
pub fn filter_from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> LibraryFilter {
    let mut rating: Option<&str> = None;
    let mut flag: Option<&str> = None;
    let mut sort: Option<&str> = None;
    let mut sharpness: Option<&str> = None;
    let mut labels = [false; 6];
    for (k, v) in pairs {
        match k {
            "minRating" => {
                rating.get_or_insert(v);
            }
            "flag" => {
                flag.get_or_insert(v);
            }
            "sort" => {
                sort.get_or_insert(v);
            }
            "sharpness" => {
                sharpness.get_or_insert(v);
            }
            "colorLabel" => {
                if let Some(i) = COLOR_LABEL_FILTER_ORDER
                    .iter()
                    .position(|l| l.wire_name() == v)
                {
                    labels[i] = true;
                }
            }
            _ => {}
        }
    }
    let min_rating = match rating.map(str::as_bytes) {
        Some([d]) if d.is_ascii_digit() && d - b'0' <= MAX_RATING => d - b'0',
        _ => 0,
    };
    LibraryFilter {
        min_rating,
        color_labels: COLOR_LABEL_FILTER_ORDER
            .iter()
            .zip(labels)
            .filter_map(|(l, on)| on.then_some(*l))
            .collect(),
        flag: FlagFilter::ALL
            .into_iter()
            .find(|f| flag == Some(f.wire_name()))
            .unwrap_or_default(),
        sort: ImageSort::ALL
            .into_iter()
            .find(|s| sort == Some(s.wire_name()))
            .unwrap_or_default(),
        sharpness: SharpnessFilter::ALL
            .into_iter()
            .find(|s| sharpness == Some(s.wire_name()))
            .unwrap_or_default(),
    }
}

/// `filterToParams`: fremde Paare aus `current` bleiben in ihrer Reihenfolge
/// stehen, alle Filter-Paare werden ersetzt und hinten angehaengt (minRating,
/// jedes Label wie gegeben, flag, sort, sharpness); Default-Werte entfallen.
pub fn filter_to_pairs(
    filter: &LibraryFilter,
    current: &[(String, String)],
) -> Vec<(String, String)> {
    let mut next: Vec<(String, String)> = current
        .iter()
        .filter(|(k, _)| !FILTER_PARAM_KEYS.contains(&k.as_str()))
        .cloned()
        .collect();
    let mut push = |k: &str, v: &str| next.push((k.to_owned(), v.to_owned()));
    if filter.min_rating != 0 {
        push("minRating", &filter.min_rating.to_string());
    }
    for l in &filter.color_labels {
        push("colorLabel", l.wire_name());
    }
    if filter.flag != FlagFilter::All {
        push("flag", filter.flag.wire_name());
    }
    if filter.sort != ImageSort::CreatedDesc {
        push("sort", filter.sort.wire_name());
    }
    if !filter.sharpness.is_all() {
        push("sharpness", filter.sharpness.wire_name());
    }
    next
}
