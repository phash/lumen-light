//! Quellenleiste links (Spec N6 „Bibliothek: Aufbau“, 240 px,
//! `library-sources`): Alle Fotos, Letzter Import (nur mit Import), Fehlende
//! Dateien (nur n > 0), Ordnerbaum `source-folder-{id}` (Zaehler inkl.
//! Unterordner, aufklappbar, offline grau „(offline)“) mit Menue
//! `folder-menu-{id}` (Neu einlesen, Im Dateimanager zeigen, Aus Katalog
//! entfernen … nur Wurzeln), unten „Ordner hinzufügen …“ und „Von Karte
//! importieren …“ (aus ohne Karte). Nur Zeichnen, Aktionen als
//! `SourceAction`.

use std::collections::HashSet;

use egui::accesskit::Role;
use egui::{RichText, Ui, WidgetInfo, vec2};
use lumen_catalog::{CardInfo, FolderId, FolderNode};

use super::card_dialog::source_label;
use super::state::SourceCounts;
use super::states::format_count_de;
use super::tile_widgets::{self, Spec};
use crate::settings::LibrarySource;
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Breite der Leiste.
pub const WIDTH: f32 = 240.0;
/// Unter dieser Fensterbreite bleibt die Leiste zu (Raster braucht Platz).
pub const MIN_WINDOW_W: f32 = 560.0;
/// Einrueckung je Ebene des Baums.
const INDENT: f32 = 12.0;

/// Was die Leiste ausloest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceAction {
    Select(LibrarySource),
    Toggle(FolderId),
    Menu(FolderId),
    Rescan(FolderId),
    Reveal(FolderId),
    Remove(FolderId),
    AddFolder,
    CardImport,
    /// Quellenzeile einer Karte (Index in `cards`).
    Card(usize),
}

/// Eingaben zum Zeichnen.
pub struct SourcesView<'a> {
    pub current: LibrarySource,
    pub counts: SourceCounts,
    pub folders: &'a [FolderNode],
    pub expanded: &'a HashSet<FolderId>,
    pub menu: Option<FolderId>,
    pub has_card: bool,
    /// Erkannte Karten (Zeilen `source-card-{n}`).
    pub cards: &'a [CardInfo],
}

/// Text eines Eintrags: „Alle Fotos 10 412“.
fn mit_zahl(name: &str, n: u64) -> String {
    format!("{name} {}", format_count_de(n))
}

/// Auswaehlbarer Eintrag (Rolle Knopf, `toggled` = aktuelle Quelle).
fn eintrag(ui: &mut Ui, text: &str, test_id: &str, aktiv: bool, grau: bool) -> bool {
    let farbe = if grau {
        theme::STONE_500
    } else {
        theme::STONE_200
    };
    let r = ui.selectable_label(aktiv, RichText::new(text).color(farbe));
    let name = text.to_owned();
    r.widget_info(move || WidgetInfo::selected(Role::Button, true, aktiv, name.as_str()));
    let id = r.id;
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_role(Role::Button);
        n.set_toggled(if aktiv {
            egui::accesskit::Toggled::True
        } else {
            egui::accesskit::Toggled::False
        });
    });
    a11y::set_test_id(ui.ctx(), id, test_id);
    r.clicked()
}

/// Kinder eines Ordners in Katalog-Reihenfolge.
fn kinder(folders: &[FolderNode], parent: Option<FolderId>) -> impl Iterator<Item = &FolderNode> {
    folders.iter().filter(move |f| f.parent == parent)
}

/// Zeichnet die Leiste.
pub fn show(ui: &mut Ui, v: &SourcesView<'_>) -> Option<SourceAction> {
    let mut out = None;
    let r = ui.vertical(|ui| {
        ui.label(
            RichText::new(strings::SOURCES_TITLE)
                .small()
                .color(theme::STONE_400),
        );
        if eintrag(
            ui,
            &mit_zahl(strings::SOURCE_ALL, v.counts.all),
            ids::SOURCE_ALL,
            v.current == LibrarySource::All,
            false,
        ) {
            out = Some(SourceAction::Select(LibrarySource::All));
        }
        if let Some((_, n)) = v.counts.last_import
            && eintrag(
                ui,
                &mit_zahl(strings::SOURCE_LAST_IMPORT, n),
                ids::SOURCE_LAST_IMPORT,
                v.current == LibrarySource::LastImport,
                false,
            )
        {
            out = Some(SourceAction::Select(LibrarySource::LastImport));
        }
        if v.counts.missing > 0
            && eintrag(
                ui,
                &mit_zahl(strings::SOURCE_MISSING, v.counts.missing),
                ids::SOURCE_MISSING,
                v.current == LibrarySource::Missing,
                false,
            )
        {
            out = Some(SourceAction::Select(LibrarySource::Missing));
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new(strings::SOURCES_FOLDERS)
                .small()
                .color(theme::STONE_400),
        );
        let hoehe = (ui.available_height() - 70.0).max(60.0);
        egui::ScrollArea::vertical()
            .id_salt("lumen-sources-tree")
            .max_height(hoehe)
            .show(ui, |ui| {
                // Wurzeln: ohne Eltern oder mit unbekanntem Elternteil.
                let bekannt: HashSet<FolderId> = v.folders.iter().map(|f| f.id).collect();
                for f in v
                    .folders
                    .iter()
                    .filter(|f| f.parent.is_none_or(|p| !bekannt.contains(&p)))
                {
                    knoten(ui, v, f, 0, &mut out);
                }
            });
        for (i, c) in v.cards.iter().enumerate() {
            if eintrag(ui, &source_label(c), &ids::source_card(i + 1), false, false) {
                out = Some(SourceAction::Card(i));
            }
        }
        ui.add_space(8.0);
        let k = ui.button(strings::IMPORT_FOLDER_OPEN);
        a11y::set_test_id(ui.ctx(), k.id, ids::IMPORT_FOLDER_OPEN);
        if k.clicked() {
            out = Some(SourceAction::AddFolder);
        }
        let k = ui.add_enabled(v.has_card, egui::Button::new(strings::CARD_IMPORT_OPEN));
        a11y::set_test_id(ui.ctx(), k.id, ids::CARD_IMPORT_OPEN);
        if k.clicked() {
            out = Some(SourceAction::CardImport);
        }
    });
    let id = r.response.id;
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_role(Role::Navigation);
        n.set_label(strings::SOURCES_TITLE);
    });
    a11y::set_test_id(ui.ctx(), id, ids::LIBRARY_SOURCES);
    out
}

