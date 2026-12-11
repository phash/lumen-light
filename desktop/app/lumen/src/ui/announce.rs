//! Ansagen fuer Screenreader (Spec „Barrierefreiheit und Test-IDs“): Crop-Modus
//! an/aus und hinzugefuegte/entfernte Masken als `Polite`-Live-Region
//! `editor-announce` (wie `library-announce` im Web, `Library.tsx:374`).
//!
//! Die Region steht unsichtbar (1 × 1 px, ohne Zeichnung) im Viewport, solange
//! ein Bild offen ist; ihr Wert ist die letzte Ansage. Ein Screenreader liest
//! jede Wertaenderung vor.

use egui::accesskit::{Live, Role};
use egui::{Id, Rect, Sense, Ui, WidgetInfo, vec2};
use lumen_core::mask::{MaskId, MaskInstance, MaskKind};

use super::{a11y, ids};
use crate::strings;

/// Name einer Maskenart (`maskTypeLabel`, `EditorSidebar.tsx:26`).
pub const fn mask_kind_name(kind: MaskKind) -> &'static str {
    match kind {
        MaskKind::Linear => strings::MASK_LINEAR_NAME,
        MaskKind::Radial => strings::MASK_RADIAL_NAME,
    }
}

/// „Verlauf 2“: Art und Nummer je Art (1-basiert).
pub fn mask_name(kind: MaskKind, number: usize) -> String {
    format!("{} {number}", mask_kind_name(kind))
}

/// Art und Nummer je Art (1-basiert, Listenreihenfolge, `sameTypeIndex` in
/// `EditorSidebar.tsx:272`) der Maske `id`.
pub fn mask_number(masks: &[MaskInstance], id: &MaskId) -> Option<(MaskKind, usize)> {
    let i = masks.iter().position(|m| &m.id == id)?;
    let kind = masks[i].kind();
    let davor = masks[..i].iter().filter(|m| m.kind() == kind).count();
    Some((kind, davor + 1))
}

/// „Verlauf 2 hinzugefügt“.
pub fn mask_added(kind: MaskKind, number: usize) -> String {
    format!(
        "{}{}",
        mask_name(kind, number),
        strings::ANNOUNCE_MASK_ADDED_SUFFIX
    )
}

/// „Radial 1 entfernt“.
pub fn mask_removed(kind: MaskKind, number: usize) -> String {
    format!(
        "{}{}",
        mask_name(kind, number),
        strings::ANNOUNCE_MASK_REMOVED_SUFFIX
    )
}

/// Feste Widget-ID der Region.
fn id() -> Id {
    Id::unique("lumen-announce")
}

/// Legt die Region in die linke obere Ecke von `area` (kein Tab-Halt, nimmt
/// keine Klicks). `text` leer = noch keine Ansage.
pub fn show(ui: &mut Ui, area: Rect, text: &str) {
    let r = ui.interact(
        Rect::from_min_size(area.min, vec2(1.0, 1.0)),
        id(),
        Sense::hover(),
    );
    let t = text.to_owned();
    r.widget_info(move || WidgetInfo::labeled(Role::Label, true, t.as_str()));
    a11y::set_test_id(ui.ctx(), r.id, ids::EDITOR_ANNOUNCE);
    a11y::set_live(ui.ctx(), r.id, Live::Polite);
}

/// Zweite Region `library-announce` (Bibliothek, `Library.tsx:374`): gleiche
/// Bauart, eigene Kennung.
pub fn show_library(ui: &mut Ui, area: Rect, text: &str) {
    let r = ui.interact(
        Rect::from_min_size(area.min, vec2(1.0, 1.0)),
        Id::unique("lumen-library-announce"),
        Sense::hover(),
    );
    let t = text.to_owned();
    r.widget_info(move || WidgetInfo::labeled(Role::Label, true, t.as_str()));
    a11y::set_test_id(ui.ctx(), r.id, ids::LIBRARY_ANNOUNCE);
    a11y::set_live(ui.ctx(), r.id, Live::Polite);
}
