//! Port von `frontend/src/editor/adjustments.ts`: Regler-Definitionen,
//! Prozessversion, HSL- und Tonkurven-Typen sowie der Wire-Typ `Adjustments`
//! (camelCase wie Pydantic `app.schemas.Adjustments`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::js;
use crate::validate::{Validate, ValidationError, check_range};

// ----- Regler -----

/// Die 14 skalaren Web-Regler plus die 2 Desktop-Regler (N5, Ruling 6).
/// serde-Namen = Wire-Namen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdjustmentKey {
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Whites,
    Blacks,
    Temperature,
    Tint,
    Vibrance,
    Saturation,
    Sharpness,
    NoiseReduction,
    HighlightRecovery,
    LocalContrast,
    /// Desktop (N5): Farbrauschen; das Web rendert es nicht.
    NoiseReductionColor,
    /// Desktop (N5): Detailschutz beim Luminanz-Entrauschen; das Web rendert es nicht.
    NoiseReductionDetail,
}

impl AdjustmentKey {
    /// UI-Reihenfolge (= `ADJUSTMENTS`), nicht die Wire-Reihenfolge:
    /// `highlightRecovery` steht hier an 7. Stelle.
    pub const ALL: [AdjustmentKey; 14] = [
        Self::Exposure,
        Self::Contrast,
        Self::Highlights,
        Self::Shadows,
        Self::Whites,
        Self::Blacks,
        Self::HighlightRecovery,
        Self::Temperature,
        Self::Tint,
        Self::Vibrance,
        Self::Saturation,
        Self::Sharpness,
        Self::NoiseReduction,
        Self::LocalContrast,
    ];

    /// Die 2 Desktop-Regler (= `DESKTOP_ADJUSTMENTS`), nicht in `ALL`/`ADJUSTMENTS`
    /// (die TS-Vektoren und das Web kennen nur die 14).
    pub const DESKTOP: [AdjustmentKey; 2] = [Self::NoiseReductionColor, Self::NoiseReductionDetail];

