//! Schaerfe-Overlay der Lupe und des Vergleichs (Plan N7 Task 7c, Spec
//! „Schärfe-Overlay“): Zustand `SharpnessView` (ein Zustand fuer Lupe und
//! Vergleich, nicht in `settings.toml`), Messung je Bild (`Sharpness`),
//! Schluessel des Overlays je Platz (`OverlayKey`, nur bei Bedarf neu) und
//! die kleinen Zeichenhelfer (Knopf, Status, Legende).
//!
//! Gemessen wird nur auf `Full` (`PrepareJob::Sharpness` auf
//! `lumen-loupe-prep`, direkt nach der sigma-Schaetzung); vor `Full` gibt es
//! kein Overlay, nur den Status.

use std::sync::Arc;

use egui::{Align2, Color32, FontId, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use lumen_core::editor::keys::cmd;
use lumen_gpu::{
    CIVIDIS, Geometry, NO_STRUCTURE_ALPHA, NO_STRUCTURE_GRAY, NOISE_CLASSES, NoiseModel,
    OverlayMode, SharpnessMap,
};
use lumen_raw::Rgb16Image;

use super::{LoupeImage, Reach};
use crate::library::tile_widgets::{self, Spec};
use crate::ui::a11y;
use crate::{strings, theme};

/// Schaerfe-Anzeige (Spec „Bedienung“): Aus -> Kanten -> Heatmap -> Aus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SharpnessView {
    #[default]
    Off,
    Edges,
    Heatmap,
}

impl SharpnessView {
    /// Naechster Zustand reihum.
    pub fn next(self) -> Self {
        match self {
            SharpnessView::Off => SharpnessView::Edges,
            SharpnessView::Edges => SharpnessView::Heatmap,
            SharpnessView::Heatmap => SharpnessView::Off,
        }
    }

    /// Darstellung des Overlay-Passes (`None` = aus).
    pub fn mode(self) -> Option<OverlayMode> {
        match self {
            SharpnessView::Off => None,
            SharpnessView::Edges => Some(OverlayMode::Edges),
            SharpnessView::Heatmap => Some(OverlayMode::Heatmap),
        }
    }

    /// Name der Knoepfe `loupe-sharpness`/`compare-sharpness`.
    pub fn name(self) -> &'static str {
        match self {
            SharpnessView::Off => strings::SHARPNESS_OFF,
            SharpnessView::Edges => strings::SHARPNESS_EDGES,
            SharpnessView::Heatmap => strings::SHARPNESS_HEATMAP,
        }
    }

    /// Ansage in `library-announce` beim Wechsel auf diesen Zustand.
    pub fn announcement(self) -> &'static str {
        match self {
            SharpnessView::Off => strings::SHARPNESS_ANNOUNCE_OFF,
            SharpnessView::Edges => strings::SHARPNESS_EDGES,
            SharpnessView::Heatmap => strings::SHARPNESS_HEATMAP,
        }
    }

    /// Befehl `builtin.loupe.sharpness_set_*` dieses Zustands (Radio im
    /// Menue).
    pub fn set_command(self) -> &'static str {
        match self {
            SharpnessView::Off => cmd::LOUPE_SHARPNESS_SET_OFF,
            SharpnessView::Edges => cmd::LOUPE_SHARPNESS_SET_EDGES,
            SharpnessView::Heatmap => cmd::LOUPE_SHARPNESS_SET_HEATMAP,
        }
    }

    /// Zielzustand eines Schaerfe-Befehls (`cycle` braucht den aktuellen).
    pub fn after_command(self, c: &str) -> Option<Self> {
        match c {
            cmd::LOUPE_SHARPNESS_CYCLE => Some(self.next()),
            cmd::LOUPE_SHARPNESS_SET_OFF => Some(SharpnessView::Off),
            cmd::LOUPE_SHARPNESS_SET_EDGES => Some(SharpnessView::Edges),
            cmd::LOUPE_SHARPNESS_SET_HEATMAP => Some(SharpnessView::Heatmap),
            _ => None,
        }
    }

    pub const ALL: [SharpnessView; 3] = [
        SharpnessView::Off,
        SharpnessView::Edges,
        SharpnessView::Heatmap,
    ];
}

/// Ist `c` ein Schaerfe-Befehl?
pub fn is_command(c: &str) -> bool {
    SharpnessView::Off.after_command(c).is_some()
}

/// Wann das Overlay eines Platzes neu entsteht (Spec „Zeichnen“: nur bei
/// Bedarf): Darstellung, Ausgabegroesse, Geometrie, Messung (Adresse).
/// Bewertung, Regler ausser Geometrie und Blaettern aendern ihn nicht.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayKey {
    pub mode: OverlayMode,
    pub out: [u32; 2],
    pub geometry: Geometry,
    pub map: usize,
}

