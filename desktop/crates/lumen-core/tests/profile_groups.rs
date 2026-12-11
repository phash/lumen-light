//! `profile_groups` und `edit_state` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/profile_groups.ts`.
mod common;

use std::collections::{BTreeSet, HashMap};

use common::{Case, Fixture, cases, json_eq, num};
use lumen_core::adjustments::{Adjustments, ProcessVersion};
use lumen_core::edit_state::{
    ImageEditState, MAX_EDIT_STRAIGHTEN, MAX_LENS_PROFILE_ID_CHARS, MAX_PRESET_STRAIGHTEN,
    MAX_STRAIGHTEN_RADIANS, PresetGeometry,
};
use lumen_core::lens::LensCorrection;
use lumen_core::mask_serializer::PresetMask;
use lumen_core::profile_groups::{
    EditField, GroupKey, GroupSet, default_enabled_groups, groups, merge_groups,
};
use lumen_core::transform::CropRect;
use lumen_core::validate::{Validate, ValidationError};
use serde_json::{Value, json};

fn fx() -> Fixture {
    fixture!("profile_groups")
}

// ----- Fixture-Helfer -----

const CROP_KEYS: [&str; 4] = ["x0", "y0", "x1", "y1"];
const LENS_KEYS: [&str; 4] = ["distortion", "vignette", "tcaR", "tcaB"];

/// Edit-State aus dem Fixture. Nur die Geometrie kann nicht endliche Werte
/// tragen ("NaN", "-0", ...): sie wird vor serde auf 0 gesetzt und danach ueber
/// `num` eingetragen.
fn edit(v: &Value) -> ImageEditState {
    let mut w = v.clone();
    w["straightenAngle"] = json!(0);
    for (key, fields) in [("crop", CROP_KEYS), ("lensCorrection", LENS_KEYS)] {
        if let Some(obj) = w[key].as_object_mut() {
            for f in fields {
                obj.insert(f.to_owned(), json!(0));
            }
        }
    }
    let mut e: ImageEditState = serde_json::from_value(w).expect("ImageEditState");
    e.straighten_angle = num(&v["straightenAngle"]);
    if let Some(c) = e.crop.as_mut() {
        let g = &v["crop"];
        *c = CropRect {
            x0: num(&g["x0"]),
            y0: num(&g["y0"]),
            x1: num(&g["x1"]),
            y1: num(&g["y1"]),
        };
    }
    if let Some(l) = e.lens_correction.as_mut() {
        let g = &v["lensCorrection"];
        *l = LensCorrection {
            distortion: num(&g["distortion"]),
            vignette: num(&g["vignette"]),
            tca_r: num(&g["tcaR"]),
            tca_b: num(&g["tcaB"]),
        };
    }
    e
}

/// Zahl im Fixture-Format (Gegenstueck zu `encodeNum`).
fn enc_num(x: f64) -> Value {
    if x.is_nan() {
        json!("NaN")
    } else if x == f64::INFINITY {
        json!("Infinity")
    } else if x == f64::NEG_INFINITY {
        json!("-Infinity")
    } else if x == 0.0 && x.is_sign_negative() {
        json!("-0")
    } else {
        json!(x)
    }
}

/// Edit-State im Fixture-Format (Geometrie mit Sonderwerten als Strings).
fn enc(e: &ImageEditState) -> Value {
    let mut v = serde_json::to_value(e).expect("serde");
    v["straightenAngle"] = enc_num(e.straighten_angle);
    if let Some(c) = &e.crop {
        for (k, x) in CROP_KEYS.iter().zip([c.x0, c.y0, c.x1, c.y1]) {
            v["crop"][k] = enc_num(x);
        }
    }
    if let Some(l) = &e.lens_correction {
        for (k, x) in LENS_KEYS
            .iter()
            .zip([l.distortion, l.vignette, l.tca_r, l.tca_b])
        {
            v["lensCorrection"][k] = enc_num(x);
        }
    }
    v
}

/// Legt die Aenderung aus dem Fixture (`delta` im Exporter) auf `before`.
fn patch(before: &Value, delta: &Value) -> Value {
    let mut out = before.clone();
    for (k, v) in delta.as_object().expect("delta") {
        if k == "adjustments" {
            let adj = out["adjustments"].as_object_mut().expect("adjustments");
            for (ak, av) in v.as_object().expect("adjustments delta") {
                adj.insert(ak.clone(), av.clone());
            }
        } else {
            out[k] = v.clone();
        }
    }
    out
}

