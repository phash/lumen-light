//! Preset-Dialog im Editor (Spec „Presets im Editor (Dialog)“, Web
//! `PresetDialog.tsx`): Liste aus dem Katalog, je Zeile Anwenden, YAML und
//! zweistufiges Loeschen; Anwenden-Panel mit Schritt-Checkboxen; Speichern
//! und Ueberschreiben; YAML-Import (Fuss) und -Export (je Zeile, Task 13). Zustand in [`PresetDialog`], Aktionen gehen als
//! [`PresetAction`] an die App (Katalog-Aufrufe, Editor-Zustand).
//! N9 Task 14: Zeile auswaehlen; fuer ein ausgewaehltes eigenes, lesbares
//! und noch nicht veroeffentlichtes Preset „Im Marketplace veröffentlichen…“
//! (Formular in `marketplace::publish`), sonst „Veröffentlicht am …“;
//! Loeschen eines veroeffentlichten Presets warnt (M7.3).

use egui::accesskit::Role;
use egui::{
    Align, Button, Id, Key, Label, Layout, RichText, ScrollArea, Sense, TextEdit, Ui, UiBuilder,
    WidgetInfo,
};
use lumen_catalog::{PresetBodyState, PresetId, PresetOrigin, PresetRow};
use lumen_core::profile_groups::{GroupSet, default_enabled_groups};

use super::help::card_frame;
use super::step_checkboxes::{self, StepItem};
use super::{a11y, ids};
use crate::{strings, theme};

/// Hoechstlaenge des Namens (Web `maxLength={80}`).
pub const NAME_MAX_CHARS: usize = 80;

/// Feste Hoehe einer Listenzeile samt Trennlinie (Zeilen werden darauf
/// aufgefuellt): die Liste ist `Zeilen x ROW_STEP` hoch und steht damit im
/// ersten Frame nach der Antwort fest (keine wandernden Knoepfe).
pub const ROW_STEP: f32 = 44.0;

/// Hoehe der Liste: auf den Inhalt geschrumpft, hoechstens Fenster − 300
/// (mindestens 160, Web `max-h-[80vh]`).
pub fn list_height(rows: usize, window_h: f32) -> f32 {
    let max = (window_h - 300.0).max(160.0);
    (rows.max(1) as f32 * ROW_STEP).min(max)
}

/// Wohin der Fokus im naechsten Frame soll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// Beim Oeffnen: `preset-close`.
    Close,
    /// Nach dem Loeschen: `preset-dialog-title` (Web).
    Title,
    /// Loesch-Bestaetigung bekommt den Fokus.
    DeleteConfirm(PresetId),
    /// Nach „Abbrechen“ der Bestaetigung zurueck auf „Löschen“.
    Delete(PresetId),
    /// Anwenden-Panel: erste Checkbox.
    ApplyFirst,
}

/// Zustand des offenen Dialogs.
#[derive(Clone, Debug)]
pub struct PresetDialog {
    /// Offene Listenabfrage (`list_presets`).
    pub list_req: Option<u64>,
    /// `None` bis zur ersten Antwort („Lädt …“).
    pub rows: Option<Vec<PresetRow>>,
    pub error: Option<String>,
    /// Anwenden-Panel: Preset und angehakte Gruppen.
    pub apply: Option<(PresetId, GroupSet)>,
    /// Zeile mit offener Loesch-Bestaetigung.
    pub confirm_delete: Option<PresetId>,
    /// Inhalt von `preset-save-name`.
    pub name: String,
    /// Offener Schreibauftrag (Speichern, Ueberschreiben, Loeschen,
    /// YAML-Import).
    pub busy: Option<u64>,
    pub focus: Option<Focus>,
    /// Schritt-Checkboxen (eingebaute Gruppen).
    pub items: Vec<StepItem>,
    /// Zeilenzahl fuer die Listenhoehe; bleibt beim Neuladen stehen.
    pub list_rows: usize,
    /// Die Listenabfrage scheiterte (kein „Keine Presets gespeichert.“).
    pub list_failed: bool,
    /// Laufende Nummer (App), ordnet Antworten und Aktionen zu.
    pub serial: u64,
    /// N9 Task 14: ausgewaehlte Zeile (Veroeffentlichen, M7.4).
    pub selected: Option<PresetId>,
    /// Nach dem Laden zur Auswahl scrollen (M7.4).
    pub scroll_to_selected: bool,
    /// Offenes Formular „Veröffentlichen“.
    pub publish: Option<crate::marketplace::publish::PublishForm>,
    /// `Publish` gesendet: Formular nicht mehr schliessbar (App setzt es).
    pub publish_locked: bool,
}

