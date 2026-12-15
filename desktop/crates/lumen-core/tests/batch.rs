//! `lumen_core::batch::batch_states`: Batch-Merge wie
//! `backend/app/routers/presets.py:366-486` (merge_edit_state + Pydantic
//! `ImageEditState`), ohne Klemmen, alles oder nichts.

use lumen_core::adjustments::ProcessVersion;
use lumen_core::batch::{BatchError, batch_states};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::defaults::batch_base_without_edit;
use lumen_core::lens::LensCorrection;
use lumen_core::presets::{PresetBody, profile_state};
use lumen_core::profile_groups::{GroupKey, GroupSet, default_enabled_groups};
use lumen_core::transform::CropRect;
use serde_json::{Value, json};

fn state(v: Value) -> ImageEditState {
    serde_json::from_value(v).expect("Wire-Stand")
}

fn profil(v: Value) -> ImageEditState {
    let b: PresetBody = serde_json::from_value(v).expect("Preset-Body");
    profile_state(&b)
}

fn gruppen(keys: &[GroupKey]) -> GroupSet {
    keys.iter().copied().collect()
}

/// Gespeicherter Edit eines Bildes (PV 2, Crop, Winkel, Linse).
fn edit_pv2() -> ImageEditState {
    state(json!({
        "adjustments": { "exposure": 0.4, "processVersion": 2 },
        "crop": { "x0": 0.1, "y0": 0.1, "x1": 0.9, "y1": 0.9 },
        "straightenAngle": 0.05,
        "lensCorrection": { "distortion": 0.2, "vignette": 0, "tcaR": 0, "tcaB": 0 },
        "lensProfileId": "nikon-z-24-70-f4",
        "manualLensOverride": true
    }))
}

#[test]
fn pv_bild_ohne_edit_2() {
    let base = batch_base_without_edit(false, None, None, None);
    let p = profil(json!({ "adjustments": { "exposure": 0.3 } }));
    let out = batch_states(&[base], &p, &default_enabled_groups()).expect("ok");
    assert_eq!(out[0].adjustments.process_version, Some(ProcessVersion::V2));
    assert_eq!(out[0].adjustments.exposure, 0.3);
    // Server-Form: kein Crop, keine Linse.
    assert_eq!(out[0].crop, None);
    assert_eq!(out[0].lens_correction, None);
}

#[test]
fn pv_edit_ohne_pv_1() {
    // Gespeicherter Stand ohne PV = vor H1 bearbeitet -> PV1 (Pydantic-Fill).
    let base = state(json!({ "adjustments": { "exposure": 0.4 } }));
    assert_eq!(base.adjustments.process_version, None);
    let p = profil(json!({ "adjustments": { "vibrance": 0.2 } }));
    let out = batch_states(&[base], &p, &default_enabled_groups()).expect("ok");
    assert_eq!(out[0].adjustments.process_version, Some(ProcessVersion::V1));
}

#[test]
fn preset_ohne_pv_laesst_bild_pv() {
    let p = profil(json!({ "adjustments": { "contrast": 0.2 } }));
    let mut pv1 = edit_pv2();
    pv1.adjustments.process_version = Some(ProcessVersion::V1);
    let out = batch_states(&[edit_pv2(), pv1], &p, &default_enabled_groups()).expect("ok");
    assert_eq!(out[0].adjustments.process_version, Some(ProcessVersion::V2));
    assert_eq!(out[1].adjustments.process_version, Some(ProcessVersion::V1));
}

#[test]
fn preset_pv1_nur_mit_tone() {
    let p = profil(json!({ "adjustments": { "processVersion": 1, "exposure": 0.1 } }));
    let mit = batch_states(&[edit_pv2()], &p, &gruppen(&[GroupKey::Tone])).expect("ok");
    assert_eq!(mit[0].adjustments.process_version, Some(ProcessVersion::V1));
    let ohne = batch_states(&[edit_pv2()], &p, &gruppen(&[GroupKey::Color])).expect("ok");
    assert_eq!(
        ohne[0].adjustments.process_version,
        Some(ProcessVersion::V2)
    );
    assert_eq!(ohne[0].adjustments.exposure, 0.4, "tone nicht angehakt");
}

