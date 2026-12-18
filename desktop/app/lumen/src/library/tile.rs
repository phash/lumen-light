//! Gemeinsame Teile von Kachel (Raster) und Zeile (Liste), Spec N6 „Raster“,
//! „Liste“, „Leer-/Lade-/Fehlerzustände“: Abzeichen je Zustand mit Farben
//! (Kontrast ≥ 4,5:1, WCAG), Formatkuerzel des Platzhalters
//! (`ImageThumb.tsx:4-11`), Checkbox, Text- und Bildknoten mit Test-ID und
//! die Aktionen, die `ui()` an die App meldet (Arbeit macht die App).

use egui::accesskit::{Role, Toggled};
use egui::{
    Align2, Color32, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use lumen_catalog::ImageId;
use lumen_catalog::schema::{ImageRow, MetaState, SidecarState};
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMetaPatch};

use super::meta_controls::{self, PickerState};
use super::tile_widgets::{self, Spec};
use crate::catalog_bridge::textures::TexEntry;
use crate::strings;
use crate::theme;
use crate::ui::{a11y, ids};

/// Was ein Klick oder eine Wahl in Kachel/Zeile ausloest (die App fuehrt es
/// nach dem Zeichnen aus).
#[derive(Clone, Debug, PartialEq)]
pub enum TileAction {
    /// Klick auf die Flaeche: aktiv + Fokus; Strg schaltet um, Umschalt =
    /// Bereich vom Anker.
    Click {
        id: ImageId,
        ctrl: bool,
        shift: bool,
    },
    /// „Bearbeiten“: Editor oeffnen.
    Open(ImageId),
    /// Knopf „Lupe“ (`image-loupe-{id}`, N7).
    Loupe(ImageId),
    /// Doppelklick auf Kachel bzw. Zeile: Lupe (N7, Desktop-Zusatz).
    LoupeDouble(ImageId),
    /// Checkbox.
    ToggleSelect(ImageId),
    /// Sterne, Markierung, Farblabel.
    Meta(ImageId, ImageMetaPatch),
    /// „Entfernen“: Bestaetigung zeigen (Task 15).
    Remove(ImageId),
    /// „Aus Katalog entfernen?“ bestaetigt.
    ConfirmRemove(ImageId),
    /// Bestaetigung abgebrochen (Fokus zurueck auf `image-delete-{id}`).
    CancelRemove(ImageId),
    /// Eintrag „Weitere Aktionen“ im Kontextmenue (N7-Slot, Plugins ab N11):
    /// Bild aktiv, dann der Befehl ueber den `CommandBus`.
    Command(ImageId, &'static str),
}

/// Art eines Abzeichens (bestimmt die Farben).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeKind {
    Missing,
    Offline,
    Stale,
    Sidecar,
    Error,
    Compression,
    MetaPending,
}

impl BadgeKind {
    pub const ALL: [BadgeKind; 7] = [
        BadgeKind::Missing,
        BadgeKind::Offline,
        BadgeKind::Stale,
        BadgeKind::Sidecar,
        BadgeKind::Error,
        BadgeKind::Compression,
        BadgeKind::MetaPending,
    ];
}

/// Ein Abzeichen: sichtbarer Text, AccessKit-Name (= Tooltip), Test-ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub kind: BadgeKind,
    pub text: &'static str,
    pub name: &'static str,
    pub test_id: String,
}

/// (Schrift, Hintergrund) eines Abzeichens.
pub fn badge_colors(k: BadgeKind) -> (Color32, Color32) {
    match k {
        BadgeKind::Missing | BadgeKind::Error => (theme::RED_300, theme::RED_950),
        BadgeKind::Compression => (theme::AMBER_300, theme::STONE_900),
        BadgeKind::Offline | BadgeKind::Stale | BadgeKind::Sidecar | BadgeKind::MetaPending => {
            (theme::STONE_200, theme::STONE_800)
        }
    }
}

/// Relative Leuchtdichte (WCAG 2.x, sRGB).
fn luminance(c: Color32) -> f64 {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// Kontrastverhaeltnis (WCAG) zweier Farben, 1..21.
pub fn contrast_ratio(a: Color32, b: Color32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hell, dunkel) = if la > lb { (la, lb) } else { (lb, la) };
    (hell + 0.05) / (dunkel + 0.05)
}

