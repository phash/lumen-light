//! `lumen_core::presets`: Profil aus einem Preset, Namens- und Body-Pruefung,
//! Dateiname fuer den YAML-Export (Spec N7 "presets", "YAML").

use lumen_core::adjustments::{Adjustments, ProcessVersion};
use lumen_core::edit_state::PresetGeometry;
use lumen_core::lens::LensCorrection;
use lumen_core::mask_serializer::PresetMask;
use lumen_core::presets::{
    MAX_PRESET_NAME_CHARS, PresetBody, PresetError, export_file_name, profile_state, validate_body,
    validate_preset_name,
};
use lumen_core::transform::CropRect;
use serde_json::json;

fn maske() -> PresetMask {
    serde_json::from_value(json!({
        "type": "radial",
        "mask": { "center": { "u": 0.4, "v": 0.45 }, "rx": 0.2, "ry": 0.3, "feather": 0.5 },
        "localAdj": { "exposure": 0.5, "contrast": 0, "saturation": 0, "temperature": 0 }
    }))
    .expect("Maske")
}

fn body(geometry: Option<PresetGeometry>) -> PresetBody {
    let mut adjustments: Adjustments =
        serde_json::from_value(json!({ "exposure": 0.3, "vibrance": -0.2 })).expect("Regler");
    adjustments.process_version = None;
    PresetBody {
        adjustments,
        masks: vec![maske()],
        geometry,
    }
}

#[test]
fn profile_state_geometrie_defaults() {
    let b = body(None);
    let s = profile_state(&b);
    assert_eq!(s.adjustments, b.adjustments, "Regler unveraendert");
    assert_eq!(s.adjustments.process_version, None, "PV bleibt offen");
    assert_eq!(s.masks, b.masks);
    assert_eq!(s.crop, None);
    assert_eq!(s.straighten_angle, 0.0);
    assert_eq!(s.lens_correction, None);
    assert_eq!(s.lens_profile_id, None);
    assert!(!s.manual_lens_override);

    let geo = PresetGeometry {
        crop: Some(CropRect {
            x0: 0.1,
            y0: 0.2,
            x1: 0.8,
            y1: 0.9,
        }),
        straighten_angle: -0.05,
        lens_correction: Some(LensCorrection {
            distortion: 0.2,
            vignette: -0.1,
            tca_r: 0.0,
            tca_b: 0.0,
        }),
        lens_profile_id: Some("nikon-z-24-70-f4".to_owned()),
        manual_lens_override: true,
    };
    let s = profile_state(&body(Some(geo.clone())));
    assert_eq!(s.crop, geo.crop);
    assert_eq!(s.straighten_angle, geo.straighten_angle);
    assert_eq!(s.lens_correction, geo.lens_correction);
    assert_eq!(s.lens_profile_id, geo.lens_profile_id);
    assert!(s.manual_lens_override);
}

#[test]
fn name_grenzen() {
    assert_eq!(MAX_PRESET_NAME_CHARS, 80);
    assert_eq!(validate_preset_name(""), Err(PresetError::EmptyName));
    assert_eq!(validate_preset_name("  \t "), Err(PresetError::EmptyName));
    assert_eq!(validate_preset_name(" a "), Ok("a".to_owned()));
    // Trim-Menge wie JS `name.trim()` (`PresetDialog.tsx:355`): U+FEFF zaehlt
    // als Leerraum, U+0085 nicht (anders als Rust `str::trim`).
    assert_eq!(
        validate_preset_name("\u{feff}"),
        Err(PresetError::EmptyName)
    );
    assert_eq!(
        validate_preset_name("\u{feff} \u{feff}"),
        Err(PresetError::EmptyName)
    );
    assert_eq!(
        validate_preset_name("\u{feff}Name\u{3000}"),
        Ok("Name".to_owned())
    );
    assert_eq!(
        validate_preset_name("\u{85}a\u{85}"),
        Ok("\u{85}a\u{85}".to_owned())
    );
    let n80 = "x".repeat(80);
    assert_eq!(validate_preset_name(&format!("  {n80}  ")), Ok(n80));
    assert_eq!(
        validate_preset_name(&"x".repeat(81)),
        Err(PresetError::NameTooLong)
    );
    // "ä" zaehlt als ein Zeichen (Codepunkte wie Pydantic), nicht 2 Bytes.
    let ae80 = "ä".repeat(80);
    assert_eq!(validate_preset_name(&ae80), Ok(ae80.clone()));
    assert_eq!(
        validate_preset_name(&"ä".repeat(81)),
        Err(PresetError::NameTooLong)
    );
    assert_eq!(
        PresetError::EmptyName.to_string(),
        "Name darf nicht leer sein."
    );
    assert_eq!(
        PresetError::NameTooLong.to_string(),
        "Name ist zu lang (max. 80 Zeichen)."
    );
}

