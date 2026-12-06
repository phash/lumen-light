//! Hauptansicht (Spec N6 „Bibliothek: Aufbau“): Bibliothek oder Editor.
//! Umschalter oben (`view-library`/`view-editor`, Rolle Tab); der Editor
//! bleibt beim Wechsel zur Bibliothek geladen (Sitzung bleibt, Autosave
//! flusht, `LumenApp::set_view`). Startansicht Bibliothek, mit Pfad auf der
//! Kommandozeile oder Ablegen einer Datei der Editor (A22).

use lumen_core::editor::keys::Scope;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum View {
    #[default]
    Library,
    Editor,
}

impl View {
    /// Tasten-Scope der Ansicht (`KeyContext::view`).
    pub fn scope(self) -> Scope {
        match self {
            View::Library => Scope::Library,
            View::Editor => Scope::Editor,
        }
    }
}
