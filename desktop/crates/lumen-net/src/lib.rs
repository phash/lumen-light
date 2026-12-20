//! Marketplace-Zugriff der Desktop-App (N9).
//!
//! - [`wire`]: Serde-Typen fuer das Wire-Format (camelCase, Fixtures unter `schemas/fixtures/marketplace`).
//! - [`ServerUrl`]: Server-Adresse, nur `https://` ausser Loopback.
//! - [`Net`]: einziger Netz-Thread `lumen-net`; Auftraege per Kanal, Antworten als [`NetEvent`] per `poll()`.
//!
//! - Anmelden (optional, nur fuer Veroeffentlichen, Zurueckziehen, Melden): PKCE S256 ueber den
//!   System-Browser ([`BrowserOpener`]) und einen Loopback-Empfaenger auf `127.0.0.1` (Kurzlaeufer
//!   `lumen-net-login`), Refresh-Token in einem [`TokenStore`] (OS-Schluesselbund, sonst nur Speicher).
//!
//! Kein Netz beim Start oder im Hintergrund: der Thread arbeitet nur Auftraege ab, die die App schickt.
//! Auch der Schluesselbund wird erst beim ersten Konto-Auftrag geoeffnet.
//!
//! **Logging**: `lumen-net` installiert keinen Logger und loggt selbst nichts. `ureq`/`rustls` schreiben
//! ueber die `log`-Fassade (auf TRACE auch Kopfzeilen und Formular-Bodies, also Tokens). Die App darf
//! deshalb keinen Logger installieren, der Meldungen dieser Crates (`ureq`, `ureq_proto`, `rustls`)
//! unterhalb von WARN durchlaesst. Tokens stehen nur in [`Secret`] (`Debug` verbirgt den Inhalt) und nie
//! in [`NetError`], [`NetEvent`], `settings.toml`, Katalog oder Absturztext.

mod auth;
mod browser;
mod client;
mod error;
mod loopback;
mod pkce;
mod releases;
mod token_store;
pub mod wire;
mod worker;

pub use auth::{
    AccountNotice, AccountState, CLIENT_ID, DISCOVERY_PATH, LOGIN_TIMEOUT, SCOPE, Secret,
    StoreFactory, account_key,
};
pub use browser::{BrowserOpener, SystemBrowser};
pub use client::ServerUrl;
pub use error::NetError;
pub use pkce::challenge_s256;
pub use releases::{Platform, RELEASES_LIMIT, ReleaseFile, Releases, is_newer, parse_releases};
pub use token_store::{
    KEYRING_SERVICE, KeyringSlot, KeyringStore, MemoryStore, SecretSlot, SlotError, StoreError,
    TokenStore,
};
pub use worker::{AccountSetup, Net, NetEvent, NetRequest, Sort};

/// Version des Preset-Formats, die diese App kennt (`schemas/preset-wire.json`).
pub const PRESET_SCHEMA_VERSION: u32 = 1;
/// API-Version, gegen die diese App gebaut ist (`schemas/preset-wire.json`).
pub const API_VERSION: u32 = 1;

/// Verbinden hoechstens 10 s (Spec „Crate lumen-net“).
pub const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Ganze Anfrage hoechstens 30 s.
pub const TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// Veroeffentlichen hoechstens 120 s: Hochladen bis 1 MiB plus Server-Arbeit (Warten auf einen
/// Vorschau-Platz bis 20 s, Neu-Kodieren im Subprozess bis 30 s) liegt ueber [`TOTAL_TIMEOUT`]
/// (Final-Review N9, crates#1).
pub const PUBLISH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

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
