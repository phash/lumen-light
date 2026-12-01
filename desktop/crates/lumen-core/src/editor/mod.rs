//! Editor-Zustand der Desktop-App (N3): Port des Zustand-Stores
//! `frontend/src/editor/store.ts` als reine Logik, gegen die echten Store-Aktionen
//! vektorgeprueft (`tests/editor_store.rs`).
//!
//! - `state`: `EditorState` und `HistorySnapshot` (Felder, Verlauf, Wire-Form).
//! - `actions`: die Store-Aktionen als `impl EditorState` plus `AdjustmentsInput`.
//! - `view`: Zoom/Schwenk, Einpassen, Bildschirm -> UV, Vergleichs-Split.
//! - `slider_keys`: Tastenschritte und Zeiger-Abbildung der Regler.
//! - `curve_keys`: Tastenschritte der Kurvenpunkte, `largest_gap_midpoint`.
//! - `keys`: Tastenbelegung mit Sperrlogik, Esc-Reihenfolge, Hilfe-Tabelle.

mod actions;
pub mod curve_keys;
pub mod keys;
pub mod slider_keys;
mod state;
pub mod view;

pub use actions::AdjustmentsInput;
pub use state::{EditorState, HistorySnapshot};
