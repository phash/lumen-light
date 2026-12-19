//! Vertragstests: jede Marketplace-Fixture deserialisiert in die Wire-Typen und
//! kommt beim Serialisieren unveraendert zurueck (Naht zum Server, Spec „Schemas und Orakel“).

use lumen_core::presets::PresetBody;
use lumen_net::wire::{ApiError, Meta, PresetDownload, PresetPage, PresetSummary, PublishRequest};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

const META: &str = include_str!("../../../../schemas/fixtures/marketplace/meta.json");
const PRESET_WIRE: &str = include_str!("../../../../schemas/preset-wire.json");
const LIST: &str = include_str!("../../../../schemas/fixtures/marketplace/list.json");
const DETAIL: &str = include_str!("../../../../schemas/fixtures/marketplace/detail.json");
const DOWNLOAD: &str = include_str!("../../../../schemas/fixtures/marketplace/download.json");
const PUBLISH: &str = include_str!("../../../../schemas/fixtures/marketplace/publish-request.json");
const ERR_NAME: &str =
    include_str!("../../../../schemas/fixtures/marketplace/error-name-taken.json");
const ERR_SCHEMA: &str =
    include_str!("../../../../schemas/fixtures/marketplace/error-schema-too-new.json");

/// Deserialisiert, serialisiert zurueck und vergleicht mit dem Original (Schluessel und Werte).
fn roundtrip<T: DeserializeOwned + Serialize>(name: &str, text: &str) -> T {
    let wert: T = serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}"));
    let zurueck = serde_json::to_value(&wert).expect("serialisieren");
    let original: Value = serde_json::from_str(text).expect("Fixture ist JSON");
    assert_eq!(zurueck, original, "{name}: Roundtrip weicht ab");
    wert
}

#[test]
fn meta_fixture_und_preset_wire() {
    let meta: Meta = roundtrip("meta.json", META);
    assert_eq!(meta.api_version, 1);
    assert_eq!(meta.preset_schema_version, 1);
    assert_eq!(meta.min_client_version, semver::Version::new(0, 1, 0));
    let wire: Meta = roundtrip("preset-wire.json", PRESET_WIRE);
    assert_eq!(wire, meta);
}

#[test]
fn eigene_versionen_passen_zu_preset_wire() {
    let wire: Meta = serde_json::from_str(PRESET_WIRE).expect("preset-wire.json");
    assert_eq!(lumen_net::PRESET_SCHEMA_VERSION, wire.preset_schema_version);
    assert_eq!(lumen_net::API_VERSION, wire.api_version);
}

#[test]
fn liste_fixture() {
    let seite: PresetPage = roundtrip("list.json", LIST);
    assert_eq!(seite.items.len(), 2);
    assert_eq!(seite.next_cursor.as_deref(), Some("2"));
    let erstes = &seite.items[0];
    assert_eq!(erstes.genre.as_deref(), Some("nature"));
    assert_eq!(erstes.author.display_name, "Manuel");
    assert_eq!(erstes.downloads, 42);
    assert_eq!(erstes.groups, ["tone", "color", "detail", "masks"]);
    assert_eq!(seite.items[1].genre, None);
    assert_eq!(seite.items[1].description, None);
}

#[test]
fn liste_ohne_naechsten_cursor() {
    let mut v: Value = serde_json::from_str(LIST).expect("JSON");
    v["nextCursor"] = Value::Null;
    let text = serde_json::to_string(&v).expect("JSON");
    let seite: PresetPage = roundtrip("list.json (nextCursor null)", &text);
    assert_eq!(seite.next_cursor, None);
}

#[test]
fn detail_fixture() {
    let d: PresetSummary = roundtrip("detail.json", DETAIL);
    assert_eq!(d.id.to_string(), "3f2b8c1e-5a47-4d0e-9b6a-7c1d2e4f8a90");
    assert_eq!(d.schema_version, 1);
    assert!(d.preview_url.starts_with("/api/v1/marketplace/presets/"));
}

#[test]
fn download_fixture_mit_echtem_preset_body() {
    let d: PresetDownload = roundtrip("download.json", DOWNLOAD);
    assert_eq!(d.preset.name, "Macro Frisch");
    // Der Katalog prueft die Version selbst; der Body muss fuer Version 1 ein gueltiger PresetBody sein.
    let body: PresetBody = serde_json::from_value(d.body.clone()).expect("PresetBody");
    assert_eq!(body.masks.len(), 1);
    assert!(body.geometry.is_none());
}

#[test]
fn publish_fixture() {
    let p: PublishRequest = roundtrip("publish-request.json", PUBLISH);
    assert_eq!(p.schema_version, 1);
    let _: PresetBody = serde_json::from_value(p.body.clone()).expect("PresetBody");
}

#[test]
fn fehler_fixtures() {
    let e: ApiError = roundtrip("error-name-taken.json", ERR_NAME);
    assert_eq!(e.detail.code, "name_taken");
    assert_eq!(
        e.detail.message,
        "Du hast schon ein Preset mit diesem Namen."
    );
    let e: ApiError = roundtrip("error-schema-too-new.json", ERR_SCHEMA);
    assert_eq!(e.detail.code, "schema_too_new");
}

#[test]
fn schema_version_muss_ganzzahl_sein() {
    let mut v: Value = serde_json::from_str(DOWNLOAD).expect("JSON");
    v["schemaVersion"] = serde_json::json!(1.0);
    assert!(serde_json::from_value::<PresetDownload>(v.clone()).is_err());
    v["schemaVersion"] = serde_json::json!("1");
    assert!(serde_json::from_value::<PresetDownload>(v).is_err());
}

#[test]
fn neuere_schema_version_ist_kein_fehler() {
    let mut v: Value = serde_json::from_str(DOWNLOAD).expect("JSON");
    v["schemaVersion"] = serde_json::json!(7);
    v["body"] = serde_json::json!({ "kuenftig": true });
    let d: PresetDownload = serde_json::from_value(v).expect("neuere Version laesst sich lesen");
    assert_eq!(d.preset.schema_version, 7);
}

#[test]
fn unbekannte_felder_werden_toleriert() {
    let mut v: Value = serde_json::from_str(DETAIL).expect("JSON");
    v["neuesFeld"] = serde_json::json!(1);
    let _: PresetSummary = serde_json::from_value(v).expect("vorwaertskompatibel");
}
