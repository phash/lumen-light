//! Filterleiste (Spec N6 „Filterleiste“, exakt Web `FilterBar.tsx`: Texte,
//! Reihenfolge, Test-IDs), Logik aus `lumen_core::library::filter`. Nur
//! Zeichnen; Aenderungen kommen als `FilterAction` zurueck, die App fragt neu
//! ab, leert Sticky und schreibt `settings.toml` entprellt.

use egui::accesskit::Role;
use egui::{ComboBox, RichText, Slider, Ui, vec2};
use lumen_core::library::filter::{
    COLOR_LABEL_FILTER_ORDER, ColorLabelFilter, FlagFilter, ImageSort, LibraryFilter,
};
use lumen_core::library::meta::ColorLabel;
use lumen_core::library::sharpness::SharpnessFilter;
use lumen_core::library::view_prefs::{LibraryView, TILE_MAX, TILE_MIN, TILE_STEP};

use super::meta_controls::label_color;
use super::tile_widgets::{self, Spec};
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Was die Leiste ausloest.
#[derive(Clone, Debug, PartialEq)]
pub enum FilterAction {
    /// Neuer Filter (Sortierung eingeschlossen).
    Filter(LibraryFilter),
    View(LibraryView),
    TileSize(u32),
}

/// Sichtbar, wenn geladen und (Bilder da oder Filter aktiv)
/// (`Library.tsx:384-385`).
pub fn visible(loaded: bool, n_ids: usize, filter: &LibraryFilter) -> bool {
    loaded && (n_ids > 0 || filter.is_active())
}

/// Optionen der Mindestbewertung (Wert, Text).
pub const RATING_OPTIONS: [(u8, &str); 6] = [
    (0, strings::FILTER_RATING_ALL),
    (1, strings::FILTER_RATING_1),
    (2, strings::FILTER_RATING_2),
    (3, strings::FILTER_RATING_3),
    (4, strings::FILTER_RATING_4),
    (5, strings::FILTER_RATING_5),
];

/// Text einer Markierung.
pub fn flag_text(f: FlagFilter) -> &'static str {
    match f {
        FlagFilter::All => strings::FILTER_FLAG_ALL,
        FlagFilter::Pick => strings::FILTER_FLAG_PICK,
        FlagFilter::None => strings::FILTER_FLAG_NONE,
        FlagFilter::Reject => strings::FILTER_FLAG_REJECT,
    }
}

/// Text eines Schaerfe-Filters (N11: „alle“, „scharf“, „unscharf“,
/// „ungeprüft“).
pub fn sharpness_text(f: SharpnessFilter) -> &'static str {
    match f {
        SharpnessFilter::All => strings::FILTER_SHARPNESS_ALL,
        SharpnessFilter::Sharp => strings::SHARPNESS_SHARP,
        SharpnessFilter::Unsharp => strings::SHARPNESS_UNSHARP,
        SharpnessFilter::Unchecked => strings::FILTER_SHARPNESS_UNCHECKED,
    }
}

/// Text einer Sortierung.
pub fn sort_text(s: ImageSort) -> &'static str {
    match s {
        ImageSort::CreatedDesc => strings::SORT_CREATED_DESC,
        ImageSort::CreatedAsc => strings::SORT_CREATED_ASC,
        ImageSort::RatingDesc => strings::SORT_RATING_DESC,
        ImageSort::NameAsc => strings::SORT_NAME_ASC,
    }
}

/// Farbe eines Label-Filters (`None` = „Ohne Label“).
pub fn filter_color(f: ColorLabelFilter) -> Option<ColorLabel> {
    match f {
        ColorLabelFilter::Red => Some(ColorLabel::Red),
        ColorLabelFilter::Yellow => Some(ColorLabel::Yellow),
        ColorLabelFilter::Green => Some(ColorLabel::Green),
        ColorLabelFilter::Blue => Some(ColorLabel::Blue),
        ColorLabelFilter::Purple => Some(ColorLabel::Purple),
        ColorLabelFilter::None => None,
    }
}

