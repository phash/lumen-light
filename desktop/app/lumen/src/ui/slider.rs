//! `LumenSlider` (Spec „Regler (Licht, Farbe)“, `Slider.tsx`): eigener Regler
//! statt `egui::Slider`.
//!
//! - Kopfzeile: Name in Grossbuchstaben links, Wert rechts, bernsteinfarben
//!   ausserhalb des Standards. HSL-Zeilen (mit Farbpunkt): Punkt, Name, Spur,
//!   Wert mit Vorzeichen in einer Zeile (`HslPanel.tsx:101-127`).
//! - Spur 1 px mit Strich am Standard, Fuellung vom Standard zum Wert, runder
//!   Griff.
//! - Zeiger: Druecken springt und faengt, jede Bewegung meldet `Drag`,
//!   Loslassen `Release`, Doppelklick den Standard. Jede Geste meldet ihren
//!   Wert auch unveraendert (Snapshot wie im Web).
//! - Tasten bei Fokus ueber `slider_key`, verbraucht; Fokus-Sperrfilter fuer
//!   alle Pfeile.
//! - AccessKit `Slider` mit Zahl, Bereich, Schritt und Wertetext.

use egui::accesskit::{Action, ActionData, Orientation, Role};
use egui::{
    Align, Align2, CursorIcon, Event, EventFilter, FontId, Id, Layout, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use lumen_core::editor::slider_keys::{SliderKey, slider_from_pointer, slider_key};
use lumen_core::js;
use lumen_plugin_api::ui::Rgb;

use super::a11y;
use super::ids::ParamIds;
use super::panels::{Gesture, ParamView};
use crate::theme;

/// Hoehe der Spur (Trefferflaeche).
pub const TRACK_HEIGHT: f32 = 20.0;
/// Breite des Namens in HSL-Zeilen (`HslPanel.tsx` `72px`).
pub const ROW_LABEL_WIDTH: f32 = 72.0;
/// Breite des Werts in HSL-Zeilen (`36px`).
pub const ROW_VALUE_WIDTH: f32 = 36.0;
/// Radius des Griffs.
pub const THUMB_RADIUS: f32 = 5.0;

/// Eingaben eines Reglers.
pub struct SliderArgs<'a> {
    /// Feste Id (Fokus und Zeigerfang ueber Frames).
    pub id: Id,
    pub view: &'a ParamView,
    /// Farbpunkt: Zeilen-Layout wie die HSL-Regler.
    pub swatch: Option<Rgb>,
    pub ids: &'a ParamIds,
}

/// Was der Regler in diesem Frame gemeldet hat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SliderOutput {
    /// Gesten mit ihrem Wert, in Reihenfolge.
    pub gestures: Vec<(f64, Gesture)>,
    /// Der Zeiger zieht (nach mindestens einer Bewegung).
    pub dragging: bool,
    pub focused: bool,
    pub lost_focus: bool,
}

/// Zeigerfang ueber Frames: letzte x-Position, schon bewegt.
#[derive(Clone, Copy, Debug)]
struct Fang {
    x: f32,
    moved: bool,
}

/// HSL-Wertanzeige (`HslPanel.tsx` `formatPct`): „+23“, „0“, „-23“.
pub fn signed_percent(v: f64) -> String {
    let n = js::round(v * 100.0);
    if n > 0.0 {
        format!("+{}", js::fmt_number(n))
    } else {
        js::fmt_number(n)
    }
}

fn slider_key_of(k: egui::Key) -> Option<SliderKey> {
    Some(match k {
        egui::Key::ArrowLeft => SliderKey::Left,
        egui::Key::ArrowRight => SliderKey::Right,
        egui::Key::ArrowUp => SliderKey::Up,
        egui::Key::ArrowDown => SliderKey::Down,
        egui::Key::PageUp => SliderKey::PageUp,
        egui::Key::PageDown => SliderKey::PageDown,
        egui::Key::Home => SliderKey::Home,
        egui::Key::End => SliderKey::End,
        egui::Key::Enter => SliderKey::Enter,
        egui::Key::Delete => SliderKey::Delete,
        _ => return None,
    })
}

fn rgb(c: Rgb) -> egui::Color32 {
    egui::Color32::from_rgb(c.0[0], c.0[1], c.0[2])
}

pub struct LumenSlider;

impl LumenSlider {
    pub fn show(ui: &mut Ui, a: &SliderArgs<'_>) -> SliderOutput {
        match a.swatch {
            Some(s) => row(ui, a, s),
            None => stacked(ui, a),
        }
    }
}

