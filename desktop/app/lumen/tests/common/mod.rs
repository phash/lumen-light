//! Gemeinsame Helfer der App-Tests.
#![allow(dead_code)]

use std::path::PathBuf;

use egui_kittest::kittest::{Queryable, by};
use egui_kittest::{Harness, Node};

/// Repo-Wurzel fuer Laufzeit-Pfade: `LUMEN_REPO_ROOT`, sonst relativ zum
/// Crate (wie lumen-core `tests/common::repo_root`).
pub fn repo_root() -> PathBuf {
    match std::env::var_os("LUMEN_REPO_ROOT") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
    }
}

/// kittest-Harness fuer ein UI-Stueck mit den Schriften und dem Thema der App
/// (ohne `default_fonts` hat ein frischer Kontext keine Schrift).
pub fn harness_ui<'a>(app: impl FnMut(&mut egui::Ui) + 'a) -> Harness<'a> {
    Harness::builder()
        .with_context_setup(lumen::setup_context)
        .build_ui(app)
}

/// Knoten mit dieser Test-ID (AccessKit `author_id`); scheitert, wenn es
/// keinen oder mehrere gibt.
pub fn by_test_id<'t, S>(harness: &'t Harness<'_, S>, id: &'t str) -> Node<'t> {
    harness.get(by().predicate(move |n| n.author_id() == Some(id)))
}

/// Wie `by_test_id`, aber `None`, wenn es den Knoten nicht gibt.
pub fn query_by_test_id<'t, S>(harness: &'t Harness<'_, S>, id: &'t str) -> Option<Node<'t>> {
    harness.query(by().predicate(move |n| n.author_id() == Some(id)))
}
