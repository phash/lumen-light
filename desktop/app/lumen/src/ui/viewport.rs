//! Viewport (Spec „Zoom und Schwenken“, „WB-Pipette“): zeichnet das Bild in
//! das eingepasste, gezoomte und verschobene Rechteck
//! (`lumen_core::editor::view`) und uebersetzt Mausrad, Pinch, Ziehen und
//! Pipetten-Klick. Zoom und Schwenk aendern nur die Zeichen-Transformation,
//! nie `dirty` (kein GPU-Render).

use egui::{
    Color32, CursorIcon, Event, Id, Painter, PointerButton, Rect, Sense, TextureId, Ui, Vec2, pos2,
};
use lumen_core::editor::overlay::{DragStart, HandleId};
use lumen_core::editor::view::{self, View};
use lumen_core::transform::AspectRatio;

use super::{a11y, compare, ids};

/// Ansichtszustand des Editors (Spec „Ansichtszustand“).
#[derive(Clone, Debug, PartialEq)]
pub struct ViewUi {
    pub view: View,
    /// Vergleichs-Split an.
    pub compare: bool,
    /// Split-Position 0..1, bleibt beim Bildwechsel.
    pub split_x: f64,
    /// WB-Pipette aktiv.
    pub wb_picker: bool,
    /// Crop-Modus (N4): gerendert wird mit Identitaets-Crop, nicht im
    /// Verlauf.
    pub crop_mode: bool,
    /// Seitenverhaeltnis des Zuschnitts, Sitzungszustand (Builder-Ruling 12:
    /// einzige Quelle; bleibt beim Bildwechsel).
    pub aspect: AspectRatio,
    /// Laufender Overlay-Zug: Griff und Zustand bei Zug-Beginn (jeder Zug
    /// rechnet absolut ab hier). Gesetzt bei Zug-Beginn, geloescht beim
    /// Loslassen und beim Bildwechsel.
    pub overlay_drag: Option<(HandleId, DragStart)>,
}

impl Default for ViewUi {
    fn default() -> Self {
        ViewUi {
            view: View::default(),
            compare: false,
            split_x: 0.5,
            wb_picker: false,
            crop_mode: false,
            aspect: AspectRatio::Free,
            overlay_drag: None,
        }
    }
}

impl ViewUi {
    /// Bildwechsel: Ansicht, Pipette, Vergleich und Crop-Modus
    /// zuruecksetzen (`Editor.tsx:745`), Split und Seitenverhaeltnis
    /// behalten.
    pub fn reset_for_new_image(&mut self) {
        self.view = View::default();
        self.wb_picker = false;
        self.compare = false;
        self.crop_mode = false;
        self.overlay_drag = None;
    }
}

/// Klemmt den Schwenk nach einem Groessenwechsel des Bildes (Crop-Modus
/// verlassen, Spec „Crop-Modus“): die Viewport-Mitte bleibt im Bildrechteck,
/// also `|pan| <= halbe Bildgroesse` je Achse bei gleichem Zoom. Der Zoom
/// bleibt; ein Schwenk innerhalb der Grenze bleibt unveraendert.
pub fn clamp_pan(v: View, viewport: Rect, image: [u32; 2]) -> View {
    let fit = view::fit_rect(to_core(viewport), image);
    // `max(0.0)` macht aus NaN 0 (`clamp` verlangt endliche Grenzen).
    let klemm = |i: usize| {
        let g = (fit.size[i] * v.zoom / 2.0).max(0.0);
        v.pan[i].clamp(-g, g)
    };
    View {
        zoom: v.zoom,
        pan: [klemm(0), klemm(1)],
    }
}

/// Was der Viewport zeigt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportInput {
    /// Nachher-Ziel (Proxy-Render, Drag-Render oder Vorschau) und Groesse.
    pub after: (TextureId, [u32; 2]),
    /// Groesse fuer das Einpassen (Proxy bzw. Vorschau; beim Ziehen die des
    /// vollen Proxys, damit das Rechteck nicht springt).
    pub layout_size: [u32; 2],
    /// Vorher-Ziel, nur mit Vergleich.
    pub before: Option<TextureId>,
    /// Altes Bild oder Fehler: abgedunkelt.
    pub dimmed: bool,
}

/// Ergebnis eines Frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewportOutput {
    /// Angezeigtes Bildrechteck.
    pub image_rect: Option<Rect>,
    /// Zoom-/Schwenkschritte (je einer meldet `Interaction`).
    pub interactions: u32,
    /// Pipetten-Klick im Bildrechteck: Bild-UV.
    pub picked: Option<[f64; 2]>,
    /// Der Vergleichsbalken hat den Fokus.
    pub bar_focused: bool,
}

/// egui-Rechteck -> `view::Rect`.
pub fn to_core(r: Rect) -> view::Rect {
    view::Rect {
        min: [f64::from(r.min.x), f64::from(r.min.y)],
        size: [f64::from(r.width()), f64::from(r.height())],
    }
}

fn from_core(r: view::Rect) -> Rect {
    Rect::from_min_size(
        pos2(r.min[0] as f32, r.min[1] as f32),
        Vec2::new(r.size[0] as f32, r.size[1] as f32),
    )
}

/// Feste Widget-ID des Viewports (Fokus, Schwenken, Pipette).
pub fn id() -> Id {
    Id::unique("lumen-viewport")
}

