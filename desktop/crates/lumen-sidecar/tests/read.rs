//! Lesen in Stufen (Spec „Versionierung“): JSON -> Version -> unbekannte
//! Schluessel in `editState` -> streng typisiert + `Validate` + `normalized()`.

mod common;

use serde_json::{Value, json};

use lumen_core::adjustments::ProcessVersion;
use lumen_sidecar::{Parsed, parse};

fn mit(f: impl FnOnce(&mut Value)) -> Parsed {
    let mut v = common::beispiel_json();
    f(&mut v);
    parse(&common::bytes(&v))
}

fn ist_defekt(p: &Parsed) -> bool {
    matches!(p, Parsed::Corrupt(_))
}

#[test]
fn beispiel_ist_ok() {
    assert_eq!(mit(|_| {}), Parsed::Ok(common::beispiel()));
}

#[test]
fn kein_json_ist_defekt() {
    for b in [
        &b""[..],
        b"{",
        b"nicht json",
        b"\xff\xfe",
        b"[1]",
        b"1",
        b"null",
    ] {
        assert!(ist_defekt(&parse(b)), "{b:?}");
    }
}

#[test]
fn version_fehlt_ist_defekt() {
    let p = mit(|v| {
        v.as_object_mut().unwrap().remove("lumenSidecar");
    });
    assert!(ist_defekt(&p), "{p:?}");
}

#[test]
fn version_kein_integer_ist_defekt() {
    for falsch in [json!(1.5), json!("1"), json!(null), json!(true), json!(1.0)] {
        let p = mit(|v| v["lumenSidecar"] = falsch.clone());
        assert!(ist_defekt(&p), "{falsch}: {p:?}");
    }
}

#[test]
fn version_null_ist_defekt() {
    for falsch in [json!(0), json!(-1)] {
        let p = mit(|v| v["lumenSidecar"] = falsch.clone());
        assert!(ist_defekt(&p), "{falsch}: {p:?}");
    }
}

#[test]
fn version_zwei_ist_neuer() {
    assert_eq!(mit(|v| v["lumenSidecar"] = json!(2)), Parsed::Newer);
    // Neuere Version gewinnt vor jedem anderen Befund.
    assert_eq!(
        mit(|v| {
            v["lumenSidecar"] = json!(7);
            v["editState"] = json!("ganz anders");
        }),
        Parsed::Newer
    );
}

#[test]
fn unbekannter_schluessel_tief_ist_neuer() {
    let p = mit(|v| {
        let mut hsl = json!({ "hue": {}, "saturation": {}, "luminance": {} });
        hsl["hue"]["pink"] = json!(0.1);
        v["editState"]["adjustments"]["hsl"] = hsl;
    });
    assert_eq!(p, Parsed::Newer);
    // Auf jeder Ebene von editState.
    assert_eq!(
        mit(|v| v["editState"]["plugins"] = json!({})),
        Parsed::Newer
    );
    assert_eq!(
        mit(|v| v["editState"]["adjustments"]["dehaze"] = json!(0)),
        Parsed::Newer
    );
    assert_eq!(
        mit(|v| v["editState"]["adjustments"]["toneCurve"]["points"][1]["w"] = json!(1)),
        Parsed::Newer
    );
    assert_eq!(
        mit(|v| v["editState"]["crop"]["angle"] = json!(0)),
        Parsed::Newer
    );
    // In Masken: der Zweig folgt dem `type`.
    let maske = |m: Value| mit(move |v| v["editState"]["masks"] = json!([m]));
    let linear = json!({
        "type": "linear",
        "mask": { "p1": { "u": 0.5, "v": 0 }, "p2": { "u": 0.5, "v": 1 }, "feather": 0.1 },
        "localAdj": { "exposure": 0.2 }
    });
    assert!(matches!(maske(linear.clone()), Parsed::Ok(_)));
    let mut l2 = linear.clone();
    l2["mask"]["p1"]["w"] = json!(0);
    assert_eq!(maske(l2), Parsed::Newer);
    let mut l3 = linear.clone();
    l3["localAdj"]["clarity"] = json!(0);
    assert_eq!(maske(l3), Parsed::Newer);
    let mut l4 = linear;
    l4["mask"]["rx"] = json!(0.2);
    assert_eq!(maske(l4), Parsed::Newer, "rx gehoert nur zur Radialmaske");
}

