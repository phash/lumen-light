//! Bibliothek (Spec N6 „Bibliothek: Aufbau“): Zustand gegenueber dem
//! Katalog (`state`) und die Seiten fuer Laden und Katalogfehler (`pages`).
//! Meta-Steuerung (`meta_controls`) auf eigenen Kachel-Widgets
//! (`tile_widgets`, A64) seit Task 13. Raster/Liste (`grid`, `list`, `tile`,
//! `navigation`, `anchor`) seit Task 14. Task 15: Filter-, Quellen-,
//! Stapel- und Jobleiste (`filter_bar`, `sources`, `batch_bar`, `job_bar`),
//! Zustaende (`states`), Entfernen (`remove`), Ordner-Import (`import_ui`).
//! Task 17: Kamera-Import (`card_dialog`). N7: Slot „Weitere Aktionen“
//! (`more_actions`). N11: Schaerfe-Rahmen und -Symbol (`sharpness_mark`).

pub mod anchor;
pub mod batch_bar;
pub mod card_dialog;
pub mod filter_bar;
pub mod grid;
pub mod import_ui;
pub mod job_bar;
pub mod list;
pub mod meta_controls;
pub mod more_actions;
pub mod navigation;
pub mod pages;
pub mod remove;
pub mod sharpness_mark;
pub mod sources;
pub mod state;
pub mod states;
pub mod tile;
pub mod tile_widgets;
