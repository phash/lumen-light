//! `mask` und `mask_serializer` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/mask.ts`.
mod common;

use common::{Fixture, assert_close, cases, json_eq, num};
use lumen_core::mask::{
    CountingIds, LOCAL_ADJUSTMENT_LIMITS, LinearMask, LocalAdjKey, LocalAdjustments,
    MAX_LINEAR_MASKS, MAX_RADIAL_MASKS, MAX_TOTAL_MASKS, MaskId, MaskIdSource, MaskInstance,
    MaskKind, MaskShape, PointUv, RadialMask, clamp_feather, clamp_local_adjustment, clamp_radius,
    clamp_uv, compute_linear_mask_factor, compute_radial_mask_factor, count_by_kind,
};
use lumen_core::mask_serializer::{
    PresetMask, mask_instance_to_wire, masks_to_wire, validate_masks, wire_to_mask_instance,
    wire_to_masks,
};
use lumen_core::validate::{Validate, ValidationError};
use serde_json::{Value, json};

fn fx() -> Fixture {
    fixture!("mask")
}

/// Punkt aus dem Fixture-Format (Zahlen koennen "NaN"/"Infinity" sein).
fn pt(v: &Value) -> PointUv {
    PointUv {
        u: num(&v["u"]),
        v: num(&v["v"]),
    }
}

fn linear_from(v: &Value) -> LinearMask {
    LinearMask {
        p1: pt(&v["p1"]),
        p2: pt(&v["p2"]),
        feather: num(&v["feather"]),
    }
}

fn radial_from(v: &Value) -> RadialMask {
    RadialMask {
        center: pt(&v["center"]),
        rx: num(&v["rx"]),
        ry: num(&v["ry"]),
        feather: num(&v["feather"]),
    }
}

/// Auswertpunkte eines Falls: 9x9-Raster (Zeilen = v) oder explizite Liste.
fn points_of(c: &common::Case) -> Vec<PointUv> {
    if let Some(grid) = c.input.get("grid") {
        let g: Vec<f64> = grid.as_array().expect("grid").iter().map(num).collect();
        g.iter()
            .flat_map(|&v| g.iter().map(move |&u| PointUv { u, v }))
            .collect()
    } else {
        c.input["points"]
            .as_array()
            .expect("points")
            .iter()
            .map(pt)
            .collect()
    }
}

fn check_factors(c: &common::Case, f: impl Fn(PointUv) -> f64, shape: MaskShape) {
    let want = c.output.as_array().expect("Ausgabe");
    let pts = points_of(c);
    assert_eq!(pts.len(), want.len(), "{}", c.name);
    for (i, (p, w)) in pts.iter().zip(want).enumerate() {
        let ctx = format!("{} [{i}] ({}, {})", c.name, p.u, p.v);
        let got = f(*p);
        assert_close(got, num(w), 1e-12, &ctx);
        // MaskShape::factor muss dieselbe Funktion sein.
        let via_shape = shape.factor(*p);
        assert!(
            got.to_bits() == via_shape.to_bits() || (got.is_nan() && via_shape.is_nan()),
            "{ctx}: MaskShape::factor weicht ab"
        );
    }
}

/// Laufzeit-Instanz in der Fixture-Form `{id, type, mask, localAdj}`.
fn instance_json(m: &MaskInstance) -> Value {
    let (kind, mask) = match &m.shape {
        MaskShape::Linear(l) => ("linear", serde_json::to_value(l).unwrap()),
        MaskShape::Radial(r) => ("radial", serde_json::to_value(r).unwrap()),
    };
    json!({
        "id": m.id.0,
        "type": kind,
        "mask": mask,
        "localAdj": serde_json::to_value(m.local_adj).unwrap(),
    })
}

fn instance_from(v: &Value) -> MaskInstance {
    let shape = match v["type"].as_str().expect("type") {
        "linear" => MaskShape::Linear(serde_json::from_value(v["mask"].clone()).unwrap()),
        "radial" => MaskShape::Radial(serde_json::from_value(v["mask"].clone()).unwrap()),
        other => panic!("unbekannter Typ {other}"),
    };
    MaskInstance {
        id: MaskId(v["id"].as_str().expect("id").to_owned()),
        shape,
        local_adj: serde_json::from_value(v["localAdj"].clone()).unwrap(),
    }
}

