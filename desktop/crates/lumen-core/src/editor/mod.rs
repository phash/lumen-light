//! Editor-Zustand der Desktop-App (N3): Port des Zustand-Stores
//! `frontend/src/editor/store.ts` als reine Logik, gegen die echten Store-Aktionen
//! vektorgeprueft (`tests/editor_store.rs`).
//!
//! - `state`: `EditorState` und `HistorySnapshot` (Felder, Verlauf, Wire-Form).
//! - `actions`: die Store-Aktionen als `impl EditorState` plus `AdjustmentsInput`.

mod actions;
mod state;

pub use actions::AdjustmentsInput;
pub use state::{EditorState, HistorySnapshot};
