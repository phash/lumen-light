//! Oberflaeche des Marketplace-Bereichs (Spec „App: UI“): Leiste mit
//! Sortierung und Genre, Raster mit Vorschaubildern, „Mehr laden“ am Ende,
//! Detail rechts mit grossem Vorschaubild und „Herunterladen“. Zeichnet nur;
//! jede Bedienung wird eine `MktAction` fuer `logic()`.

use egui::accesskit::Role;
use egui::{
    Align2, Color32, ComboBox, FontId, Id, Rect, RichText, Sense, Ui, WidgetInfo, pos2, vec2,
};
use lumen_core::profile_groups::{GroupKey, groups};
use lumen_net::Sort;
use lumen_net::wire::PresetSummary;

use super::previews::{PreviewSize, Slot};
use super::state::{GENRES, MarketplaceState, MktAction, Phase, date_text, genre_label};
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Karte: Breite, Bildhoehe, Textzeilen.
const CARD_W: f32 = 220.0;
const CARD_IMG_H: f32 = 147.0;
const CARD_TEXT_H: f32 = 40.0;
/// Breite des Detailbereichs.
const DETAIL_W: f32 = 360.0;

type State = MarketplaceState<egui::TextureHandle>;

/// Zeichnet den Bereich. `can_download`: Katalog offen.
pub fn show(ui: &mut Ui, s: &State, can_download: bool) -> Vec<MktAction> {
    let mut out = Vec::new();
    if let Some(p) = s.detail() {
        egui::Panel::right("lumen-mkt-detail")
            .exact_size(DETAIL_W)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(theme::STONE_900)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ui, |ui| detail(ui, s, p, can_download, &mut out));
    }
    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(theme::STONE_950)
                .inner_margin(egui::Margin::same(16)),
        )
        .show(ui, |ui| {
            toolbar(ui, s, &mut out);
            notices(ui, s, &mut out);
            ui.add_space(6.0);
            body(ui, s, &mut out);
        });
    out
}

fn toolbar(ui: &mut Ui, s: &State, out: &mut Vec<MktAction>) {
    ui.horizontal(|ui| {
        for (sort, text, id) in [
            (
                Sort::New,
                strings::MARKETPLACE_SORT_NEW,
                ids::MARKETPLACE_SORT_NEW,
            ),
            (
                Sort::Popular,
                strings::MARKETPLACE_SORT_POPULAR,
                ids::MARKETPLACE_SORT_POPULAR,
            ),
        ] {
            let an = s.sort() == sort;
            let r = ui.add(egui::Button::selectable(an, text));
            ui.ctx()
                .accesskit_node_builder(r.id, |n| n.set_selected(an));
            a11y::set_test_id(ui.ctx(), r.id, id);
            if r.clicked() && !an {
                out.push(MktAction::Sort(sort));
            }
        }
        ui.add_space(12.0);
        let aktuell = s
            .genre()
            .map_or(strings::MARKETPLACE_GENRE_ALL, genre_label);
        let mut wahl = None;
        let r = ComboBox::from_id_salt("lumen-mkt-genre")
            .selected_text(aktuell)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(s.genre().is_none(), strings::MARKETPLACE_GENRE_ALL)
                    .clicked()
                    && s.genre().is_some()
                {
                    wahl = Some(None);
                }
                for g in GENRES {
                    let an = s.genre() == Some(g);
                    if ui.selectable_label(an, genre_label(g)).clicked() && !an {
                        wahl = Some(Some(g.to_owned()));
                    }
                }
            });
        let id = r.response.id;
        ui.ctx().accesskit_node_builder(id, |n| {
            n.set_label(strings::MARKETPLACE_GENRE_LABEL);
        });
        a11y::set_test_id(ui.ctx(), id, ids::MARKETPLACE_GENRE);
        if let Some(g) = wahl {
            out.push(MktAction::Genre(g));
        }
    });
}

fn notices(ui: &mut Ui, s: &State, out: &mut Vec<MktAction>) {
    if s.too_old() {
        let r = ui.label(RichText::new(strings::MARKETPLACE_TOO_OLD).color(theme::AMBER_300));
        a11y::set_test_id(ui.ctx(), r.id, ids::MARKETPLACE_TOO_OLD);
    }
    if let Some(n) = s.notice() {
        ui.horizontal(|ui| {
            let farbe = if n.error {
                theme::RED_300
            } else {
                theme::STONE_200
            };
            let r = ui.label(RichText::new(&n.text).color(farbe));
            a11y::set_test_id(ui.ctx(), r.id, ids::MARKETPLACE_NOTICE);
            a11y::set_live(ui.ctx(), r.id, egui::accesskit::Live::Polite);
            // Eigenes Label: „Schließen“ allein waere neben dem Detail doppelt.
            let b = ui.small_button(strings::MARKETPLACE_NOTICE_CLOSE);
            a11y::set_test_id(ui.ctx(), b.id, ids::MARKETPLACE_NOTICE_CLOSE);
            if b.clicked() {
                out.push(MktAction::DismissNotice);
            }
        });
    }
}

