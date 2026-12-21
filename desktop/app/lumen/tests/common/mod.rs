//! Gemeinsame Helfer der App-Tests.
#![allow(dead_code)]

pub mod fake_catalog;
pub mod fake_dialog;
pub mod fake_export;
pub mod fake_net;
pub mod fake_sharp;
pub mod library;

use std::path::PathBuf;

use egui_kittest::kittest::{Queryable, by};
use egui_kittest::{Harness, Node};
use lumen::LumenApp;
use lumen::render::FakeRenderer;

/// Pfad als TOML-Zeichenkette samt Anfuehrungszeichen (`"..."`, Backslashes
/// maskiert). Windows-Pfade (`\\?\C:\...`) waeren mit `format!("\"{}\"")`
/// kein gueltiges TOML (N11 Task 14, Windows-VM).
pub fn toml_pfad(p: &std::path::Path) -> String {
    toml::Value::String(p.display().to_string()).to_string()
}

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

/// Ein Frame mit Eingabe (Ruling 16): `f` legt Ereignisse in die Eingabe
/// des Harness, dann laeuft `raw_input_hook` der App darauf (kittest ruft
/// ihn nicht, nur eframe), dann `step()`.
pub fn step_with_hook(
    h: &mut Harness<'_, LumenApp<FakeRenderer>>,
    f: impl FnOnce(&mut egui::RawInput),
) {
    use eframe::App as _;
    f(h.input_mut());
    let mut raw = std::mem::take(h.input_mut());
    let ctx = h.ctx.clone();
    h.state_mut().raw_input_hook(&ctx, &mut raw);
    *h.input_mut() = raw;
    h.step();
}

/// Temp-Ordner unter `std::env::temp_dir()` mit PID und Testname; beim
/// Anlegen geleert, beim Drop entfernt.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("lumen-app-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }

    pub fn join(&self, s: impl AsRef<std::path::Path>) -> PathBuf {
        self.0.join(s)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Einstellungsdatei mit `[onboarding] done = true` anlegen, falls es sie
/// noch nicht gibt (N10: sonst deckt die Einfuehrung beim ersten Start die
/// Oberflaeche ab). Legt fehlende Ordner an.
#[allow(dead_code)]
pub fn onboarding_fertig(p: &std::path::Path) {
    if p.exists() {
        return;
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(p, "[onboarding]\ndone = true\n").unwrap();
}