    /// Alle 16 Regler: `ALL`, dann `DESKTOP`.
    pub const EVERY: [AdjustmentKey; 16] = [
        Self::Exposure,
        Self::Contrast,
        Self::Highlights,
        Self::Shadows,
        Self::Whites,
        Self::Blacks,
        Self::HighlightRecovery,
        Self::Temperature,
        Self::Tint,
        Self::Vibrance,
        Self::Saturation,
        Self::Sharpness,
        Self::NoiseReduction,
        Self::LocalContrast,
        Self::NoiseReductionColor,
        Self::NoiseReductionDetail,
    ];

    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Exposure => "exposure",
            Self::Contrast => "contrast",
            Self::Highlights => "highlights",
            Self::Shadows => "shadows",
            Self::Whites => "whites",
            Self::Blacks => "blacks",
            Self::Temperature => "temperature",
            Self::Tint => "tint",
            Self::Vibrance => "vibrance",
            Self::Saturation => "saturation",
            Self::Sharpness => "sharpness",
            Self::NoiseReduction => "noiseReduction",
            Self::HighlightRecovery => "highlightRecovery",
            Self::LocalContrast => "localContrast",
            Self::NoiseReductionColor => "noiseReductionColor",
            Self::NoiseReductionDetail => "noiseReductionDetail",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        Self::EVERY.into_iter().find(|k| k.wire_name() == s)
    }

    /// Index in `EVERY`: 0..14 = `ALL` bzw. `ADJUSTMENTS`, 14..16 = `DESKTOP`.
    const fn ui_index(self) -> usize {
        match self {
            Self::Exposure => 0,
            Self::Contrast => 1,
            Self::Highlights => 2,
            Self::Shadows => 3,
            Self::Whites => 4,
            Self::Blacks => 5,
            Self::HighlightRecovery => 6,
            Self::Temperature => 7,
            Self::Tint => 8,
            Self::Vibrance => 9,
            Self::Saturation => 10,
            Self::Sharpness => 11,
            Self::NoiseReduction => 12,
            Self::LocalContrast => 13,
            Self::NoiseReductionColor => 14,
            Self::NoiseReductionDetail => 15,
        }
    }

    /// Gegenstueck zu `getAdjustment` (total ueber alle 16, das Enum kennt
    /// keine Unbekannten).
    pub fn definition(self) -> &'static AdjustmentDefinition {
        let i = self.ui_index();
        match ADJUSTMENTS.get(i) {
            Some(d) => d,
            None => &DESKTOP_ADJUSTMENTS[i - ADJUSTMENTS.len()],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdjustmentGroup {
    Licht,
    Farbe,
    Detail,
}

impl AdjustmentGroup {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Licht => "Licht",
            Self::Farbe => "Farbe",
            Self::Detail => "Detail",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdjustmentDefinition {
    pub key: AdjustmentKey,
    pub label: &'static str,
    pub group: AdjustmentGroup,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub default: f64,
    /// Erklaerender Tooltip des Reglers.
    pub tooltip: &'static str,
}

const fn def(
    key: AdjustmentKey,
    label: &'static str,
    group: AdjustmentGroup,
    min: f64,
    max: f64,
    tooltip: &'static str,
) -> AdjustmentDefinition {
    AdjustmentDefinition {
        key,
        label,
        group,
        min,
        max,
        step: 0.01,
        default: 0.0,
        tooltip,
    }
}

use AdjustmentGroup::{Detail, Farbe, Licht};
use AdjustmentKey as K;

/// Die 14 Regler in UI-Reihenfolge. Texte byteweise aus der TS-Quelle.
pub static ADJUSTMENTS: [AdjustmentDefinition; 14] = [
    def(
        K::Exposure,
        "Belichtung",
        Licht,
        -5.0,
        5.0,
        "Globale Helligkeit in Blendenstufen. +1 = doppelt so hell.",
    ),
    def(
        K::Contrast,
        "Kontrast",
        Licht,
        -1.0,
        1.0,
        "Spreizt Hell-Dunkel-Unterschiede um die Mitte. Negativ = flacher.",
    ),
    def(
        K::Highlights,
        "Lichter",
        Licht,
        -1.0,
        1.0,
        "Korrigiert nur die hellen Bildbereiche. Negativ rettet überbelichtete Wolken/Haut.",
    ),
    def(
        K::Shadows,
        "Tiefen",
        Licht,
        -1.0,
        1.0,
        "Korrigiert nur die dunklen Bildbereiche. Positiv hellt Schatten auf, ohne das Bild flach zu machen.",
    ),
    def(
        K::Whites,
        "Weiß",
        Licht,
        -1.0,
        1.0,
        "Setzt den hellsten Punkt. Negativ verhindert Clip in den Lichtern.",
    ),
    def(
        K::Blacks,
        "Schwarz",
        Licht,
        -1.0,
        1.0,
        "Setzt den dunkelsten Punkt. Negativ verstärkt tiefes Schwarz.",
    ),
    def(
        K::HighlightRecovery,
        "Lichter retten",
        Licht,
        0.0,
        1.0,
        "Rettet ausgebrannte Bereiche, indem geclippte Farbkanäle auf den Mittelwert der unclipped Kanäle gezogen werden. Entfernt Magenta-Cast in der Sonne. (RawTherapee-Blend-Modus inspiriert.)",
    ),
    def(
        K::Temperature,
        "Temperatur",
        Farbe,
        -1.0,
        1.0,
        "Weißabgleich blau↔gelb. Positiv = wärmer.",
    ),
    def(
        K::Tint,
        "Tönung",
        Farbe,
        -1.0,
        1.0,
        "Weißabgleich grün↔magenta. Korrigiert Farbstich bei Mischlicht.",
    ),
    def(
        K::Vibrance,
        "Dynamik",
        Farbe,
        -1.0,
        1.0,
        "Sättigung, die schon-bunte Bereiche und Hauttöne schont. Sicherer als Sättigung.",
    ),
    def(
        K::Saturation,
        "Sättigung",
        Farbe,
        -1.0,
        1.0,
        "Globale Farbintensität. Schnell übertrieben — mit Dynamik kombinieren.",
    ),
    def(
        K::Sharpness,
        "Schärfen",
        Detail,
        0.0,
        1.0,
        "Unsharp-Mask. Hebt Kanten an. Mit Bedacht — Halos bei zu viel.",
    ),
    def(
        K::NoiseReduction,
        "Rauschen",
        Detail,
        0.0,
        1.0,
        "Bilateral-Filter glättet Rauschen, schont Kanten. Gut für ISO-hohe Aufnahmen.",
    ),
    def(
        K::LocalContrast,
        "Klarheit",
        Detail,
        -1.0,
        1.0,
        "Mid-Frequenz-Kontrast. Positiv hebt Hauttextur und Wolkenstruktur, negativ glättet (Soft-Look). RawTherapee-Clarity-äquivalent.",
    ),
];

/// Die 2 Desktop-Regler (N5, `DESKTOP_ADJUSTMENTS` in TS). Texte byteweise aus der TS-Quelle.
pub static DESKTOP_ADJUSTMENTS: [AdjustmentDefinition; 2] = [
    def(
        K::NoiseReductionColor,
        "Farbe",
        Detail,
        0.0,
        1.0,
        "Entfernt Farbrauschen (bunte Flecken), ohne Kanten zu verschmieren.",
    ),
    AdjustmentDefinition {
        default: DEFAULT_NOISE_REDUCTION_DETAIL,
        ..def(
            K::NoiseReductionDetail,
            "Detail",
            Detail,
            0.0,
            1.0,
            "Schützt feine Strukturen beim Luminanz-Entrauschen. Höher = mehr Detail, aber auch mehr Restrauschen. Wirkt nur mit Luminanz über 0.",
        )
    },
];

/// Standard von `noiseReductionDetail` (fehlendes Feld, neues Bild).
pub const DEFAULT_NOISE_REDUCTION_DETAIL: f64 = 0.5;

fn default_noise_reduction_detail() -> f64 {
    DEFAULT_NOISE_REDUCTION_DETAIL
}

/// Wie `adjustmentsByGroup`: Gruppen in Reihenfolge des ersten Auftretens.
pub fn adjustments_by_group() -> [(AdjustmentGroup, Vec<&'static AdjustmentDefinition>); 3] {
    [Licht, Farbe, Detail].map(|g| (g, ADJUSTMENTS.iter().filter(|d| d.group == g).collect()))
}

/// NaN -> Standardwert, sonst auf [min, max] (Math.max/Math.min, -0 bleibt).
pub fn clamp_adjustment(key: AdjustmentKey, value: f64) -> f64 {
    let d = key.definition();
    if value.is_nan() {
        return d.default;
    }
    js::max(d.min, js::min(d.max, value))
}

/// Strikt `|value - default| < 1e-4`; NaN ist nie Standard.
pub fn is_at_default(key: AdjustmentKey, value: f64) -> bool {
    (value - key.definition().default).abs() < 1e-4
}

/// Anzeige neben dem Regler: Belichtung "+0.50", sonst Prozent "50".
pub fn format_adjustment_value(key: AdjustmentKey, value: f64) -> String {
    if key == AdjustmentKey::Exposure {
        // -0 >= 0 ist wahr, (-0).toFixed(2) = "0.00" -> "+0.00".
        let sign = if value >= 0.0 { "+" } else { "" };
        return format!("{sign}{}", js::to_fixed(value, 2));
    }
    js::fmt_number(js::round(value * 100.0))
}

// ----- Prozessversion -----

/// Ton-Pipeline: 1 = Display-Raum (bis Phase G), 2 = szenenbezogen.
/// Absichtlich ohne `Default`: fehlend heisst je nach Kontext 1 (Edit-State)
/// oder "nicht gesetzt" (Preset).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum ProcessVersion {
    V1 = 1,
    V2 = 2,
}

impl TryFrom<u8> for ProcessVersion {
    type Error = String;

    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            1 => Ok(Self::V1),
            2 => Ok(Self::V2),
            other => Err(format!(
                "Unbekannte Prozessversion {other} (erlaubt: 1 oder 2)."
            )),
        }
    }
}