/// Umschalten eines Labels, Ergebnis in `COLOR_LABEL_FILTER_ORDER` (Web
/// `toggleLabel`).
pub fn toggle_label(current: &[ColorLabelFilter], l: ColorLabelFilter) -> Vec<ColorLabelFilter> {
    let an = !current.contains(&l);
    COLOR_LABEL_FILTER_ORDER
        .into_iter()
        .filter(|x| if *x == l { an } else { current.contains(x) })
        .collect()
}

/// „Filter zurücksetzen“: Filter weg, Sortierung bleibt.
pub fn reset(f: &LibraryFilter) -> LibraryFilter {
    LibraryFilter {
        sort: f.sort,
        ..LibraryFilter::default()
    }
}

/// Beschriftung ueber einem Element (`text-xs text-stone-400`).
fn caption(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).small().color(theme::STONE_400));
}

/// Auswahlfeld mit Test-ID; Name = Beschriftung.
fn select<V: PartialEq + Copy>(
    ui: &mut Ui,
    test_id: &str,
    caption_text: &'static str,
    current: V,
    options: &[(V, &str)],
) -> Option<V> {
    let mut out = None;
    ui.vertical(|ui| {
        caption(ui, caption_text);
        let text = options
            .iter()
            .find(|(v, _)| *v == current)
            .map_or("", |(_, t)| *t);
        let r = ComboBox::from_id_salt(("lumen-filter", test_id.to_owned()))
            .selected_text(text)
            .show_ui(ui, |ui| {
                for (v, t) in options {
                    if ui.selectable_label(*v == current, *t).clicked() && *v != current {
                        out = Some(*v);
                    }
                }
            });
        let id = r.response.id;
        ui.ctx()
            .accesskit_node_builder(id, |n| n.set_label(caption_text));
        a11y::set_test_id(ui.ctx(), id, test_id);
    });
    out
}

