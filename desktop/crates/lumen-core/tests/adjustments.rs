//! `adjustments` gegen die Referenzvektoren aus `frontend/scripts/vectors/adjustments.ts`.
mod common;

use common::{Fixture, assert_close, cases, json_eq, num};
use lumen_core::adjustments::{
    ADJUSTMENTS, AdjustmentDefinition, AdjustmentGroup, AdjustmentKey, Adjustments,
    CURRENT_PROCESS_VERSION, DESKTOP_ADJUSTMENTS, HSL_HUE_GAIN, HSL_LUM_GAIN, HSL_SIGMA,
    HslAdjustments, HslAxis, HslAxisKind, HslChannel, LEGACY_PROCESS_VERSION, LOCAL_CONTRAST_GAIN,
    ProcessVersion, TONE_CURVE_MAX_POINTS, TONE_CURVE_MIN_POINTS, ToneCurve, ToneCurvePoint,
    adjustments_by_group, clamp_adjustment, explicit_process_version_json, format_adjustment_value,
    is_at_default, is_hsl_neutral, is_tone_curve_identity, normalize_process_version,
    normalize_process_version_json,
};
use lumen_core::mask::MaskKind;
use lumen_core::validate::{Validate, ValidationError};
use serde_json::{Value, json};

fn fx() -> Fixture {
    fixture!("adjustments")
}

fn key_of(c: &common::Case) -> AdjustmentKey {
    let s = c.input["key"].as_str().expect("key");
    AdjustmentKey::from_wire(s).unwrap_or_else(|| panic!("{}: unbekannter Schluessel {s}", c.name))
}

/// HSL aus dem Fixture-Format (Zahlen koennen "NaN"/"Infinity" sein).
fn hsl_from(v: &Value) -> Option<HslAdjustments> {
    if v.is_null() {
        return None;
    }
    let mut hsl = HslAdjustments::default();
    for (kind, name) in [
        (HslAxisKind::Hue, "hue"),
        (HslAxisKind::Saturation, "saturation"),
        (HslAxisKind::Luminance, "luminance"),
    ] {
        for ch in HslChannel::ALL {
            hsl.axis_mut(kind).set(ch, num(&v[name][ch.wire_name()]));
        }
    }
    Some(hsl)
}

fn curve_from(v: &Value) -> Option<ToneCurve> {
    if v.is_null() {
        return None;
    }
    let points = v["points"]
        .as_array()
        .expect("points")
        .iter()
        .map(|p| ToneCurvePoint {
            x: num(&p["x"]),
            y: num(&p["y"]),
        })
        .collect();
    Some(ToneCurve { points })
}

/// Tabelle Feld fuer Feld gegen den Vektor-Fall `name`; `keys` = erwartete Reihenfolge.
fn tabelle_wie_ts(name: &str, defs: &[AdjustmentDefinition], keys: &[AdjustmentKey]) {
    let f = fx();
    let c = cases(&f, name)[0];
    let table = c.output.as_array().expect("Tabelle");
    assert_eq!(table.len(), defs.len(), "{name}");
    assert_eq!(keys.len(), defs.len(), "{name}");
    for (i, (def, want)) in defs.iter().zip(table).enumerate() {
        let ctx = format!("{name}[{i}]");
        assert_eq!(def.key, keys[i], "{ctx}: Reihenfolge");
        assert_eq!(def.key.definition(), def, "{ctx}: definition()");
        assert_eq!(def.key.wire_name(), want["key"], "{ctx}");
        assert_eq!(def.label, want["label"], "{ctx}");
        assert_eq!(def.group.label(), want["group"], "{ctx}");
        assert_eq!(def.tooltip, want["tooltip"], "{ctx}");
        assert_close(def.min, num(&want["min"]), 0.0, &ctx);
        assert_close(def.max, num(&want["max"]), 0.0, &ctx);
        assert_close(def.step, num(&want["step"]), 0.0, &ctx);
        assert_close(def.default, num(&want["default"]), 0.0, &ctx);
    }
}

#[test]
fn definitionen_wie_ts() {
    tabelle_wie_ts("ADJUSTMENTS", &ADJUSTMENTS, &AdjustmentKey::ALL);
}

