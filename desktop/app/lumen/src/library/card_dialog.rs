//! Kamera-Import in der App (Spec N6 „Kamera-Import“, Plan Task 17): Banner
//! `card-detected`, Dialog `card-import-dialog` (Gruppen je Aufnahmetag,
//! Auswahl, Platzpruefung, Zielwahl) und die Texte dazu. Nur Zeichnen und
//! reine Funktionen; Aktionen gehen als `CardAction` an die App, die den
//! Zustand (`CardDialog`) in `logic()` aendert.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use egui::accesskit::{Role, Toggled};
use egui::{Id, RichText, ScrollArea, WidgetInfo};
use lumen_catalog::{CardGroup, CardInfo, CardScanResult, JobId, JobSummary};

use super::import_ui;
use super::states::format_count_de;
use crate::ui::help::card_frame;
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Aufnahmetag (Jahr, Monat, Tag).
pub type Day = (i32, u8, u8);

const GB: u64 = 1_000_000_000;
/// Reserve ueber der Auswahl, die am Ziel frei bleiben muss.
pub const SPACE_RESERVE: u64 = GB;

/// Freier Platz am Ziel aus Sicht des Dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreeSpace {
    /// Antwort auf `free_space` steht aus (Text grau, Importieren aus).
    Pending,
    /// `None` = nicht ermittelbar (Importieren erlaubt).
    Known(Option<u64>),
}

/// Zustand des offenen Dialogs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardDialog {
    pub card: CardInfo,
    pub target: PathBuf,
    /// Laufender Scan.
    pub scan_job: Option<JobId>,
    /// Fortschritt des Scans (fertig, gesamt).
    pub progress: Option<(u64, u64)>,
    pub scan: Option<CardScanResult>,
    pub selected: BTreeSet<Day>,
    pub free: FreeSpace,
    /// Kennung der ausstehenden `free_space`-Anfrage.
    pub free_req: Option<u64>,
    /// Ziel liegt auf einer Karte (die App prueft kanonisch gegen alle
    /// erkannten Karten, A47): Hinweis, Importieren aus.
    pub target_on_card: bool,
    /// Zielordner nicht anlegbar (`set_photo_root` scheiterte): Text im
    /// Dialog, Importieren aus bis zum naechsten Ziel.
    pub target_error: Option<String>,
}

impl CardDialog {
    pub fn new(card: CardInfo, target: PathBuf, scan_job: JobId) -> Self {
        CardDialog {
            card,
            target,
            scan_job: Some(scan_job),
            progress: None,
            scan: None,
            selected: BTreeSet::new(),
            free: FreeSpace::Pending,
            free_req: None,
            target_on_card: false,
            target_error: None,
        }
    }

    /// Scan-Ergebnis: „vermutlich schon da“ abgewaehlt, der Rest gewaehlt.
    pub fn take_scan(&mut self, r: CardScanResult) {
        self.selected = r
            .groups
            .iter()
            .filter(|g| !g.likely_present)
            .map(|g| g.date)
            .collect();
        if self.free_req.is_none() {
            self.free = FreeSpace::Known(r.free_at_target);
        }
        self.progress = None;
        self.scan = Some(r);
    }

    /// Neues Ziel: Platz bis zur Antwort auf `req` unbekannt.
    pub fn set_target(&mut self, target: PathBuf, req: u64) {
        self.target = target;
        self.target_on_card = false;
        self.target_error = None;
        self.free = FreeSpace::Pending;
        self.free_req = Some(req);
    }

    /// Gewaehltes Ziel liegt auf einer Karte: zeigen, aber nichts
    /// erfragen und nicht importieren (A47).
    pub fn reject_target(&mut self, target: PathBuf) {
        self.target = target;
        self.target_on_card = true;
        self.target_error = None;
        self.free = FreeSpace::Known(None);
        self.free_req = None;
    }

    /// Ziel brauchbar: nicht leer, absolut, nicht auf der Karte (lexikalisch
    /// gegen die eigene Karte, kanonisch ueber `target_on_card`).
    pub fn target_ok(&self) -> bool {
        !self.target.as_os_str().is_empty()
            && self.target.is_absolute()
            && !self.target_on_card
            && self.target_error.is_none()
            && !self.target.starts_with(&self.card.root)
    }

