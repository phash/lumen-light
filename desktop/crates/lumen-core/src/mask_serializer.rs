//! Wireformat der Masken (Port von `frontend/src/editor/maskSerializer.ts`,
//! Kappung wie `applyMasks` in `store.ts`, Pruefung wie Pydantic `MaskData`).
//!
//! Form: `{"type":"linear","mask":{"p1":…,"p2":…,"feather":…},"localAdj":{…}}`.
//! `type` steht nur oben; ein inneres `mask.type`, `id` oder `local_adj` lehnt
//! das Backend ab, hier lehnt serde sie ab.

use serde::{Deserialize, Serialize};

use crate::mask::{
    LinearMask, LocalAdjKey, LocalAdjustments, MAX_LINEAR_MASKS, MAX_RADIAL_MASKS, MAX_TOTAL_MASKS,
    MaskId, MaskIdSource, MaskInstance, MaskKind, MaskShape, PointUv, RadialMask,
};
use crate::validate::{Validate, ValidationError, check_range};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum PresetMask {
    Linear {
        mask: LinearMask,
        #[serde(rename = "localAdj")]
        local_adj: LocalAdjustments,
    },
    Radial {
        mask: RadialMask,
        #[serde(rename = "localAdj")]
        local_adj: LocalAdjustments,
    },
}

impl PresetMask {
    pub fn kind(&self) -> MaskKind {
        match self {
            Self::Linear { .. } => MaskKind::Linear,
            Self::Radial { .. } => MaskKind::Radial,
        }
    }

    fn validate_at(&self, prefix: &str) -> Result<(), ValidationError> {
        let point = |name: &str, p: PointUv| -> Result<(), ValidationError> {
            check_range(|| format!("{prefix}mask.{name}.u"), p.u, 0.0, 1.0)?;
            check_range(|| format!("{prefix}mask.{name}.v"), p.v, 0.0, 1.0)
        };
        let local_adj = match self {
            Self::Linear { mask, local_adj } => {
                point("p1", mask.p1)?;
                point("p2", mask.p2)?;
                check_range(|| format!("{prefix}mask.feather"), mask.feather, 0.0, 1.0)?;
                local_adj
            }
            Self::Radial { mask, local_adj } => {
                point("center", mask.center)?;
                check_range(|| format!("{prefix}mask.rx"), mask.rx, 0.02, 1.0)?;
                check_range(|| format!("{prefix}mask.ry"), mask.ry, 0.02, 1.0)?;
                check_range(|| format!("{prefix}mask.feather"), mask.feather, 0.0, 1.0)?;
                local_adj
            }
        };
        for key in LocalAdjKey::ALL {
            let (min, max) = key.limits();
            check_range(
                || format!("{prefix}localAdj.{}", key.wire_name()),
                local_adj.get(key),
                min,
                max,
            )?;
        }
        Ok(())
    }
}

impl Validate for PresetMask {
    /// Pydantic-Bereiche: u/v/feather [0, 1], rx/ry [0.02, 1], localAdj
    /// exposure [-3, 3], sonst [-1, 1]; alles endlich.
    fn validate(&self) -> Result<(), ValidationError> {
        self.validate_at("")
    }
}

/// `maskInstanceToWire`: ohne id, Werte unveraendert (keine Klemmung).
pub fn mask_instance_to_wire(m: &MaskInstance) -> PresetMask {
    match m.shape {
        MaskShape::Linear(mask) => PresetMask::Linear {
            mask,
            local_adj: m.local_adj,
        },
        MaskShape::Radial(mask) => PresetMask::Radial {
            mask,
            local_adj: m.local_adj,
        },
    }
}

/// `wireToMaskInstance`: die Kennung liefert der Aufrufer.
pub fn wire_to_mask_instance(w: &PresetMask, id: MaskId) -> MaskInstance {
    match *w {
        PresetMask::Linear { mask, local_adj } => MaskInstance {
            id,
            shape: MaskShape::Linear(mask),
            local_adj,
        },
        PresetMask::Radial { mask, local_adj } => MaskInstance {
            id,
            shape: MaskShape::Radial(mask),
            local_adj,
        },
    }
}

/// `masksToWire`: Reihenfolge bleibt (Index = Shader-Array-Platz).
pub fn masks_to_wire(masks: &[MaskInstance]) -> Vec<PresetMask> {
    masks.iter().map(mask_instance_to_wire).collect()
}

/// `wireToMasks` plus Kappung wie `store.applyMasks`: je Art die ersten 4,
/// Reihenfolge bleibt. Nur behaltene Masken bekommen eine Kennung.
pub fn wire_to_masks(wire: &[PresetMask], ids: &mut impl MaskIdSource) -> Vec<MaskInstance> {
    let (mut lin, mut rad) = (0usize, 0usize);
    let mut out = Vec::with_capacity(wire.len().min(MAX_TOTAL_MASKS));
    for w in wire {
        let count = match w.kind() {
            MaskKind::Linear => (&mut lin, MAX_LINEAR_MASKS),
            MaskKind::Radial => (&mut rad, MAX_RADIAL_MASKS),
        };
        if *count.0 < count.1 {
            *count.0 += 1;
            out.push(wire_to_mask_instance(w, ids.next_id()));
        }
    }
    out
}

/// Pruefung wie Pydantic (`PresetIn`/`ImageEditState.masks`): zuerst die
/// Listenlaenge (<= 8), dann jedes Element (Feldpfad `masks[i]. …`), dann
/// hoechstens 4 je Art.
pub fn validate_masks(masks: &[PresetMask]) -> Result<(), ValidationError> {
    if masks.len() > MAX_TOTAL_MASKS {
        return Err(ValidationError::TooManyMasks {
            kind: None,
            got: masks.len(),
            max: MAX_TOTAL_MASKS,
        });
    }
    for (i, m) in masks.iter().enumerate() {
        m.validate_at(&format!("masks[{i}]."))?;
    }
    for (kind, max) in [
        (MaskKind::Linear, MAX_LINEAR_MASKS),
        (MaskKind::Radial, MAX_RADIAL_MASKS),
    ] {
        let got = masks.iter().filter(|m| m.kind() == kind).count();
        if got > max {
            return Err(ValidationError::TooManyMasks {
                kind: Some(kind),
                got,
                max,
            });
        }
    }
    Ok(())
}