#[test]
fn unbekannter_schluessel_oben_ignoriert() {
    let p = mit(|v| {
        v["foo"] = json!(1);
        v["image"]["foo"] = json!({ "bar": [1, 2] });
    });
    assert_eq!(p, Parsed::Ok(common::beispiel()));
}

#[test]
fn typfehler_bekannter_schluessel_ist_defekt() {
    for f in [
        (|v: &mut Value| v["editState"]["adjustments"]["exposure"] = json!("a")) as fn(&mut Value),
        |v| v["editState"]["adjustments"] = json!([]),
        |v| v["editState"]["crop"] = json!([0, 0, 1, 1]),
        |v| v["editState"] = json!(null),
        |v| {
            v.as_object_mut().unwrap().remove("editState");
        },
        |v| v["image"]["size"] = json!(-1),
        |v| v["image"]["fileName"] = json!(3),
        |v| {
            v.as_object_mut().unwrap().remove("writer");
        },
        |v| v["editState"]["adjustments"]["processVersion"] = json!(3),
    ] {
        let p = mit(f);
        assert!(ist_defekt(&p), "{p:?}");
    }
}

#[test]
fn validate_scheitert_ist_defekt() {
    for f in [
        (|v: &mut Value| v["editState"]["adjustments"]["exposure"] = json!(9)) as fn(&mut Value),
        |v| v["editState"]["crop"]["x1"] = json!(1.5),
        |v| v["editState"]["adjustments"]["toneCurve"]["points"] = json!([{ "x": 0, "y": 0 }]),
    ] {
        let p = mit(f);
        assert!(ist_defekt(&p), "{p:?}");
    }
}

#[test]
fn pv_fehlt_wird_eins() {
    let p = mit(|v| {
        v["editState"]["adjustments"]
            .as_object_mut()
            .unwrap()
            .remove("processVersion");
        v["editState"].as_object_mut().unwrap().remove("crop");
        v["editState"]
            .as_object_mut()
            .unwrap()
            .remove("lensCorrection");
    });
    let Parsed::Ok(f) = p else { panic!("{p:?}") };
    // normalized(): PV fehlt -> 1, Zuschnitt und Objektiv -> Identitaet.
    assert_eq!(
        f.edit_state.adjustments.process_version,
        Some(ProcessVersion::V1)
    );
    assert_eq!(f.edit_state.crop, common::beispiel_stand().crop);
    assert_eq!(
        f.edit_state.lens_correction,
        common::beispiel_stand().lens_correction
    );
}

#[test]
fn pydantic_namen_werden_gelesen() {
    // serde nimmt die snake_case-Aliase an; Stufe 3 darf sie nicht als
    // unbekannt werten.
    let p = mit(|v| {
        let es = v["editState"].as_object_mut().unwrap();
        es.remove("straightenAngle");
        es.insert("straighten_angle".into(), json!(0.1));
        es.remove("lensCorrection");
        es.insert(
            "lens_correction".into(),
            json!({ "distortion": 0.2, "vignette": 0, "tca_r": 0.3, "tca_b": 0 }),
        );
        es.remove("lensProfileId");
        es.insert("lens_profile_id".into(), json!("nikon-z-24-70"));
        es.remove("manualLensOverride");
        es.insert("manual_lens_override".into(), json!(true));
    });
    let Parsed::Ok(f) = p else { panic!("{p:?}") };
    assert_eq!(f.edit_state.straighten_angle, 0.1);
    let lens = f.edit_state.lens_correction.unwrap();
    assert_eq!((lens.distortion, lens.tca_r), (0.2, 0.3));
    assert_eq!(
        f.edit_state.lens_profile_id.as_deref(),
        Some("nikon-z-24-70")
    );
    assert!(f.edit_state.manual_lens_override);
    // Ohne serde-Alias bleibt snake_case unbekannt.
    assert_eq!(
        mit(|v| v["editState"]["adjustments"]["noise_reduction"] = json!(0)),
        Parsed::Newer
    );
}

