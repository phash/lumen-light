//! WIT-Paket `lumen:plugin`. Jede Minor-Version hat einen eigenen Ordner.
//!
//! Dazu die Rust-Typen, die Host und Plugins gemeinsam brauchen: der
//! zweisprachige Text [`LocalizedStr`] und die deklarativen Panels in [`ui`].

pub mod ui;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Ordner der WIT-Dateien fuer API 0.1, relativ zum Crate.
pub const WIT_DIR_0_1: &str = "wit/since_v0.1.0";

// Kein Doc-Kommentar am Typ: schemars uebernimmt ihn als `description` ins
// Manifest-Schema, das byte-gleich bleiben muss. WIT: `record localized`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LocalizedStr {
    pub en: String,
    pub de: Option<String>,
}