impl PresetDialog {
    /// Frisch geoeffnet: Liste angefragt (`req`), Fokus auf „Schließen“.
    pub fn new(list_req: u64) -> Self {
        PresetDialog {
            list_req: Some(list_req),
            rows: None,
            error: None,
            apply: None,
            confirm_delete: None,
            name: String::new(),
            busy: None,
            focus: Some(Focus::Close),
            items: step_checkboxes::builtin_items(),
            list_rows: 1,
            list_failed: false,
            serial: 0,
            selected: None,
            scroll_to_selected: false,
            publish: None,
            publish_locked: false,
        }
    }

    /// Eigenes (oder YAML-), lesbares Preset ohne Server-ID: darf
    /// veroeffentlicht werden (M7.3: kein zweites Mal, keine Marketplace-
    /// Kopie, nichts Beschaedigtes).
    pub fn publishable(row: &PresetRow) -> bool {
        matches!(row.origin, PresetOrigin::Own | PresetOrigin::Yaml)
            && matches!(row.body, PresetBodyState::Ok(_))
            && row.remote.is_none()
    }

    /// Zeile auswaehlen; ein offenes Formular geht zu (vor dem Senden; den
    /// Auftrag verwirft die App, `tick_publish`).
    pub fn select(&mut self, id: PresetId) {
        if self.publish_locked {
            return;
        }
        self.selected = Some(id);
        self.publish = None;
    }

    /// Eigene veroeffentlichte Fassung: `publishedAt` (ms UTC).
    pub fn published_at(row: &PresetRow) -> Option<i64> {
        if !matches!(row.origin, PresetOrigin::Own | PresetOrigin::Yaml) {
            return None;
        }
        row.remote.as_ref().and_then(|r| r.published_at_ms)
    }

    /// Esc-Stufe „Panel“: Anwenden-Panel, Formular oder Loesch-Bestaetigung
    /// offen.
    pub fn panel_open(&self) -> bool {
        self.apply.is_some() || self.confirm_delete.is_some() || self.publish.is_some()
    }

    /// Schliesst Panel bzw. Bestaetigung (Esc); `true`, wenn etwas offen war.
    pub fn close_panel(&mut self) -> bool {
        // Nach dem Senden laesst sich das Formular nicht schliessen (Esc
        // verbraucht, nichts geht zu).
        if self.publish.is_some() {
            if !self.publish_locked {
                self.publish = None;
            }
            return true;
        }
        if self.apply.take().is_some() {
            return true;
        }
        if let Some(id) = self.confirm_delete.take() {
            self.focus = Some(Focus::Delete(id));
            return true;
        }
        false
    }

    /// Anwenden-Panel fuer `id` oeffnen (Gruppen auf Standard, Web
    /// `onPickApply`); nur fuer lesbare Presets.
    pub fn pick_apply(&mut self, id: PresetId) {
        if self
            .row(id)
            .is_some_and(|r| matches!(r.body, PresetBodyState::Ok(_)))
        {
            self.error = None;
            self.confirm_delete = None;
            self.apply = Some((id, default_enabled_groups()));
            self.focus = Some(Focus::ApplyFirst);
        }
    }

    pub fn row(&self, id: PresetId) -> Option<&PresetRow> {
        self.rows.as_ref()?.iter().find(|r| r.id == id)
    }

    /// Neue Liste; ihre Laenge bestimmt die Hoehe.
    pub fn set_rows(&mut self, rows: Vec<PresetRow>) {
        self.list_rows = rows.len();
        self.list_failed = false;
        self.rows = Some(rows);
    }
}

