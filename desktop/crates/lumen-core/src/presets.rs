//! Lokale Presets (N7): Body-Format des Katalogs, die 20 Default-Presets aus
//! `backend/schemas/default-presets.json` (Single Source, Backend-Sync-Test
//! `backend/tests/test_default_presets_sync.py`), Profil-Stand fuer das
//! Anwenden, Namens-/Body-Pruefung und Dateiname fuer den YAML-Export.
//!
//! Werte-Pruefung wie `parse_profile_yaml` (gleiche `Validate`-Funktionen,
//! gleiche N1-Texte); N7 erfindet dafuer keine eigenen Texte.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::adjustments::Adjustments;
use crate::edit_state::{ImageEditState, PresetGeometry};
use crate::mask_serializer::{PresetMask, validate_masks};
use crate::profile_yaml::ProfileYamlError;
use crate::suggest_preset::Genre;
use crate::validate::Validate;

/// Pydantic `PresetIn.name: max_length=80` (Zeichen = Codepunkte).
pub const MAX_PRESET_NAME_CHARS: usize = 80;

const DEFAULT_PRESETS_JSON: &str = include_str!("../../../../backend/schemas/default-presets.json");

/// Body eines Presets im Katalog: dasselbe Format wie YAML und Wire
/// (`{adjustments, masks, geometry}`, camelCase). Unbekannte Felder (z. B.
/// ein kuenftiger `plugins:`-Block) werden abgelehnt; der Katalog zeigt so
/// eine Zeile als beschaedigt bzw. aus neuerer Version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresetBody {
    pub adjustments: Adjustments,
    #[serde(default)]
    pub masks: Vec<PresetMask>,
    #[serde(default)]
    pub geometry: Option<PresetGeometry>,
}

/// Fehler bei Namen und Body.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PresetError {
    #[error("Name darf nicht leer sein.")]
    EmptyName,
    #[error("Name ist zu lang (max. 80 Zeichen).")]
    NameTooLong,
    /// Text ist bereits fertig (N1-Text aus `ProfileYamlError` bzw.
    /// Beschreibung des Fehlers in der Default-JSON).
    #[error("{0}")]
    Invalid(String),
}

/// Ein Default-Preset (Builder-Ruling 14). `key` ist stabil (`builtin_key`).
#[derive(Clone, Debug, PartialEq)]
pub struct DefaultPreset {
    pub key: String,
    pub name: String,
    /// Default-Version, mit der das Preset dazukam (JSON `versionAdded`,
    /// fehlt = 1).
    pub version_added: u32,
    pub body: PresetBody,
}

/// Alle Default-Presets samt Datei-Version (`presets.defaults_version`).
#[derive(Clone, Debug, PartialEq)]
pub struct DefaultPresets {
    pub version: u32,
    pub presets: Vec<DefaultPreset>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawFile {
    version: u32,
    presets: Vec<RawPreset>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawPreset {
    key: String,
    name: String,
    #[serde(default = "eins")]
    version_added: u32,
    adjustments: Adjustments,
    #[serde(default)]
    masks: Vec<PresetMask>,
    #[serde(default)]
    geometry: Option<PresetGeometry>,
}

fn eins() -> u32 {
    1
}

impl DefaultPresets {
    /// Liest und prueft die Default-JSON: Format, Schluessel und Namen
    /// eindeutig, jeder Name gueltig und schon getrimmt, jeder Body gueltig,
    /// `versionAdded` zwischen 1 und `version`.
    pub fn from_json(text: &str) -> Result<DefaultPresets, PresetError> {
        let raw: RawFile = serde_json::from_str(text)
            .map_err(|e| PresetError::Invalid(format!("Default-Presets: {e}")))?;
        let mut keys = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut presets = Vec::with_capacity(raw.presets.len());
        for p in raw.presets {
            let fehler =
                |was: String| PresetError::Invalid(format!("Default-Preset {}: {was}", p.key));
            if p.key.is_empty() || !keys.insert(p.key.clone()) {
                return Err(fehler("Schlüssel leer oder doppelt".to_owned()));
            }
            match validate_preset_name(&p.name) {
                Ok(n) if n == p.name => {}
                Ok(_) => return Err(fehler("Name nicht getrimmt".to_owned())),
                Err(e) => return Err(fehler(e.to_string())),
            }
            if !names.insert(p.name.clone()) {
                return Err(fehler("Name doppelt".to_owned()));
            }
            if p.version_added == 0 || p.version_added > raw.version {
                return Err(fehler(format!(
                    "versionAdded {} außerhalb 1..={}",
                    p.version_added, raw.version
                )));
            }
            let body = PresetBody {
                adjustments: p.adjustments,
                masks: p.masks,
                geometry: p.geometry,
            };
            validate_body(&body).map_err(|e| fehler(e.to_string()))?;
            presets.push(DefaultPreset {
                key: p.key,
                name: p.name,
                version_added: p.version_added,
                body,
            });
        }
        Ok(DefaultPresets {
            version: raw.version,
            presets,
        })
    }
}

/// Die eingebetteten Default-Presets (einmal gelesen). Die Datei wird per
/// Test geprueft; eine kaputte Datei ist ein Build-Fehler, kein Laufzeitfall.
pub fn default_presets() -> &'static DefaultPresets {
    static D: OnceLock<DefaultPresets> = OnceLock::new();
    D.get_or_init(|| {
        DefaultPresets::from_json(DEFAULT_PRESETS_JSON)
            .unwrap_or_else(|e| panic!("backend/schemas/default-presets.json ungueltig: {e}"))
    })
}

/// `builtin_key` des Default-Presets zum vorgeschlagenen Genre
/// (Smart-Suggestion sucht erst danach, dann nach dem Namen).
pub fn suggestion_key(g: Genre) -> &'static str {
    match g {
        Genre::Portrait => "portrait",
        Genre::Landschaft => "landscape",
        Genre::Stadt => "city",
        Genre::Natur => "nature",
        Genre::Tiere => "animals",
        Genre::Sport => "sport",
    }
}