// --- N4: Leseregel „unbekannter Tag = neuere Version“ (Spec „Begleitdatei“) ---

fn mit_masken(masken: Value) -> Parsed {
    mit(move |v| v["editState"]["masks"] = masken)
}

fn linear_json(i: usize) -> Value {
    let f = i as f64;
    json!({
        "type": "linear",
        "mask": { "p1": { "u": 0.1 + 0.2 * f, "v": 0.05 }, "p2": { "u": 0.9 - 0.2 * f, "v": 0.95 }, "feather": 0.3 },
        "localAdj": { "exposure": 0.2 * (f + 1.0), "contrast": 0.1, "saturation": -0.1, "temperature": 0.05 }
    })
}

fn radial_json(i: usize) -> Value {
    let f = i as f64;
    json!({
        "type": "radial",
        "mask": { "center": { "u": 0.4 + 0.05 * f, "v": 0.5 }, "rx": 0.45, "ry": 0.4, "feather": 0.5 },
        "localAdj": { "exposure": 0.3, "contrast": -0.1, "saturation": 0.2, "temperature": -0.1 }
    })
}

#[test]
fn unbekannter_tag_ist_neuer() {
    let p = mit_masken(json!([{ "type": "raster", "localAdj": { "exposure": 0.2 } }]));
    assert_eq!(p, Parsed::Newer);
    // Auch neben bekannten Masken und ohne jeden weiteren Schluessel.
    let p = mit_masken(json!([linear_json(0), { "type": "keil", "mask": {}, "localAdj": {} }]));
    assert_eq!(p, Parsed::Newer);
    assert_eq!(mit_masken(json!([{ "type": "raster" }])), Parsed::Newer);
}

#[test]
fn unbekannter_tag_mit_fremden_schluesseln_ist_neuer() {
    let p = mit_masken(json!([{
        "type": "raster",
        "raster": { "id": "motiv-1", "w": 512, "h": 341 },
        "localAdj": { "exposure": 0.2, "clarity": 0.1 }
    }]));
    assert_eq!(p, Parsed::Newer);
}

#[test]
fn tag_als_zahl_ist_defekt() {
    for tag in [
        json!(3),
        json!(null),
        json!(true),
        json!(["linear"]),
        json!({ "art": "linear" }),
    ] {
        let mut m = linear_json(0);
        m["type"] = tag.clone();
        let p = mit_masken(json!([m]));
        assert!(ist_defekt(&p), "{tag}: {p:?}");
    }
}

#[test]
fn tag_fehlt_ist_defekt() {
    for basis in [linear_json(0), radial_json(0)] {
        let mut m = basis;
        m.as_object_mut().unwrap().remove("type");
        let p = mit_masken(json!([m]));
        assert!(ist_defekt(&p), "{p:?}");
    }
}

#[test]
fn bekannte_tags_unveraendert() {
    for m in [linear_json(1), radial_json(2)] {
        let p = mit_masken(json!([m.clone()]));
        let Parsed::Ok(f) = p else {
            panic!("{m}: {p:?}")
        };
        assert_eq!(f.edit_state.masks.len(), 1);
    }
    // Bekannter Tag: fremder Schluessel im Zweig bleibt „neuer“, Typfehler
    // bleibt „defekt“ (wie vor N4).
    let mut m = linear_json(0);
    m["mask"] = json!({ "center": { "u": 0.5, "v": 0.5 }, "rx": 0.2, "ry": 0.2, "feather": 0.1 });
    assert_eq!(
        mit_masken(json!([m])),
        Parsed::Newer,
        "rx am Verlauf ist unbekannt"
    );
    let mut m = radial_json(0);
    m["mask"]["rx"] = json!("breit");
    assert!(ist_defekt(&mit_masken(json!([m]))));
}