fn wire_from(v: &Value) -> Vec<PresetMask> {
    serde_json::from_value(v.clone()).expect("Wire-Liste")
}

/// Mehr als 4 Masken einer Art: dort kappt Rust beim Laden (wie store.applyMasks).
fn overflows(wire: &[PresetMask]) -> bool {
    let n = |k| wire.iter().filter(|m| m.kind() == k).count();
    n(MaskKind::Linear) > MAX_LINEAR_MASKS || n(MaskKind::Radial) > MAX_RADIAL_MASKS
}

fn assert_json(got: &Value, want: &Value, ctx: &str) {
    assert!(
        json_eq(got, want),
        "{ctx}:\n  bekommen {got}\n  erwartet {want}"
    );
}

#[test]
fn konstanten_wie_ts() {
    let f = fx();
    let c = cases(&f, "constants")[0];
    let o = &c.output;
    assert_eq!(
        MAX_LINEAR_MASKS as u64,
        o["MAX_LINEAR_MASKS"].as_u64().unwrap()
    );
    assert_eq!(
        MAX_RADIAL_MASKS as u64,
        o["MAX_RADIAL_MASKS"].as_u64().unwrap()
    );
    assert_eq!(MAX_TOTAL_MASKS, MAX_LINEAR_MASKS + MAX_RADIAL_MASKS);
    assert_eq!(LOCAL_ADJUSTMENT_LIMITS.len(), 4);
    for (key, (min, max)) in LOCAL_ADJUSTMENT_LIMITS {
        assert_eq!(key.limits(), (min, max));
        let want = &o["LOCAL_ADJUSTMENT_LIMITS"][key.wire_name()];
        assert_close(min, num(&want[0]), 0.0, key.wire_name());
        assert_close(max, num(&want[1]), 0.0, key.wire_name());
    }
    assert_json(
        &serde_json::to_value(LinearMask::default()).unwrap(),
        &o["defaultLinearMask"],
        "defaultLinearMask",
    );
    assert_json(
        &serde_json::to_value(RadialMask::default()).unwrap(),
        &o["defaultRadialMask"],
        "defaultRadialMask",
    );
    assert_json(
        &serde_json::to_value(LocalAdjustments::default()).unwrap(),
        &o["defaultLocalAdjustments"],
        "defaultLocalAdjustments",
    );
}

#[test]
fn faktoren_wie_ts() {
    let f = fx();
    for c in cases(&f, "computeLinearMaskFactor") {
        let m = linear_from(&c.input["mask"]);
        check_factors(
            c,
            |p| compute_linear_mask_factor(&m, p),
            MaskShape::Linear(m),
        );
        assert_eq!(MaskShape::Linear(m).kind(), MaskKind::Linear);
    }
    for c in cases(&f, "computeRadialMaskFactor") {
        let m = radial_from(&c.input["mask"]);
        check_factors(
            c,
            |p| compute_radial_mask_factor(&m, p),
            MaskShape::Radial(m),
        );
        assert_eq!(MaskShape::Radial(m).kind(), MaskKind::Radial);
    }
}

#[test]
fn klemmen_wie_ts() {
    let f = fx();
    for c in cases(&f, "clampRadius") {
        assert_close(
            clamp_radius(num(&c.input["value"])),
            num(&c.output),
            0.0,
            &c.name,
        );
    }
    for c in cases(&f, "clampFeather") {
        assert_close(
            clamp_feather(num(&c.input["value"])),
            num(&c.output),
            0.0,
            &c.name,
        );
    }
    for c in cases(&f, "clampUv") {
        let got = clamp_uv(pt(&c.input["value"]));
        assert_close(got.u, num(&c.output["u"]), 0.0, &format!("{} u", c.name));
        assert_close(got.v, num(&c.output["v"]), 0.0, &format!("{} v", c.name));
    }
    for c in cases(&f, "clampLocalAdjustment") {
        let s = c.input["key"].as_str().expect("key");
        let key = LocalAdjKey::from_wire(s).unwrap_or_else(|| panic!("Schluessel {s}"));
        assert_eq!(key.wire_name(), s);
        assert_close(
            clamp_local_adjustment(key, num(&c.input["value"])),
            num(&c.output),
            0.0,
            &c.name,
        );
    }
}

