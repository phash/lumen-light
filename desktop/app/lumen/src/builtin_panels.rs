//! Eingebaute Sektionen der Seitenleiste als `PanelDesc`-Daten (Spec
//! „Seitenleiste“, „Plugin-Nahtstellen“): Licht, Farbe, Lokal (gewaehlte
//! Maske), Farben (HSL), Tonkurve, Detail, Geometrie, Objektiv, Ort
//! `editor.right`.
//! Gezeichnet werden sie vom selben `DeclarativePanel` wie spaeter
//! Plugin-Panels.
//!
//! Dynamik nur ueber `describe` (Plugin-Spec PS:791-792): `PanelCache` ruft
//! `describe` eines Panels erst wieder, wenn sich ein Param aus seinem
//! `describe_affects` geaendert hat. HSL-Achse ueber den UI-Param
//! `builtin.hsl.axis`, PV1-Hinweis ueber `processVersion`, Art der
//! gewaehlten Maske ueber `builtin.mask.kind`, Objektiv-Status ueber
//! `builtin.lens.status`, aktiver Detail-Regler (Entrauschen) ueber
//! `noiseReduction`.
//!
//! Sichtbarkeit und Kopfzeilen-Art sind Host-Felder (`BuiltinPanel::chrome`,
//! `shown`), keine `PanelDesc`-Felder (Spec „Seitenleiste“, Entscheidung 29).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use lumen_core::adjustments::{AdjustmentKey, HslAxisKind, HslChannel};
use lumen_core::edit_state::MAX_STRAIGHTEN_RADIANS;
use lumen_core::editor::EditorState;
use lumen_core::editor::keys::cmd;
use lumen_core::editor::slider_keys::SliderSpec;
use lumen_core::js;
use lumen_core::mask::{LocalAdjKey, MaskKind, MaskShape};
use lumen_core::transform::AspectRatio;
use lumen_plugin_api::LocalizedStr;
use lumen_plugin_api::ui::{ChoiceStyle, Node, PanelDesc, PanelLocation, Rgb, Widget};

use crate::strings;
use crate::ui::announce::mask_kind_name;
use crate::ui::ids;

/// IDs der eingebauten Panels (= Schluessel in `settings.toml` `sections`).
pub mod panel_id {
    pub const LIGHT: &str = "builtin.light";
    pub const COLOR: &str = "builtin.color";
    pub const HSL: &str = "builtin.hsl";
    pub const CURVE: &str = "builtin.curve";
    /// Detail (N5): Schaerfen, Klarheit, Entrauschen.
    pub const DETAIL: &str = "builtin.detail";
    /// Lokal-Panel der gewaehlten Maske (ohne Kopfzeile, nur mit Auswahl).
    pub const MASKS_LOCAL: &str = "builtin.masks.local";
    pub const GEOMETRY: &str = "builtin.geometry";
    pub const LENS: &str = "builtin.lens";
    /// In Reihenfolge der Seitenleiste (`after`-Kette).
    pub const ALL: [&str; 8] = [
        LIGHT,
        COLOR,
        MASKS_LOCAL,
        HSL,
        CURVE,
        DETAIL,
        GEOMETRY,
        LENS,
    ];
}

/// Param-IDs ausserhalb der Regler (Regler = Wire-Name, z. B. `exposure`).
pub mod param {
    /// Prozessversion (1 oder 2; fehlt bei `null`).
    pub const PROCESS_VERSION: &str = "processVersion";
    /// Reiner UI-Param: gewaehlte HSL-Achse (0 Farbton, 1 Saettigung, 2 Luminanz).
    pub const HSL_AXIS: &str = "builtin.hsl.axis";
    /// Tonkurve (Kurven-Widget, kein Zahlenwert).
    pub const TONE_CURVE: &str = "toneCurve";
    /// Abgeleitet: Art der gewaehlten Maske (`mask_kind_value`, 0 = keine).
    pub const MASK_KIND: &str = "builtin.mask.kind";
    /// Lokale Regler der gewaehlten Maske.
    pub const MASK_EXPOSURE: &str = "builtin.mask.exposure";
    pub const MASK_CONTRAST: &str = "builtin.mask.contrast";
    pub const MASK_SATURATION: &str = "builtin.mask.saturation";
    pub const MASK_TEMPERATURE: &str = "builtin.mask.temperature";
    /// Uebergang (`feather`) der gewaehlten Maske.
    pub const MASK_FEATHER: &str = "builtin.mask.feather";
    /// Begradigungswinkel in Radiant.
    pub const STRAIGHTEN: &str = "builtin.geometry.straighten";
    /// Host-Feld: Seitenverhaeltnis (`ViewUi.aspect`, Werte 0-4, kein
    /// Bearbeitungsstand, Builder-Ruling 12).
    pub const ASPECT: &str = "builtin.geometry.aspect";
    pub const LENS_DISTORTION: &str = "builtin.lens.distortion";
    pub const LENS_VIGNETTE: &str = "builtin.lens.vignette";
    pub const LENS_TCA_R: &str = "builtin.lens.tca_r";
    pub const LENS_TCA_B: &str = "builtin.lens.tca_b";
    /// Abgeleitet: Schluessel des Objektiv-Status-Textes (aendert sich mit
    /// Profil-ID und Override, ruft `describe` des Objektiv-Panels neu).
    pub const LENS_STATUS: &str = "builtin.lens.status";
}

/// Param eines lokalen Reglers (`None` = Uebergang).
pub fn mask_param(key: Option<LocalAdjKey>) -> &'static str {
    match key {
        Some(k) => mask_param_const(k),
        None => param::MASK_FEATHER,
    }
}

/// Umkehrung von `mask_param`: `Some(None)` = Uebergang.
pub fn parse_mask_param(p: &str) -> Option<Option<LocalAdjKey>> {
    if p == param::MASK_FEATHER {
        return Some(None);
    }
    LocalAdjKey::ALL
        .into_iter()
        .find(|k| mask_param(Some(*k)) == p)
        .map(Some)
}

/// Wert von `builtin.mask.kind`: 0 = keine Auswahl, sonst 1 + Index in
/// `MaskKind::ALL`.
pub fn mask_kind_value(kind: Option<MaskKind>) -> f64 {
    kind.and_then(|k| MaskKind::ALL.iter().position(|x| *x == k))
        .map_or(0.0, |i| (i + 1) as f64)
}

/// Umkehrung von `mask_kind_value`.
pub fn mask_kind_from_value(v: Option<f64>) -> Option<MaskKind> {
    let v = v?;
    MaskKind::ALL
        .into_iter()
        .find(|k| mask_kind_value(Some(*k)) == v)
}

/// Optionen des Seitenverhaeltnisses in Reihenfolge (`EditorSidebar.tsx:361-367`).
pub const ASPECTS: [AspectRatio; 5] = [
    AspectRatio::Free,
    AspectRatio::Square,
    AspectRatio::R3x2,
    AspectRatio::R4x3,
    AspectRatio::R16x9,
];

