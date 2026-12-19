//! Batch-Apply eines Presets (N7, Port des seit N9 entfernten Server-Endpoints
//! `POST /presets/{id}/apply`):
//! je Basis `merge_groups`, danach die Pruefung wie Pydantic
//! `ImageEditState`. Kein Klemmen (Server-Paritaet; der Editor klemmt beim
//! Laden per `apply_edit_state`), alles oder nichts.

use thiserror::Error;

use crate::adjustments::LEGACY_PROCESS_VERSION;
use crate::edit_state::ImageEditState;
use crate::profile_groups::{GroupSet, merge_groups};
use crate::validate::Validate;

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum BatchError {
    /// Keine Gruppe angehakt (Server 422).
    #[error("Keine Gruppe ausgewählt.")]
    NoGroups,
    /// Ergebnis fuer das Bild an `index` ist ungueltig; die App setzt den
    /// Dateinamen ein.
    #[error("Preset-Daten ungültig für Bild {index}: {reason}")]
    Invalid { index: usize, reason: String },
}

/// Neue Staende fuer alle Basen (gleiche Reihenfolge). Fehlt nach dem Merge
/// die PV, gilt 1 (`ImageEditState._fill_process_version`: gespeicherter
/// Stand ohne Feld = vor H1 bearbeitet).
pub fn batch_states(
    bases: &[ImageEditState],
    profile: &ImageEditState,
    groups: &GroupSet,
) -> Result<Vec<ImageEditState>, BatchError> {
    if groups.is_empty() {
        return Err(BatchError::NoGroups);
    }
    bases
        .iter()
        .enumerate()
        .map(|(index, base)| {
            let mut next = merge_groups(base, profile, groups);
            next.adjustments.process_version = next
                .adjustments
                .process_version
                .or(Some(LEGACY_PROCESS_VERSION));
            next.validate().map_err(|e| BatchError::Invalid {
                index,
                reason: e.to_string(),
            })?;
            Ok(next)
        })
        .collect()
}
