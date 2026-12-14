//! Export-Dialog (Spec N8 „Dialog“, Vorbild `library/card_dialog.rs`):
//! Vorgabe, Format/Qualitaet bzw. TIFF-Kompression, Groesse, Metadaten,
//! Ziel, Hinweise (offline, Speicherkarte) und „Abbrechen“/„Exportieren“.
//! Nur Zeichnen und reine Zustandslogik; Aktionen gehen als
//! `ExportDialogAction` an die App, die den Zustand (`ExportDialog`) in
//! `logic()` aendert. Enter = Exportieren (Fokus startet dort), Esc bricht
//! ueber `builtin.escape` ab.

use std::path::{Path, PathBuf};

use egui::accesskit::Role;
use egui::{ComboBox, DragValue, Id, RichText, WidgetInfo};
use lumen_export::{ExportError, ExportOptions, Format, MetaMode, Preset, Size, Target};

use super::help::card_frame;
use super::{a11y, ids};
use crate::export_worker::{ExportJob, ExportNote};
use crate::library::states::format_count_de;
use crate::settings::{ExportFormatKind, ExportSettings};
use crate::start_state::StartHint;
use crate::{strings, theme};

/// Ziel im Dialog (der feste Ordner selbst steht in `ExportDialog::folder`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Beside,
    Folder,
}

/// Zustand des offenen Dialogs.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportDialog {
    pub opts: ExportOptions,
    /// Gewaehlte Vorgabe; jede Feldaenderung hebt sie auf (Spec).
    pub preset: Option<Preset>,
    /// Bilder des Auftrags (mit den offline-Bildern).
    pub count: usize,
    /// Davon offline (werden uebersprungen).
    pub offline: usize,
    /// Fester Ordner liegt auf einer erkannten Speicherkarte (E15).
    pub card_target: bool,
    /// Gemerkter fester Ordner (auch bei Ziel „neben dem Original“).
    pub folder: Option<PathBuf>,
    /// Gemerkte Werte fuer Formatwechsel (JPEG-Qualitaet, TIFF-Deflate)
    /// und die lange Kante (auch bei „Original“).
    pub quality: u8,
    pub deflate: bool,
    pub long_edge: u32,
    /// Fokus beim naechsten Zeichnen auf „Exportieren“.
    pub focus_confirm: bool,
}

/// Was der Dialog ausloest.
#[derive(Clone, Debug, PartialEq)]
pub enum ExportDialogAction {
    Confirm,
    Cancel,
    SetPreset(Preset),
    SetFormat(ExportFormatKind),
    SetQuality(u8),
    SetTiffDeflate(bool),
    SetSize(Size),
    SetMeta(MetaMode),
    SetTarget(TargetKind),
    PickFolder,
}

/// Folge einer Feldaktion fuer die App.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// „Fester Ordner“ ohne gemerkten Ordner: Ordnerdialog oeffnen.
    PickFolder,
}

impl ExportDialog {
    /// Dialog mit den zuletzt benutzten Werten.
    pub fn new(s: &ExportSettings, count: usize, offline: usize) -> ExportDialog {
        let opts = s.options();
        ExportDialog {
            preset: Preset::matching(&opts),
            opts,
            count,
            offline,
            card_target: false,
            folder: s.folder.clone(),
            quality: s.quality,
            deflate: s.tiff_deflate,
            long_edge: s.long_edge,
            focus_confirm: true,
        }
    }

    /// Werte fuer `settings.toml` `[export]` uebernehmen (Bestaetigen).
    pub fn store(&self, s: &mut ExportSettings) {
        s.take_options(&self.opts);
        s.quality = self.quality;
        s.tiff_deflate = self.deflate;
        s.long_edge = self.long_edge;
        s.folder = self.folder.clone();
    }

    /// „Exportieren“ moeglich: kein Kartenziel und mindestens ein Bild,
    /// das nicht offline ist.
    pub fn can_confirm(&self) -> bool {
        !self.card_target && self.count > self.offline
    }

    /// Fester Ordner gewaehlt?
    pub fn fixed(&self) -> bool {
        matches!(self.opts.target, Target::Folder(_))
    }

    /// Ordner aus dem Ordnerdialog: wird das feste Ziel.
    pub fn set_folder(&mut self, p: PathBuf) {
        self.folder = Some(p.clone());
        self.opts.target = Target::Folder(p);
    }

