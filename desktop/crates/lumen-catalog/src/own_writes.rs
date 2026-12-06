//! Angemeldete eigene Schreibvorgaenge (Spec „Begleitdatei `.lumen` und
//! Katalog“, A61): bevor `lumen-io` eine `.lumen` (spaeter auch XMP)
//! schreibt, meldet die App Pfad, erwartete Laenge und SHA-256 des Inhalts
//! an. Ein Abgleich (Watcher, Fokus, `__check_sidecars`), der genau diese
//! Datei findet, ist Lumens eigenes Schreiben und kein Fremdaenderung. Eine
//! Anmeldung gilt `OWN_WRITE_TTL_MS` lang; sie wird beim Treffer nicht
//! verbraucht (ein Schreiben kann mehrere Watcher-Ereignisse ausloesen).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// So lange gilt eine Anmeldung (10 s).
pub const OWN_WRITE_TTL_MS: i64 = 10_000;

#[derive(Clone, Debug)]
struct Entry {
    path: PathBuf,
    len: u64,
    sha: [u8; 32],
    at_ms: i64,
}

/// Thread-sicher; die App haelt sie als `Arc` (`Catalog::own_writes`).
#[derive(Debug, Default)]
pub struct OwnWrites {
    entries: Mutex<Vec<Entry>>,
}

impl OwnWrites {
    pub fn new() -> Self {
        Self::default()
    }

    /// Eigenen Schreibvorgang anmelden (vor dem Schreiben).
    pub fn announce(&self, path: PathBuf, len: u64, sha: [u8; 32], now_ms: i64) {
        let mut e = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        e.retain(|x| fresh(x, now_ms));
        e.push(Entry {
            path,
            len,
            sha,
            at_ms: now_ms,
        });
    }

    /// Passt die Datei (Pfad, Laenge, SHA-256) zu einer Anmeldung der
    /// letzten `OWN_WRITE_TTL_MS`?
    pub fn is_own(&self, path: &Path, len: u64, sha: [u8; 32], now_ms: i64) -> bool {
        let mut e = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        e.retain(|x| fresh(x, now_ms));
        e.iter()
            .any(|x| x.path == path && x.len == len && x.sha == sha)
    }
}

/// Noch gueltig: hoechstens `OWN_WRITE_TTL_MS` alt (eine Uhr, die
/// zurueckspringt, laesst die Anmeldung nicht ewig leben: Abstand in beide
/// Richtungen).
fn fresh(e: &Entry, now_ms: i64) -> bool {
    now_ms.saturating_sub(e.at_ms).abs() <= OWN_WRITE_TTL_MS
}
