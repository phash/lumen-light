//! `DeclarativePanel`: zeichnet ein `PanelDesc` (Plugin-Spec „Panels mit
//! Reglern“, Spec „Plugin-Nahtstellen“). Eingebaute Sektionen und spaeter
//! Plugin-Panels laufen durch denselben Code; Werte, Aenderungen und Befehle
//! gehen ueber den `PanelHost`.
//!
//! Gezeichnet werden die Widgets der eingebauten Sektionen: `Section`,
//! `Slider`, `Button`, `Label`, `Choice{Segmented}`, `Choice{Combo}` (N4,
//! egui `ComboBox`), `Separator` und `Curve` (der Kurveneditor aus
//! `curve.rs`). Alle anderen sind nur hinter einem `debug_assert` gesperrt
//! und werden als nichts gezeichnet.

use std::borrow::Cow;

use egui::accesskit::Role;
use egui::{Id, Response, RichText, Sense, Ui, vec2};
use lumen_core::adjustments::{TONE_CURVE_MAX_POINTS, ToneCurve};
use lumen_core::editor::slider_keys::SliderSpec;
use lumen_plugin_api::LocalizedStr;
use lumen_plugin_api::ui::{ChoiceStyle, Node, PanelDesc, Widget};

use super::curve::{CurveEditor, PLUGIN_MAX_POINTS};
use super::ids::ParamIds;
use super::slider::{LumenSlider, SliderArgs};
use super::{a11y, ids};
use crate::theme;

/// Art einer Aenderung (Spec „Aktionen wie im Web“): `Drag`/`Release`
/// steuern den Drag-Proxy; `Press`, `Drag` und `DoubleClick` rufen `set`
/// auch mit unveraendertem Wert (jede nimmt den Snapshot wie im Web).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Press,
    Drag,
    /// Zeiger losgelassen: nur Drag-Proxy aus, der Wert bleibt.
    Release,
    DoubleClick,
    Key,
}

/// Eine Option eines `Choice`-Widgets.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: f64,
    pub label: &'static str,
    pub test_id: String,
}

/// Was ein Param zum Zeichnen braucht.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamView {
    pub value: f64,
    pub spec: SliderSpec,
    pub default: f64,
    pub enabled: bool,
    /// Formatierter Wert (Anzeige und AccessKit-Wertetext).
    pub value_text: String,
    /// AccessKit-Wertetext, wenn er von der Anzeige abweicht (Objektiv:
    /// `lensValueText`).
    pub a11y_value: Option<String>,
    /// Optionen eines `Choice`-Params.
    pub choices: Option<Vec<Choice>>,
    /// Beschriftung (Reglername, AccessKit-Label).
    pub label: Cow<'static, str>,
    pub tooltip: Option<Cow<'static, str>>,
}

impl ParamView {
    /// Unbekannter Param: deaktiviert, ohne Beschriftung.
    pub fn unknown() -> Self {
        ParamView {
            value: 0.0,
            spec: SliderSpec::HSL,
            default: 0.0,
            enabled: false,
            value_text: String::new(),
            a11y_value: None,
            choices: None,
            label: Cow::Borrowed(""),
            tooltip: None,
        }
    }

    /// Weicht der Wert vom Standard ab (`is_at_default`, 1e-4)?
    pub fn changed(&self) -> bool {
        (self.value - self.default).abs() >= 1e-4
    }
}

/// Aenderungen an einer Kurve (`CurveEditor`). `set_point` mit
/// `Gesture::Release` beendet nur das Ziehen (Drag-Proxy aus), der Punkt
/// bleibt.
pub trait CurveOps {
    fn set_point(&mut self, i: usize, x: f64, y: f64, g: Gesture);
    fn add_point(&mut self, x: f64, y: f64) -> Option<usize>;
    fn remove_point(&mut self, i: usize);
    fn reset(&mut self);
}

impl<T: CurveOps + ?Sized> CurveOps for &mut T {
    fn set_point(&mut self, i: usize, x: f64, y: f64, g: Gesture) {
        (**self).set_point(i, x, y, g);
    }
    fn add_point(&mut self, x: f64, y: f64) -> Option<usize> {
        (**self).add_point(x, y)
    }
    fn remove_point(&mut self, i: usize) {
        (**self).remove_point(i);
    }
    fn reset(&mut self) {
        (**self).reset();
    }
}

