//! Begleitdatei `.lumen` neben dem Foto (Spec N3 „Begleitdatei `.lumen`“)
//! und die Daten-/Konfigordner der App (`app_dirs`, ohne `dirs`).
//!
//! Andere Crates nutzen nur die Wiederexporte hier oben.

pub mod app_dirs;
mod format;
mod read;
mod time;

pub use format::{
    Fingerprint, FingerprintError, ImageRef, SIDECAR_VERSION, SidecarFile, json_schema, to_bytes,
};
pub use read::{Parsed, parse};
pub use time::{parse_rfc3339_millis, rfc3339_utc_millis};
