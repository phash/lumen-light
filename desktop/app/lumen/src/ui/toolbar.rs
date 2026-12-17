//! Werkzeugleiste (Spec „Werkzeugleiste (N3-Umfang)“, N4 „Werkzeugleiste“):
//! Overlay unten ueber die volle Viewport-Breite (24 px Abstand), Gruppen
//! wie im Web per `justify-between` verteilt (`EditorToolbar.tsx:93`).
//! Gruppe 1 Ansicht links (mit dem Crop-Umschalter nach Bypass), Gruppe 2
//! Masken in der Mitte (eine Zeile je `MaskKind::ALL`), Gruppe 3 Aktionen
//! rechts. Presets (N7 Task 12) nur mit Bild im Editor und Katalog
//! (`CommandEnv::has_presets`), sonst nicht da; Marketplace und Export gibt
//! es hier nicht, auch nicht ausgegraut.
//!
//! Jeder Knopf liefert seine Befehls-ID; die App loest sie ueber
//! `CommandBus::dispatch` aus. Freigeschaltet ist ein Knopf genau dann, wenn
//! der Bus den Befehl freigibt (plus Verlauf bzw. laufender Readback).
//! Symbole (Auge, Pipette, Pfeile) sind Vektorformen, keine Schriftzeichen.

use egui::accesskit::Role;
use egui::{
    Align, Button, Color32, Frame, Key, Layout, Margin, Pos2, Rect, Sense, Shape, Stroke, Ui,
    UiBuilder, WidgetInfo, epaint::CubicBezierShape, pos2, vec2,
};
use lumen_core::editor::keys::cmd;
use lumen_core::mask::MaskKind;

use super::viewport::ViewUi;
use super::{HistoryAvail, a11y, ids};
use crate::commands::{CommandBus, CommandEnv, add_mask_command};
use crate::{strings, theme};

/// Abstand der Leiste zum Viewport-Rand (Web `left-6 right-6 bottom-6`).
pub const MARGIN: f32 = 24.0;
/// Hoehe einer Knopfgruppe.
pub const HEIGHT: f32 = 34.0;
/// Groesse eines Symbolknopfes.
const ICON_BUTTON: [f32; 2] = [32.0, 26.0];

/// Vektorsymbol eines Knopfes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Eye,
    Pipette,
    Undo,
    Redo,
}

/// Ein Knopf der Leiste.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolButton {
    pub command: &'static str,
    /// Sichtbarer Text; leer bei Symbolknoepfen.
    pub text: String,
    /// Eigenes AccessKit-Label (Symbolknoepfe, „?“); `None` = der sichtbare
    /// Text ist das Label (Zoom „100 %“, Auto-Ton …).
    pub label: Option<&'static str>,
    pub tooltip: &'static str,
    pub test_id: &'static str,
    pub icon: Option<Icon>,
    pub enabled: bool,
    /// Umschalter: `Some(an)`; normale Knoepfe `None`.
    pub selected: Option<bool>,
    /// Bypass: wirkt solange gehalten, nicht per Klick.
    pub hold: bool,
    /// Abzeichen statt Knopf (N7 Task 15 „Vorschau“): nicht bedienbar,
    /// `tooltip` als Titel und AccessKit-Beschreibung.
    pub badge: bool,
    /// AccessKit-Zusatz hinter dem sichtbaren Text (Zoom „, Vorschau“).
    pub a11y_suffix: Option<&'static str>,
    /// AccessKit-Beschreibung (Begruendung eines ausgeschalteten Knopfs).
    pub description: Option<&'static str>,
}

/// Zoom-Anzeige ab 100 % (N7 Task 15, Manuel O4 = a).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomPreview {
    /// Physische Pixel je Pixel der vollen Ausgabe (`view::full_scale`).
    pub full_scale: f64,
    /// Abzeichen „Vorschau“: ab 1,0 und Proxy kleiner als die Quelle.
    pub badge: bool,
    /// Knopf „In der Lupe 1:1 prüfen“: ab 1,0.
    pub loupe_button: bool,
}

