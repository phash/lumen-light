//! Zustand des Editors (`EditorState` in `store.ts`) und Verlaufs-Snapshot
//! (`HistorySnapshot`, `history.ts:22-30`).
//!
//! Im Verlauf stehen die sieben bearbeitenden Felder; `bypass` und die
//! Maskenauswahl nicht. Masken liegen wie im Web-Store mit Kennung vor
//! (`MaskInstance`); in Wire-Form (`PresetMask`) gewandelt wird nur an der
//! Grenze: `to_edit_state` (wie `toEditState`, `Editor.tsx:138-148`) bzw.
//! `apply_edit_state`/`apply_external_edit`. Die Kennungen vergibt der Zustand
//! selbst fortlaufend (`CountingIds`, je Sitzung).

use crate::adjustments::Adjustments;
use crate::edit_state::ImageEditState;
use crate::history::{History, Millis};
use crate::lens::LensCorrection;
use crate::mask::{CountingIds, MaskId, MaskInstance};
use crate::mask_serializer::masks_to_wire;
use crate::transform::CropRect;

/// Stand vor einer Aenderung (`takeSnapshot`, `history.ts:42-54`).
#[derive(Clone, Debug, PartialEq)]
pub struct HistorySnapshot {
    pub adjustments: Adjustments,
    pub masks: Vec<MaskInstance>,
    pub crop_rect: CropRect,
    pub straighten_angle: f64,
    pub lens_correction: LensCorrection,
    pub lens_profile_id: Option<String>,
    pub manual_lens_override: bool,
}

/// Bearbeitungsstand des offenen Bildes. N3 zeigt Masken, Zuschnitt,
/// Begradigung und Objektiv nicht an, reicht sie aber unveraendert durch
/// (Begleitdatei rein, Begleitdatei raus).
#[derive(Clone, Debug)]
pub struct EditorState {
    // im Verlauf
    pub adjustments: Adjustments,
    pub masks: Vec<MaskInstance>,
    pub crop_rect: CropRect,
    pub straighten_angle: f64,
    pub lens_correction: LensCorrection,
    pub lens_profile_id: Option<String>,
    pub manual_lens_override: bool,
    // nicht im Verlauf
    pub bypass: bool,
    pub selected_mask_id: Option<MaskId>,
    pub(super) history: History<HistorySnapshot>,
    pub(super) ids: CountingIds,
    /// Ein Schub wurde innerhalb einer Aktion committet (deren `tick`); der
    /// naechste oeffentliche `tick` meldet das, damit das Signal nicht verloren geht.
    pub(super) committed: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorState {
    /// Stand nach `reset_for_new_image` (Store-Anfangswerte, `store.ts:188-199`).
    pub fn new() -> Self {
        Self {
            adjustments: Adjustments::new_image(),
            masks: Vec::new(),
            crop_rect: CropRect::default(),
            straighten_angle: 0.0,
            lens_correction: LensCorrection::default(),
            lens_profile_id: None,
            manual_lens_override: false,
            bypass: false,
            selected_mask_id: None,
            history: History::new(),
            ids: CountingIds::default(),
            committed: false,
        }
    }

    /// Die sieben Verlaufsfelder als Snapshot.
    pub fn snapshot(&self) -> HistorySnapshot {
        HistorySnapshot {
            adjustments: self.adjustments.clone(),
            masks: self.masks.clone(),
            crop_rect: self.crop_rect,
            straighten_angle: self.straighten_angle,
            lens_correction: self.lens_correction,
            lens_profile_id: self.lens_profile_id.clone(),
            manual_lens_override: self.manual_lens_override,
        }
    }

    /// Snapshot zurueckschreiben (undo/redo, `store.ts:597-607`); Bypass und
    /// Auswahl bleiben wie im Store.
    pub(super) fn restore(&mut self, s: HistorySnapshot) {
        self.adjustments = s.adjustments;
        self.masks = s.masks;
        self.crop_rect = s.crop_rect;
        self.straighten_angle = s.straighten_angle;
        self.lens_correction = s.lens_correction;
        self.lens_profile_id = s.lens_profile_id;
        self.manual_lens_override = s.manual_lens_override;
    }

    /// Wire-Form wie `toEditState` (`Editor.tsx:138-148`): Masken ohne Kennung,
    /// Zuschnitt und Objektiv immer gesetzt.
    pub fn to_edit_state(&self) -> ImageEditState {
        ImageEditState {
            adjustments: self.adjustments.clone(),
            masks: masks_to_wire(&self.masks),
            crop: Some(self.crop_rect),
            straighten_angle: self.straighten_angle,
            lens_correction: Some(self.lens_correction),
            lens_profile_id: self.lens_profile_id.clone(),
            manual_lens_override: self.manual_lens_override,
        }
    }

    /// Die gewaehlte Maske (Builder-Ruling 7: einziger Lesepfad der Auswahl).
    /// Eine verwaiste Kennung (z. B. nach Undo) gilt als nichts gewaehlt
    /// (`selectedMask`, `store.ts:643`).
    pub fn selected_mask(&self) -> Option<&MaskInstance> {
        let id = self.selected_mask_id.as_ref()?;
        self.masks.iter().find(|m| &m.id == id)
    }

    /// Committet einen faelligen Schub (die App ruft das pro Frame).
    /// `true` = seit dem letzten Aufruf wurde ein Schub committet, auch wenn
    /// das schon im `tick` einer Aktion geschah (Signal `edit-changed`).
    pub fn tick(&mut self, now: Millis) -> bool {
        let now_committed = self.history.tick(now);
        std::mem::take(&mut self.committed) || now_committed
    }

    /// Laufenden Schub sofort committen (z. B. vor dem Speichern beim Bildwechsel).
    pub fn flush(&mut self) {
        self.history.flush();
    }

    /// Frist des laufenden Schubs (fuer `request_repaint_after`).
    pub fn next_deadline(&self) -> Option<Millis> {
        self.history.next_deadline()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn past_len(&self) -> usize {
        self.history.past_len()
    }

    pub fn future_len(&self) -> usize {
        self.history.future_len()
    }
}
