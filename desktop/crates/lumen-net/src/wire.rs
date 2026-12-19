//! Wire-Format des Marketplace (camelCase, Spec „Wire-Format Preset“).
//!
//! Vertragstest: `tests/wire_fixtures.rs` gegen `schemas/fixtures/marketplace/*.json`.
//! Unbekannte Felder werden toleriert (neuere Server); Zahlen sind streng ganzzahlig.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// `GET /api/v1/meta`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub api_version: u32,
    pub preset_schema_version: u32,
    pub min_client_version: semver::Version,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Author {
    pub display_name: String,
}

/// Eintrag der Liste und Detail (ohne `body`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetSummary {
    pub id: Uuid,
    pub name: String,
    pub genre: Option<String>,
    pub description: Option<String>,
    pub author: Author,
    /// RFC 3339, unveraendert vom Server.
    pub published_at: String,
    pub downloads: u64,
    pub schema_version: u32,
    pub groups: Vec<String>,
    /// Relativer Pfad auf demselben Server.
    pub preview_url: String,
}

/// `GET /api/v1/marketplace/presets`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetPage {
    pub items: Vec<PresetSummary>,
    pub next_cursor: Option<String>,
}

/// `GET /api/v1/marketplace/presets/{id}/download`.
///
/// `body` bleibt rohes JSON: der Katalog prueft `schemaVersion` selbst (neuere Version = `Newer`,
/// kein stilles Verwerfen von Feldern).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresetDownload {
    #[serde(flatten)]
    pub preset: PresetSummary,
    pub body: serde_json::Value,
}

/// Teil `preset` des Veroeffentlichens (Task 10/11).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishRequest {
    pub name: String,
    pub genre: Option<String>,
    pub description: Option<String>,
    pub schema_version: u32,
    pub groups: Vec<String>,
    pub body: serde_json::Value,
}

/// Fehlerantwort des Servers: `{"detail": {"code": "...", "message": "..."}}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub detail: ApiErrorDetail,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiErrorDetail {
    pub code: String,
    pub message: String,
}

/// `GET`/`PATCH /api/v1/auth/me/profile`. `handle` ist der oeffentliche Autorenname; nie E-Mail.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: Uuid,
    pub handle: Option<String>,
    pub bio: Option<String>,
}

/// Eintrag von `GET /api/v1/auth/me/published-presets` (eigene Presets, `public` oder `hidden`).
/// `body` und weitere Felder des Servers werden hier nicht gebraucht und ignoriert.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnPreset {
    pub id: Uuid,
    pub name: String,
    /// `public` oder `hidden`.
    pub status: String,
    pub genre: Option<String>,
    pub description: Option<String>,
    pub schema_version: u32,
    pub groups: Vec<String>,
    pub download_count: u64,
    pub report_count: u64,
    /// RFC 3339, unveraendert vom Server.
    pub published_at: String,
}