/// Zeichnet die Leiste.
pub fn show(
    ui: &mut Ui,
    filter: &LibraryFilter,
    view: LibraryView,
    tile_size: u32,
) -> Option<FilterAction> {
    let mut out = None;
    let r = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 4.0);
        let rating: Vec<(u8, &str)> = RATING_OPTIONS.to_vec();
        if let Some(v) = select(
            ui,
            ids::FILTER_MIN_RATING,
            strings::FILTER_RATING_CAPTION,
            filter.min_rating,
            &rating,
        ) {
            out = Some(FilterAction::Filter(LibraryFilter {
                min_rating: v,
                ..filter.clone()
            }));
        }
        // Farblabel: 5 Farben + „Ohne Label“.
        ui.vertical(|ui| {
            caption(ui, strings::FILTER_LABEL_CAPTION);
            let g = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for l in COLOR_LABEL_FILTER_ORDER {
                    let an = filter.color_labels.contains(&l);
                    let r = match filter_color(l) {
                        Some(c) => {
                            let tid = ids::filter_label(c);
                            tile_widgets::button(
                                ui,
                                vec2(22.0, 22.0),
                                &Spec {
                                    test_id: &tid,
                                    label: c.name(),
                                    tooltip: Some(c.name()),
                                    pressed: Some(an),
                                    expanded: None,
                                    focusable: true,
                                },
                                |p, rect, hover| {
                                    if an {
                                        p.rect_filled(rect, 2, theme::STONE_700);
                                    } else if hover {
                                        p.rect_filled(rect, 2, theme::STONE_800);
                                    }
                                    p.circle_filled(rect.center(), 6.0, label_color(c));
                                },
                            )
                        }
                        None => {
                            let r = tile_widgets::text_button(
                                ui,
                                22.0,
                                strings::FILTER_LABEL_NONE,
                                &Spec {
                                    test_id: ids::FILTER_LABEL_NONE,
                                    label: strings::FILTER_LABEL_NONE,
                                    tooltip: Some(strings::FILTER_LABEL_NONE_TOOLTIP),
                                    pressed: Some(an),
                                    expanded: None,
                                    focusable: true,
                                },
                            );
                            if an {
                                ui.painter().rect_stroke(
                                    r.rect,
                                    2,
                                    egui::Stroke::new(1.0, theme::STONE_400),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            r
                        }
                    };
                    if r.clicked() {
                        out = Some(FilterAction::Filter(LibraryFilter {
                            color_labels: toggle_label(&filter.color_labels, l),
                            ..filter.clone()
                        }));
                    }
                }
            });
            a11y::set_group(ui.ctx(), g.response.id, strings::FILTER_LABEL_CAPTION);
        });
        let flags: Vec<(FlagFilter, &str)> = FlagFilter::ALL
            .iter()
            .map(|f| (*f, flag_text(*f)))
            .collect();
        if let Some(v) = select(
            ui,
            ids::FILTER_FLAG,
            strings::FILTER_FLAG_CAPTION,
            filter.flag,
            &flags,
        ) {
            out = Some(FilterAction::Filter(LibraryFilter {
                flag: v,
                ..filter.clone()
            }));
        }
        // N11: Schaerfe („alle“ = kein Filter; `reset` setzt „alle“).
        let schaerfe: Vec<(SharpnessFilter, &str)> = SharpnessFilter::ALL
            .iter()
            .map(|f| (*f, sharpness_text(*f)))
            .collect();
        if let Some(v) = select(
            ui,
            ids::FILTER_SHARPNESS,
            strings::FILTER_SHARPNESS_CAPTION,
            filter.sharpness,
            &schaerfe,
        ) {
            out = Some(FilterAction::Filter(LibraryFilter {
                sharpness: v,
                ..filter.clone()
            }));
        }
        let sorts: Vec<(ImageSort, &str)> =
            ImageSort::ALL.iter().map(|s| (*s, sort_text(*s))).collect();
        if let Some(v) = select(
            ui,
            ids::FILTER_SORT,
            strings::FILTER_SORT_CAPTION,
            filter.sort,
            &sorts,
        ) {
            out = Some(FilterAction::Filter(LibraryFilter {
                sort: v,
                ..filter.clone()
            }));
        }
        if filter.is_active() {
            let k = ui.button(RichText::new(strings::FILTER_RESET).small());
            a11y::set_test_id(ui.ctx(), k.id, ids::FILTER_RESET);
            if k.clicked() {
                out = Some(FilterAction::Filter(reset(filter)));
            }
        }
        // Ansicht Raster/Liste (Gruppe „Ansicht“).
        ui.vertical(|ui| {
            caption(ui, strings::VIEW_GROUP);
            let g = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (v, t, tid) in [
                    (
                        LibraryView::Grid,
                        strings::VIEW_GRID,
                        ids::LIBRARY_VIEW_GRID,
                    ),
                    (
                        LibraryView::List,
                        strings::VIEW_LIST,
                        ids::LIBRARY_VIEW_LIST,
                    ),
                ] {
                    let an = view == v;
                    let r = tile_widgets::text_button(
                        ui,
                        22.0,
                        t,
                        &Spec {
                            test_id: tid,
                            label: t,
                            tooltip: None,
                            pressed: Some(an),
                            expanded: None,
                            focusable: true,
                        },
                    );
                    if an {
                        ui.painter().rect_stroke(
                            r.rect,
                            2,
                            egui::Stroke::new(1.0, theme::STONE_400),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if r.clicked() && !an {
                        out = Some(FilterAction::View(v));
                    }
                }
            });
            a11y::set_group(ui.ctx(), g.response.id, strings::VIEW_GROUP);
        });
        if view == LibraryView::Grid {
            ui.vertical(|ui| {
                caption(ui, strings::TILE_SIZE);
                let mut wert = tile_size;
                let r = ui.add(
                    Slider::new(&mut wert, TILE_MIN..=TILE_MAX)
                        .step_by(f64::from(TILE_STEP))
                        .show_value(false),
                );
                let id = r.id;
                ui.ctx().accesskit_node_builder(id, |n| {
                    n.set_role(Role::Slider);
                    n.set_label(strings::TILE_SIZE);
                });
                a11y::set_test_id(ui.ctx(), id, ids::LIBRARY_TILE_SIZE);
                if wert != tile_size {
                    out = Some(FilterAction::TileSize(wert));
                }
            });
        }
    });
    a11y::set_group(ui.ctx(), r.response.id, strings::FILTER_BAR_LABEL);
    a11y::set_test_id(ui.ctx(), r.response.id, ids::LIBRARY_FILTER_BAR);
    out
}