impl From<ProcessVersion> for u8 {
    fn from(v: ProcessVersion) -> u8 {
        v as u8
    }
}

/// Von Hand statt abgeleitet: serde liest `u8` per `try_from`, das Schema
/// soll aber nur die erlaubten Zahlen 1 und 2 nennen.
#[cfg(feature = "schema")]
impl schemars::JsonSchema for ProcessVersion {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ProcessVersion".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "Prozessversion der Ton-Pipeline (1 = Display-Raum, 2 = szenenbezogen)",
            "type": "integer",
            "enum": [1, 2]
        })
    }
}

/// Version fuer neue Bilder und "Alles zuruecksetzen".
pub const CURRENT_PROCESS_VERSION: ProcessVersion = ProcessVersion::V2;
/// Version gespeicherter Daten ohne Feld (vor H1).
pub const LEGACY_PROCESS_VERSION: ProcessVersion = ProcessVersion::V1;

/// Edit-State lesen: fehlend = vor H1 bearbeitet -> PV1.
pub fn normalize_process_version(v: Option<ProcessVersion>) -> ProcessVersion {
    v.unwrap_or(LEGACY_PROCESS_VERSION)
}

/// `normalizeProcessVersion(unknown)`: nur die Zahl 2 ergibt PV2, alles
/// andere (fehlend, null, 3, "2", true) PV1.
pub fn normalize_process_version_json(v: &Value) -> ProcessVersion {
    match v.as_f64() {
        Some(2.0) => ProcessVersion::V2,
        _ => LEGACY_PROCESS_VERSION,
    }
}

