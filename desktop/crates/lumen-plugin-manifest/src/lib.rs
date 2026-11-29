//! Manifest-, Paket- und Signaturformat fuer Lumen-Plugins (ohne Host).

pub mod caps;
mod error;
pub mod expr;
pub mod ids;
pub mod license;
pub mod model;
mod paths;
pub mod signatures;
pub mod text;
mod validate;

pub use error::{HINT_QUOTE_CAPS, ManifestError, SUPPORTED_SCHEMA};
pub use model::*;
pub use paths::{PathRejection, check_package_path, check_path_set};
pub use validate::{Origin, validate};

/// Parst `lumen-plugin.toml` (nur Syntax und Struktur, keine Semantik).
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest, ManifestError> {
    let text = std::str::from_utf8(bytes).map_err(|_| ManifestError::NotUtf8)?;
    // Erst die Schema-Version: ein neueres Manifest hat oft neue Felder, die
    // `deny_unknown_fields` sonst als unverstaendlichen Toml-Fehler meldet.
    if let Ok(t) = toml::from_str::<toml::Table>(text)
        && let Some(n) = t.get("schema").and_then(toml::Value::as_integer)
        && n != i64::from(SUPPORTED_SCHEMA)
    {
        return Err(ManifestError::UnsupportedSchema(
            u32::try_from(n).unwrap_or(if n < 0 { 0 } else { u32::MAX }),
        ));
    }
    let m: Manifest = toml::from_str(text).map_err(|e| ManifestError::Toml {
        msg: e.message().to_string(),
        hint: None,
    })?;
    // Ungequotete Rechte-Namen werden in TOML zu Untertabellen (`image = { process = … }`).
    for (k, v) in &m.capabilities {
        if v.is_table() && !caps::is_capability(k) {
            return Err(ManifestError::Toml {
                msg: format!("unbekanntes Recht `{k}`"),
                hint: Some(HINT_QUOTE_CAPS),
            });
        }
    }
    Ok(m)
}

/// JSON-Schema fuer `lumen-plugin.toml` (eingecheckt unter `schemas/`).
pub fn json_schema() -> serde_json::Value {
    let mut s =
        serde_json::to_value(schemars::schema_for!(Manifest)).expect("Schema serialisierbar");
    s["$id"] = "https://lumen.mr-development.de/schemas/lumen-plugin-1.json".into();
    s
}

/// Liefert den ```toml-Block der Spec, dessen erste Zeile `first_line` ist
/// (Sync-Tests zwischen Spec und Code).
#[doc(hidden)]
pub fn spec_toml_block(spec: &str, first_line: &str) -> String {
    spec_block(spec, "toml", first_line)
}

/// Wie `spec_toml_block`, fuer beliebige Sprache (`wit`, `toml`).
#[doc(hidden)]
pub fn spec_block(spec: &str, lang: &str, first_line: &str) -> String {
    let fence = format!("```{lang}");
    let mut lines = spec.lines();
    while let Some(l) = lines.next() {
        if l.trim_end() == fence {
            let body: Vec<&str> = lines
                .by_ref()
                .take_while(|l| !l.starts_with("```"))
                .collect();
            if body.first().map(|f| f.trim_end()) == Some(first_line) {
                return body.join("\n") + "\n";
            }
        }
    }
    panic!("kein ```{lang}-Block mit erster Zeile {first_line:?} in der Spec");
}