/// Beschriftung eines Seitenverhaeltnisses.
pub fn aspect_label(a: AspectRatio) -> &'static str {
    match a {
        AspectRatio::Free => strings::ASPECT_FREE,
        AspectRatio::Square => strings::ASPECT_1_1,
        AspectRatio::R3x2 => strings::ASPECT_3_2,
        AspectRatio::R4x3 => strings::ASPECT_4_3,
        AspectRatio::R16x9 => strings::ASPECT_16_9,
    }
}

/// Wert des Host-Felds `builtin.geometry.aspect` (Index in `ASPECTS`).
pub fn aspect_value(a: AspectRatio) -> f64 {
    ASPECTS.iter().position(|x| *x == a).unwrap_or(0) as f64
}

/// Umkehrung von `aspect_value`; Unbekanntes ist „Frei“.
pub fn aspect_from_value(v: f64) -> AspectRatio {
    ASPECTS
        .into_iter()
        .find(|a| aspect_value(*a) == v)
        .unwrap_or(AspectRatio::Free)
}

/// Status-Text des Objektivs (`EditorSidebar.tsx:430-434`): „Kein Profil“,
/// „{id} (auto)“ bzw. „{id} (manuell überschrieben)“; die ID roh, auch
/// unbekannte.
pub fn lens_status_text(s: &EditorState) -> String {
    match &s.lens_profile_id {
        None => strings::LENS_NO_PROFILE.to_owned(),
        Some(id) if s.manual_lens_override => format!("{id}{}", strings::LENS_MANUAL_SUFFIX),
        Some(id) => format!("{id}{}", strings::LENS_AUTO_SUFFIX),
    }
}

/// Zahl, die sich mit dem Status-Text aendert (FNV-1a, 52 Bit: als f64
/// exakt).
fn status_key(text: &str) -> f64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (h & ((1 << 52) - 1)) as f64
}

/// Formatierung einer Nicht-Adjustment-Reglerzahl (Spec „Lokal-Panel“,
/// „Begradigen“, „Objektiv-Sektion“).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ValueFormat {
    /// `toFixed(2)` (lokale Belichtung).
    Fixed2,
    /// `round(v·100)`.
    Percent,
    /// Radiant als Grad mit einer Nachkommastelle („2.5°“, `straightenDegrees`).
    Degrees,
    /// Anzeige `round(v·100)`, AccessKit `lensValueText(v, neg, pos)`.
    Lens {
        negative: &'static str,
        positive: &'static str,
    },
}

/// Regler-Definition eines Params ausserhalb von `AdjustmentDefinition`
/// (Spec „Plugin-Nahtstellen“: Tabelle `param_defs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamDef {
    pub id: &'static str,
    pub label: &'static str,
    pub spec: SliderSpec,
    pub format: ValueFormat,
    pub tooltip: Option<&'static str>,
}

/// `straightenDegrees` (`EditorSidebar.tsx:31`).
fn degrees(rad: f64) -> f64 {
    js::round(rad * 180.0 / std::f64::consts::PI * 10.0) / 10.0
}

/// `lensValueText` (`EditorSidebar.tsx:42-51`).
pub fn lens_value_text(v: f64, negative: &str, positive: &str) -> String {
    let n = js::round(v * 100.0);
    if n == 0.0 {
        return strings::LENS_VALUE_ZERO.to_owned();
    }
    let zahl = if n > 0.0 {
        format!("+{}", js::fmt_number(n))
    } else {
        js::fmt_number(n)
    };
    let bedeutung = if n < 0.0 { negative } else { positive };
    format!(
        "{zahl}{}{}{bedeutung}{}",
        strings::PERCENT_SUFFIX,
        strings::VALUE_NOTE_OPEN,
        strings::VALUE_NOTE_CLOSE
    )
}

impl ParamDef {
    /// Angezeigter Wert.
    pub fn value_text(&self, v: f64) -> String {
        match self.format {
            ValueFormat::Fixed2 => js::to_fixed(v, 2),
            ValueFormat::Percent | ValueFormat::Lens { .. } => js::fmt_number(js::round(v * 100.0)),
            ValueFormat::Degrees => {
                format!("{}{}", js::fmt_number(degrees(v)), strings::DEGREE_SUFFIX)
            }
        }
    }

    /// AccessKit-Wertetext.
    pub fn a11y_text(&self, v: f64) -> String {
        match self.format {
            ValueFormat::Lens { negative, positive } => lens_value_text(v, negative, positive),
            _ => self.value_text(v),
        }
    }
}

const fn bereich(min: f64, max: f64, step: f64) -> SliderSpec {
    SliderSpec {
        min,
        max,
        step,
        default: 0.0,
    }
}

const fn lokal(key: LocalAdjKey, label: &'static str, step: f64, format: ValueFormat) -> ParamDef {
    let (min, max) = key.limits();
    ParamDef {
        id: mask_param_const(key),
        label,
        spec: bereich(min, max, step),
        format,
        tooltip: None,
    }
}

const fn mask_param_const(key: LocalAdjKey) -> &'static str {
    match key {
        LocalAdjKey::Exposure => param::MASK_EXPOSURE,
        LocalAdjKey::Contrast => param::MASK_CONTRAST,
        LocalAdjKey::Saturation => param::MASK_SATURATION,
        LocalAdjKey::Temperature => param::MASK_TEMPERATURE,
    }
}

const fn linse(
    id: &'static str,
    label: &'static str,
    negative: &'static str,
    positive: &'static str,
    tooltip: Option<&'static str>,
) -> ParamDef {
    ParamDef {
        id,
        label,
        spec: bereich(-1.0, 1.0, 0.01),
        format: ValueFormat::Lens { negative, positive },
        tooltip,
    }
}

static PARAM_DEFS: [ParamDef; 10] = [
    lokal(
        LocalAdjKey::Exposure,
        strings::LOCAL_EXPOSURE,
        0.05,
        ValueFormat::Fixed2,
    ),
    lokal(
        LocalAdjKey::Contrast,
        strings::LOCAL_CONTRAST,
        0.01,
        ValueFormat::Percent,
    ),
    lokal(
        LocalAdjKey::Saturation,
        strings::LOCAL_SATURATION,
        0.01,
        ValueFormat::Percent,
    ),
    lokal(
        LocalAdjKey::Temperature,
        strings::LOCAL_TEMPERATURE,
        0.01,
        ValueFormat::Percent,
    ),
    ParamDef {
        id: param::MASK_FEATHER,
        label: strings::LOCAL_FEATHER,
        spec: bereich(0.0, 1.0, 0.01),
        format: ValueFormat::Percent,
        tooltip: None,
    },
    ParamDef {
        id: param::STRAIGHTEN,
        label: strings::STRAIGHTEN,
        spec: bereich(-MAX_STRAIGHTEN_RADIANS, MAX_STRAIGHTEN_RADIANS, 0.001),
        format: ValueFormat::Degrees,
        tooltip: None,
    },
    linse(
        param::LENS_DISTORTION,
        strings::LENS_DISTORTION,
        strings::LENS_DISTORTION_NEG,
        strings::LENS_DISTORTION_POS,
        None,
    ),
    linse(
        param::LENS_VIGNETTE,
        strings::LENS_VIGNETTE,
        strings::LENS_VIGNETTE_NEG,
        strings::LENS_VIGNETTE_POS,
        None,
    ),
    linse(
        param::LENS_TCA_R,
        strings::LENS_TCA_R,
        strings::LENS_TCA_R_NOTE,
        strings::LENS_TCA_R_NOTE,
        Some(strings::LENS_TCA_R_TOOLTIP),
    ),
    linse(
        param::LENS_TCA_B,
        strings::LENS_TCA_B,
        strings::LENS_TCA_B_NOTE,
        strings::LENS_TCA_B_NOTE,
        Some(strings::LENS_TCA_B_TOOLTIP),
    ),
];