impl OverlayKey {
    pub fn new(
        mode: OverlayMode,
        out: [u32; 2],
        geometry: &Geometry,
        map: &Arc<SharpnessMap>,
    ) -> Self {
        OverlayKey {
            mode,
            out,
            geometry: geometry.clone(),
            map: Arc::as_ptr(map) as usize,
        }
    }
}

/// Messung eines Bildes im Fenster (Spec „Was gemessen wird“).
#[derive(Clone, Debug, Default)]
pub struct Sharpness {
    /// Ergebnis (~4,5 MB je Bild, gehalten wie der CPU-Proxy).
    pub map: Option<Arc<SharpnessMap>>,
    /// `Full` bis zum Ergebnis der sigma-Schaetzung (auch beim dritten
    /// Nachbarn, der `Full` sonst gleich verwirft); danach haelt ihn nur
    /// noch der Messauftrag.
    pub full: Option<Arc<Rgb16Image>>,
    /// Messauftrag gestellt (hoechstens einer je Bild im Fenster).
    pub sent: bool,
    /// Messung bzw. sigma-Schaetzung scheiterte (Ursache fuer den Status).
    pub failed: Option<SharpFail>,
    /// Overlay im Platz des Bildes (wandert mit `swap_slots`).
    pub overlay: Option<OverlayKey>,
    /// Der Overlay-Pass zu `overlay` scheiterte (kein neuer Versuch, bis
    /// sich der Schluessel aendert).
    pub overlay_err: bool,
}

/// Overlay-Zustand der Zoom-Kachel (Platz `Tile`).
#[derive(Clone, Debug, Default)]
pub struct ZoomSharpness {
    /// Die gezeigte Kachel kam mit Kanten-Maske in voller Aufloesung.
    pub mask: bool,
    /// Der laufende Kachel-Auftrag misst die Kachel-Maske mit.
    pub pending_mask: bool,
    /// Overlay der Kachel: Schluessel und Kachelrechteck.
    pub overlay: Option<(OverlayKey, [u32; 4])>,
    /// Der Overlay-Pass der Kachel scheiterte.
    pub mask_err: bool,
}

/// Rauschmodell, wenn die Schaetzung keins lieferte: sigma 0 in allen
/// Klassen, die Untergrenze `SIGMA_FLOOR` der Messung greift.
pub fn floor_noise(long_edge: u32) -> NoiseModel {
    NoiseModel {
        sigma: [[0.0; NOISE_CLASSES]; 3],
        ref_long_edge: long_edge.max(1),
    }
}

/// Warum ein Bild keine Schaerfemessung hat (Status-Text je Ursache).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharpFail {
    /// Die sigma-Schaetzung auf `Full` scheiterte.
    Noise,
    /// Die Messung selbst (GPU) scheiterte bzw. lieferte nichts.
    Measure,
}

/// Status `loupe-sharpness-status` eines Bildes bei eingeschalteter
/// Anzeige: `None` = Overlay da bzw. kommt gleich. Original nicht
/// dekodierbar bzw. Datei fehlt gewinnt vor den Messfehlern.
pub fn status(view: SharpnessView, i: &LoupeImage) -> Option<&'static str> {
    if view == SharpnessView::Off || i.sharp.map.is_some() {
        return None;
    }
    if i.failed.is_some() || matches!(i.reach, Reach::Missing | Reach::Offline) {
        return Some(strings::SHARPNESS_UNAVAILABLE);
    }
    Some(match i.sharp.failed {
        Some(SharpFail::Noise) => strings::SHARPNESS_NOISE_FAILED,
        Some(SharpFail::Measure) => strings::SHARPNESS_MEASURE_FAILED,
        None => strings::SHARPNESS_MEASURING,
    })
}

/// Hoehe der Knoepfe in den Kopfzeilen.
const BTN_H: f32 = 24.0;

/// Knopf `loupe-sharpness` bzw. `compare-sharpness` (Name = Zustand, Titel
/// „Schärfe-Anzeige umschalten (S)“, `aria-pressed` = an); `true` =
/// geklickt.
pub fn button(ui: &mut Ui, test_id: &str, view: SharpnessView) -> bool {
    let spec = Spec {
        test_id,
        label: view.name(),
        tooltip: Some(strings::SHARPNESS_TOGGLE_TITLE),
        pressed: Some(view != SharpnessView::Off),
        expanded: None,
        focusable: true,
    };
    let r = tile_widgets::text_button(ui, BTN_H, view.name(), &spec);
    ui.ctx().accesskit_node_builder(r.id, |n| {
        n.set_description(strings::SHARPNESS_TOGGLE_TITLE);
    });
    r.clicked()
}

/// Status oben links in der Bildflaeche (Status-Region, `aria-live`).
pub fn status_label(ui: &mut Ui, area: Rect, test_id: &str, text: &str, zeile: f32) {
    let mut kind = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(
                area.left_top() + vec2(8.0, 8.0 + zeile * 28.0),
                vec2((area.width() - 16.0).max(1.0), 24.0),
            ))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    egui::Frame::new()
        .fill(theme::STONE_900)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(&mut kind, |ui| {
            let r = ui.label(egui::RichText::new(text).color(theme::STONE_200));
            a11y::set_test_id(ui.ctx(), r.id, test_id);
            a11y::set_live(ui.ctx(), r.id, egui::accesskit::Live::Polite);
        });
}