#[test]
fn wire_rundreise_wie_ts() {
    let f = fx();
    for c in cases(&f, "wireToMasks") {
        let wire = wire_from(&c.input["wire"]);
        let want = c.output.as_array().expect("Ausgabe");
        // Ohne Ueberlauf ist die Kappung wirkungslos, dann gilt der TS-Wert 1:1.
        if overflows(&wire) {
            continue;
        }
        assert!(!want.is_empty() || wire.is_empty(), "{}", c.name);
        let got = wire_to_masks(&wire, &mut CountingIds::default());
        let got: Vec<Value> = got.iter().map(instance_json).collect();
        assert_json(&Value::Array(got), &c.output, &c.name);
    }
    for c in cases(&f, "applyMasks(wireToMasks)") {
        let wire = wire_from(&c.input["wire"]);
        let got = wire_to_masks(&wire, &mut CountingIds::default());
        let got: Vec<Value> = got.iter().map(instance_json).collect();
        assert_json(&Value::Array(got), &c.output, &c.name);
    }
    for c in cases(&f, "masksToWire") {
        let masks: Vec<MaskInstance> = c.input["masks"]
            .as_array()
            .expect("masks")
            .iter()
            .map(instance_from)
            .collect();
        let got = serde_json::to_value(masks_to_wire(&masks)).unwrap();
        assert_json(&got, &c.output, &c.name);
    }
    for c in cases(&f, "masksToWire(wireToMasks)") {
        let wire = wire_from(&c.input["wire"]);
        let back = masks_to_wire(&wire_to_masks(&wire, &mut CountingIds::default()));
        // Rust kappt beim Laden, TS nicht: verglichen wird der gekappte Teil.
        let got = serde_json::to_value(back).unwrap();
        if !overflows(&wire) {
            assert_json(&got, &c.output, &c.name);
            assert_json(&got, &c.input["wire"], &format!("{} (Eingabe)", c.name));
        }
    }
    for c in cases(&f, "wireToMaskInstance") {
        let w: PresetMask = serde_json::from_value(c.input["wire"].clone()).unwrap();
        let got = wire_to_mask_instance(&w, MaskId("m0".into()));
        assert_json(&instance_json(&got), &c.output, &c.name);
        assert_eq!(got.kind(), w.kind(), "{}", c.name);
    }
    for c in cases(&f, "maskInstanceToWire") {
        let m = instance_from(&c.input["mask"]);
        let got = serde_json::to_value(mask_instance_to_wire(&m)).unwrap();
        assert_json(&got, &c.output, &c.name);
    }
}

#[test]
fn zaehler_ids_in_reihenfolge() {
    let mut ids = CountingIds::default();
    assert_eq!(ids.next_id(), MaskId("m0".into()));
    assert_eq!(ids.next_id(), MaskId("m1".into()));
    assert_eq!(ids.next_id(), MaskId("m2".into()));
}

#[test]
fn zu_viele_masken() {
    let f = fx();
    let c = cases(&f, "applyMasks(wireToMasks)")
        .into_iter()
        .find(|c| c.name == "Kappung 5 linear + 1 radial")
        .expect("Fall 5 linear + 1 radial");
    let wire = wire_from(&c.input["wire"]);
    assert_eq!(wire.len(), 6);
    let loaded = wire_to_masks(&wire, &mut CountingIds::default());
    let kinds: Vec<MaskKind> = loaded.iter().map(MaskInstance::kind).collect();
    assert_eq!(
        kinds,
        [
            MaskKind::Linear,
            MaskKind::Linear,
            MaskKind::Radial,
            MaskKind::Linear,
            MaskKind::Linear
        ]
    );
    assert_eq!(
        validate_masks(&wire),
        Err(ValidationError::TooManyMasks {
            kind: Some(MaskKind::Linear),
            got: 5,
            max: 4
        })
    );

    // 4 linear + 5 radial = 9: zuerst meldet die Gesamtzahl; ohne die letzte
    // (lineare) Maske bleiben 5 radiale, ohne die erste (radiale) 4 + 4.
    let c = cases(&f, "applyMasks(wireToMasks)")
        .into_iter()
        .find(|c| c.name == "Kappung 4 linear + 5 radial gemischt")
        .expect("Fall 4 + 5");
    let wire = wire_from(&c.input["wire"]);
    assert_eq!(
        validate_masks(&wire),
        Err(ValidationError::TooManyMasks {
            kind: None,
            got: 9,
            max: MAX_TOTAL_MASKS
        })
    );
    assert_eq!(
        validate_masks(&wire[..8]),
        Err(ValidationError::TooManyMasks {
            kind: Some(MaskKind::Radial),
            got: 5,
            max: 4
        })
    );
    assert_eq!(validate_masks(&wire[1..]), Ok(()), "4 + 4 ist erlaubt");
    assert_eq!(validate_masks(&[]), Ok(()));
}