fn body(ui: &mut Ui, s: &State, out: &mut Vec<MktAction>) {
    match s.phase() {
        Phase::Error(text) => {
            ui.vertical(|ui| {
                let r = ui.label(RichText::new(text).color(theme::RED_300));
                a11y::set_test_id(ui.ctx(), r.id, ids::MARKETPLACE_ERROR);
                a11y::set_live(ui.ctx(), r.id, egui::accesskit::Live::Polite);
                let b = ui.button(strings::MARKETPLACE_RETRY);
                a11y::set_test_id(ui.ctx(), b.id, ids::MARKETPLACE_RETRY);
                if b.clicked() {
                    out.push(MktAction::Retry);
                }
            });
        }
        Phase::Idle | Phase::Loading if s.items().is_empty() => {
            ui.label(RichText::new(strings::MARKETPLACE_LOADING).color(theme::STONE_400));
        }
        _ if s.items().is_empty() => {
            ui.label(RichText::new(strings::MARKETPLACE_EMPTY).color(theme::STONE_400));
        }
        _ => grid(ui, s, out),
    }
}

fn grid(ui: &mut Ui, s: &State, out: &mut Vec<MktAction>) {
    let flaeche = ui.available_rect_before_wrap();
    let cid = Id::unique("lumen-mkt-grid");
    let c = ui.interact(flaeche, cid, Sense::hover());
    c.widget_info(|| WidgetInfo::labeled(Role::List, true, strings::MARKETPLACE_GRID_LABEL));
    ui.ctx().accesskit_node_builder(cid, |b| {
        b.set_role(Role::List);
        b.set_size_of_set(s.items().len());
    });
    a11y::set_test_id(ui.ctx(), cid, ids::MARKETPLACE_GRID);
    egui::ScrollArea::vertical()
        .id_salt("lumen-mkt-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut sichtbar = Vec::new();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
                for p in s.items() {
                    if card(ui, s, p, out) {
                        sichtbar.push(p.id);
                    }
                }
            });
            // Nur Aenderungen melden: `logic()` holt Vorschauen sichtbarer Karten.
            if sichtbar != s.visible() {
                out.push(MktAction::Visible(sichtbar));
            }
            ui.add_space(12.0);
            if s.next_cursor().is_some() {
                let text = if s.loading_more() {
                    strings::MARKETPLACE_LOADING_MORE
                } else {
                    strings::MARKETPLACE_MORE
                };
                let b = ui.add_enabled(!s.loading_more(), egui::Button::new(text));
                a11y::set_test_id(ui.ctx(), b.id, ids::MARKETPLACE_MORE);
                if b.clicked() {
                    out.push(MktAction::More);
                }
            }
        });
}

/// Zeichnet eine Karte; `true` = sichtbar.
fn card(ui: &mut Ui, s: &State, p: &PresetSummary, out: &mut Vec<MktAction>) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(CARD_W, CARD_IMG_H + CARD_TEXT_H), Sense::hover());
    let sichtbar = ui.is_rect_visible(rect);
    let id = Id::unique(("lumen-mkt-card", p.id));
    let r = ui.interact(rect, id, Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &p.name));
    a11y::set_test_id(ui.ctx(), id, &ids::marketplace_card(p.id));
    let gewaehlt = s.detail().is_some_and(|d| d.id == p.id);
    ui.ctx()
        .accesskit_node_builder(id, |n| n.set_selected(gewaehlt));
    let bild = Rect::from_min_size(rect.min, vec2(CARD_W, CARD_IMG_H));
    paint_preview(ui, s, p, bild, PreviewSize::Card);
    let painter = ui.painter();
    if gewaehlt || r.has_focus() || r.hovered() {
        painter.rect_stroke(
            rect,
            4.0,
            egui::Stroke::new(theme::FOCUS_RING_WIDTH, theme::AMBER),
            egui::StrokeKind::Inside,
        );
    }
    painter.text(
        pos2(rect.min.x + 4.0, bild.max.y + 4.0),
        Align2::LEFT_TOP,
        &p.name,
        FontId::proportional(14.0),
        theme::STONE_200,
    );
    painter.text(
        pos2(rect.min.x + 4.0, bild.max.y + 22.0),
        Align2::LEFT_TOP,
        format!(
            "{}{}",
            strings::MARKETPLACE_AUTHOR_PREFIX,
            p.author.display_name
        ),
        FontId::proportional(12.0),
        theme::STONE_400,
    );
    if r.clicked() {
        out.push(MktAction::OpenDetail(p.id));
    }
    sichtbar
}