/// Alle Regler-Definitionen ausserhalb von `AdjustmentDefinition`.
pub fn param_defs() -> &'static [ParamDef] {
    &PARAM_DEFS
}

/// Definition eines Params.
pub fn param_def(id: &str) -> Option<&'static ParamDef> {
    PARAM_DEFS.iter().find(|d| d.id == id)
}

/// Befehle der Panel-Knoepfe ohne Tastenkuerzel (laufen ueber den
/// Befehlsbus, `CommandBus::builtin`).
pub mod panel_cmd {
    /// „HSL zurücksetzen“.
    pub const RESET_HSL: &str = "builtin.edit.reset_hsl";
    /// Alle, in Reihenfolge der Registrierung.
    pub const ALL: [&str; 1] = [RESET_HSL];
}

/// Regler der Sektion Licht, „Lichter retten“ nach Schwarz (N5).
pub const LIGHT_KEYS: [AdjustmentKey; 7] = [
    AdjustmentKey::Exposure,
    AdjustmentKey::Contrast,
    AdjustmentKey::Highlights,
    AdjustmentKey::Shadows,
    AdjustmentKey::Whites,
    AdjustmentKey::Blacks,
    AdjustmentKey::HighlightRecovery,
];

/// Regler der Sektion Detail (N5, Builder-Ruling 7): Schaerfen, Klarheit,
/// dann unter „Entrauschen“ Luminanz, Detail, Farbe.
pub const DETAIL_KEYS: [AdjustmentKey; 5] = [
    AdjustmentKey::Sharpness,
    AdjustmentKey::LocalContrast,
    AdjustmentKey::NoiseReduction,
    AdjustmentKey::NoiseReductionDetail,
    AdjustmentKey::NoiseReductionColor,
];

/// Luminanz-Entrauschen ab hier aktiv (wie die Stufen-Schwelle im Shader).
const NOISE_REDUCTION_ACTIVE: f64 = 0.001;

/// Regler der Sektion Farbe.
pub const COLOR_KEYS: [AdjustmentKey; 4] = [
    AdjustmentKey::Temperature,
    AdjustmentKey::Tint,
    AdjustmentKey::Vibrance,
    AdjustmentKey::Saturation,
];

/// Farbpunkte der HSL-Kanaele (`HslPanel.tsx` `CHANNEL_COLOR`).
pub const HSL_SWATCH: [Rgb; 8] = [
    Rgb([0xdc, 0x26, 0x26]),
    Rgb([0xea, 0x58, 0x0c]),
    Rgb([0xea, 0xb3, 0x08]),
    Rgb([0x16, 0xa3, 0x4a]),
    Rgb([0x06, 0xb6, 0xd4]),
    Rgb([0x25, 0x63, 0xeb]),
    Rgb([0x7c, 0x3a, 0xed]),
    Rgb([0xdb, 0x27, 0x77]),
];

/// Name eines HSL-Kanals.
pub fn hsl_channel_label(ch: HslChannel) -> &'static str {
    match ch {
        HslChannel::Red => strings::HSL_RED,
        HslChannel::Orange => strings::HSL_ORANGE,
        HslChannel::Yellow => strings::HSL_YELLOW,
        HslChannel::Green => strings::HSL_GREEN,
        HslChannel::Aqua => strings::HSL_AQUA,
        HslChannel::Blue => strings::HSL_BLUE,
        HslChannel::Violet => strings::HSL_VIOLET,
        HslChannel::Magenta => strings::HSL_MAGENTA,
    }
}

/// Name einer HSL-Achse im Umschalter.
pub fn hsl_axis_label(a: HslAxisKind) -> &'static str {
    match a {
        HslAxisKind::Hue => strings::HSL_AXIS_HUE,
        HslAxisKind::Saturation => strings::HSL_AXIS_SATURATION,
        HslAxisKind::Luminance => strings::HSL_AXIS_LUMINANCE,
    }
}

/// Wert des UI-Params `builtin.hsl.axis` fuer eine Achse.
pub fn axis_value(a: HslAxisKind) -> f64 {
    match a {
        HslAxisKind::Hue => 0.0,
        HslAxisKind::Saturation => 1.0,
        HslAxisKind::Luminance => 2.0,
    }
}

/// Achse zum Param-Wert; alles Unbekannte ist Farbton.
pub fn axis_from_value(v: f64) -> HslAxisKind {
    HslAxisKind::ALL
        .into_iter()
        .find(|a| axis_value(*a) == v)
        .unwrap_or(HslAxisKind::Hue)
}

/// Param-ID eines HSL-Reglers: `hsl.<achse>.<kanal>`.
pub fn hsl_param(axis: HslAxisKind, ch: HslChannel) -> &'static str {
    static TABELLE: OnceLock<Vec<String>> = OnceLock::new();
    let t = TABELLE.get_or_init(|| {
        HslAxisKind::ALL
            .iter()
            .flat_map(|a| {
                HslChannel::ALL
                    .iter()
                    .map(move |c| format!("hsl.{}.{}", a.wire_name(), c.wire_name()))
            })
            .collect()
    });
    let ai = HslAxisKind::ALL
        .iter()
        .position(|a| *a == axis)
        .unwrap_or(0);
    &t[ai * HslChannel::ALL.len() + ch.index()]
}

/// Umkehrung von `hsl_param`.
pub fn parse_hsl_param(p: &str) -> Option<(HslAxisKind, HslChannel)> {
    let rest = p.strip_prefix("hsl.")?;
    let (a, c) = rest.split_once('.')?;
    let axis = HslAxisKind::ALL.into_iter().find(|x| x.wire_name() == a)?;
    let ch = HslChannel::ALL.into_iter().find(|x| x.wire_name() == c)?;
    Some((axis, ch))
}

/// Param-Werte der Panels: Regler (Wire-Name), `hsl.<achse>.<kanal>`,
/// `processVersion` und reine UI-Params wie `builtin.hsl.axis`. Ein
/// fehlender Schluessel steht fuer `null`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamValues(BTreeMap<String, f64>);