    /// Antwort auf `free_space`; andere Kennungen zaehlen nicht.
    pub fn take_free(&mut self, req: u64, bytes: Option<u64>) {
        if self.free_req == Some(req) {
            self.free_req = None;
            self.free = FreeSpace::Known(bytes);
        }
    }

    pub fn toggle(&mut self, day: Day) {
        if !self.selected.remove(&day) {
            self.selected.insert(day);
        }
    }

    /// „Alle“: alle waehlen, sind schon alle gewaehlt, keine.
    pub fn toggle_all(&mut self) {
        let alle: BTreeSet<Day> = self
            .scan
            .iter()
            .flat_map(|s| s.groups.iter().map(|g| g.date))
            .collect();
        if self.selected == alle {
            self.selected.clear();
        } else {
            self.selected = alle;
        }
    }

    /// Gewaehlte Fotos und Bytes.
    pub fn selection(&self) -> (u64, u64) {
        self.scan.as_ref().map_or((0, 0), |s| {
            s.groups
                .iter()
                .filter(|g| self.selected.contains(&g.date))
                .fold((0, 0), |(n, b), g| (n + g.files.len() as u64, b + g.bytes))
        })
    }

    /// Gewaehlte Tage absteigend (Reihenfolge der Gruppen).
    pub fn chosen_days(&self) -> Vec<Day> {
        self.scan.as_ref().map_or_else(Vec::new, |s| {
            s.groups
                .iter()
                .map(|g| g.date)
                .filter(|d| self.selected.contains(d))
                .collect()
        })
    }

    /// Genug Platz am Ziel (Auswahl + 1 GB)? Unbekannt (nicht ermittelbar)
    /// zaehlt als genug, ausstehend nicht.
    pub fn space_ok(&self) -> bool {
        match self.free {
            FreeSpace::Pending => false,
            FreeSpace::Known(None) => true,
            FreeSpace::Known(Some(f)) => f >= self.selection().1.saturating_add(SPACE_RESERVE),
        }
    }

    /// „Importieren“ moeglich?
    pub fn can_start(&self) -> bool {
        self.target_ok() && self.scan.is_some() && !self.selected.is_empty() && self.space_ok()
    }
}

/// Was Banner und Dialog ausloesen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardAction {
    /// Banner „Importieren …“ fuer diese Karte.
    Open(CardInfo),
    /// Banner „Ignorieren“.
    Dismiss(CardInfo),
    Toggle(Day),
    ToggleAll,
    ChangeTarget,
    Start,
    Cancel,
}

// ------------------------------------------------------------ Texte

/// „41,2 GB“ (dezimal, eine Nachkommastelle, Tausender mit Leerzeichen).
pub fn format_gb_de(bytes: u64) -> String {
    let zehntel = (u128::from(bytes) * 10 + u128::from(GB) / 2) / u128::from(GB);
    let ganz = u64::try_from(zehntel / 10).unwrap_or(u64::MAX);
    format!(
        "{},{}{}",
        format_count_de(ganz),
        zehntel % 10,
        strings::CARD_GB_SUFFIX
    )
}

/// „1 Foto“ / „1 234 Fotos“.
pub fn photos_text(n: u64) -> String {
    if n == 1 {
        strings::CARD_PHOTOS_ONE.to_owned()
    } else {
        format!("{}{}", format_count_de(n), strings::CARD_PHOTOS_SUFFIX)
    }
}

/// Laufwerksbuchstabe einer Karte, deren Wurzel ein Laufwerk ist („E:“).
pub fn card_place(root: &Path) -> Option<String> {
    let s = root.to_str()?;
    let b = s.as_bytes();
    let laufwerk = b.len() >= 2
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && s[2..].trim_matches(['\\', '/']).is_empty();
    laufwerk.then(|| s[..2].to_ascii_uppercase())
}

/// Quellenzeile „Karte (E:)“ bzw. „Karte (NIKON Z6_3)“.
pub fn source_label(c: &CardInfo) -> String {
    let name = card_place(&c.root).unwrap_or_else(|| c.label.clone());
    format!(
        "{}{name}{}",
        strings::CARD_SOURCE_PREFIX,
        strings::CARD_SOURCE_SUFFIX
    )
}

