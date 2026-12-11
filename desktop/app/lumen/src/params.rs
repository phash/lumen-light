//! Abbildung Bearbeitungsstand → Render-Parameter (Plan N6 Task 20).
//!
//! Eine reine Funktion fuer Editor und Hintergrund-Renderer: der Editor
//! (`LumenApp::develop_params`) und die Auftraege aus `ThumbWanted`
//! (`thumb_jobs`) nutzen dieselbe Abbildung, damit beide Vorschaubilder
//! denselben Stand rendern (A54).

use lumen_core::edit_state::ImageEditState;
use lumen_core::mask::CountingIds;
use lumen_core::mask_serializer::wire_to_masks;
use lumen_gpu::{DevelopParams, Geometry, NoiseModel};

/// Render-Parameter aus einem gespeicherten Stand: normalisiert wie beim
/// Laden in den Editor (`ImageEditState::normalized`: PV fehlt -> 1,
/// Zuschnitt/Winkel/Linse geklemmt), Masken in Wire-Reihenfolge mit
/// fortlaufenden Kennungen, Bypass aus. `noise` geht unveraendert durch
/// (Builder-Ruling 5: der `Developer` skaliert es selbst).
pub fn params_for_state(state: &ImageEditState, noise: Option<NoiseModel>) -> DevelopParams {
    let s = state.clone().normalized();
    let masks = wire_to_masks(&s.masks, &mut CountingIds::default());
    DevelopParams::from_adjustments(&s.adjustments)
        .with_noise(noise)
        .with_geometry(Geometry {
            crop: s.crop.unwrap_or_default(),
            straighten_angle: s.straighten_angle,
            lens: s.lens_correction.unwrap_or_default(),
        })
        .with_masks(masks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::adjustments::Adjustments;
    use lumen_core::editor::EditorState;
    use lumen_core::transform::CropRect;

    #[test]
    fn fehlende_felder_wie_der_editor() {
        let s: ImageEditState = serde_json::from_value(serde_json::json!({
            "adjustments": serde_json::to_value(Adjustments::new_image()).unwrap()
        }))
        .unwrap();
        let p = params_for_state(&s, None);
        assert!(p.geometry.crop.is_identity());
        assert_eq!(p.geometry.straighten_angle, 0.0);
        assert!(p.masks.is_empty());
        assert!(!p.bypass);
        assert_eq!(p.noise, None);
    }

    #[test]
    fn editorstand_rundreise_gleiche_parameter() {
        let mut e = EditorState::new();
        e.adjustments.exposure = 0.7;
        e.crop_rect = CropRect {
            x0: 0.1,
            y0: 0.2,
            x1: 0.8,
            y1: 0.9,
        };
        e.straighten_angle = 0.05;
        let p = params_for_state(&e.to_edit_state(), None);
        assert_eq!(p.adjustments.exposure, 0.7);
        assert_eq!(p.geometry.crop, e.crop_rect);
        assert_eq!(p.geometry.straighten_angle, 0.05);
        // Zweimal normalisiert = einmal normalisiert.
        let q = params_for_state(&e.to_edit_state(), None);
        assert_eq!(p, q);
    }
}