/// Was der Nutzer im Dialog ausgeloest hat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetAction {
    Close,
    ApplyConfirm,
    Export(PresetId),
    Import,
    ConfirmDelete(PresetId),
    Save,
    Update,
    /// N9 Task 14: Formular „Veröffentlichen“ fuer die Auswahl oeffnen.
    OpenPublish(PresetId),
}

/// „„X“ <Suffix>“.
fn quoted(name: &str, suffix: &str) -> String {
    format!("{}{name}{suffix}", strings::PRESET_QUOTE_OPEN)
}

/// „1 Maske“ bzw. „N Masken“, leer ohne Masken.
pub fn masks_text(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some(strings::PRESET_ONE_MASK.to_owned()),
        n => Some(format!("{n}{}", strings::PRESET_MASKS_SUFFIX)),
    }
}

/// „TT.MM.JJJJ“ (UTC) aus ms.
pub fn date_ms(ms: i64) -> String {
    let tage = ms.div_euclid(86_400_000);
    // Tage seit 1970-01-01 -> Datum (Howard Hinnant, `civil_from_days`).
    let z = tage + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{d:02}.{m:02}.{y:04}")
}

/// Fokus fuer `r` anfordern, solange `want` gilt; erledigt, sobald er sitzt.
fn fokus(ui: &Ui, r: &egui::Response, want: bool, d_focus: &mut Option<Focus>) {
    if !want {
        return;
    }
    if r.has_focus() {
        *d_focus = None;
    } else {
        ui.memory_mut(|m| m.request_focus(r.id));
        ui.ctx().request_repaint();
    }
}

/// Knopf mit eigenem AccessKit-Namen und Test-ID.
fn knopf(
    ui: &mut Ui,
    enabled: bool,
    text: &str,
    name: Option<&str>,
    test_id: &str,
) -> egui::Response {
    let r = ui.add_enabled(enabled, Button::new(text));
    if let Some(n) = name {
        let n = n.to_owned();
        r.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, n.clone()));
    }
    a11y::set_test_id(ui.ctx(), r.id, test_id);
    r
}

/// Zeichnet den Dialog (und darueber das Anwenden-Panel); `loaded` ist das
/// geladene Preset der Editor-Sitzung. Ohne `editable` (Vorschau, HE,
/// Fehler) sind Anwenden, Speichern und Ueberschreiben aus, mit Hinweis.
pub fn show(
    ctx: &egui::Context,
    d: &mut PresetDialog,
    loaded: Option<PresetId>,
    editable: bool,
) -> Vec<PresetAction> {
    let mut out = Vec::new();
    let liste_h = list_height(d.list_rows, ctx.content_rect().height());
    egui::Modal::new(Id::unique("lumen-preset-dialog"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_width(440.0);
            let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
                kopf(ui, d, &mut out);
                ui.add_space(8.0);
                liste(ui, d, loaded, liste_h, editable, &mut out);
                ui.add_space(8.0);
                fuss(ui, d, loaded, editable, &mut out);
            });
            r.response
                .widget_info(|| WidgetInfo::labeled(Role::Dialog, true, strings::PRESETS_TITLE));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::PRESET_DIALOG);
            ui.ctx()
                .accesskit_node_builder(r.response.id, egui::accesskit::Node::set_modal);
        });
    if d.apply.is_some() {
        panel(ctx, d, editable, &mut out);
    }
    out
}

fn kopf(ui: &mut Ui, d: &mut PresetDialog, out: &mut Vec<PresetAction>) {
    ui.horizontal(|ui| {
        let t = ui.add(
            Label::new(
                RichText::new(strings::PRESETS_TITLE)
                    .heading()
                    .color(theme::STONE_200),
            )
            .sense(Sense::focusable_noninteractive()),
        );
        t.widget_info(|| WidgetInfo::labeled(Role::Label, true, strings::PRESETS_TITLE));
        a11y::set_test_id(ui.ctx(), t.id, ids::PRESET_DIALOG_TITLE);
        let want = d.focus == Some(Focus::Title);
        fokus(ui, &t, want, &mut d.focus);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let c = knopf(
                ui,
                true,
                strings::DIALOG_CLOSE,
                Some(strings::PRESET_CLOSE),
                ids::PRESET_CLOSE,
            );
            let want = d.focus == Some(Focus::Close);
            fokus(ui, &c, want, &mut d.focus);
            if c.clicked() {
                out.push(PresetAction::Close);
            }
        });
    });
}

