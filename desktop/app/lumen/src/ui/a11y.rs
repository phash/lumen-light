//! AccessKit-Helfer: Test-IDs als `author_id` (Spec „Barrierefreiheit“).

/// Setzt die Test-ID des Widgets `id` als AccessKit `author_id`. Ohne
/// AccessKit (kein Screenreader, kein Test) tut das nichts.
pub fn set_test_id(ctx: &egui::Context, id: egui::Id, test_id: &str) {
    ctx.accesskit_node_builder(id, |node| node.set_author_id(test_id.to_owned()));
}

/// Macht das Widget `id` zur Live-Region (Banner, Speicherstatus).
pub fn set_live(ctx: &egui::Context, id: egui::Id, live: egui::accesskit::Live) {
    ctx.accesskit_node_builder(id, |node| node.set_live(live));
}

/// Macht den Bereich `id` zur benannten Gruppe (Sektionsinhalt).
pub fn set_group(ctx: &egui::Context, id: egui::Id, label: &str) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(egui::accesskit::Role::Group);
        node.set_label(label.to_owned());
    });
}

/// Frames, in denen ein Fokuswunsch (`request_focus_wish`) gilt: ein Modal
/// des letzten Frames verwirft Fokusanfragen darunter, der Wunsch muss den
/// Frame nach dem Schliessen ueberdauern.
pub const FOCUS_WISH_FRAMES: u8 = 8;

fn focus_wish_id() -> egui::Id {
    egui::Id::unique("lumen-focus-wish")
}

/// Fokuswunsch fuer das Steuerelement mit der Test-ID `test_id` (Knoepfe mit
/// Auto-ID, Fokus-Rueckgabe nach Dialogen, Spec „Dialoge“). Das
/// Steuerelement erfuellt ihn beim Zeichnen (`serve_focus_wish`); er
/// verfaellt nach `FOCUS_WISH_FRAMES` Frames (`age_focus_wish`).
pub fn request_focus_wish(ctx: &egui::Context, test_id: &str) {
    ctx.data_mut(|d| d.insert_temp(focus_wish_id(), (test_id.to_owned(), FOCUS_WISH_FRAMES)));
    ctx.request_repaint();
}

/// Offener Fokuswunsch (Test-ID).
pub fn focus_wish(ctx: &egui::Context) -> Option<String> {
    ctx.data(|d| d.get_temp::<(String, u8)>(focus_wish_id()))
        .map(|(t, _)| t)
}

/// Einmal je Frame vor dem Zeichnen: Wunsch altern lassen.
pub fn age_focus_wish(ctx: &egui::Context) {
    let Some((t, n)) = ctx.data(|d| d.get_temp::<(String, u8)>(focus_wish_id())) else {
        return;
    };
    ctx.data_mut(|d| {
        if n <= 1 {
            d.remove::<(String, u8)>(focus_wish_id());
        } else {
            d.insert_temp(focus_wish_id(), (t, n - 1));
        }
    });
}

/// Beim Zeichnen des Steuerelements `test_id` (Antwort `r`): einen
/// passenden Fokuswunsch erfuellen. Gesperrte Steuerelemente nehmen keinen
/// Fokus; der Wunsch verfaellt dann.
pub fn serve_focus_wish(ctx: &egui::Context, r: &egui::Response, test_id: &str) {
    if focus_wish(ctx).as_deref() != Some(test_id) {
        return;
    }
    if r.has_focus() {
        ctx.data_mut(|d| d.remove::<(String, u8)>(focus_wish_id()));
    } else if r.enabled() {
        r.request_focus();
        ctx.request_repaint();
    }
}