/// Gruppen-Menge wie TS: unbekannte Schluessel werden still ignoriert.
fn enabled(c: &Case) -> GroupSet {
    c.input["enabled"]
        .as_array()
        .expect("enabled")
        .iter()
        .filter_map(|k| GroupKey::from_wire(k.as_str().expect("Schluessel")))
        .collect()
}

fn pairs(f: &Fixture) -> HashMap<String, (Value, Value)> {
    cases(f, "mergeGroupsPair")
        .into_iter()
        .map(|c| {
            (
                c.name.clone(),
                (c.input["base"].clone(), c.input["profile"].clone()),
            )
        })
        .collect()
}

fn assert_json(got: &Value, want: &Value, ctx: &str) {
    assert!(
        json_eq(got, want),
        "{ctx}:\n  bekommen {got}\n  erwartet {want}"
    );
}

// ----- Gruppen -----

#[test]
fn gruppen_wie_json() {
    let f = fx();
    let want = &cases(&f, "GROUPS")[0].output;
    let got = serde_json::to_value(groups()).expect("serde");
    assert_eq!(&got, want);
    // Gleiche Datei, die auch das Backend liest.
    let raw: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../backend/schemas/edit-groups.json"
    )))
    .expect("edit-groups.json");
    assert_eq!(got, raw);
    let keys: Vec<GroupKey> = groups().iter().map(|g| g.key).collect();
    assert_eq!(keys, GroupKey::ALL);
    for k in GroupKey::ALL {
        assert_eq!(GroupKey::from_wire(k.wire_name()), Some(k));
        assert_eq!(
            serde_json::to_value(k).expect("serde"),
            json!(k.wire_name())
        );
    }
    assert_eq!(GroupKey::from_wire("bogus"), None);
    assert_eq!(GroupKey::from_wire("Tone"), None);
}

#[test]
fn voreinstellung_wie_ts() {
    let f = fx();
    let want = &cases(&f, "defaultEnabledGroups")[0].output;
    let got: Vec<&str> = default_enabled_groups()
        .iter()
        .map(|k| k.wire_name())
        .collect();
    assert_eq!(&json!(got), want);
    assert!(!default_enabled_groups().contains(&GroupKey::Crop));
    assert!(!default_enabled_groups().contains(&GroupKey::Lens));
}

#[test]
fn jedes_feld_genau_einmal() {
    let all: Vec<EditField> = groups().iter().flat_map(|g| g.fields.clone()).collect();
    let unique: BTreeSet<EditField> = all.iter().copied().collect();
    assert_eq!(all.len(), unique.len(), "Feld doppelt: {all:?}");
    assert_eq!(unique, EditField::ALL.into_iter().collect::<BTreeSet<_>>());
    assert_eq!(EditField::ALL.len(), 25);
    for field in EditField::ALL {
        assert_eq!(EditField::from_wire(field.wire_name()), Some(field));
        assert_eq!(
            serde_json::to_value(field).expect("serde"),
            json!(field.wire_name())
        );
    }
}

#[test]
fn felder_passen_zu_structs() {
    let adj = serde_json::to_value(Adjustments::new_image()).expect("serde");
    let state = serde_json::to_value(ImageEditState {
        adjustments: Adjustments::new_image(),
        masks: Vec::new(),
        crop: None,
        straighten_angle: 0.0,
        lens_correction: None,
        lens_profile_id: None,
        manual_lens_override: false,
    })
    .expect("serde");
    let mut keys: BTreeSet<String> = adj.as_object().expect("adj").keys().cloned().collect();
    keys.extend(
        state
            .as_object()
            .expect("state")
            .keys()
            .filter(|k| *k != "adjustments")
            .cloned(),
    );
    let fields: BTreeSet<String> = EditField::ALL
        .iter()
        .map(|f| f.wire_name().to_owned())
        .collect();
    assert_eq!(fields, keys);
    // Skalar-Felder zeigen auf den passenden Regler.
    for field in EditField::ALL {
        if let Some(k) = field.adjustment_key() {
            assert_eq!(k.wire_name(), field.wire_name());
        }
    }
}

// ----- Zusammenfuehren -----

#[test]
fn zusammenfuehren_wie_ts() {
    let f = fx();
    let pairs = pairs(&f);
    let mut checked = 0;
    for c in cases(&f, "mergeGroups") {
        let (base, profile) = &pairs[c.input["pair"].as_str().expect("pair")];
        let merged = merge_groups(&edit(base), &edit(profile), &enabled(c));
        assert_json(&enc(&merged), &patch(base, &c.output), &c.name);
        checked += 1;
    }
    assert_eq!(checked, 42);
}

