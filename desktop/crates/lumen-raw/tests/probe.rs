//! Formaterkennung nach Magic-Bytes und `RawSource`.

use std::path::PathBuf;

use lumen_raw::{RawFormat, RawSource, SourceFormat, detect_format, testutil};

/// 16-Byte-Kopf: `prefix`, Rest mit Nullen aufgefuellt.
fn kopf(prefix: &[u8]) -> Vec<u8> {
    let mut head = prefix.to_vec();
    head.resize(16.max(prefix.len()), 0);
    head
}

/// TIFF-Kopf little endian, IFD0 bei Offset 8, ohne CR2-Kennung.
fn tiff_ii() -> Vec<u8> {
    kopf(&[b'I', b'I', 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00])
}

/// TIFF-Kopf big endian.
fn tiff_mm() -> Vec<u8> {
    kopf(&[b'M', b'M', 0x00, 0x2A, 0x00, 0x00, 0x00, 0x08])
}

/// TIFF-Kopf mit `CR\x02` an Offset 8 (Canon CR2).
fn tiff_cr2() -> Vec<u8> {
    kopf(&[
        b'I', b'I', 0x2A, 0x00, 0x10, 0x00, 0x00, 0x00, b'C', b'R', 0x02, 0x00,
    ])
}

fn cr3() -> Vec<u8> {
    kopf(&[
        0x00, 0x00, 0x00, 0x18, b'f', b't', b'y', b'p', b'c', b'r', b'x', b' ',
    ])
}

/// Eindeutige Temp-Datei pro Test und Prozess.
fn temp_datei(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lumen-probe-{}-{name}", std::process::id()))
}

#[test]
fn magic_tabelle() {
    use RawFormat::*;
    use SourceFormat::*;
    let faelle: Vec<(&str, Vec<u8>, &str, Option<SourceFormat>)> = vec![
        ("raf", kopf(b"FUJIFILMCCD-RAW 0201"), "raf", Some(Raw(Raf))),
        ("cr3", cr3(), "cr3", Some(Raw(Cr3))),
        ("jpeg", kopf(&[0xFF, 0xD8, 0xFF, 0xE1]), "jpg", Some(Jpeg)),
        (
            "png",
            kopf(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
            "png",
            Some(Png),
        ),
        ("rw2", kopf(b"IIU\0"), "rw2", Some(Raw(Rw2))),
        ("orf IIRO", kopf(b"IIRO"), "orf", Some(Raw(Orf))),
        ("orf IIRS", kopf(b"IIRS"), "orf", Some(Raw(Orf))),
        ("orf MMOR", kopf(b"MMOR"), "orf", Some(Raw(Orf))),
        ("cr2", tiff_cr2(), "cr2", Some(Raw(Cr2))),
        ("tiff+cr2", tiff_ii(), "cr2", Some(Raw(Cr2))),
        ("tiff+nef", tiff_ii(), "nef", Some(Raw(Nef))),
        ("tiff+arw", tiff_mm(), "arw", Some(Raw(Arw))),
        ("tiff+dng", tiff_ii(), "dng", Some(Raw(Dng))),
        ("tiff+tif", tiff_ii(), "tif", Some(Tiff)),
        ("tiff+tiff", tiff_mm(), "tiff", Some(Tiff)),
        ("sonst", kopf(b"GIF89a"), "gif", None),
    ];
    for (name, head, ext, erwartet) in faelle {
        assert_eq!(detect_format(&head, ext), erwartet, "Fall {name}");
    }
}

#[test]
fn magic_schlaegt_endung() {
    use SourceFormat::*;
    assert_eq!(
        detect_format(&kopf(&[0xFF, 0xD8, 0xFF, 0xDB]), "nef"),
        Some(Jpeg)
    );
    assert_eq!(detect_format(&cr3(), "jpg"), Some(Raw(RawFormat::Cr3)));
    assert_eq!(detect_format(&tiff_cr2(), "jpg"), Some(Raw(RawFormat::Cr2)));
    assert_eq!(detect_format(&tiff_ii(), "jpg"), None);
    assert_eq!(detect_format(&tiff_ii(), "NEF"), Some(Raw(RawFormat::Nef)));
}

#[test]
fn zu_kurzer_kopf() {
    assert_eq!(detect_format(&[], "nef"), None);
    assert_eq!(detect_format(&[0xFF, 0xD8], "jpg"), None);
    assert_eq!(detect_format(&[0x49, 0x49, 0x2A], "nef"), None);
    assert_eq!(detect_format(&b"FUJIFILMCCD-RAW"[..11], "raf"), None);
    assert_eq!(
        detect_format(&[0xFF, 0xD8, 0xFF], "jpg"),
        Some(SourceFormat::Jpeg)
    );
    // Jedes Praefix eines gueltigen Kopfs: keine Panik.
    for head in [cr3(), tiff_cr2(), kopf(b"FUJIFILMCCD-RAW")] {
        for n in 0..=head.len() {
            let _ = detect_format(&head[..n], "cr2");
        }
    }
}

#[test]
fn quelle_leer_und_klein() {
    let path = temp_datei("leer.nef");
    std::fs::write(&path, []).expect("Temp-Datei");
    let src = RawSource::open(&path).expect("leere Datei oeffnet");
    assert_eq!(src.bytes().len(), 0);
    assert!(src.head().is_empty());
    assert_eq!(src.ext(), "nef");
    assert_eq!(src.read_all().expect("Kopie").len(), 0);
    drop(src);
    std::fs::remove_file(&path).expect("Temp-Datei loeschen");

    let path = temp_datei("klein.JPG");
    std::fs::write(&path, [0xFF, 0xD8, 0xFF, 0xE0, 1, 2]).expect("Temp-Datei");
    let src = RawSource::open(&path).expect("kleine Datei oeffnet");
    assert_eq!(src.bytes().len(), 6);
    assert_eq!(src.head(), &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2]);
    assert_eq!(src.ext(), "jpg");
    assert!(src.name().ends_with("klein.JPG"), "name {}", src.name());
    assert_eq!(
        detect_format(src.head(), &src.ext()),
        Some(SourceFormat::Jpeg)
    );
    // Windows: eine gemappte Datei laesst sich nicht loeschen, erst das mmap freigeben.
    drop(src);
    std::fs::remove_file(&path).expect("Temp-Datei loeschen");
}