#[test]
fn crop_lens_default_aus() {
    let p = profil(json!({
        "adjustments": { "exposure": 0.1 },
        "geometry": {
            "crop": { "x0": 0.2, "y0": 0.2, "x1": 0.7, "y1": 0.7 },
            "straightenAngle": 0.1,
            "lensCorrection": { "distortion": -0.5, "vignette": 0.1, "tcaR": 0, "tcaB": 0 },
            "lensProfileId": "x",
            "manualLensOverride": false
        }
    }));
    let base = edit_pv2();
    let out = batch_states(std::slice::from_ref(&base), &p, &default_enabled_groups()).expect("ok");
    assert_eq!(out[0].crop, base.crop);
    assert_eq!(out[0].straighten_angle, base.straighten_angle);
    assert_eq!(out[0].lens_correction, base.lens_correction);
    assert_eq!(out[0].lens_profile_id, base.lens_profile_id);
    assert!(out[0].manual_lens_override);
    let mut alle = default_enabled_groups();
    alle.extend([GroupKey::Crop, GroupKey::Lens]);
    let out = batch_states(&[base], &p, &alle).expect("ok");
    assert_eq!(
        out[0].crop,
        Some(CropRect {
            x0: 0.2,
            y0: 0.2,
            x1: 0.7,
            y1: 0.7
        })
    );
    assert_eq!(out[0].straighten_angle, 0.1);
    assert_eq!(out[0].lens_profile_id.as_deref(), Some("x"));
    assert!(!out[0].manual_lens_override);
}

#[test]
fn masken_ersetzt_auch_durch_leer() {
    let mut base = edit_pv2();
    base.masks = state(json!({
        "adjustments": {},
        "masks": [{
            "type": "linear",
            "mask": { "p1": { "u": 0.5, "v": 0 }, "p2": { "u": 0.5, "v": 0.6 }, "feather": 0.3 },
            "localAdj": { "exposure": -0.8, "contrast": 0, "saturation": 0, "temperature": 0 }
        }]
    }))
    .masks;
    assert_eq!(base.masks.len(), 1);
    let p = profil(json!({ "adjustments": {} }));
    let out = batch_states(
        std::slice::from_ref(&base),
        &p,
        &gruppen(&[GroupKey::Masks]),
    )
    .expect("ok");
    assert!(out[0].masks.is_empty(), "leere Preset-Masken ersetzen");
    let out = batch_states(&[base], &p, &gruppen(&[GroupKey::Tone])).expect("ok");
    assert_eq!(out[0].masks.len(), 1, "Masken nicht angehakt");
}

#[test]
fn fehlende_geometrie_defaults() {
    // Preset ohne Geometrie mit crop+lens: _DEFAULT_GEOMETRY (null/0/false).
    let p = profil(json!({ "adjustments": {} }));
    let out = batch_states(
        &[edit_pv2()],
        &p,
        &gruppen(&[GroupKey::Crop, GroupKey::Lens]),
    )
    .expect("ok");
    assert_eq!(out[0].crop, None);
    assert_eq!(out[0].straighten_angle, 0.0);
    assert_eq!(out[0].lens_correction, None);
    assert_eq!(out[0].lens_profile_id, None);
    assert!(!out[0].manual_lens_override);
}

#[test]
fn ungueltiger_winkel_index() {
    let mut kaputt = edit_pv2();
    kaputt.straighten_angle = 4.0; // ausserhalb +-3,15
    let p = profil(json!({ "adjustments": {} }));
    match batch_states(
        &[edit_pv2(), kaputt, edit_pv2()],
        &p,
        &default_enabled_groups(),
    ) {
        Err(BatchError::Invalid { index, reason }) => {
            assert_eq!(index, 1);
            assert!(reason.contains("straightenAngle"), "{reason}");
        }
        other => panic!("erwartet Invalid, bekommen {other:?}"),
    }
}

#[test]
fn keine_gruppe_fehler() {
    let p = profil(json!({ "adjustments": {} }));
    assert_eq!(
        batch_states(&[edit_pv2()], &p, &GroupSet::new()),
        Err(BatchError::NoGroups)
    );
}

#[test]
fn kein_klemmen() {
    // Winkel ueber +-10 Grad (aber in +-3,15), Mini-Crop und Linse am Rand
    // bleiben, wie sie sind (Klemmen erst beim Laden im Editor).
    let p = profil(json!({
        "adjustments": {},
        "geometry": { "crop": { "x0": 0.5, "y0": 0.5, "x1": 0.51, "y1": 0.51 } }
    }));
    let mut base = edit_pv2();
    base.straighten_angle = 0.5;
    base.lens_correction = Some(LensCorrection {
        distortion: 1.0,
        vignette: -1.0,
        tca_r: 0.0,
        tca_b: 0.0,
    });
    let out =
        batch_states(std::slice::from_ref(&base), &p, &gruppen(&[GroupKey::Crop])).expect("ok");
    assert_eq!(
        out[0].crop,
        Some(CropRect {
            x0: 0.5,
            y0: 0.5,
            x1: 0.51,
            y1: 0.51
        })
    );
    let out =
        batch_states(std::slice::from_ref(&base), &p, &gruppen(&[GroupKey::Tone])).expect("ok");
    assert_eq!(out[0].straighten_angle, 0.5);
    assert_eq!(out[0].lens_correction, base.lens_correction);
}