#[test]
fn profil_ohne_desktop_felder() {
    // N5 (Ruling 6): fehlt ein Desktop-Feld im Profil, gilt der Standardwert.
    let f = fx();
    let pairs = pairs(&f);
    let (base, profile) = &pairs["profil_ohne_desktop_felder"];
    let adj = profile["adjustments"].as_object().expect("adjustments");
    assert!(!adj.contains_key("noiseReductionColor"));
    assert!(!adj.contains_key("noiseReductionDetail"));
    let detail: GroupSet = [GroupKey::Detail].into_iter().collect();
    let merged = merge_groups(&edit(base), &edit(profile), &detail);
    assert_eq!(merged.adjustments.noise_reduction_color, 0.0);
    assert_eq!(merged.adjustments.noise_reduction_detail, 0.5);
    let ohne = merge_groups(&edit(base), &edit(profile), &GroupSet::new());
    assert_eq!(ohne.adjustments.noise_reduction_color, 0.3);
    assert_eq!(ohne.adjustments.noise_reduction_detail, 0.8);
    // Gleiches Ergebnis wie TS (Vektor-Fall).
    let c = cases(&f, "mergeGroups")
        .into_iter()
        .find(|c| c.name == "profil_ohne_desktop_felder/detail")
        .expect("Vektor-Fall");
    assert_eq!(c.output["adjustments"]["noiseReductionColor"], json!(0));
    assert_eq!(c.output["adjustments"]["noiseReductionDetail"], json!(0.5));
    let (_, p2) = &pairs["detail_mit_farbe_und_detail"];
    assert_eq!(p2["adjustments"]["noiseReductionColor"], json!(0.7));
}

#[test]
fn profil_gruppen_im_store_wie_ts() {
    // TS store.applyProfileGroups = normalized(merge_groups(normalized(basis), ...)).
    let f = fx();
    let pairs = pairs(&f);
    let mut checked = 0;
    for c in cases(&f, "applyProfileGroups") {
        let (base, profile) = &pairs[c.input["pair"].as_str().expect("pair")];
        let loaded = edit(base).normalized();
        let got = merge_groups(&loaded, &edit(profile), &enabled(c)).normalized();
        assert_json(&enc(&got), &patch(&enc(&loaded), &c.output), &c.name);
        checked += 1;
    }
    assert!(checked > 0);
}

#[test]
fn unbekannte_gruppen_wie_leer() {
    let f = fx();
    let pairs = pairs(&f);
    let (base, profile) = &pairs["profil_pv_null_mit_masken"];
    let (base, profile) = (edit(base), edit(profile));
    let none = merge_groups(&base, &profile, &GroupSet::new());
    assert_eq!(none, base);
    let tone: GroupSet = [GroupKey::Tone].into_iter().collect();
    let merged = merge_groups(&base, &profile, &tone);
    // Profil ohne Version: die PV1 des Bildes bleibt.
    assert_eq!(merged.adjustments.process_version, Some(ProcessVersion::V1));
    assert_eq!(merged.adjustments.contrast, profile.adjustments.contrast);
    assert_eq!(merged.adjustments.temperature, base.adjustments.temperature);
}

// ----- Edit-State -----

#[test]
fn laden_wie_ts() {
    let f = fx();
    let mut checked = 0;
    for c in cases(&f, "applyEditState") {
        let got = enc(&edit(&c.input).normalized());
        assert_json(&got, &patch(&c.input, &c.output), &c.name);
        checked += 1;
    }
    assert!(checked > 0);
}

#[test]
fn bearbeitung_ohne_version_ist_pv1() {
    let e: ImageEditState = serde_json::from_value(json!({"adjustments": {}})).expect("serde");
    assert_eq!(e.adjustments.process_version, None);
    assert_eq!(
        e.clone().normalized().adjustments.process_version,
        Some(ProcessVersion::V1)
    );
    let e: ImageEditState =
        serde_json::from_value(json!({"adjustments": {"processVersion": null}})).expect("serde");
    assert_eq!(
        e.normalized().adjustments.process_version,
        Some(ProcessVersion::V1)
    );
    let e: ImageEditState =
        serde_json::from_value(json!({"adjustments": {"processVersion": 2}})).expect("serde");
    assert_eq!(
        e.normalized().adjustments.process_version,
        Some(ProcessVersion::V2)
    );
}