/// Vorschaubild eingepasst in `area` (Seitenverhaeltnis bleibt), sonst
/// Platzhalter. Das Detail zeigt bis zum grossen Bild die Karten-Vorschau.
fn paint_preview(ui: &Ui, s: &State, p: &PresetSummary, area: Rect, size: PreviewSize) {
    let painter = ui.painter();
    painter.rect_filled(area, 4.0, theme::STONE_900);
    let mut slot = s.previews.get((p.id, size));
    if size == PreviewSize::Detail && !matches!(slot, Some(Slot::Ready { .. })) {
        slot = s.previews.get((p.id, PreviewSize::Card)).or(slot);
    }
    match slot {
        Some(Slot::Ready { tex, w, h }) => {
            let sw = area.width() / *w as f32;
            let sh = area.height() / *h as f32;
            let k = sw.min(sh);
            let size = vec2(*w as f32 * k, *h as f32 * k);
            let r = Rect::from_center_size(area.center(), size);
            painter.image(
                tex.id(),
                r,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        Some(Slot::Failed) => {
            painter.text(
                area.center(),
                Align2::CENTER_CENTER,
                strings::MARKETPLACE_NO_PREVIEW,
                FontId::proportional(12.0),
                theme::STONE_500,
            );
        }
        None => {}
    }
}

fn detail(ui: &mut Ui, s: &State, p: &PresetSummary, can_download: bool, out: &mut Vec<MktAction>) {
    let r = ui
        .scope(|ui| {
            ui.horizontal(|ui| {
                ui.heading(&p.name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = ui.button(strings::MARKETPLACE_DETAIL_CLOSE);
                    a11y::set_test_id(ui.ctx(), b.id, ids::MARKETPLACE_DETAIL_CLOSE);
                    if b.clicked() {
                        out.push(MktAction::CloseDetail);
                    }
                });
            });
            let w = ui.available_width();
            let (bild, _) = ui.allocate_exact_size(vec2(w, w * 2.0 / 3.0), Sense::hover());
            paint_preview(ui, s, p, bild, PreviewSize::Detail);
            ui.add_space(6.0);
            if let Some(g) = &p.genre {
                ui.label(RichText::new(genre_label(g)).color(theme::AMBER_300));
            }
            if let Some(d) = &p.description {
                ui.label(d);
            }
            ui.label(format!(
                "{}{}",
                strings::MARKETPLACE_AUTHOR_PREFIX,
                p.author.display_name
            ));
            ui.label(format!(
                "{}{}",
                strings::MARKETPLACE_PUBLISHED_PREFIX,
                date_text(&p.published_at)
            ));
            ui.label(format!(
                "{}{}",
                strings::MARKETPLACE_DOWNLOADS_PREFIX,
                p.downloads
            ));
            let namen: Vec<&str> = p
                .groups
                .iter()
                .map(|g| {
                    GroupKey::from_wire(g)
                        .and_then(|k| groups().iter().find(|x| x.key == k))
                        .map_or(g.as_str(), |x| x.label.as_str())
                })
                .collect();
            if !namen.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "{}{}",
                        strings::MARKETPLACE_GROUPS_PREFIX,
                        namen.join(", ")
                    ))
                    .color(theme::STONE_400),
                );
            }
            if p.schema_version > lumen_net::PRESET_SCHEMA_VERSION {
                let r = ui.label(RichText::new(strings::MARKETPLACE_NEWER).color(theme::AMBER_300));
                a11y::set_test_id(ui.ctx(), r.id, ids::MARKETPLACE_NEWER);
            }
            ui.add_space(8.0);
            let text = if s.downloading() {
                strings::MARKETPLACE_DOWNLOADING
            } else {
                strings::MARKETPLACE_DOWNLOAD
            };
            let mut b = ui.add_enabled(can_download && !s.downloading(), egui::Button::new(text));
            if !can_download {
                b = b.on_disabled_hover_text(strings::MARKETPLACE_DOWNLOAD_NO_CATALOG);
            }
            a11y::set_test_id(ui.ctx(), b.id, ids::MARKETPLACE_DOWNLOAD);
            if b.clicked() {
                out.push(MktAction::Download(p.id));
            }
        })
        .response;
    a11y::set_group(ui.ctx(), r.id, &p.name);
    a11y::set_test_id(ui.ctx(), r.id, ids::MARKETPLACE_DETAIL);
}
