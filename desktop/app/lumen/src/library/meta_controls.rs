//! Meta-Steuerung (Spec N6 „Meta-Steuerung“): Sterne, Farblabel und
//! Markierung exakt wie Web `frontend/src/library/MetaControls.tsx`, genutzt
//! in Kachel (`tile-{id}`), Listenzeile (`row-{id}`) und Stapelleiste
//! (`batch`). Gemischter Stapelwert = `None`: nichts gedrueckt, ein Klick
//! setzt immer (kein Umschalten). `focusable = false` nimmt die Knoepfe aus
//! der Tab-Reihenfolge (A64, Roving Fokus im Raster). Jede Funktion liefert
//! den neuen Wert des Klicks dieses Frames; Schreiben macht der Aufrufer.

use egui::{Align2, Color32, Frame, Key, Modifiers, Order, Popup, Stroke, Ui, vec2};
use lumen_core::library::meta::{ColorLabel, ImageFlag, MAX_RATING, rating_text};

use super::tile_widgets::{self, Spec, glyph_button, text_button, widget_id};
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Kantenlaenge der Knoepfe (`h-6 w-6`).
const EDGE: f32 = 24.0;
/// Kantenlaenge der Farbknoepfe im Menue (`h-7 w-7`).
const MENU_EDGE: f32 = 28.0;

/// Gelb der Sterne und der Auswahl-Markierung (`amber-300`).
const AMBER: Color32 = theme::AMBER_300;
/// Leerer Stern (`stone-600`).
const STONE_600: Color32 = Color32::from_rgb(0x57, 0x53, 0x4e);
/// Abgelehnt aktiv (`red-400`).
const RED_400: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);

/// Farbe eines Labels (`COLOR_LABELS[].swatch`, Tailwind-Werte); auch fuer
/// den Labelbalken der Kachel.
pub fn label_color(l: ColorLabel) -> Color32 {
    match l {
        // red-500, yellow-400, emerald-500, sky-500, violet-500
        ColorLabel::Red => Color32::from_rgb(0xef, 0x44, 0x44),
        ColorLabel::Yellow => Color32::from_rgb(0xfa, 0xcc, 0x15),
        ColorLabel::Green => Color32::from_rgb(0x10, 0xb9, 0x81),
        ColorLabel::Blue => Color32::from_rgb(0x0e, 0xa5, 0xe9),
        ColorLabel::Purple => Color32::from_rgb(0x8b, 0x5c, 0xf6),
    }
}

/// Sterne `{prefix}-star-1..5` (Gruppe „Bewertung“); `show_clear` zeigt
/// `{prefix}-star-0` „Keine Sterne“ (Stapelleiste). Klick auf den aktuellen
/// Stern setzt 0.
pub fn star_rating(
    ui: &mut Ui,
    prefix: &str,
    value: Option<u8>,
    show_clear: bool,
    focusable: bool,
) -> Option<u8> {
    let mut out = None;
    ui.horizontal(|ui| {
        a11y::set_group(ui.ctx(), ui.unique_id(), strings::META_RATING_GROUP);
        ui.spacing_mut().item_spacing.x = 0.0;
        for n in 1..=MAX_RATING {
            let gefuellt = value.is_some_and(|v| n <= v);
            let aktuell = value == Some(n);
            let name = rating_text(n);
            let tooltip = if aktuell {
                format!("{name}{}", strings::META_STAR_AGAIN_SUFFIX)
            } else {
                name.clone()
            };
            let id = ids::meta_star(prefix, n);
            let zeichen = if gefuellt {
                strings::META_STAR_FILLED
            } else {
                strings::META_STAR_EMPTY
            };
            let r = glyph_button(
                ui,
                EDGE,
                zeichen,
                |hover| match (gefuellt, hover) {
                    (true, _) => AMBER,
                    (false, true) => theme::AMBER_200.gamma_multiply(0.7),
                    (false, false) => STONE_600,
                },
                &Spec {
                    test_id: &id,
                    label: &name,
                    tooltip: Some(&tooltip),
                    pressed: Some(aktuell),
                    expanded: None,
                    focusable,
                },
            );
            if r.clicked() {
                out = Some(if aktuell { 0 } else { n });
            }
        }
        if show_clear {
            ui.add_space(4.0);
            let id = ids::meta_star(prefix, 0);
            let r = text_button(
                ui,
                EDGE,
                strings::META_STAR_CLEAR,
                &Spec {
                    test_id: &id,
                    label: strings::META_STAR_CLEAR,
                    tooltip: None,
                    pressed: None,
                    expanded: None,
                    focusable,
                },
            );
            if r.clicked() {
                out = Some(0);
            }
        }
    });
    out
}

/// Zustand eines Farblabel-Menues, je Ausloeser einer (Aufrufer haelt ihn).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickerState {
    pub open: bool,
    /// Ziel der Fokus-Rueckgabe nach Wahl oder Esc (der Ausloeser).
    pub return_focus: Option<egui::Id>,
}