/// Breite des Farbverlaufs der Legende.
const LEGEND_RAMP_W: f32 = 96.0;
/// Hoehe einer Legendenzeile.
const LEGEND_H: f32 = 22.0;

fn farbe(c: [f32; 3]) -> Color32 {
    let k = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(k(c[0]), k(c[1]), k(c[2]))
}

/// cividis bei t in [0, 1] (Stuetzpunkte wie der Shader, linear dazwischen).
fn cividis(t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0) * 2.0;
    let (a, b, f) = if t <= 1.0 {
        (CIVIDIS[0], CIVIDIS[1], t)
    } else {
        (CIVIDIS[1], CIVIDIS[2], t - 1.0)
    };
    farbe(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f))
}

/// Legende der Heatmap unten rechts in `area` (Spec: Farbverlauf
/// „unscharf … scharf“ plus graues Feld „keine Struktur“).
pub fn legend(ui: &mut Ui, area: Rect, test_id: &str) {
    let font = FontId::proportional(11.0);
    let breite = |t: &str| {
        ui.painter()
            .layout_no_wrap(t.to_owned(), font.clone(), theme::STONE_200)
            .size()
            .x
    };
    let w_lo = breite(strings::SHARPNESS_LEGEND_LOW);
    let w_hi = breite(strings::SHARPNESS_LEGEND_HIGH);
    let w_none = breite(strings::SHARPNESS_LEGEND_NONE);
    let w = 8.0 + w_lo + 6.0 + LEGEND_RAMP_W + 6.0 + w_hi + 14.0 + 14.0 + 4.0 + w_none + 8.0;
    let rect = Rect::from_min_size(
        pos2(area.right() - w - 8.0, area.bottom() - LEGEND_H - 8.0),
        vec2(w, LEGEND_H),
    );
    let p = ui.painter_at(area);
    p.rect_filled(rect, 3.0, theme::STONE_900);
    let mitte = rect.center().y;
    let mut x = rect.left() + 8.0;
    p.text(
        pos2(x, mitte),
        Align2::LEFT_CENTER,
        strings::SHARPNESS_LEGEND_LOW,
        font.clone(),
        theme::STONE_200,
    );
    x += w_lo + 6.0;
    // Verlauf in Streifen (egui hat keinen Verlaufspinsel).
    const STREIFEN: usize = 24;
    let sw = LEGEND_RAMP_W / STREIFEN as f32;
    for k in 0..STREIFEN {
        let t = (k as f32 + 0.5) / STREIFEN as f32;
        let r = Rect::from_min_size(pos2(x + k as f32 * sw, mitte - 6.0), vec2(sw + 0.5, 12.0));
        p.rect_filled(r, 0.0, cividis(t));
    }
    x += LEGEND_RAMP_W + 6.0;
    p.text(
        pos2(x, mitte),
        Align2::LEFT_CENTER,
        strings::SHARPNESS_LEGEND_HIGH,
        font.clone(),
        theme::STONE_200,
    );
    x += w_hi + 14.0;
    let grau = (NO_STRUCTURE_GRAY * 255.0).round() as u8;
    let a = (NO_STRUCTURE_ALPHA * 255.0).round() as u8;
    p.rect_filled(
        Rect::from_min_size(pos2(x, mitte - 6.0), vec2(12.0, 12.0)),
        0.0,
        Color32::from_rgba_unmultiplied(grau, grau, grau, a),
    );
    x += 14.0 + 4.0;
    p.text(
        pos2(x, mitte),
        Align2::LEFT_CENTER,
        strings::SHARPNESS_LEGEND_NONE,
        font,
        theme::STONE_200,
    );
    let r = ui.interact(
        rect,
        egui::Id::unique(("lumen-sharpness-legend", test_id)),
        Sense::hover(),
    );
    let name = format!(
        "{}, {}, {}",
        strings::SHARPNESS_LEGEND_LOW,
        strings::SHARPNESS_LEGEND_HIGH,
        strings::SHARPNESS_LEGEND_NONE
    );
    r.widget_info(move || WidgetInfo::labeled(egui::accesskit::Role::Group, true, name.as_str()));
    a11y::set_test_id(ui.ctx(), r.id, test_id);
}

/// Zeichnet ein Overlay `tex` ueber `rect` (Bildrechteck; das Overlay hat
/// die Groesse der Ausgabe).
pub fn paint_overlay(ui: &Ui, clip: Rect, tex: egui::TextureId, rect: Rect, uv: Rect) {
    ui.painter_at(clip).image(tex, rect, uv, Color32::WHITE);
}
