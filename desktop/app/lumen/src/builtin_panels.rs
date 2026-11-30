//! Eingebaute Sektionen der Seitenleiste als `PanelDesc`-Daten (Spec
//! „Seitenleiste“, „Plugin-Nahtstellen“): Licht, Farbe, Farben (HSL),
//! Tonkurve, Ort `editor.right`. Gezeichnet werden sie vom selben
//! `DeclarativePanel` wie spaeter Plugin-Panels.
//!
//! Dynamik nur ueber `describe` (Plugin-Spec PS:791-792): `PanelCache` ruft
//! `describe` eines Panels erst wieder, wenn sich ein Param aus seinem
//! `describe_affects` geaendert hat. HSL-Achse ueber den UI-Param
//! `builtin.hsl.axis`, PV1-Hinweis ueber `processVersion`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use lumen_core::adjustments::{AdjustmentKey, HslAxisKind, HslChannel};
use lumen_core::editor::EditorState;
use lumen_core::editor::keys::cmd;
use lumen_plugin_api::LocalizedStr;
use lumen_plugin_api::ui::{ChoiceStyle, Node, PanelDesc, PanelLocation, Rgb, Widget};

use crate::strings;

/// IDs der eingebauten Panels (= Schluessel in `settings.toml` `sections`).
pub mod panel_id {
    pub const LIGHT: &str = "builtin.light";
    pub const COLOR: &str = "builtin.color";
    pub const HSL: &str = "builtin.hsl";
    pub const CURVE: &str = "builtin.curve";
    /// In Reihenfolge der Seitenleiste.
    pub const ALL: [&str; 4] = [LIGHT, COLOR, HSL, CURVE];
}

/// Param-IDs ausserhalb der Regler (Regler = Wire-Name, z. B. `exposure`).
pub mod param {
    /// Prozessversion (1 oder 2; fehlt bei `null`).
    pub const PROCESS_VERSION: &str = "processVersion";
    /// Reiner UI-Param: gewaehlte HSL-Achse (0 Farbton, 1 Saettigung, 2 Luminanz).
    pub const HSL_AXIS: &str = "builtin.hsl.axis";
    /// Tonkurve (Kurven-Widget, kein Zahlenwert).
    pub const TONE_CURVE: &str = "toneCurve";
}

/// Befehle der Panel-Knoepfe ohne Tastenkuerzel (laufen ueber den
/// Befehlsbus, `CommandBus::builtin`).
pub mod panel_cmd {
    /// „HSL zurücksetzen“.
    pub const RESET_HSL: &str = "builtin.edit.reset_hsl";
    /// Alle, in Reihenfolge der Registrierung.
    pub const ALL: [&str; 1] = [RESET_HSL];
}

/// Regler der Sektion Licht (ohne „Lichter retten“, Spec „Seitenleiste“).
pub const LIGHT_KEYS: [AdjustmentKey; 6] = [
    AdjustmentKey::Exposure,
    AdjustmentKey::Contrast,
    AdjustmentKey::Highlights,
    AdjustmentKey::Shadows,
    AdjustmentKey::Whites,
    AdjustmentKey::Blacks,
];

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
        for k in AdjustmentKey::ALL {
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
    }
}

/// Ein eingebautes Panel: feste ID, die Params, deren Aenderung `describe`
/// neu ruft, und `describe` selbst (wie das optionale Plugin-`describe`).
#[derive(Clone, Copy)]
pub struct BuiltinPanel {
    pub id: &'static str,
    pub describe_affects: &'static [&'static str],
    pub describe: fn(params: &ParamValues, state: &EditorState) -> PanelDesc,
}

/// Die vier eingebauten Panels in der Reihenfolge der Seitenleiste.
pub fn all() -> [BuiltinPanel; 4] {
    [
        BuiltinPanel {
            id: panel_id::LIGHT,
            describe_affects: &[param::PROCESS_VERSION],
            describe: describe_light,
        },
        BuiltinPanel {
            id: panel_id::COLOR,
            describe_affects: &[],
            describe: describe_color,
        },
        BuiltinPanel {
            id: panel_id::HSL,
            describe_affects: &[param::HSL_AXIS],
            describe: describe_hsl,
        },
        BuiltinPanel {
            id: panel_id::CURVE,
            describe_affects: &[],
            describe: describe_curve,
        },
    ]
}

/// Deutscher Text fuer beide Sprachfelder (die App ist in N3 nur deutsch).
fn text(s: &str) -> LocalizedStr {
    LocalizedStr {
        en: s.to_owned(),
        de: Some(s.to_owned()),
    }
}