impl PickerState {
    /// Menue zu; `refocus` gibt den Fokus an den Ausloeser zurueck (Wahl,
    /// Esc), Klick ausserhalb nicht (Web).
    fn close(&mut self, ui: &Ui, popup_id: egui::Id, refocus: bool) {
        self.open = false;
        Popup::close_id(ui.ctx(), popup_id);
        if refocus && let Some(f) = self.return_focus {
            ui.memory_mut(|m| m.request_focus(f));
        }
    }
}

/// Farbpunkt eines Labels bzw. gestrichelter Kreis ohne Label.
fn swatch(p: &egui::Painter, center: egui::Pos2, radius: f32, l: Option<ColorLabel>) {
    match l {
        Some(l) => {
            p.circle_filled(center, radius, label_color(l));
        }
        None => {
            // `border border-dashed border-stone-500`: 8 Boegen.
            let n = 8;
            for i in 0..n {
                let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
                let a1 = a0 + std::f32::consts::TAU / n as f32 * 0.55;
                let punkt = |a: f32| center + vec2(a.cos(), a.sin()) * radius;
                p.line_segment([punkt(a0), punkt(a1)], Stroke::new(1.0, theme::STONE_500));
            }
        }
    }
}

/// Farblabel: Ausloeser `{prefix}-label` („Farblabel: Rot“ / „Farblabel:
/// keins“, `expanded`), Menue `{prefix}-label-menu` (Gruppe „Farblabel
/// wählen“) mit `{prefix}-label-{farbe}` und `{prefix}-label-none` „Keins“.
/// `value`: `None` = gemischt (nichts gedrueckt), `Some(None)` = kein Label.
/// Ergebnis `Some(None)` = Label loeschen. Das offene Menue steht in der
/// egui-Popup-Ablage, darum setzt `input::context_from` `popup_open`
/// (sperrt Einzeltasten); Esc schliesst und wird verbraucht, Klick
/// ausserhalb schliesst, die Wahl schliesst und gibt den Fokus zurueck.
pub fn color_label_picker(
    ui: &mut Ui,
    prefix: &str,
    value: Option<Option<ColorLabel>>,
    focusable: bool,
    state: &mut PickerState,
) -> Option<Option<ColorLabel>> {
    color_label_picker_opts(
        ui,
        prefix,
        value,
        focusable,
        state,
        PickerOptions::default(),
    )
}

/// Optionen des Farblabel-Menues (Web `triggerLabel`, `menuBelow`; Task 15,
/// Stapelleiste).
#[derive(Clone, Copy, Debug, Default)]
pub struct PickerOptions<'a> {
    /// Fester Name des Ausloesers statt „Farblabel: …“.
    pub trigger_label: Option<&'a str>,
    /// Menue unter statt ueber dem Ausloeser.
    pub menu_below: bool,
}

