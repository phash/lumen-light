//! `backend/schemas/adjustments.schema.json` gegen die Rust-Typen: Namen,
//! Grenzen und Standardwerte (wie backend/tests/test_schema_sync.py).
use std::collections::BTreeSet;

use lumen_core::adjustments::{
    ADJUSTMENTS, Adjustments, DESKTOP_ADJUSTMENTS, HslAxis, HslChannel, TONE_CURVE_MAX_POINTS,
    TONE_CURVE_MIN_POINTS,
};
use serde_json::{Value, json};

const SCHEMA: &str = include_str!("../../../../backend/schemas/adjustments.schema.json");

fn schema() -> Value {
    serde_json::from_str(SCHEMA).expect("Schema ist gueltiges JSON")
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object().expect("Objekt").keys().cloned().collect()
}

#[test]
fn schema_passt_zu_struct() {
    let s = schema();
    let props = &s["properties"];
    assert_eq!(s["additionalProperties"], false);

    // Eigenschaftsnamen == serde-Namen von Adjustments (19).
    let wire = serde_json::to_value(Adjustments::new_image()).unwrap();
    assert_eq!(keys(props), keys(&wire));
    assert_eq!(keys(props).len(), 19);

    // Skalare: Grenzen und Standardwert wie ADJUSTMENTS und DESKTOP_ADJUSTMENTS.
    for def in ADJUSTMENTS.iter().chain(&DESKTOP_ADJUSTMENTS) {
        let p = &props[def.key.wire_name()];
        let ctx = def.key.wire_name();
        assert_eq!(p["type"], "number", "{ctx}");
        assert_eq!(p["minimum"].as_f64(), Some(def.min), "{ctx}: minimum");
        assert_eq!(p["maximum"].as_f64(), Some(def.max), "{ctx}: maximum");
        assert_eq!(p["default"].as_f64(), Some(def.default), "{ctx}: default");
    }
    let scalar_props: BTreeSet<String> = keys(props)
        .into_iter()
        .filter(|k| !["processVersion", "hsl", "toneCurve"].contains(&k.as_str()))
        .collect();
    let scalar_defs: BTreeSet<String> = ADJUSTMENTS
        .iter()
        .chain(&DESKTOP_ADJUSTMENTS)
        .map(|d| d.key.wire_name().to_owned())
        .collect();
    assert_eq!(scalar_props, scalar_defs);

    // Die Desktop-Felder sind optional (alte Edit-States und Presets bleiben gueltig),
    // die 14 Web-Regler bleiben Pflicht.
    let required = s["required"].as_array().unwrap();
    for def in &DESKTOP_ADJUSTMENTS {
        assert!(
            !required.contains(&json!(def.key.wire_name())),
            "{:?} darf nicht Pflicht sein",
            def.key
        );
    }
    for def in &ADJUSTMENTS {
        assert!(
            required.contains(&json!(def.key.wire_name())),
            "{:?}",
            def.key
        );
    }

    // processVersion: null oder 1|2, Standard null, nicht Pflicht.
    let pv = &props["processVersion"];
    assert_eq!(pv["default"], Value::Null);
    assert_eq!(pv["oneOf"][1]["enum"], json!([1, 2]));
    let required = s["required"].as_array().unwrap();
    assert!(!required.contains(&json!("processVersion")));
    assert!(!required.contains(&json!("hsl")));
    assert!(!required.contains(&json!("toneCurve")));

    // HSL: Kanalnamen == HslChannel::ALL, Grenzen -1..1, Standard 0.
    let axis = &s["$defs"]["HslAxis"];
    assert_eq!(axis["additionalProperties"], false);
    let channels: BTreeSet<String> = HslChannel::ALL
        .iter()
        .map(|c| c.wire_name().to_owned())
        .collect();
    assert_eq!(keys(&axis["properties"]), channels);
    assert_eq!(
        keys(&axis["properties"]),
        keys(&serde_json::to_value(HslAxis::default()).unwrap())
    );
    for ch in HslChannel::ALL {
        let p = &axis["properties"][ch.wire_name()];
        assert_eq!(p["minimum"], -1, "{ch:?}");
        assert_eq!(p["maximum"], 1, "{ch:?}");
        assert_eq!(p["default"], 0, "{ch:?}");
    }
    let hsl = &s["$defs"]["HslAdjustments"];
    assert_eq!(
        keys(&hsl["properties"]),
        ["hue", "saturation", "luminance"]
            .map(String::from)
            .into_iter()
            .collect()
    );

    // Tonkurve: 2..8 Punkte, x/y in 0..1.
    let points = &s["$defs"]["ToneCurve"]["properties"]["points"];
    assert_eq!(
        points["minItems"].as_u64(),
        Some(TONE_CURVE_MIN_POINTS as u64)
    );
    assert_eq!(
        points["maxItems"].as_u64(),
        Some(TONE_CURVE_MAX_POINTS as u64)
    );
    let point = &s["$defs"]["ToneCurvePoint"];
    assert_eq!(point["required"], json!(["x", "y"]));
    for c in ["x", "y"] {
        assert_eq!(point["properties"][c]["minimum"], 0, "{c}");
        assert_eq!(point["properties"][c]["maximum"], 1, "{c}");
    }
}