#[test]
fn kopf_hoechstens_4096_bytes() {
    let src = RawSource::from_bytes("gross.tif", vec![7u8; 10_000]);
    assert_eq!(src.head().len(), 4096);
    assert_eq!(src.bytes().len(), 10_000);
    assert_eq!(src.ext(), "tif");
    assert_eq!(src.name(), "gross.tif");
    let kopie = src.read_all().expect("Kopie");
    assert_eq!(kopie.len(), 10_000);
    // from_bytes: gleicher Puffer, keine zweite Kopie.
    let nochmal = src.read_all().expect("Kopie");
    assert!(std::sync::Arc::ptr_eq(&kopie, &nochmal));
    assert_eq!(RawSource::from_bytes("ohne_endung", vec![]).ext(), "");
}

#[test]
fn kopie_ueberlebt_kuerzen() {
    // Ruling 18: decodiert wird auf einer Kopie, nicht auf dem mmap.
    let path = temp_datei("kuerzen.nef");
    let inhalt: Vec<u8> = (0..64 * 1024).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &inhalt).expect("Temp-Datei");
    let src = RawSource::open(&path).expect("oeffnen");
    let kopie = src.read_all().expect("Kopie");
    let kuerzen = || {
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|f| f.set_len(0))
    };
    // Unix: Kuerzen bei bestehendem mmap geht (dort droht SIGBUS beim Lesen).
    #[cfg(unix)]
    kuerzen().expect("kuerzen");
    // Windows: das OS verweigert das Kuerzen einer gemappten Datei
    // (ERROR_USER_MAPPED_FILE), der SIGBUS-Fall kann dort nicht eintreten.
    #[cfg(windows)]
    assert!(
        kuerzen().is_err(),
        "Windows sollte das Kuerzen einer gemappten Datei verweigern"
    );
    assert_eq!(kopie.len(), 64 * 1024);
    assert_eq!(&kopie[..], &inhalt[..]);
    // Zweiter Aufruf liefert die zwischengespeicherte Kopie, liest die Datei nicht neu.
    let nochmal = src.read_all().expect("Kopie aus Cache");
    assert_eq!(nochmal.len(), 64 * 1024);
    drop(src);
    #[cfg(windows)]
    kuerzen().expect("kuerzen nach Freigabe des mmap");
    std::fs::remove_file(&path).expect("Temp-Datei loeschen");
}