#[test]
fn export_file_name_ascii_und_geraete() {
    assert_eq!(export_file_name("Schöner Abend"), "Sch_ner_Abend.yaml");
    assert_eq!(export_file_name("Portrait"), "Portrait.yaml");
    assert_eq!(export_file_name("a  /\\ b"), "a_b.yaml");
    assert_eq!(export_file_name("v1.2-final_x"), "v1.2-final_x.yaml");
    assert_eq!(export_file_name("CON"), "_CON.yaml");
    assert_eq!(export_file_name("lpt9"), "_lpt9.yaml");
    assert_eq!(export_file_name("Nul"), "_Nul.yaml");
    assert_eq!(export_file_name("COM1"), "_COM1.yaml");
    // Windows reserviert auch "CON.irgendwas".
    assert_eq!(export_file_name("con.v2"), "_con.v2.yaml");
    // Kein Geraetename: Praefix/Suffix, COM0, LPT10.
    assert_eq!(export_file_name("CONSOLE"), "CONSOLE.yaml");
    assert_eq!(export_file_name("COM0"), "COM0.yaml");
    assert_eq!(export_file_name("LPT10"), "LPT10.yaml");
}

#[test]
fn body_neuere_felder_abgelehnt() {
    let ok: PresetBody =
        serde_json::from_value(json!({ "adjustments": { "exposure": 0.1 } })).expect("Body");
    assert!(ok.masks.is_empty());
    assert_eq!(ok.geometry, None);
    assert_eq!(ok.adjustments.noise_reduction_detail, 0.5);
    assert_eq!(ok.adjustments.process_version, None);
    assert!(
        serde_json::from_value::<PresetBody>(json!({ "adjustments": {}, "plugins": {} })).is_err(),
        "unbekannter Block"
    );
    assert!(
        serde_json::from_value::<PresetBody>(json!({ "adjustments": { "dehaze": 0.2 } })).is_err(),
        "unbekannter Regler"
    );
    assert!(
        serde_json::from_value::<PresetBody>(
            json!({ "adjustments": {}, "geometry": { "skew": 1 } })
        )
        .is_err(),
        "unbekanntes Geometrie-Feld"
    );
    // PV 2 wird gelesen.
    let pv: PresetBody =
        serde_json::from_value(json!({ "adjustments": { "processVersion": 2 } })).expect("PV");
    assert_eq!(pv.adjustments.process_version, Some(ProcessVersion::V2));
}

#[test]
fn validate_body_grenzen_mit_n1_texten() {
    assert_eq!(validate_body(&body(None)), Ok(()));
    let mut b = body(None);
    b.adjustments.exposure = 7.0;
    match validate_body(&b) {
        Err(PresetError::Invalid(t)) => {
            assert!(
                t.starts_with("Profil-Datei hat ungültige Anpassungen: "),
                "{t}"
            );
        }
        other => panic!("erwartet Invalid, bekommen {other:?}"),
    }
    let mut b = body(None);
    b.masks = vec![maske(); 5];
    match validate_body(&b) {
        Err(PresetError::Invalid(t)) => {
            assert!(t.starts_with("Profil-Datei hat ungültige Masken: "), "{t}");
        }
        other => panic!("erwartet Invalid, bekommen {other:?}"),
    }
    // Preset-Geometrie nur +-0,18 (MAX_PRESET_STRAIGHTEN).
    let b = body(Some(PresetGeometry {
        straighten_angle: 0.2,
        ..PresetGeometry::default()
    }));
    match validate_body(&b) {
        Err(PresetError::Invalid(t)) => {
            assert!(
                t.starts_with("Profil-Datei hat eine ungültige Geometrie: "),
                "{t}"
            );
        }
        other => panic!("erwartet Invalid, bekommen {other:?}"),
    }
}
