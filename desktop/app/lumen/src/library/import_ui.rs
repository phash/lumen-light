//! Ordner-Import aus der App (Spec N6 „Referenz-Import“, A23, A57): welche
//! Ordner ein Ablegen aufnimmt, ob ein Ordner auf einer Karte liegt, die
//! Ende-Ansage und die zwei Dialoge (Karten-Hinweis, `import-result`).
//! Dateisystem-Zugriffe (`folders_for_drop`) laufen nur auf einem
//! Hilfs-Thread der App, nie in `ui()`.

use std::path::{Component, Path, PathBuf};

use egui::accesskit::Role;
use egui::{Id, RichText, ScrollArea, WidgetInfo};
use lumen_catalog::{CardInfo, JobSummary, VolumeStatus};
use lumen_core::formats::SUPPORTED_EXT;

use super::states::format_count_de;
use crate::ui::help::card_frame;
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Ergebnis eines Ablegens auf die Bibliothek.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DropFolders {
    /// Aufzunehmende Ordner (dedupliziert, Reihenfolge des Ablegens).
    pub folders: Vec<PathBuf>,
    /// Davon Elternordner abgelegter Bilddateien (fuer die Ansage).
    pub from_files: usize,
}

/// Hat die Datei eine Endung aus `SUPPORTED_EXT` (Gross/Klein egal)?
pub fn is_supported_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SUPPORTED_EXT.iter().any(|s| s.eq_ignore_ascii_case(e)))
}

/// Abgelegte Pfade → Ordner (A57): ein Ordner wird selbst aufgenommen, eine
/// Bilddatei bringt ihren Elternordner; doppelte fallen weg. Liest das
/// Dateisystem (nur auf einem Hilfs-Thread aufrufen).
pub fn folders_for_drop(paths: &[PathBuf]) -> DropFolders {
    let mut out = DropFolders::default();
    let mut aus_dateien: Vec<PathBuf> = Vec::new();
    for p in paths {
        let ziel = if p.is_dir() {
            p.clone()
        } else if p.is_file() && is_supported_file(p) {
            match p.parent() {
                Some(e) => {
                    if !aus_dateien.iter().any(|x| x == e) {
                        aus_dateien.push(e.to_path_buf());
                    }
                    e.to_path_buf()
                }
                None => continue,
            }
        } else {
            continue;
        };
        if !out.folders.contains(&ziel) {
            out.folders.push(ziel);
        }
    }
    out.from_files = aus_dateien.len();
    out
}

/// Ansage „2 Ordner werden in den Katalog aufgenommen.“.
pub fn folders_announce(n: usize) -> String {
    if n == 1 {
        strings::IMPORT_FOLDERS_ONE.to_owned()
    } else {
        format!(
            "{}{}",
            format_count_de(n as u64),
            strings::IMPORT_FOLDERS_SUFFIX
        )
    }
}

/// Karte, auf der `path` liegt: Wurzel einer erkannten Karte oder ein
/// eingehaengtes Karten-Volume des Katalogs (A23). Nur Pfadvergleich.
pub fn card_root_for(path: &Path, cards: &[CardInfo], volumes: &[VolumeStatus]) -> Option<PathBuf> {
    cards
        .iter()
        .map(|c| c.root.clone())
        .chain(
            volumes
                .iter()
                .filter(|v| v.is_card && v.online)
                .map(|v| v.mount_path.clone()),
        )
        .find(|root| path.starts_with(root))
}

/// Wie `card_root_for`, zusaetzlich kanonisch verglichen (Symlinks, `..`,
/// unter Windows Verbatim-Praefix und Gross/Klein ueber `same_key`): fuer
/// Schreibziele (Kamera-Import, A47). Fehlende Endstuecke des Pfades
/// haengen am kanonischen naechsten existierenden Vorfahren. Liest das
/// Dateisystem, nur aus `logic()`.
pub fn card_root_for_target(
    path: &Path,
    cards: &[CardInfo],
    volumes: &[VolumeStatus],
) -> Option<PathBuf> {
    if let Some(r) = card_root_for(path, cards, volumes) {
        return Some(r);
    }
    let ziel = canonical_key(path);
    cards
        .iter()
        .map(|c| c.root.clone())
        .chain(
            volumes
                .iter()
                .filter(|v| v.is_card && v.online)
                .map(|v| v.mount_path.clone()),
        )
        .find(|root| ziel.starts_with(canonical_key(root)))
}