fn erwartetes_format(name: &str) -> SourceFormat {
    use RawFormat::*;
    SourceFormat::Raw(match name {
        "cr2" => Cr2,
        "cr3" => Cr3,
        "nef" => Nef,
        "arw" => Arw,
        "dng" => Dng,
        "raf" => Raf,
        "rw2" => Rw2,
        "orf" => Orf,
        other => panic!("unbekanntes Manifest-Format {other}"),
    })
}

#[test]
fn korpus_erkannt() {
    let path = testutil::repo_path("tests-fixtures/manifest.json");
    let text = std::fs::read_to_string(path).expect("manifest.json lesbar");
    let json: serde_json::Value = serde_json::from_str(&text).expect("manifest.json gueltig");
    let samples = json["samples"].as_array().expect("samples-Array");
    let mut checked = 0;
    for sample in samples {
        let name = sample["filename"].as_str().expect("filename");
        let format = sample["format"].as_str().expect("format");
        let Some(file) = testutil::fixture(name) else {
            continue;
        };
        let src = RawSource::open(&file).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            detect_format(src.head(), &src.ext()),
            Some(erwartetes_format(format)),
            "{name}"
        );
        checked += 1;
    }
    eprintln!("korpus_erkannt: {checked} von {} geprueft", samples.len());
    if testutil::require_fixtures() {
        assert_eq!(checked, samples.len(), "nicht alle Korpus-Dateien geprueft");
    }
}

/// Review r1 RAW-1: jede RAW-Endung aus `SUPPORTED_EXT` wird bei einem
/// TIFF-Kopf als RAW erkannt (nrw/pef/srw fehlten).
#[test]
fn tiff_raw_endungen_wie_supported_ext() {
    use lumen_core::formats::{RAW_EXT_COUNT, SUPPORTED_EXT};
    for ext in &SUPPORTED_EXT[..RAW_EXT_COUNT] {
        // CR3/RAF/RW2/ORF haben eigene Kennungen; ein TIFF-Kopf mit dieser
        // Endung ist kein gueltiges RAW dieser Art.
        if matches!(*ext, "cr3" | "raf" | "rw2" | "orf") {
            continue;
        }
        for kopf in [tiff_ii(), tiff_mm()] {
            assert!(
                matches!(detect_format(&kopf, ext), Some(SourceFormat::Raw(_))),
                "{ext}: {:?}",
                detect_format(&kopf, ext)
            );
            let gross = ext.to_ascii_uppercase();
            assert!(
                matches!(detect_format(&kopf, &gross), Some(SourceFormat::Raw(_))),
                "{gross}"
            );
        }
    }
    assert_eq!(
        detect_format(&tiff_mm(), "pef"),
        Some(SourceFormat::Raw(RawFormat::Pef))
    );
    assert_eq!(
        detect_format(&tiff_ii(), "srw"),
        Some(SourceFormat::Raw(RawFormat::Srw))
    );
    assert_eq!(
        detect_format(&tiff_ii(), "nrw"),
        Some(SourceFormat::Raw(RawFormat::Nrw))
    );
}

