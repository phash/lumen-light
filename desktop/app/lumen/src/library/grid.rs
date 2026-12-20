//! Raster der Bibliothek (Spec N6 „Raster“): virtualisiert (`show_rows`,
//! nur sichtbare Kacheln im Baum), Roving Fokus (nur die aktive Kachel ist
//! Tab-Halt, ihre Steuerelemente auch), Fokus-Sperre gegen das
//! Pfeil-Fokuswandern von egui, Container `image-grid` (Rolle Liste, Zeilen-
//! und Spaltenzahl), Kacheln mit `size_of_set`/`position_in_set`.
//! `show_virtual` dient auch der Liste.

use egui::accesskit::Role;
use egui::{
    Align2, Color32, EventFilter, FontId, Id, Rect, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo,
    pos2, vec2,
};
use lumen_catalog::ImageId;
use lumen_catalog::schema::ImageRow;
use lumen_core::library::meta::{ImageFlag, image_aria_label};
use lumen_core::library::view_prefs::grid_columns;

use super::meta_controls::label_color;
use super::navigation;
use super::sharpness_mark;
use super::state::{GridLayout, LibraryState};
use super::tile::{self, TileAction};
use super::tile_widgets;
use crate::clock::Millis;
use crate::strings;
use crate::theme;
use crate::ui::{a11y, ids};

/// Luecke zwischen Kacheln (`gap-3`).
pub const GAP: f32 = 12.0;
/// Abstand Bild -> Namenszeile.
const NAME_TOP: f32 = 2.0;
/// Namenszeile (12 px Schrift).
const NAME_H: f32 = 16.0;
/// Abstand zwischen den Steuerzeilen.
const ROW_GAP: f32 = 1.0;
/// Meta-Zeile (Sterne, Markierung, Farblabel).
const META_H: f32 = 24.0;
/// Knopfzeile (Bearbeiten/Entfernen), siehe `tile::COMPACT_BUTTON_H`.
const BUTTONS_H: f32 = tile::COMPACT_BUTTON_H;
/// Hoehe der Steuerzeilen unter dem Bild (Spec „Raster“: 64 px).
pub const CONTROLS_H: f32 = NAME_TOP + NAME_H + ROW_GAP + META_H + ROW_GAP + BUTTONS_H;
const _: () = assert!(CONTROLS_H == 64.0);
/// Platz fuer die Scrollleiste.
pub const SCROLLBAR: f32 = 12.0;

/// Geometrie eines virtualisierten Bereichs.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub container: &'static str,
    pub cols: usize,
    pub item_w: f32,
    pub item_h: f32,
    pub gap: f32,
    /// Geraetepixel der Vorschaubilder.
    pub thumb_px: u32,
}

/// Eine zu zeichnende Kachel/Zeile.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub id: ImageId,
    pub index: usize,
    pub count: usize,
    pub active: bool,
    pub selected: bool,
    pub rect: Rect,
    pub widget_id: Id,
}

/// Ergebnis von `tile_frame`.
pub struct TileFrame {
    pub row: Option<ImageRow>,
    pub rect: Rect,
}

/// Knoten der Kachel/Zeile: Rolle Gruppe, Name wie im Web
/// (`image_aria_label`), ausgewaehlt, Position im Satz; Fokus (nur aktiv),
/// Fokus-Sperre, Klicks. Zeichnet Hintergrund, Auswahl und Fokusring.
pub fn tile_frame(
    ui: &mut Ui,
    lib: &mut LibraryState<egui::TextureHandle>,
    f: &Frame,
    test_id: String,
    out: &mut Vec<TileAction>,
) -> TileFrame {
    let row = lib.rows.peek(f.id).cloned();
    let r = ui.interact(f.rect, f.widget_id, tile_widgets::sense(f.active));
    let name = row
        .as_ref()
        .map(|r| image_aria_label(&r.file_name, &r.meta))
        .unwrap_or_default();
    r.widget_info(move || WidgetInfo::labeled(Role::Group, true, name.as_str()));
    let (sel, n, i) = (f.selected, f.count, f.index);
    // N11: Schaerfe-Urteil als Beschreibung („scharf“/„unscharf“).
    let urteil = row
        .as_ref()
        .and_then(|r| sharpness_mark::description(r.sharpness));
    ui.ctx().accesskit_node_builder(f.widget_id, |b| {
        b.set_role(Role::Group);
        b.set_selected(sel);
        b.set_size_of_set(n);
        b.set_position_in_set(i + 1);
        if let Some(u) = urteil {
            b.set_description(u);
        }
    });
    a11y::set_test_id(ui.ctx(), f.widget_id, &test_id);
    if f.active && lib.take_focus_request(f.id) {
        ui.memory_mut(|m| m.request_focus(f.widget_id));
    }
    if r.has_focus() {
        navigation::note_tile_focus(ui.ctx(), f.widget_id);
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                f.widget_id,
                EventFilter {
                    tab: false,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: false,
                },
            );
        });
    }
    // Nur echte Zeigerklicks (Tastatur-Klicks auf die Kachel kommen als
    // Befehl ueber den Bus).
    let zeiger = r.interact_pointer_pos().is_some();
    if r.double_clicked() {
        out.push(TileAction::LoupeDouble(f.id));
    } else if r.clicked() && zeiger {
        let m = ui.input(|i| i.modifiers);
        out.push(TileAction::Click {
            id: f.id,
            ctrl: m.command || m.ctrl,
            shift: m.shift,
        });
    }
    // Slot „Weitere Aktionen“ (N7, leer bis N11: kein Kontextmenue).
    if let Some(c) = super::more_actions::tile_menu(&r) {
        out.push(TileAction::Command(f.id, c));
    }
    let p = ui.painter();
    let grund = if f.selected {
        theme::STONE_800
    } else if r.hovered() {
        theme::STONE_900
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(f.rect, 6, grund);
    if f.selected {
        p.rect_stroke(
            f.rect,
            6,
            egui::Stroke::new(2.0, theme::AMBER),
            StrokeKind::Inside,
        );
    }
    if r.has_focus() {
        p.rect_stroke(f.rect, 6, theme::focus_ring(), StrokeKind::Outside);
    }
    TileFrame { row, rect: f.rect }
}