    /// Kartenpruefung des festen Ordners gegen die erkannten Kartenwurzeln
    /// (lexikalisch; der Export-Thread prueft zusaetzlich kanonisch).
    pub fn update_card_target(&mut self, card_roots: &[PathBuf]) {
        self.card_target = match &self.opts.target {
            Target::Folder(f) => on_card(f, card_roots),
            Target::BesideOriginal => false,
        };
    }

    /// Feldaktion anwenden (nicht `Confirm`/`Cancel`/`PickFolder`, die
    /// gehoeren der App).
    pub fn apply(&mut self, a: &ExportDialogAction) -> Effect {
        match a {
            ExportDialogAction::SetPreset(p) => {
                self.opts = p.options(self.opts.target.clone());
                self.remember();
                self.preset = Some(*p);
                return Effect::None;
            }
            ExportDialogAction::SetFormat(k) => {
                self.opts.format = match k {
                    ExportFormatKind::Jpeg => Format::Jpeg {
                        quality: self.quality,
                    },
                    ExportFormatKind::Png => Format::Png,
                    ExportFormatKind::Tiff => Format::Tiff {
                        deflate: self.deflate,
                    },
                };
            }
            ExportDialogAction::SetQuality(q) => {
                self.quality = (*q).clamp(1, 100);
                if let Format::Jpeg { quality } = &mut self.opts.format {
                    *quality = self.quality;
                }
            }
            ExportDialogAction::SetTiffDeflate(d) => {
                self.deflate = *d;
                if let Format::Tiff { deflate } = &mut self.opts.format {
                    *deflate = *d;
                }
            }
            ExportDialogAction::SetSize(s) => {
                self.opts.size = match *s {
                    Size::Original => Size::Original,
                    Size::LongEdge(n) => Size::long_edge(n),
                };
                if let Size::LongEdge(n) = self.opts.size {
                    self.long_edge = n;
                }
            }
            ExportDialogAction::SetMeta(m) => self.opts.meta = *m,
            ExportDialogAction::SetTarget(TargetKind::Beside) => {
                self.opts.target = Target::BesideOriginal;
                // Ziel gehoert nicht zur Vorgabe.
                return Effect::None;
            }
            ExportDialogAction::SetTarget(TargetKind::Folder) => {
                return match self.folder.clone() {
                    Some(f) => {
                        self.opts.target = Target::Folder(f);
                        Effect::None
                    }
                    None => Effect::PickFolder,
                };
            }
            ExportDialogAction::Confirm
            | ExportDialogAction::Cancel
            | ExportDialogAction::PickFolder => return Effect::None,
        }
        self.preset = None;
        Effect::None
    }

    /// Gemerkte Werte aus den Optionen (nach einer Vorgabe).
    fn remember(&mut self) {
        match self.opts.format {
            Format::Jpeg { quality } => self.quality = quality,
            Format::Tiff { deflate } => self.deflate = deflate,
            Format::Png => {}
        }
        if let Size::LongEdge(n) = self.opts.size {
            self.long_edge = n;
        }
    }
}

/// Liegt `dir` unter einer Kartenwurzel?
pub fn on_card(dir: &Path, card_roots: &[PathBuf]) -> bool {
    card_roots.iter().any(|r| dir.starts_with(r))
}

// ------------------------------------------------------------ Texte

/// „Exportieren — 12 Bilder“ / „Exportieren — 1 Bild“.
pub fn title_text(n: usize) -> String {
    if n == 1 {
        strings::EXPORT_TITLE_ONE.to_owned()
    } else {
        format!(
            "{}{}{}",
            strings::EXPORT_TITLE_PREFIX,
            format_count_de(n as u64),
            strings::EXPORT_TITLE_SUFFIX
        )
    }
}

/// „2 Bilder offline, werden übersprungen.“
pub fn offline_text(n: usize) -> String {
    if n == 1 {
        strings::EXPORT_OFFLINE_ONE.to_owned()
    } else {
        format!(
            "{}{}",
            format_count_de(n as u64),
            strings::EXPORT_OFFLINE_SUFFIX
        )
    }
}

fn format_label(k: ExportFormatKind) -> &'static str {
    match k {
        ExportFormatKind::Jpeg => strings::EXPORT_FORMAT_JPEG,
        ExportFormatKind::Png => strings::EXPORT_FORMAT_PNG,
        ExportFormatKind::Tiff => strings::EXPORT_FORMAT_TIFF,
    }
}

fn deflate_label(on: bool) -> &'static str {
    if on {
        strings::EXPORT_COMPRESSION_DEFLATE
    } else {
        strings::EXPORT_COMPRESSION_NONE
    }
}