/// `explicitProcessVersion(unknown)`: nur die Zahlen 1 und 2 zaehlen.
pub fn explicit_process_version_json(v: &Value) -> Option<ProcessVersion> {
    match v.as_f64() {
        Some(1.0) => Some(ProcessVersion::V1),
        Some(2.0) => Some(ProcessVersion::V2),
        _ => None,
    }
}

// ----- HSL -----

pub const HSL_SIGMA: f64 = 0.05;
pub const HSL_HUE_GAIN: f64 = 0.1;
pub const HSL_LUM_GAIN: f64 = 0.3;
pub const LOCAL_CONTRAST_GAIN: f64 = 0.8;

/// 8 Farbtonbereiche; Reihenfolge = HSL_CENTERS im Shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HslChannel {
    Red,
    Orange,
    Yellow,
    Green,
    Aqua,
    Blue,
    Violet,
    Magenta,
}

impl HslChannel {
    pub const ALL: [HslChannel; 8] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Aqua,
        Self::Blue,
        Self::Violet,
        Self::Magenta,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Aqua => "aqua",
            Self::Blue => "blue",
            Self::Violet => "violet",
            Self::Magenta => "magenta",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HslAxisKind {
    Hue,
    Saturation,
    Luminance,
}

impl HslAxisKind {
    pub const ALL: [HslAxisKind; 3] = [Self::Hue, Self::Saturation, Self::Luminance];

    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Hue => "hue",
            Self::Saturation => "saturation",
            Self::Luminance => "luminance",
        }
    }
}

/// Eine Achse (Farbton, Saettigung oder Luminanz) mit einem Wert je Kanal.
/// Fehlende Kanaele sind 0 (wie Pydantic).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct HslAxis {
    #[serde(default)]
    pub red: f64,
    #[serde(default)]
    pub orange: f64,
    #[serde(default)]
    pub yellow: f64,
    #[serde(default)]
    pub green: f64,
    #[serde(default)]
    pub aqua: f64,
    #[serde(default)]
    pub blue: f64,
    #[serde(default)]
    pub violet: f64,
    #[serde(default)]
    pub magenta: f64,
}

impl HslAxis {
    pub fn get(&self, c: HslChannel) -> f64 {
        self.to_array()[c.index()]
    }

    pub fn set(&mut self, c: HslChannel, v: f64) {
        let slot = match c {
            HslChannel::Red => &mut self.red,
            HslChannel::Orange => &mut self.orange,
            HslChannel::Yellow => &mut self.yellow,
            HslChannel::Green => &mut self.green,
            HslChannel::Aqua => &mut self.aqua,
            HslChannel::Blue => &mut self.blue,
            HslChannel::Violet => &mut self.violet,
            HslChannel::Magenta => &mut self.magenta,
        };
        *slot = v;
    }

    /// Werte in Kanal-Reihenfolge (`HslChannel::ALL`).
    pub fn to_array(&self) -> [f64; 8] {
        [
            self.red,
            self.orange,
            self.yellow,
            self.green,
            self.aqua,
            self.blue,
            self.violet,
            self.magenta,
        ]
    }
}

/// 8 Farbtonbereiche x 3 Achsen. `Default` = `defaultHslAdjustments()` (24 Nullen).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct HslAdjustments {
    #[serde(default)]
    pub hue: HslAxis,
    #[serde(default)]
    pub saturation: HslAxis,
    #[serde(default)]
    pub luminance: HslAxis,
}

impl HslAdjustments {
    pub fn axis(&self, kind: HslAxisKind) -> &HslAxis {
        match kind {
            HslAxisKind::Hue => &self.hue,
            HslAxisKind::Saturation => &self.saturation,
            HslAxisKind::Luminance => &self.luminance,
        }
    }