/// Inhalt der Leiste.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarModel {
    /// Gruppe 1 Ansicht (links).
    pub view: Vec<ToolButton>,
    /// Gruppe 2 Masken (Mitte), eine Zeile je `MaskKind::ALL`.
    pub masks: Vec<ToolButton>,
    /// Gruppe 3 Aktionen (rechts).
    pub actions: Vec<ToolButton>,
}

/// Zeile der Gruppe 2 je Maskenart: (Text, Tooltip, Test-ID). Eine spaetere
/// Art fuegt eine Zeile hinzu (der `match` erzwingt sie).
pub const fn mask_button_row(kind: MaskKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        MaskKind::Linear => (
            strings::TOOLBAR_LINEAR_MASK,
            strings::TOOLBAR_LINEAR_MASK_TOOLTIP,
            ids::EDITOR_LINEAR_MASK_TOGGLE,
        ),
        MaskKind::Radial => (
            strings::TOOLBAR_RADIAL_MASK,
            strings::TOOLBAR_RADIAL_MASK_TOOLTIP,
            ids::EDITOR_RADIAL_MASK_TOGGLE,
        ),
    }
}

/// Zoom-Text „100 %“.
pub fn zoom_text(zoom: f64) -> String {
    let prozent = if zoom.is_finite() {
        (zoom * 100.0).round() as i64
    } else {
        100
    };
    format!("{prozent}{}", strings::TOOLBAR_ZOOM_SUFFIX)
}

