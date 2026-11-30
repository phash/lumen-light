//! Beispieldatei aus der Spec („Format (Version 1)“).
#![allow(dead_code)]

use std::path::PathBuf;

use lumen_core::adjustments::{Adjustments, ProcessVersion, ToneCurve, ToneCurvePoint};
use lumen_core::edit_state::ImageEditState;
use lumen_core::lens::LensCorrection;
use lumen_core::transform::CropRect;
use lumen_sidecar::{Fingerprint, ImageRef, SidecarFile};

/// Repo-Wurzel fuer Laufzeit-Pfade: `LUMEN_REPO_ROOT`, sonst relativ zum
/// Crate (wie lumen-core `tests/common::repo_root`). Die Windows-VM kennt den
/// testbox-Pfad aus `CARGO_MANIFEST_DIR` nicht.
pub fn repo_root() -> PathBuf {
    match std::env::var_os("LUMEN_REPO_ROOT") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
    }
}

pub fn beispiel_fingerabdruck() -> Fingerprint {
    let mut b = [0u8; 32];
    b[0] = 0x9f;
    b[1] = 0x2c;
    for (i, v) in b.iter_mut().enumerate().skip(2) {
        *v = (i as u8).wrapping_mul(37);
    }
    Fingerprint(b)
}

pub fn beispiel_stand() -> ImageEditState {
    let mut a = Adjustments::new_image();
    a.exposure = 0.35;
    a.contrast = 0.1;
    a.highlights = -0.2;
    a.shadows = 0.15;
    a.temperature = 0.05;
    a.vibrance = 0.2;
    a.process_version = Some(ProcessVersion::V2);
    a.tone_curve = Some(ToneCurve {
        points: vec![
            ToneCurvePoint { x: 0.0, y: 0.0 },
            ToneCurvePoint { x: 0.5, y: 0.56 },
            ToneCurvePoint { x: 1.0, y: 1.0 },
        ],
    });
    ImageEditState {
        adjustments: a,
        masks: vec![],
        crop: Some(CropRect::default()),
        straighten_angle: 0.0,
        lens_correction: Some(LensCorrection::default()),
        lens_profile_id: None,
        manual_lens_override: false,
    }
}

pub fn beispiel() -> SidecarFile {
    SidecarFile {
        writer: "Lumen 0.1.0".to_owned(),
        saved_at: "2026-11-30T14:03:12.345Z".to_owned(),
        image: ImageRef {
            file_name: "DSC_0001.NEF".to_owned(),
            path: None,
            size: 30_411_264,
            fingerprint: beispiel_fingerabdruck(),
        },
        edit_state: beispiel_stand(),
    }
}

/// Beispieldatei als JSON-Wert, zum gezielten Verbiegen in Tests.
pub fn beispiel_json() -> serde_json::Value {
    serde_json::from_slice(&lumen_sidecar::to_bytes(&beispiel())).unwrap()
}

pub fn bytes(v: &serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(v).unwrap()
}
