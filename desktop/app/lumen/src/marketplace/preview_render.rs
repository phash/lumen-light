//! Vorschaubild fuers Veroeffentlichen (N9 Task 14, Spec „Veröffentlichen
//! aus der App“): Stand fuer die Vorschau (Basis ohne Edit + Preset, nie der
//! eigene Editor-Stand), Gruppen, die das Preset setzt, und Rendern +
//! Kodieren auf dem Thread `lumen-export` (`ExportRenderer`, N8; jeder Pass
//! ueber `GpuScheduler::submit_background_or_stop`). Schreibt nie eine
//! Datei, Begleitdatei oder Katalogzeile.

use lumen_core::batch::batch_states;
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::defaults::batch_base_without_edit;
use lumen_core::presets::{PresetBody, profile_state};
use lumen_core::profile_groups::{GroupKey, GroupSet, merge_groups};
use lumen_gpu::{ExportRenderer, Gpu, GpuError, NoiseModel};
use lumen_raw::Rgb16Image;

use crate::export_worker::PreviewError;
use crate::params::params_for_state;

/// Kamera-Angaben fuer die Basis (Objektivprofil-Automatik wie beim
/// Batch-Apply ohne Edit, Ruling 16).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BaseInfo {
    pub is_raw: bool,
    pub make: Option<String>,
    pub model: Option<String>,
    pub focal_mm: Option<f64>,
}

/// Stand der Vorschau: Basis ohne Edit mit allen Gruppen des Presets.
pub fn preview_state(body: &PresetBody, base: &BaseInfo) -> Option<ImageEditState> {
    let basis = batch_base_without_edit(
        base.is_raw,
        base.make.as_deref(),
        base.model.as_deref(),
        base.focal_mm,
    );
    let alle: GroupSet = GroupKey::ALL.into_iter().collect();
    batch_states(&[basis], &profile_state(body), &alle)
        .ok()
        .and_then(|mut v| v.pop())
}

/// Gruppen, die das Preset setzt: Gruppe `g` aendert einen neutralen
/// Stand (Wire-Feld `groups`, Server prueft gegen `KNOWN_GROUP_KEYS`).
pub fn set_groups(body: &PresetBody) -> Vec<String> {
    let neutral = batch_base_without_edit(false, None, None, None);
    let profil = profile_state(body);
    GroupKey::ALL
        .into_iter()
        .filter(|g| {
            let nur: GroupSet = [*g].into_iter().collect();
            merge_groups(&neutral, &profil, &nur) != neutral
        })
        .map(|g| g.wire_name().to_owned())
        .collect()
}

/// Rendern (ganzes Bild in Kacheln) und stufenweise kodieren.
pub(crate) fn render_and_encode(
    gpu: &Gpu,
    renderer: &ExportRenderer,
    bild: &Rgb16Image,
    state: &ImageEditState,
    noise: Option<NoiseModel>,
    limit: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>, PreviewError> {
    let params = params_for_state(state, noise);
    let voll = renderer
        .render(gpu, bild, &params, stop, &mut |_, _| {})
        .map_err(|e| match e {
            GpuError::Cancelled => PreviewError::Failed(e.to_string()),
            e => PreviewError::Failed(e.to_string()),
        })?;
    lumen_export::encode_preview_under(&voll, limit).map_err(|_| PreviewError::TooBig)
}
