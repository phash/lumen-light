//! Marketplace-Bereich der App (N9 Task 12, Spec „App: UI“): Hauptbereich
//! neben Bibliothek und Editor (`View::Marketplace`, Befehl
//! `builtin.view.marketplace`). Netz nur ueber `NetPort` aus `logic()` und
//! erst, wenn der Nutzer den Bereich oeffnet; Herunterladen legt das Preset
//! ueber `CatalogPort::add_marketplace_preset` an. Konto, eigene Presets und
//! Melden: `account` (Task 13).

pub mod account;
pub mod preview_render;
pub mod previews;
pub mod publish;
pub mod state;
pub mod ui;

pub use account::{Account, AccountAction, REPORT_REASONS};
pub use state::{MarketplaceState, MktAction, Notice, Phase};
