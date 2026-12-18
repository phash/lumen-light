//! Marketplace-Zugriff der Desktop-App (N9).
//!
//! - [`wire`]: Serde-Typen fuer das Wire-Format (camelCase, Fixtures unter `schemas/fixtures/marketplace`).
//! - [`ServerUrl`]: Server-Adresse, nur `https://` ausser Loopback.
//! - [`Net`]: einziger Netz-Thread `lumen-net`; Auftraege per Kanal, Antworten als [`NetEvent`] per `poll()`.
//!
//! Kein Netz beim Start oder im Hintergrund: der Thread arbeitet nur Auftraege ab, die die App schickt.

mod client;
mod error;
pub mod wire;
mod worker;

pub use client::ServerUrl;
pub use error::NetError;
pub use worker::{Net, NetEvent, NetRequest, Sort};

/// Version des Preset-Formats, die diese App kennt (`schemas/preset-wire.json`).
pub const PRESET_SCHEMA_VERSION: u32 = 1;
/// API-Version, gegen die diese App gebaut ist (`schemas/preset-wire.json`).
pub const API_VERSION: u32 = 1;

/// Verbinden hoechstens 10 s (Spec „Crate lumen-net“).
pub const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Ganze Anfrage hoechstens 30 s.
pub const TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[doc(hidden)]
pub use semver as __semver;

/// Version der aufrufenden Crate (`CARGO_PKG_VERSION` der App), fuer [`Net::spawn`].
///
/// Als Makro, damit `env!` in der App ausgewertet wird, nicht in `lumen-net`.
#[macro_export]
macro_rules! client_version {
    () => {
        $crate::__semver::Version::parse(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION ist eine SemVer-Version")
    };
}