    pub fn axis_mut(&mut self, kind: HslAxisKind) -> &mut HslAxis {
        match kind {
            HslAxisKind::Hue => &mut self.hue,
            HslAxisKind::Saturation => &mut self.saturation,
            HslAxisKind::Luminance => &mut self.luminance,
        }
    }
}

/// `None` = HSL inaktiv. NaN gilt als neutral wie in TS (`abs(NaN) > 1e-4`
/// ist falsch), genau 1e-4 ebenfalls.
// Die negierte Vergleichsform ist Absicht: `v.abs() <= 1e-4` waere fuer NaN falsch.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn is_hsl_neutral(hsl: Option<&HslAdjustments>) -> bool {
    let Some(hsl) = hsl else { return true };
    HslAxisKind::ALL
        .iter()
        .flat_map(|k| hsl.axis(*k).to_array())
        .all(|v| !(v.abs() > 1e-4))
}

impl Validate for HslAdjustments {
    fn validate(&self) -> Result<(), ValidationError> {
        for kind in HslAxisKind::ALL {
            let axis = self.axis(kind);
            for ch in HslChannel::ALL {
                check_range(
                    || format!("hsl.{}.{}", kind.wire_name(), ch.wire_name()),
                    axis.get(ch),
                    -1.0,
                    1.0,
                )?;
            }
        }
        Ok(())
    }
}

// ----- Tonkurve -----

pub const TONE_CURVE_MIN_POINTS: usize = 2;
pub const TONE_CURVE_MAX_POINTS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ToneCurvePoint {
    pub x: f64,
    pub y: f64,
}

/// 2..8 Stuetzpunkte, nach x sortiert (gleiche x erlaubt).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ToneCurve {
    pub points: Vec<ToneCurvePoint>,
}

impl ToneCurve {
    /// `defaultToneCurve()`: Diagonale (0,0)-(1,1).
    pub fn identity() -> Self {
        Self {
            points: vec![
                ToneCurvePoint { x: 0.0, y: 0.0 },
                ToneCurvePoint { x: 1.0, y: 1.0 },
            ],
        }
    }
}

/// `None` = Identitaet; sonst genau 2 Punkte nahe (0,0) und (1,1) (strikt < 1e-4).
pub fn is_tone_curve_identity(curve: Option<&ToneCurve>) -> bool {
    let Some(curve) = curve else { return true };
    let [a, b] = curve.points.as_slice() else {
        return false;
    };
    a.x.abs() < 1e-4 && a.y.abs() < 1e-4 && (b.x - 1.0).abs() < 1e-4 && (b.y - 1.0).abs() < 1e-4
}

impl Validate for ToneCurve {
    fn validate(&self) -> Result<(), ValidationError> {
        let n = self.points.len();
        if !(TONE_CURVE_MIN_POINTS..=TONE_CURVE_MAX_POINTS).contains(&n) {
            return Err(ValidationError::ToneCurvePointCount(n));
        }
        for (i, p) in self.points.iter().enumerate() {
            check_range(|| format!("toneCurve.points[{i}].x"), p.x, 0.0, 1.0)?;
            check_range(|| format!("toneCurve.points[{i}].y"), p.y, 0.0, 1.0)?;
        }
        // Wie Pydantic `xs == sorted(xs)`: nicht fallend, Duplikate erlaubt.
        if self.points.windows(2).any(|w| w[0].x > w[1].x) {
            return Err(ValidationError::ToneCurveUnsorted);
        }
        Ok(())
    }
}

// ----- Wire-Typ -----

