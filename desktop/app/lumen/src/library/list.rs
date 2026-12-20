//! Listenansicht (Spec N6 „Liste“, Web `LibraryList.tsx`): eine Zeile je
//! Bild mit Checkbox, kleinem Vorschaubild, Name, Groesse/Format,
//! Aufnahmedatum, Kamera/Objektiv, Belichtung, Kompression,
//! Meta-Steuerung und „Im Editor öffnen“/„Entfernen“. Die Steuerelemente
//! stehen immer in der Tab-Reihenfolge, die Zeile selbst nur als aktive
//! (Roving Fokus); Tasten nur vertikal. Abzeichen stehen unter dem Namen.

use egui::accesskit::Role;
use egui::{FontId, Pos2, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use lumen_catalog::ImageId;
use lumen_catalog::schema::ImageRow;
use lumen_core::js;

use super::grid::{Frame, TileFrame, tile_frame};
use super::state::LibraryState;
use super::tile::{self, TileAction};
use crate::clock::Millis;
use crate::strings;
use crate::theme;
use crate::ui::ids;

/// Zeilenhoehe ohne Luecke.
pub const ROW_H: f32 = 64.0;
/// Luecke zwischen Zeilen.
pub const ROW_GAP: f32 = 4.0;
/// Kantenlaenge des Vorschaubilds.
pub const THUMB: f32 = 48.0;

/// `formatSize` (`LibraryList.tsx`): B/KB/MB/GB, unter 10 eine Nachkommastelle.
pub fn format_size(bytes: Option<u64>) -> String {
    let Some(b) = bytes else {
        return strings::NO_VALUE.to_owned();
    };
    let units = ["B", "KB", "MB", "GB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let digits = if v < 10.0 { 1 } else { 0 };
    format!("{} {}", js::to_fixed(v, digits), units[i])
}

/// Tage seit 1970-01-01 -> (Jahr, Monat, Tag), proleptisch gregorianisch.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Aufnahmezeit (naive Sekunden wie `captured_at`) als „04.12.2026 14:31“.
pub fn format_date(secs: Option<i64>) -> String {
    let Some(s) = secs else {
        return strings::NO_VALUE.to_owned();
    };
    let (y, m, d) = civil_from_days(s.div_euclid(86_400));
    let t = s.rem_euclid(86_400);
    format!(
        "{d:02}.{m:02}.{y:04} {:02}:{:02}",
        t / 3_600,
        t % 3_600 / 60
    )
}

/// „ISO 800 · f/5.6 · 1/250 s“ (fehlende Teile fallen weg).
pub fn exposure_line(row: &ImageRow) -> String {
    let mut teile = Vec::new();
    if let Some(iso) = row.iso {
        teile.push(format!("{}{iso}", strings::LIST_ISO_PREFIX));
    }
    if let Some(f) = row.f_number {
        let f = (f64::from(f) * 10.0).round() / 10.0;
        teile.push(format!(
            "{}{}",
            strings::LIST_APERTURE_PREFIX,
            js::fmt_number(f)
        ));
    }
    if let Some(t) = &row.exposure_time {
        teile.push(format!("{t}{}", strings::LIST_EXPOSURE_SUFFIX));
    }
    teile.join(strings::LIST_SEP)
}

/// Text mit Knoten (Rolle Label); liefert das Rechteck.
fn text_at(ui: &mut Ui, pos: Pos2, max_w: f32, text: &str, size: f32, salt: (ImageId, u8)) -> Rect {
    let font = FontId::proportional(size);
    let galley = ui.painter().layout(
        text.to_owned(),
        font,
        if salt.1 == 0 {
            theme::STONE_200
        } else {
            theme::STONE_400
        },
        max_w,
    );
    let rect = Rect::from_min_size(pos, galley.size());
    ui.painter().galley(pos, galley, theme::STONE_200);
    let id = egui::Id::unique(("lumen-list-text", salt.0.0, salt.1));
    let r = ui.interact(rect, id, Sense::hover());
    let t = text.to_owned();
    r.widget_info(move || egui::WidgetInfo::labeled(Role::Label, true, t.as_str()));
    rect
}

/// Zeichnet die Liste; liefert die Aktionen.
pub fn show_list(
    ui: &mut Ui,
    lib: &mut LibraryState<egui::TextureHandle>,
    now: Millis,
) -> Vec<TileAction> {
    let breite = (ui.available_width() - super::grid::SCROLLBAR).max(1.0);
    let px = crate::catalog_bridge::thumb_io::device_px(THUMB, ui.ctx().pixels_per_point());
    super::grid::show_virtual(
        ui,
        lib,
        now,
        super::grid::Geometry {
            container: ids::IMAGE_LIST,
            cols: 1,
            item_w: breite,
            item_h: ROW_H,
            gap: ROW_GAP,
            thumb_px: px,
        },
        draw_row,
    )
}

/// Eine Listenzeile.
fn draw_row(
    ui: &mut Ui,
    lib: &mut LibraryState<egui::TextureHandle>,
    f: &Frame,
    out: &mut Vec<TileAction>,
) {
    let TileFrame { row, rect, .. } = tile_frame(ui, lib, f, ids::image_row(f.id), out);
    let id = f.id;
    let name = row
        .as_ref()
        .map(|r| r.file_name.clone())
        .unwrap_or_default();
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .accessibility_parent(f.widget_id),
    );
    let ui = &mut child;
    let x0 = rect.min.x;
    let y = rect.min.y;
    // Checkbox.
    let cb = Rect::from_min_size(pos2(x0, y + 20.0), vec2(24.0, 24.0));
    if tile::checkbox(ui, cb, id, &name, f.selected, true) {
        out.push(TileAction::ToggleSelect(id));
    }
    // Vorschaubild.
    let th = Rect::from_min_size(pos2(x0 + 32.0, y + 8.0), vec2(THUMB, THUMB));
    let tex_hash = lib.textures.get(id).map(|t| t.edit_hash);
    tile::paint_thumb(
        ui,
        th,
        row.as_ref(),
        id,
        lib.textures.get(id),
        tile::dimmed(row.as_ref()),
    );
    let Some(r) = row.as_ref() else {
        return;
    };
    // N11 (Pre-Flight F15): nur das Schaerfe-Symbol am Vorschaubild, kein
    // Rahmen.
    super::sharpness_mark::paint_icon(
        ui,
        super::sharpness_mark::icon_corner(th),
        r.sharpness,
        &ids::row_sharpness(id),
    );
    // Name, Groesse/Format, Abzeichen darunter.
    let nx = x0 + 92.0;
    let name_rect = text_at(ui, pos2(nx, y + 4.0), 220.0, &r.file_name, 13.0, (id, 0));
    let groesse = format!(
        "{}{}{}",
        format_size(Some(r.size)),
        strings::LIST_SEP,
        tile::format_code(r.format.as_deref())
    );
    let g = text_at(
        ui,
        pos2(nx, name_rect.max.y + 1.0),
        220.0,
        &groesse,
        11.0,
        (id, 1),
    );
    let abzeichen = tile::badges(r, tex_hash);
    tile::paint_badges(ui, pos2(nx, g.max.y + 2.0), nx + 230.0, &abzeichen);
    // Datum, Kamera, Objektiv, Belichtung, Kompression.
    let mut x = nx + 240.0;
    text_at(
        ui,
        pos2(x, y + 6.0),
        120.0,
        &format_date(r.captured_at),
        12.0,
        (id, 2),
    );
    x += 130.0;
    if let Some(k) = r.model.as_ref().or(r.make.as_ref()) {
        text_at(ui, pos2(x, y + 6.0), 190.0, k, 12.0, (id, 3));
    }
    if let Some(o) = &r.lens {
        text_at(ui, pos2(x, y + 24.0), 190.0, o, 11.0, (id, 4));
    }
    x += 200.0;
    let bel = exposure_line(r);
    if !bel.is_empty() {
        text_at(ui, pos2(x, y + 6.0), 160.0, &bel, 12.0, (id, 5));
    }
    if let Some(c) = r.compression.as_deref().and_then(tile::compression_text) {
        text_at(ui, pos2(x, y + 24.0), 160.0, c, 11.0, (id, 6));
    }
    x += 170.0;
    // Meta-Steuerung und Knoepfe (immer tabbar).
    let rest = Rect::from_min_max(pos2(x, y + 20.0), pos2(rect.max.x, y + 44.0));
    let prefix = ids::row_prefix(id);
    let mut zeile = ui.new_child(
        UiBuilder::new()
            .max_rect(rest)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let picker = lib.pickers.entry(id).or_default();
    if let Some(p) = tile::meta_row(&mut zeile, &prefix, Some(r), true, picker) {
        out.push(TileAction::Meta(id, p));
    }
    zeile.add_space(8.0);
    let bestaetigen = lib.confirm_delete() == Some(id);
    tile::action_buttons(&mut zeile, id, &r.file_name, true, true, bestaetigen, out);
}