/// Virtualisierter Bereich (Raster und Liste): Container-Knoten, Scroll mit
/// Anker-/Tastenanforderung, nur sichtbare Eintraege; meldet Geometrie,
/// Scroll-Position und sichtbare IDs an den Zustand.
pub fn show_virtual(
    ui: &mut Ui,
    lib: &mut LibraryState<egui::TextureHandle>,
    now: Millis,
    g: Geometry,
    mut draw: impl FnMut(&mut Ui, &mut LibraryState<egui::TextureHandle>, &Frame, &mut Vec<TileAction>),
) -> Vec<TileAction> {
    let mut out = Vec::new();
    let n = lib.ids().len();
    let cols = g.cols.max(1);
    let zeilen = n.div_ceil(cols);
    let flaeche = ui.available_rect_before_wrap();
    // Container (Rolle Liste, „Bilder“).
    let cid = Id::unique(("lumen-library-container", g.container));
    let c = ui.interact(flaeche, cid, Sense::hover());
    c.widget_info(|| WidgetInfo::labeled(Role::List, true, strings::LIBRARY_GRID_LABEL));
    let liste = g.container == ids::IMAGE_LIST;
    ui.ctx().accesskit_node_builder(cid, |b| {
        b.set_role(Role::List);
        b.set_row_count(zeilen);
        b.set_column_count(cols);
        b.set_size_of_set(n);
    });
    a11y::set_test_id(ui.ctx(), cid, g.container);
    let angefordert = lib.take_scroll_request();
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("lumen-library-scroll", liste))
        .auto_shrink([false, false]);
    if let Some(o) = angefordert {
        area = area.vertical_scroll_offset(o);
    }
    let alt = lib.scroll_offset();
    let aktiv = lib.active();
    let mut sichtbar = Vec::new();
    ui.spacing_mut().item_spacing.y = g.gap;
    let o = area.show_rows(ui, g.item_h, zeilen, |ui, range| {
        ui.spacing_mut().item_spacing = vec2(g.gap, g.gap);
        for z in range {
            ui.horizontal(|ui| {
                for s in 0..cols {
                    let i = z * cols + s;
                    let Some(id) = lib.ids().get(i).copied() else {
                        break;
                    };
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(g.item_w, g.item_h), Sense::hover());
                    sichtbar.push(id);
                    let test_id = if liste {
                        ids::image_row(id)
                    } else {
                        ids::image_tile(id)
                    };
                    let f = Frame {
                        id,
                        index: i,
                        count: n,
                        active: aktiv == Some(id),
                        selected: lib.selection().contains(id.0),
                        rect,
                        widget_id: tile_widgets::widget_id(&test_id),
                    };
                    draw(ui, lib, &f, &mut out);
                }
            });
        }
    });
    let offset = o.state.clamped_offset().y;
    let nutzer = (angefordert.is_none() && (offset - alt).abs() > 0.5).then_some(now);
    lib.note_drawn(
        GridLayout {
            cols,
            row_h: g.item_h + g.gap,
            view_h: o.inner_rect.height(),
        },
        offset,
        sichtbar,
        nutzer,
        g.thumb_px,
    );
    out
}