/// Profil-Stand zum Anwenden (`PresetDialog.tsx:260-270`, Server
/// `_DEFAULT_GEOMETRY`): fehlende Geometrie = kein Crop, Winkel 0, keine
/// Linse, kein Profil, kein Override; Regler und Masken unveraendert (PV
/// bleibt `None`, wenn das Preset keine traegt).
pub fn profile_state(b: &PresetBody) -> ImageEditState {
    let g = b.geometry.clone().unwrap_or_default();
    ImageEditState {
        adjustments: b.adjustments.clone(),
        masks: b.masks.clone(),
        crop: g.crop,
        straighten_angle: g.straighten_angle,
        lens_correction: g.lens_correction,
        lens_profile_id: g.lens_profile_id,
        manual_lens_override: g.manual_lens_override,
    }
}

/// Namensteil von `PresetIn`: getrimmt 1..=80 Zeichen; gibt den getrimmten
/// Namen zurueck. Trim-Menge wie JS `name.trim()` (`PresetDialog.tsx:355`,
/// `js::trim`: U+FEFF zaehlt, U+0085 nicht).
pub fn validate_preset_name(name: &str) -> Result<String, PresetError> {
    let t = crate::js::trim(name);
    match t.chars().count() {
        0 => Err(PresetError::EmptyName),
        n if n > MAX_PRESET_NAME_CHARS => Err(PresetError::NameTooLong),
        _ => Ok(t.to_owned()),
    }
}

/// Werte-Pruefung eines Bodys wie `parse_profile_yaml` (Regler, Masken mit
/// Kappung je Art, Geometrie mit +-0,18), mit den N1-Texten.
pub fn validate_body(b: &PresetBody) -> Result<(), PresetError> {
    let text = |e: ProfileYamlError| PresetError::Invalid(e.to_string());
    b.adjustments
        .validate()
        .map_err(|e| text(ProfileYamlError::InvalidAdjustments(e)))?;
    validate_masks(&b.masks).map_err(|e| text(ProfileYamlError::InvalidMasks(e)))?;
    if let Some(g) = &b.geometry {
        g.validate()
            .map_err(|e| text(ProfileYamlError::InvalidGeometry(e)))?;
    }
    Ok(())
}

/// Windows-Geraetenamen (ohne Gross/Klein).
fn ist_geraetename(stem: &str) -> bool {
    let s = stem.to_ascii_uppercase();
    match s.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" => true,
        _ => {
            let b = s.as_bytes();
            b.len() == 4
                && (s.starts_with("COM") || s.starts_with("LPT"))
                && (b'1'..=b'9').contains(&b[3])
        }
    }
}

/// Vorschlag fuer den Exportnamen: `[^A-Za-z0-9_.-]+` -> `_` (JS-`\w` ist
/// ASCII, `PresetDialog.tsx:288`), + `.yaml`. Ist der Teil vor dem ersten
/// Punkt ein Windows-Geraetename (Windows reserviert auch `CON.txt`), kommt
/// `_` davor.
pub fn export_file_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 6);
    let mut in_lauf = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
            out.push(c);
            in_lauf = false;
        } else if !in_lauf {
            out.push('_');
            in_lauf = true;
        }
    }
    let stem = out.split('.').next().unwrap_or("");
    if ist_geraetename(stem) {
        out.insert(0, '_');
    }
    out.push_str(".yaml");
    out
}