/// Deutscher Grund je `ExportError` (Liste `export-errors`); technische
/// Einzelheiten in Klammern wie bei den Editor-Fehlern.
pub fn error_text(e: &ExportError) -> String {
    let mit = |grund: &str, details: &str| {
        format!(
            "{grund}{}{details}{}",
            strings::DETAILS_PREFIX,
            strings::DETAILS_SUFFIX
        )
    };
    match e {
        ExportError::Io(kind) => mit(strings::EXPORT_ERR_IO, &format!("{kind:?}")),
        ExportError::DiskFull => strings::EXPORT_ERR_DISK_FULL.to_owned(),
        ExportError::NotWritable(dir) => {
            mit(strings::EXPORT_ERR_NOT_WRITABLE, &dir.display().to_string())
        }
        ExportError::TargetMissing(dir) => mit(
            strings::EXPORT_ERR_TARGET_MISSING,
            &dir.display().to_string(),
        ),
        ExportError::Encode(d) => mit(strings::EXPORT_ERR_ENCODE, d),
        ExportError::Offline => strings::EXPORT_ERR_OFFLINE.to_owned(),
        ExportError::OnCard => strings::EXPORT_ERR_ON_CARD.to_owned(),
        ExportError::Decode(d) => mit(strings::EXPORT_ERR_DECODE, d),
        ExportError::Gpu(d) => mit(strings::EXPORT_ERR_GPU, d),
        ExportError::Cancelled => strings::EXPORT_ERR_CANCELLED.to_owned(),
        ExportError::Internal(d) => mit(strings::EXPORT_ERR_INTERNAL, d),
        ExportError::BadName(d) => mit(strings::EXPORT_ERR_BAD_NAME, d),
    }
}

/// Hinweis je exportiertem Bild (E14): Begleitdatei weicht vom Katalog ab
/// bzw. stammt aus einer neueren Version (exportiert wurde der Katalogstand),
/// oder sie ist defekt/unlesbar (exportiert wurde der Katalogstand bzw. ohne
/// Katalogzeile der Standard). Begleitdatei eines anderen Bildes: kein
/// Hinweis, der Editor ignoriert sie ebenso.
pub fn hint_text(n: &ExportNote) -> Option<&'static str> {
    match n.hint {
        StartHint::SidecarForeign | StartHint::SidecarNewer => {
            Some(strings::EXPORT_HINT_SIDECAR_NEWER)
        }
        StartHint::SidecarBroken | StartHint::SidecarUnreadable => Some(if n.catalog {
            strings::EXPORT_HINT_SIDECAR_BROKEN_CATALOG
        } else {
            strings::EXPORT_HINT_SIDECAR_BROKEN_DEFAULT
        }),
        StartHint::None | StartHint::SidecarOtherImage => None,
    }
}

/// Zeile „/pfad/DSC_0001.NEF – Grund“.
fn result_line(p: &Path, grund: &str) -> String {
    format!("{}{}{grund}", p.display(), strings::IMPORT_RESULT_SEP)
}

/// Liste `export-errors`: gescheiterte Bilder mit Grund, danach die
/// Hinweise. `true` = schliessen.
pub fn result_dialog(ctx: &egui::Context, j: &ExportJob) -> bool {
    let mut zu = false;
    let hoehe = (ctx.content_rect().height() - 220.0).max(120.0);
    let m = egui::Modal::new(Id::unique("lumen-export-result"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(640.0);
            let r = ui.scope(|ui| {
                ui.heading(RichText::new(strings::EXPORT_RESULT_TITLE).color(theme::STONE_200));
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height(hoehe)
                    .show(ui, |ui| {
                        for (p, e) in &j.failures {
                            let z = result_line(p, &error_text(e));
                            ui.label(RichText::new(z).small().color(theme::RED_300));
                        }
                        for n in &j.notes {
                            if let Some(t) = hint_text(n) {
                                let z = result_line(&n.path, t);
                                ui.label(RichText::new(z).small().color(theme::STONE_200));
                            }
                        }
                    });
                ui.add_space(12.0);
                let k = ui.button(strings::DIALOG_CLOSE);
                a11y::set_test_id(ui.ctx(), k.id, ids::EXPORT_ERRORS_CLOSE);
                zu |= k.clicked();
            });
            let t = strings::EXPORT_RESULT_TITLE;
            r.response
                .widget_info(move || WidgetInfo::labeled(Role::Dialog, true, t));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::EXPORT_ERRORS);
        });
    zu || m.should_close()
}