#[test]
fn konstanten_wie_ts() {
    let f = fx();
    let want = num(&cases(&f, "MAX_STRAIGHTEN_RADIANS")[0].output);
    assert_eq!(MAX_STRAIGHTEN_RADIANS.to_bits(), want.to_bits());
    // Pydantic-Grenzen (backend/app/schemas.py).
    assert_eq!(MAX_EDIT_STRAIGHTEN, 3.15);
    assert_eq!(MAX_PRESET_STRAIGHTEN, 0.18);
    assert_eq!(MAX_LENS_PROFILE_ID_CHARS, 80);
}

#[test]
fn wireform_wie_pydantic() {
    // Standardwerte wie Pydantic, alles wird geschrieben (auch null).
    let e: ImageEditState = serde_json::from_value(json!({"adjustments": {}})).expect("serde");
    let v = serde_json::to_value(&e).expect("serde");
    // Reihenfolge im Text (Value sortiert die Schluessel).
    let text = serde_json::to_string(&e).expect("serde");
    let mut keys: Vec<&str> = v
        .as_object()
        .expect("obj")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_by_key(|k| text.find(&format!("\"{k}\":")).expect("Schluessel"));
    assert_eq!(
        keys,
        [
            "adjustments",
            "masks",
            "crop",
            "straightenAngle",
            "lensCorrection",
            "lensProfileId",
            "manualLensOverride"
        ]
    );
    assert_eq!(v["crop"], Value::Null);
    assert_eq!(v["lensCorrection"], Value::Null);
    assert_eq!(v["lensProfileId"], Value::Null);
    assert_eq!(v["manualLensOverride"], json!(false));
    assert_eq!(v["straightenAngle"], json!(0.0));
    // adjustments ist Pflicht.
    assert!(serde_json::from_value::<ImageEditState>(json!({})).is_err());
    // Fremde Schluessel werden abgelehnt (extra='forbid').
    assert!(
        serde_json::from_value::<ImageEditState>(json!({"adjustments": {}, "cropRect": null}))
            .is_err()
    );
    // Echte snake_case-Attribute nimmt Pydantic (populate_by_name) auch an.
    let e: ImageEditState = serde_json::from_value(json!({
        "adjustments": {},
        "straighten_angle": 0.1,
        "lens_correction": {"distortion": 0.1, "vignette": 0, "tca_r": 0.2, "tca_b": 0.3},
        "lens_profile_id": "p",
        "manual_lens_override": true
    }))
    .expect("snake_case");
    assert_eq!(e.straighten_angle, 0.1);
    let lens = e.lens_correction.expect("lens");
    assert_eq!((lens.tca_r, lens.tca_b), (0.2, 0.3));
    assert_eq!(e.lens_profile_id.as_deref(), Some("p"));
    assert!(e.manual_lens_override);
    // Nicht bei Adjustments: deren Felder sind schon camelCase.
    assert!(
        serde_json::from_value::<ImageEditState>(json!({"adjustments": {"noise_reduction": 0}}))
            .is_err()
    );
    // Typen streng, aber Fehler statt Panik.
    for bad in [
        json!({"adjustments": {}, "straightenAngle": "0.1"}),
        json!({"adjustments": {}, "manualLensOverride": 1}),
        json!({"adjustments": {}, "crop": {"x0": 0, "y0": 0, "x1": 1}}),
        json!({"adjustments": {}, "masks": [{"type": "kreis"}]}),
        json!({"adjustments": {"processVersion": 3}}),
    ] {
        assert!(
            serde_json::from_value::<ImageEditState>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn preset_geometrie_wireform() {
    let g: PresetGeometry = serde_json::from_value(json!({})).expect("serde");
    assert_eq!(g, PresetGeometry::default());
    let v = serde_json::to_value(&g).expect("serde");
    assert_eq!(
        v,
        json!({"crop": null, "straightenAngle": 0.0, "lensCorrection": null,
               "lensProfileId": null, "manualLensOverride": false})
    );
    let g: PresetGeometry = serde_json::from_value(json!({
        "crop": {"x0": 0.1, "y0": 0.1, "x1": 0.9, "y1": 0.9},
        "straightenAngle": 0.05,
        "lensProfileId": "x"
    }))
    .expect("serde");
    assert_eq!(g.crop.map(|c| c.x1), Some(0.9));
    assert_eq!(g.validate(), Ok(()));
    assert!(serde_json::from_value::<PresetGeometry>(json!({"masks": []})).is_err());
}

fn state() -> ImageEditState {
    serde_json::from_value(json!({"adjustments": {}})).expect("serde")
}

fn out_of_range(field: &str, value: f64, min: f64, max: f64) -> Result<(), ValidationError> {
    Err(ValidationError::OutOfRange {
        field: field.to_owned(),
        value,
        min,
        max,
    })
}

#[test]
fn validierung_wie_pydantic() {
    assert_eq!(state().validate(), Ok(()));

    // Grenzen inklusiv.
    let mut e = state();
    e.straighten_angle = 3.15;
    e.crop = Some(CropRect {
        x0: 0.0,
        y0: 0.0,
        x1: 1.0,
        y1: 1.0,
    });
    e.lens_correction = Some(LensCorrection {
        distortion: -1.0,
        vignette: 1.0,
        tca_r: -1.0,
        tca_b: 1.0,
    });
    e.lens_profile_id = Some("ä".repeat(80));
    assert_eq!(e.validate(), Ok(()));

    let mut e = state();
    e.straighten_angle = -3.16;
    assert_eq!(
        e.validate(),
        out_of_range("straightenAngle", -3.16, -3.15, 3.15)
    );
    e.straighten_angle = f64::NAN;
    assert_eq!(
        e.validate(),
        Err(ValidationError::NotFinite {
            field: "straightenAngle".to_owned()
        })
    );

    let mut e = state();
    e.crop = Some(CropRect {
        x0: 0.0,
        y0: -0.1,
        x1: 1.0,
        y1: 1.0,
    });
    assert_eq!(e.validate(), out_of_range("crop.y0", -0.1, 0.0, 1.0));

    let mut e = state();
    e.lens_correction = Some(LensCorrection {
        tca_b: 1.5,
        ..LensCorrection::default()
    });
    assert_eq!(
        e.validate(),
        out_of_range("lensCorrection.tcaB", 1.5, -1.0, 1.0)
    );

    let mut e = state();
    e.lens_profile_id = Some("a".repeat(81));
    assert_eq!(
        e.validate(),
        Err(ValidationError::TooLong {
            field: "lensProfileId".to_owned(),
            len: 81,
            max: 80
        })
    );

    // Regler und Masken laufen ueber deren Validate.
    let mut e = state();
    e.adjustments.exposure = 6.0;
    assert_eq!(e.validate(), out_of_range("exposure", 6.0, -5.0, 5.0));
    let mut e: ImageEditState = serde_json::from_value(json!({"adjustments": {}, "masks": [
        {"type": "radial", "mask": {"center": {"u": 0.5, "v": 0.5}, "rx": 0.01, "ry": 0.2,
         "feather": 0.5}, "localAdj": {}}
    ]}))
    .expect("serde");
    assert_eq!(
        e.validate(),
        out_of_range("masks[0].mask.rx", 0.01, 0.02, 1.0)
    );
    let m = e.masks[0];
    e.masks = vec![m; 5];
    for m in &mut e.masks {
        if let PresetMask::Radial { mask, .. } = m {
            mask.rx = 0.3;
        }
    }
    assert!(matches!(
        e.validate(),
        Err(ValidationError::TooManyMasks { got: 5, max: 4, .. })
    ));

    // Preset-Geometrie: Begradigung nur +-0.18.
    let g = PresetGeometry {
        straighten_angle: 0.19,
        ..PresetGeometry::default()
    };
    assert_eq!(
        g.validate(),
        out_of_range("straightenAngle", 0.19, -0.18, 0.18)
    );
    let g = PresetGeometry {
        lens_profile_id: Some("b".repeat(81)),
        ..PresetGeometry::default()
    };
    assert!(matches!(
        g.validate(),
        Err(ValidationError::TooLong { len: 81, .. })
    ));
}

#[test]
fn fehlertexte_deutsch() {
    let e = ValidationError::TooLong {
        field: "lensProfileId".to_owned(),
        len: 81,
        max: 80,
    };
    assert_eq!(
        e.to_string(),
        "lensProfileId: Text ist zu lang (81 Zeichen, erlaubt sind höchstens 80)."
    );
}

#[test]
fn normalisieren_klemmt_nur_geometrie() {
    let mut e = state();
    e.adjustments.exposure = 9.0;
    e.straighten_angle = 3.0;
    e.lens_correction = Some(LensCorrection {
        distortion: 9.0,
        ..LensCorrection::default()
    });
    let n = e.normalized();
    assert_eq!(n.adjustments.exposure, 9.0);
    assert_eq!(n.straighten_angle, MAX_STRAIGHTEN_RADIANS);
    assert_eq!(n.crop, Some(CropRect::default()));
    assert_eq!(n.lens_correction.map(|l| l.distortion), Some(1.0));
    // Idempotent.
    assert_eq!(n.clone().normalized(), n);
}