/// `color_label_picker` mit Optionen.
pub fn color_label_picker_opts(
    ui: &mut Ui,
    prefix: &str,
    value: Option<Option<ColorLabel>>,
    focusable: bool,
    state: &mut PickerState,
    opts: PickerOptions<'_>,
) -> Option<Option<ColorLabel>> {
    let ctx = ui.ctx().clone();
    let menu_test_id = ids::meta_label_menu(prefix);
    let popup_id = widget_id(&menu_test_id);
    // Ein anderes Menue (Menueleiste, zweiter Ausloeser) hat uebernommen.
    if state.open && Popup::is_any_open(&ctx) && !Popup::is_id_open(&ctx, popup_id) {
        state.open = false;
    }
    let aktuell = value.flatten();
    let (name, tooltip) = match aktuell {
        Some(l) => (
            format!("{}{}", strings::META_LABEL_TRIGGER_PREFIX, l.name()),
            format!("{}{}", strings::META_LABEL_TOOLTIP_PREFIX, l.name()),
        ),
        None => (
            strings::META_LABEL_TRIGGER_NONE.to_owned(),
            strings::META_LABEL_CHOOSE.to_owned(),
        ),
    };
    let name = opts.trigger_label.map_or(name, str::to_owned);
    let trigger_test_id = ids::meta_label(prefix);
    let trigger = tile_widgets::button(
        ui,
        vec2(EDGE, EDGE),
        &Spec {
            test_id: &trigger_test_id,
            label: &name,
            tooltip: Some(&tooltip),
            pressed: None,
            expanded: Some(state.open),
            focusable,
        },
        |p, rect, _| swatch(p, rect.center(), 6.0, aktuell),
    );
    if trigger.clicked() {
        if state.open {
            state.close(ui, popup_id, false);
        } else {
            state.open = true;
            state.return_focus = Some(trigger.id);
        }
    }
    if !state.open {
        return None;
    }
    Popup::open_id(&ctx, popup_id);
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.close(ui, popup_id, true);
        return None;
    }

    let mut out = None;
    // Ueber dem Ausloeser, rechtsbuendig (`bottom-full right-0 mb-1`);
    // `menuBelow`: darunter, linksbuendig (`top-full left-0 mt-1`).
    let (pivot, pos) = if opts.menu_below {
        (
            Align2::LEFT_TOP,
            trigger.rect.left_bottom() + vec2(0.0, 4.0),
        )
    } else {
        (
            Align2::RIGHT_BOTTOM,
            trigger.rect.right_top() - vec2(0.0, 4.0),
        )
    };
    let area = egui::Area::new(popup_id)
        .order(Order::Foreground)
        .pivot(pivot)
        .fixed_pos(pos)
        .show(&ctx, |ui| {
            Frame::new()
                .fill(theme::STONE_900)
                .stroke(Stroke::new(1.0, theme::STONE_700))
                .inner_margin(4.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        a11y::set_test_id(ui.ctx(), ui.unique_id(), &menu_test_id);
                        a11y::set_group(ui.ctx(), ui.unique_id(), strings::META_LABEL_CHOOSE);
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for l in ColorLabel::ALL {
                            let id = ids::meta_label_option(prefix, Some(l));
                            let gedrueckt = value == Some(Some(l));
                            let r = tile_widgets::button(
                                ui,
                                vec2(MENU_EDGE, MENU_EDGE),
                                &Spec {
                                    test_id: &id,
                                    label: l.name(),
                                    tooltip: Some(l.name()),
                                    pressed: Some(gedrueckt),
                                    expanded: None,
                                    focusable: true,
                                },
                                |p, rect, hover| {
                                    if gedrueckt {
                                        p.rect_filled(rect, 0, theme::STONE_700);
                                    } else if hover {
                                        p.rect_filled(rect, 0, theme::STONE_800);
                                    }
                                    swatch(p, rect.center(), 7.0, Some(l));
                                },
                            );
                            if r.clicked() {
                                out = Some(Some(l));
                            }
                        }
                        let id = ids::meta_label_option(prefix, None);
                        let r = text_button(
                            ui,
                            MENU_EDGE,
                            strings::META_LABEL_NONE,
                            &Spec {
                                test_id: &id,
                                label: strings::META_LABEL_NONE,
                                tooltip: None,
                                pressed: Some(value == Some(None)),
                                expanded: None,
                                focusable: true,
                            },
                        );
                        if r.clicked() {
                            out = Some(None);
                        }
                    });
                });
        });
    if out.is_some() {
        state.close(ui, popup_id, true);
        return out;
    }
    // Klick ausserhalb von Menue und Ausloeser schliesst (`mousedown`).
    let aussen = ui.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|p| !area.response.rect.contains(p) && !trigger.rect.contains(p))
    });
    if aussen {
        state.close(ui, popup_id, false);
    }
    None
}

/// Markierung: `{prefix}-pick` „Ausgewählt“, `{prefix}-reject` „Abgelehnt“
/// (Gruppe „Markierung“); Klick auf die aktive Markierung setzt `none`;
/// `show_none` zeigt `{prefix}-unflag` „Markierung entfernen“.
pub fn flag_buttons(
    ui: &mut Ui,
    prefix: &str,
    value: Option<ImageFlag>,
    show_none: bool,
    focusable: bool,
) -> Option<ImageFlag> {
    let mut out = None;
    ui.horizontal(|ui| {
        a11y::set_group(ui.ctx(), ui.unique_id(), strings::META_FLAG_GROUP);
        ui.spacing_mut().item_spacing.x = 0.0;
        let knoepfe = [
            (
                ImageFlag::Pick,
                ids::meta_pick(prefix),
                strings::META_FLAG_GLYPH,
                strings::META_PICK_TOOLTIP,
                AMBER,
            ),
            (
                ImageFlag::Reject,
                ids::meta_reject(prefix),
                strings::META_REJECT_GLYPH,
                strings::META_REJECT_TOOLTIP,
                RED_400,
            ),
        ];
        for (flag, id, zeichen, tooltip, aktiv_farbe) in knoepfe {
            let aktiv = value == Some(flag);
            let r = glyph_button(
                ui,
                EDGE,
                zeichen,
                |hover| match (aktiv, hover) {
                    (true, _) => aktiv_farbe,
                    (false, true) => theme::STONE_200,
                    (false, false) => theme::STONE_500,
                },
                &Spec {
                    test_id: &id,
                    label: flag.name(),
                    tooltip: Some(tooltip),
                    pressed: Some(aktiv),
                    expanded: None,
                    focusable,
                },
            );
            if r.clicked() {
                out = Some(if aktiv { ImageFlag::None } else { flag });
            }
        }
        if show_none {
            ui.add_space(4.0);
            let id = ids::meta_unflag(prefix);
            let r = text_button(
                ui,
                EDGE,
                strings::META_UNFLAG,
                &Spec {
                    test_id: &id,
                    label: strings::META_UNFLAG,
                    tooltip: None,
                    pressed: None,
                    expanded: None,
                    focusable,
                },
            );
            if r.clicked() {
                out = Some(ImageFlag::None);
            }
        }
    });
    out
}