fn liste(
    ui: &mut Ui,
    d: &mut PresetDialog,
    loaded: Option<PresetId>,
    hoehe: f32,
    editable: bool,
    out: &mut Vec<PresetAction>,
) {
    // Hoehe aus Zeilenzahl x `ROW_STEP` (beim Laden die alte), damit der
    // Dialog nicht ueber mehrere Frames waechst und Knoepfe wandern.
    ScrollArea::vertical()
        .max_height(hoehe)
        // Auch die Mindesthoehe fest: sonst waechst die Liste im Modal ueber
        // mehrere Frames (verfuegbare Hoehe = Groesse des Vorframes).
        .min_scrolled_height(hoehe)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let Some(rows) = d.rows.clone() else {
                let r = ui.label(
                    RichText::new(strings::PRESET_LOADING)
                        .italics()
                        .color(theme::STONE_400),
                );
                a11y::set_test_id(ui.ctx(), r.id, ids::PRESET_LOADING);
                a11y::set_live(ui.ctx(), r.id, egui::accesskit::Live::Polite);
                return;
            };
            if rows.is_empty() && !d.list_failed {
                ui.label(
                    RichText::new(strings::PRESET_EMPTY)
                        .italics()
                        .color(theme::STONE_400),
                );
            }
            let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
                for p in &rows {
                    let oben = ui.cursor().top();
                    zeile(ui, d, p, loaded == Some(p.id), editable, out);
                    ui.separator();
                    let rest = ROW_STEP - (ui.cursor().top() - oben);
                    if rest > 0.0 {
                        ui.add_space(rest);
                    }
                }
            });
            r.response
                .widget_info(|| WidgetInfo::labeled(Role::List, true, strings::PRESETS_TITLE));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::PRESET_LIST);
        });
}

