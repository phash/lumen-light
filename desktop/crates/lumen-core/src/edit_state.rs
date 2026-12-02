//! Wire-Typen des Bearbeitungsstands eines Bildes (`ImageEditState` aus
//! `frontend/src/api/client.ts`, Pydantic `ImageEditState`) und der
//! Preset-Geometrie (`PresetGeometryWire`, Pydantic `PresetGeometry`).
//!
//! `normalized()` ist das Laden im Editor (`pages/Editor.tsx` +
//! `store.applyEditState`): PV fehlt -> 1, Geometrie und Objektiv geklemmt,
//! fehlender Zuschnitt/Objektiv -> Identitaet. Regler-Skalare und Masken
//! bleiben unangetastet (Builder-Ruling 10); dafuer gibt es `Validate`
//! (Pydantic-Grenzen, Builder-Ruling 9).

use serde::{Deserialize, Serialize};

use crate::adjustments::{Adjustments, normalize_process_version};
use crate::js;
use crate::lens::{LensCorrection, clamp_lens};
use crate::mask_serializer::{PresetMask, validate_masks};
use crate::transform::{CropRect, DEFAULT_MIN_CROP_SIZE, clamp_crop_rect};
use crate::validate::{Validate, ValidationError, check_range};

/// Maske im Bearbeitungsstand eines Bildes. In N4 nur ein eigener Name fuer
/// `PresetMask` (Entscheidung 32 der N4-Spec): Wire, Schema und Vektoren
/// bleiben gleich. Der KI-Masken-Meilenstein ersetzt den Alias durch ein
/// eigenes Enum (Obermenge mit `{"type":"raster",…}`); Presets und Profil-YAML
/// bleiben bei `PresetMask`, die Signaturen des Edit-State-Pfads bleiben.
pub type EditMask = PresetMask;

/// `MAX_STRAIGHTEN_RADIANS` aus `store.ts`: Editor klemmt auf +-10 Grad.
pub const MAX_STRAIGHTEN_RADIANS: f64 = 10.0 * std::f64::consts::PI / 180.0;
/// Pydantic `ImageEditState.straighten_angle`: ge=-3.15, le=3.15.
pub const MAX_EDIT_STRAIGHTEN: f64 = 3.15;
/// Pydantic `MAX_PRESET_STRAIGHTEN` (`PresetGeometry.straighten_angle`).
pub const MAX_PRESET_STRAIGHTEN: f64 = 0.18;
/// Pydantic `lens_profile_id: max_length=80` (Zeichen, nicht Bytes).
pub const MAX_LENS_PROFILE_ID_CHARS: usize = 80;

/// Gespeicherter Bearbeitungsstand. Wire-Schluessel `crop` (nicht `cropRect`).
/// Standardwerte wie Pydantic; `None` wird als `null` geschrieben. Die echten
/// snake_case-Attribute von Pydantic (`straighten_angle` usw.) werden wie dort
/// (`populate_by_name`) auch beim Lesen angenommen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageEditState {
    pub adjustments: Adjustments,
    #[serde(default)]
    pub masks: Vec<EditMask>,
    #[serde(default)]
    pub crop: Option<CropRect>,
    #[serde(default, alias = "straighten_angle")]
    pub straighten_angle: f64,
    #[serde(default, alias = "lens_correction")]
    pub lens_correction: Option<LensCorrection>,
    #[serde(default, alias = "lens_profile_id")]
    pub lens_profile_id: Option<String>,
    #[serde(default, alias = "manual_lens_override")]
    pub manual_lens_override: bool,
}

/// `Math.max(-MAX, Math.min(MAX, a))` wie im Store: NaN bleibt NaN.
pub fn clamp_straighten(angle: f64) -> f64 {
    js::max(
        -MAX_STRAIGHTEN_RADIANS,
        js::min(MAX_STRAIGHTEN_RADIANS, angle),
    )
}

