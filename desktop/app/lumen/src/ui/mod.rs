//! Zeichnen der Oberflaeche. `ui()` zeichnet nur, Arbeit stoesst es nicht an
//! (Spec „Nichts hängt an `ui()`“): Klicks kommen als Befehls-ID zurueck und
//! laufen ueber den Befehlsbus (Task 12), auch die Menueleiste entsteht aus
//! ihm (`MenuModel`).

pub mod a11y;
pub mod about;
pub mod announce;
pub mod badge;
pub mod banners;
pub mod batch_apply;
pub mod compare;
pub mod curve;
pub mod export_dialog;
pub mod help;
pub mod histogram;
pub mod ids;
pub mod library_compare;
pub mod mask_list;
pub mod menubar;
pub mod onboarding;
pub mod overlay;
pub mod panels;
pub mod preset_dialog;
pub mod quit;
pub mod sharp_dialog;
pub mod sidebar;
pub mod slider;
pub mod step_checkboxes;
pub mod storage_move;
pub mod suggestion;
pub mod toolbar;
pub mod viewport;

use egui::{Align, Layout, RichText, Sense, Shape, Stroke, Ui, vec2};

pub use menubar::{HistoryAvail, Menu, MenuEntry, MenuModel, menu_items, show as menu_bar};

use crate::{strings, theme};

/// Leerzustand (Spec „Layout“): gestrichelte Flaeche, Ablege-Hinweis (nur mit
/// Drag & Drop), Knopf „Datei öffnen …“ und der Kommandozeilen-Hinweis.
/// Liefert `true`, wenn der Knopf geklickt wurde.
/// Zeichnet `add` in einen Bereich, der Klicks und Ziehen selbst nimmt:
/// Rand, Polster und Luecken einer Overlay-Flaeche (Knopfgruppe, Banner)
/// fallen nicht auf den Viewport darunter durch (Web: `pointer-events-auto`
/// mit Hintergrund; Spec „WB-Pipette“: nicht auf Werkzeugleiste oder Banner).
/// Der Bereich liegt unter seinen eigenen Knoepfen (egui registriert ihn vor
/// ihnen) und ist kein Tab-Halt.
pub fn pointer_shield<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(
        egui::UiBuilder::new().sense(Sense::CLICK | Sense::DRAG),
        add,
    )
    .inner
}

pub fn empty_state(ui: &mut Ui, drop_hint: bool) -> bool {
    let rect = ui.available_rect_before_wrap().shrink(32.0);
    let flaeche = egui::Rect::from_center_size(
        rect.center(),
        vec2(rect.width().min(560.0), rect.height().min(280.0)),
    );
    let ecken = [
        flaeche.left_top(),
        flaeche.right_top(),
        flaeche.right_bottom(),
        flaeche.left_bottom(),
        flaeche.left_top(),
    ];
    ui.painter().extend(Shape::dashed_line(
        &ecken,
        Stroke::new(1.0, theme::STONE_700),
        8.0,
        6.0,
    ));
    let mut geklickt = false;
    let mut kind = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(flaeche)
            .layout(Layout::top_down(Align::Center)),
    );
    kind.add_space((flaeche.height() - 110.0).max(0.0) / 2.0);
    if drop_hint {
        kind.label(RichText::new(strings::EMPTY_DROP_HINT).color(theme::STONE_400));
        kind.add_space(8.0);
    }
    let knopf = kind.button(strings::EMPTY_OPEN_FILE);
    a11y::set_test_id(kind.ctx(), knopf.id, ids::EDITOR_OPEN_FILE);
    geklickt |= knopf.clicked();
    kind.add_space(8.0);
    kind.label(
        RichText::new(strings::EMPTY_CLI_HINT)
            .small()
            .color(theme::STONE_500),
    );
    ui.allocate_rect(rect, Sense::hover());
    geklickt
}

/// Seite nach einem Grafikfehler (Spec „Device lost“): nur der Text,
/// mittig, statt des Editors (keine Texturen des verlorenen Geraets).
pub fn lost_page(ui: &mut Ui, text: &str) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(theme::STONE_950))
        .show(ui, |ui| {
            ui.with_layout(
                Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    ui.label(RichText::new(text).color(theme::STONE_200));
                },
            );
        });
}

/// Hervorhebung beim Ziehen von Dateien ueber das Fenster (Spec „Öffnen“):
/// Bernstein-Rahmen und leichte Fuellung ueber dem ganzen Viewport.
pub fn drop_zone(ui: &mut Ui, rect: egui::Rect) {
    let r = ui.allocate_rect(rect, Sense::hover());
    ui.painter().rect(
        rect.shrink(4.0),
        6,
        theme::AMBER.gamma_multiply(0.08),
        Stroke::new(2.0, theme::AMBER),
        egui::StrokeKind::Inside,
    );
    r.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Pane, true, strings::EMPTY_DROP_HINT)
    });
    a11y::set_test_id(ui.ctx(), r.id, ids::EDITOR_DROP_ZONE);
}