/// Kurve plus ihre Aenderungen fuer das `Curve`-Widget.
pub struct CurveHost<'a> {
    pub curve: Option<&'a ToneCurve>,
    pub enabled: bool,
    ops: Box<dyn CurveOps + 'a>,
}

impl<'a> CurveHost<'a> {
    pub fn new(curve: Option<&'a ToneCurve>, enabled: bool, ops: &'a mut dyn CurveOps) -> Self {
        Self::with_ops(curve, enabled, ops)
    }

    /// Wie `new`, aber die Aenderungen gehoeren dem Wirt (ein Wirt, der die
    /// Kurve aus einem Feld und die Aenderungen aus anderen Feldern leiht).
    pub fn with_ops(curve: Option<&'a ToneCurve>, enabled: bool, ops: impl CurveOps + 'a) -> Self {
        Self {
            curve,
            enabled,
            ops: Box::new(ops),
        }
    }

    pub fn ops(&mut self) -> &mut dyn CurveOps {
        self.ops.as_mut()
    }
}

/// Wirt eines Panels: liefert Werte, nimmt Aenderungen, fuehrt Befehle aus
/// (`run` geht ueber `CommandBus::dispatch`).
pub trait PanelHost {
    fn value(&self, param: &str) -> ParamView;
    fn set(&mut self, param: &str, v: f64, gesture: Gesture);
    fn run(&mut self, command: &str);
    fn curve(&mut self) -> Option<CurveHost<'_>>;

    /// Test-IDs eines Reglers. Standard: aus der Param-ID; ein Wirt, dessen
    /// IDs vom Zustand abhaengen (lokale Regler nach Maskenart),
    /// ueberschreibt das.
    fn param_ids(&self, param: &str) -> ParamIds {
        ids::param_ids(param)
    }

    /// Befehlsknopf bedienbar (Standard: ja). Der Wirt sperrt z. B. „Auto“
    /// (Begradigen), solange dessen Readback laeuft.
    fn command_enabled(&self, _command: &str) -> bool {
        true
    }

    /// Test-ID eines Befehlsknopfs (Standard: aus der Befehls-ID).
    fn command_test_id(&self, command: &str) -> Option<&'static str> {
        ids::command_test_id(command)
    }
}

/// Ergebnis eines Panels in diesem Frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelOutput {
    /// Ein Wert wurde gesetzt (ohne `Release`).
    pub changed: bool,
    /// Ein Regler oder Kurvenpunkt wird gerade gezogen.
    pub drag_active: bool,
    /// Ein Regler oder Kurvenpunkt hat den Tastaturfokus verloren.
    pub focus_lost: bool,
}

impl PanelOutput {
    pub fn merge(&mut self, o: PanelOutput) {
        self.changed |= o.changed;
        self.drag_active |= o.drag_active;
        self.focus_lost |= o.focus_lost;
    }
}

/// Angezeigter Text (deutsch, sonst englisch).
pub fn localized(l: &LocalizedStr) -> &str {
    l.de.as_deref().unwrap_or(&l.en)
}

/// Kopfzeile einer Sektion: Titel und Dreieck, ganze Breite klickbar,
/// fokussierbar. AccessKit: Knopf mit `expanded`.
pub fn section_header(
    ui: &mut Ui,
    id: Id,
    title: &str,
    open: bool,
    test_id: Option<&str>,
) -> Response {
    let hoehe = 28.0;
    // Feste Id statt der Position: Fokus bleibt, wenn Sektionen darueber
    // auf- oder zugehen.
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), hoehe));
    let r = ui.interact(rect, id, Sense::click());
    let farbe = if ui.is_enabled() {
        theme::STONE_200
    } else {
        theme::STONE_500
    };
    let p = ui.painter();
    if r.hovered() {
        p.rect_filled(rect, 2, theme::STONE_800);
    }
    // Dreieck: offen nach unten, zu nach rechts.
    let c = egui::pos2(rect.left() + 8.0, rect.center().y);
    let pts = if open {
        vec![
            c + vec2(-4.0, -2.0),
            c + vec2(4.0, -2.0),
            c + vec2(0.0, 3.0),
        ]
    } else {
        vec![
            c + vec2(-2.0, -4.0),
            c + vec2(3.0, 0.0),
            c + vec2(-2.0, 4.0),
        ]
    };
    p.add(egui::Shape::convex_polygon(pts, farbe, egui::Stroke::NONE));
    let galley = ui.painter().layout_no_wrap(
        title.to_uppercase(),
        egui::FontId::proportional(11.0),
        farbe,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        farbe,
    );
    if r.has_focus() {
        ui.painter()
            .rect_stroke(rect, 2, theme::focus_ring(), egui::StrokeKind::Inside);
    }
    let enabled = ui.is_enabled();
    r.widget_info(|| egui::WidgetInfo::labeled(Role::Button, enabled, title));
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_expanded(open));
    if let Some(t) = test_id {
        a11y::set_test_id(ui.ctx(), r.id, t);
    }
    r
}