impl ImageEditState {
    /// Stand so, wie der Editor ihn nach dem Laden haelt.
    pub fn normalized(mut self) -> Self {
        self.adjustments.process_version =
            Some(normalize_process_version(self.adjustments.process_version));
        self.crop = Some(clamp_crop_rect(
            self.crop.unwrap_or_default(),
            DEFAULT_MIN_CROP_SIZE,
        ));
        self.straighten_angle = clamp_straighten(self.straighten_angle);
        self.lens_correction = Some(clamp_lens(self.lens_correction.unwrap_or_default()));
        self
    }
}

/// Geometrie-Teil eines Presets; gleiche Form wie die Geometrie-Felder von
/// `ImageEditState`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresetGeometry {
    #[serde(default)]
    pub crop: Option<CropRect>,
    #[serde(default, alias = "straighten_angle")]
    pub straighten_angle: f64,
    #[serde(default, alias = "lens_correction")]
    pub lens_correction: Option<LensCorrection>,
    #[serde(default, alias = "lens_profile_id")]
    pub lens_profile_id: Option<String>,
    #[serde(default, alias = "manual_lens_override")]
    pub manual_lens_override: bool,
}

impl Validate for CropRect {
    /// Pydantic `CropRect`: jede Kante 0..1 (Feldpfad `crop.<kante>`).
    fn validate(&self) -> Result<(), ValidationError> {
        for (name, v) in [
            ("x0", self.x0),
            ("y0", self.y0),
            ("x1", self.x1),
            ("y1", self.y1),
        ] {
            check_range(|| format!("crop.{name}"), v, 0.0, 1.0)?;
        }
        Ok(())
    }
}

impl Validate for LensCorrection {
    /// Pydantic `LensCorrectionData`: jedes Feld -1..1
    /// (Feldpfad `lensCorrection.<feld>`).
    fn validate(&self) -> Result<(), ValidationError> {
        for (name, v) in [
            ("distortion", self.distortion),
            ("vignette", self.vignette),
            ("tcaR", self.tca_r),
            ("tcaB", self.tca_b),
        ] {
            check_range(|| format!("lensCorrection.{name}"), v, -1.0, 1.0)?;
        }
        Ok(())
    }
}

/// Gemeinsame Geometrie-Pruefung in Pydantic-Feldreihenfolge.
fn validate_geometry(
    crop: Option<&CropRect>,
    straighten: f64,
    max_straighten: f64,
    lens: Option<&LensCorrection>,
    lens_profile_id: Option<&str>,
) -> Result<(), ValidationError> {
    if let Some(c) = crop {
        c.validate()?;
    }
    check_range(
        || "straightenAngle".to_owned(),
        straighten,
        -max_straighten,
        max_straighten,
    )?;
    if let Some(l) = lens {
        l.validate()?;
    }
    if let Some(id) = lens_profile_id {
        let len = id.chars().count();
        if len > MAX_LENS_PROFILE_ID_CHARS {
            return Err(ValidationError::TooLong {
                field: "lensProfileId".to_owned(),
                len,
                max: MAX_LENS_PROFILE_ID_CHARS,
            });
        }
    }
    Ok(())
}

impl Validate for ImageEditState {
    /// Felder in Pydantic-Reihenfolge: Regler, Masken (Laenge, Elemente,
    /// Kappung je Art), Zuschnitt, Begradigung (+-3.15), Objektiv, Profil-Id.
    /// Die PV wird nicht geprueft (serde laesst nur 1|2 zu, fehlend = 1).
    fn validate(&self) -> Result<(), ValidationError> {
        self.adjustments.validate()?;
        validate_masks(&self.masks)?;
        validate_geometry(
            self.crop.as_ref(),
            self.straighten_angle,
            MAX_EDIT_STRAIGHTEN,
            self.lens_correction.as_ref(),
            self.lens_profile_id.as_deref(),
        )
    }
}

impl Validate for PresetGeometry {
    /// Wie Pydantic `PresetGeometry`; Begradigung nur +-0.18.
    fn validate(&self) -> Result<(), ValidationError> {
        validate_geometry(
            self.crop.as_ref(),
            self.straighten_angle,
            MAX_PRESET_STRAIGHTEN,
            self.lens_correction.as_ref(),
            self.lens_profile_id.as_deref(),
        )
    }
}
