//! JSON-Schema der Begleitdatei (`schemas/lumen-sidecar.schema.json`,
//! Builder-Ruling 1). Neu schreiben: `LUMEN_BLESS=1 cargo test -p
//! lumen-sidecar --test schema`.

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::Value;

fn schema_path() -> PathBuf {
    common::repo_root().join("schemas/lumen-sidecar.schema.json")
}

fn rendered() -> String {
    serde_json::to_string_pretty(&lumen_sidecar::json_schema()).unwrap() + "\n"
}

#[test]
fn schema_ist_aktuell() {
    let p = schema_path();
    if std::env::var_os("LUMEN_BLESS").is_some() {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, rendered()).unwrap();
        return;
    }
    let on_disk = std::fs::read_to_string(&p)
        .expect("schemas/lumen-sidecar.schema.json fehlt (LUMEN_BLESS=1)");
    assert_eq!(
        on_disk,
        rendered(),
        "Schema veraltet: LUMEN_BLESS=1 cargo test -p lumen-sidecar --test schema"
    );
}

/// Alle Definitionen, die von `schema` aus ueber `$ref` erreichbar sind.
fn reachable_defs(root: &Value, schema: &Value, out: &mut BTreeSet<String>) {
    match schema {
        Value::Object(map) => {
            if let Some(Value::String(r)) = map.get("$ref") {
                let name = r.strip_prefix("#/$defs/").expect("nur lokale $defs");
                if out.insert(name.to_owned()) {
                    reachable_defs(root, &root["$defs"][name], out);
                }
            }
            for v in map.values() {
                reachable_defs(root, v, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| reachable_defs(root, v, out)),
        _ => {}
    }
}

/// Alle Objekt-Schemata in `schema` (auch in `oneOf`-Zweigen), ohne `$ref`
/// zu folgen.
fn object_schemas<'a>(schema: &'a Value, out: &mut Vec<&'a Value>) {
    match schema {
        Value::Object(map) => {
            if map.contains_key("properties") || map.get("type") == Some(&"object".into()) {
                out.push(schema);
            }
            for v in map.values() {
                object_schemas(v, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| object_schemas(v, out)),
        _ => {}
    }
}

#[test]
fn deny_unknown_fields_ueberall_im_schema() {
    let root = lumen_sidecar::json_schema();
    let edit_state = &root["properties"]["editState"];
    assert!(edit_state.is_object(), "editState fehlt im Schema");
    let mut defs = BTreeSet::new();
    reachable_defs(&root, edit_state, &mut defs);

    let mut with_objects = BTreeSet::new();
    for name in &defs {
        let mut objs = Vec::new();
        object_schemas(&root["$defs"][name.as_str()], &mut objs);
        for o in &objs {
            assert_eq!(
                o["additionalProperties"],
                Value::Bool(false),
                "{name}: Objekt ohne additionalProperties: false"
            );
        }
        if !objs.is_empty() {
            with_objects.insert(name.as_str());
        }
    }
    // Genau die Typen mit `#[serde(deny_unknown_fields)]` unter `ImageEditState`.
    let expected: BTreeSet<&str> = [
        "ImageEditState",
        "Adjustments",
        "HslAdjustments",
        "HslAxis",
        "ToneCurve",
        "ToneCurvePoint",
        "PresetMask",
        "LinearMask",
        "RadialMask",
        "PointUv",
        "LocalAdjustments",
        "CropRect",
        "LensCorrection",
    ]
    .into_iter()
    .collect();
    assert_eq!(with_objects, expected);
}

#[test]
fn oben_und_bild_offen_fuer_zusaetze() {
    // Unbekannte Schluessel oben und in `image` werden ignoriert (Versionierung).
    let root = lumen_sidecar::json_schema();
    assert_ne!(root["additionalProperties"], Value::Bool(false));
    let image = &root["$defs"]["ImageRef"];
    assert!(image["properties"]["fingerprint"].is_object());
    assert_ne!(image["additionalProperties"], Value::Bool(false));
    assert_eq!(
        root["properties"]["lumenSidecar"]["const"],
        serde_json::json!(1)
    );
}

#[test]
fn desktop_felder_optional_mit_standard() {
    // N5 (Ruling 6): beide Felder optional, Standard 0 bzw. 0,5.
    let s = lumen_sidecar::json_schema();
    let adj = &s["$defs"]["Adjustments"];
    let required: Vec<&str> = adj["required"]
        .as_array()
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for (name, default) in [("noiseReductionColor", 0.0), ("noiseReductionDetail", 0.5)] {
        let p = &adj["properties"][name];
        assert_eq!(p["type"], "number", "{name}");
        assert_eq!(p["default"].as_f64(), Some(default), "{name}");
        assert!(!required.contains(&name), "{name} darf nicht Pflicht sein");
    }
}