#[test]
fn web_stand_4_plus_4_rundreise() {
    let masken: Vec<Value> = (0..4)
        .map(linear_json)
        .chain((0..4).map(radial_json))
        .collect();
    let p = mit(|v| {
        let es = v["editState"].as_object_mut().unwrap();
        es.insert("masks".into(), Value::Array(masken.clone()));
        es.insert("crop".into(), Value::Null);
        es.remove("straightenAngle");
        es.insert("straighten_angle".into(), json!(0.05));
        es.insert(
            "lensCorrection".into(),
            json!({ "distortion": -0.7, "vignette": 0.3, "tca_r": 0.6, "tcaB": -0.6 }),
        );
    });
    let Parsed::Ok(f) = p else { panic!("{p:?}") };
    assert_eq!(f.edit_state.masks.len(), 8);
    assert_eq!(f.edit_state.straighten_angle, 0.05);
    let lens = f.edit_state.lens_correction.unwrap();
    assert_eq!((lens.tca_r, lens.tca_b), (0.6, -0.6));
    // Reihenfolge der Masken bleibt.
    let wieder: Value = serde_json::from_slice(&lumen_sidecar::to_bytes(&f)).unwrap();
    assert_eq!(wieder["editState"]["masks"], Value::Array(masken));
    // Zweite Runde stabil.
    let b1 = lumen_sidecar::to_bytes(&f);
    let Parsed::Ok(f2) = parse(&b1) else {
        panic!("zweite Runde")
    };
    assert_eq!(lumen_sidecar::to_bytes(&f2), b1);
}

#[test]
fn n3_datei_mit_masken_unveraendert() {
    // Eine von N3 geschriebene Datei (to_bytes) mit Masken: Bytes rein ->
    // parse -> to_bytes gleich.
    let mut v = common::beispiel_json();
    v["editState"]["masks"] = json!([linear_json(0), radial_json(1), linear_json(3)]);
    let Parsed::Ok(datei) = parse(&common::bytes(&v)) else {
        panic!("Ausgangsdatei")
    };
    let bytes = lumen_sidecar::to_bytes(&datei);
    let Parsed::Ok(gelesen) = parse(&bytes) else {
        panic!("gelesen")
    };
    assert_eq!(gelesen, datei);
    assert_eq!(lumen_sidecar::to_bytes(&gelesen), bytes);
}

// --- N5: Entrauschen Farbe/Detail (optional, Ruling 6) ---

#[test]
fn n4_datei_ohne_desktop_felder() {
    // Eine N4-Begleitdatei kennt die zwei Felder nicht: Standardwerte 0 / 0,5,
    // weder defekt noch „neuer“.
    let p = mit(|v| {
        let adj = v["editState"]["adjustments"].as_object_mut().unwrap();
        assert!(adj.remove("noiseReductionColor").is_some());
        assert!(adj.remove("noiseReductionDetail").is_some());
    });
    let Parsed::Ok(f) = p else { panic!("{p:?}") };
    assert_eq!(f.edit_state.adjustments.noise_reduction_color, 0.0);
    assert_eq!(f.edit_state.adjustments.noise_reduction_detail, 0.5);
    // Geschrieben wird mit beiden Feldern.
    let wieder: Value = serde_json::from_slice(&lumen_sidecar::to_bytes(&f)).unwrap();
    assert_eq!(
        wieder["editState"]["adjustments"]["noiseReductionColor"],
        0.0
    );
    assert_eq!(
        wieder["editState"]["adjustments"]["noiseReductionDetail"],
        0.5
    );
}

#[test]
fn desktop_felder_gelesen_und_geprueft() {
    let p = mit(|v| {
        v["editState"]["adjustments"]["noiseReductionColor"] = json!(0.7);
        v["editState"]["adjustments"]["noiseReductionDetail"] = json!(0.2);
    });
    let Parsed::Ok(f) = p else { panic!("{p:?}") };
    assert_eq!(f.edit_state.adjustments.noise_reduction_color, 0.7);
    assert_eq!(f.edit_state.adjustments.noise_reduction_detail, 0.2);
    // Ausserhalb 0..1 lehnt `validate` ab wie bei jedem Regler.
    for bad in [1.5, -0.1] {
        let p = mit(|v| v["editState"]["adjustments"]["noiseReductionDetail"] = json!(bad));
        assert!(ist_defekt(&p), "{bad}: {p:?}");
    }
}