/// Meldet den Viewport an, bevor die Seitenleiste gezeichnet wird (Spec
/// „Fokus-Reihenfolge: Menüleiste, Viewport, Seitenleiste,
/// Werkzeugleiste“): egui ordnet Tab nach der Reihenfolge der Anmeldung, die
/// Seitenleiste muss aber vor dem zentralen Bereich stehen. `rect` ist der
/// Platz des zentralen Bereichs (rechts ohne Seitenleiste). Es gibt genau
/// diese eine Anmeldung: ein zweites `interact` mit derselben ID ohne
/// `FOCUSABLE` nimmt egui den Fokus wieder weg (`ignore_focus`), eines mit
/// `FOCUSABLE` reicht Tab sofort weiter.
pub fn register(ui: &mut Ui, rect: Rect) -> egui::Response {
    let resp = ui.interact(rect, id(), Sense::click_and_drag());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::accesskit::Role::Image,
            true,
            crate::strings::VIEWPORT_LABEL,
        )
    });
    a11y::set_test_id(ui.ctx(), resp.id, ids::EDITOR_CANVAS);
    resp
}

/// Zeichnet den Viewport in den ganzen verfuegbaren Platz; `resp` ist die
/// Anmeldung aus `register` (Klick, Ziehen, Fokus). `overlay` zeichnet die
/// Overlay-Ebene nach dem Bild und vor dem Vergleichsbalken (Spec „App“,
/// `ui/viewport.rs`) mit dem Bildrechteck dieses Frames.
pub fn show(
    ui: &mut Ui,
    vu: &mut ViewUi,
    input: &ViewportInput,
    resp: &egui::Response,
    overlay: &mut dyn FnMut(&Painter, view::Rect),
) -> ViewportOutput {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    let mut out = ViewportOutput::default();
    let vp = to_core(rect);
    let mitte = rect.center();
    let rel = |p: egui::Pos2| [f64::from(p.x - mitte.x), f64::from(p.y - mitte.y)];

    // Mausrad: ein Schritt je rohem Ereignis (nicht `smooth_scroll_delta`
    // und nicht `zoom_delta`, Spec), Modifikatoren egal. Pinch: echte
    // Gesten (`Event::Zoom`, Zwei-Finger-`multi_touch`).
    if ui.rect_contains_pointer(rect) {
        let (raeder, zooms, zeiger, touch) = ui.input(|i| {
            let mut raeder = Vec::new();
            let mut zooms = Vec::new();
            for e in &i.events {
                match e {
                    Event::MouseWheel { delta, .. } => raeder.push(f64::from(delta.y)),
                    Event::Zoom(f) => zooms.push(f64::from(*f)),
                    _ => {}
                }
            }
            (
                raeder,
                zooms,
                i.pointer.hover_pos(),
                i.multi_touch().filter(|m| m.num_touches >= 2),
            )
        });
        let anker = zeiger.map_or([0.0, 0.0], rel);
        for dy in raeder {
            let neu = vu.view.wheel(-dy, anker);
            if neu != vu.view {
                vu.view = neu;
                out.interactions += 1;
            }
        }
        for f in zooms {
            let neu = vu.view.zoom_at(f, anker);
            if neu != vu.view {
                vu.view = neu;
                out.interactions += 1;
            }
        }
        if let Some(t) = touch
            && t.zoom_delta != 1.0
        {
            let neu = vu.view.zoom_at(f64::from(t.zoom_delta), rel(t.center_pos));
            if neu != vu.view {
                vu.view = neu;
                out.interactions += 1;
            }
        }
    }

    // Ziehen schwenkt (nicht mit Pipette und nicht im Crop-Modus,
    // `Editor.tsx:1029`; Balken und Bedienelemente liegen darueber und
    // bekommen das Ziehen selbst). Zoom bleibt im Crop-Modus moeglich.
    let pinch = ui.input(|i| i.multi_touch().is_some_and(|m| m.num_touches >= 2));
    if !vu.wb_picker && !vu.crop_mode && !pinch && resp.dragged_by(PointerButton::Primary) {
        let d = resp.drag_delta();
        if d != Vec2::ZERO {
            vu.view = vu.view.pan_by([f64::from(d.x), f64::from(d.y)]);
            out.interactions += 1;
        }
    }

    let img_core = view::image_rect(vp, input.layout_size, vu.view);
    let img = from_core(img_core);
    out.image_rect = Some(img);

    if vu.wb_picker
        && resp.clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        out.picked = view::screen_to_uv(img_core, [f64::from(p.x), f64::from(p.y)]);
    }
    if resp.hovered() {
        let icon = if vu.wb_picker {
            CursorIcon::Crosshair
        } else if vu.crop_mode {
            CursorIcon::Default
        } else if resp.dragged() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        };
        ui.ctx().set_cursor_icon(icon);
    }

    let tint = if input.dimmed {
        Color32::from_gray(110)
    } else {
        Color32::WHITE
    };
    let (after, _) = input.after;
    match input.before {
        Some(before) if vu.compare => {
            let mut ebene = |p: &Painter| overlay(p, img_core);
            let c = compare::show(
                ui,
                rect,
                img,
                &mut vu.split_x,
                (before, after),
                tint,
                &mut ebene,
            );
            out.bar_focused = c.bar_focused;
        }
        _ => {
            let painter = ui.painter_at(rect);
            painter.image(
                after,
                img,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                tint,
            );
            overlay(&painter, img_core);
        }
    }
    out
}

/// Bildrechteck, das `show` fuer diese Ansicht im Platz `viewport` zeichnet
/// (fuer die Anmeldung der Overlays vor der Seitenleiste).
pub fn image_rect(viewport: Rect, layout_size: [u32; 2], v: View) -> view::Rect {
    view::image_rect(to_core(viewport), layout_size, v)
}