// ------------------------------------------------------------ Zeichnen

fn radio(ui: &mut egui::Ui, on: bool, text: &str, test_id: &str) -> bool {
    let r = ui.radio(on, text);
    a11y::set_test_id(ui.ctx(), r.id, test_id);
    r.clicked() && !on
}

fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::STONE_400));
}

/// Auswahlfeld mit Test-ID und Namen; `Some(wert)` bei Wechsel.
fn combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    test_id: &str,
    name: &'static str,
    current: T,
    options: &[(T, &'static str)],
) -> Option<T> {
    let mut out = None;
    let text = options
        .iter()
        .find(|(v, _)| *v == current)
        .map_or("", |(_, t)| *t);
    let r = ComboBox::from_id_salt(("lumen-export", test_id.to_owned()))
        .selected_text(text)
        .show_ui(ui, |ui| {
            for (v, t) in options {
                if ui.selectable_label(*v == current, *t).clicked() && *v != current {
                    out = Some(*v);
                }
            }
        });
    let id = r.response.id;
    ui.ctx().accesskit_node_builder(id, |n| n.set_label(name));
    a11y::set_test_id(ui.ctx(), id, test_id);
    out
}

/// Zahlenfeld mit Test-ID und Namen.
fn number(
    ui: &mut egui::Ui,
    value: u32,
    range: std::ops::RangeInclusive<u32>,
    test_id: &str,
    name: &'static str,
) -> Option<u32> {
    let mut v = value;
    let r = ui.add(DragValue::new(&mut v).range(range).speed(1.0));
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(name));
    a11y::set_test_id(ui.ctx(), r.id, test_id);
    (v != value).then_some(v)
}

