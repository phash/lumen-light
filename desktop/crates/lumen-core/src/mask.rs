//! Masken fuer lokale Anpassungen (Port von `frontend/src/editor/mask.ts`).
//! Die Faktoren entsprechen dem GLSL-/WGSL-Code; `Math.max`/`Math.min` laufen
//! ueber `js::max`/`js::min`, damit NaN wie in TS durchschlaegt.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::js;

/// Hard-Caps fuer die Shader-Uniform-Arrays (synchron mit shaders.ts/WGSL).
pub const MAX_LINEAR_MASKS: usize = 4;
pub const MAX_RADIAL_MASKS: usize = 4;
/// Nur im Backend (Pydantic `max_length`): Listenlaenge vor den Pro-Art-Caps.
pub const MAX_TOTAL_MASKS: usize = MAX_LINEAR_MASKS + MAX_RADIAL_MASKS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PointUv {
    pub u: f64,
    pub v: f64,
}

/// Verlaufsmaske; die Kante liegt in der Mitte zwischen `p1` und `p2`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LinearMask {
    pub p1: PointUv,
    pub p2: PointUv,
    pub feather: f64,
}

impl Default for LinearMask {
    /// `defaultLinearMask`: senkrechter Verlauf ueber die ganze Hoehe.
    fn default() -> Self {
        Self {
            p1: PointUv { u: 0.5, v: 0.0 },
            p2: PointUv { u: 0.5, v: 1.0 },
            feather: 0.0,
        }
    }
}

/// Elliptische Radialmaske.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RadialMask {
    pub center: PointUv,
    pub rx: f64,
    pub ry: f64,
    pub feather: f64,
}

impl Default for RadialMask {
    /// `defaultRadialMask`: Kreis in der Bildmitte, Radius 0.25.
    fn default() -> Self {
        Self {
            center: PointUv { u: 0.5, v: 0.5 },
            rx: 0.25,
            ry: 0.25,
            feather: 0.0,
        }
    }
}

/// Lokale Anpassungen einer Maske. Fehlende Felder sind 0 (Pydantic-Standard).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LocalAdjustments {
    #[serde(default)]
    pub exposure: f64,
    #[serde(default)]
    pub contrast: f64,
    #[serde(default)]
    pub saturation: f64,
    #[serde(default)]
    pub temperature: f64,
}

impl LocalAdjustments {
    pub fn get(&self, key: LocalAdjKey) -> f64 {
        match key {
            LocalAdjKey::Exposure => self.exposure,
            LocalAdjKey::Contrast => self.contrast,
            LocalAdjKey::Saturation => self.saturation,
            LocalAdjKey::Temperature => self.temperature,
        }
    }

    pub fn set(&mut self, key: LocalAdjKey, value: f64) {
        match key {
            LocalAdjKey::Exposure => self.exposure = value,
            LocalAdjKey::Contrast => self.contrast = value,
            LocalAdjKey::Saturation => self.saturation = value,
            LocalAdjKey::Temperature => self.temperature = value,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LocalAdjKey {
    Exposure,
    Contrast,
    Saturation,
    Temperature,
}

impl LocalAdjKey {
    /// Reihenfolge wie `LOCAL_ADJUSTMENT_LIMITS` in TS.
    pub const ALL: [Self; 4] = [
        Self::Exposure,
        Self::Contrast,
        Self::Saturation,
        Self::Temperature,
    ];

    /// Inklusiver Bereich `(min, max)`.
    pub const fn limits(self) -> (f64, f64) {
        match self {
            Self::Exposure => (-3.0, 3.0),
            Self::Contrast | Self::Saturation | Self::Temperature => (-1.0, 1.0),
        }
    }

    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Exposure => "exposure",
            Self::Contrast => "contrast",
            Self::Saturation => "saturation",
            Self::Temperature => "temperature",
        }
    }

    pub fn from_wire(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.wire_name() == name)
    }
}

pub const LOCAL_ADJUSTMENT_LIMITS: [(LocalAdjKey, (f64, f64)); 4] = [
    (LocalAdjKey::Exposure, LocalAdjKey::Exposure.limits()),
    (LocalAdjKey::Contrast, LocalAdjKey::Contrast.limits()),
    (LocalAdjKey::Saturation, LocalAdjKey::Saturation.limits()),
    (LocalAdjKey::Temperature, LocalAdjKey::Temperature.limits()),
];

/// Maskenart; serde/Display = Wire-Name (`linear`, `radial`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MaskKind {
    Linear,
    Radial,
}

impl MaskKind {
    /// Alle Arten in Wire-/Shader-Reihenfolge; eine neue Art ergaenzt nur hier
    /// und in `max_count` eine Zeile (der `match` erzwingt es).
    pub const ALL: [MaskKind; 2] = [MaskKind::Linear, MaskKind::Radial];

    /// Hoechstzahl je Art (Shader-Plaetze, `store.ts` `addMask`-Guard).
    pub const fn max_count(self) -> usize {
        match self {
            Self::Linear => MAX_LINEAR_MASKS,
            Self::Radial => MAX_RADIAL_MASKS,
        }
    }

    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Radial => "radial",
        }
    }
}