impl ParamValues {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, id: &str) -> Option<f64> {
        self.0.get(id).copied()
    }

    /// Setzt einen Wert; ein vorhandener Schluessel wird nicht neu angelegt.
    pub fn set(&mut self, id: &str, v: f64) {
        match self.0.get_mut(id) {
            Some(x) => *x = v,
            None => {
                self.0.insert(id.to_owned(), v);
            }
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.0.remove(id);
    }

    /// Uebernimmt die Bearbeitungs-Params aus dem Editor-Zustand; UI-Params
    /// bleiben, wie sie sind.
    pub fn sync_from_state(&mut self, s: &EditorState) {
        let adj = &s.adjustments;
        for k in AdjustmentKey::EVERY {
            self.set(k.wire_name(), adj.get(k));
        }
        match adj.process_version {
            Some(pv) => self.set(param::PROCESS_VERSION, f64::from(u8::from(pv))),
            None => self.remove(param::PROCESS_VERSION),
        }
        for a in HslAxisKind::ALL {
            for c in HslChannel::ALL {
                let v = adj.hsl.as_ref().map_or(0.0, |h| h.axis(a).get(c));
                self.set(hsl_param(a, c), v);
            }
        }
        let gewaehlt = s.selected_mask();
        self.set(
            param::MASK_KIND,
            mask_kind_value(gewaehlt.map(|m| m.kind())),
        );
        for key in LocalAdjKey::ALL.map(Some).into_iter().chain([None]) {
            let id = mask_param(key);
            match (gewaehlt, key) {
                (Some(m), Some(k)) => self.set(id, m.local_adj.get(k)),
                (Some(m), None) => self.set(id, mask_feather(&m.shape)),
                (None, _) => self.remove(id),
            }
        }
        self.set(param::STRAIGHTEN, s.straighten_angle);
        let l = s.lens_correction;
        self.set(param::LENS_DISTORTION, l.distortion);
        self.set(param::LENS_VIGNETTE, l.vignette);
        self.set(param::LENS_TCA_R, l.tca_r);
        self.set(param::LENS_TCA_B, l.tca_b);
        self.set(param::LENS_STATUS, status_key(&lens_status_text(s)));
    }
}

/// Uebergang einer Maske, gleich welcher Art.
pub fn mask_feather(shape: &MaskShape) -> f64 {
    match shape {
        MaskShape::Linear(l) => l.feather,
        MaskShape::Radial(r) => r.feather,
    }
}

/// Kopfzeilen-Art einer Sektion (Host-Feld, Spec „Seitenleiste“).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionChrome {
    /// Aufklappbare Kopfzeile, Zustand in `settings.toml` `sections.<id>`.
    Collapsible,
    /// Nicht klickbare Ueberschrift, Inhalt immer offen, kein Eintrag.
    Bare,
}

/// Darstellung einer Beschreibung in diesem Frame (berechnet vom
/// `PanelCache`); Plugin-Panels immer `Collapsible`, `true`, `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionView {
    pub chrome: SectionChrome,
    pub shown: bool,
    pub container_test_id: Option<&'static str>,
}

impl SectionView {
    /// Standard fuer Plugin-Panels.
    pub const PLUGIN: SectionView = SectionView {
        chrome: SectionChrome::Collapsible,
        shown: true,
        container_test_id: None,
    };
}

/// Ein eingebautes Panel: feste ID, die Params, deren Aenderung `describe`
/// neu ruft, und `describe` selbst (wie das optionale Plugin-`describe`).
#[derive(Clone, Copy)]
pub struct BuiltinPanel {
    pub id: &'static str,
    pub describe_affects: &'static [&'static str],
    pub describe: fn(params: &ParamValues, state: &EditorState) -> PanelDesc,
    /// Host-Feld: Kopfzeilen-Art.
    pub chrome: SectionChrome,
    /// Host-Feld: wird die Sektion gezeichnet?
    pub shown: fn(&EditorState) -> bool,
}

fn immer(_: &EditorState) -> bool {
    true
}

fn mit_auswahl(s: &EditorState) -> bool {
    s.selected_mask().is_some()
}

const fn klappbar(
    id: &'static str,
    describe_affects: &'static [&'static str],
    describe: fn(&ParamValues, &EditorState) -> PanelDesc,
) -> BuiltinPanel {
    BuiltinPanel {
        id,
        describe_affects,
        describe,
        chrome: SectionChrome::Collapsible,
        shown: immer,
    }
}

/// Die acht eingebauten Panels in der Reihenfolge der Seitenleiste.
pub fn all() -> [BuiltinPanel; 8] {
    [
        klappbar(panel_id::LIGHT, &[param::PROCESS_VERSION], describe_light),
        klappbar(panel_id::COLOR, &[], describe_color),
        BuiltinPanel {
            id: panel_id::MASKS_LOCAL,
            describe_affects: &[param::MASK_KIND],
            describe: describe_masks_local,
            chrome: SectionChrome::Bare,
            shown: mit_auswahl,
        },
        klappbar(panel_id::HSL, &[param::HSL_AXIS], describe_hsl),
        klappbar(panel_id::CURVE, &[], describe_curve),
        klappbar(panel_id::DETAIL, &[NOISE_REDUCTION_PARAM], describe_detail),
        klappbar(panel_id::GEOMETRY, &[], describe_geometry),
        klappbar(panel_id::LENS, &[param::LENS_STATUS], describe_lens),
    ]
}

/// Deutscher Text fuer beide Sprachfelder (die App ist in N3 nur deutsch).
fn text(s: &str) -> LocalizedStr {
    LocalizedStr {
        en: s.to_owned(),
        de: Some(s.to_owned()),
    }
}

fn node(widget: Widget) -> Node {
    Node {
        parent: None,
        widget,
        visible: true,
        enabled: true,
    }
}

fn slider(param: &str, swatch: Option<Rgb>) -> Widget {
    Widget::Slider {
        param: param.to_owned(),
        log: false,
        swatch,
    }
}

fn panel(id: &str, title: &str, after: Option<&str>, nodes: Vec<Node>) -> PanelDesc {
    PanelDesc {
        id: id.to_owned(),
        title: text(title),
        location: PanelLocation::EditorRight,
        after: after.map(str::to_owned),
        nodes,
    }
}

/// Licht: PV1-Hinweis mit Knopf (vorhanden genau bei `processVersion == 1`,
/// wie `EditorSidebar.tsx:229`), dann sieben Regler („Lichter retten“ zuletzt).
fn describe_light(p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let mut nodes = Vec::new();
    if p.get(param::PROCESS_VERSION) == Some(1.0) {
        nodes.push(node(Widget::Label {
            text: text(strings::PV1_NOTICE),
        }));
        nodes.push(node(Widget::Button {
            label: text(strings::PV1_UPGRADE),
            command: cmd::EDIT_UPGRADE_PROCESS_VERSION.to_owned(),
        }));
    }
    nodes.extend(LIGHT_KEYS.iter().map(|k| node(slider(k.wire_name(), None))));
    panel(panel_id::LIGHT, strings::SECTION_LIGHT, None, nodes)
}

