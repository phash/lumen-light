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
