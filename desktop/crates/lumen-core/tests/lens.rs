//! `lens` und `lens_profile` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/lens.ts`.
mod common;

use std::collections::HashSet;

use common::{Fixture, assert_close, cases, json_eq, num};
use lumen_core::lens::{
    DISTORTION_GAIN, LensCorrection, TCA_GAIN, VIGNETTE_GAIN, apply_distortion, clamp_lens,
    vignette_multiplier,
};
use lumen_core::lens_profile::{
    LensProfile, LookupReason, auto_lens, find_lens_profile, profile_to_correction, profiles,
};
use serde_json::{Value, json};

/// f64 aus `+ - * /`.
const F64_EPS: f64 = 1e-12;

fn fx() -> Fixture {
    fixture!("lens")
}

fn lens_from(v: &Value) -> LensCorrection {
    LensCorrection {
        distortion: num(&v["distortion"]),
        vignette: num(&v["vignette"]),
        tca_r: num(&v["tcaR"]),
        tca_b: num(&v["tcaB"]),
    }
}

fn assert_lens(got: LensCorrection, want: &Value, eps: f64, ctx: &str) {
    assert_close(
        got.distortion,
        num(&want["distortion"]),
        eps,
        &format!("{ctx} distortion"),
    );
    assert_close(
        got.vignette,
        num(&want["vignette"]),
        eps,
        &format!("{ctx} vignette"),
    );
    assert_close(got.tca_r, num(&want["tcaR"]), eps, &format!("{ctx} tcaR"));
    assert_close(got.tca_b, num(&want["tcaB"]), eps, &format!("{ctx} tcaB"));
}

fn points(v: &Value) -> Vec<(f64, f64)> {
    v.as_array()
        .expect("Punktliste")
        .iter()
        .map(|p| (num(&p[0]), num(&p[1])))
        .collect()
}

/// Optionaler String: fehlender Schluessel (undefined) und null sind beide None.
fn opt_str(v: &Value) -> Option<&str> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.as_str()),
        other => panic!("kein String: {other}"),
    }
}

fn sample(f: &Fixture) -> Vec<LensProfile> {
    serde_json::from_value(cases(f, "SAMPLE")[0].output.clone()).expect("SAMPLE")
}

#[test]
fn konstanten_wie_ts() {
    let f = fx();
    let o = &cases(&f, "constants")[0].output;
    assert_eq!(DISTORTION_GAIN, num(&o["DISTORTION_GAIN"]));
    assert_eq!(VIGNETTE_GAIN, num(&o["VIGNETTE_GAIN"]));
    assert_eq!(TCA_GAIN, num(&o["TCA_GAIN"]));
    assert_lens(
        LensCorrection::default(),
        &o["defaultLensCorrection"],
        0.0,
        "default",
    );
}

#[test]
fn linse_klemmen_wie_ts() {
    let f = fx();
    let all = cases(&f, "clampLens");
    for c in &all {
        // Exakt: Klemmen ist nur Vergleich, -0 muss erhalten bleiben.
        assert_lens(clamp_lens(lens_from(&c.input)), &c.output, 0.0, &c.name);
    }
}

#[test]
fn verzeichnung_wie_ts() {
    let f = fx();
    let all = cases(&f, "applyDistortion");
    let mut n = 0;
    for c in &all {
        let d = num(&c.input["distortion"]);
        let want = points(&c.output);
        let pts = points(&c.input["points"]);
        assert_eq!(pts.len(), want.len(), "{}", c.name);
        for ((u, v), (wu, wv)) in pts.into_iter().zip(want) {
            let (gu, gv) = apply_distortion(u, v, d);
            let ctx = format!("{} ({u}, {v})", c.name);
            assert_close(gu, wu, F64_EPS, &format!("{ctx} u"));
            assert_close(gv, wv, F64_EPS, &format!("{ctx} v"));
            n += 1;
        }
    }
    assert!(n > 500, "zu wenige Punkte: {n}");
}

#[test]
fn vignette_wie_ts() {
    let f = fx();
    let all = cases(&f, "vignetteMultiplier");
    let mut n = 0;
    for c in &all {
        let g = num(&c.input["vignette"]);
        let want = c.output.as_array().expect("Ausgabe");
        let pts = points(&c.input["points"]);
        assert_eq!(pts.len(), want.len(), "{}", c.name);
        for ((u, v), w) in pts.into_iter().zip(want) {
            let ctx = format!("{} ({u}, {v})", c.name);
            assert_close(vignette_multiplier(u, v, g), num(w), F64_EPS, &ctx);
            n += 1;
        }
    }
    assert!(n > 500, "zu wenige Punkte: {n}");
}

#[test]
fn profil_suche_wie_ts() {
    let f = fx();
    let sample = sample(&f);
    let all = cases(&f, "findLensProfile");
    for c in &all {
        let list: &[LensProfile] = match c.input["list"].as_str() {
            Some("profiles") => profiles(),
            Some("sample") => &sample,
            other => panic!("{}: unbekannte Liste {other:?}", c.name),
        };
        let focal = match &c.input["focalLen"] {
            Value::Null => None,
            v => Some(num(v)),
        };
        let r = find_lens_profile(
            opt_str(&c.input["make"]),
            opt_str(&c.input["model"]),
            focal,
            list,
        );
        let id = r.profile.map(|p| p.id.as_str());
        assert_eq!(id, opt_str(&c.output["profileId"]), "{}", c.name);
        assert_eq!(
            serde_json::to_value(r.reason).expect("reason"),
            c.output["reason"],
            "{}",
            c.name
        );
        // Treffer ist ein Element der uebergebenen Liste, keine Kopie.
        if let Some(p) = r.profile {
            assert!(list.iter().any(|q| std::ptr::eq(p, q)), "{}", c.name);
        }
    }
}