impl fmt::Display for MaskKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.wire_name())
    }
}

/// Geometrie einer Maske. Die Art steckt nur hier (TS fuehrt sie doppelt).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MaskShape {
    Linear(LinearMask),
    Radial(RadialMask),
}

impl MaskShape {
    pub fn kind(&self) -> MaskKind {
        match self {
            Self::Linear(_) => MaskKind::Linear,
            Self::Radial(_) => MaskKind::Radial,
        }
    }

    pub fn factor(&self, uv: PointUv) -> f64 {
        match self {
            Self::Linear(m) => compute_linear_mask_factor(m, uv),
            Self::Radial(m) => compute_radial_mask_factor(m, uv),
        }
    }
}

/// UI-Kennung einer Maske; nie im Wireformat, nur Eindeutigkeit zaehlt.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MaskId(pub String);

#[derive(Clone, Debug, PartialEq)]
pub struct MaskInstance {
    pub id: MaskId,
    pub shape: MaskShape,
    pub local_adj: LocalAdjustments,
}

impl MaskInstance {
    pub fn kind(&self) -> MaskKind {
        self.shape.kind()
    }
}

/// Anzahl der Masken einer Art in der Liste.
pub fn count_by_kind(masks: &[MaskInstance], kind: MaskKind) -> usize {
    masks.iter().filter(|m| m.kind() == kind).count()
}

/// Quelle fuer frische Masken-Kennungen. Der Kern bleibt deterministisch;
/// die App liefert z. B. UUIDs, Tests und Vektoren den Zaehler.
pub trait MaskIdSource {
    fn next_id(&mut self) -> MaskId;
}

/// Kennungen `m0`, `m1`, ... (Form der Referenzvektoren).
#[derive(Clone, Debug, Default)]
pub struct CountingIds {
    next: usize,
}

impl MaskIdSource for CountingIds {
    fn next_id(&mut self) -> MaskId {
        let id = MaskId(format!("m{}", self.next));
        self.next += 1;
        id
    }
}

/// Radius auf [0.02, 1]; NaN bleibt NaN (wie TS).
pub fn clamp_radius(r: f64) -> f64 {
    js::max(0.02, js::min(1.0, r))
}

/// Weichheit auf [0, 1]; NaN bleibt NaN.
pub fn clamp_feather(f: f64) -> f64 {
    js::max(0.0, js::min(1.0, f))
}

/// u und v getrennt auf [0, 1]; NaN bleibt NaN.
pub fn clamp_uv(uv: PointUv) -> PointUv {
    PointUv {
        u: js::max(0.0, js::min(1.0, uv.u)),
        v: js::max(0.0, js::min(1.0, uv.v)),
    }
}

/// Auf den Bereich der Art; NaN wird 0 (nicht der Standardwert der Art).
pub fn clamp_local_adjustment(key: LocalAdjKey, value: f64) -> f64 {
    let (min, max) = key.limits();
    if value.is_nan() {
        return 0.0;
    }
    js::max(min, js::min(max, value))
}

/// smoothstep mit Stufe bei `edge1 <= edge0` (bewusst, GLSL laesst das offen).
/// Nicht mit `tonemap::smoothstep` zusammenlegen: dort gibt es keine Stufe.
fn smoothstep_guarded(edge0: f64, edge1: f64, x: f64) -> f64 {
    if edge1 <= edge0 {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = js::max(0.0, js::min(1.0, (x - edge0) / (edge1 - edge0)));
    t * t * (3.0 - 2.0 * t)
}

/// 0 vor der Kante (Seite p1), 1 dahinter (Seite p2), dazwischen smoothstep.
/// Entartete Masken (`|p2 - p1|^2 < 1e-8`) geben genau 0.
pub fn compute_linear_mask_factor(mask: &LinearMask, uv: PointUv) -> f64 {
    let dx = mask.p2.u - mask.p1.u;
    let dy = mask.p2.v - mask.p1.v;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-8 {
        return 0.0;
    }
    let t = ((uv.u - mask.p1.u) * dx + (uv.v - mask.p1.v) * dy) / len2;
    let half_feather = js::max(0.001, mask.feather * 0.5);
    smoothstep_guarded(0.5 - half_feather, 0.5 + half_feather, t)
}

/// 1 innerhalb der Ellipse, 0 ausserhalb; Uebergang um dist^2 = 1.
pub fn compute_radial_mask_factor(mask: &RadialMask, uv: PointUv) -> f64 {
    let dx = (uv.u - mask.center.u) / js::max(0.001, mask.rx);
    let dy = (uv.v - mask.center.v) / js::max(0.001, mask.ry);
    let dist2 = dx * dx + dy * dy;
    let half_feather = js::max(0.001, mask.feather * 0.5);
    1.0 - smoothstep_guarded(1.0 - half_feather, 1.0 + half_feather, dist2)
}
