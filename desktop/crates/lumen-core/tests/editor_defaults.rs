//! N7 `editor::defaults` (Ruling 16): Standardstand des Editors und Batch-Basis
//! fuer Bilder ohne Edit (Server-Form `presets.py:411` plus Linsenautomatik bei RAW).

use lumen_core::adjustments::{Adjustments, ProcessVersion};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::EditorState;
use lumen_core::editor::defaults::{batch_base_without_edit, default_edit_state};
use lumen_core::lens_profile::auto_lens;

const MAKE: Option<&str> = Some("Nikon");
const MODEL: Option<&str> = Some("NIKON D7100");
const FOCAL: Option<f64> = Some(18.0);

fn server_form() -> ImageEditState {
    ImageEditState {
        adjustments: Adjustments::new_image(),
        masks: Vec::new(),
        crop: None,
        straighten_angle: 0.0,
        lens_correction: None,
        lens_profile_id: None,
        manual_lens_override: false,
    }
}

#[test]
fn default_edit_state_wie_app() {
    let app = EditorState::new().to_edit_state();
    // JPEG: kein Profil, auch mit passenden Kameradaten.
    assert_eq!(default_edit_state(false, MAKE, MODEL, FOCAL), app);
    // RAW ohne Profiltreffer bzw. ohne Kameradaten.
    assert_eq!(
        default_edit_state(true, Some("Acme"), Some("X1"), Some(50.0)),
        app
    );
    assert_eq!(default_edit_state(true, None, None, None), app);
    // RAW mit Profiltreffer: Automatik wie `auto_lens`.
    let (korrektur, id) = auto_lens(MAKE, MODEL, FOCAL).expect("Testkamera hat ein Profil");
    let mut erwartet = app.clone();
    erwartet.lens_correction = Some(korrektur);
    erwartet.lens_profile_id = Some(id.to_owned());
    erwartet.manual_lens_override = false;
    let st = default_edit_state(true, MAKE, MODEL, FOCAL);
    assert_eq!(st, erwartet);
    assert!(id.starts_with("nikon-d7100"), "{id}");
}

#[test]
fn batch_basis_jpeg_server_form() {
    let st = batch_base_without_edit(false, MAKE, MODEL, FOCAL);
    assert_eq!(st.crop, None);
    assert_eq!(st.lens_correction, None);
    assert_eq!(st.lens_profile_id, None);
    assert_eq!(st.adjustments.process_version, Some(ProcessVersion::V2));
    assert_eq!(st, server_form());
}

#[test]
fn batch_basis_raw_mit_profil() {
    let st = batch_base_without_edit(true, MAKE, MODEL, FOCAL);
    let (korrektur, id) = auto_lens(MAKE, MODEL, FOCAL).unwrap();
    let mut erwartet = server_form();
    erwartet.lens_correction = Some(korrektur);
    erwartet.lens_profile_id = Some(id.to_owned());
    assert_eq!(st, erwartet);
    assert_eq!(st.crop, None);
    assert!(!st.manual_lens_override);
}

#[test]
fn batch_basis_raw_ohne_profil_gleich_server() {
    assert_eq!(
        batch_base_without_edit(true, Some("Acme"), Some("X1"), Some(50.0)),
        server_form()
    );
    assert_eq!(
        batch_base_without_edit(true, None, None, None),
        server_form()
    );
}
