//! Tonkurven-Editor (Spec „Tonkurve (Editor)“, `ToneCurvePanel.tsx`): das
//! `Curve`-Widget des `DeclarativePanel`, gleich fuer die eingebaute Kurve
//! und spaeter fuer Plugin-Kurven.
//!
//! - Flaeche 200×200 logische px, waagrecht zentriert, 4×4-Gitter,
//!   gestrichelte Diagonale, Linienzug aus 51 Stuetzstellen; `None` wird als
//!   Identitaet gezeichnet.
//! - Zeiger: Druck auf einen Punkt (Trefferradius 9, oberster gewinnt) faengt
//!   ihn, jede Bewegung setzt ihn (`Drag`, Drag-Proxy an), Loslassen meldet
//!   `Release`. Druck auf freie Flaeche und Loslassen darauf fuegt einen
//!   Punkt an der geklemmten Stelle ein (nicht auf die Kurve gezogen), nichts
//!   bei voller Kurve; nach einer Punkt-Geste nie. Doppelklick auf einen
//!   inneren Punkt entfernt ihn.
//! - Tasten bei Fokus ueber `curve_key`: verbrauchte Tasten verlassen die
//!   Eingabe, ←/→ an Endpunkten bleiben drin (wie im Web), der
//!   Fokus-Sperrfilter haelt alle Pfeile beim Punkt.
//! - AccessKit je Punkt: senkrechter `Slider` 0..255 mit Wertetext
//!   „Eingang X, Ausgang Y“.
//! - Fusszeile: „N Punkte (max M)“, „Punkt hinzufügen“ (Mitte der groessten
//!   Luecke auf der Kurve, fokussiert ihn), „Zurücksetzen“.

