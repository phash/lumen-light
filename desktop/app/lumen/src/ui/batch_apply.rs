//! Batch-Apply (Spec „Batch-Apply“, Web `BatchApplyModal.tsx`): Dialog
//! `batch-apply-modal` mit Preset-Auswahl und Schritt-Checkboxen,
//! Fortschritt ab 300 ms, Fehler im Dialog; Toast `batch-toast` mit
//! „Rückgängig“ (8 s, bei Zeiger oder Fokus angehalten). Zustand in
//! [`BatchDialog`] und [`Toast`], Aktionen gehen als [`BatchDialogAction`]
//! bzw. [`ToastOutput`] an die App (Katalog-Aufrufe nur in `logic()`).

use egui::accesskit::Role;
use egui::{Align, Button, ComboBox, Id, Layout, RichText, Sense, Ui, UiBuilder, WidgetInfo};
use lumen_catalog::{ImageId, PresetBodyState, PresetId, PresetRow};
use lumen_core::profile_groups::{GroupSet, default_enabled_groups};

use super::help::card_frame;
use super::step_checkboxes::{self, StepItem};
use super::{a11y, ids};
use crate::clock::Millis;
use crate::{strings, theme};

/// Sichtdauer des Toasts (Manuel O3 = b).
pub const TOAST_MS: u64 = 8_000;
/// Ab dieser Laufzeit zeigt der Dialog `batch-progress` (Plugin-Spec).
pub const PROGRESS_AFTER_MS: u64 = 300;
/// Entprellung der Abfrage `batch_undo_status` (Ruling 18).
pub const STATUS_DEBOUNCE_MS: u64 = 100;

/// Dialogtitel „Preset auf 1 Bild anwenden“ / „Preset auf N Bilder anwenden“.
pub fn title(n: usize) -> String {
    if n == 1 {
        strings::BATCH_TITLE_ONE.to_owned()
    } else {
        format!(
            "{}{n}{}",
            strings::BATCH_TITLE_PREFIX,
            strings::BATCH_TITLE_SUFFIX
        )
    }
}

/// Text des Knopfs `batch-apply-open`: „Preset anwenden (n)“.
pub fn open_label(n: usize) -> String {
    format!(
        "{}{n}{}",
        strings::BATCH_APPLY_OPEN_PREFIX,
        strings::BATCH_APPLY_OPEN_SUFFIX
    )
}

/// Toast und Ansage nach Erfolg: „N von N angewendet“.
pub fn applied_text(applied: usize, total: usize) -> String {
    format!(
        "{applied}{}{total}{}",
        strings::BATCH_APPLIED_MIDDLE,
        strings::BATCH_APPLIED_SUFFIX
    )
}

/// Toast und Ansage nach Rueckgaengig: „Preset-Anwendung rückgängig gemacht
/// (N Bilder)“.
pub fn undone_text(n: usize) -> String {
    let suffix = if n == 1 {
        strings::BATCH_UNDONE_SUFFIX_ONE
    } else {
        strings::BATCH_UNDONE_SUFFIX
    };
    format!("{}{n}{suffix}", strings::BATCH_UNDONE_PREFIX)
}

/// Titel des Menueeintrags „Preset-Anwendung rückgängig“: „„<Preset>“ auf N
/// Bilder rückgängig machen“.
pub fn undo_title(preset: &str, n: usize) -> String {
    let suffix = if n == 1 {
        strings::BATCH_UNDO_TITLE_SUFFIX_ONE
    } else {
        strings::BATCH_UNDO_TITLE_SUFFIX
    };
    format!(
        "{}{preset}{}{n}{suffix}",
        strings::PRESET_QUOTE_OPEN,
        strings::BATCH_UNDO_TITLE_MIDDLE
    )
}

/// Zustand des offenen Dialogs.
#[derive(Clone, Debug)]
pub struct BatchDialog {
    /// Zielbilder (Auswahl beim Oeffnen; entfernte fallen heraus).
    pub ids: Vec<ImageId>,
    /// Offene Listenabfrage (`list_presets`).
    pub list_req: Option<u64>,
    /// Lesbare Presets (`PresetBodyState::Ok`), sortiert wie der Katalog;
    /// `None` bis zur Antwort.
    pub presets: Option<Vec<(PresetId, String)>>,
    pub preset: Option<PresetId>,
    pub groups: GroupSet,
    pub items: Vec<StepItem>,
    pub error: Option<String>,
    /// Laufender Auftrag (`req`, Start).
    pub running: Option<(u64, Millis)>,
    /// Fokus auf `batch-preset-select` (beim Oeffnen), bis er sitzt.
    pub focus_select: bool,
}