impl ToolbarModel {
    pub fn new(
        bus: &CommandBus,
        env: &CommandEnv,
        history: HistoryAvail,
        view: &ViewUi,
        auto_busy: bool,
        bypass: bool,
    ) -> Self {
        let an = |c: &str| bus.is_enabled(c, env);
        let knopf = |command: &'static str,
                     text: &str,
                     label: Option<&'static str>,
                     tooltip: &'static str,
                     test_id: &'static str,
                     icon: Option<Icon>,
                     enabled: bool| ToolButton {
            command,
            text: text.to_owned(),
            label,
            tooltip,
            test_id,
            icon,
            enabled,
            selected: None,
            hold: false,
            badge: false,
            a11y_suffix: None,
            description: None,
        };
        let verschoben = view.view.zoom != 1.0 || view.view.pan != [0.0, 0.0];
        let mut bypass_knopf = knopf(
            cmd::VIEW_BYPASS_ON,
            "",
            Some(strings::TOOLBAR_BYPASS),
            strings::TOOLBAR_BYPASS_TOOLTIP,
            ids::EDITOR_BYPASS,
            Some(Icon::Eye),
            an(cmd::VIEW_BYPASS_ON),
        );
        bypass_knopf.selected = Some(bypass);
        bypass_knopf.hold = true;
        let mut vergleich = knopf(
            cmd::VIEW_COMPARE,
            strings::TOOLBAR_COMPARE,
            None,
            strings::TOOLBAR_COMPARE_TOOLTIP,
            ids::EDITOR_COMPARE_TOGGLE,
            None,
            an(cmd::VIEW_COMPARE),
        );
        vergleich.selected = Some(view.compare);
        let mut pipette = knopf(
            cmd::VIEW_WB_PICKER,
            "",
            Some(strings::TOOLBAR_WB_PICKER),
            strings::TOOLBAR_WB_PICKER_TOOLTIP,
            ids::EDITOR_WB_PICKER,
            Some(Icon::Pipette),
            an(cmd::VIEW_WB_PICKER),
        );
        pipette.selected = Some(view.wb_picker);
        // Crop nach Bypass (Web-Reihenfolge `EditorToolbar.tsx:121`); das
        // Label ist der sichtbare Text wie im Web.
        let mut crop = knopf(
            cmd::GEOMETRY_CROP_TOGGLE,
            if view.crop_mode {
                strings::TOOLBAR_CROP_DONE
            } else {
                strings::TOOLBAR_CROP
            },
            None,
            strings::TOOLBAR_CROP_TOOLTIP,
            ids::EDITOR_CROP_TOGGLE,
            None,
            an(cmd::GEOMETRY_CROP_TOGGLE),
        );
        crop.selected = Some(view.crop_mode);
        let zoom = zoom_text(view.view.zoom);
        let view_group = vec![
            bypass_knopf,
            crop,
            knopf(
                cmd::EDIT_AUTO_TONE,
                strings::TOOLBAR_AUTO_TONE,
                None,
                strings::TOOLBAR_AUTO_TONE_TOOLTIP,
                ids::EDITOR_AUTO_TONE,
                None,
                an(cmd::EDIT_AUTO_TONE) && !auto_busy,
            ),
            knopf(
                cmd::EDIT_AUTO_WB,
                strings::TOOLBAR_AUTO_WB,
                None,
                strings::TOOLBAR_AUTO_WB_TOOLTIP,
                ids::EDITOR_AUTO_WB,
                None,
                an(cmd::EDIT_AUTO_WB) && !auto_busy,
            ),
            vergleich,
            pipette,
            knopf(
                cmd::VIEW_RESET,
                &zoom,
                None,
                strings::TOOLBAR_ZOOM_TOOLTIP,
                ids::EDITOR_RESET_VIEW,
                None,
                an(cmd::VIEW_RESET) && verschoben,
            ),
            knopf(
                cmd::EDIT_UNDO,
                "",
                Some(strings::TOOLBAR_UNDO),
                strings::TOOLBAR_UNDO_TOOLTIP,
                ids::EDITOR_UNDO,
                Some(Icon::Undo),
                an(cmd::EDIT_UNDO) && history.can_undo,
            ),
            knopf(
                cmd::EDIT_REDO,
                "",
                Some(strings::TOOLBAR_REDO),
                strings::TOOLBAR_REDO_TOOLTIP,
                ids::EDITOR_REDO,
                Some(Icon::Redo),
                an(cmd::EDIT_REDO) && history.can_redo,
            ),
        ];
        let mut actions = vec![knopf(
            cmd::HELP_SHORTCUTS,
            strings::TOOLBAR_HELP,
            Some(strings::TOOLBAR_HELP_LABEL),
            strings::TOOLBAR_HELP_TOOLTIP,
            ids::EDITOR_HELP,
            None,
            an(cmd::HELP_SHORTCUTS),
        )];
        // Presets nach der Hilfe wie im Web (`EditorToolbar.tsx`); ohne Bild
        // versteckt (Spec „Presets im Editor“).
        if env.has_presets {
            actions.push(knopf(
                cmd::PRESETS_OPEN,
                strings::PRESETS_TITLE,
                None,
                strings::PRESETS_TOOLTIP,
                ids::EDITOR_PRESETS,
                None,
                an(cmd::PRESETS_OPEN),
            ));
        }
        // Freischaltung inkl. Kontingent je Art kommt aus dem Bus.
        let masks = MaskKind::ALL
            .into_iter()
            .map(|kind| {
                let (text, tooltip, test_id) = mask_button_row(kind);
                let c = add_mask_command(kind);
                knopf(c, text, None, tooltip, test_id, None, an(c))
            })
            .collect();
        ToolbarModel {
            view: view_group,
            masks,
            actions,
        }
    }

