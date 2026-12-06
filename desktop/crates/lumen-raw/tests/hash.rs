//! SHA-256 als Strom (`lumen_raw::hash`): gleich dem Fingerabdruck aus
//! `open_staged` und der `.lumen`-Begleitdatei, abbrechbar zwischen Puffern.

#[path = "common/wecker.rs"]
mod wecker;

use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use lumen_raw::hash::{HASH_BUF, StreamHasher, sha256_file, sha256_reader};
use lumen_raw::{
    DecoderRegistry, OpenOptions, RawError, StageEvent, TaskCx, open_staged, testutil,
};
use lumen_sidecar::Fingerprint;
use sha2::{Digest, Sha256};
use wecker::{Wecker, bis_ende_mit};

const STUFE_MAX: Duration = Duration::from_secs(120);

fn manifest_namen() -> Vec<String> {
    let text = std::fs::read_to_string(testutil::repo_path("tests-fixtures/manifest.json"))
        .expect("manifest.json lesbar");
    let json: serde_json::Value = serde_json::from_str(&text).expect("manifest.json gueltig");
    json["samples"]
        .as_array()
        .expect("samples")
        .iter()
        .map(|s| s["filename"].as_str().expect("filename").to_owned())
        .collect()
}

/// Deterministische Pseudozufallsbytes (xorshift64*), ohne eigenes Crate.
fn zufall(n: usize, mut s: u64) -> Vec<u8> {
    let mut v = Vec::with_capacity(n);
    while v.len() < n {
        s ^= s >> 12;
        s ^= s << 25;
        s ^= s >> 27;
        v.extend_from_slice(&s.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes());
    }
    v.truncate(n);
    v
}

fn temp_pfad(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lumen-hash-{}-{name}", std::process::id()))
}

#[test]
fn gleich_fingerprint_event() {
    let reg = Arc::new(DecoderRegistry::with_builtin());
    let namen = manifest_namen();
    let mut checked = 0;
    for name in &namen {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        let w = Wecker::default();
        let opts = OpenOptions {
            notify: Some(w.notify()),
            fingerprint: true,
            ..OpenOptions::default()
        };
        let open = open_staged(path.clone(), opts, Arc::clone(&reg));
        // Nach dem Lesen abbrechen: der Fingerabdruck kommt trotzdem (Ruling 2),
        // der volle Decode faellt weg.
        let ev = bis_ende_mit(&open, &w, STUFE_MAX, |e| {
            if matches!(e, StageEvent::FileSize(_)) {
                open.cancel();
            }
        });
        let fp = ev.iter().find_map(|e| match e {
            StageEvent::Fingerprint(h) => Some(*h),
            _ => None,
        });
        let strom = sha256_file(&path, &TaskCx::default()).expect("sha256_file");
        assert_eq!(fp, Some(strom), "{name}");
        checked += 1;
    }
    eprintln!("Fingerabdruck wie Ereignis: {checked} Dateien");
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }
}

/// Erwartete Werte aus `lumen-sidecar/tests/fingerprint.rs` (eingecheckt,
/// `sha256sum` der Fixtures), Darstellung ueber `Fingerprint` der Begleitdatei.
#[test]
fn gleich_lumen_fingerabdruck() {
    let faelle = [
        (
            "tests-fixtures/test-samples/gradient.png",
            "sha256:d5a45fbf96986b5d56e52ad1000e67211e17b212b0fa083184b4ebe2fd12ec6b",
        ),
        (
            "tests-fixtures/test-samples/gradient.jpg",
            "sha256:f1835989d1046652f543f5ebe21c2bdab8470f78cc1f3cb56a7e9540442a9bca",
        ),
    ];
    for (rel, soll) in faelle {
        let h = sha256_file(&testutil::repo_path(rel), &TaskCx::default()).expect(rel);
        assert_eq!(Fingerprint(h).to_string(), soll, "{rel}");
    }
}

/// Reader, der nach `nach` Lesevorgaengen das Abbruch-Flag setzt.
struct Zaehler<'a> {
    daten: &'a [u8],
    pos: usize,
    lesungen: &'a AtomicUsize,
    nach: usize,
    cancel: Arc<AtomicBool>,
}

impl Read for Zaehler<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.lesungen.fetch_add(1, Ordering::Relaxed) + 1 >= self.nach {
            self.cancel.store(true, Ordering::Relaxed);
        }
        let n = buf.len().min(self.daten.len() - self.pos);
        buf[..n].copy_from_slice(&self.daten[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[test]
fn abbruch() {
    let n = 64 << 20;
    let daten = zufall(n, 0x5EED);

    // Schon abgebrochen: kein einziger Puffer.
    let cx = TaskCx::default();
    cx.cancel.store(true, Ordering::Relaxed);
    let lesungen = AtomicUsize::new(0);
    let r = Zaehler {
        daten: &daten,
        pos: 0,
        lesungen: &lesungen,
        nach: usize::MAX,
        cancel: Arc::clone(&cx.cancel),
    };
    assert!(matches!(sha256_reader(r, &cx), Err(RawError::Cancelled)));
    assert_eq!(lesungen.load(Ordering::Relaxed), 0);

    // Abbruch nach dem zweiten Puffer: endet weit vor 64 MiB.
    let cx = TaskCx::default();
    let lesungen = AtomicUsize::new(0);
    let r = Zaehler {
        daten: &daten,
        pos: 0,
        lesungen: &lesungen,
        nach: 2,
        cancel: Arc::clone(&cx.cancel),
    };
    assert!(matches!(sha256_reader(r, &cx), Err(RawError::Cancelled)));
    let gelesen = lesungen.load(Ordering::Relaxed);
    assert!(gelesen * HASH_BUF < n, "{gelesen} Puffer gelesen");

    // Als Datei: abgebrochener Kontext liefert `Cancelled`.
    let pfad = temp_pfad("zufall.bin");
    std::fs::write(&pfad, &daten).expect("schreiben");
    let cx = TaskCx::default();
    cx.cancel.store(true, Ordering::Relaxed);
    let r = sha256_file(&pfad, &cx);
    // Ohne Abbruch das volle Ergebnis.
    let ganz = sha256_file(&pfad, &TaskCx::default());
    std::fs::remove_file(&pfad).ok();
    assert!(matches!(r, Err(RawError::Cancelled)), "{r:?}");
    let soll: [u8; 32] = Sha256::digest(&daten).into();
    assert_eq!(ganz.expect("ganz"), soll);
}

#[test]
fn stream_hasher_wie_ganz() {
    let daten = zufall(3 * HASH_BUF + 12_345, 7);
    let soll: [u8; 32] = Sha256::digest(&daten).into();
    for stueck in [1usize, 7, 4096, HASH_BUF, daten.len()] {
        let mut h = StreamHasher::new();
        for c in daten.chunks(stueck) {
            h.update(c);
        }
        assert_eq!(h.finish(), soll, "Stueckgroesse {stueck}");
    }
    assert_eq!(
        sha256_reader(&daten[..], &TaskCx::default()).expect("reader"),
        soll
    );
    let leer: [u8; 32] = Sha256::digest(b"").into();
    assert_eq!(StreamHasher::new().finish(), leer);
}