/// Kopfzeile ueber der Spur (Licht, Farbe).
fn stacked(ui: &mut Ui, a: &SliderArgs<'_>) -> SliderOutput {
    let view = a.view;
    let wert_farbe = if view.changed() {
        theme::AMBER
    } else {
        theme::STONE_400
    };
    ui.horizontal(|ui| {
        let name = ui.label(
            RichText::new(view.label.to_uppercase())
                .size(11.0)
                .color(theme::STONE_400),
        );
        if let Some(t) = &view.tooltip {
            name.on_hover_text(t.as_ref());
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let w = ui.label(RichText::new(&view.value_text).size(12.0).color(wert_farbe));
            if let Some(t) = &a.ids.value {
                a11y::set_test_id(ui.ctx(), w.id, t);
            }
        });
    });
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), TRACK_HEIGHT));
    let out = track(ui, a, rect);
    ui.add_space(4.0);
    out
}

/// Eine Zeile: Farbpunkt, Name, Spur, Wert (HSL).
fn row(ui: &mut Ui, a: &SliderArgs<'_>, swatch: Rgb) -> SliderOutput {
    let view = a.view;
    ui.horizontal(|ui| {
        if let Some(t) = &a.ids.row {
            a11y::set_test_id(ui.ctx(), ui.unique_id(), t);
            a11y::set_group(ui.ctx(), ui.unique_id(), &view.label);
        }
        let blass = if ui.is_enabled() && view.enabled {
            1.0
        } else {
            0.4
        };
        let (_, punkt) = ui.allocate_space(vec2(14.0, TRACK_HEIGHT));
        ui.painter()
            .circle_filled(punkt.center(), 6.0, rgb(swatch).gamma_multiply(blass));
        let (_, name) = ui.allocate_space(vec2(ROW_LABEL_WIDTH, TRACK_HEIGHT));
        ui.painter().text(
            name.left_center(),
            Align2::LEFT_CENTER,
            view.label.as_ref(),
            FontId::proportional(11.0),
            theme::STONE_200.gamma_multiply(blass),
        );
        let abstand = ui.spacing().item_spacing.x;
        let breite = (ui.available_width() - ROW_VALUE_WIDTH - abstand).max(24.0);
        let (_, spur) = ui.allocate_space(vec2(breite, TRACK_HEIGHT));
        let out = track(ui, a, spur);
        let (_, wert) = ui.allocate_space(vec2(ROW_VALUE_WIDTH, TRACK_HEIGHT));
        ui.painter().text(
            wert.right_center(),
            Align2::RIGHT_CENTER,
            &view.value_text,
            FontId::proportional(11.0),
            theme::STONE_400.gamma_multiply(blass),
        );
        out
    })
    .inner
}