fn linear_wire() -> Value {
    json!({
        "type": "linear",
        "mask": {"p1": {"u": 0.2, "v": 0}, "p2": {"u": 0.8, "v": 1}, "feather": 0.3},
        "localAdj": {"exposure": 1.5, "contrast": 0.2, "saturation": -0.1, "temperature": 0.05}
    })
}

fn radial_wire() -> Value {
    json!({
        "type": "radial",
        "mask": {"center": {"u": 0.5, "v": 0.5}, "rx": 0.4, "ry": 0.2, "feather": 0.6},
        "localAdj": {"exposure": -0.5, "contrast": 0, "saturation": 0.3, "temperature": 0}
    })
}

#[test]
fn unbekannter_typ_abgelehnt() {
    let mut w = radial_wire();
    w["type"] = json!("brush");
    assert!(serde_json::from_value::<PresetMask>(w).is_err());
    let mut w = radial_wire();
    w["type"] = json!("elliptic");
    assert!(serde_json::from_value::<PresetMask>(w).is_err());
    let mut w = linear_wire();
    w.as_object_mut().unwrap().remove("type");
    assert!(serde_json::from_value::<PresetMask>(w).is_err());
}

#[test]
fn wire_form_wie_pydantic() {
    // Gueltige Formen.
    let l: PresetMask = serde_json::from_value(linear_wire()).unwrap();
    let r: PresetMask = serde_json::from_value(radial_wire()).unwrap();
    assert_eq!(l.kind(), MaskKind::Linear);
    assert_eq!(r.kind(), MaskKind::Radial);
    assert_eq!(l.validate(), Ok(()));
    assert_eq!(r.validate(), Ok(()));
    assert_json(
        &serde_json::to_value(l).unwrap(),
        &linear_wire(),
        "Serialisierung linear",
    );

    // localAdj {} = alle vier 0 (Pydantic-Standard).
    let mut w = linear_wire();
    w["localAdj"] = json!({});
    let m: PresetMask = serde_json::from_value(w).unwrap();
    let PresetMask::Linear { local_adj, .. } = m else {
        panic!("linear erwartet")
    };
    assert_eq!(local_adj, LocalAdjustments::default());

    // Abgelehnte Formen (Pydantic 422).
    let reject = |w: Value, what: &str| {
        assert!(
            serde_json::from_value::<PresetMask>(w).is_err(),
            "{what} muss abgelehnt werden"
        );
    };
    let mut w = linear_wire();
    w["mask"]["type"] = json!("linear");
    reject(w, "inneres mask.type");
    let mut w = linear_wire();
    let adj = w.as_object_mut().unwrap().remove("localAdj").unwrap();
    w["local_adj"] = adj;
    reject(w, "local_adj");
    let mut w = linear_wire();
    w["mask"].as_object_mut().unwrap().remove("feather");
    reject(w, "fehlendes feather");
    let mut w = radial_wire();
    w["mask"]["center"].as_object_mut().unwrap().remove("v");
    reject(w, "fehlendes v");
    let mut w = linear_wire();
    w["id"] = json!("abc");
    reject(w, "id");
    let mut w = radial_wire();
    w["localAdj"]["clarity"] = json!(0.1);
    reject(w, "unbekannter localAdj-Schluessel");
    let mut w = radial_wire();
    w["mask"]["extra"] = json!(1);
    reject(w, "unbekannter mask-Schluessel");

    // Bereiche (inklusiv wie ge/le).
    let mut w = radial_wire();
    w["mask"]["rx"] = json!(0.01);
    let m: PresetMask = serde_json::from_value(w).unwrap();
    assert_eq!(
        m.validate(),
        Err(ValidationError::OutOfRange {
            field: "mask.rx".into(),
            value: 0.01,
            min: 0.02,
            max: 1.0
        })
    );
    let mut w = linear_wire();
    w["mask"]["p2"]["u"] = json!(1.2);
    let m: PresetMask = serde_json::from_value(w).unwrap();
    assert_eq!(
        m.validate(),
        Err(ValidationError::OutOfRange {
            field: "mask.p2.u".into(),
            value: 1.2,
            min: 0.0,
            max: 1.0
        })
    );
    let mut w = linear_wire();
    w["localAdj"]["exposure"] = json!(-3.5);
    let m: PresetMask = serde_json::from_value(w).unwrap();
    assert_eq!(
        m.validate(),
        Err(ValidationError::OutOfRange {
            field: "localAdj.exposure".into(),
            value: -3.5,
            min: -3.0,
            max: 3.0
        })
    );
    let mut w = radial_wire();
    w["mask"]["rx"] = json!(0.02);
    w["mask"]["ry"] = json!(1);
    w["mask"]["feather"] = json!(0);
    w["localAdj"] = json!({"exposure": 3, "contrast": -1, "saturation": 1, "temperature": -1});
    let m: PresetMask = serde_json::from_value(w).unwrap();
    assert_eq!(m.validate(), Ok(()), "Grenzen sind inklusiv");

    // Nicht endliche Werte (nur im Speicher moeglich, JSON kennt sie nicht).
    let PresetMask::Radial { mask, local_adj } = r else {
        panic!("radial erwartet")
    };
    let bad = PresetMask::Radial {
        mask: RadialMask {
            feather: f64::NAN,
            ..mask
        },
        local_adj,
    };
    assert_eq!(
        bad.validate(),
        Err(ValidationError::NotFinite {
            field: "mask.feather".into()
        })
    );

    // validate_masks nennt den Index des fehlerhaften Elements.
    let list = vec![l, bad];
    assert_eq!(
        validate_masks(&list),
        Err(ValidationError::NotFinite {
            field: "masks[1].mask.feather".into()
        })
    );
}