#[test]
fn desktop_tabelle_wie_ts() {
    tabelle_wie_ts(
        "DESKTOP_ADJUSTMENTS",
        &DESKTOP_ADJUSTMENTS,
        &AdjustmentKey::DESKTOP,
    );
    for d in &DESKTOP_ADJUSTMENTS {
        assert_eq!(d.group, AdjustmentGroup::Detail, "{:?}", d.key);
    }
}

#[test]
fn every_ist_all_plus_desktop() {
    assert_eq!(AdjustmentKey::EVERY.len(), 16);
    assert_eq!(AdjustmentKey::EVERY[..14], AdjustmentKey::ALL);
    assert_eq!(AdjustmentKey::EVERY[14..], AdjustmentKey::DESKTOP);
    assert_eq!(
        AdjustmentKey::DESKTOP,
        [
            AdjustmentKey::NoiseReductionColor,
            AdjustmentKey::NoiseReductionDetail
        ]
    );
    for k in AdjustmentKey::DESKTOP {
        assert!(
            !AdjustmentKey::ALL.contains(&k),
            "{k:?} ist kein Web-Regler"
        );
        assert!(
            !ADJUSTMENTS.iter().any(|d| d.key == k),
            "{k:?} nicht in ADJUSTMENTS"
        );
    }
}

#[test]
fn alle_vektoren() {
    // clamp/isAtDefault/format laufen ueber alle 16 Regler, auch die Desktop-Felder.
    let f = fx();
    for name in ["clampAdjustment", "isAtDefault", "formatAdjustmentValue"] {
        let keys: std::collections::BTreeSet<&str> = cases(&f, name)
            .iter()
            .map(|c| c.input["key"].as_str().expect("key"))
            .collect();
        for k in AdjustmentKey::EVERY {
            assert!(keys.contains(k.wire_name()), "{name}: {k:?} fehlt");
        }
        assert_eq!(keys.len(), 16, "{name}");
    }
}

