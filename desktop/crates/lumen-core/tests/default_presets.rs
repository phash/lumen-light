//! Die 20 Default-Presets aus `backend/schemas/default-presets.json`
//! (Single Source fuer Backend-Sync-Test und Desktop, Spec N7 "Default-Presets").

use std::collections::BTreeSet;

use lumen_core::adjustments::DEFAULT_NOISE_REDUCTION_DETAIL;
use lumen_core::presets::{
    DefaultPresets, PresetError, default_presets, suggestion_key, validate_body,
    validate_preset_name,
};
use lumen_core::profile_yaml::{ProfileFile, parse_profile_yaml, serialize_profile_yaml};
use lumen_core::suggest_preset::Genre;

const GENRES: [Genre; 6] = [
    Genre::Portrait,
    Genre::Landschaft,
    Genre::Stadt,
    Genre::Natur,
    Genre::Tiere,
    Genre::Sport,
];

#[test]
fn zwanzig_eindeutig_gueltig() {
    let d = default_presets();
    assert_eq!(d.version, 1);
    assert_eq!(d.presets.len(), 20);
    let keys: BTreeSet<&str> = d.presets.iter().map(|p| p.key.as_str()).collect();
    let names: BTreeSet<&str> = d.presets.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(keys.len(), 20, "Schluessel eindeutig");
    assert_eq!(names.len(), 20, "Namen eindeutig");
    for p in &d.presets {
        assert_eq!(
            validate_preset_name(&p.name).as_deref(),
            Ok(p.name.as_str()),
            "{}",
            p.key
        );
        assert_eq!(validate_body(&p.body), Ok(()), "{}", p.key);
        assert_eq!(p.version_added, 1, "{}", p.key);
        assert!(p.body.masks.is_empty(), "{}", p.key);
        assert_eq!(p.body.geometry, None, "{}", p.key);
    }
    let erste: Vec<&str> = d.presets.iter().take(4).map(|p| p.key.as_str()).collect();
    assert_eq!(erste, ["neutral", "punchy", "soft-mood", "bw-prep"]);
    assert_eq!(d.presets[19].key, "architecture-detail");
}

#[test]
fn genre_namen_vorhanden() {
    let d = default_presets();
    for g in GENRES {
        let name = format!("{g:?}");
        let key = suggestion_key(g);
        let p = d
            .presets
            .iter()
            .find(|p| p.key == key)
            .unwrap_or_else(|| panic!("kein Default mit Schluessel {key}"));
        assert_eq!(p.name, name, "{key}");
    }
    let keys: Vec<&str> = GENRES.into_iter().map(suggestion_key).collect();
    assert_eq!(
        keys,
        [
            "portrait",
            "landscape",
            "city",
            "nature",
            "animals",
            "sport"
        ]
    );
}

#[test]
fn werte_stichprobe() {
    let d = default_presets();
    let by = |k: &str| {
        &d.presets
            .iter()
            .find(|p| p.key == k)
            .unwrap_or_else(|| panic!("{k} fehlt"))
            .body
            .adjustments
    };
    let arch = d
        .presets
        .iter()
        .find(|p| p.key == "architecture-detail")
        .expect("architecture-detail");
    assert_eq!(arch.name, "Architektur-Detail");
    assert_eq!(arch.body.adjustments.local_contrast, 0.4);
    assert_eq!(arch.body.adjustments.sharpness, 0.2);
    assert_eq!(by("astro").shadows, 0.5);
    assert_eq!(by("astro").noise_reduction, 0.4);
    assert_eq!(by("bw-prep").saturation, -1.0);
    assert_eq!(by("snow").exposure, -0.15);
    assert_eq!(by("wedding").local_contrast, -0.1);
}

