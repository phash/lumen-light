//! Bibliothek (Lighttable): Port von `frontend/src/library/{meta,libraryKeys,
//! zoom,filterUrl}.ts` plus `isFilterActive` aus `FilterBar.tsx`, dazu ab N6
//! die Referenz-Abfrage (`query`: Filter/Sortierung/Sticky wie `GET /images`).
//!
//! N6 (Spec A69): `selection` (Auswahl mit Bereich/Alles, O3 = b),
//! `shortcut_gate` (Einzeltasten-Sperre, Port von `isShortcutBlocked`) und
//! `view_prefs` (Raster/Liste, Kachelgroesse, Spalten) als reine Module.
//! Ein Lighttable-Reducer entsteht in N6 nicht: Zustand und optimistische
//! Updates leben in der App (`catalog_bridge.rs`); DOM-Teile wie
//! `isTypingTarget` bleiben in der App.
//!
//! N7: `loupe` (Lupen-Zustand, Port von `Loupe.tsx`) und `compare`
//! (Vergleichspaar aus der Auswahl).
//!
//! N11: `sharpness` (Urteil des Schaerfe-Checks und Messversion).

pub mod compare;
pub mod filter;
pub mod keys;
pub mod loupe;
pub mod meta;
pub mod query;
pub mod selection;
pub mod sharpness;
pub mod shortcut_gate;
pub mod view_prefs;
pub mod zoom;
