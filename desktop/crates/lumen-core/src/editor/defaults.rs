//! Standard-Bearbeitungsstaende (N7, Ruling 16): eine Implementierung fuer
//! Editor, Export, Lupe/Vergleich und die Batch-Basis des Katalogs.

use crate::adjustments::Adjustments;
use crate::edit_state::ImageEditState;
use crate::editor::EditorState;
use crate::lens_profile::auto_lens;

/// Stand eines Bildes ohne Edit im Editor: `EditorState::new()` (PV2, voller
/// Crop, Linse Default) plus bei RAW mit Profiltreffer die Profil-Automatik
/// (`lensCorrection`, `lensProfileId`, `manualLensOverride = false`; Web
/// `Editor.tsx:806-816`).
pub fn default_edit_state(
    is_raw: bool,
    make: Option<&str>,
    model: Option<&str>,
    focal: Option<f64>,
) -> ImageEditState {
    let mut st = EditorState::new().to_edit_state();
    apply_auto_lens(&mut st, is_raw, make, model, focal);
    st
}

/// Basis fuer ein Bild ohne Edit im Batch: Server-Form (`presets.py:411`,
/// PV2, `crop`/`lensCorrection`/`lensProfileId` leer) und nur bei RAW mit
/// Profiltreffer die Profil-Automatik (Spec-Autor 8).
pub fn batch_base_without_edit(
    is_raw: bool,
    make: Option<&str>,
    model: Option<&str>,
    focal: Option<f64>,
) -> ImageEditState {
    let mut st = ImageEditState {
        adjustments: Adjustments::new_image(),
        masks: Vec::new(),
        crop: None,
        straighten_angle: 0.0,
        lens_correction: None,
        lens_profile_id: None,
        manual_lens_override: false,
    };
    apply_auto_lens(&mut st, is_raw, make, model, focal);
    st
}

fn apply_auto_lens(
    st: &mut ImageEditState,
    is_raw: bool,
    make: Option<&str>,
    model: Option<&str>,
    focal: Option<f64>,
) {
    if !is_raw {
        return;
    }
    if let Some((korrektur, id)) = auto_lens(make, model, focal) {
        st.lens_correction = Some(korrektur);
        st.lens_profile_id = Some(id.to_owned());
        st.manual_lens_override = false;
    }
}