/// Zeichnet `PanelDesc`-Knoten (ohne Panel-Titel; den zeichnet die
/// Seitenleiste als Sektionskopf).
pub struct DeclarativePanel;

impl DeclarativePanel {
    pub fn show(ui: &mut Ui, desc: &PanelDesc, host: &mut dyn PanelHost) -> PanelOutput {
        let mut out = PanelOutput::default();
        children(ui, desc, host, None, &mut out);
        out
    }
}

/// Zeichnet die Kinder von `parent` (Wurzelknoten bei `None`) in Reihenfolge.
fn children(
    ui: &mut Ui,
    desc: &PanelDesc,
    host: &mut dyn PanelHost,
    parent: Option<u32>,
    out: &mut PanelOutput,
) {
    for (i, n) in desc.nodes.iter().enumerate() {
        if n.parent != parent || !n.visible {
            continue;
        }
        ui.add_enabled_ui(n.enabled, |ui| node(ui, desc, host, i, n, out));
    }
}

fn node(
    ui: &mut Ui,
    desc: &PanelDesc,
    host: &mut dyn PanelHost,
    i: usize,
    n: &Node,
    out: &mut PanelOutput,
) {
    match &n.widget {
        Widget::Slider { param, swatch, .. } => {
            let view = host.value(param);
            let pids = host.param_ids(param);
            let r = LumenSlider::show(
                ui,
                &SliderArgs {
                    id: Id::unique(("lumen-param", param.as_str())),
                    view: &view,
                    swatch: *swatch,
                    ids: &pids,
                },
            );
            for (v, g) in r.gestures {
                host.set(param, v, g);
                out.changed |= g != Gesture::Release;
            }
            out.drag_active |= r.dragging;
            out.focus_lost |= r.lost_focus;
        }
        Widget::Button { label, command } => {
            let bedienbar = host.command_enabled(command);
            let knopf = ui
                .add_enabled_ui(bedienbar, |ui| {
                    ui.add_sized(
                        vec2(ui.available_width(), 24.0),
                        egui::Button::new(RichText::new(localized(label)).size(11.0)),
                    )
                })
                .inner;
            if let Some(name) = ids::command_a11y_label(command) {
                let an = ui.is_enabled() && bedienbar;
                knopf.widget_info(|| egui::WidgetInfo::labeled(Role::Button, an, name));
            }
            if let Some(t) = host.command_test_id(command) {
                a11y::set_test_id(ui.ctx(), knopf.id, t);
            }
            if knopf.clicked() {
                host.run(command);
            }
        }
        Widget::Label { text } => {
            let l = ui.add(
                egui::Label::new(
                    RichText::new(localized(text))
                        .color(theme::AMBER)
                        .size(11.0),
                )
                .wrap(),
            );
            if let Some(t) = ids::label_test_id(&desc.id) {
                a11y::set_test_id(ui.ctx(), l.id, t);
            }
        }
        Widget::Choice {
            param,
            style: ChoiceStyle::Segmented,
        } => segmented(ui, param, host, out),
        Widget::Choice {
            param,
            style: ChoiceStyle::Combo,
        } => combo(ui, param, host, out),
        Widget::Separator => {
            ui.separator();
        }
        Widget::Section {
            title,
            collapsible,
            collapsed,
        } => {
            let id = Id::unique(("lumen-panel-section", desc.id.as_str(), i));
            let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(!*collapsed);
            if *collapsible {
                if section_header(ui, id, localized(title), open, None).clicked() {
                    open = !open;
                    ui.data_mut(|d| d.insert_temp(id, open));
                }
            } else {
                open = true;
                ui.label(RichText::new(localized(title).to_uppercase()).size(11.0));
            }
            if open {
                ui.indent(id, |ui| children(ui, desc, host, Some(i as u32), out));
            }
        }
        Widget::Curve { param } => {
            if let Some(mut ch) = host.curve() {
                // Eingebaute Kurve 8 Punkte, Plugin-Kurven bis 16 (PS:774).
                let max_points = if desc.id.starts_with("builtin.") {
                    TONE_CURVE_MAX_POINTS
                } else {
                    PLUGIN_MAX_POINTS
                };
                let editor = CurveEditor {
                    max_points,
                    id: Id::unique(("lumen-curve", desc.id.as_str(), param.as_str())),
                };
                let curve = ch.curve;
                out.merge(editor.show(ui, curve, &mut ch));
            }
        }
        Widget::Stepper { .. } | Widget::Checkbox { .. } | Widget::Color { .. } => {
            // Eingebaute Panels nutzen sie nie; Plugin-Panels (N11) zeichnen
            // sie bis dahin als nichts.
            debug_assert!(
                !desc.id.starts_with("builtin."),
                "widget {} kommt mit den Plugins",
                n.widget.kind()
            );
        }
    }
}