fn node(widget: Widget, visible: bool) -> Node {
    Node {
        parent: None,
        widget,
        visible,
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

/// Licht: PV1-Hinweis mit Knopf (sichtbar genau bei `processVersion == 1`,
/// wie `EditorSidebar.tsx:229`), dann sechs Regler.
fn describe_light(p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let pv1 = p.get(param::PROCESS_VERSION) == Some(1.0);
    let mut nodes = vec![
        node(
            Widget::Label {
                text: text(strings::PV1_NOTICE),
            },
            pv1,
        ),
        node(
            Widget::Button {
                label: text(strings::PV1_UPGRADE),
                command: cmd::EDIT_UPGRADE_PROCESS_VERSION.to_owned(),
            },
            pv1,
        ),
    ];
    nodes.extend(
        LIGHT_KEYS
            .iter()
            .map(|k| node(slider(k.wire_name(), None), true)),
    );
    panel(panel_id::LIGHT, strings::SECTION_LIGHT, None, nodes)
}

fn describe_color(_p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let nodes = COLOR_KEYS
        .iter()
        .map(|k| node(slider(k.wire_name(), None), true))
        .collect();
    panel(
        panel_id::COLOR,
        strings::SECTION_COLOR,
        Some(panel_id::LIGHT),
        nodes,
    )
}

/// Farben (HSL): Achs-Umschalter, je Achse acht Regler (nur die der
/// gewaehlten sichtbar), Knopf „HSL zurücksetzen“.
fn describe_hsl(p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let achse = axis_from_value(p.get(param::HSL_AXIS).unwrap_or(0.0));
    let mut nodes = vec![node(
        Widget::Choice {
            param: param::HSL_AXIS.to_owned(),
            style: ChoiceStyle::Segmented,
        },
        true,
    )];
    for a in HslAxisKind::ALL {
        for c in HslChannel::ALL {
            nodes.push(node(
                slider(hsl_param(a, c), Some(HSL_SWATCH[c.index()])),
                a == achse,
            ));
        }
    }
    nodes.push(node(
        Widget::Button {
            label: text(strings::HSL_RESET),
            command: panel_cmd::RESET_HSL.to_owned(),
        },
        true,
    ));
    panel(
        panel_id::HSL,
        strings::SECTION_HSL,
        Some(panel_id::COLOR),
        nodes,
    )
}

fn describe_curve(_p: &ParamValues, _s: &EditorState) -> PanelDesc {
    let nodes = vec![node(
        Widget::Curve {
            param: param::TONE_CURVE.to_owned(),
        },
        true,
    )];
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
    panels: [BuiltinPanel; 4],
    entries: Vec<CacheEntry>,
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
        Self { panels, entries }
    }

    /// Bringt die Beschreibungen auf den Stand von `params`.
    pub fn update(&mut self, params: &ParamValues, state: &EditorState) {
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

    fn sichtbare_regler(d: &PanelDesc) -> Vec<String> {
        d.nodes
            .iter()
            .filter(|n| n.visible)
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
                strings::SECTION_HSL,
                strings::SECTION_CURVE
            ]
        );
        let mut vorher: Option<String> = None;
        for x in &panels {
            let d = (x.describe)(&p, &s);
            assert_eq!(d.id, x.id);
            assert_eq!(d.location, PanelLocation::EditorRight);
            assert_eq!(d.after, vorher);
            vorher = Some(d.id.clone());
            for n in &d.nodes {
                if let Some(l) = n.widget.label() {
                    for verboten in ["Detail", "Geometrie", "Objektiv", "Lichter retten"] {
                        assert!(!l.en.contains(verboten), "{verboten} in {}", d.id);
                    }
                }
                if let Widget::Slider { param, .. } = &n.widget {
                    for k in [
                        AdjustmentKey::HighlightRecovery,
                        AdjustmentKey::Sharpness,
                        AdjustmentKey::NoiseReduction,
                        AdjustmentKey::LocalContrast,
                    ] {
                        assert_ne!(param, k.wire_name(), "N5-Regler in {}", d.id);
                    }
                }
            }
        }
        assert_eq!(
            sichtbare_regler(&beschreibe(panel_id::LIGHT, &p)),
            LIGHT_KEYS.map(|k| k.wire_name().to_owned())
        );
        assert_eq!(
            sichtbare_regler(&beschreibe(panel_id::COLOR, &p)),
            COLOR_KEYS.map(|k| k.wire_name().to_owned())
        );
    }

    #[test]
    fn hsl_achse_ueber_describe() {
        let mut p = params(&EditorState::new());
        p.set(param::HSL_AXIS, axis_value(HslAxisKind::Saturation));
        let d = beschreibe(panel_id::HSL, &p);
        let sichtbar = sichtbare_regler(&d);
        let erwartet: Vec<String> = HslChannel::ALL
            .iter()
            .map(|c| format!("hsl.saturation.{}", c.wire_name()))
            .collect();
        assert_eq!(sichtbar, erwartet);
        // Alle 24 Regler sind Knoten, sichtbar nur die der Achse.
        let alle = d
            .nodes
            .iter()
            .filter(|n| matches!(n.widget, Widget::Slider { .. }))
            .count();
        assert_eq!(alle, 24);
        // Jeder HSL-Regler traegt seinen Farbpunkt.
        for n in &d.nodes {
            if let Widget::Slider { param, swatch, .. } = &n.widget {
                let (_, c) = parse_hsl_param(param).unwrap();
                assert_eq!(*swatch, Some(HSL_SWATCH[c.index()]));
            }
        }
        // Ohne Param: Farbton.
        let d = beschreibe(panel_id::HSL, &params(&EditorState::new()));
        assert!(
            sichtbare_regler(&d)
                .iter()
                .all(|r| r.starts_with("hsl.hue."))
        );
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
            sichtbare_regler(cache.get(panel_id::HSL).unwrap())
                .iter()
                .all(|r| r.starts_with("hsl.luminance."))
        );
    }

    #[test]
    fn pv1_hinweis_nur_bei_pv1() {
        let sichtbar = |pv: Option<ProcessVersion>| {
            let mut s = EditorState::new();
            s.adjustments.process_version = pv;
            let d = beschreibe(panel_id::LIGHT, &params(&s));
            d.nodes
                .iter()
                .filter(|n| n.visible)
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