/// „Speicherkarte „NIKON Z6_3“ erkannt.“
pub fn banner_text(c: &CardInfo) -> String {
    format!(
        "{}{}{}",
        strings::CARD_DETECTED_PREFIX,
        c.label,
        strings::CARD_DETECTED_SUFFIX
    )
}

/// „Karte: NIKON Z6_3 (E:) · 1 234 Fotos · 41,2 GB“ (Zahlen erst nach dem
/// Scan).
pub fn header_text(c: &CardInfo, scan: Option<&CardScanResult>) -> String {
    let mut s = format!("{}{}", strings::CARD_HEADER_PREFIX, c.label);
    if let Some(p) = card_place(&c.root) {
        s.push_str(&format!(
            "{}{p}{}",
            strings::CARD_PLACE_PREFIX,
            strings::CARD_PLACE_SUFFIX
        ));
    }
    if let Some(r) = scan {
        let n: u64 = r.groups.iter().map(|g| g.files.len() as u64).sum();
        s.push_str(strings::CARD_SEP);
        s.push_str(&photos_text(n));
        s.push_str(strings::CARD_SEP);
        s.push_str(&format_gb_de(r.total_bytes));
    }
    s
}

/// `JJJJ-MM-TT` (Test-ID der Gruppe).
pub fn day_key(d: Day) -> String {
    format!("{:04}-{:02}-{:02}", d.0, d.1, d.2)
}

/// „04.12.2026 · 312 Fotos · 9,8 GB“ plus „ · vermutlich schon da“ bzw.
/// „ · Datum aus Dateizeit“.
pub fn group_text(g: &CardGroup) -> String {
    let mut s = format!(
        "{:02}.{:02}.{:04}{}{}{}{}",
        g.date.2,
        g.date.1,
        g.date.0,
        strings::CARD_SEP,
        photos_text(g.files.len() as u64),
        strings::CARD_SEP,
        format_gb_de(g.bytes)
    );
    if g.likely_present {
        s.push_str(strings::CARD_SEP);
        s.push_str(strings::CARD_LIKELY_PRESENT);
    }
    if g.from_mtime > 0 {
        s.push_str(strings::CARD_SEP);
        s.push_str(strings::CARD_FROM_MTIME);
    }
    s
}

/// „Ausgewählt: 1 210 Fotos · 39,9 GB · frei am Ziel: 412,0 GB“.
pub fn selection_text(n: u64, bytes: u64, free: FreeSpace) -> String {
    let frei = match free {
        FreeSpace::Pending => strings::CARD_FREE_PENDING.to_owned(),
        FreeSpace::Known(None) => strings::CARD_FREE_UNKNOWN.to_owned(),
        FreeSpace::Known(Some(b)) => format_gb_de(b),
    };
    format!(
        "{}{}{}{}{}{}{frei}",
        strings::CARD_SELECTED_PREFIX,
        photos_text(n),
        strings::CARD_SEP,
        format_gb_de(bytes),
        strings::CARD_SEP,
        strings::CARD_FREE_PREFIX
    )
}

/// „Aufnahmedaten werden gelesen … 312 von 1 234“.
pub fn scan_progress_text(done: u64, total: u64) -> String {
    format!(
        "{}{}{}{}{}",
        strings::CARD_SCAN_LABEL,
        strings::CARD_SCAN_DOTS,
        format_count_de(done),
        strings::COUNT_OF,
        format_count_de(total)
    )
}

/// „27 andere Dateien werden nicht importiert.“
pub fn other_files_text(n: u64) -> String {
    if n == 1 {
        strings::CARD_OTHER_ONE.to_owned()
    } else {
        format!("{}{}", format_count_de(n), strings::CARD_OTHER_SUFFIX)
    }
}