/// Slider-Werte eines Presets bzw. Edit-States. Feldreihenfolge = Wire-
/// Reihenfolge (Pydantic). Fehlende Skalare sind 0 (`noiseReductionDetail`
/// 0,5), fehlende Optionen `None`;
/// `None` wird als `null` geschrieben, nie weggelassen. Bewusst ohne
/// `Default` (PV `None` oder `V2` waere mehrdeutig): `new_image()` nutzen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Adjustments {
    #[serde(default)]
    pub exposure: f64,
    #[serde(default)]
    pub contrast: f64,
    #[serde(default)]
    pub highlights: f64,
    #[serde(default)]
    pub shadows: f64,
    #[serde(default)]
    pub whites: f64,
    #[serde(default)]
    pub blacks: f64,
    #[serde(default)]
    pub temperature: f64,
    #[serde(default)]
    pub tint: f64,
    #[serde(default)]
    pub vibrance: f64,
    #[serde(default)]
    pub saturation: f64,
    #[serde(default)]
    pub sharpness: f64,
    #[serde(default)]
    pub noise_reduction: f64,
    #[serde(default)]
    pub highlight_recovery: f64,
    #[serde(default)]
    pub local_contrast: f64,
    /// Desktop (N5): Entrauschen Farbe, 0..1.
    #[serde(default)]
    pub noise_reduction_color: f64,
    /// Desktop (N5): Entrauschen Detail, 0..1, Standard 0,5.
    #[serde(default = "default_noise_reduction_detail")]
    pub noise_reduction_detail: f64,
    #[serde(default)]
    pub process_version: Option<ProcessVersion>,
    #[serde(default)]
    pub hsl: Option<HslAdjustments>,
    #[serde(default)]
    pub tone_curve: Option<ToneCurve>,
}

impl Adjustments {
    /// `defaultAdjustments()`: alle Regler 0 (`noiseReductionDetail` 0,5), PV2,
    /// ohne HSL und Kurve.
    pub fn new_image() -> Self {
        Self {
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            temperature: 0.0,
            tint: 0.0,
            vibrance: 0.0,
            saturation: 0.0,
            sharpness: 0.0,
            noise_reduction: 0.0,
            highlight_recovery: 0.0,
            local_contrast: 0.0,
            noise_reduction_color: 0.0,
            noise_reduction_detail: DEFAULT_NOISE_REDUCTION_DETAIL,
            process_version: Some(CURRENT_PROCESS_VERSION),
            hsl: None,
            tone_curve: None,
        }
    }

    fn slot_mut(&mut self, k: AdjustmentKey) -> &mut f64 {
        match k {
            K::Exposure => &mut self.exposure,
            K::Contrast => &mut self.contrast,
            K::Highlights => &mut self.highlights,
            K::Shadows => &mut self.shadows,
            K::Whites => &mut self.whites,
            K::Blacks => &mut self.blacks,
            K::Temperature => &mut self.temperature,
            K::Tint => &mut self.tint,
            K::Vibrance => &mut self.vibrance,
            K::Saturation => &mut self.saturation,
            K::Sharpness => &mut self.sharpness,
            K::NoiseReduction => &mut self.noise_reduction,
            K::HighlightRecovery => &mut self.highlight_recovery,
            K::LocalContrast => &mut self.local_contrast,
            K::NoiseReductionColor => &mut self.noise_reduction_color,
            K::NoiseReductionDetail => &mut self.noise_reduction_detail,
        }
    }

    pub fn get(&self, k: AdjustmentKey) -> f64 {
        match k {
            K::Exposure => self.exposure,
            K::Contrast => self.contrast,
            K::Highlights => self.highlights,
            K::Shadows => self.shadows,
            K::Whites => self.whites,
            K::Blacks => self.blacks,
            K::Temperature => self.temperature,
            K::Tint => self.tint,
            K::Vibrance => self.vibrance,
            K::Saturation => self.saturation,
            K::Sharpness => self.sharpness,
            K::NoiseReduction => self.noise_reduction,
            K::HighlightRecovery => self.highlight_recovery,
            K::LocalContrast => self.local_contrast,
            K::NoiseReductionColor => self.noise_reduction_color,
            K::NoiseReductionDetail => self.noise_reduction_detail,
        }
    }

    /// Setzt den Wert unveraendert (Klemmen ist Sache von `clamp_adjustment`).
    pub fn set(&mut self, k: AdjustmentKey, v: f64) {
        *self.slot_mut(k) = v;
    }
}

impl Validate for Adjustments {
    /// Pydantic-Grenzen (inklusiv, nur endliche Werte), dann HSL, dann Kurve.
    fn validate(&self) -> Result<(), ValidationError> {
        for d in ADJUSTMENTS.iter().chain(&DESKTOP_ADJUSTMENTS) {
            check_range(
                || d.key.wire_name().to_owned(),
                self.get(d.key),
                d.min,
                d.max,
            )?;
        }
        if let Some(hsl) = &self.hsl {
            hsl.validate()?;
        }
        if let Some(curve) = &self.tone_curve {
            curve.validate()?;
        }
        Ok(())
    }
}