/// Vergleichsschluessel: naechster existierender Vorfahr kanonisch, Rest
/// lexikalisch angehaengt, dann `same_key`.
fn canonical_key(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut p = path;
    let basis = loop {
        if let Ok(k) = p.canonicalize() {
            break k;
        }
        // `..` am Ende (hinter einem fehlenden Teil): `file_name` ist dann
        // `None`; mitnehmen und unten aufloesen (Review r2 APPLIBRARY-5).
        let letzte = p.components().next_back();
        match (p.parent(), letzte) {
            (Some(eltern), Some(Component::Normal(name))) => {
                rest.push(name.to_owned());
                p = eltern;
            }
            (Some(eltern), Some(Component::ParentDir)) => {
                rest.push(std::ffi::OsString::from(".."));
                p = eltern;
            }
            (Some(eltern), Some(Component::CurDir)) => p = eltern,
            _ => break p.to_path_buf(),
        }
    };
    // `basis` ist kanonisch, der Rest existiert nicht (keine Symlinks):
    // `..` darin lexikalisch aufloesen ist exakt.
    let mut voll = basis;
    for n in rest.into_iter().rev() {
        if n == ".." {
            voll.pop();
        } else {
            voll.push(n);
        }
    }
    lumen_catalog::own_writes::same_key(&voll)
}

/// „Import fertig: 1 000 Bilder, 3 übersprungen, 1 Fehler.“ (Spec
/// „Referenz-Import“), plus „n Dateien mit nicht unterstütztem Namen
/// übersprungen“, wenn es solche gab. Null-Teile entfallen.
pub fn import_done_text(s: &JobSummary) -> String {
    let bilder = if s.added == 1 {
        strings::COUNT_ONE.to_owned()
    } else {
        format!("{}{}", format_count_de(s.added), strings::COUNT_SUFFIX)
    };
    let mut teile = vec![bilder];
    if s.skipped > 0 {
        teile.push(format!(
            "{}{}",
            format_count_de(s.skipped),
            strings::IMPORT_DONE_SKIPPED_SUFFIX
        ));
    }
    let fehler = s.failed.max(s.errors.len() as u64 + s.errors_more);
    if fehler > 0 {
        teile.push(format!(
            "{}{}",
            format_count_de(fehler),
            strings::IMPORT_DONE_FAILED_SUFFIX
        ));
    }
    if s.unsupported_names > 0 {
        teile.push(if s.unsupported_names == 1 {
            strings::IMPORT_UNSUPPORTED_ONE.to_owned()
        } else {
            format!(
                "{}{}",
                format_count_de(s.unsupported_names),
                strings::IMPORT_UNSUPPORTED_SUFFIX
            )
        });
    }
    format!(
        "{}{}{}",
        strings::IMPORT_DONE_PREFIX,
        teile.join(strings::LIST_SEPARATOR),
        strings::IMPORT_DONE_END
    )
}

/// Wahl im Karten-Hinweis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardHintAnswer {
    /// „Trotzdem verknüpfen“.
    Link,
    /// „Von Karte importieren“.
    Copy,
}

/// Knopf mit Test-ID.
fn knopf(ui: &mut egui::Ui, text: &str, test_id: &str) -> egui::Response {
    let k = ui.button(text);
    a11y::set_test_id(ui.ctx(), k.id, test_id);
    k
}

/// Dialog-Inhalt als eigener Knoten (Rolle Dialog, Name = Titel).
fn dialog_node(ui: &mut egui::Ui, title: &str, test_id: &str, add: impl FnOnce(&mut egui::Ui)) {
    let r = ui.scope(add);
    let t = title.to_owned();
    r.response
        .widget_info(move || WidgetInfo::labeled(Role::Dialog, true, t.as_str()));
    a11y::set_test_id(ui.ctx(), r.response.id, test_id);
}