    /// Zoom ab 100 % (N7 Task 15): hinter der Zoom-Anzeige das Abzeichen
    /// „Vorschau“ (AccessKit-Name der Anzeige mit „, Vorschau“) und der Knopf
    /// „In der Lupe 1:1 prüfen“; `off` = Begruendung, wenn der Befehl aus
    /// ist. Ohne `preview` bleibt die Leiste wie sie ist.
    pub fn with_zoom_preview(
        mut self,
        bus: &CommandBus,
        env: &CommandEnv,
        preview: Option<ZoomPreview>,
        off: Option<&'static str>,
    ) -> Self {
        let Some(p) = preview else {
            return self;
        };
        let Some(pos) = self
            .view
            .iter()
            .position(|k| k.test_id == ids::EDITOR_RESET_VIEW)
        else {
            return self;
        };
        let leer = ToolButton {
            command: cmd::VIEW_LOUPE_1TO1,
            text: String::new(),
            label: None,
            tooltip: "",
            test_id: "",
            icon: None,
            enabled: false,
            selected: None,
            hold: false,
            badge: false,
            a11y_suffix: None,
            description: None,
        };
        let mut neu = Vec::new();
        if p.badge {
            if let Some(z) = self.view.get_mut(pos) {
                z.a11y_suffix = Some(strings::TOOLBAR_ZOOM_PREVIEW_A11Y);
            }
            neu.push(ToolButton {
                text: strings::ZOOM_PREVIEW.to_owned(),
                tooltip: strings::ZOOM_PREVIEW_TITLE,
                test_id: ids::EDITOR_ZOOM_PREVIEW,
                badge: true,
                description: Some(strings::ZOOM_PREVIEW_TITLE),
                ..leer.clone()
            });
        }
        if p.loupe_button {
            let an = bus.is_enabled(cmd::VIEW_LOUPE_1TO1, env);
            let grund = off.filter(|_| !an);
            neu.push(ToolButton {
                text: strings::CMD_LOUPE_1TO1.to_owned(),
                tooltip: grund.unwrap_or(strings::CMD_LOUPE_1TO1),
                test_id: ids::EDITOR_LOUPE_1TO1,
                enabled: an,
                description: grund,
                ..leer
            });
        }
        let rest = self.view.split_off(pos + 1);
        self.view.extend(neu);
        self.view.extend(rest);
        self
    }

    /// Alle Knoepfe in Zeichenreihenfolge.
    pub fn buttons(&self) -> impl Iterator<Item = &ToolButton> {
        self.view.iter().chain(&self.masks).chain(&self.actions)
    }
}

/// Ergebnis eines Frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToolbarOutput {
    /// Befehl eines geklickten Knopfes.
    pub command: Option<&'static str>,
    /// Der Bypass-Knopf wird gehalten (Zeiger auf dem Knopf gedrueckt oder
    /// Leertaste/Enter bei Fokus, `EditorToolbar.tsx:80-106`).
    pub bypass_hold: bool,
}

/// Zeichnet ein Symbol in `r` (Strichfarbe `farbe`).
fn paint_icon(ui: &Ui, icon: Icon, r: Rect, farbe: Color32) {
    let p = ui.painter();
    let c = r.center();
    let s = Stroke::new(1.6, farbe);
    match icon {
        Icon::Eye => {
            // Auge wie das Web-SVG: zwei Boegen, Pupille.
            let (w, h) = (8.0, 5.0);
            let links = c + vec2(-w, 0.0);
            let rechts = c + vec2(w, 0.0);
            for dy in [-h, h] {
                p.add(CubicBezierShape::from_points_stroke(
                    [
                        links,
                        c + vec2(-w * 0.45, dy * 1.3),
                        c + vec2(w * 0.45, dy * 1.3),
                        rechts,
                    ],
                    false,
                    Color32::TRANSPARENT,
                    s,
                ));
            }
            p.circle_stroke(c, 2.4, s);
        }
        Icon::Pipette => {
            // Schraeger Stiel mit Kolben oben rechts.
            let spitze = c + vec2(-6.0, 6.0);
            let hals = c + vec2(2.0, -2.0);
            p.line_segment([spitze, hals], Stroke::new(2.0, farbe));
            p.circle_filled(c + vec2(4.0, -4.0), 3.2, farbe);
            p.line_segment([c + vec2(-0.5, -5.5), c + vec2(5.5, 0.5)], s);
        }
        Icon::Undo | Icon::Redo => {
            // Bogen mit Pfeilspitze (wie ↶ / ↷).
            let spiegel = if icon == Icon::Undo { 1.0 } else { -1.0 };
            let punkt = |x: f32, y: f32| -> Pos2 { c + vec2(x * spiegel, y) };
            let bogen = CubicBezierShape::from_points_stroke(
                [
                    punkt(-5.0, -1.0),
                    punkt(-2.0, -7.0),
                    punkt(7.0, -6.0),
                    punkt(6.0, 3.0),
                ],
                false,
                Color32::TRANSPARENT,
                s,
            );
            p.add(bogen);
            let spitze = punkt(-5.0, -1.0);
            p.add(Shape::convex_polygon(
                vec![spitze, punkt(-7.5, -5.0), punkt(-1.5, -3.5)],
                farbe,
                Stroke::NONE,
            ));
        }
    }
}

