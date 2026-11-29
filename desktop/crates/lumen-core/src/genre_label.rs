//! Port von `frontend/src/editor/genreLabel.ts`: Preset-Genre-Slugs (Wire-Format
//! von Presets/Marketplace/YAML) und ihre deutschen Anzeigenamen.

use serde::{Deserialize, Serialize};

/// Genre eines Presets, serde als Slug (`portrait`, `blackandwhite`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresetGenre {
    Portrait,
    Landscape,
    City,
    Nature,
    Animals,
    Sports,
    Blackandwhite,
    Other,
}

impl PresetGenre {
    /// Reihenfolge wie `ALL_GENRES`.
    pub const ALL: [PresetGenre; 8] = [
        PresetGenre::Portrait,
        PresetGenre::Landscape,
        PresetGenre::City,
        PresetGenre::Nature,
        PresetGenre::Animals,
        PresetGenre::Sports,
        PresetGenre::Blackandwhite,
        PresetGenre::Other,
    ];

    /// Wire-Slug.
    pub fn slug(self) -> &'static str {
        match self {
            PresetGenre::Portrait => "portrait",
            PresetGenre::Landscape => "landscape",
            PresetGenre::City => "city",
            PresetGenre::Nature => "nature",
            PresetGenre::Animals => "animals",
            PresetGenre::Sports => "sports",
            PresetGenre::Blackandwhite => "blackandwhite",
            PresetGenre::Other => "other",
        }
    }

    /// Anzeigename wie `GENRE_LABEL`.
    pub fn label(self) -> &'static str {
        match self {
            PresetGenre::Portrait => "Portrait",
            PresetGenre::Landscape => "Landschaft",
            PresetGenre::City => "Stadt",
            PresetGenre::Nature => "Natur",
            PresetGenre::Animals => "Tiere",
            PresetGenre::Sports => "Sport",
            PresetGenre::Blackandwhite => "Schwarzweiß",
            PresetGenre::Other => "Sonstiges",
        }
    }

    /// Exakter Slug (gross/klein und Leerzeichen zaehlen).
    pub fn from_slug(slug: &str) -> Option<PresetGenre> {
        PresetGenre::ALL.into_iter().find(|g| g.slug() == slug)
    }
}

/// `genreLabel`: bekannter Slug -> Anzeigename, unbekannter Slug bleibt wie er
/// ist, `None`/`""` -> `""`.
pub fn genre_label(slug: Option<&str>) -> String {
    match slug {
        None | Some("") => String::new(),
        Some(s) => match PresetGenre::from_slug(s) {
            Some(g) => g.label().to_owned(),
            None => s.to_owned(),
        },
    }
}