/// Ein Ordner mit Unterbaum.
fn knoten(
    ui: &mut Ui,
    v: &SourcesView<'_>,
    f: &FolderNode,
    tiefe: usize,
    out: &mut Option<SourceAction>,
) {
    let hat_kinder = kinder(v.folders, Some(f.id)).next().is_some();
    let offen = v.expanded.contains(&f.id);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add_space(tiefe as f32 * INDENT);
        let toggle_id = ids::source_folder_toggle(f.id);
        if hat_kinder {
            let r = tile_widgets::button(
                ui,
                vec2(16.0, 18.0),
                &Spec {
                    test_id: &toggle_id,
                    label: if offen {
                        strings::FOLDER_COLLAPSE
                    } else {
                        strings::FOLDER_EXPAND
                    },
                    tooltip: None,
                    pressed: None,
                    expanded: Some(offen),
                    focusable: true,
                },
                |p, rect, hover| {
                    let c = rect.center();
                    let farbe = if hover {
                        theme::STONE_200
                    } else {
                        theme::STONE_400
                    };
                    let punkte = if offen {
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
                    p.add(egui::Shape::convex_polygon(
                        punkte,
                        farbe,
                        egui::Stroke::NONE,
                    ));
                },
            );
            if r.clicked() {
                *out = Some(SourceAction::Toggle(f.id));
            }
        } else {
            ui.add_space(16.0);
        }
        let text = if f.offline {
            format!("{}{}", f.name, strings::FOLDER_OFFLINE_SUFFIX)
        } else {
            mit_zahl(&f.name, f.count_recursive as u64)
        };
        let aktiv = v.current == LibrarySource::Folder(f.id.0);
        if eintrag(ui, &text, &ids::source_folder(f.id), aktiv, f.offline) {
            *out = Some(SourceAction::Select(LibrarySource::Folder(f.id.0)));
        }
        let menu_id = ids::folder_menu(f.id);
        let name = format!(
            "{}{}{}",
            strings::FOLDER_MENU_PREFIX,
            f.name,
            strings::QUOTE_CLOSE
        );
        let r = tile_widgets::text_button(
            ui,
            18.0,
            strings::FOLDER_MENU_GLYPH,
            &Spec {
                test_id: &menu_id,
                label: &name,
                tooltip: Some(&name),
                pressed: None,
                expanded: Some(v.menu == Some(f.id)),
                focusable: true,
            },
        );
        if r.clicked() {
            *out = Some(SourceAction::Menu(f.id));
        }
    });
    if v.menu == Some(f.id) {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(tiefe as f32 * INDENT + 18.0);
            let k = ui.small_button(strings::FOLDER_RESCAN);
            a11y::set_test_id(ui.ctx(), k.id, &ids::folder_rescan(f.id));
            if k.clicked() {
                *out = Some(SourceAction::Rescan(f.id));
            }
            let k = ui.small_button(strings::FOLDER_REVEAL);
            a11y::set_test_id(ui.ctx(), k.id, &ids::folder_reveal(f.id));
            if k.clicked() {
                *out = Some(SourceAction::Reveal(f.id));
            }
            if f.is_root {
                let k = ui.small_button(strings::FOLDER_REMOVE);
                a11y::set_test_id(ui.ctx(), k.id, &ids::folder_remove(f.id));
                if k.clicked() {
                    *out = Some(SourceAction::Remove(f.id));
                }
            }
        });
    }
    if offen {
        for k in kinder(v.folders, Some(f.id)) {
            knoten(ui, v, k, tiefe + 1, out);
        }
    }
}

/// „Ordner „Fotos“ mit 10 300 Bildern aus dem Katalog entfernen? …“.
pub fn remove_folder_text(name: &str, count: usize) -> String {
    let bilder = if count == 1 {
        strings::FOLDER_REMOVE_ONE_IMAGE.to_owned()
    } else {
        format!(
            "{}{}",
            format_count_de(count as u64),
            strings::FOLDER_REMOVE_IMAGES_SUFFIX
        )
    };
    format!(
        "{}{name}{}{bilder}{}",
        strings::FOLDER_REMOVE_PREFIX,
        strings::FOLDER_REMOVE_MIDDLE,
        strings::FOLDER_REMOVE_SUFFIX
    )
}