/// Ende-Ansage eines Kamera-Imports: Karte entfernt („… 312 von 1 210
/// Fotos sind importiert.“, ohne bekannte Gesamtzahl ohne „von“), sonst die
/// Import-Ansage; dazu Duplikate ohne Pruefung (A59).
pub fn card_done_text(s: &JobSummary, planned: Option<u64>) -> String {
    let mut t = if s.card_removed {
        let rest = match planned {
            Some(n) => {
                format!(
                    "{}{}{}",
                    format_count_de(s.added),
                    strings::COUNT_OF,
                    format_count_de(n)
                ) + strings::CARD_REMOVED_SUFFIX
            }
            None if s.added == 1 => strings::CARD_REMOVED_ONE.to_owned(),
            None => format!(
                "{}{}",
                format_count_de(s.added),
                strings::CARD_REMOVED_SUFFIX
            ),
        };
        format!("{}{rest}", strings::CARD_REMOVED_PREFIX)
    } else {
        import_ui::import_done_text(s)
    };
    if s.dup_unchecked > 0 {
        t.push(' ');
        if s.dup_unchecked == 1 {
            t.push_str(strings::CARD_DUP_UNCHECKED_ONE);
        } else {
            t.push_str(&format_count_de(s.dup_unchecked));
            t.push_str(strings::CARD_DUP_UNCHECKED_SUFFIX);
        }
    }
    t
}

// ------------------------------------------------------------ Zeichnen

fn knopf(ui: &mut egui::Ui, text: &str, test_id: &str, an: bool) -> egui::Response {
    let k = ui.add_enabled(an, egui::Button::new(text));
    a11y::set_test_id(ui.ctx(), k.id, test_id);
    k
}

fn label(ui: &mut egui::Ui, text: RichText, test_id: &str) {
    let r = ui.label(text);
    a11y::set_test_id(ui.ctx(), r.id, test_id);
}

/// Kontrollkaestchen mit Test-ID und `toggled`.
fn haekchen(ui: &mut egui::Ui, an: bool, text: &str, test_id: &str) -> bool {
    let mut wert = an;
    let r = ui.checkbox(&mut wert, text);
    let id = r.id;
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_toggled(if an { Toggled::True } else { Toggled::False });
    });
    a11y::set_test_id(ui.ctx(), id, test_id);
    r.clicked()
}

/// Banner „Speicherkarte „…“ erkannt.“ ueber dem Raster.
pub fn banner(ui: &mut egui::Ui, c: &CardInfo) -> Option<CardAction> {
    let mut out = None;
    let r = egui::Frame::NONE
        .fill(theme::STONE_900)
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(banner_text(c)).color(theme::STONE_200));
                if knopf(
                    ui,
                    strings::CARD_DETECTED_IMPORT,
                    ids::CARD_DETECTED_IMPORT,
                    true,
                )
                .clicked()
                {
                    out = Some(CardAction::Open(c.clone()));
                }
                if knopf(ui, strings::CARD_DISMISS, ids::CARD_DISMISS, true).clicked() {
                    out = Some(CardAction::Dismiss(c.clone()));
                }
            });
        });
    let text = banner_text(c);
    r.response
        .widget_info(move || WidgetInfo::labeled(Role::Alert, true, text.as_str()));
    a11y::set_test_id(ui.ctx(), r.response.id, ids::CARD_DETECTED);
    out
}

