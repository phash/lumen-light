//! Editor-Zustand der Desktop-App (N3): Port des Zustand-Stores
//! `frontend/src/editor/store.ts` als reine Logik, gegen die echten Store-Aktionen
//! vektorgeprueft (`tests/editor_store.rs`).
//!
//! - `state`: `EditorState` und `HistorySnapshot` (Felder, Verlauf, Wire-Form).
//! - `actions`: die Store-Aktionen als `impl EditorState` plus `AdjustmentsInput`,
//!   `LensPartial`, `LensSource`, `LinearPoint` (Geometrie und Masken seit N4).
//! - `overlay`: Griff-Positionen, Treffertest, Zieh- und Tasten-Mathematik fuer
//!   Crop, Verlauf und Radial, Positions-Wertetexte (N4).
//! - `defaults`: Standardstand eines Bildes ohne Edit und Batch-Basis (N7).
//! - `view`: Zoom/Schwenk, Einpassen, Bildschirm -> UV, Vergleichs-Split.
//! - `view_window`: Zoom-Kachelplan der Lupe (sichtbarer und Render-Bereich, N7).
//! - `slider_keys`: Tastenschritte und Zeiger-Abbildung der Regler.
//! - `curve_keys`: Tastenschritte der Kurvenpunkte, `largest_gap_midpoint`.
//! - `keys`: Tastenbelegung mit Sperrlogik, Esc-Reihenfolge, Hilfe-Tabelle.

mod actions;
pub mod curve_keys;
pub mod defaults;
pub mod keys;
pub mod overlay;
pub mod slider_keys;
mod state;
pub mod view;
pub mod view_window;

pub use actions::{AdjustmentsInput, LensPartial, LensSource, LinearPoint};
pub use state::{EditorState, HistorySnapshot};