/// Abzeichen (N7 Task 15 „Vorschau“): Text auf Bernstein-Rahmen, Titel als
/// Tooltip und AccessKit-Beschreibung, nicht fokussierbar.
fn badge(ui: &mut Ui, k: &ToolButton) {
    ui.add_space(4.0);
    let r = ui
        .add(
            egui::Label::new(egui::RichText::new(k.text.as_str()).color(theme::AMBER))
                .selectable(false),
        )
        .on_hover_text(k.tooltip);
    ui.painter().rect_stroke(
        r.rect.expand2(vec2(4.0, 2.0)),
        3,
        Stroke::new(1.0, theme::AMBER),
        egui::StrokeKind::Outside,
    );
    ui.add_space(4.0);
    if let Some(d) = k.description {
        ui.ctx()
            .accesskit_node_builder(r.id, |n| n.set_description(d.to_owned()));
    }
    a11y::set_test_id(ui.ctx(), r.id, k.test_id);
}

/// Ein Knopf; liefert (geklickt, gehalten).
fn button(ui: &mut Ui, k: &ToolButton) -> (bool, bool) {
    if k.badge {
        badge(ui, k);
        return (false, false);
    }
    let mut b = if k.icon.is_some() {
        Button::new("").min_size(vec2(ICON_BUTTON[0], ICON_BUTTON[1]))
    } else {
        Button::new(k.text.as_str()).min_size(vec2(0.0, ICON_BUTTON[1]))
    };
    if let Some(sel) = k.selected {
        b = b.selected(sel);
    }
    if k.hold {
        // Ziehen gehoert dem Knopf, nicht dem Viewport darunter (sonst
        // schwenkt Halten mit Bewegung das Bild).
        b = b.sense(Sense::click_and_drag());
    }
    let mut r = ui.add_enabled(k.enabled, b).on_hover_text(k.tooltip);
    if let Some(d) = k.description {
        r = r.on_disabled_hover_text(d);
    }
    if let Some(icon) = k.icon {
        let farbe = if !k.enabled {
            theme::STONE_500
        } else if k.selected == Some(true) {
            theme::AMBER
        } else {
            theme::STONE_200
        };
        paint_icon(ui, icon, r.rect, farbe);
    }
    if let Some(label) = k.label {
        let (enabled, selected) = (k.enabled, k.selected);
        r.widget_info(move || match selected {
            Some(s) => WidgetInfo::selected(Role::Button, enabled, s, label),
            None => WidgetInfo::labeled(Role::Button, enabled, label),
        });
    } else if let Some(zusatz) = k.a11y_suffix {
        // Name = sichtbarer Text + Zusatz („400 %, Vorschau“).
        let (enabled, name) = (k.enabled, format!("{}{zusatz}", k.text));
        r.widget_info(move || WidgetInfo::labeled(Role::Button, enabled, name.as_str()));
    }
    if let Some(d) = k.description {
        ui.ctx()
            .accesskit_node_builder(r.id, |n| n.set_description(d.to_owned()));
    }
    a11y::set_test_id(ui.ctx(), r.id, k.test_id);
    // Fokus-Rueckgabe nach einem Dialog (z. B. `editor-presets`).
    a11y::serve_focus_wish(ui.ctx(), &r, k.test_id);
    let gehalten = k.hold
        && k.enabled
        && ((r.is_pointer_button_down_on() && r.contains_pointer()) || key_hold(ui, &r));
    (r.clicked() && !k.hold, gehalten)
}