fn describe_color(_p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let nodes = COLOR_KEYS
        .iter()
        .map(|k| node(slider(k.wire_name(), None)))
        .collect();
    panel(
        panel_id::COLOR,
        strings::SECTION_COLOR,
        Some(panel_id::LIGHT),
        nodes,
    )
}

/// Farben (HSL): Achs-Umschalter, die acht Regler der gewaehlten Achse,
/// Knopf „HSL zurücksetzen“.
/// Lokal-Panel (`LocalMaskPanel.tsx`): Titel, Regler-Praefix und Knopf nach
/// Art der gewaehlten Maske; ohne Auswahl leer (Kette bleibt lueckenlos).
fn describe_masks_local(p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let Some(kind) = mask_kind_from_value(p.get(param::MASK_KIND)) else {
        return panel(
            panel_id::MASKS_LOCAL,
            strings::LOCAL_TITLE,
            Some(panel_id::COLOR),
            Vec::new(),
        );
    };
    let mut nodes: Vec<Node> = LocalAdjKey::ALL
        .iter()
        .map(|k| node(slider(mask_param(Some(*k)), None)))
        .collect();
    nodes.push(node(slider(param::MASK_FEATHER, None)));
    let entfernen = match kind {
        MaskKind::Linear => strings::LOCAL_REMOVE_LINEAR,
        MaskKind::Radial => strings::LOCAL_REMOVE_RADIAL,
    };
    nodes.push(node(Widget::Button {
        label: text(entfernen),
        command: cmd::MASK_REMOVE_SELECTED.to_owned(),
    }));
    let titel = format!("{}{}", strings::LOCAL_TITLE_PREFIX, mask_kind_name(kind));
    panel(panel_id::MASKS_LOCAL, &titel, Some(panel_id::COLOR), nodes)
}

/// Geometrie: Seitenverhaeltnis, Begradigen, „Auto“, „Geometrie zurücksetzen“.
fn describe_geometry(_p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let nodes = vec![
        node(Widget::Choice {
            param: param::ASPECT.to_owned(),
            style: ChoiceStyle::Combo,
        }),
        node(slider(param::STRAIGHTEN, None)),
        node(Widget::Button {
            label: text(strings::AUTO_STRAIGHTEN),
            command: cmd::GEOMETRY_AUTO_STRAIGHTEN.to_owned(),
        }),
        node(Widget::Button {
            label: text(strings::RESET_GEOMETRY),
            command: cmd::GEOMETRY_RESET.to_owned(),
        }),
    ];
    panel(
        panel_id::GEOMETRY,
        strings::SECTION_GEOMETRY,
        Some(panel_id::DETAIL),
        nodes,
    )
}

/// Param `noiseReduction` (`describe_affects` von Detail).
const NOISE_REDUCTION_PARAM: &str = "noiseReduction";

/// Detail: Schaerfen, Klarheit, Ueberschrift „Entrauschen“, Luminanz,
/// Detail (aus, solange Luminanz <= 0,001), Farbe.
fn describe_detail(p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let luminanz = p.get(NOISE_REDUCTION_PARAM).unwrap_or(0.0);
    let regler = |k: AdjustmentKey| node(slider(k.wire_name(), None));
    let nodes = vec![
        regler(AdjustmentKey::Sharpness),
        regler(AdjustmentKey::LocalContrast),
        node(Widget::Label {
            text: text(strings::DETAIL_NOISE_HEADING),
        }),
        regler(AdjustmentKey::NoiseReduction),
        Node {
            enabled: luminanz > NOISE_REDUCTION_ACTIVE,
            ..regler(AdjustmentKey::NoiseReductionDetail)
        },
        regler(AdjustmentKey::NoiseReductionColor),
    ];
    panel(
        panel_id::DETAIL,
        strings::SECTION_DETAIL,
        Some(panel_id::CURVE),
        nodes,
    )
}

/// Objektiv: Status, vier Regler.
fn describe_lens(_p: &ParamValues, s: &EditorState) -> PanelDesc {
    let mut nodes = vec![node(Widget::Label {
        text: text(&lens_status_text(s)),
    })];
    nodes.extend(
        [
            param::LENS_DISTORTION,
            param::LENS_VIGNETTE,
            param::LENS_TCA_R,
            param::LENS_TCA_B,
        ]
        .iter()
        .map(|id| node(slider(id, None))),
    );
    panel(
        panel_id::LENS,
        strings::SECTION_LENS,
        Some(panel_id::GEOMETRY),
        nodes,
    )
}

fn describe_hsl(p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let achse = axis_from_value(p.get(param::HSL_AXIS).unwrap_or(0.0));
    let mut nodes = vec![node(Widget::Choice {
        param: param::HSL_AXIS.to_owned(),
        style: ChoiceStyle::Segmented,
    })];
    nodes.extend(
        HslChannel::ALL
            .iter()
            .map(|c| node(slider(hsl_param(achse, *c), Some(HSL_SWATCH[c.index()])))),
    );
    nodes.push(node(Widget::Button {
        label: text(strings::HSL_RESET),
        command: panel_cmd::RESET_HSL.to_owned(),
    }));
    panel(
        panel_id::HSL,
        strings::SECTION_HSL,
        Some(panel_id::MASKS_LOCAL),
        nodes,
    )
}

fn describe_curve(_p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let nodes = vec![node(Widget::Curve {
        param: param::TONE_CURVE.to_owned(),
    })];
    panel(
        panel_id::CURVE,
        strings::SECTION_CURVE,
        Some(panel_id::HSL),
        nodes,
    )
}

/// Letzte Beschreibung je Panel; `describe` laeuft nur, wenn sich ein Param
/// aus `describe_affects` geaendert hat (oder beim ersten Mal).
pub struct PanelCache {
    panels: [BuiltinPanel; 8],
    entries: Vec<CacheEntry>,
    /// Darstellung je Panel (gleiche Reihenfolge), aus `update`.
    sections: Vec<SectionView>,
}

struct CacheEntry {
    desc: Option<PanelDesc>,
    /// Werte der `describe_affects`-Params beim letzten `describe` (Bits,
    /// damit NaN und -0 sauber vergleichen).
    seen: Vec<Option<u64>>,
    calls: u32,
}

impl Default for PanelCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PanelCache {
    pub fn new() -> Self {
        let panels = all();
        let entries = panels
            .iter()
            .map(|_| CacheEntry {
                desc: None,
                seen: Vec::new(),
                calls: 0,
            })
            .collect();
        let sections = panels
            .iter()
            .map(|p| SectionView {
                chrome: p.chrome,
                shown: false,
                container_test_id: None,
            })
            .collect();
        Self {
            panels,
            entries,
            sections,
        }
    }

