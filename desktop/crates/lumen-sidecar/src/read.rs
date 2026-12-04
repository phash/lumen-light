//! Lesen einer Begleitdatei in Stufen (Spec „Versionierung“). „Neuer“ und
//! „defekt“ werden nicht an serde-Fehlertexten unterschieden:
//!
//! 1. ganze Datei als `serde_json::Value`; kein JSON -> defekt
//! 2. `lumenSidecar` fehlt, keine Ganzzahl oder < 1 -> defekt; > 1 -> neuer
//! 3. `editState` rekursiv gegen die bekannten Schluessel aus dem erzeugten
//!    Schema (Objekte mit `additionalProperties: false`): unbekannter
//!    Schluessel irgendwo -> neuer. Derselbe Gang findet Listen, wo das
//!    Schema nur ein Objekt kennt (serde liest Structs auch aus Listen, eine
//!    leere Liste wuerde sonst still zum Standard-Stand) -> defekt. Ein
//!    Tag-Wert (Zeichenkette) einer getaggten Union, den kein Zweig kennt
//!    (`masks[].type` = `"raster"`), -> neuer (N4, Naht c).
//! 4. streng typisiert lesen, `Validate`, `normalized()`; jeder Fehler -> defekt

use std::sync::OnceLock;

use lumen_core::validate::Validate;
use serde_json::{Map, Value};

use crate::format::{SIDECAR_VERSION, SidecarFile, WireIn, json_schema};

/// Ergebnis von `parse`. `Ok` ist gross, aber `Parsed` entsteht einmal je
/// gelesener Datei und wird sofort ausgepackt; ein `Box` waere nur Laerm an
/// jeder Musterstelle (Interface laut Plan Task 2).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    /// Gelesen, geprueft, `editState` normalisiert.
    Ok(SidecarFile),
    /// Aus einer neueren Lumen-Version: nie ueberschreiben.
    Newer,
    /// Kaputt; der Text ist nur fuer Protokolle.
    Corrupt(String),
}

/// Liest die Bytes einer Begleitdatei (ohne Bezug zum Foto).
pub fn parse(bytes: &[u8]) -> Parsed {
    // Stufe 1
    let value: Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(e) => return Parsed::Corrupt(format!("kein JSON: {e}")),
    };
    let Some(top) = value.as_object() else {
        return Parsed::Corrupt("kein JSON-Objekt".to_owned());
    };
    // Stufe 2
    let version = match top.get("lumenSidecar") {
        None => return Parsed::Corrupt("lumenSidecar fehlt".to_owned()),
        Some(v) => match (v.as_u64(), v.as_i64()) {
            (Some(n), _) => n,
            (None, Some(_)) => return Parsed::Corrupt("lumenSidecar < 1".to_owned()),
            (None, None) => return Parsed::Corrupt(format!("lumenSidecar ungueltig: {v}")),
        },
    };
    if version < 1 {
        return Parsed::Corrupt("lumenSidecar < 1".to_owned());
    }
    if version > SIDECAR_VERSION {
        return Parsed::Newer;
    }
    // Stufe 3
    if let Some(edit) = top.get("editState") {
        let schema = known_keys_schema();
        let mut found = Findings::default();
        walk(
            schema,
            edit,
            &[&schema["properties"]["editState"]],
            "editState",
            &mut found,
        );
        if found.unknown_key {
            return Parsed::Newer;
        }
        if let Some(path) = found.list_for_object {
            return Parsed::Corrupt(format!("{path}: Liste statt Objekt"));
        }
    }
    // Stufe 4
    let wire: WireIn = match serde_json::from_value(value) {
        Ok(w) => w,
        Err(e) => return Parsed::Corrupt(e.to_string()),
    };
    if let Err(e) = wire.edit_state.validate() {
        return Parsed::Corrupt(e.to_string());
    }
    Parsed::Ok(SidecarFile {
        writer: wire.writer,
        saved_at: wire.saved_at,
        image: wire.image,
        edit_state: wire.edit_state.normalized(),
    })
}

fn known_keys_schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(json_schema)
}

/// Loest `$ref`, `oneOf`, `anyOf` und `allOf` zu den einzelnen Teilschemata auf.
fn expand<'a>(root: &'a Value, schema: &'a Value, out: &mut Vec<&'a Value>) {
    let Some(map) = schema.as_object() else {
        return;
    };
    if let Some(Value::String(r)) = map.get("$ref") {
        if let Some(name) = r.strip_prefix("#/$defs/") {
            expand(root, &root["$defs"][name], out);
        }
        return;
    }
    let mut combined = false;
    for key in ["oneOf", "anyOf", "allOf"] {
        if let Some(Value::Array(branches)) = map.get(key) {
            combined = true;
            for b in branches {
                expand(root, b, out);
            }
        }
    }
    if !combined || map.contains_key("properties") {
        out.push(schema);
    }
}