#[test]
fn fehlertexte_deutsch() {
    assert_eq!(
        ValidationError::TooManyMasks {
            kind: Some(MaskKind::Radial),
            got: 5,
            max: 4
        }
        .to_string(),
        "Zu viele Masken (radial): 5, erlaubt sind höchstens 4."
    );
    assert_eq!(MaskKind::Linear.to_string(), "linear");
    assert_eq!(MaskKind::Radial.wire_name(), "radial");
}

// --- N4: Tabellen je Art -------------------------------------------------

fn instanz(id: &str, shape: MaskShape) -> MaskInstance {
    MaskInstance {
        id: MaskId(id.to_owned()),
        shape,
        local_adj: LocalAdjustments::default(),
    }
}

#[test]
fn max_count_je_art() {
    assert_eq!(MaskKind::Linear.max_count(), MAX_LINEAR_MASKS);
    assert_eq!(MaskKind::Radial.max_count(), MAX_RADIAL_MASKS);
    assert_eq!(MaskKind::Linear.max_count(), 4);
    assert_eq!(MaskKind::Radial.max_count(), 4);
}

#[test]
fn zaehlen_je_art() {
    let l = MaskShape::Linear(LinearMask::default());
    let r = MaskShape::Radial(RadialMask::default());
    assert_eq!(count_by_kind(&[], MaskKind::Linear), 0);
    let liste = vec![
        instanz("m0", r),
        instanz("m1", l),
        instanz("m2", r),
        instanz("m3", r),
    ];
    assert_eq!(count_by_kind(&liste, MaskKind::Linear), 1);
    assert_eq!(count_by_kind(&liste, MaskKind::Radial), 3);
}

#[test]
fn alle_arten_vollstaendig() {
    assert_eq!(MaskKind::ALL.len(), 2);
    assert_eq!(MaskKind::ALL, [MaskKind::Linear, MaskKind::Radial]);
    let summe: usize = MaskKind::ALL.iter().map(|k| k.max_count()).sum();
    assert_eq!(summe, MAX_TOTAL_MASKS);
}