    /// Bringt die Beschreibungen auf den Stand von `params` und die
    /// Darstellung (`SectionView`) auf den von `state`.
    pub fn update(&mut self, params: &ParamValues, state: &EditorState) {
        for (p, v) in self.panels.iter().zip(&mut self.sections) {
            *v = SectionView {
                chrome: p.chrome,
                shown: (p.shown)(state),
                container_test_id: ids::panel_container(p.id, state),
            };
        }
        for (p, e) in self.panels.iter().zip(&mut self.entries) {
            let jetzt: Vec<Option<u64>> = p
                .describe_affects
                .iter()
                .map(|id| params.get(id).map(f64::to_bits))
                .collect();
            if e.desc.is_none() || e.seen != jetzt {
                e.desc = Some((p.describe)(params, state));
                e.seen = jetzt;
                e.calls += 1;
            }
        }
    }

    /// Beschreibung eines Panels (nach dem ersten `update`).
    pub fn get(&self, panel_id: &str) -> Option<&PanelDesc> {
        self.panels
            .iter()
            .position(|p| p.id == panel_id)
            .and_then(|i| self.entries[i].desc.as_ref())
    }

    /// Alle Beschreibungen in Reihenfolge der Seitenleiste.
    pub fn descs(&self) -> impl Iterator<Item = &PanelDesc> {
        self.entries.iter().filter_map(|e| e.desc.as_ref())
    }

    /// Beschreibungen mit ihrer Darstellung, in Reihenfolge der Seitenleiste.
    pub fn views(&self) -> impl Iterator<Item = (&PanelDesc, SectionView)> {
        self.entries
            .iter()
            .zip(&self.sections)
            .filter_map(|(e, v)| e.desc.as_ref().map(|d| (d, *v)))
    }

    /// Darstellung eines Panels (nach dem ersten `update`).
    pub fn section(&self, panel_id: &str) -> Option<SectionView> {
        self.panels
            .iter()
            .position(|p| p.id == panel_id)
            .map(|i| self.sections[i])
    }