/// Zeichnet das Raster; liefert die Aktionen.
pub fn show_grid(
    ui: &mut Ui,
    lib: &mut LibraryState<egui::TextureHandle>,
    tile_size: u32,
    now: Millis,
) -> Vec<TileAction> {
    let breite = (ui.available_width() - SCROLLBAR).max(1.0);
    let kachel = tile_size as f32;
    let cols = grid_columns(breite, kachel, GAP);
    let w = kachel.min(breite);
    let px = crate::catalog_bridge::thumb_io::device_px(kachel, ui.ctx().pixels_per_point());
    show_virtual(
        ui,
        lib,
        now,
        Geometry {
            container: ids::IMAGE_GRID,
            cols,
            item_w: w,
            item_h: w * 0.75 + CONTROLS_H,
            gap: GAP,
            thumb_px: px,
        },
        draw_tile,
    )
}

/// Eine Kachel.
fn draw_tile(
    ui: &mut Ui,
    lib: &mut LibraryState<egui::TextureHandle>,
    f: &Frame,
    out: &mut Vec<TileAction>,
) {
    let TileFrame { row, rect } = tile_frame(ui, lib, f, ids::image_tile(f.id), out);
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
    let bild = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width() * 0.75));
    let tex_hash = lib.textures.get(id).map(|t| t.edit_hash);
    tile::paint_thumb(
        ui,
        bild,
        row.as_ref(),
        id,
        lib.textures.get(id),
        tile::dimmed(row.as_ref()),
    );
    // Labelbalken unten im Bild, dann der Schaerfe-Rahmen (N11, F14: der
    // Rahmen endet mit Label 2 px ueber dem Balken, beide ueberlappen nie).
    let label = row.as_ref().and_then(|r| r.meta.color_label);
    let balken = sharpness_mark::label_bar_rect(bild);
    if let Some(l) = label {
        ui.painter().rect_filled(balken, 0, label_color(l));
    }
    let urteil = row.as_ref().map(|r| r.sharpness).unwrap_or_default();
    sharpness_mark::paint_frame(
        ui.painter(),
        sharpness_mark::frame_rect(bild, label.is_some()),
        urteil,
    );
    // Checkbox oben links.
    let cb = Rect::from_min_size(bild.min + vec2(4.0, 4.0), vec2(24.0, 24.0));
    if tile::checkbox(ui, cb, id, &name, f.selected, f.active) {
        out.push(TileAction::ToggleSelect(id));
    }
    let Some(r) = row.as_ref() else {
        return;
    };
    // Schaerfe-Symbol oben rechts (nur scharf/unscharf).
    let symbol = sharpness_mark::description(r.sharpness).is_some();
    sharpness_mark::paint_icon(
        ui,
        sharpness_mark::icon_corner(bild),
        r.sharpness,
        &ids::tile_sharpness(id),
    );
    // ⚑ oben rechts bei „Ausgewählt“ (mit Symbol links daneben).
    if r.meta.flag == ImageFlag::Pick {
        ui.painter().text(
            sharpness_mark::flag_anchor(bild, symbol),
            Align2::RIGHT_TOP,
            strings::META_FLAG_GLYPH,
            FontId::proportional(16.0),
            theme::AMBER,
        );
    }
    // Knoten des Labelbalkens (gezeichnet oben).
    if let Some(l) = label {
        tile::node(ui, balken, Role::Label, l.name(), &ids::tile_label_bar(id));
    }
    // Abzeichen rechts der Checkbox, vor dem Schaerfe-Symbol.
    let abzeichen = tile::badges(r, tex_hash);
    tile::paint_badges(
        ui,
        bild.min + vec2(32.0, 6.0),
        sharpness_mark::badge_max_x(bild),
        &abzeichen,
    );
    // Name (gekuerzt, Tooltip = voller Name).
    let name_rect = Rect::from_min_size(
        pos2(rect.min.x, bild.max.y + NAME_TOP),
        vec2(rect.width(), NAME_H),
    );
    let mut zeile = ui.new_child(UiBuilder::new().max_rect(name_rect));
    zeile.add(
        egui::Label::new(
            egui::RichText::new(&r.file_name)
                .size(12.0)
                .color(theme::STONE_200),
        )
        .truncate(),
    );
    // Meta-Steuerung.
    let meta_rect = Rect::from_min_size(
        pos2(rect.min.x, name_rect.max.y + ROW_GAP),
        vec2(rect.width(), META_H),
    );
    let mut zeile = ui.new_child(
        UiBuilder::new()
            .max_rect(meta_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let prefix = ids::tile_prefix(id);
    let picker = lib.pickers.entry(id).or_default();
    if let Some(p) = tile::meta_row(&mut zeile, &prefix, Some(r), f.active, picker) {
        out.push(TileAction::Meta(id, p));
    }
    // Bearbeiten / Entfernen.
    let knopf_rect = Rect::from_min_size(
        pos2(rect.min.x, meta_rect.max.y + ROW_GAP),
        vec2(rect.width(), BUTTONS_H),
    );
    let mut zeile = ui.new_child(
        UiBuilder::new()
            .max_rect(knopf_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let bestaetigen = lib.confirm_delete() == Some(id);
    tile::action_buttons(
        &mut zeile,
        id,
        &r.file_name,
        false,
        f.active,
        bestaetigen,
        out,
    );
}