/// Spur mit Zeiger, Tasten, AccessKit und Zeichnung.
fn track(ui: &mut Ui, a: &SliderArgs<'_>, rect: Rect) -> SliderOutput {
    let view = a.view;
    let spec = view.spec;
    let enabled = ui.is_enabled() && view.enabled;
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let r = ui.interact(rect, a.id, sense);
    let mut out = SliderOutput {
        focused: r.has_focus(),
        lost_focus: r.lost_focus(),
        ..Default::default()
    };
    let t_von = |x: f32| {
        if rect.width() > 0.0 {
            f64::from((x - rect.left()) / rect.width())
        } else {
            0.5
        }
    };

    if enabled {
        // Zeiger: Druck faengt, Bewegung zieht, Loslassen gibt frei.
        let fang: Option<Fang> = ui.data(|d| d.get_temp(a.id));
        let unten = r.is_pointer_button_down_on();
        let pos = r
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.interact_pos()));
        match (unten, fang, pos) {
            (true, None, Some(p)) => {
                out.gestures
                    .push((slider_from_pointer(&spec, t_von(p.x)), Gesture::Press));
                ui.data_mut(|d| {
                    d.insert_temp(
                        a.id,
                        Fang {
                            x: p.x,
                            moved: false,
                        },
                    )
                });
            }
            (true, Some(f), Some(p)) => {
                let moved = f.moved || p.x != f.x;
                if p.x != f.x {
                    out.gestures
                        .push((slider_from_pointer(&spec, t_von(p.x)), Gesture::Drag));
                }
                ui.data_mut(|d| d.insert_temp(a.id, Fang { x: p.x, moved }));
                out.dragging = moved;
            }
            (false, Some(_), _) => {
                out.gestures.push((view.value, Gesture::Release));
                ui.data_mut(|d| d.remove::<Fang>(a.id));
            }
            _ => {}
        }
        if r.double_clicked() {
            out.gestures.push((spec.default, Gesture::DoubleClick));
        }
        if r.hovered() || unten {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }

        // Tasten bei Fokus: Pfeile sperren den Fokuswechsel, die Taste wird
        // verbraucht (keine globalen Kuerzel, kein Blaettern).
        let mut v = view.value;
        if r.has_focus() {
            crate::input::note_slider_focus(ui.ctx(), a.id);
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    a.id,
                    EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let tasten = ui.input_mut(|i| {
                let mut ks = Vec::new();
                i.events.retain(|e| match e {
                    Event::Key {
                        key,
                        pressed,
                        modifiers,
                        ..
                    } => match slider_key_of(*key) {
                        Some(k) => {
                            if *pressed {
                                ks.push((k, modifiers.shift));
                            }
                            false
                        }
                        None => true,
                    },
                    _ => true,
                });
                ks
            });
            for (k, shift) in tasten {
                v = slider_key(&spec, v, k, shift);
                out.gestures.push((v, Gesture::Key));
            }
        }

        // AccessKit-Aktionen (Screenreader): wie Pfeiltasten bzw. Wert setzen.
        let aktionen: Vec<f64> = ui.input(|i| {
            let mut neu = Vec::new();
            let mut w = v;
            for _ in 0..i.accesskit_action_requests(a.id, Action::Increment).count() {
                w = slider_key(&spec, w, SliderKey::Right, false);
                neu.push(w);
            }
            for _ in 0..i.accesskit_action_requests(a.id, Action::Decrement).count() {
                w = slider_key(&spec, w, SliderKey::Left, false);
                neu.push(w);
            }
            for req in i.accesskit_action_requests(a.id, Action::SetValue) {
                if let Some(ActionData::NumericValue(x)) = req.data {
                    let t = (x - spec.min) / (spec.max - spec.min);
                    w = slider_from_pointer(&spec, t);
                    neu.push(w);
                }
            }
            neu
        });
        for w in aktionen {
            out.gestures.push((w, Gesture::Key));
        }
    }

    // AccessKit.
    let label = view.label.as_ref();
    r.widget_info(|| WidgetInfo::slider(enabled, view.value, label));
    ui.ctx().accesskit_node_builder(r.id, |n| {
        n.set_min_numeric_value(spec.min);
        n.set_max_numeric_value(spec.max);
        n.set_numeric_value_step(spec.step);
        n.set_value(
            view.a11y_value
                .clone()
                .unwrap_or_else(|| view.value_text.clone()),
        );
        n.set_orientation(Orientation::Horizontal);
        if let Some(t) = &view.tooltip {
            n.set_description(t.to_string());
        }
        if enabled {
            n.add_action(Action::SetValue);
            n.add_action(Action::Increment);
            n.add_action(Action::Decrement);
        }
    });
    if let Some(t) = &a.ids.slider {
        a11y::set_test_id(ui.ctx(), r.id, t);
    }

    // Zeichnen.
    let blass = if enabled { 1.0 } else { 0.4 };
    let spanne = spec.max - spec.min;
    let anteil = |w: f64| {
        let t = if spanne > 0.0 {
            (w - spec.min) / spanne
        } else {
            0.0
        };
        rect.left() + rect.width() * t.clamp(0.0, 1.0) as f32
    };
    let cy = rect.center().y;
    let xd = anteil(view.default);
    let xv = anteil(view.value);
    let p = ui.painter();
    p.line_segment(
        [pos2(rect.left(), cy), pos2(rect.right(), cy)],
        Stroke::new(1.0, theme::STONE_700.gamma_multiply(blass)),
    );
    p.line_segment(
        [pos2(xd, cy - 4.0), pos2(xd, cy + 4.0)],
        Stroke::new(1.0, theme::STONE_500.gamma_multiply(blass)),
    );
    if (xv - xd).abs() > 0.0 {
        p.line_segment(
            [pos2(xd.min(xv), cy), pos2(xd.max(xv), cy)],
            Stroke::new(2.0, theme::AMBER.gamma_multiply(0.7 * blass)),
        );
    }
    let griff = pos2(xv, cy);
    p.circle(
        griff,
        THUMB_RADIUS,
        theme::STONE_200.gamma_multiply(blass),
        Stroke::new(1.0, theme::STONE_950),
    );
    if r.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            3,
            theme::focus_ring(),
            StrokeKind::Outside,
        );
    }
    if let Some(t) = &a.ids.thumb {
        let griff_rect = Rect::from_center_size(griff, vec2(THUMB_RADIUS, THUMB_RADIUS) * 2.0);
        let g = ui.interact(griff_rect, a.id.with("thumb"), Sense::hover());
        let name = view.label.to_string();
        ui.ctx().accesskit_node_builder(g.id, |n| {
            n.set_role(Role::GenericContainer);
            n.set_label(name);
        });
        a11y::set_test_id(ui.ctx(), g.id, t);
    }
    if let Some(t) = &view.tooltip {
        r.on_hover_text(t.as_ref());
    }
    out
}