impl BatchDialog {
    pub fn new(ids: Vec<ImageId>, list_req: u64) -> Self {
        BatchDialog {
            ids,
            list_req: Some(list_req),
            presets: None,
            preset: None,
            groups: default_enabled_groups(),
            items: step_checkboxes::builtin_items(),
            error: None,
            running: None,
            focus_select: true,
        }
    }

    /// Liste aus dem Katalog: nur lesbare Presets sind waehlbar.
    pub fn set_rows(&mut self, rows: &[PresetRow]) {
        let ok: Vec<(PresetId, String)> = rows
            .iter()
            .filter(|r| matches!(r.body, PresetBodyState::Ok(_)))
            .map(|r| (r.id, r.name.clone()))
            .collect();
        if self
            .preset
            .is_some_and(|p| !ok.iter().any(|(id, _)| *id == p))
        {
            self.preset = None;
        }
        self.presets = Some(ok);
    }

    /// „Anwenden“ an: Preset gewaehlt, mindestens eine Gruppe, Bilder da,
    /// kein Auftrag unterwegs.
    pub fn can_confirm(&self) -> bool {
        self.preset.is_some()
            && !self.groups.is_empty()
            && !self.ids.is_empty()
            && self.running.is_none()
    }

    /// Fortschritt zeigen (Auftrag laeuft seit mindestens 300 ms).
    pub fn show_progress(&self, now: Millis) -> bool {
        self.running
            .is_some_and(|(_, t)| now.saturating_sub(t) >= PROGRESS_AFTER_MS)
    }

    fn preset_name(&self) -> Option<&str> {
        let id = self.preset?;
        self.presets
            .as_ref()?
            .iter()
            .find(|(p, _)| *p == id)
            .map(|(_, n)| n.as_str())
    }
}

/// Was der Nutzer im Dialog ausgeloest hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchDialogAction {
    Cancel,
    Confirm,
}

/// Zeichnet den Dialog. `now` fuer den Fortschritt.
pub fn show(ctx: &egui::Context, d: &mut BatchDialog, now: Millis) -> Vec<BatchDialogAction> {
    let mut out = Vec::new();
    let titel = title(d.ids.len());
    egui::Modal::new(Id::unique("lumen-batch-apply"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_width(380.0);
            let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
                ui.label(RichText::new(&titel).color(theme::STONE_200));
                ui.add_space(8.0);
                if let Some(e) = &d.error {
                    let r = ui.add(
                        egui::Label::new(RichText::new(e).small().color(theme::RED_300)).wrap(),
                    );
                    a11y::set_test_id(ui.ctx(), r.id, ids::BATCH_ERROR);
                    a11y::set_live(ui.ctx(), r.id, egui::accesskit::Live::Assertive);
                    ui.add_space(6.0);
                }
                auswahl(ui, d);
                if d.preset.is_some() {
                    ui.add_space(8.0);
                    let items = d.items.clone();
                    step_checkboxes::step_checkboxes(ui, &items, &mut d.groups);
                }
                if d.show_progress(now) {
                    ui.add_space(8.0);
                    let p = ui.add(
                        egui::ProgressBar::new(0.0)
                            .animate(true)
                            .text(strings::BATCH_PROGRESS),
                    );
                    p.widget_info(|| {
                        WidgetInfo::labeled(Role::ProgressIndicator, true, strings::BATCH_PROGRESS)
                    });
                    a11y::set_test_id(ui.ctx(), p.id, ids::BATCH_PROGRESS);
                    a11y::set_live(ui.ctx(), p.id, egui::accesskit::Live::Polite);
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let an = d.can_confirm();
                    let k = ui.add_enabled(an, Button::new(strings::BATCH_APPLY_CONFIRM));
                    a11y::set_test_id(ui.ctx(), k.id, ids::BATCH_APPLY_CONFIRM);
                    if k.clicked() && an {
                        out.push(BatchDialogAction::Confirm);
                    }
                    // Kein Abbrechen waehrend der Transaktion (Spec).
                    let frei = d.running.is_none();
                    let c = ui.add_enabled(frei, Button::new(strings::BATCH_CANCEL));
                    a11y::set_test_id(ui.ctx(), c.id, ids::BATCH_CANCEL);
                    if c.clicked() && frei {
                        out.push(BatchDialogAction::Cancel);
                    }
                });
            });
            r.response
                .widget_info(|| WidgetInfo::labeled(Role::Dialog, true, titel.clone()));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::BATCH_APPLY_MODAL);
            ui.ctx()
                .accesskit_node_builder(r.response.id, egui::accesskit::Node::set_modal);
        });
    out
}