/// Abzeichen einer Zeile; `tex_edit_hash` = Edit-Hash der geladenen Textur
/// (`None` = keine Textur, dann nie „Vorschau veraltet“).
pub fn badges(row: &ImageRow, tex_edit_hash: Option<Option<[u8; 32]>>) -> Vec<Badge> {
    let id = row.id;
    let mut out = Vec::new();
    let mut push = |kind, text, name: Option<&'static str>, test_id| {
        out.push(Badge {
            kind,
            text,
            name: name.unwrap_or(text),
            test_id,
        });
    };
    if row.missing {
        push(
            BadgeKind::Missing,
            strings::BADGE_MISSING,
            None,
            ids::image_missing(id),
        );
    }
    if row.offline {
        push(
            BadgeKind::Offline,
            strings::BADGE_OFFLINE,
            None,
            ids::image_offline(id),
        );
    }
    if let Some(h) = tex_edit_hash
        && h != row.edit_hash
    {
        push(
            BadgeKind::Stale,
            strings::BADGE_STALE,
            None,
            ids::image_stale(id),
        );
    }
    match row.sidecar_state {
        SidecarState::Newer => push(
            BadgeKind::Sidecar,
            strings::BADGE_SIDECAR_NEWER,
            None,
            ids::image_sidecar(id),
        ),
        SidecarState::Corrupt | SidecarState::Unreadable => push(
            BadgeKind::Sidecar,
            strings::BADGE_SIDECAR_UNREADABLE,
            None,
            ids::image_sidecar(id),
        ),
        _ => {}
    }
    if row.format.as_deref() == Some("unknown") {
        push(
            BadgeKind::Error,
            strings::BADGE_FORMAT_UNKNOWN,
            None,
            ids::image_error(id),
        );
    } else if row.meta_state == MetaState::Failed {
        push(
            BadgeKind::Error,
            strings::BADGE_UNREADABLE,
            None,
            ids::image_error(id),
        );
    }
    if is_he(row) {
        push(
            BadgeKind::Compression,
            strings::BADGE_HE,
            Some(strings::HE_NOTICE),
            ids::image_compression(id),
        );
    }
    if row.meta_state == MetaState::Pending {
        push(
            BadgeKind::MetaPending,
            strings::BADGE_META_PENDING,
            None,
            ids::image_meta_pending(id),
        );
    }
    out
}

/// Nikon HE/HE★ (nicht entwickelbar, `HE_NOTICE`).
pub fn is_he(row: &ImageRow) -> bool {
    matches!(
        row.compression.as_deref(),
        Some("high-efficiency" | "high-efficiency-star")
    )
}

/// Formatkuerzel des Platzhalters (`ImageThumb.tsx` `typeBadge`).
pub fn format_code(format: Option<&str>) -> &'static str {
    match format {
        Some(f) if f.starts_with("raw:") => strings::THUMB_RAW,
        Some("jpeg") => strings::THUMB_JPG,
        Some("png") => strings::THUMB_PNG,
        Some("tiff") => strings::THUMB_TIFF,
        _ => strings::THUMB_OTHER,
    }
}

/// Anzeigename der Kompression in der Liste.
pub fn compression_text(wire: &str) -> Option<&'static str> {
    Some(match wire {
        "lossless" => strings::COMPRESSION_LOSSLESS,
        "lossy" => strings::COMPRESSION_LOSSY,
        "uncompressed" => strings::COMPRESSION_UNCOMPRESSED,
        "high-efficiency" => strings::COMPRESSION_HE,
        "high-efficiency-star" => strings::COMPRESSION_HE_STAR,
        _ => return None,
    })
}

/// Unsichtbarer bzw. bemalter Knoten mit Rolle, Name und Test-ID.
pub fn node(ui: &mut Ui, rect: Rect, role: Role, name: &str, test_id: &str) -> Response {
    let id = tile_widgets::widget_id(test_id);
    let r = ui.interact(rect, id, Sense::hover());
    let n = name.to_owned();
    r.widget_info(move || WidgetInfo::labeled(role, true, n.as_str()));
    a11y::set_test_id(ui.ctx(), id, test_id);
    r
}

/// Abzeichen in einer Reihe ab `start` (nach rechts, bricht bei `max_x` um);
/// liefert die Unterkante.
pub fn paint_badges(ui: &mut Ui, start: egui::Pos2, max_x: f32, list: &[Badge]) -> f32 {
    let font = FontId::proportional(11.0);
    let (mut x, mut y) = (start.x, start.y);
    let h = 16.0;
    for b in list {
        let (fg, bg) = badge_colors(b.kind);
        let galley = ui
            .painter()
            .layout_no_wrap(b.text.to_owned(), font.clone(), fg);
        let w = galley.size().x + 8.0;
        if x + w > max_x && x > start.x {
            x = start.x;
            y += h + 2.0;
        }
        let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
        ui.painter().rect_filled(rect, 3, bg);
        ui.painter().galley(
            pos2(rect.min.x + 4.0, rect.center().y - galley.size().y / 2.0),
            galley,
            fg,
        );
        let r = node(ui, rect, Role::Label, b.name, &b.test_id);
        if b.name != b.text {
            r.on_hover_text(b.name);
        }
        x += w + 4.0;
    }
    if list.is_empty() { start.y } else { y + h }
}