/// Zeichnet den Dialog (modal).
pub fn show(ctx: &egui::Context, d: &ExportDialog) -> Option<ExportDialogAction> {
    let mut out = None;
    let title = title_text(d.count);
    let mut confirm_focus = false;
    egui::Modal::new(Id::unique("lumen-export-dialog"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(560.0);
            let r = ui.scope(|ui| {
                ui.heading(RichText::new(&title).color(theme::STONE_200));
                ui.add_space(8.0);
                egui::Grid::new("lumen-export-grid")
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        // Vorgabe.
                        caption(ui, strings::EXPORT_PRESET);
                        ui.horizontal(|ui| {
                            for (p, t, id) in [
                                (
                                    Preset::Web,
                                    strings::EXPORT_PRESET_WEB,
                                    ids::EXPORT_PRESET_WEB,
                                ),
                                (
                                    Preset::Full,
                                    strings::EXPORT_PRESET_FULL,
                                    ids::EXPORT_PRESET_FULL,
                                ),
                                (
                                    Preset::Tiff16,
                                    strings::EXPORT_PRESET_TIFF,
                                    ids::EXPORT_PRESET_TIFF,
                                ),
                            ] {
                                if radio(ui, d.preset == Some(p), t, id) {
                                    out = Some(ExportDialogAction::SetPreset(p));
                                }
                            }
                        });
                        ui.end_row();
                        // Format, Qualitaet bzw. Kompression.
                        caption(ui, strings::EXPORT_FORMAT);
                        ui.horizontal(|ui| {
                            let kind = ExportFormatKind::of(d.opts.format);
                            if let Some(k) = combo(
                                ui,
                                ids::EXPORT_FORMAT,
                                strings::EXPORT_FORMAT,
                                kind,
                                &[
                                    ExportFormatKind::Jpeg,
                                    ExportFormatKind::Png,
                                    ExportFormatKind::Tiff,
                                ]
                                .map(|k| (k, format_label(k))),
                            ) {
                                out = Some(ExportDialogAction::SetFormat(k));
                            }
                            match d.opts.format {
                                Format::Jpeg { quality } => {
                                    ui.add_space(12.0);
                                    caption(ui, strings::EXPORT_QUALITY);
                                    if let Some(q) = number(
                                        ui,
                                        u32::from(quality),
                                        1..=100,
                                        ids::EXPORT_QUALITY,
                                        strings::EXPORT_QUALITY,
                                    ) {
                                        let q = u8::try_from(q).unwrap_or(100);
                                        out = Some(ExportDialogAction::SetQuality(q));
                                    }
                                }
                                Format::Tiff { deflate } => {
                                    ui.add_space(12.0);
                                    caption(ui, strings::EXPORT_COMPRESSION);
                                    if let Some(v) = combo(
                                        ui,
                                        ids::EXPORT_TIFF_COMPRESSION,
                                        strings::EXPORT_COMPRESSION,
                                        deflate,
                                        &[false, true].map(|v| (v, deflate_label(v))),
                                    ) {
                                        out = Some(ExportDialogAction::SetTiffDeflate(v));
                                    }
                                }
                                Format::Png => {}
                            }
                        });
                        ui.end_row();
                        // Groesse.
                        caption(ui, strings::EXPORT_SIZE);
                        ui.horizontal(|ui| {
                            let original = d.opts.size == Size::Original;
                            if radio(
                                ui,
                                original,
                                strings::EXPORT_SIZE_ORIGINAL,
                                ids::EXPORT_SIZE_ORIGINAL,
                            ) {
                                out = Some(ExportDialogAction::SetSize(Size::Original));
                            }
                            if radio(
                                ui,
                                !original,
                                strings::EXPORT_SIZE_LONG_EDGE,
                                ids::EXPORT_SIZE_LONG_EDGE,
                            ) {
                                out =
                                    Some(ExportDialogAction::SetSize(Size::LongEdge(d.long_edge)));
                            }
                            if let Some(n) = number(
                                ui,
                                d.long_edge,
                                Size::MIN_LONG_EDGE..=Size::MAX_LONG_EDGE,
                                ids::EXPORT_WIDTH,
                                strings::EXPORT_SIZE_LONG_EDGE,
                            ) {
                                out = Some(ExportDialogAction::SetSize(Size::LongEdge(n)));
                            }
                            ui.label(RichText::new(strings::EXPORT_PX).color(theme::STONE_400));
                        });
                        ui.end_row();
                        // Metadaten.
                        caption(ui, strings::EXPORT_META);
                        ui.horizontal(|ui| {
                            for (m, t, id) in [
                                (
                                    MetaMode::CameraLens,
                                    strings::EXPORT_META_CAMERA,
                                    ids::EXPORT_META_CAMERA,
                                ),
                                (
                                    MetaMode::None,
                                    strings::EXPORT_META_NONE,
                                    ids::EXPORT_META_NONE,
                                ),
                            ] {
                                if radio(ui, d.opts.meta == m, t, id) {
                                    out = Some(ExportDialogAction::SetMeta(m));
                                }
                            }
                        });
                        ui.end_row();
                        // Ziel.
                        caption(ui, strings::EXPORT_TARGET);
                        ui.vertical(|ui| {
                            if radio(
                                ui,
                                !d.fixed(),
                                strings::EXPORT_TARGET_BESIDE,
                                ids::EXPORT_TARGET_BESIDE,
                            ) {
                                out = Some(ExportDialogAction::SetTarget(TargetKind::Beside));
                            }
                            ui.horizontal(|ui| {
                                if radio(
                                    ui,
                                    d.fixed(),
                                    strings::EXPORT_TARGET_FIXED,
                                    ids::EXPORT_TARGET_FIXED,
                                ) {
                                    out = Some(ExportDialogAction::SetTarget(TargetKind::Folder));
                                }
                                let ordner = d.folder.as_ref().map_or_else(
                                    || strings::EXPORT_TARGET_NONE.to_owned(),
                                    |f| f.display().to_string(),
                                );
                                let farbe = if d.fixed() {
                                    theme::STONE_200
                                } else {
                                    theme::STONE_500
                                };
                                let l = ui.label(RichText::new(ordner).color(farbe));
                                a11y::set_test_id(ui.ctx(), l.id, ids::EXPORT_TARGET_FOLDER);
                                let k = ui.button(strings::EXPORT_TARGET_PICK);
                                let name = strings::EXPORT_TARGET_FIXED;
                                ui.ctx().accesskit_node_builder(k.id, |n| n.set_label(name));
                                a11y::set_test_id(ui.ctx(), k.id, ids::EXPORT_TARGET_PICK);
                                if k.clicked() {
                                    out = Some(ExportDialogAction::PickFolder);
                                }
                            });
                        });
                        ui.end_row();
                    });
                if d.offline > 0 {
                    ui.add_space(8.0);
                    let l =
                        ui.label(RichText::new(offline_text(d.offline)).color(theme::STONE_400));
                    a11y::set_test_id(ui.ctx(), l.id, ids::EXPORT_OFFLINE);
                }
                if d.card_target {
                    ui.add_space(8.0);
                    let l =
                        ui.label(RichText::new(strings::EXPORT_CARD_TARGET).color(theme::RED_300));
                    a11y::set_test_id(ui.ctx(), l.id, ids::EXPORT_CARD_TARGET);
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let ab = ui.button(strings::EXPORT_CANCEL);
                    a11y::set_test_id(ui.ctx(), ab.id, ids::EXPORT_CANCEL);
                    if ab.clicked() {
                        out = Some(ExportDialogAction::Cancel);
                    }
                    let ok =
                        ui.add_enabled(d.can_confirm(), egui::Button::new(strings::EXPORT_CONFIRM));
                    a11y::set_test_id(ui.ctx(), ok.id, ids::EXPORT_CONFIRM);
                    if d.focus_confirm {
                        ok.request_focus();
                    }
                    confirm_focus = ok.has_focus();
                    if ok.clicked() {
                        out = Some(ExportDialogAction::Confirm);
                    }
                });
            });
            let t = title.clone();
            r.response
                .widget_info(move || WidgetInfo::labeled(Role::Dialog, true, t.as_str()));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::EXPORT_DIALOG);
        });
    // Enter = Exportieren: mit Fokus auf „Exportieren“ klickt egui selbst,
    // ohne Fokus im Dialog loest es hier aus (Fokus auf einem anderen Feld:
    // Enter gehoert dem Feld).
    if out.is_none()
        && d.can_confirm()
        && !confirm_focus
        && ctx.memory(|m| m.focused()).is_none()
        && ctx.input(|i| i.key_pressed(egui::Key::Enter))
    {
        out = Some(ExportDialogAction::Confirm);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog() -> ExportDialog {
        ExportDialog::new(&ExportSettings::default(), 3, 0)
    }

    #[test]
    fn standard_ist_web() {
        let d = dialog();
        assert_eq!(d.preset, Some(Preset::Web));
        assert_eq!(d.opts, Preset::Web.options(Target::BesideOriginal));
    }

    #[test]
    fn vorgabe_setzt_felder_feld_hebt_auf() {
        let mut d = dialog();
        d.apply(&ExportDialogAction::SetPreset(Preset::Tiff16));
        assert_eq!(d.opts.format, Format::Tiff { deflate: true });
        assert_eq!(d.opts.size, Size::Original);
        assert_eq!(d.preset, Some(Preset::Tiff16));
        d.apply(&ExportDialogAction::SetTiffDeflate(false));
        assert_eq!(d.preset, None);
        assert_eq!(d.opts.format, Format::Tiff { deflate: false });
        // Zurueck auf den alten Wert: Vorgabe bleibt aufgehoben.
        d.apply(&ExportDialogAction::SetTiffDeflate(true));
        assert_eq!(d.preset, None);
        // Formatwechsel behaelt die gemerkte JPEG-Qualitaet.
        d.apply(&ExportDialogAction::SetFormat(ExportFormatKind::Jpeg));
        assert_eq!(d.opts.format, Format::Jpeg { quality: 85 });
    }

    #[test]
    fn kante_geklemmt_ziel_ohne_ordner_fragt() {
        let mut d = dialog();
        d.apply(&ExportDialogAction::SetSize(Size::LongEdge(10)));
        assert_eq!(d.opts.size, Size::LongEdge(256));
        assert_eq!(
            d.apply(&ExportDialogAction::SetTarget(TargetKind::Folder)),
            Effect::PickFolder
        );
        assert!(!d.fixed());
        d.set_folder("/media/karte/x".into());
        assert!(d.fixed());
        d.update_card_target(&["/media/karte".into()]);
        assert!(d.card_target);
        assert!(!d.can_confirm());
        d.apply(&ExportDialogAction::SetTarget(TargetKind::Beside));
        d.update_card_target(&["/media/karte".into()]);
        assert!(d.can_confirm());
    }

    #[test]
    fn alle_offline_kein_export() {
        let d = ExportDialog::new(&ExportSettings::default(), 2, 2);
        assert!(!d.can_confirm());
    }

    #[test]
    fn titel_und_offline_text() {
        assert_eq!(title_text(1), strings::EXPORT_TITLE_ONE);
        assert_eq!(
            title_text(12),
            format!(
                "{}12{}",
                strings::EXPORT_TITLE_PREFIX,
                strings::EXPORT_TITLE_SUFFIX
            )
        );
        assert_eq!(
            offline_text(2),
            format!("2{}", strings::EXPORT_OFFLINE_SUFFIX)
        );
        assert_eq!(offline_text(1), strings::EXPORT_OFFLINE_ONE);
    }
}