/// Auswahlfeld `batch-preset-select` (erster Eintrag „Preset wählen …“).
fn auswahl(ui: &mut Ui, d: &mut BatchDialog) {
    let text = d
        .preset_name()
        .unwrap_or(strings::BATCH_PRESET_PLACEHOLDER)
        .to_owned();
    let presets = d.presets.clone().unwrap_or_default();
    let mut neu = None;
    let r = ComboBox::from_id_salt("lumen-batch-preset")
        .selected_text(text)
        .width(340.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(d.preset.is_none(), strings::BATCH_PRESET_PLACEHOLDER)
                .clicked()
            {
                neu = Some(None);
            }
            for (id, name) in &presets {
                if ui
                    .selectable_label(d.preset == Some(*id), name.as_str())
                    .clicked()
                {
                    neu = Some(Some(*id));
                }
            }
        });
    let id = r.response.id;
    ui.ctx()
        .accesskit_node_builder(id, |n| n.set_label(strings::BATCH_PRESET_LABEL));
    a11y::set_test_id(ui.ctx(), id, ids::BATCH_PRESET_SELECT);
    if d.focus_select {
        if r.response.has_focus() {
            d.focus_select = false;
        } else {
            ui.memory_mut(|m| m.request_focus(id));
            ui.ctx().request_repaint();
        }
    }
    if let Some(p) = neu
        && p != d.preset
    {
        d.preset = p;
        // Nach der Wahl die Standard-Gruppen (Web `StepCheckboxes`).
        d.groups = default_enabled_groups();
        d.error = None;
    }
}

/// Toast nach Anwenden bzw. Rueckgaengig (Bibliothek).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub text: String,
    /// Knopf „Rückgängig“ (`batch-toast-undo`).
    pub undo: bool,
    /// Restzeit; laeuft nur, solange weder Zeiger noch Fokus darauf liegen.
    pub remaining_ms: u64,
    /// Letzter Zeitpunkt der Abrechnung.
    pub last: Millis,
    /// Zeiger oder Fokus auf dem Toast (vom letzten Zeichnen).
    pub held: bool,
}

impl Toast {
    pub fn new(text: String, undo: bool, now: Millis) -> Self {
        Toast {
            text,
            undo,
            remaining_ms: TOAST_MS,
            last: now,
            held: false,
        }
    }

    /// Zeit abrechnen; `false` = abgelaufen.
    pub fn tick(&mut self, now: Millis) -> bool {
        let dt = now.saturating_sub(self.last);
        self.last = now;
        if !self.held {
            self.remaining_ms = self.remaining_ms.saturating_sub(dt);
        }
        self.remaining_ms > 0
    }
}

/// Was der Toast ausgeloest hat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToastOutput {
    pub undo: bool,
    /// Zeiger oder Fokus liegt darauf (haelt die Zeit an).
    pub held: bool,
}

/// Zeichnet den Toast unten mittig in `area`.
pub fn show_toast(ui: &mut Ui, area: egui::Rect, t: &Toast) -> ToastOutput {
    let mut out = ToastOutput::default();
    let pos = egui::pos2(area.center().x, area.max.y - 16.0);
    egui::Area::new(Id::unique("lumen-batch-toast"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(pos)
        .show(ui.ctx(), |ui| {
            let f = egui::Frame::new()
                .fill(theme::STONE_900)
                .stroke(egui::Stroke::new(1.0, theme::STONE_700))
                .inner_margin(egui::Margin::symmetric(12, 8));
            let r = f.show(ui, |ui| {
                ui.horizontal(|ui| {
                    let l = ui.label(RichText::new(&t.text).color(theme::STONE_200));
                    a11y::set_test_id(ui.ctx(), l.id, ids::BATCH_TOAST);
                    a11y::set_live(ui.ctx(), l.id, egui::accesskit::Live::Polite);
                    if t.undo {
                        let k = ui.button(strings::BATCH_TOAST_UNDO);
                        a11y::set_test_id(ui.ctx(), k.id, ids::BATCH_TOAST_UNDO);
                        if k.has_focus() {
                            out.held = true;
                        }
                        if k.clicked() {
                            out.undo = true;
                        }
                    }
                });
            });
            if r.response.contains_pointer() || ui.rect_contains_pointer(r.response.rect) {
                out.held = true;
            }
        });
    out
}