/// Vorschaubild (eingepasst) oder Platzhalter mit Formatkuerzel; `dim` =
/// abgelehnt/fehlend (35 %).
pub fn paint_thumb(
    ui: &mut Ui,
    rect: Rect,
    row: Option<&ImageRow>,
    id: ImageId,
    tex: Option<&TexEntry<egui::TextureHandle>>,
    dim: bool,
) {
    ui.painter().rect_filled(rect, 4, theme::STONE_900);
    let tint = if dim {
        Color32::from_white_alpha(89)
    } else {
        Color32::WHITE
    };
    match tex {
        Some(t) if t.w > 0 && t.h > 0 => {
            let s = (rect.width() / t.w as f32).min(rect.height() / t.h as f32);
            let bild = Rect::from_center_size(rect.center(), vec2(t.w as f32 * s, t.h as f32 * s));
            ui.painter().image(
                t.tex.id(),
                bild,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                tint,
            );
            let name = row.map(|r| r.file_name.as_str()).unwrap_or_default();
            node(ui, bild, Role::Image, name, &ids::image_thumb(id));
        }
        _ => {
            let code = format_code(row.and_then(|r| r.format.as_deref()));
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                code,
                FontId::proportional(14.0),
                theme::STONE_500,
            );
            let r = Rect::from_center_size(rect.center(), vec2(40.0, 20.0));
            node(ui, r, Role::Label, code, &ids::image_thumb_placeholder(id));
        }
    }
}

/// Checkbox `image-select-{id}` („„name“ auswählen“).
pub fn checkbox(
    ui: &mut Ui,
    rect: Rect,
    id: ImageId,
    name: &str,
    on: bool,
    focusable: bool,
) -> bool {
    let test_id = ids::image_select(id);
    let wid = tile_widgets::widget_id(&test_id);
    let r = ui.interact(rect, wid, tile_widgets::sense(focusable));
    let label = format!(
        "{}{name}{}",
        strings::QUOTE_OPEN,
        strings::IMAGE_SELECT_SUFFIX
    );
    r.widget_info(move || WidgetInfo::selected(Role::CheckBox, true, on, label.as_str()));
    ui.ctx().accesskit_node_builder(wid, |n| {
        n.set_role(Role::CheckBox);
        n.set_toggled(if on { Toggled::True } else { Toggled::False });
    });
    a11y::set_test_id(ui.ctx(), wid, &test_id);
    let box_rect = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
    let p = ui.painter();
    p.rect_filled(
        box_rect,
        3,
        if on { theme::AMBER } else { theme::STONE_900 },
    );
    p.rect_stroke(
        box_rect,
        3,
        Stroke::new(1.0, theme::STONE_400),
        StrokeKind::Inside,
    );
    if on {
        let a = box_rect.left_center() + vec2(3.0, 0.0);
        let b = box_rect.center_bottom() + vec2(-1.0, -4.0);
        let c = box_rect.right_top() + vec2(-3.0, 4.0);
        p.line_segment([a, b], Stroke::new(2.0, theme::STONE_950));
        p.line_segment([b, c], Stroke::new(2.0, theme::STONE_950));
    }
    if r.has_focus() {
        ui.painter()
            .rect_stroke(rect, 2, theme::focus_ring(), StrokeKind::Inside);
    }
    r.clicked()
}

/// Sterne, Markierung, Farblabel einer Kachel/Zeile (Praefix `tile-{id}` /
/// `row-{id}`); liefert die gewaehlte Aenderung.
pub fn meta_row(
    ui: &mut Ui,
    prefix: &str,
    row: Option<&ImageRow>,
    focusable: bool,
    picker: &mut PickerState,
) -> Option<ImageMetaPatch> {
    let meta = row.map(|r| r.meta).unwrap_or_default();
    let mut out = None;
    if let Some(r) = meta_controls::star_rating(ui, prefix, Some(meta.rating), false, focusable) {
        out = Some(ImageMetaPatch {
            rating: Some(r),
            ..ImageMetaPatch::default()
        });
    }
    if let Some(f) = meta_controls::flag_buttons(ui, prefix, Some(meta.flag), false, focusable) {
        out = Some(ImageMetaPatch {
            flag: Some(f),
            ..ImageMetaPatch::default()
        });
    }
    let label: Option<ColorLabel> = meta.color_label;
    if let Some(l) = meta_controls::color_label_picker(ui, prefix, Some(label), focusable, picker) {
        out = Some(ImageMetaPatch {
            color_label: Some(l),
            ..ImageMetaPatch::default()
        });
    }
    out
}