#[test]
fn normalisiert_nr_detail_0_5() {
    for p in &default_presets().presets {
        let a = &p.body.adjustments;
        assert_eq!(
            a.noise_reduction_detail, DEFAULT_NOISE_REDUCTION_DETAIL,
            "{}",
            p.key
        );
        assert_eq!(a.noise_reduction_color, 0.0, "{}", p.key);
        assert_eq!(a.process_version, None, "{}", p.key);
        assert_eq!(a.hsl, None, "{}", p.key);
        assert_eq!(a.tone_curve, None, "{}", p.key);
    }
    // Nr. 1-10 setzen Schaerfe & Co. nicht -> 0.
    let punchy = &default_presets().presets[1].body.adjustments;
    assert_eq!(punchy.sharpness, 0.0);
    assert_eq!(punchy.highlight_recovery, 0.0);
}

#[test]
fn yaml_rundreise() {
    for p in &default_presets().presets {
        let file = ProfileFile {
            name: p.name.clone(),
            adjustments: p.body.adjustments.clone(),
            masks: p.body.masks.clone(),
            geometry: p.body.geometry.clone(),
        };
        let back = parse_profile_yaml(&serialize_profile_yaml(&file))
            .unwrap_or_else(|e| panic!("{}: {e}", p.key));
        assert_eq!(back.name, p.name);
        assert_eq!(back.adjustments, p.body.adjustments, "{}", p.key);
        assert_eq!(back.masks, p.body.masks, "{}", p.key);
        assert_eq!(back.geometry, p.body.geometry, "{}", p.key);
    }
}

fn ist_invalid(r: Result<DefaultPresets, PresetError>, was: &str) {
    match r {
        Err(PresetError::Invalid(_)) => {}
        other => panic!("{was}: erwartet Invalid, bekommen {other:?}"),
    }
}

#[test]
fn from_json_fehler() {
    ist_invalid(DefaultPresets::from_json("{"), "kaputtes JSON");
    ist_invalid(
        DefaultPresets::from_json(
            r#"{"version":1,"presets":[
                {"key":"a","name":"A","adjustments":{}},
                {"key":"a","name":"B","adjustments":{}}]}"#,
        ),
        "doppelter Schluessel",
    );
    ist_invalid(
        DefaultPresets::from_json(
            r#"{"version":1,"presets":[
                {"key":"a","name":"A","adjustments":{}},
                {"key":"b","name":"A","adjustments":{}}]}"#,
        ),
        "doppelter Name",
    );
    ist_invalid(
        DefaultPresets::from_json(
            r#"{"version":1,"presets":[{"key":"a","name":"A","adjustments":{"exposure":9}}]}"#,
        ),
        "Regler ausserhalb",
    );
    ist_invalid(
        DefaultPresets::from_json(
            r#"{"version":1,"presets":[{"key":"a","name":"  ","adjustments":{}}]}"#,
        ),
        "leerer Name",
    );
    ist_invalid(
        DefaultPresets::from_json(
            r#"{"version":1,"presets":[{"key":"a","name":"A","versionAdded":2,"adjustments":{}}]}"#,
        ),
        "versionAdded ueber version",
    );
    ist_invalid(
        DefaultPresets::from_json(
            r#"{"version":1,"presets":[{"key":"a","name":"A","adjustments":{},"extra":1}]}"#,
        ),
        "unbekanntes Feld",
    );
    // Gueltig: versionAdded 2 in Datei-Version 2, fehlend = 1.
    let d = DefaultPresets::from_json(
        r#"{"version":2,"presets":[
            {"key":"a","name":"A","adjustments":{}},
            {"key":"b","name":"B","versionAdded":2,"adjustments":{"exposure":0.5},
             "geometry":{"straightenAngle":0.1}}]}"#,
    )
    .expect("gueltig");
    assert_eq!(d.version, 2);
    assert_eq!(d.presets[0].version_added, 1);
    assert_eq!(d.presets[1].version_added, 2);
    assert_eq!(d.presets[1].body.adjustments.exposure, 0.5);
    assert!(d.presets[1].body.geometry.is_some());
}
