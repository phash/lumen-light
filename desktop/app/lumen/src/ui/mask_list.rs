//! Maskenliste (Spec „Maskenliste“, `EditorSidebar.tsx:264-305`): fester
//! Block der Seitenleiste wie das Histogramm, kein `PanelDesc` (Spec
//! „Plugin-Nahtstellen“). Nur bei mindestens einer Maske; je Maske ein
//! Auswahlknopf („Verlauf 1“, AccessKit `toggled` = gewaehlt, Beschreibung =
//! Art) und ein Loeschknopf „✕“ („Verlauf 1 löschen“).

use egui::accesskit::{Role, Toggled};
use egui::{Button, RichText, Sense, Stroke, Ui, vec2};
use lumen_core::editor::EditorState;
use lumen_core::mask::{MaskId, MaskKind};

use super::announce::mask_name;
use super::{a11y, ids};
use crate::{strings, theme};

/// Eine Zeile der Liste.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskRow {
    pub id: MaskId,
    pub kind: MaskKind,
    /// 1-basiert je Art (`sameTypeIndex`).
    pub index: usize,
    pub selected: bool,
}

/// Was die Liste zeigt (gebaut in `logic()`, besitzt seine Daten).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaskListView {
    pub rows: Vec<MaskRow>,
}

impl MaskListView {
    /// Liste aus dem Zustand; `None` ohne Masken. Die Auswahl kommt aus
    /// `selected_mask()` (verwaiste Kennung = nichts gewaehlt).
    pub fn from_state(s: &EditorState) -> Option<Self> {
        if s.masks.is_empty() {
            return None;
        }
        let gewaehlt = s.selected_mask().map(|m| &m.id);
        let rows = s
            .masks
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let kind = m.kind();
                MaskRow {
                    id: m.id.clone(),
                    kind,
                    index: s.masks[..i].iter().filter(|x| x.kind() == kind).count() + 1,
                    selected: gewaehlt == Some(&m.id),
                }
            })
            .collect();
        Some(Self { rows })
    }

    /// Kopf „Masken (n)“.
    pub fn title(&self) -> String {
        format!(
            "{}{}{}",
            strings::MASK_LIST_PREFIX,
            self.rows.len(),
            strings::MASK_LIST_SUFFIX
        )
    }
}

/// Aktion aus der Liste.
#[derive(Clone, Debug, PartialEq)]
pub enum MaskListAction {
    Select(MaskId),
    Delete(MaskId),
}

/// Zeichnet die Liste; liefert die Aktion dieses Frames.
pub fn show(ui: &mut Ui, view: &MaskListView) -> Option<MaskListAction> {
    let mut aktion = None;
    let titel = view.title();
    ui.scope(|ui| {
        a11y::set_test_id(ui.ctx(), ui.unique_id(), ids::MASK_LIST);
        a11y::set_group(ui.ctx(), ui.unique_id(), &titel);
        ui.label(
            RichText::new(titel.as_str())
                .italics()
                .size(13.0)
                .color(theme::STONE_200),
        );
        ui.add_space(4.0);
        for (i, row) in view.rows.iter().enumerate() {
            if let Some(a) = zeile(ui, i, row) {
                aktion = Some(a);
            }
        }
        ui.add_space(8.0);
    });
    aktion
}

fn zeile(ui: &mut Ui, i: usize, row: &MaskRow) -> Option<MaskListAction> {
    let name = mask_name(row.kind, row.index);
    let mut aktion = None;
    let hoehe = 26.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), hoehe), Sense::hover());
    if row.selected {
        ui.painter()
            .rect_filled(rect, 0, theme::AMBER_200.gamma_multiply(0.15));
    }
    let kante = if row.selected {
        theme::AMBER_300
    } else {
        theme::STONE_800
    };
    ui.painter().line_segment(
        [rect.left_top(), rect.left_bottom()],
        Stroke::new(2.0, kante),
    );
    let loesch_breite = 28.0;
    let wahl_rect = egui::Rect::from_min_max(
        rect.min + vec2(2.0, 0.0),
        egui::pos2(rect.right() - loesch_breite, rect.bottom()),
    );
    let loesch_rect = egui::Rect::from_min_max(
        egui::pos2(rect.right() - loesch_breite, rect.top()),
        rect.max,
    );
    let farbe = if row.selected {
        theme::AMBER_200
    } else {
        theme::STONE_400
    };
    let wahl = ui.put(
        wahl_rect,
        Button::new(RichText::new(name.as_str()).size(12.0).color(farbe))
            .frame(false)
            .min_size(wahl_rect.size()),
    );
    let an = ui.is_enabled();
    let (sel, label) = (row.selected, name.clone());
    wahl.widget_info(move || egui::WidgetInfo::labeled(Role::Button, an, label.as_str()));
    let beschreibung = row.kind.wire_name().to_owned();
    ui.ctx().accesskit_node_builder(wahl.id, |n| {
        n.set_toggled(if sel { Toggled::True } else { Toggled::False });
        n.set_description(beschreibung);
    });
    a11y::set_test_id(ui.ctx(), wahl.id, &ids::mask_list_item(i));
    if wahl.clicked() {
        aktion = Some(MaskListAction::Select(row.id.clone()));
    }

    let loesch = ui.put(
        loesch_rect,
        Button::new(
            RichText::new(strings::MASK_DELETE)
                .size(12.0)
                .color(theme::STONE_400),
        )
        .frame(false),
    );
    let loesch_label = format!("{name}{}", strings::MASK_DELETE_SUFFIX);
    loesch.widget_info(move || egui::WidgetInfo::labeled(Role::Button, an, loesch_label.as_str()));
    a11y::set_test_id(ui.ctx(), loesch.id, &ids::mask_list_delete(i));
    if loesch.clicked() {
        aktion = Some(MaskListAction::Delete(row.id.clone()));
    }
    if wahl.has_focus() || loesch.has_focus() {
        let r = if wahl.has_focus() {
            wahl.rect
        } else {
            loesch.rect
        };
        ui.painter()
            .rect_stroke(r, 2, theme::focus_ring(), egui::StrokeKind::Inside);
    }
    ui.add_space(2.0);
    aktion
}