#[test]
fn alle_profile_laden() {
    let f = fx();
    let want = &cases(&f, "PROFILES")[0].output;
    let got = serde_json::to_value(profiles()).expect("PROFILES serialisieren");
    assert!(json_eq(&got, want), "Profile weichen von TS ab");
    // Anzahl gegen die Datei selbst (Reihenfolge ist Semantik, first match wins).
    let raw: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../schemas/lensfun-profiles.json"
    )))
    .expect("schemas/lensfun-profiles.json");
    assert_eq!(raw["version"], json!(1));
    let file = raw["profiles"].as_array().expect("profiles");
    assert_eq!(profiles().len(), file.len());
    assert_eq!(profiles().len(), 18);
    for (p, q) in profiles().iter().zip(file) {
        assert_eq!(json!(p.id), q["id"]);
    }
    let ids: HashSet<&str> = profiles().iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids.len(), profiles().len(), "Profil-ids doppelt");
    for p in profiles() {
        assert!((-1.0..=1.0).contains(&p.k1), "{}: k1", p.id);
        assert!((-1.0..=1.0).contains(&p.vignette), "{}: vignette", p.id);
        assert!(
            p.id.len() <= 80,
            "{}: id laenger als lensProfileId erlaubt",
            p.id
        );
    }
}

#[test]
fn profil_zu_korrektur_wie_ts() {
    let f = fx();
    let all = cases(&f, "profileToCorrection");
    for c in &all {
        let p = LensProfile {
            id: c.name.clone(),
            make: "X".into(),
            model_match: "Y".into(),
            focal_min: None,
            focal_max: None,
            k1: num(&c.input["k1"]),
            vignette: num(&c.input["vignette"]),
            comment: None,
        };
        assert_lens(profile_to_correction(&p), &c.output, F64_EPS, &c.name);
    }
}

#[test]
fn wireformat_wie_ts() {
    let c = LensCorrection {
        distortion: 0.5,
        vignette: -0.25,
        tca_r: 0.125,
        tca_b: -1.0,
    };
    let v = serde_json::to_value(c).expect("serialisieren");
    assert!(json_eq(
        &v,
        &json!({"distortion": 0.5, "vignette": -0.25, "tcaR": 0.125, "tcaB": -1})
    ));
    let back: LensCorrection = serde_json::from_value(v).expect("lesen");
    assert_eq!(back, c);
    for r in [
        LookupReason::Matched,
        LookupReason::NoMake,
        LookupReason::NoModel,
        LookupReason::NoMatch,
    ] {
        let s = serde_json::to_value(r).expect("reason");
        let back: LookupReason = serde_json::from_value(s.clone()).expect("reason lesen");
        assert_eq!(back, r, "{s}");
    }
    assert_eq!(
        serde_json::to_value(LookupReason::NoMake).expect("reason"),
        json!("no-make")
    );
    // Optionale Felder fehlen beim Schreiben, statt als null zu erscheinen.
    let p = LensProfile {
        id: "a".into(),
        make: "B".into(),
        model_match: "C".into(),
        focal_min: None,
        focal_max: Some(35.0),
        k1: -0.2,
        vignette: 0.3,
        comment: None,
    };
    let v = serde_json::to_value(&p).expect("Profil");
    assert!(json_eq(
        &v,
        &json!({"id": "a", "make": "B", "modelMatch": "C", "focalMax": 35, "k1": -0.2, "vignette": 0.3})
    ));
}

// --- N4: Profil-Automatik beim Oeffnen (Editor.tsx:806-816) --------------

#[test]
fn auto_lens_treffer() {
    let (korr, id) = auto_lens(Some("Nikon"), Some("NIKON D7100"), Some(18.0)).expect("Treffer");
    assert_eq!(id, "nikon-d7100-dx-wide");
    assert_close(korr.distortion, -0.7, F64_EPS, "distortion");
    assert_close(korr.vignette, 0.3, F64_EPS, "vignette");
    assert_eq!((korr.tca_r, korr.tca_b), (0.0, 0.0));
}

#[test]
fn auto_lens_ohne_make() {
    assert_eq!(auto_lens(None, Some("NIKON D7100"), Some(18.0)), None);
}

#[test]
fn auto_lens_leerer_make() {
    assert_eq!(auto_lens(Some(""), Some("NIKON D7100"), Some(18.0)), None);
    assert_eq!(auto_lens(Some("Nikon"), Some(""), Some(18.0)), None);
}

#[test]
fn auto_lens_brennweite_fehlt() {
    let (_, id) = auto_lens(Some("NIKON"), Some("D7100"), None).expect("Treffer");
    assert_eq!(id, "nikon-d7100-dx-wide", "erstes D7100-Profil gewinnt");
}

#[test]
fn auto_lens_grenzen_inklusiv() {
    let (_, id) = auto_lens(Some("Nikon"), Some("NIKON D7100"), Some(35.0)).expect("Treffer");
    assert_eq!(
        id, "nikon-d7100-dx-wide",
        "35 mm liegt noch im ersten Bereich"
    );
    let (_, id) = auto_lens(Some("Nikon"), Some("NIKON D7100"), Some(36.0)).expect("Treffer");
    assert_eq!(id, "nikon-d7100-dx-mid");
}

#[test]
fn auto_lens_kein_z_modell() {
    assert_eq!(
        auto_lens(Some("Nikon"), Some("NIKON Z 6_3"), Some(50.0)),
        None
    );
}