/// Hinweis „Dateien auf der Karte werden nur verknüpft …“ (A23). `None`
/// solange keine Wahl; Esc bricht ueber `builtin.escape` ab.
pub fn card_hint(ctx: &egui::Context) -> Option<CardHintAnswer> {
    let mut out = None;
    egui::Modal::new(Id::unique("lumen-import-card-hint"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(480.0);
            dialog_node(ui, strings::IMPORT_CARD_HINT, ids::IMPORT_CARD_HINT, |ui| {
                ui.label(RichText::new(strings::IMPORT_CARD_HINT).color(theme::STONE_200));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if knopf(ui, strings::IMPORT_CARD_LINK, ids::IMPORT_CARD_HINT_LINK).clicked() {
                        out = Some(CardHintAnswer::Link);
                    }
                    if knopf(ui, strings::IMPORT_CARD_COPY, ids::IMPORT_CARD_HINT_COPY).clicked() {
                        out = Some(CardHintAnswer::Copy);
                    }
                });
            });
        });
    out
}

/// Zeile im Dialog `import-result`: „/pfad/x.NEF – Grund“.
pub fn error_line(pfad: &Path, grund: &str) -> String {
    format!("{}{}{grund}", pfad.display(), strings::IMPORT_RESULT_SEP)
}

/// Dialog `import-result`: Pfad + Grund (hoechstens `MAX_JOB_ERRORS`), Rest
/// gezaehlt. `true` = schliessen.
pub fn import_result(ctx: &egui::Context, s: &JobSummary) -> bool {
    let mut zu = false;
    let hoehe = (ctx.content_rect().height() - 220.0).max(120.0);
    let m = egui::Modal::new(Id::unique("lumen-import-result"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_max_width(640.0);
            dialog_node(ui, strings::IMPORT_RESULT_TITLE, ids::IMPORT_RESULT, |ui| {
                ui.heading(RichText::new(strings::IMPORT_RESULT_TITLE).color(theme::STONE_200));
                ui.add_space(8.0);
                ScrollArea::vertical().max_height(hoehe).show(ui, |ui| {
                    for (pfad, grund) in &s.errors {
                        let zeile = error_line(pfad, grund);
                        ui.label(RichText::new(zeile).small().color(theme::STONE_200));
                    }
                    if s.errors_more > 0 {
                        let mehr = [
                            strings::IMPORT_RESULT_MORE_PREFIX,
                            &format_count_de(s.errors_more),
                            strings::IMPORT_RESULT_MORE_SUFFIX,
                        ]
                        .concat();
                        ui.label(RichText::new(mehr).small().color(theme::STONE_400));
                    }
                });
                ui.add_space(12.0);
                zu |= knopf(ui, strings::DIALOG_CLOSE, ids::IMPORT_RESULT_CLOSE).clicked();
            });
        });
    zu || m.should_close()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review r2 APPLIBRARY-5: `..` hinter einem fehlenden Teil bricht den
    /// kanonischen Vergleich nicht ab.
    #[test]
    fn dotdot_hinter_fehlendem_teil() {
        let tmp = std::env::temp_dir().join(format!("lumen-dotdot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let karte = tmp.join("NIKON");
        std::fs::create_dir_all(karte.join("DCIM")).unwrap();
        let cards = vec![CardInfo {
            id: lumen_catalog::CardId("k".into()),
            label: "NIKON".into(),
            root: karte.clone(),
        }];
        let ziel = tmp.join("fehlt/x/../../NIKON/Fotos");
        assert!(
            card_root_for_target(&ziel, &cards, &[]).is_some(),
            "{ziel:?}"
        );
        // Daneben, nicht auf der Karte.
        let daneben = tmp.join("fehlt/../anders/Fotos");
        assert!(card_root_for_target(&daneben, &cards, &[]).is_none());
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
