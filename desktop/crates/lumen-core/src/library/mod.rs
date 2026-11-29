//! Bibliothek (Lighttable): Port von `frontend/src/library/{meta,libraryKeys,
//! zoom,filterUrl}.ts` plus `isFilterActive` aus `FilterBar.tsx`.
//!
//! Kein Lighttable-Reducer in N1 (Builder-Ruling 7): die Tasten-Verteilung
//! auf Raster/Liste/Lupe hat kein TS-Orakel und kommt mit N7. DOM-Teile
//! (`isTypingTarget`, `isShortcutBlocked`, `viewPrefs`) bleiben in der App.

pub mod filter;
pub mod keys;
pub mod meta;
pub mod zoom;