/// Dialog „Von Karte importieren“ (modal). Esc bricht ueber
/// `builtin.escape` ab.
pub fn show(ctx: &egui::Context, d: &CardDialog) -> Option<CardAction> {
    let mut out = None;
    let hoehe = (ctx.content_rect().height() - 320.0).max(120.0);
    egui::Modal::new(Id::unique("lumen-card-import"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(560.0);
            let r = ui.scope(|ui| {
                ui.heading(RichText::new(strings::CARD_DIALOG_TITLE).color(theme::STONE_200));
                label(
                    ui,
                    RichText::new(header_text(&d.card, d.scan.as_ref())).color(theme::STONE_200),
                    ids::CARD_HEADER,
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(strings::CARD_TARGET_LABEL).color(theme::STONE_400));
                    let ziel = if d.target.as_os_str().is_empty() {
                        strings::CARD_TARGET_NONE.to_owned()
                    } else {
                        d.target.display().to_string()
                    };
                    label(
                        ui,
                        RichText::new(ziel).color(theme::STONE_200),
                        ids::CARD_TARGET,
                    );
                    if knopf(
                        ui,
                        strings::CARD_TARGET_CHANGE,
                        ids::CARD_TARGET_CHANGE,
                        true,
                    )
                    .clicked()
                    {
                        out = Some(CardAction::ChangeTarget);
                    }
                });
                if d.target_on_card || d.target.starts_with(&d.card.root) {
                    label(
                        ui,
                        RichText::new(strings::CARD_TARGET_ON_CARD).color(theme::RED_300),
                        ids::CARD_TARGET_PROBLEM,
                    );
                } else if let Some(t) = &d.target_error {
                    label(
                        ui,
                        RichText::new(t).color(theme::RED_300),
                        ids::CARD_TARGET_PROBLEM,
                    );
                }
                ui.label(
                    RichText::new(strings::CARD_FOLDER_PATTERN)
                        .small()
                        .color(theme::STONE_400),
                );
                ui.add_space(8.0);
                if let Some((done, total)) = d.progress.filter(|_| d.scan.is_none()) {
                    label(
                        ui,
                        RichText::new(scan_progress_text(done, total)).color(theme::STONE_400),
                        ids::CARD_SCAN_PROGRESS,
                    );
                } else if d.scan.is_none() {
                    label(
                        ui,
                        RichText::new(strings::CARD_SCAN_LABEL).color(theme::STONE_400),
                        ids::CARD_SCAN_PROGRESS,
                    );
                }
                if let Some(s) = &d.scan {
                    let alle = !s.groups.is_empty()
                        && s.groups.iter().all(|g| d.selected.contains(&g.date));
                    if haekchen(ui, alle, strings::CARD_GROUP_ALL, ids::CARD_GROUP_ALL) {
                        out = Some(CardAction::ToggleAll);
                    }
                    ScrollArea::vertical()
                        .id_salt("lumen-card-groups")
                        .max_height(hoehe)
                        .show(ui, |ui| {
                            for g in &s.groups {
                                let an = d.selected.contains(&g.date);
                                let id = ids::card_group(&day_key(g.date));
                                if haekchen(ui, an, &group_text(g), &id) {
                                    out = Some(CardAction::Toggle(g.date));
                                }
                            }
                        });
                    if s.other_files > 0 {
                        label(
                            ui,
                            RichText::new(other_files_text(s.other_files))
                                .small()
                                .color(theme::STONE_400),
                            ids::CARD_OTHER_FILES,
                        );
                    }
                    ui.add_space(8.0);
                    let (n, b) = d.selection();
                    let farbe = match d.free {
                        FreeSpace::Pending => theme::STONE_500,
                        _ if !d.space_ok() => theme::RED_300,
                        _ => theme::STONE_200,
                    };
                    label(
                        ui,
                        RichText::new(selection_text(n, b, d.free)).color(farbe),
                        ids::CARD_SELECTION,
                    );
                    if matches!(d.free, FreeSpace::Known(Some(_))) && !d.space_ok() {
                        label(
                            ui,
                            RichText::new(strings::CARD_SPACE_WARNING).color(theme::RED_300),
                            ids::CARD_SPACE_WARNING,
                        );
                    }
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if knopf(
                        ui,
                        strings::CARD_START,
                        ids::CARD_IMPORT_START,
                        d.can_start(),
                    )
                    .clicked()
                    {
                        out = Some(CardAction::Start);
                    }
                    if knopf(ui, strings::CARD_CANCEL, ids::CARD_IMPORT_CANCEL, true).clicked() {
                        out = Some(CardAction::Cancel);
                    }
                });
            });
            let t = strings::CARD_DIALOG_TITLE;
            r.response
                .widget_info(move || WidgetInfo::labeled(Role::Dialog, true, t));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::CARD_IMPORT_DIALOG);
        });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gb_text() {
        assert_eq!(format_gb_de(0), "0,0 GB");
        assert_eq!(format_gb_de(41_249_999_999), "41,2 GB");
        assert_eq!(format_gb_de(2_000 * GB), "2 000,0 GB");
    }

    #[test]
    fn laufwerk() {
        assert_eq!(card_place(Path::new("E:\\")), Some("E:".into()));
        assert_eq!(card_place(Path::new("e:")), Some("E:".into()));
        assert_eq!(card_place(Path::new("/media/NIKON")), None);
        assert_eq!(card_place(Path::new("E:\\DCIM")), None);
    }
}
