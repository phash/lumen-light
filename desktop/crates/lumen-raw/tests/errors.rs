//! Fehlerpfade: kaputte, leere und fremde Dateien liefern `RawError`, kein Absturz.

use lumen_raw::{
    DecodeMode, DecoderRegistry, HE_UNSUPPORTED_MESSAGE, RawError, RawSource, TaskCx, decode,
    decode_bytes, testutil,
};

#[test]
fn leere_datei_gibt_fehler() {
    let res = decode_bytes(&[], DecodeMode::Full);
    assert!(res.is_err(), "leere Eingabe muss Err liefern");
}

#[test]
fn abgeschnittene_datei_gibt_fehler_ohne_absturz() {
    let Some(path) = testutil::fixture("Nikon_D7100.NEF") else {
        // Review r1 RAW-9: mit LUMEN_REQUIRE_FIXTURES=1 kein stiller SKIP.
        assert!(!testutil::require_fixtures(), "Nikon_D7100.NEF fehlt");
        return;
    };
    let bytes = std::fs::read(path).expect("Fixture lesbar");
    let cut = &bytes[..64 * 1024];
    match decode_bytes(cut, DecodeMode::Full) {
        Err(e @ (RawError::Corrupt { .. } | RawError::Unsupported { .. })) => {
            eprintln!("abgeschnitten: {e}");
        }
        other => panic!("erwartet Corrupt|Unsupported, bekommen {other:?}"),
    }
    // Mit Namen erkennt die Registry das NEF und LibRaw bekommt die Datei.
    let src = RawSource::from_bytes("Nikon_D7100.NEF", cut.to_vec());
    match DecoderRegistry::with_builtin().decode(&src, DecodeMode::Full, &TaskCx::default()) {
        Err(e @ (RawError::Corrupt { .. } | RawError::Unsupported { .. })) => {
            eprintln!("abgeschnitten (LibRaw): {e}");
        }
        other => panic!("erwartet Corrupt|Unsupported, bekommen {other:?}"),
    }
}

#[test]
fn jpeg_geht_an_image() {
    // Seit Task 4 (N2) dekodiert `decode` auch JPEG/PNG/TIFF ueber die Registry.
    let path = testutil::repo_path("tests-fixtures/test-samples/gradient.jpg");
    let (img, meta) = decode(&path, DecodeMode::Full).expect("JPEG dekodiert");
    assert!(img.width > 0 && img.height > 0);
    assert_eq!(img.data.len(), img.width as usize * img.height as usize * 3);
    assert!(meta.orientation_applied);
}

#[test]
fn fremde_datei_gibt_unsupported() {
    match decode_bytes(b"kein Bild, nur Text", DecodeMode::Full) {
        Err(RawError::Unsupported { detail }) => assert!(!detail.is_empty()),
        other => panic!("erwartet Unsupported, bekommen {other:?}"),
    }
}

#[test]
fn z6iii_he_klar_gemeldet() {
    // Korpus-Datei, sonst Pfad per LUMEN_HE_NEF.
    let path = std::env::var_os("LUMEN_HE_NEF")
        .map(std::path::PathBuf::from)
        .or_else(|| testutil::fixture("Nikon_Z6III_HE.NEF"));
    let Some(path) = path else {
        assert!(!testutil::require_fixtures(), "Nikon_Z6III_HE.NEF fehlt");
        return;
    };
    match decode(&path, DecodeMode::Full) {
        Err(e @ RawError::UnsupportedCompression(c)) => {
            assert!(c.is_high_efficiency(), "{c:?}");
            assert_eq!(e.to_string(), HE_UNSUPPORTED_MESSAGE);
        }
        other => panic!("erwartet UnsupportedCompression, bekommen {other:?}"),
    }
}
