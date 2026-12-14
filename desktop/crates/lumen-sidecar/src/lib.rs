//! Begleitdatei `.lumen` neben dem Foto (Spec N3 „Begleitdatei `.lumen`“)
//! und die Daten-/Konfigordner der App (`app_dirs`, ohne `dirs`).
//!
//! Andere Crates nutzen nur die Wiederexporte hier oben.

pub mod app_dirs;
mod atomic;
mod errors;
mod format;
mod locate;
mod read;
mod store;
mod time;

pub use atomic::{is_readonly_error, write_atomic};
pub use errors::WriteError;
pub use format::{
    Fingerprint, FingerprintError, ImageRef, SIDECAR_VERSION, SidecarFile, json_schema, to_bytes,
};
pub use locate::{beside_path, fallback_name, fallback_path};
pub use read::{Parsed, parse};
pub use store::{
    DiskState, Loaded, Location, MAX_SIDECAR_BYTES, SidecarStore, Written, cleanup_temp,
    ensure_fallback_dir, load, read_regular, read_regular_follow,
};
pub use time::{parse_rfc3339_millis, rfc3339_utc_millis};