/// Halten per Tastatur (`EditorToolbar.tsx:80-106`): Leertaste/Enter
/// gedrueckt (ohne Wiederholung) bei Fokus haelt; Loslassen, Fokusverlust
/// des Knopfes oder des Fensters (egui leert dann `keys_down`) loest.
fn key_hold(ui: &Ui, r: &egui::Response) -> bool {
    let merker = r.id.with("lumen-key-hold");
    let mut halten = ui.data(|d| d.get_temp::<bool>(merker)).unwrap_or(false);
    if r.has_focus() {
        let druck = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: Key::Space | Key::Enter,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        });
        halten |= druck;
        if !ui.input(|i| i.key_down(Key::Space) || i.key_down(Key::Enter)) {
            halten = false;
        }
    } else {
        halten = false;
    }
    ui.data_mut(|d| d.insert_temp(merker, halten));
    halten
}

/// Eine Knopfgruppe mit Hintergrund (Web `bg-stone-900/80 border-stone-700`);
/// liefert ihr Rechteck.
fn group(ui: &mut Ui, knoepfe: &[ToolButton], out: &mut ToolbarOutput) -> Rect {
    super::pointer_shield(ui, |ui| group_frame(ui, knoepfe, out));
    ui.min_rect()
}

fn group_frame(ui: &mut Ui, knoepfe: &[ToolButton], out: &mut ToolbarOutput) {
    Frame::new()
        .fill(theme::STONE_900.gamma_multiply(0.85))
        .stroke(Stroke::new(1.0, theme::STONE_700))
        .corner_radius(4)
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for k in knoepfe {
                    let (klick, halten) = button(ui, k);
                    if klick {
                        out.command = out.command.or(Some(k.command));
                    }
                    out.bypass_hold |= halten;
                }
            });
        });
}

/// Zeichnet die Leiste unten in `area` (Viewport).
pub fn show(ui: &mut Ui, area: Rect, model: &ToolbarModel) -> ToolbarOutput {
    let mut out = ToolbarOutput::default();
    let streifen = Rect::from_min_max(
        pos2(area.left() + MARGIN, area.bottom() - MARGIN - HEIGHT),
        pos2(area.right() - MARGIN, area.bottom() - MARGIN),
    );
    if !streifen.is_positive() {
        return out;
    }
    let mut links = ui.new_child(
        UiBuilder::new()
            .max_rect(streifen)
            .layout(Layout::left_to_right(Align::Max)),
    );
    let r1 = group(&mut links, &model.view, &mut out);
    // Gruppe 2 zwischen 1 und 3 zentriert (`justify-between`). Gezeichnet
    // wird in Tab-Reihenfolge 1, 2, 3; Breite von Gruppe 2 und linker Rand
    // von Gruppe 3 kommen daher aus dem vorigen Frame (egui-Daten).
    let merker = egui::Id::unique("lumen-toolbar-g2");
    let (breite, rechts_frei) = ui
        .data(|d| d.get_temp::<(f32, f32)>(merker))
        .unwrap_or((0.0, streifen.right()));
    let luecke_l = r1.right() + 8.0;
    let luecke_r = rechts_frei.min(streifen.right()) - 8.0;
    let x = ((luecke_l + luecke_r - breite) / 2.0).max(luecke_l);
    let mut mitte = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(pos2(x, streifen.top()), streifen.max))
            .layout(Layout::left_to_right(Align::Max)),
    );
    let r2 = group(&mut mitte, &model.masks, &mut out);
    let mut rechts = ui.new_child(
        UiBuilder::new()
            .max_rect(streifen)
            .layout(Layout::right_to_left(Align::Max)),
    );
    let r3 = group(&mut rechts, &model.actions, &mut out);
    let neu = (r2.width(), r3.left());
    if neu != (breite, rechts_frei) {
        ui.data_mut(|d| d.insert_temp(merker, neu));
        ui.ctx().request_repaint();
    }
    out
}
