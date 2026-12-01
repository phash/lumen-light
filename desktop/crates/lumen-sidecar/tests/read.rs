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
        |v| v["editState"]["masks"] = json!([{ "type": "keil", "mask": {}, "localAdj": {} }]),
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
