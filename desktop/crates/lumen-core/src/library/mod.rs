//! Bibliothek (Lighttable): Port von `frontend/src/library/{meta,libraryKeys,
//! zoom,filterUrl}.ts` plus `isFilterActive` aus `FilterBar.tsx`, dazu ab N6
//! die Referenz-Abfrage (`query`: Filter/Sortierung/Sticky wie `GET /images`).
//!
//! N6 (Spec A69) bringt ausserdem `shortcut_gate`, `view_prefs` und
//! `selection` als reine, vektortestbare Module hierher (Plan N6 Task 11).
//! Ein Lighttable-Reducer entsteht in N6 nicht: Zustand und optimistische
//! Updates leben in der App (`catalog_bridge.rs`); DOM-Teile wie
//! `isTypingTarget` bleiben in der App.

pub mod filter;
pub mod keys;
pub mod meta;
pub mod query;
pub mod zoom;
