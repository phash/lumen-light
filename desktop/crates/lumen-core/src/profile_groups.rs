//! Schritt-Gruppen fuer Bearbeitungs-Profile (Port von
//! `frontend/src/editor/profileGroups.ts`). Single Source bleibt
//! `backend/schemas/edit-groups.json` (Builder-Ruling 1), hier per
//! `include_str!` eingebunden.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::adjustments::AdjustmentKey;
use crate::edit_state::ImageEditState;

static EDIT_GROUPS_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../backend/schemas/edit-groups.json"
));

/// Gruppen-Schluessel in JSON-Reihenfolge (= UI-Reihenfolge, `Ord` folgt ihr).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupKey {
    Tone,
    Color,
    Hsl,
    Curve,
    Detail,
    Masks,
    Crop,
    Lens,
}

impl GroupKey {
    pub const ALL: [GroupKey; 8] = [
        Self::Tone,
        Self::Color,
        Self::Hsl,
        Self::Curve,
        Self::Detail,
        Self::Masks,
        Self::Crop,
        Self::Lens,
    ];

    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Tone => "tone",
            Self::Color => "color",
            Self::Hsl => "hsl",
            Self::Curve => "curve",
            Self::Detail => "detail",
            Self::Masks => "masks",
            Self::Crop => "crop",
            Self::Lens => "lens",
        }
    }

    /// Exakter Vergleich; unbekannte Schluessel ergeben `None` (TS ignoriert
    /// sie in `mergeGroups` still).
    pub fn from_wire(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.wire_name() == s)
    }
}

/// Jedes Feld, das eine Gruppe umfassen kann: 16 Regler (14 Web + 2 Desktop), `processVersion`,
/// `hsl`, `toneCurve` und die 6 Top-Level-Felder des Edit-States.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditField {
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Whites,
    Blacks,
    HighlightRecovery,
    ProcessVersion,
    Temperature,
    Tint,
    Vibrance,
    Saturation,
    Hsl,
    ToneCurve,
    Sharpness,
    NoiseReduction,
    NoiseReductionColor,
    NoiseReductionDetail,
    LocalContrast,
    Masks,
    Crop,
    StraightenAngle,
    LensCorrection,
    LensProfileId,
    ManualLensOverride,
}

impl EditField {
    /// Reihenfolge wie in edit-groups.json.
    pub const ALL: [EditField; 25] = [
        Self::Exposure,
        Self::Contrast,
        Self::Highlights,
        Self::Shadows,
        Self::Whites,
        Self::Blacks,
        Self::HighlightRecovery,
        Self::ProcessVersion,
        Self::Temperature,
        Self::Tint,
        Self::Vibrance,
        Self::Saturation,
        Self::Hsl,
        Self::ToneCurve,
        Self::Sharpness,
        Self::NoiseReduction,
        Self::NoiseReductionColor,
        Self::NoiseReductionDetail,
        Self::LocalContrast,
        Self::Masks,
        Self::Crop,
        Self::StraightenAngle,
        Self::LensCorrection,
        Self::LensProfileId,
        Self::ManualLensOverride,
    ];

    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Exposure => "exposure",
            Self::Contrast => "contrast",
            Self::Highlights => "highlights",
            Self::Shadows => "shadows",
            Self::Whites => "whites",
            Self::Blacks => "blacks",
            Self::HighlightRecovery => "highlightRecovery",
            Self::ProcessVersion => "processVersion",
            Self::Temperature => "temperature",
            Self::Tint => "tint",
            Self::Vibrance => "vibrance",
            Self::Saturation => "saturation",
            Self::Hsl => "hsl",
            Self::ToneCurve => "toneCurve",
            Self::Sharpness => "sharpness",
            Self::NoiseReduction => "noiseReduction",
            Self::NoiseReductionColor => "noiseReductionColor",
            Self::NoiseReductionDetail => "noiseReductionDetail",
            Self::LocalContrast => "localContrast",
            Self::Masks => "masks",
            Self::Crop => "crop",
            Self::StraightenAngle => "straightenAngle",
            Self::LensCorrection => "lensCorrection",
            Self::LensProfileId => "lensProfileId",
            Self::ManualLensOverride => "manualLensOverride",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.wire_name() == s)
    }

    /// Der Regler hinter einem Skalar-Feld, sonst `None`.
    pub fn adjustment_key(self) -> Option<AdjustmentKey> {
        AdjustmentKey::from_wire(self.wire_name())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditGroup {
    pub key: GroupKey,
    /// UI-Text (echte Umlaute).
    pub label: String,
    pub fields: Vec<EditField>,
    pub default_enabled: bool,
}

static GROUPS: LazyLock<Vec<EditGroup>> = LazyLock::new(|| {
    serde_json::from_str(EDIT_GROUPS_JSON)
        .unwrap_or_else(|e| panic!("backend/schemas/edit-groups.json ungueltig: {e}"))
});

/// `GROUPS`: die 8 Gruppen in JSON-Reihenfolge.
pub fn groups() -> &'static [EditGroup] {
    &GROUPS
}

pub type GroupSet = BTreeSet<GroupKey>;

/// `defaultEnabledGroups`: alles ausser crop und lens.
pub fn default_enabled_groups() -> GroupSet {
    groups()
        .iter()
        .filter(|g| g.default_enabled)
        .map(|g| g.key)
        .collect()
}

/// `mergeGroups`: startet von `base` und uebernimmt fuer jede angehakte Gruppe
/// deren Felder aus `profile`, unveraendert (kein Klemmen, keine
/// Masken-Kappung; `None` beim Zuschnitt/Objektiv bleibt `None`). Die PV kommt
/// nur aus dem Profil, wenn sie dort gesetzt ist (`explicitProcessVersion`).
pub fn merge_groups(
    base: &ImageEditState,
    profile: &ImageEditState,
    enabled: &GroupSet,
) -> ImageEditState {
    let mut next = base.clone();
    for group in groups().iter().filter(|g| enabled.contains(&g.key)) {
        for &field in &group.fields {
            let (adj, from) = (&mut next.adjustments, &profile.adjustments);
            match field {
                EditField::Masks => next.masks.clone_from(&profile.masks),
                EditField::Crop => next.crop = profile.crop,
                EditField::StraightenAngle => next.straighten_angle = profile.straighten_angle,
                EditField::LensCorrection => next.lens_correction = profile.lens_correction,
                EditField::LensProfileId => {
                    next.lens_profile_id.clone_from(&profile.lens_profile_id);
                }
                EditField::ManualLensOverride => {
                    next.manual_lens_override = profile.manual_lens_override;
                }
                EditField::ProcessVersion => {
                    if let Some(v) = from.process_version {
                        adj.process_version = Some(v);
                    }
                }
                EditField::Hsl => adj.hsl = from.hsl,
                EditField::ToneCurve => adj.tone_curve.clone_from(&from.tone_curve),
                scalar => {
                    let key = scalar
                        .adjustment_key()
                        .unwrap_or_else(|| unreachable!("{scalar:?} ist kein Regler"));
                    adj.set(key, from.get(key));
                }
            }
        }
    }
    next
}
