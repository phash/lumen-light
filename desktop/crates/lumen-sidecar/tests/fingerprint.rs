//! `sha2`-Hebung 0.11.2 -> 0.11.3 (N6 A2): Fingerabdruck und Ausweichname
//! bleiben bytegleich. Erwartete Werte sind eingecheckt (`sha256sum` der
//! Fixtures unter `tests-fixtures/test-samples/`), nicht neu berechnet.

mod common;

use std::path::Path;

use lumen_sidecar::{Fingerprint, fallback_name};
use sha2::{Digest, Sha256};

fn fingerabdruck(rel: &str) -> String {
    let bytes = std::fs::read(common::repo_root().join(rel)).unwrap();
    Fingerprint(Sha256::digest(&bytes).into()).to_string()
}

#[test]
fn fingerabdruck_bytegleich_nach_sha2() {
    assert_eq!(
        fingerabdruck("tests-fixtures/test-samples/gradient.png"),
        "sha256:d5a45fbf96986b5d56e52ad1000e67211e17b212b0fa083184b4ebe2fd12ec6b"
    );
    assert_eq!(
        fingerabdruck("tests-fixtures/test-samples/gradient.jpg"),
        "sha256:f1835989d1046652f543f5ebe21c2bdab8470f78cc1f3cb56a7e9540442a9bca"
    );
    // FIPS-180-2-Vektor „abc“.
    assert_eq!(
        Fingerprint(Sha256::digest(b"abc").into()).to_string(),
        "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    // Ausweichname (Unix: Pfad-Bytes; Windows hasht UTF-16LE, anderer Wert).
    if cfg!(unix) {
        assert_eq!(
            fallback_name(Path::new("/x/DSC_0001.NEF")),
            "66541a057889373ddebcd381a8a5fe26.lumen"
        );
    }
}
