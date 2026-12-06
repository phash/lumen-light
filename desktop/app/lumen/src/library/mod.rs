//! Bibliothek (Spec N6 „Bibliothek: Aufbau“): Zustand gegenueber dem
//! Katalog (`state`) und die Seiten fuer Laden und Katalogfehler (`pages`).
//! Meta-Steuerung (`meta_controls`) auf eigenen Kachel-Widgets
//! (`tile_widgets`, A64) seit Task 13. Raster/Liste (`grid`, `list`, `tile`,
//! `navigation`, `anchor`) seit Task 14; Leisten (Task 15) kommen dazu.

pub mod anchor;
pub mod grid;
pub mod list;
pub mod meta_controls;
pub mod navigation;
pub mod pages;
pub mod state;
pub mod tile;
pub mod tile_widgets;