/// Passt ein Objekt-Zweig zum Wert? Eigenschaften mit `const` im Schema
/// (Masken-`type`) muessen im Wert gleich sein.
fn branch_matches(branch: &Map<String, Value>, obj: &Map<String, Value>) -> bool {
    let Some(Value::Object(props)) = branch.get("properties") else {
        return true;
    };
    props.iter().all(|(k, p)| match p.get("const") {
        Some(c) => obj.get(k) == Some(c),
        None => true,
    })
}

/// Schluessel einer getaggten Union: alle (mindestens zwei) Objekt-Zweige
/// tragen unter ihm eine `const`-Eigenschaft (heute `masks[].type`).
fn tag_key<'a>(branches: &[&'a Map<String, Value>]) -> Option<&'a str> {
    let (first, rest) = branches.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let Some(Value::Object(props)) = first.get("properties") else {
        return None;
    };
    props
        .iter()
        .filter(|(_, p)| p.get("const").is_some())
        .map(|(k, _)| k.as_str())
        .find(|k| {
            rest.iter().all(|b| {
                b.get("properties")
                    .and_then(|p| p.get(*k))
                    .is_some_and(|p| p.get("const").is_some())
            })
        })
}

/// Naht c (N4): ein Tag-Wert als Zeichenkette, den kein Zweig kennt, stammt
/// aus einer neueren Version (z. B. `{"type":"raster",…}`). Tag keine
/// Zeichenkette oder fehlend: kein Befund hier, Stufe 4 meldet „defekt“.
fn unknown_tag(branches: &[&Map<String, Value>], obj: &Map<String, Value>) -> bool {
    let Some(key) = tag_key(branches) else {
        return false;
    };
    let Some(tag @ Value::String(_)) = obj.get(key) else {
        return false;
    };
    !branches.iter().any(|b| {
        b.get("properties")
            .and_then(|p| p.get(key))
            .and_then(|p| p.get("const"))
            == Some(tag)
    })
}

/// serde-`alias`e in `lumen_core` (Pydantic-snake_case, `populate_by_name`).
/// Das Schema kennt nur die camelCase-Namen; diese Schreibweisen sind fuer
/// serde bekannt und duerfen in Stufe 3 nicht als „neuer“ gelten. Muss zu den
/// `#[serde(alias = ...)]` in `edit_state.rs` und `lens.rs` passen (Test
/// `pydantic_namen_werden_gelesen`).
const SERDE_ALIASES: [(&str, &str); 6] = [
    ("straighten_angle", "straightenAngle"),
    ("lens_correction", "lensCorrection"),
    ("lens_profile_id", "lensProfileId"),
    ("manual_lens_override", "manualLensOverride"),
    ("tca_r", "tcaR"),
    ("tca_b", "tcaB"),
];

fn canonical_key(k: &str) -> &str {
    SERDE_ALIASES
        .iter()
        .find(|(alias, _)| *alias == k)
        .map_or(k, |(_, name)| name)
}

#[derive(Default)]
struct Findings {
    unknown_key: bool,
    /// Pfad der ersten Liste an einer Stelle, die nur Objekte zulaesst.
    list_for_object: Option<String>,
}

/// Stufe 3: sucht Schluessel, die keins der passenden strengen
/// Objekt-Schemata kennt, und Listen an Objekt-Stellen. Andere Typfehler
/// zaehlen hier nicht (die meldet Stufe 4).
fn walk(root: &Value, value: &Value, schemas: &[&Value], path: &str, found: &mut Findings) {
    let mut expanded = Vec::new();
    for s in schemas {
        expand(root, s, &mut expanded);
    }
    let objects: Vec<&Map<String, Value>> = expanded
        .iter()
        .filter_map(|s| s.as_object())
        .filter(|s| s.contains_key("properties"))
        .collect();
    match value {
        Value::Object(obj) => {
            if unknown_tag(&objects, obj) {
                found.unknown_key = true;
                return;
            }
            let matching: Vec<&Map<String, Value>> = objects
                .iter()
                .copied()
                .filter(|b| branch_matches(b, obj))
                .collect();
            let candidates = if matching.is_empty() {
                objects
            } else {
                matching
            };
            if candidates.is_empty() {
                return;
            }
            let strict = candidates
                .iter()
                .all(|c| c.get("additionalProperties") == Some(&Value::Bool(false)));
            for (k, v) in obj {
                let children: Vec<&Value> = candidates
                    .iter()
                    .filter_map(|c| {
                        let props = c.get("properties")?;
                        props.get(k).or_else(|| props.get(canonical_key(k)))
                    })
                    .collect();
                if children.is_empty() {
                    found.unknown_key |= strict;
                } else {
                    walk(root, v, &children, &format!("{path}.{k}"), found);
                }
            }
        }
        Value::Array(items) => {
            let item_schemas: Vec<&Value> =
                expanded.iter().filter_map(|s| s.get("items")).collect();
            if item_schemas.is_empty() {
                if !objects.is_empty() && found.list_for_object.is_none() {
                    found.list_for_object = Some(path.to_owned());
                }
                return;
            }
            for (i, v) in items.iter().enumerate() {
                walk(root, v, &item_schemas, &format!("{path}[{i}]"), found);
            }
        }
        _ => {}
    }
}