/// Segmentierter Umschalter (HSL-Achse): gleich breite Knoepfe, der
/// gewaehlte bernsteinfarben; AccessKit `Tab` mit `selected`.
fn segmented(ui: &mut Ui, param: &str, host: &mut dyn PanelHost, out: &mut PanelOutput) {
    let view = host.value(param);
    let Some(choices) = view.choices.as_ref().filter(|c| !c.is_empty()) else {
        return;
    };
    let abstand = 4.0;
    let breite =
        (ui.available_width() - abstand * (choices.len() - 1) as f32) / choices.len() as f32;
    let mut gewaehlt = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = abstand;
        for c in choices {
            let an = c.value == view.value;
            let text = RichText::new(c.label.to_uppercase())
                .size(10.0)
                .color(if an { theme::AMBER } else { theme::STONE_400 });
            let mut b = egui::Button::new(text).selected(an);
            if an {
                b = b.fill(theme::AMBER.gamma_multiply(0.12));
            }
            let r = ui.add_enabled(view.enabled, b.min_size(vec2(breite, 22.0)));
            let enabled = view.enabled;
            r.widget_info(|| egui::WidgetInfo::labeled(Role::Tab, enabled, c.label));
            ui.ctx()
                .accesskit_node_builder(r.id, |n| n.set_selected(an));
            a11y::set_test_id(ui.ctx(), r.id, &c.test_id);
            if r.clicked() {
                gewaehlt = Some(c.value);
            }
        }
    });
    if let Some(v) = gewaehlt {
        host.set(param, v, Gesture::Press);
        out.changed = true;
    }
}

/// Auswahlfeld (Seitenverhaeltnis): Beschriftung darueber, egui `ComboBox`
/// mit den Optionen; AccessKit `ComboBox` mit Beschriftung und gewaehltem
/// Text als Wert.
fn combo(ui: &mut Ui, param: &str, host: &mut dyn PanelHost, out: &mut PanelOutput) {
    let view = host.value(param);
    let Some(choices) = view.choices.as_ref().filter(|c| !c.is_empty()) else {
        return;
    };
    ui.label(
        RichText::new(view.label.to_uppercase())
            .size(11.0)
            .color(theme::STONE_400),
    );
    let gewaehlt_text = choices
        .iter()
        .find(|c| c.value == view.value)
        .map_or("", |c| c.label);
    let mut gewaehlt = None;
    let r = ui
        .add_enabled_ui(view.enabled, |ui| {
            egui::ComboBox::from_id_salt(("lumen-combo", param))
                .width(ui.available_width())
                .selected_text(RichText::new(gewaehlt_text).size(12.0))
                .show_ui(ui, |ui| {
                    for c in choices {
                        let an = c.value == view.value;
                        let o = ui.selectable_label(an, c.label);
                        a11y::set_test_id(ui.ctx(), o.id, &c.test_id);
                        if o.clicked() {
                            gewaehlt = Some(c.value);
                        }
                    }
                })
                .response
        })
        .inner;
    let name = view.label.to_string();
    let wert = gewaehlt_text.to_owned();
    ui.ctx().accesskit_node_builder(r.id, |n| {
        n.set_label(name);
        n.set_value(wert);
    });
    if let Some(t) = host.param_ids(param).slider {
        a11y::set_test_id(ui.ctx(), r.id, &t);
    }
    if let Some(v) = gewaehlt.filter(|v| *v != view.value) {
        host.set(param, v, Gesture::Press);
        out.changed = true;
    }
}