fn zeile(
    ui: &mut Ui,
    d: &mut PresetDialog,
    p: &PresetRow,
    geladen: bool,
    editable: bool,
    out: &mut Vec<PresetAction>,
) {
    let busy = d.busy.is_some();
    let ok = matches!(p.body, PresetBodyState::Ok(_));
    let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                let farbe = if geladen {
                    theme::AMBER_200
                } else {
                    theme::STONE_200
                };
                let gewaehlt = d.selected == Some(p.id);
                let w = ui.add(Button::selectable(
                    gewaehlt,
                    RichText::new(&p.name).color(farbe),
                ));
                let name = p.name.clone();
                w.widget_info(|| WidgetInfo::selected(Role::Button, true, gewaehlt, name.clone()));
                a11y::set_test_id(ui.ctx(), w.id, &ids::preset_select(p.id));
                if w.clicked() && !gewaehlt {
                    d.select(p.id);
                }
                if gewaehlt && d.scroll_to_selected {
                    w.scroll_to_me(Some(Align::Center));
                    d.scroll_to_selected = false;
                }
                let unter = match &p.body {
                    PresetBodyState::Ok(b) => masks_text(b.masks.len()),
                    PresetBodyState::Damaged(_) => Some(strings::PRESET_DAMAGED.to_owned()),
                    PresetBodyState::Newer(_) => Some(strings::PRESET_NEWER.to_owned()),
                };
                if let Some(t) = unter {
                    ui.label(RichText::new(t).small().color(theme::STONE_400));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if d.confirm_delete == Some(p.id) {
                    let c = knopf(
                        ui,
                        true,
                        strings::PRESET_CANCEL,
                        None,
                        &ids::preset_delete_cancel(p.id),
                    );
                    if c.clicked() {
                        d.confirm_delete = None;
                        d.focus = Some(Focus::Delete(p.id));
                    }
                    let name = quoted(&p.name, strings::PRESET_DELETE_CONFIRM_SUFFIX);
                    let k = knopf(
                        ui,
                        !busy,
                        strings::PRESET_DELETE,
                        Some(&name),
                        &ids::preset_delete_confirm(p.id),
                    );
                    let want = d.focus == Some(Focus::DeleteConfirm(p.id));
                    fokus(ui, &k, want, &mut d.focus);
                    if k.clicked() {
                        out.push(PresetAction::ConfirmDelete(p.id));
                    }
                    ui.label(RichText::new(strings::PRESET_DELETE_ASK).color(theme::STONE_200));
                } else {
                    let name = quoted(&p.name, strings::PRESET_DELETE_NAME_SUFFIX);
                    let k = knopf(
                        ui,
                        !busy,
                        strings::PRESET_DELETE,
                        Some(&name),
                        &ids::preset_delete(p.id),
                    );
                    let want = d.focus == Some(Focus::Delete(p.id));
                    fokus(ui, &k, want, &mut d.focus);
                    if k.clicked() {
                        d.error = None;
                        d.apply = None;
                        d.confirm_delete = Some(p.id);
                        d.focus = Some(Focus::DeleteConfirm(p.id));
                    }
                }
                // YAML-Export geht immer, auch fuer beschaedigte Zeilen
                // (Rohdaten, Spec „Datenmodell“).
                let y = knopf(
                    ui,
                    true,
                    strings::PRESET_EXPORT,
                    None,
                    &ids::preset_export(p.id),
                );
                if y.clicked() {
                    out.push(PresetAction::Export(p.id));
                }
                let a = knopf(
                    ui,
                    ok && !busy && editable,
                    strings::PRESET_APPLY,
                    None,
                    &ids::preset_apply(p.id),
                );
                if a.clicked() {
                    d.pick_apply(p.id);
                }
            });
        });
    });
    // M7.3: Loeschen nimmt die veroeffentlichte Fassung nicht mit.
    if d.confirm_delete == Some(p.id) && PresetDialog::published_at(p).is_some() {
        let w = ui.add(
            Label::new(
                RichText::new(strings::PRESET_DELETE_PUBLIC_WARNING)
                    .small()
                    .color(theme::AMBER_300),
            )
            .wrap(),
        );
        a11y::set_test_id(ui.ctx(), w.id, &ids::preset_delete_public_warning(p.id));
        a11y::set_live(ui.ctx(), w.id, egui::accesskit::Live::Polite);
    }
    r.response
        .widget_info(|| WidgetInfo::labeled(Role::ListItem, true, p.name.clone()));
    a11y::set_test_id(ui.ctx(), r.response.id, &ids::preset_item(p.id));
    // `data-loaded` des Web: AccessKit-Zustand `selected`.
    ui.ctx()
        .accesskit_node_builder(r.response.id, |n| n.set_selected(geladen));
}

