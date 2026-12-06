//! SHA-256 als Strom: einzige SHA-Stelle von lumen-raw. `lumen-hash` in
//! `staged.rs`, der Hash-Job des Katalogs und die Kamera-Kopie rechnen hier.
//! Abbrechbar zwischen zwei Puffern (`TaskCx::cancel`).

use std::io::{ErrorKind, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::source::open_file_read;
use crate::{RawError, TaskCx};

/// Puffergroesse beim Lesen (1 MiB): zwischen zwei Puffern wird der Abbruch geprueft.
pub const HASH_BUF: usize = 1 << 20;

/// SHA-256 ueber Stuecke beliebiger Groesse.
#[derive(Debug, Clone, Default)]
pub struct StreamHasher {
    inner: Sha256,
}

impl StreamHasher {
    pub fn new() -> StreamHasher {
        StreamHasher::default()
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.inner.update(bytes);
    }

    pub fn finish(self) -> [u8; 32] {
        self.inner.finalize().into()
    }
}

/// SHA-256 ueber alles, was `r` liefert. Vor jedem Puffer wird `cx`
/// geprueft; abgebrochen -> `RawError::Cancelled`.
pub fn sha256_reader(mut r: impl Read, cx: &TaskCx) -> Result<[u8; 32], RawError> {
    let mut h = StreamHasher::new();
    let mut buf = vec![0u8; HASH_BUF];
    loop {
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        match r.read(&mut buf) {
            Ok(0) => return Ok(h.finish()),
            Ok(n) => h.update(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(RawError::Io(e)),
        }
    }
}

/// SHA-256 einer Datei, lesend geoeffnet (Linux mit `O_NOATIME`, wenn
/// erlaubt, A63), ohne mmap.
pub fn sha256_file(path: &Path, cx: &TaskCx) -> Result<[u8; 32], RawError> {
    if cx.is_cancelled() {
        return Err(RawError::Cancelled);
    }
    sha256_reader(open_file_read(path)?, cx)
}
