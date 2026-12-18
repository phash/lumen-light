//! Marketplace-Bereich der App (N9 Task 12, Spec „App: UI“): Hauptbereich
//! neben Bibliothek und Editor (`View::Marketplace`, Befehl
//! `builtin.view.marketplace`). Netz nur ueber `NetPort` aus `logic()` und
//! erst, wenn der Nutzer den Bereich oeffnet; Herunterladen legt das Preset
//! ueber `CatalogPort::add_marketplace_preset` an.

pub mod previews;
pub mod state;
pub mod ui;

pub use state::{MarketplaceState, MktAction, Notice, Phase};