fn fuss(
    ui: &mut Ui,
    d: &mut PresetDialog,
    loaded: Option<PresetId>,
    editable: bool,
    out: &mut Vec<PresetAction>,
) {
    let busy = d.busy.is_some();
    if !editable {
        ui.add(
            Label::new(
                RichText::new(strings::PRESET_NOT_EDITABLE)
                    .small()
                    .color(theme::STONE_400),
            )
            .wrap(),
        );
    }
    if let Some(e) = &d.error {
        let r = ui.add(Label::new(RichText::new(e).small().color(theme::RED_300)).wrap());
        a11y::set_test_id(ui.ctx(), r.id, ids::PRESET_ERROR);
        a11y::set_live(ui.ctx(), r.id, egui::accesskit::Live::Assertive);
    }
    if let Some(p) = d.selected.and_then(|id| d.row(id)).cloned() {
        ui.horizontal(|ui| {
            let n = ui.label(
                RichText::new(quoted(&p.name, strings::QUOTE_CLOSE)).color(theme::STONE_200),
            );
            a11y::set_test_id(ui.ctx(), n.id, ids::PRESET_SELECTED_NAME);
            if let Some(ms) = PresetDialog::published_at(&p) {
                let t = format!("{}{}", strings::PRESET_PUBLISHED_AT_PREFIX, date_ms(ms));
                let r = ui.label(RichText::new(t).small().color(theme::STONE_400));
                a11y::set_test_id(ui.ctx(), r.id, ids::PRESET_PUBLISHED_AT);
            } else if PresetDialog::publishable(&p) {
                let k = knopf(
                    ui,
                    d.publish.is_none(),
                    strings::PRESET_PUBLISH_OPEN,
                    None,
                    ids::PRESET_PUBLISH_OPEN,
                );
                if k.clicked() {
                    out.push(PresetAction::OpenPublish(p.id));
                }
            }
        });
    }
    if let Some(p) = loaded.and_then(|id| d.row(id)) {
        let text = quoted(&p.name, strings::PRESET_UPDATE_SUFFIX);
        let u = knopf(ui, !busy && editable, &text, None, ids::PRESET_UPDATE);
        if u.clicked() {
            out.push(PresetAction::Update);
        }
    }
    // YAML-Import legt ein Preset an: ein Schreibauftrag zur Zeit.
    let i = knopf(
        ui,
        !busy,
        strings::PRESET_IMPORT,
        None,
        ids::PRESET_IMPORT_INPUT,
    );
    if i.clicked() {
        out.push(PresetAction::Import);
    }
    ui.horizontal(|ui| {
        let feld = ui.add(
            TextEdit::singleline(&mut d.name)
                .char_limit(NAME_MAX_CHARS)
                .hint_text(strings::PRESET_SAVE_NAME)
                .desired_width(300.0),
        );
        a11y::set_test_id(ui.ctx(), feld.id, ids::PRESET_SAVE_NAME);
        // Enter im Feld speichert (Web `onKeyDown`), auch bei leerem Namen
        // (dann Fehlertext).
        if feld.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !busy && editable {
            out.push(PresetAction::Save);
        }
        let s = knopf(
            ui,
            // Trim-Menge wie Web `!name.trim()` (U+FEFF zaehlt, Review R1).
            !busy && editable && !lumen_core::js::trim(&d.name).is_empty(),
            strings::PRESET_SAVE,
            None,
            ids::PRESET_SAVE_CONFIRM,
        );
        if s.clicked() {
            out.push(PresetAction::Save);
        }
    });
}

/// Anwenden-Panel (eigenes Modal ueber dem Dialog, Web `ApplyStepPanel`).
fn panel(ctx: &egui::Context, d: &mut PresetDialog, editable: bool, out: &mut Vec<PresetAction>) {
    let Some((id, _)) = d.apply.clone() else {
        return;
    };
    let name = d.row(id).map(|r| r.name.clone()).unwrap_or_default();
    let titel = quoted(&name, strings::PRESET_APPLY_TITLE_SUFFIX);
    let mut abbrechen = false;
    egui::Modal::new(Id::unique("lumen-preset-apply"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_width(320.0);
            let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
                let t = ui.label(RichText::new(&titel).color(theme::STONE_200));
                a11y::set_test_id(ui.ctx(), t.id, ids::APPLY_STEP_TITLE);
                ui.add_space(6.0);
                let want = d.focus == Some(Focus::ApplyFirst);
                let items = d.items.clone();
                if let Some((_, groups)) = d.apply.as_mut() {
                    let (_, erste) =
                        step_checkboxes::step_checkboxes_with_focus(ui, &items, groups, want);
                    if erste {
                        d.focus = None;
                    }
                }
                ui.add_space(6.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let leer = !editable || d.apply.as_ref().is_none_or(|(_, g)| g.is_empty());
                    let k = knopf(ui, !leer, strings::PRESET_APPLY, None, ids::APPLY_CONFIRM);
                    if k.clicked() && !leer {
                        out.push(PresetAction::ApplyConfirm);
                    }
                    let c = knopf(ui, true, strings::PRESET_CANCEL, None, ids::APPLY_CANCEL);
                    if c.clicked() {
                        abbrechen = true;
                    }
                });
            });
            r.response
                .widget_info(|| WidgetInfo::labeled(Role::Dialog, true, titel.clone()));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::APPLY_STEP_PANEL);
            ui.ctx()
                .accesskit_node_builder(r.response.id, egui::accesskit::Node::set_modal);
        });
    if abbrechen {
        d.apply = None;
    }
}