    /// Wie oft `describe` fuer dieses Panel lief (Test).
    pub fn describe_calls(&self, panel_id: &str) -> u32 {
        self.panels
            .iter()
            .position(|p| p.id == panel_id)
            .map_or(0, |i| self.entries[i].calls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::adjustments::ProcessVersion;
    use lumen_core::history::Millis;

    fn beschreibe(id: &str, p: &ParamValues) -> PanelDesc {
        let s = EditorState::new();
        let panel = all().into_iter().find(|x| x.id == id).unwrap();
        (panel.describe)(p, &s)
    }

    fn params(s: &EditorState) -> ParamValues {
        let mut p = ParamValues::new();
        p.sync_from_state(s);
        p
    }

    /// Alle Regler-Knoten, auch unsichtbare: was `describe` nicht liefert,
    /// gibt es nicht.
    fn regler(d: &PanelDesc) -> Vec<String> {
        assert!(d.nodes.iter().all(|n| n.visible), "{}", d.id);
        d.nodes
            .iter()
            .filter_map(|n| match &n.widget {
                Widget::Slider { param, .. } => Some(param.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn reihenfolge_und_ids() {
        let s = EditorState::new();
        let p = params(&s);
        let panels = all();
        let ids: Vec<&str> = panels.iter().map(|x| x.id).collect();
        assert_eq!(ids, panel_id::ALL);
        let titel: Vec<String> = panels
            .iter()
            .map(|x| (x.describe)(&p, &s).title.de.unwrap())
            .collect();
        assert_eq!(
            titel,
            [
                strings::SECTION_LIGHT,
                strings::SECTION_COLOR,
                strings::LOCAL_TITLE,
                strings::SECTION_HSL,
                strings::SECTION_CURVE,
                strings::SECTION_DETAIL,
                strings::SECTION_GEOMETRY,
                strings::SECTION_LENS,
            ]
        );
        assert_eq!(panels.len(), 8);
        // Host-Felder: nur das Lokal-Panel ist ohne Kopfzeile und nur mit
        // Auswahl sichtbar.
        for x in &panels {
            let bare = x.id == panel_id::MASKS_LOCAL;
            assert_eq!(
                x.chrome,
                if bare {
                    SectionChrome::Bare
                } else {
                    SectionChrome::Collapsible
                },
                "{}",
                x.id
            );
            assert_eq!((x.shown)(&s), !bare, "{}", x.id);
        }
        let mut vorher: Option<String> = None;
        for x in &panels {
            let d = (x.describe)(&p, &s);
            assert_eq!(d.id, x.id);
            assert_eq!(d.location, PanelLocation::EditorRight);
            assert_eq!(d.after, vorher);
            vorher = Some(d.id.clone());
        }
        assert_eq!(
            regler(&beschreibe(panel_id::LIGHT, &p)),
            LIGHT_KEYS.map(|k| k.wire_name().to_owned())
        );
        assert_eq!(
            regler(&beschreibe(panel_id::COLOR, &p)),
            COLOR_KEYS.map(|k| k.wire_name().to_owned())
        );
        assert_eq!(LIGHT_KEYS.len(), 7);
        assert_eq!(LIGHT_KEYS[6], AdjustmentKey::HighlightRecovery);
        assert_eq!(
            regler(&beschreibe(panel_id::DETAIL, &p)),
            DETAIL_KEYS.map(|k| k.wire_name().to_owned())
        );
    }

    /// Die vier N5-Regler und die zwei Desktop-Regler stehen in genau einem
    /// Panel: „Lichter retten“ in Licht, die uebrigen in Detail.
    #[test]
    fn n5_regler_genau_einmal() {
        let s = EditorState::new();
        let mut p = params(&s);
        for achse in HslAxisKind::ALL {
            p.set(param::HSL_AXIS, axis_value(achse));
            for k in [
                AdjustmentKey::HighlightRecovery,
                AdjustmentKey::Sharpness,
                AdjustmentKey::LocalContrast,
                AdjustmentKey::NoiseReduction,
                AdjustmentKey::NoiseReductionDetail,
                AdjustmentKey::NoiseReductionColor,
            ] {
                let wo: Vec<&str> = all()
                    .iter()
                    .filter(|x| regler(&(x.describe)(&p, &s)).contains(&k.wire_name().to_owned()))
                    .map(|x| x.id)
                    .collect();
                let soll = if k == AdjustmentKey::HighlightRecovery {
                    panel_id::LIGHT
                } else {
                    panel_id::DETAIL
                };
                assert_eq!(wo, [soll], "{k:?}");
            }
        }
        // Detail: Schaerfen, Klarheit, Ueberschrift Entrauschen, drei Regler.
        assert_eq!(
            inhalt(&beschreibe(panel_id::DETAIL, &p)),
            [
                "slider:sharpness".to_owned(),
                "slider:localContrast".to_owned(),
                format!("label:{}", strings::DETAIL_NOISE_HEADING),
                "slider:noiseReduction".to_owned(),
                "slider:noiseReductionDetail".to_owned(),
                "slider:noiseReductionColor".to_owned(),
            ]
        );
        let detail = all()
            .into_iter()
            .find(|x| x.id == panel_id::DETAIL)
            .unwrap();
        assert_eq!(detail.describe_affects, ["noiseReduction"]);
        assert_eq!(detail.chrome, SectionChrome::Collapsible);
    }

    /// Der Detail-Regler ist aus, solange Luminanz <= 0,001 ist.
    #[test]
    fn detail_regler_aus_ohne_luminanz() {
        let mut s = EditorState::new();
        let aktiv = |s: &EditorState| {
            let d = beschreibe(panel_id::DETAIL, &params(s));
            d.nodes
                .iter()
                .find(|n| {
                    matches!(&n.widget, Widget::Slider { param, .. } if param == "noiseReductionDetail")
                })
                .map(|n| n.enabled)
                .unwrap()
        };
        assert!(!aktiv(&s), "Luminanz 0");
        s.set_adjustment(AdjustmentKey::NoiseReduction, 0.001, Millis(0));
        assert!(!aktiv(&s), "Luminanz 0,001");
        s.set_adjustment(AdjustmentKey::NoiseReduction, 0.3, Millis(10));
        assert!(aktiv(&s), "Luminanz 0,3");
        // Alle anderen Knoten sind immer aktiv.
        let d = beschreibe(panel_id::DETAIL, &params(&EditorState::new()));
        let aus = d.nodes.iter().filter(|n| !n.enabled).count();
        assert_eq!(aus, 1);
        // `describe` laeuft bei Aenderung der Luminanz neu.
        let mut cache = PanelCache::new();
        let mut s = EditorState::new();
        cache.update(&params(&s), &s);
        s.set_adjustment(AdjustmentKey::NoiseReduction, 0.3, Millis(0));
        cache.update(&params(&s), &s);
        assert_eq!(cache.describe_calls(panel_id::DETAIL), 2);
        s.set_adjustment(AdjustmentKey::NoiseReductionColor, 0.3, Millis(10));
        cache.update(&params(&s), &s);
        assert_eq!(cache.describe_calls(panel_id::DETAIL), 2, "Farbe");
    }

    /// `sync_from_state` traegt alle 16 Regler, auch die Desktop-Regler.
    #[test]
    fn params_mit_desktop_reglern() {
        let p = params(&EditorState::new());
        for k in AdjustmentKey::EVERY {
            assert!(p.get(k.wire_name()).is_some(), "{k:?}");
        }
        assert_eq!(p.get("noiseReductionDetail"), Some(0.5));
    }

    /// Knoten eines Panels als kurze Liste: Regler-Param, Befehl, Auswahl,
    /// Hinweistext.
    fn inhalt(d: &PanelDesc) -> Vec<String> {
        d.nodes
            .iter()
            .map(|n| match &n.widget {
                Widget::Slider { param, .. } => format!("slider:{param}"),
                Widget::Button { command, label } => format!("button:{command}:{}", label.en),
                Widget::Choice { param, style } => format!("choice:{param}:{style:?}"),
                Widget::Label { text } => format!("label:{}", text.en),
                w => w.kind().to_string(),
            })
            .collect()
    }

    #[test]
    fn geometrie_und_objektiv_in_ihren_panels() {
        let s = EditorState::new();
        let p = params(&s);
        assert_eq!(
            inhalt(&beschreibe(panel_id::GEOMETRY, &p)),
            [
                format!("choice:{}:Combo", param::ASPECT),
                format!("slider:{}", param::STRAIGHTEN),
                format!(
                    "button:{}:{}",
                    cmd::GEOMETRY_AUTO_STRAIGHTEN,
                    strings::AUTO_STRAIGHTEN
                ),
                format!("button:{}:{}", cmd::GEOMETRY_RESET, strings::RESET_GEOMETRY),
            ]
        );
        assert_eq!(
            inhalt(&beschreibe(panel_id::LENS, &p)),
            [
                format!("label:{}", strings::LENS_NO_PROFILE),
                format!("slider:{}", param::LENS_DISTORTION),
                format!("slider:{}", param::LENS_VIGNETTE),
                format!("slider:{}", param::LENS_TCA_R),
                format!("slider:{}", param::LENS_TCA_B),
            ]
        );
        // Kein anderes Panel traegt Geometrie- oder Objektiv-Knoten.
        for x in all() {
            if x.id == panel_id::GEOMETRY || x.id == panel_id::LENS {
                continue;
            }
            for zeile in inhalt(&(x.describe)(&p, &s)) {
                assert!(
                    !zeile.contains("builtin.geometry") && !zeile.contains("builtin.lens"),
                    "{zeile} in {}",
                    x.id
                );
            }
        }
    }

    #[test]
    fn lokal_panel_nach_art() {
        let mut s = EditorState::new();
        assert!(
            beschreibe(panel_id::MASKS_LOCAL, &params(&s))
                .nodes
                .is_empty()
        );
        let mut cache = PanelCache::new();
        cache.update(&params(&s), &s);
        assert!(!cache.section(panel_id::MASKS_LOCAL).unwrap().shown);
        for (kind, titel, knopf) in [
            (
                MaskKind::Linear,
                format!(
                    "{}{}",
                    strings::LOCAL_TITLE_PREFIX,
                    strings::MASK_LINEAR_NAME
                ),
                strings::LOCAL_REMOVE_LINEAR,
            ),
            (
                MaskKind::Radial,
                format!(
                    "{}{}",
                    strings::LOCAL_TITLE_PREFIX,
                    strings::MASK_RADIAL_NAME
                ),
                strings::LOCAL_REMOVE_RADIAL,
            ),
        ] {
            s.add_mask(kind, Millis(0));
            let p = params(&s);
            cache.update(&p, &s);
            let d = cache.get(panel_id::MASKS_LOCAL).unwrap();
            assert_eq!(d.title.de.as_deref(), Some(titel.as_str()));
            assert_eq!(
                inhalt(d),
                [
                    format!("slider:{}", param::MASK_EXPOSURE),
                    format!("slider:{}", param::MASK_CONTRAST),
                    format!("slider:{}", param::MASK_SATURATION),
                    format!("slider:{}", param::MASK_TEMPERATURE),
                    format!("slider:{}", param::MASK_FEATHER),
                    format!("button:{}:{knopf}", cmd::MASK_REMOVE_SELECTED),
                ]
            );
            let v = cache.section(panel_id::MASKS_LOCAL).unwrap();
            assert!(v.shown);
            assert_eq!(v.chrome, SectionChrome::Bare);
            assert_eq!(
                v.container_test_id,
                Some(match kind {
                    MaskKind::Linear => ids::LOCAL_MASK_SECTION,
                    MaskKind::Radial => ids::RADIAL_MASK_SECTION,
                })
            );
        }
        assert_eq!(cache.describe_calls(panel_id::MASKS_LOCAL), 3);
    }

    #[test]
    fn param_defs_wertetexte() {
        let d = |id| param_def(id).unwrap();
        assert_eq!(d(param::MASK_EXPOSURE).value_text(0.5), "0.50");
        assert_eq!(d(param::MASK_CONTRAST).value_text(0.254), "25");
        assert_eq!(d(param::MASK_FEATHER).value_text(0.3), "30");
        let grad = |g: f64| g * std::f64::consts::PI / 180.0;
        let deg = |s: &str| format!("{s}{}", strings::DEGREE_SUFFIX);
        assert_eq!(d(param::STRAIGHTEN).value_text(grad(2.5)), deg("2.5"));
        assert_eq!(d(param::STRAIGHTEN).a11y_text(grad(-0.3)), deg("-0.3"));
        assert_eq!(d(param::STRAIGHTEN).value_text(0.0), deg("0"));
        let l = d(param::LENS_DISTORTION);
        assert_eq!(l.value_text(-0.7), "-70");
        assert_eq!(l.a11y_text(0.0), "0 % (keine Korrektur)");
        assert_eq!(l.a11y_text(0.004), "0 % (keine Korrektur)");
        assert_eq!(l.a11y_text(-0.7), "-70 % (Tonnenverzeichnung ausgleichen)");
        assert_eq!(l.a11y_text(0.2), "+20 % (Kissenverzeichnung ausgleichen)");
        assert_eq!(
            d(param::LENS_TCA_B).a11y_text(-0.1),
            "-10 % (Korrektur blauer Saum)"
        );
        assert_eq!(d(param::STRAIGHTEN).spec.max, MAX_STRAIGHTEN_RADIANS);
        assert_eq!(d(param::MASK_EXPOSURE).spec.step, 0.05);
        assert_eq!(d(param::MASK_EXPOSURE).spec.min, -3.0);
        for a in ASPECTS {
            assert_eq!(aspect_from_value(aspect_value(a)), a);
        }
        for k in MaskKind::ALL {
            assert_eq!(
                mask_kind_from_value(Some(mask_kind_value(Some(k)))),
                Some(k)
            );
        }
        assert_eq!(mask_kind_from_value(Some(0.0)), None);
        for k in LocalAdjKey::ALL.map(Some).into_iter().chain([None]) {
            assert_eq!(parse_mask_param(mask_param(k)), Some(k));
        }
    }

    #[test]
    fn hsl_achse_ueber_describe() {
        let mut p = params(&EditorState::new());
        p.set(param::HSL_AXIS, axis_value(HslAxisKind::Saturation));
        let d = beschreibe(panel_id::HSL, &p);
        let erwartet: Vec<String> = HslChannel::ALL
            .iter()
            .map(|c| format!("hsl.saturation.{}", c.wire_name()))
            .collect();
        // Nur die acht Regler der Achse sind Knoten, die anderen Achsen fehlen.
        assert_eq!(regler(&d), erwartet);
        // Jeder HSL-Regler traegt seinen Farbpunkt.
        for n in &d.nodes {
            if let Widget::Slider { param, swatch, .. } = &n.widget {
                let (_, c) = parse_hsl_param(param).unwrap();
                assert_eq!(*swatch, Some(HSL_SWATCH[c.index()]));
            }
        }
        // Ohne Param: Farbton.
        let d = beschreibe(panel_id::HSL, &params(&EditorState::new()));
        assert!(regler(&d).iter().all(|r| r.starts_with("hsl.hue.")));
        assert!(matches!(
            d.nodes[0].widget,
            Widget::Choice {
                style: ChoiceStyle::Segmented,
                ..
            }
        ));
    }

    #[test]
    fn describe_nur_bei_betroffenem_param() {
        let mut s = EditorState::new();
        let mut cache = PanelCache::new();
        let mut p = params(&s);
        cache.update(&p, &s);
        for id in panel_id::ALL {
            assert_eq!(cache.describe_calls(id), 1, "{id}");
        }
        cache.update(&p, &s);
        assert_eq!(cache.describe_calls(panel_id::HSL), 1, "ohne Aenderung");

        s.set_adjustment(AdjustmentKey::Exposure, 1.0, Millis(0));
        p.sync_from_state(&s);
        cache.update(&p, &s);
        assert_eq!(cache.describe_calls(panel_id::HSL), 1, "exposure");
        assert_eq!(cache.describe_calls(panel_id::LIGHT), 1, "exposure");

        p.set(param::HSL_AXIS, axis_value(HslAxisKind::Luminance));
        cache.update(&p, &s);
        assert_eq!(cache.describe_calls(panel_id::HSL), 2, "Achse");
        assert_eq!(cache.describe_calls(panel_id::LIGHT), 1, "Achse");

        s.set_process_version(ProcessVersion::V1, Millis(10));
        p.sync_from_state(&s);
        cache.update(&p, &s);
        assert_eq!(cache.describe_calls(panel_id::LIGHT), 2, "processVersion");
        assert_eq!(cache.describe_calls(panel_id::HSL), 2, "processVersion");
        assert_eq!(cache.describe_calls(panel_id::COLOR), 1);
        assert_eq!(cache.describe_calls(panel_id::CURVE), 1);
        assert!(
            regler(cache.get(panel_id::HSL).unwrap())
                .iter()
                .all(|r| r.starts_with("hsl.luminance."))
        );
    }

    #[test]
    fn pv1_hinweis_nur_bei_pv1() {
        // Alle Knoten, auch unsichtbare: ohne PV1 gibt es Hinweis und Knopf nicht.
        let sichtbar = |pv: Option<ProcessVersion>| {
            let mut s = EditorState::new();
            s.adjustments.process_version = pv;
            let d = beschreibe(panel_id::LIGHT, &params(&s));
            d.nodes
                .iter()
                .filter_map(|n| match &n.widget {
                    Widget::Label { text } => Some(text.en.clone()),
                    Widget::Button { command, .. } => Some(command.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            sichtbar(Some(ProcessVersion::V1)),
            [
                strings::PV1_NOTICE.to_owned(),
                cmd::EDIT_UPGRADE_PROCESS_VERSION.to_owned()
            ]
        );
        assert!(sichtbar(Some(ProcessVersion::V2)).is_empty());
        // `null` ist nicht 1 (Web: `processVersion === 1`).
        assert!(sichtbar(None).is_empty());
    }

    #[test]
    fn panel_check_ok() {
        let s = EditorState::new();
        let mut p = params(&s);
        for achse in HslAxisKind::ALL {
            p.set(param::HSL_AXIS, axis_value(achse));
            for x in all() {
                let d = (x.describe)(&p, &s);
                assert_eq!(d.check(), Ok(()), "{}", d.id);
            }
        }
        p.set(param::PROCESS_VERSION, 1.0);
        for x in all() {
            assert_eq!((x.describe)(&p, &s).check(), Ok(()), "{}", x.id);
        }
    }

    #[test]
    fn hsl_param_rundreise() {
        for a in HslAxisKind::ALL {
            assert_eq!(axis_from_value(axis_value(a)), a);
            for c in HslChannel::ALL {
                assert_eq!(parse_hsl_param(hsl_param(a, c)), Some((a, c)));
            }
        }
        assert_eq!(hsl_param(HslAxisKind::Hue, HslChannel::Red), "hsl.hue.red");
        assert_eq!(parse_hsl_param("hsl.hue"), None);
        assert_eq!(parse_hsl_param("exposure"), None);
        assert_eq!(axis_from_value(7.0), HslAxisKind::Hue);
    }
}