#[test]
fn desktop_felder_grenzen_und_standard() {
    // Fehlende Felder: 0 und 0,5 (alte Edit-States und Presets bleiben gueltig).
    let a: Adjustments = serde_json::from_str(r#"{"exposure":0.5}"#).unwrap();
    assert_eq!(a.noise_reduction_color, 0.0);
    assert_eq!(a.noise_reduction_detail, 0.5);
    assert_eq!(a.get(AdjustmentKey::NoiseReductionDetail), 0.5);
    let n = Adjustments::new_image();
    assert_eq!(
        (n.noise_reduction_color, n.noise_reduction_detail),
        (0.0, 0.5)
    );

    assert_eq!(
        clamp_adjustment(AdjustmentKey::NoiseReductionDetail, f64::NAN),
        0.5
    );
    assert_eq!(
        clamp_adjustment(AdjustmentKey::NoiseReductionColor, 1.5),
        1.0
    );
    assert_eq!(
        clamp_adjustment(AdjustmentKey::NoiseReductionColor, -0.2),
        0.0
    );
    for (bad, k) in [
        (1.5, AdjustmentKey::NoiseReductionDetail),
        (-0.1, AdjustmentKey::NoiseReductionDetail),
        (1.5, AdjustmentKey::NoiseReductionColor),
    ] {
        let mut a = Adjustments::new_image();
        a.set(k, bad);
        match a.validate() {
            Err(ValidationError::OutOfRange { field, .. }) => {
                assert_eq!(field, k.wire_name(), "{bad}");
            }
            other => panic!("{k:?} {bad}: erwartet OutOfRange, bekommen {other:?}"),
        }
    }
    let mut a = Adjustments::new_image();
    a.noise_reduction_detail = f64::NAN;
    assert!(matches!(
        a.validate(),
        Err(ValidationError::NotFinite { ref field }) if field == "noiseReductionDetail"
    ));
    assert!(is_at_default(AdjustmentKey::NoiseReductionDetail, 0.5));
    assert!(!is_at_default(AdjustmentKey::NoiseReductionDetail, 0.0));
    assert!(is_at_default(AdjustmentKey::NoiseReductionColor, 0.0));
    assert_eq!(
        format_adjustment_value(AdjustmentKey::NoiseReductionDetail, 0.5),
        "50"
    );
    assert_eq!(
        AdjustmentKey::from_wire("noiseReductionColor"),
        Some(AdjustmentKey::NoiseReductionColor)
    );
    assert_eq!(
        AdjustmentKey::from_wire("noiseReductionDetail"),
        Some(AdjustmentKey::NoiseReductionDetail)
    );
}

#[test]
fn klemmen_wie_ts() {
    let f = fx();
    for c in cases(&f, "clampAdjustment") {
        let got = clamp_adjustment(key_of(c), num(&c.input["value"]));
        let want = num(&c.output);
        assert_close(got, want, 0.0, &c.name);
        assert_eq!(
            got.is_sign_negative(),
            want.is_sign_negative(),
            "{}: Vorzeichen",
            c.name
        );
    }
}

#[test]
fn standardwert_wie_ts() {
    let f = fx();
    for c in cases(&f, "isAtDefault") {
        let got = is_at_default(key_of(c), num(&c.input["value"]));
        assert_eq!(Value::Bool(got), c.output, "{}", c.name);
    }
}

#[test]
fn anzeige_wie_ts() {
    let f = fx();
    for c in cases(&f, "formatAdjustmentValue") {
        let got = format_adjustment_value(key_of(c), num(&c.input["value"]));
        assert_eq!(got, c.output.as_str().expect("Text"), "{}", c.name);
    }
}

#[test]
fn prozessversion_wie_ts() {
    let f = fx();
    let missing = Value::Null;
    for c in cases(&f, "normalizeProcessVersion") {
        let v = c.input.get("value").unwrap_or(&missing);
        let got = normalize_process_version_json(v);
        assert_eq!(json!(u8::from(got)), c.output, "{}", c.name);
    }
    for c in cases(&f, "explicitProcessVersion") {
        let v = c.input.get("value").unwrap_or(&missing);
        let got = explicit_process_version_json(v).map(u8::from);
        assert_eq!(json!(got), c.output, "{}", c.name);
    }
    // JSON-Text 2.0 ist in JS dieselbe Zahl wie 2.
    let two_float: Value = serde_json::from_str("2.0").unwrap();
    assert_eq!(
        normalize_process_version_json(&two_float),
        ProcessVersion::V2
    );
    assert_eq!(
        explicit_process_version_json(&two_float),
        Some(ProcessVersion::V2)
    );
    // Typisierte Form: fehlend = vor H1 bearbeitet.
    assert_eq!(normalize_process_version(None), ProcessVersion::V1);
    assert_eq!(
        normalize_process_version(Some(ProcessVersion::V1)),
        ProcessVersion::V1
    );
    assert_eq!(
        normalize_process_version(Some(ProcessVersion::V2)),
        ProcessVersion::V2
    );
    assert_eq!(CURRENT_PROCESS_VERSION, ProcessVersion::V2);
    assert_eq!(LEGACY_PROCESS_VERSION, ProcessVersion::V1);
}

#[test]
fn hsl_neutral_wie_ts() {
    let f = fx();
    for c in cases(&f, "isHslNeutral") {
        let hsl = hsl_from(&c.input["hsl"]);
        assert_eq!(
            Value::Bool(is_hsl_neutral(hsl.as_ref())),
            c.output,
            "{}",
            c.name
        );
    }
    let c = cases(&f, "defaultHslAdjustments")[0];
    let got = serde_json::to_value(HslAdjustments::default()).unwrap();
    assert!(json_eq(&got, &c.output), "{}: {got}", c.name);
}

#[test]
fn kurve_identitaet_wie_ts() {
    let f = fx();
    for c in cases(&f, "isToneCurveIdentity") {
        let curve = curve_from(&c.input["curve"]);
        assert_eq!(
            Value::Bool(is_tone_curve_identity(curve.as_ref())),
            c.output,
            "{}",
            c.name
        );
    }
    let c = cases(&f, "defaultToneCurve")[0];
    let got = serde_json::to_value(ToneCurve::identity()).unwrap();
    assert!(json_eq(&got, &c.output), "{}: {got}", c.name);
}

#[test]
fn standard_fuer_neues_bild() {
    let f = fx();
    let c = cases(&f, "defaultAdjustments")[0];
    let got = serde_json::to_value(Adjustments::new_image()).unwrap();
    assert!(json_eq(&got, &c.output), "{}: {got}", c.name);
    assert_eq!(
        Adjustments::new_image().process_version,
        Some(ProcessVersion::V2)
    );
}

#[test]
fn gruppen_reihenfolge() {
    let f = fx();
    let c = cases(&f, "adjustmentsByGroup")[0];
    let got: Vec<Value> = adjustments_by_group()
        .iter()
        .map(|(g, defs)| {
            json!([
                g.label(),
                defs.iter().map(|d| d.key.wire_name()).collect::<Vec<_>>()
            ])
        })
        .collect();
    assert_eq!(Value::Array(got), c.output);
    let groups: Vec<AdjustmentGroup> = adjustments_by_group().iter().map(|(g, _)| *g).collect();
    assert_eq!(
        groups,
        [
            AdjustmentGroup::Licht,
            AdjustmentGroup::Farbe,
            AdjustmentGroup::Detail
        ]
    );
}

#[test]
fn schluessel_get_set_und_wire_namen() {
    let mut a = Adjustments::new_image();
    for (i, k) in AdjustmentKey::EVERY.into_iter().enumerate() {
        assert_eq!(AdjustmentKey::from_wire(k.wire_name()), Some(k));
        assert_eq!(
            serde_json::to_value(k).unwrap(),
            json!(k.wire_name()),
            "serde-Name von {k:?}"
        );
        a.set(k, i as f64 / 100.0);
    }
    for (i, k) in AdjustmentKey::EVERY.into_iter().enumerate() {
        assert_eq!(a.get(k), i as f64 / 100.0, "{k:?}");
    }
    let v = serde_json::to_value(&a).unwrap();
    for k in AdjustmentKey::EVERY {
        assert_eq!(v[k.wire_name()].as_f64(), Some(a.get(k)), "{k:?}");
    }
    assert_eq!(AdjustmentKey::from_wire("noise_reduction"), None);
    for (i, ch) in HslChannel::ALL.into_iter().enumerate() {
        assert_eq!(ch.index(), i);
        let mut axis = HslAxis::default();
        axis.set(ch, 0.5);
        assert_eq!(axis.get(ch), 0.5);
        assert_eq!(serde_json::to_value(axis).unwrap()[ch.wire_name()], 0.5);
    }
}

#[test]
fn konstanten_wie_ts() {
    assert_eq!(HSL_SIGMA, 0.05);
    assert_eq!(HSL_HUE_GAIN, 0.1);
    assert_eq!(HSL_LUM_GAIN, 0.3);
    assert_eq!(LOCAL_CONTRAST_GAIN, 0.8);
    assert_eq!(TONE_CURVE_MIN_POINTS, 2);
    assert_eq!(TONE_CURVE_MAX_POINTS, 8);
}

#[test]
fn wire_rundreise() {
    let a: Adjustments = serde_json::from_str(r#"{"exposure":0.5}"#).unwrap();
    let v = serde_json::to_value(&a).unwrap();
    let obj = v.as_object().unwrap();
    assert_eq!(obj.len(), 19, "{v}");
    assert_eq!(v["exposure"], 0.5);
    assert_eq!(v["noiseReductionColor"], 0.0);
    assert_eq!(v["noiseReductionDetail"], 0.5);
    assert_eq!(v["contrast"], 0.0);
    assert_eq!(v["processVersion"], Value::Null);
    assert_eq!(v["hsl"], Value::Null);
    assert_eq!(v["toneCurve"], Value::Null);
    assert_eq!(a.process_version, None);

    // snake_case lehnt Pydantic ab (Felder sind schon camelCase).
    assert!(serde_json::from_str::<Adjustments>(r#"{"noise_reduction":0}"#).is_err());
    assert!(serde_json::from_str::<Adjustments>(r#"{"unbekannt":0}"#).is_err());
    // processVersion nur 1|2 als ganze Zahl (Ruling 9: strenger als Pydantic).
    for bad in ["3", "0", "1.5", "1.0", "true", "\"2\""] {
        let text = format!(r#"{{"processVersion":{bad}}}"#);
        assert!(
            serde_json::from_str::<Adjustments>(&text).is_err(),
            "{text} muss abgelehnt werden"
        );
    }
    let pv2: Adjustments = serde_json::from_str(r#"{"processVersion":2}"#).unwrap();
    assert_eq!(pv2.process_version, Some(ProcessVersion::V2));
    let pv_null: Adjustments = serde_json::from_str(r#"{"processVersion":null}"#).unwrap();
    assert_eq!(pv_null.process_version, None);

    // Teil-HSL wird auf alle 24 Felder ergaenzt (wie Pydantic).
    let partial: Adjustments = serde_json::from_str(r#"{"hsl":{"hue":{"red":0.2}}}"#).unwrap();
    let v = serde_json::to_value(&partial).unwrap();
    for axis in ["hue", "saturation", "luminance"] {
        assert_eq!(v["hsl"][axis].as_object().unwrap().len(), 8, "{axis}");
    }
    assert_eq!(v["hsl"]["hue"]["red"], 0.2);
    assert!(serde_json::from_str::<Adjustments>(r#"{"hsl":{"hue":{"pink":0.2}}}"#).is_err());
    // Kurvenpunkte brauchen x und y.
    assert!(serde_json::from_str::<Adjustments>(r#"{"toneCurve":{"points":[{"x":0}]}}"#).is_err());

    // Pydantic-Dump (Floats als 0.0) mit allem befuellt: Rundreise ohne Verlust.
    let full = r#"{"exposure":0.0,"contrast":0.1,"highlights":-0.2,"shadows":0.3,"whites":0.0,
        "blacks":0.0,"temperature":0.5,"tint":-0.5,"vibrance":0.0,"saturation":0.0,
        "sharpness":0.25,"noiseReduction":0.0,"highlightRecovery":1.0,"localContrast":-1.0,
        "noiseReductionColor":0.4,"noiseReductionDetail":0.9,"processVersion":2,
        "hsl":{"hue":{"red":0.1,"orange":0.0,"yellow":0.0,"green":0.0,"aqua":0.0,"blue":0.0,"violet":0.0,"magenta":0.0},
               "saturation":{"red":0.0,"orange":0.0,"yellow":0.0,"green":0.0,"aqua":0.0,"blue":-0.3,"violet":0.0,"magenta":0.0},
               "luminance":{"red":0.0,"orange":0.0,"yellow":0.0,"green":0.0,"aqua":0.0,"blue":0.0,"violet":0.0,"magenta":1.0}},
        "toneCurve":{"points":[{"x":0.0,"y":0.0},{"x":0.5,"y":0.6},{"x":1.0,"y":1.0}]}}"#;
    let a: Adjustments = serde_json::from_str(full).unwrap();
    let back = serde_json::to_value(&a).unwrap();
    let orig: Value = serde_json::from_str(full).unwrap();
    assert!(json_eq(&back, &orig), "{back}");
    assert_eq!(serde_json::from_value::<Adjustments>(back).unwrap(), a);
}

#[test]
fn feldreihenfolge_wie_wire() {
    // Wire-/Pydantic-Reihenfolge, nicht die UI-Reihenfolge von ADJUSTMENTS.
    let order = [
        "exposure",
        "contrast",
        "highlights",
        "shadows",
        "whites",
        "blacks",
        "temperature",
        "tint",
        "vibrance",
        "saturation",
        "sharpness",
        "noiseReduction",
        "highlightRecovery",
        "localContrast",
        "noiseReductionColor",
        "noiseReductionDetail",
        "processVersion",
        "hsl",
        "toneCurve",
    ];
    assert_eq!(order.len(), 19);
    let text = serde_json::to_string(&Adjustments::new_image()).unwrap();
    let pos: Vec<usize> = order
        .iter()
        .map(|k| {
            text.find(&format!("\"{k}\":"))
                .unwrap_or_else(|| panic!("{k} fehlt in {text}"))
        })
        .collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "{text}");
}

#[test]
fn validierung_wie_pydantic() {
    assert!(Adjustments::new_image().validate().is_ok());

    let mut a = Adjustments::new_image();
    a.exposure = 5.0;
    a.sharpness = 0.0;
    assert!(a.validate().is_ok(), "Grenzen sind inklusiv");

    a.exposure = 5.0001;
    match a.validate() {
        Err(ValidationError::OutOfRange {
            field,
            value,
            min,
            max,
        }) => {
            assert_eq!(field, "exposure");
            assert_eq!((value, min, max), (5.0001, -5.0, 5.0));
        }
        other => panic!("erwartet OutOfRange, bekommen {other:?}"),
    }

    let mut a = Adjustments::new_image();
    a.sharpness = -0.1;
    assert!(matches!(
        a.validate(),
        Err(ValidationError::OutOfRange { ref field, .. }) if field == "sharpness"
    ));

    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut a = Adjustments::new_image();
        a.local_contrast = bad;
        assert!(matches!(
            a.validate(),
            Err(ValidationError::NotFinite { ref field }) if field == "localContrast"
        ));
    }

    let mut a = Adjustments::new_image();
    let mut hsl = HslAdjustments::default();
    hsl.saturation.set(HslChannel::Red, 1.5);
    a.hsl = Some(hsl);
    assert!(matches!(
        a.validate(),
        Err(ValidationError::OutOfRange { ref field, .. }) if field == "hsl.saturation.red"
    ));

    let p = |x: f64, y: f64| ToneCurvePoint { x, y };
    let with_curve = |points: Vec<ToneCurvePoint>| Adjustments {
        tone_curve: Some(ToneCurve { points }),
        ..Adjustments::new_image()
    };
    assert!(
        with_curve(vec![p(0.0, 0.0), p(0.5, 0.5), p(0.5, 0.7), p(1.0, 1.0)])
            .validate()
            .is_ok()
    );
    assert_eq!(
        with_curve(vec![p(0.0, 0.0)]).validate(),
        Err(ValidationError::ToneCurvePointCount(1))
    );
    assert_eq!(
        with_curve(vec![p(0.0, 0.0); 9]).validate(),
        Err(ValidationError::ToneCurvePointCount(9))
    );
    assert_eq!(
        with_curve(vec![p(0.6, 0.0), p(0.5, 1.0)]).validate(),
        Err(ValidationError::ToneCurveUnsorted)
    );
    assert!(matches!(
        with_curve(vec![p(0.0, 0.0), p(1.0, 1.2)]).validate(),
        Err(ValidationError::OutOfRange { ref field, .. }) if field == "toneCurve.points[1].y"
    ));
    assert!(matches!(
        with_curve(vec![p(f64::NAN, 0.0), p(1.0, 1.0)]).validate(),
        Err(ValidationError::NotFinite { ref field }) if field == "toneCurve.points[0].x"
    ));
}

#[test]
fn fehlertexte_deutsch() {
    let e = ValidationError::OutOfRange {
        field: "exposure".into(),
        value: 6.0,
        min: -5.0,
        max: 5.0,
    };
    assert_eq!(
        e.to_string(),
        "exposure: Wert 6 liegt außerhalb des Bereichs -5 bis 5."
    );
    assert_eq!(
        ValidationError::NotFinite {
            field: "tint".into()
        }
        .to_string(),
        "tint: Wert ist keine endliche Zahl."
    );
    assert_eq!(
        ValidationError::ToneCurvePointCount(9).to_string(),
        "Tonkurve braucht 2 bis 8 Punkte, hat 9."
    );
    assert_eq!(
        ValidationError::ToneCurveUnsorted.to_string(),
        "Tonkurve-Punkte müssen nach x sortiert sein."
    );
    assert_eq!(
        ValidationError::TooManyMasks {
            kind: Some(MaskKind::Linear),
            got: 5,
            max: 4
        }
        .to_string(),
        "Zu viele Masken (linear): 5, erlaubt sind höchstens 4."
    );
    assert_eq!(
        ValidationError::TooManyMasks {
            kind: None,
            got: 9,
            max: 8
        }
        .to_string(),
        "Zu viele Masken: 9, erlaubt sind höchstens 8."
    );
}