/// Hoehe der Knoepfe in der Kachel (Liste: `FULL_BUTTON_H`).
pub const COMPACT_BUTTON_H: f32 = 20.0;
/// Hoehe der Knoepfe in der Listenzeile.
pub const FULL_BUTTON_H: f32 = 22.0;

/// „Bearbeiten“ bzw. „Im Editor öffnen“ und „Entfernen“; mit `confirming`
/// stattdessen „Aus Katalog entfernen?“ und „Abbrechen“ (Web
/// `ImageActions.tsx`, beide immer tabbar).
pub fn action_buttons(
    ui: &mut Ui,
    id: ImageId,
    name: &str,
    full: bool,
    focusable: bool,
    confirming: bool,
    out: &mut Vec<TileAction>,
) {
    let hoehe = if full {
        FULL_BUTTON_H
    } else {
        COMPACT_BUTTON_H
    };
    if confirming {
        let ok_id = ids::image_delete_confirm(id);
        let spec = Spec {
            test_id: &ok_id,
            label: strings::IMAGE_DELETE_CONFIRM,
            tooltip: None,
            pressed: None,
            expanded: None,
            focusable: true,
        };
        if tile_widgets::text_button(ui, hoehe, strings::IMAGE_DELETE_CONFIRM, &spec).clicked() {
            out.push(TileAction::ConfirmRemove(id));
        }
        let ab_id = ids::image_delete_cancel(id);
        let spec = Spec {
            test_id: &ab_id,
            label: strings::IMAGE_DELETE_CANCEL,
            tooltip: None,
            pressed: None,
            expanded: None,
            focusable: true,
        };
        if tile_widgets::text_button(ui, hoehe, strings::IMAGE_DELETE_CANCEL, &spec).clicked() {
            out.push(TileAction::CancelRemove(id));
        }
        return;
    }
    let edit_id = ids::image_edit(id);
    let edit_name = format!(
        "{}{name}{}",
        strings::QUOTE_OPEN,
        strings::IMAGE_EDIT_NAME_SUFFIX
    );
    let (text, label) = if full {
        (
            strings::IMAGE_EDIT_FULL,
            strings::IMAGE_EDIT_FULL.to_owned(),
        )
    } else {
        (strings::IMAGE_EDIT_COMPACT, edit_name)
    };
    let spec = Spec {
        test_id: &edit_id,
        label: &label,
        tooltip: None,
        pressed: None,
        expanded: None,
        focusable,
    };
    if tile_widgets::text_button(ui, hoehe, text, &spec).clicked() {
        out.push(TileAction::Open(id));
    }
    let lupe_id = ids::image_loupe(id);
    let lupe_name = format!(
        "{}{name}{}",
        strings::QUOTE_OPEN,
        strings::IMAGE_LOUPE_NAME_SUFFIX
    );
    let spec = Spec {
        test_id: &lupe_id,
        label: &lupe_name,
        tooltip: None,
        pressed: None,
        expanded: None,
        focusable,
    };
    if tile_widgets::text_button(ui, hoehe, strings::IMAGE_LOUPE, &spec).clicked() {
        out.push(TileAction::Loupe(id));
    }
    let del_id = ids::image_delete(id);
    let del_name = format!(
        "{}{name}{}",
        strings::QUOTE_OPEN,
        strings::IMAGE_DELETE_NAME_SUFFIX
    );
    let spec = Spec {
        test_id: &del_id,
        label: &del_name,
        tooltip: None,
        pressed: None,
        expanded: None,
        focusable,
    };
    if tile_widgets::text_button(ui, hoehe, strings::IMAGE_DELETE, &spec).clicked() {
        out.push(TileAction::Remove(id));
    }
}

/// Ist das Bild gedimmt (abgelehnt oder fehlend)?
pub fn dimmed(row: Option<&ImageRow>) -> bool {
    row.is_some_and(|r| r.meta.flag == ImageFlag::Reject || r.missing)
}