use egui::accesskit::{Action, ActionData, Orientation, Role};
use egui::{
    Align, Color32, CursorIcon, Event, EventFilter, Id, Layout, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use lumen_core::adjustments::{ToneCurve, ToneCurvePoint};
use lumen_core::editor::curve_keys::{CurveKey, CurveKeyResult, curve_key, largest_gap_midpoint};
use lumen_core::js;
use lumen_core::tone_curve::{PreparedToneCurve, evaluate_tone_curve};

use super::panels::{CurveHost, Gesture, PanelOutput};
use super::{a11y, ids};
use crate::{strings, theme};

/// Kantenlaenge der Flaeche in logischen px (`SIZE`, :23).
pub const SIZE: f32 = 200.0;
/// Radius eines Punkts (:24).
pub const POINT_RADIUS: f32 = 4.5;
/// Trefferradius eines Punkts (:25).
pub const HIT_RADIUS: f32 = 9.0;
/// Abschnitte des Linienzugs (51 Stuetzstellen, :26).
pub const SAMPLES: usize = 50;
/// Hoechstzahl der Punkte einer Plugin-Kurve (Plugin-Spec PS:774).
pub const PLUGIN_MAX_POINTS: usize = 16;

/// Zeigerfang ueber Frames.
#[derive(Clone, Copy, Debug)]
enum Fang {
    /// Druck auf Punkt `i`; `pos` = letzte Zeigerposition.
    Punkt { i: usize, pos: Pos2, moved: bool },
    /// Druck auf freie Flaeche.
    Flaeche,
}

/// Der Kurveneditor. `id` ist fest (Fokus und Zeigerfang ueber Frames).
#[derive(Clone, Copy, Debug)]
pub struct CurveEditor {
    pub max_points: usize,
    pub id: Id,
}

/// Bildschirm -> Kurve, geklemmt auf 0..1 (`clientToCurve`, :61-72).
fn to_curve(rect: Rect, p: Pos2) -> (f64, f64) {
    let cx = f64::from((p.x - rect.left()) / rect.width());
    let cy = 1.0 - f64::from((p.y - rect.top()) / rect.height());
    (
        js::max(0.0, js::min(1.0, cx)),
        js::max(0.0, js::min(1.0, cy)),
    )
}

/// Kurve -> Bildschirm.
fn to_screen(rect: Rect, x: f64, y: f64) -> Pos2 {
    pos2(
        rect.left() + x as f32 * rect.width(),
        rect.top() + (1.0 - y as f32) * rect.height(),
    )
}

/// Tonwert 0..255 (`toTonal`, :31-33).
fn tonal(v: f64) -> f64 {
    js::round(v * 255.0)
}

/// Punkt unter dem Zeiger: naechster im Trefferradius, bei Gleichstand der
/// obere (spaeter gezeichnete) wie im SVG.
fn hit(curve: &ToneCurve, rect: Rect, p: Pos2) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, q) in curve.points.iter().enumerate() {
        let d = to_screen(rect, q.x, q.y).distance(p);
        if d <= HIT_RADIUS && best.is_none_or(|(_, b)| d <= b) {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

fn curve_key_of(k: egui::Key) -> Option<CurveKey> {
    Some(match k {
        egui::Key::ArrowUp => CurveKey::Up,
        egui::Key::ArrowDown => CurveKey::Down,
        egui::Key::ArrowLeft => CurveKey::Left,
        egui::Key::ArrowRight => CurveKey::Right,
        egui::Key::Delete => CurveKey::Delete,
        egui::Key::Backspace => CurveKey::Backspace,
        _ => return None,
    })
}

/// AccessKit-Label eines Punkts (:266-272).
pub fn point_label(i: usize, n: usize) -> String {
    if i == 0 {
        strings::CURVE_POINT_BLACK.to_owned()
    } else if i + 1 == n {
        strings::CURVE_POINT_WHITE.to_owned()
    } else {
        format!("{}{i}", strings::CURVE_POINT_PREFIX)
    }
}

/// Wertetext „Eingang X, Ausgang Y“ (:276).
pub fn point_value_text(p: ToneCurvePoint) -> String {
    format!(
        "{}{}{}{}",
        strings::CURVE_VALUE_IN,
        js::fmt_number(tonal(p.x)),
        strings::CURVE_VALUE_OUT,
        js::fmt_number(tonal(p.y))
    )
}

/// Fusszeile „N Punkte (max M)“ (:308).
pub fn points_text(n: usize, max: usize) -> String {
    format!(
        "{n}{}{max}{}",
        strings::CURVE_POINTS_MID,
        strings::CURVE_POINTS_END
    )
}

/// Lokale Arbeitskopie nach einer Tastenbewegung nachfuehren (mehrere Tasten
/// in einem Frame): Endpunkte behalten x, innere bleiben 1/255 von den
/// Nachbarn (wie `set_tone_curve_point`); den echten Stand liefert der
/// naechste Frame. Liegen die Nachbarn naeher als 2/255 beieinander, ist
/// kein Platz: der Punkt bleibt unveraendert (Review r1 CORE-1; die alte
/// TS-Formel schob ihn sonst hinter den Nachfolger, die Kurve war unsortiert).
fn move_local(work: &mut ToneCurve, i: usize, x: f64, y: f64) {
    let n = work.points.len();
    if i >= n {
        return;
    }
    let nx = if i == 0 {
        0.0
    } else if i + 1 == n {
        1.0
    } else {
        let unten = work.points[i - 1].x + 1.0 / 255.0;
        let oben = work.points[i + 1].x - 1.0 / 255.0;
        if unten > oben {
            return;
        }
        js::max(unten, js::min(oben, x))
    };
    work.points[i] = ToneCurvePoint { x: nx, y };
}

impl CurveEditor {
    /// Feste Id des Punkts `i` (Fokus haengt am Index wie `pointRefs`).
    pub fn point_id(&self, i: usize) -> Id {
        self.id.with(("punkt", i))
    }

    fn focus_key(&self) -> Id {
        self.id.with("fokus")
    }

    /// Punkt `i` bekommt den Fokus, sobald er gezeichnet wird.
    fn wish_focus(&self, ui: &Ui, i: usize) {
        let pass = ui.ctx().cumulative_pass_nr();
        ui.data_mut(|d| d.insert_temp(self.focus_key(), (i, pass)));
    }

    /// Zeichnet den Editor; Aenderungen gehen ueber `host.ops()`.
    pub fn show(
        &self,
        ui: &mut Ui,
        curve: Option<&ToneCurve>,
        host: &mut CurveHost<'_>,
    ) -> PanelOutput {
        let mut out = PanelOutput::default();
        let mut work = curve.cloned().unwrap_or_else(ToneCurve::identity);
        let enabled = ui.is_enabled() && host.enabled;
        let blass = if enabled { 1.0 } else { 0.4 };

        ui.add(
            egui::Label::new(
                RichText::new(strings::CURVE_HELP)
                    .size(11.0)
                    .color(theme::STONE_400),
            )
            .wrap(),
        );
        ui.add_space(6.0);

        // Flaeche, waagrecht zentriert.
        let (_, zeile) = ui.allocate_space(vec2(ui.available_width(), SIZE));
        let rect = Rect::from_center_size(zeile.center(), vec2(SIZE, SIZE));
        // Ohne FOCUSABLE: die Flaeche ist kein Tab-Halt, nur die Punkte.
        let sense = if enabled {
            Sense::CLICK | Sense::DRAG
        } else {
            Sense::hover()
        };
        let area = ui.interact(rect, self.id, sense);
        area.widget_info(|| WidgetInfo::labeled(Role::Canvas, enabled, strings::SECTION_CURVE));
        a11y::set_test_id(ui.ctx(), area.id, ids::TONE_CURVE_SVG);

        let mut ziehen: Option<usize> = None;
        if enabled {
            ziehen = self.pointer(ui, &area, rect, &work, host, &mut out);
            self.keys(ui, &mut work, host, &mut out);
        } else {
            ui.data_mut(|d| d.remove::<Fang>(self.id));
        }

        self.paint(ui, rect, &work, ziehen, blass);
        self.points(ui, rect, &work, enabled, &mut out);
        self.footer(ui, &work, enabled, host, &mut out);
        out
    }

    /// Zeiger auf der Flaeche. Liefert den gerade gezogenen Punkt.
    fn pointer(
        &self,
        ui: &mut Ui,
        area: &egui::Response,
        rect: Rect,
        work: &ToneCurve,
        host: &mut CurveHost<'_>,
        out: &mut PanelOutput,
    ) -> Option<usize> {
        let fang: Option<Fang> = ui.data(|d| d.get_temp(self.id));
        let unten = area.is_pointer_button_down_on();
        let pos = area
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()));
        let mut ziehen = None;
        match (unten, fang, pos) {
            (true, None, Some(p)) => {
                let f = match hit(work, rect, p) {
                    Some(i) => {
                        ziehen = Some(i);
                        Fang::Punkt {
                            i,
                            pos: p,
                            moved: false,
                        }
                    }
                    None => Fang::Flaeche,
                };
                ui.data_mut(|d| d.insert_temp(self.id, f));
            }
            (true, Some(Fang::Punkt { i, pos: alt, moved }), Some(p)) => {
                let neu = p != alt;
                if neu {
                    let (x, y) = to_curve(rect, p);
                    host.ops().set_point(i, x, y, Gesture::Drag);
                    out.changed = true;
                }
                let moved = moved || neu;
                ui.data_mut(|d| d.insert_temp(self.id, Fang::Punkt { i, pos: p, moved }));
                out.drag_active = moved;
                ziehen = Some(i);
            }
            (false, Some(Fang::Punkt { i, moved, .. }), _) => {
                ui.data_mut(|d| d.remove::<Fang>(self.id));
                // Wie der Browser bei einem fokussierbaren Element bekommt der
                // Punkt den Fokus. Erst beim Loslassen und erst nach dem
                // `interact` des Punkts (`points`): sonst gaebe egui ihn sofort
                // wieder ab (Druck „neben“ dem Punkt, die Flaeche nimmt ihn).
                self.wish_focus(ui, i);
                if moved && let Some(q) = work.points.get(i) {
                    host.ops().set_point(i, q.x, q.y, Gesture::Release);
                }
            }
            (false, Some(Fang::Flaeche), p) => {
                ui.data_mut(|d| d.remove::<Fang>(self.id));
                if let Some(p) = p
                    && rect.contains(p)
                    && work.points.len() < self.max_points
                {
                    let (x, y) = to_curve(rect, p);
                    host.ops().add_point(x, y);
                    out.changed = true;
                }
            }
            _ => {}
        }
        // Doppelklick auf einen inneren Punkt entfernt ihn (:286-289). egui
        // zaehlt einen Klick bis 0,3 s nach zwei frueheren als Dreifachklick
        // (`is_double()` dann falsch); er gilt hier auch als Doppelklick.
        if (area.double_clicked() || area.triple_clicked())
            && let Some(p) = pos
            && let Some(i) = hit(work, rect, p)
            && i > 0
            && i + 1 < work.points.len()
        {
            host.ops().remove_point(i);
            out.changed = true;
        }
        // Zeiger: innere Punkte Hand, Endpunkte senkrecht.
        let ueber = ziehen.or_else(|| area.hover_pos().and_then(|p| hit(work, rect, p)));
        if let Some(i) = ueber {
            let inner = i > 0 && i + 1 < work.points.len();
            ui.ctx().set_cursor_icon(if inner {
                CursorIcon::PointingHand
            } else {
                CursorIcon::ResizeVertical
            });
        }
        ziehen
    }

    /// Tasten und AccessKit-Aktionen des fokussierten Punkts.
    fn keys(
        &self,
        ui: &mut Ui,
        work: &mut ToneCurve,
        host: &mut CurveHost<'_>,
        out: &mut PanelOutput,
    ) {
        let n = work.points.len();
        let Some(i) = (0..n).find(|&i| ui.memory(|m| m.has_focus(self.point_id(i)))) else {
            // AccessKit-Aktionen gehen auch ohne Fokus.
            self.actions(ui, work, host, out);
            return;
        };
        crate::input::note_slider_focus(ui.ctx(), self.point_id(i));
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                self.point_id(i),
                EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
        // Verbrauchte Tasten verlassen die Eingabe; das Ergebnis jeder Taste
        // haengt vom Stand nach der vorigen ab.
        let mut lokal = work.clone();
        let mut fokus = i;
        let ergebnisse = ui.input_mut(|inp| {
            let mut rs = Vec::new();
            inp.events.retain(|e| {
                let Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } = e
                else {
                    return true;
                };
                let Some(k) = curve_key_of(*key) else {
                    return true;
                };
                if !*pressed {
                    // Loslassen einer verbrauchten Taste mit verbrauchen.
                    return curve_key(&lokal, fokus, k, false) == CurveKeyResult::NotConsumed;
                }
                let r = curve_key(&lokal, fokus, k, modifiers.shift);
                match r {
                    CurveKeyResult::Move { x, y } => move_local(&mut lokal, fokus, x, y),
                    CurveKeyResult::Remove { focus } => {
                        lokal.points.remove(fokus);
                        rs.push((fokus, r));
                        fokus = focus;
                        return false;
                    }
                    CurveKeyResult::ConsumedNoop => {}
                    CurveKeyResult::NotConsumed => return true,
                }
                rs.push((fokus, r));
                false
            });
            rs
        });
        for (idx, r) in ergebnisse {
            match r {
                CurveKeyResult::Move { x, y } => {
                    host.ops().set_point(idx, x, y, Gesture::Key);
                    out.changed = true;
                }
                CurveKeyResult::Remove { focus } => {
                    host.ops().remove_point(idx);
                    out.changed = true;
                    self.wish_focus(ui, focus);
                }
                CurveKeyResult::ConsumedNoop | CurveKeyResult::NotConsumed => {}
            }
        }
        *work = lokal;
        self.actions(ui, work, host, out);
    }

    /// AccessKit-Aktionen (Screenreader): Erhoehen/Verringern wie ↑/↓, Wert
    /// setzen = Ausgang 0..255.
    fn actions(
        &self,
        ui: &mut Ui,
        work: &mut ToneCurve,
        host: &mut CurveHost<'_>,
        out: &mut PanelOutput,
    ) {
        for i in 0..work.points.len() {
            let id = self.point_id(i);
            let mut schritte: Vec<CurveKeyResult> = Vec::new();
            ui.input(|inp| {
                let mut lokal = work.clone();
                let mut schritt = |r: CurveKeyResult, lokal: &mut ToneCurve| {
                    if let CurveKeyResult::Move { x, y } = r {
                        move_local(lokal, i, x, y);
                        schritte.push(r);
                    }
                };
                for _ in inp.accesskit_action_requests(id, Action::Increment) {
                    let r = curve_key(&lokal, i, CurveKey::Up, false);
                    schritt(r, &mut lokal);
                }
                for _ in inp.accesskit_action_requests(id, Action::Decrement) {
                    let r = curve_key(&lokal, i, CurveKey::Down, false);
                    schritt(r, &mut lokal);
                }
                for req in inp.accesskit_action_requests(id, Action::SetValue) {
                    if let Some(ActionData::NumericValue(v)) = req.data
                        && let Some(p) = lokal.points.get(i).copied()
                    {
                        let y = js::max(0.0, js::min(1.0, v / 255.0));
                        schritt(CurveKeyResult::Move { x: p.x, y }, &mut lokal);
                    }
                }
            });
            for r in schritte {
                if let CurveKeyResult::Move { x, y } = r {
                    host.ops().set_point(i, x, y, Gesture::Key);
                    move_local(work, i, x, y);
                    out.changed = true;
                }
            }
        }
    }

    /// Hintergrund, Gitter, Diagonale, Linienzug.
    fn paint(&self, ui: &Ui, rect: Rect, work: &ToneCurve, ziehen: Option<usize>, blass: f32) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4, theme::STONE_900);
        let gitter = Stroke::new(0.5, theme::CURVE_GRID.gamma_multiply(blass));
        for k in 1..=3 {
            let t = k as f32 / 4.0;
            let x = rect.left() + t * rect.width();
            let y = rect.top() + t * rect.height();
            p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], gitter);
            p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], gitter);
        }
        p.extend(Shape::dashed_line(
            &[rect.left_bottom(), rect.right_top()],
            Stroke::new(0.5, theme::CURVE_DIAGONAL.gamma_multiply(blass)),
            3.0,
            3.0,
        ));
        let prepared = PreparedToneCurve::new(work);
        let linie: Vec<Pos2> = (0..=SAMPLES)
            .map(|k| {
                let x = k as f64 / SAMPLES as f64;
                to_screen(rect, x, prepared.evaluate(x))
            })
            .collect();
        p.add(Shape::line(
            linie,
            Stroke::new(1.5, theme::CURVE_LINE.gamma_multiply(blass)),
        ));
        for (i, q) in work.points.iter().enumerate() {
            let fill: Color32 = if ziehen == Some(i) {
                theme::CURVE_POINT_ACTIVE
            } else {
                theme::CURVE_LINE
            };
            p.circle(
                to_screen(rect, q.x, q.y),
                POINT_RADIUS,
                fill.gamma_multiply(blass),
                Stroke::new(1.0, theme::CURVE_POINT_EDGE),
            );
        }
        ui.painter().rect_stroke(
            rect,
            4,
            Stroke::new(1.0, theme::STONE_800),
            StrokeKind::Inside,
        );
    }

    /// Fokussierbare Punkte mit AccessKit; Fokusring.
    fn points(
        &self,
        ui: &mut Ui,
        rect: Rect,
        work: &ToneCurve,
        enabled: bool,
        out: &mut PanelOutput,
    ) {
        let n = work.points.len();
        let pass = ui.ctx().cumulative_pass_nr();
        // Fokuswunsch nach Hinzufuegen/Entfernen (`pendingFocusRef`, :93-98):
        // gilt fuer diesen und den naechsten Pass, dann verfaellt er.
        let wunsch: Option<(usize, u64)> = ui.data(|d| d.get_temp(self.focus_key()));
        if wunsch.is_some_and(|(i, p)| i >= n && p < pass) || !enabled {
            ui.data_mut(|d| d.remove::<(usize, u64)>(self.focus_key()));
        }
        let mut fokus_wunsch = wunsch.map(|(i, _)| i).filter(|_| enabled);
        for (i, q) in work.points.iter().enumerate() {
            let c = to_screen(rect, q.x, q.y);
            let id = self.point_id(i);
            // Nur fokussierbar: Klick und Ziehen nimmt die Flaeche darunter.
            let sense = if enabled {
                Sense::FOCUSABLE
            } else {
                Sense::hover()
            };
            let r = ui.interact(
                Rect::from_center_size(c, vec2(HIT_RADIUS, HIT_RADIUS) * 2.0),
                id,
                sense,
            );
            if fokus_wunsch == Some(i) {
                r.request_focus();
                fokus_wunsch = None;
                ui.data_mut(|d| d.remove::<(usize, u64)>(self.focus_key()));
            }
            out.focus_lost |= r.lost_focus();
            let label = point_label(i, n);
            let wert = tonal(q.y);
            r.widget_info(|| WidgetInfo::slider(enabled, wert, &label));
            let text = point_value_text(*q);
            ui.ctx().accesskit_node_builder(r.id, |b| {
                b.set_min_numeric_value(0.0);
                b.set_max_numeric_value(255.0);
                b.set_numeric_value_step(1.0);
                b.set_value(text);
                b.set_orientation(Orientation::Vertical);
                if enabled {
                    b.add_action(Action::SetValue);
                    b.add_action(Action::Increment);
                    b.add_action(Action::Decrement);
                }
            });
            a11y::set_test_id(ui.ctx(), r.id, &ids::tone_curve_point(i));
            if r.has_focus() {
                ui.painter_at(rect.expand(HIT_RADIUS)).circle_stroke(
                    c,
                    HIT_RADIUS,
                    theme::focus_ring(),
                );
            }
        }
    }

    /// „N Punkte (max M)“, „Punkt hinzufügen“, „Zurücksetzen“.
    fn footer(
        &self,
        ui: &mut Ui,
        work: &ToneCurve,
        enabled: bool,
        host: &mut CurveHost<'_>,
        out: &mut PanelOutput,
    ) {
        let n = work.points.len();
        let voll = n >= self.max_points;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(points_text(n, self.max_points))
                    .size(11.0)
                    .color(theme::STONE_400),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let zurueck = ui.add_enabled(
                    enabled,
                    egui::Button::new(
                        RichText::new(strings::CURVE_RESET.to_uppercase())
                            .size(10.0)
                            .color(theme::STONE_400),
                    ),
                );
                zurueck.widget_info(|| {
                    WidgetInfo::labeled(Role::Button, enabled, strings::CURVE_RESET)
                });
                a11y::set_test_id(ui.ctx(), zurueck.id, ids::TONE_CURVE_RESET);
                let hinzu = ui.add_enabled(
                    enabled && !voll,
                    egui::Button::new(
                        RichText::new(strings::CURVE_ADD_POINT)
                            .size(11.0)
                            .color(theme::STONE_400),
                    ),
                );
                a11y::set_test_id(ui.ctx(), hinzu.id, ids::TONE_CURVE_ADD_POINT);
                if hinzu.clicked() && !voll {
                    // Mitte der groessten Luecke auf der Kurve (:102-108).
                    let x = largest_gap_midpoint(work);
                    let y = evaluate_tone_curve(work, x);
                    if let Some(i) = host.ops().add_point(x, y) {
                        self.wish_focus(ui, i);
                    }
                    out.changed = true;
                }
                if zurueck.clicked() {
                    host.ops().reset();
                    out.changed = true;
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kurve(xs: &[f64]) -> ToneCurve {
        ToneCurve {
            points: xs.iter().map(|&x| ToneCurvePoint { x, y: x }).collect(),
        }
    }

    /// CORE-1 (App-Teil): enge Nachbarn, kein Platz: der Punkt bleibt, die
    /// Kurve bleibt sortiert.
    #[test]
    fn kurvenpunkt_bleibt_sortiert_bei_engen_nachbarn() {
        let mut k = kurve(&[0.0, 0.5, 0.5, 0.5, 1.0]);
        move_local(&mut k, 2, 0.9, 0.7);
        let xs: Vec<f64> = k.points.iter().map(|p| p.x).collect();
        assert_eq!(xs, [0.0, 0.5, 0.5, 0.5, 1.0]);
        assert_eq!(k.points[2].y, 0.5, "Bewegung nicht erlaubt");
        // Mit Platz: streng zwischen den Nachbarn geklemmt.
        let mut k = kurve(&[0.0, 0.4, 0.5, 0.6, 1.0]);
        move_local(&mut k, 2, 0.9, 0.7);
        assert_eq!(k.points[2].x, 0.6 - 1.0 / 255.0);
        assert_eq!(k.points[2].y, 0.7);
        assert!(k.points[2].x < k.points[3].x);
        move_local(&mut k, 2, 0.0, 0.7);
        assert_eq!(k.points[2].x, 0.4 + 1.0 / 255.0);
    }

    #[test]
    fn texte_wie_im_web() {
        assert_eq!(point_label(0, 3), strings::CURVE_POINT_BLACK);
        assert_eq!(point_label(1, 3), "Kurvenpunkt 1");
        assert_eq!(point_label(2, 3), strings::CURVE_POINT_WHITE);
        assert_eq!(
            point_value_text(ToneCurvePoint { x: 0.5, y: 0.6 }),
            "Eingang 128, Ausgang 153"
        );
        assert_eq!(points_text(3, 8), "3 Punkte (max 8)");
    }

    #[test]
    fn treffer_oberster_gewinnt() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(SIZE, SIZE));
        let c = ToneCurve {
            points: vec![
                ToneCurvePoint { x: 0.0, y: 0.0 },
                ToneCurvePoint { x: 0.5, y: 0.5 },
                ToneCurvePoint { x: 0.5, y: 0.5 },
                ToneCurvePoint { x: 1.0, y: 1.0 },
            ],
        };
        assert_eq!(hit(&c, rect, to_screen(rect, 0.5, 0.5)), Some(2));
        assert_eq!(
            hit(&c, rect, to_screen(rect, 0.0, 0.0) + vec2(8.0, 0.0)),
            Some(0)
        );
        assert_eq!(
            hit(&c, rect, to_screen(rect, 0.0, 0.0) + vec2(9.5, 0.0)),
            None
        );
        assert_eq!(to_curve(rect, pos2(0.0, 500.0)), (0.0, 0.0));
        assert_eq!(to_curve(rect, rect.center()), (0.5, 0.5));
    }
}