/// Review r1 RAW-2: Dateien ueber `MAX_SOURCE_BYTES` werden abgelehnt, ohne
/// gelesen zu werden (sparse Datei).
#[test]
fn uebergrosse_datei_wird_abgelehnt() {
    use lumen_raw::{DecodeMode, DecoderRegistry, MAX_SOURCE_BYTES, RawError, TaskCx, read_meta};
    let path = temp_datei("riesig.nef");
    {
        let f = std::fs::File::create(&path).expect("anlegen");
        std::io::Write::write_all(&mut &f, &tiff_ii()).expect("Kopf");
        f.set_len(MAX_SOURCE_BYTES + 1).expect("set_len");
    }
    let reg = DecoderRegistry::with_builtin();
    let cx = TaskCx::default();
    let zu_gross =
        |r: &RawError| matches!(r, RawError::Unsupported { detail } if detail.contains("zu groß"));

    let src = RawSource::open(&path).expect("open");
    let r = reg.decode(&src, DecodeMode::Half, &cx);
    assert!(r.as_ref().is_err_and(zu_gross), "{:?}", r.err());
    assert!(src.read_all().is_err_and(|e| zu_gross(&e)));
    assert_eq!(src.__disk_reads(), 0, "nicht gelesen");
    drop(src);

    let src = RawSource::open_read(&path).expect("open_read");
    let r = read_meta(&src, &reg, &cx);
    assert!(r.as_ref().is_err_and(zu_gross), "{:?}", r.err());
    // bytes() bleibt beim Kopf-Praefix, ohne erneuten Leseversuch.
    assert!(src.bytes().len() <= 256 * 1024);
    let _ = src.bytes();
    assert_eq!(src.__disk_reads(), 0, "nicht gelesen");
    drop(src);
    std::fs::remove_file(&path).expect("Temp-Datei loeschen");
}

/// Review r1 RAW-6: ein Lesefehler bei `open_read` wird gemerkt, nicht bei
/// jedem `bytes()` neu versucht, und `read_all` meldet `Io`.
#[cfg(unix)]
#[test]
fn open_read_fehler_bleibt_io() {
    use lumen_raw::{DecoderRegistry, RawError, TaskCx, read_meta};
    // Ein Verzeichnis laesst sich oeffnen, aber nicht lesen (EISDIR).
    let ordner = std::fs::File::open(std::env::temp_dir()).expect("Verzeichnis");
    let src = RawSource::__open_read_parts("karte.nef", ordner, 1 << 20, tiff_ii());
    for _ in 0..3 {
        assert_eq!(src.bytes().len(), tiff_ii().len(), "Praefix");
    }
    assert!(matches!(src.read_all(), Err(RawError::Io(_))));
    let r = read_meta(&src, &DecoderRegistry::with_builtin(), &TaskCx::default());
    assert!(matches!(r, Err(RawError::Io(_))), "{r:?}");
    assert_eq!(src.__disk_reads(), 1, "genau ein Leseversuch");
}

#[cfg(windows)]
#[test]
fn open_read_fehler_bleibt_io() {
    eprintln!("SKIP open_read_fehler_bleibt_io (Windows)");
}

/// Review r1 RAW-10: `read_all_cancellable` bricht bei gesetztem Abbruch ab
/// und merkt sich den Abbruch nicht.
#[test]
fn ganz_lesen_abbrechbar() {
    use lumen_raw::RawError;
    use std::sync::atomic::AtomicBool;
    let path = temp_datei("abbruch.nef");
    std::fs::write(&path, vec![7u8; 64 * 1024]).expect("schreiben");
    for src in [
        RawSource::open(&path).expect("open"),
        RawSource::open_read(&path).expect("open_read"),
    ] {
        let r = src.read_all_cancellable(&AtomicBool::new(true));
        assert!(matches!(r, Err(RawError::Cancelled)), "{r:?}");
        assert_eq!(src.read_all().expect("danach lesbar").len(), 64 * 1024);
    }
    std::fs::remove_file(&path).expect("Temp-Datei loeschen");
}

/// Review r2 RAW-3: `OutOfMemory` beim Ganz-Lesen einer `open_read`-Quelle
/// wird gemerkt, nicht bei jedem `bytes()` neu versucht.
#[test]
fn oom_bei_open_read_gemerkt() {
    use lumen_raw::{__fail_next_reserve_on_this_thread, RawError};
    let path = temp_datei("oom.nef");
    let mut inhalt = tiff_ii();
    inhalt.resize(512 * 1024, 7);
    std::fs::write(&path, &inhalt).expect("schreiben");
    let src = RawSource::open_read(&path).expect("open_read");
    __fail_next_reserve_on_this_thread();
    for _ in 0..3 {
        assert!(src.bytes().len() <= 256 * 1024, "Praefix");
    }
    assert!(matches!(src.read_all(), Err(RawError::OutOfMemory)));
    assert_eq!(src.__disk_reads(), 1, "genau ein Leseversuch");
    drop(src);
    std::fs::remove_file(&path).expect("Temp-Datei loeschen");
}
