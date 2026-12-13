//! `read_meta`: Metadaten ohne Pixel-Decode, gegen `exiftool` geprueft.
//!
//! Erwartungsdatei `tests/fixtures/exiftool-meta.json` (exiftool 13.50 `-j -n`,
//! erzeugt mit `desktop/scripts/exiftool-meta.sh`). Abweichungsregeln in
//! `wie_exiftool`:
//! - Hersteller: LibRaw normalisiert (`Nikon` statt `NIKON CORPORATION`); exiftools
//!   `Make` muss gross geschrieben mit unserem Wert (gross) beginnen.
//! - Modell: ohne Leerzeichen, gross geschrieben, muss exiftools `Model` enthalten
//!   (`D7100` in `NIKON D7100`).
//! - Objektiv: nur verglichen, wenn exiftool ein nicht leeres `LensModel` hat; dann gleich.
//! - Blende: auf 0,1 gerundet gleich.
//! - Belichtungszeit: beide Seiten mit exiftools Regel normalisiert (`1/x` unter
//!   0,25001 s, sonst eine Nachkommastelle ohne `.0`).
//! - Masse: exiftools `ImageSize` (Sensorflaeche mit Rand) nach Orientierung
//!   (5..8 vertauscht); LibRaw liefert die sichtbare Flaeche seiner eigenen
//!   Randtabelle (Canon 600D 5202x3464 statt 5184x3456, Sony A7M3 6024x4024
//!   statt 6048x4024), je Kante hoechstens 2 % Abweichung. `masse_wie_decode`
//!   prueft die Masse exakt gegen den vollen Decode.

#[path = "common/jpeg_patch.rs"]
mod jpeg_patch;
#[path = "common/tiff_builder.rs"]
mod tiff_builder;

use std::collections::BTreeMap;
use std::time::Instant;

use image::{ImageBuffer, Rgb};
use lumen_raw::{
    DecodeMode, DecoderRegistry, RawError, RawMeta, RawSource, TaskCx, read_meta, testutil,
};
use tiff_builder::{Ifd, Wert, tiff};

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

fn exiftool() -> BTreeMap<String, serde_json::Value> {
    // Eingebettet (Task 22: in der Windows-VM gibt es den Crate-Pfad des
    // Build-Rechners nicht).
    let text = include_str!("fixtures/exiftool-meta.json");
    let json: serde_json::Value = serde_json::from_str(text).expect("gueltig");
    json["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|f| {
            (
                f["FileName"].as_str().expect("FileName").to_owned(),
                f.clone(),
            )
        })
        .collect()
}

/// exiftool `PrintExposureTime`.
fn belichtung(s: f64) -> String {
    if s > 0.0 && s < 0.25001 {
        format!("1/{}", (0.5 + 1.0 / s).floor() as i64)
    } else {
        let t = format!("{s:.1}");
        t.strip_suffix(".0").map_or(t.clone(), str::to_owned)
    }
}

/// `JJJJ:MM:TT hh:mm:ss` -> naive Sekunden seit 1970 (Kalenderformel).
fn naiv(t: &str) -> i64 {
    let z: Vec<i64> = t
        .split([':', ' '])
        .map(|x| x.parse().expect("Zahl"))
        .collect();
    let (y, m, d) = (z[0], z[1], z[2]);
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400 + z[3] * 3600 + z[4] * 60 + z[5]
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase()
}

fn vergleichen(name: &str, m: &RawMeta, e: &serde_json::Value) {
    let ex_make = e["Make"].as_str().expect("Make");
    assert!(
        !m.make.is_empty() && ex_make.to_uppercase().starts_with(&m.make.to_uppercase()),
        "{name}: make {:?} / exiftool {ex_make:?}",
        m.make
    );
    let ex_model = e["Model"].as_str().expect("Model");
    assert!(
        !m.model.is_empty() && norm(ex_model).contains(&norm(&m.model)),
        "{name}: model {:?} / exiftool {ex_model:?}",
        m.model
    );
    if let Some(l) = e["LensModel"].as_str().filter(|l| !l.trim().is_empty()) {
        assert_eq!(m.lens.as_deref(), Some(l.trim()), "{name}: lens");
    }
    assert_eq!(
        m.iso,
        e["ISO"].as_f64().map(|v| v.round() as u32),
        "{name}: iso"
    );
    let blende = |v: f64| (v * 10.0).round() as i64;
    assert_eq!(
        m.f_number.map(|v| blende(f64::from(v))),
        e["FNumber"].as_f64().map(blende),
        "{name}: f_number {:?}",
        m.f_number
    );
    assert_eq!(
        m.exposure_time,
        e["ExposureTime"].as_f64().map(belichtung),
        "{name}: exposure_time"
    );
    assert_eq!(
        m.captured_at,
        e["DateTimeOriginal"].as_str().map(naiv),
        "{name}: captured_at"
    );
    let groesse: Vec<u32> = e["ImageSize"]
        .as_str()
        .expect("ImageSize")
        .split(' ')
        .map(|x| x.parse().expect("Zahl"))
        .collect();
    let (mut ew, mut eh) = (groesse[0], groesse[1]);
    if (5..=8).contains(&e["Orientation"].as_u64().unwrap_or(1)) {
        std::mem::swap(&mut ew, &mut eh);
    }
    let (w, h) = (m.width.expect("width"), m.height.expect("height"));
    let nah = |ist: u32, soll: u32| f64::from(ist.abs_diff(soll)) <= 0.02 * f64::from(soll);
    assert!(
        nah(w, ew) && nah(h, eh),
        "{name}: {w}x{h} / exiftool {ew}x{eh}"
    );
}

#[test]
fn wie_exiftool() {
    let erwartet = exiftool();
    let reg = DecoderRegistry::with_builtin();
    let namen = manifest_namen();
    let mut checked = 0;
    for name in &namen {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        let e = erwartet
            .get(name)
            .unwrap_or_else(|| panic!("{name} fehlt in exiftool-meta.json"));
        let src = RawSource::open(&path).expect("oeffnen");
        let m =
            read_meta(&src, &reg, &TaskCx::default()).unwrap_or_else(|err| panic!("{name}: {err}"));
        eprintln!("{name}: {m:?}");
        vergleichen(name, &m, e);
        checked += 1;
    }
    eprintln!("read_meta wie exiftool: {checked} Dateien");
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }
}

#[test]
fn liest_keine_pixel() {
    let reg = DecoderRegistry::with_builtin();
    let namen = manifest_namen();
    let mut checked = 0;
    for name in &namen {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        // Bytes vorher ganz im Speicher: gemessen wird nur `read_meta`.
        let src = RawSource::from_bytes(name, std::fs::read(&path).expect("lesbar"));
        let t = Instant::now();
        read_meta(&src, &reg, &TaskCx::default()).unwrap_or_else(|err| panic!("{name}: {err}"));
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        eprintln!("{name}: read_meta {ms:.1} ms");
        assert!(ms < 200.0, "{name}: {ms:.1} ms (Pixel gelesen?)");
        checked += 1;
    }
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }
}

#[test]
fn open_read_mappt_nie() {
    let reg = DecoderRegistry::with_builtin();
    let namen = manifest_namen();
    let mut checked = 0;
    for name in &namen {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        let gemappt = RawSource::open(&path).expect("open");
        let gelesen = RawSource::open_read(&path).expect("open_read");
        assert!(gemappt.is_mapped(), "{name}: open mappt");
        assert!(!gelesen.is_mapped(), "{name}: open_read mappt");
        assert_eq!(gelesen.name(), gemappt.name());
        assert_eq!(gelesen.head(), gemappt.head(), "{name}: Kopf");
        let a = read_meta(&gemappt, &reg, &TaskCx::default()).expect("meta open");
        let b = read_meta(&gelesen, &reg, &TaskCx::default()).expect("meta open_read");
        assert_eq!(a, b, "{name}");
        assert_eq!(&*gelesen.read_all().expect("read_all"), gemappt.bytes());
        assert!(!gelesen.is_mapped(), "{name}: nach read_all");
        checked += 1;
    }
    // Leere Datei und Datei ohne Endung.
    let leer = std::env::temp_dir().join(format!("lumen-meta-{}-leer.nef", std::process::id()));
    std::fs::write(&leer, b"").expect("schreiben");
    let src = RawSource::open_read(&leer).expect("leer");
    std::fs::remove_file(&leer).ok();
    assert!(!src.is_mapped() && src.bytes().is_empty() && src.head().is_empty());
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }
}

/// LibRaw-Metadaten einer gemappten Datei ohne Ganzkopie (Review r2 perf:
/// die Kopie je Bild kostete im Import die volle Dateigroesse an Lesen und
/// Speicher, G3 rot) und mit denselben Werten wie aus dem Speicher.
#[cfg(target_os = "linux")]
#[test]
fn gemappt_ohne_ganzkopie() {
    let reg = DecoderRegistry::with_builtin();
    let namen = manifest_namen();
    let mut checked = 0;
    for name in &namen {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        let src = RawSource::open(&path).expect("open");
        let a = read_meta(&src, &reg, &TaskCx::default());
        let speicher = RawSource::from_bytes(name, std::fs::read(&path).expect("lesbar"));
        let b = read_meta(&speicher, &reg, &TaskCx::default());
        match (&a, &b) {
            (Ok(x), Ok(y)) => assert_eq!(x, y, "{name}: gemappt != Speicher"),
            (Err(x), Err(y)) => assert_eq!(x.to_string(), y.to_string(), "{name}: Fehler"),
            _ => panic!("{name}: gemappt {a:?}, Speicher {b:?}"),
        }
        eprintln!("{name}: Ganzkopien {}", src.__disk_reads());
        // Ganzkopie nur noch fuer Fehler (HE-Erkennung) und Nikon-RAWs ohne
        // LibRaw-Kompressionswert.
        if let Ok(m) = &a
            && !(m.make.eq_ignore_ascii_case("nikon") && m.compression.is_none())
        {
            assert_eq!(src.__disk_reads(), 0, "{name}: Datei ganz gelesen");
        }
        checked += 1;
    }
    eprintln!("gemappt ohne Ganzkopie: {checked} Dateien");
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }
}

/// Masse aus `read_meta` = Masse des vollen Decodes (nach Orientierung).
#[test]
fn masse_wie_decode() {
    let reg = DecoderRegistry::with_builtin();
    let mut checked = 0;
    for name in ["Nikon_D7100.NEF", "Nikon_1_S2_portrait.NEF"] {
        let Some(path) = testutil::fixture(name) else {
            assert!(!testutil::require_fixtures(), "{name} fehlt");
            continue;
        };
        let src = RawSource::open(&path).expect("open");
        let m = read_meta(&src, &reg, &TaskCx::default()).expect("meta");
        let (img, voll) = reg
            .decode(&src, DecodeMode::Full, &TaskCx::default())
            .expect("decode");
        assert_eq!(
            (m.width, m.height),
            (Some(img.width), Some(img.height)),
            "{name}"
        );
        assert_eq!(
            (voll.width, voll.height),
            (m.width, m.height),
            "{name}: decode-Meta"
        );
        checked += 1;
    }
    eprintln!("Masse wie Decode: {checked} Dateien");
}

#[test]
fn kaputte_datei_fehler_statt_panik() {
    let reg = DecoderRegistry::with_builtin();
    let cx = TaskCx::default();
    // Zufallsbytes: kein Decoder zustaendig.
    let mut s = 0x1234_5678_9ABC_DEF1u64;
    let zufall: Vec<u8> = (0..65_536)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s as u8
        })
        .collect();
    for name in ["x.nef", "x.jpg", "x.bin"] {
        let r = read_meta(&RawSource::from_bytes(name, zufall.clone()), &reg, &cx);
        assert!(r.is_err(), "{name}: {r:?}");
    }
    // TIFF-Kopf mit NEF-Endung, Rest Zufall.
    let mut tiff_kopf = b"II*\0\x08\0\0\0".to_vec();
    tiff_kopf.extend_from_slice(&zufall);
    let r = read_meta(&RawSource::from_bytes("x.nef", tiff_kopf), &reg, &cx);
    eprintln!("TIFF-Kopf + Zufall: {r:?}");

    let Some(path) = testutil::fixture("Nikon_D7100.NEF") else {
        assert!(!testutil::require_fixtures(), "Nikon_D7100.NEF fehlt");
        return;
    };
    let ganz = std::fs::read(path).expect("lesbar");
    for n in [0usize, 8, 16, 1024, 65_536, 1 << 20] {
        let r = read_meta(
            &RawSource::from_bytes("Nikon_D7100.NEF", ganz[..n].to_vec()),
            &reg,
            &cx,
        );
        eprintln!(
            "abgeschnitten auf {n}: {}",
            r.as_ref()
                .map_or_else(|e| e.to_string(), |m| format!("{m:?}"))
        );
        if n <= 16 {
            assert!(r.is_err(), "{n} Bytes: {r:?}");
        }
    }
    // Abgebrochener Kontext.
    let cx = TaskCx::default();
    cx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    let r = read_meta(&RawSource::from_bytes("Nikon_D7100.NEF", ganz), &reg, &cx);
    assert!(matches!(r, Err(RawError::Cancelled)), "{r:?}");
}

fn rational(z: u32, n: u32) -> Wert {
    let mut daten = z.to_le_bytes().to_vec();
    daten.extend_from_slice(&n.to_le_bytes());
    Wert::Roh {
        typ: 5,
        count: 1,
        daten,
    }
}

#[test]
fn jpeg_exif_felder() {
    let exif_ifd = Ifd::neu(vec![
        (0x829A, rational(1, 250)),
        (0x829D, rational(28, 10)),
        (0x8827, Wert::Short(1600)),
        (0x9003, Wert::Ascii("2024:07:15 13:45:30".to_owned())),
        (0x920A, rational(50, 1)),
        (0xA434, Wert::Ascii("NIKKOR Z 50mm f/1.8 S".to_owned())),
    ]);
    let exif = tiff(
        true,
        &Ifd::neu(vec![
            (0x010F, Wert::Ascii("NIKON CORPORATION".to_owned())),
            (0x0110, Wert::Ascii("NIKON Z 6_3".to_owned())),
            (0x0112, Wert::Short(6)),
            (0x8769, Wert::Ifd(exif_ifd)),
        ]),
    );
    let bild: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(32, 16, Rgb([90, 120, 150]));
    let jpeg = jpeg_patch::mit_exif(&jpeg_patch::rgb_jpeg(bild), &exif);
    let reg = DecoderRegistry::with_builtin();
    let m = read_meta(
        &RawSource::from_bytes("exif.jpg", jpeg.clone()),
        &reg,
        &TaskCx::default(),
    )
    .expect("JPEG");
    assert_eq!(m.make, "NIKON CORPORATION");
    assert_eq!(m.model, "NIKON Z 6_3");
    assert_eq!(m.lens.as_deref(), Some("NIKKOR Z 50mm f/1.8 S"));
    assert_eq!(m.iso, Some(1600));
    assert_eq!(m.f_number, Some(2.8));
    assert_eq!(m.exposure_time.as_deref(), Some("1/250"));
    assert_eq!(m.focal_len, Some(50.0));
    assert_eq!(m.captured_at, Some(1_721_051_130));
    assert_eq!(m.exif_orientation, 6);
    // Nach Orientierung: 32x16 gedreht = 16x32.
    assert_eq!((m.width, m.height), (Some(16), Some(32)));
    // Gleich der Meta des vollen Decodes.
    let (img, voll) = reg
        .decode(
            &RawSource::from_bytes("exif.jpg", jpeg),
            DecodeMode::Full,
            &TaskCx::default(),
        )
        .expect("decode");
    assert_eq!((img.width, img.height), (16, 32));
    assert_eq!(voll, m);

    // Lange Belichtung: eine Nachkommastelle ohne `.0`.
    for ((z, n), soll) in [
        ((5, 2), "2.5"),
        ((30, 1), "30"),
        ((1, 4), "1/4"),
        ((4, 10), "0.4"),
    ] {
        let exif = tiff(
            true,
            &Ifd::neu(vec![(
                0x8769,
                Wert::Ifd(Ifd::neu(vec![(0x829A, rational(z, n))])),
            )]),
        );
        let jpeg = jpeg_patch::mit_exif(
            &jpeg_patch::rgb_jpeg(ImageBuffer::from_pixel(4, 4, Rgb([1, 2, 3]))),
            &exif,
        );
        let m = read_meta(
            &RawSource::from_bytes("t.jpg", jpeg),
            &reg,
            &TaskCx::default(),
        )
        .expect("JPEG");
        assert_eq!(m.exposure_time.as_deref(), Some(soll), "{z}/{n}");
    }
}

#[test]
fn thumb_rgba8_je_format() {
    use lumen_raw::thumb_rgba8;

    let reg = DecoderRegistry::with_builtin();
    let cx = TaskCx::default();
    let namen = manifest_namen();
    let mut checked = 0;
    for name in &namen {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        let src = RawSource::open(&path).expect("open");
        let t = thumb_rgba8(&src, &reg, 400, &cx)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .unwrap_or_else(|| panic!("{name}: keine Vorschau"));
        eprintln!("{name}: {}x{} eingebettet={}", t.w, t.h, t.from_embedded);
        assert!(t.from_embedded, "{name}");
        assert_eq!(t.rgba.len(), t.w as usize * t.h as usize * 4, "{name}");
        // Jede Korpus-Datei hat eine eingebettete Vorschau mit langer Kante >= 400.
        assert!(t.w.max(t.h) >= 400, "{name}: {}x{}", t.w, t.h);
        // Orientierung angewandt: Hochformat bleibt Hochformat.
        let m = read_meta(&src, &reg, &cx).expect("meta");
        if let (Some(w), Some(h)) = (m.width, m.height) {
            assert_eq!(
                t.w > t.h,
                w > h,
                "{name}: Ausrichtung {}x{} / {w}x{h}",
                t.w,
                t.h
            );
        }
        checked += 1;
    }
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }

    // JPEG und PNG aus test-samples, TIFF (mit Orientierung 6) synthetisch.
    for rel in [
        "tests-fixtures/test-samples/gradient.jpg",
        "tests-fixtures/test-samples/gradient.png",
    ] {
        let src = RawSource::open(&testutil::repo_path(rel)).expect(rel);
        let t = thumb_rgba8(&src, &reg, 400, &cx).expect(rel).expect(rel);
        let img = image::open(testutil::repo_path(rel)).expect(rel);
        assert_eq!(
            (t.w, t.h),
            (img.width(), img.height()),
            "{rel}: unverkleinert"
        );
        assert!(!t.from_embedded);
        assert_eq!(t.rgba.len(), t.w as usize * t.h as usize * 4);
    }
    let bild: ImageBuffer<Rgb<u8>, Vec<u8>> =
        ImageBuffer::from_fn(40, 20, |x, _| Rgb([x as u8 * 6, 0, 0]));
    let mut tif = Vec::new();
    image::DynamicImage::ImageRgb8(bild)
        .write_to(
            &mut std::io::Cursor::new(&mut tif),
            image::ImageFormat::Tiff,
        )
        .expect("TIFF");
    let t = thumb_rgba8(&RawSource::from_bytes("t.tif", tif), &reg, 400, &cx)
        .expect("TIFF")
        .expect("TIFF");
    assert_eq!((t.w, t.h, t.from_embedded), (40, 20, false));
    // Linke obere Ecke rot 0, rechte obere 234.
    assert_eq!(t.rgba[0], 0);
    assert_eq!(t.rgba[39 * 4], 234);
    // JPEG mit EXIF-Orientierung 6: gedreht.
    let exif = tiff(true, &Ifd::neu(vec![(0x0112, Wert::Short(6))]));
    let jpeg = jpeg_patch::mit_exif(
        &jpeg_patch::rgb_jpeg(ImageBuffer::from_pixel(32, 16, Rgb([5, 5, 5]))),
        &exif,
    );
    let t = thumb_rgba8(&RawSource::from_bytes("o.jpg", jpeg), &reg, 400, &cx)
        .expect("JPEG")
        .expect("JPEG");
    assert_eq!((t.w, t.h), (16, 32));
}

/// Review r1 EB-1: Make, Model und LensModel werden auf 256 Bytes gekuerzt,
/// an einer Zeichengrenze.
#[test]
fn lange_exif_texte_gekuerzt() {
    use lumen_raw::MAX_META_TEXT_BYTES;
    // 255 ASCII + "ä" (2 Bytes) ueber der Grenze: Schnitt vor dem "ä".
    let make = format!("{}ä{}", "M".repeat(255), "x".repeat(5000));
    let model = "Ö".repeat(1000);
    let lens = "L".repeat(70_000);
    let exif = tiff(
        true,
        &Ifd::neu(vec![
            (0x010F, Wert::Ascii(make)),
            (0x0110, Wert::Ascii(model)),
            (
                0x8769,
                Wert::Ifd(Ifd::neu(vec![(0xA434, Wert::Ascii("L".repeat(300)))])),
            ),
        ]),
    );
    let bild: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(8, 8, Rgb([1, 2, 3]));
    let jpeg = jpeg_patch::mit_exif(&jpeg_patch::rgb_jpeg(bild), &exif);
    let reg = DecoderRegistry::with_builtin();
    let m = read_meta(
        &RawSource::from_bytes("lang.jpg", jpeg),
        &reg,
        &TaskCx::default(),
    )
    .expect("JPEG");
    assert_eq!(m.make, "M".repeat(255));
    assert_eq!(m.model, "Ö".repeat(MAX_META_TEXT_BYTES / 2));
    assert_eq!(m.lens.as_deref(), Some("L".repeat(256).as_str()));
    // Im TIFF: auch ueber 64 KiB langes LensModel bleibt ohne Fehler.
    let tif = tiff(
        true,
        &Ifd::neu(vec![
            (0x0100, Wert::Long(1)),
            (0x0101, Wert::Long(1)),
            (0x0102, Wert::Short(8)),
            (0x0103, Wert::Short(1)),
            (0x0106, Wert::Short(1)),
            (0x0110, Wert::Ascii("Ö".repeat(1000))),
            (
                0x0111,
                Wert::Roh {
                    typ: 4,
                    count: 1,
                    daten: vec![0, 0, 0, 0],
                },
            ),
            (0x0115, Wert::Short(1)),
            (0x0116, Wert::Long(1)),
            (0x0117, Wert::Long(1)),
            (
                0x8769,
                Wert::Ifd(Ifd::neu(vec![(0xA434, Wert::Ascii(lens))])),
            ),
        ]),
    );
    let m = read_meta(
        &RawSource::from_bytes("lang.tif", tif),
        &reg,
        &TaskCx::default(),
    );
    let m = m.expect("TIFF");
    assert_eq!(m.model, "Ö".repeat(128));
}

/// Synthetisches 8-bit-RGB-TIFF `w`x`h` mit EXIF; Strip-Daten vor den IFDs.
fn tiff_mit_exif(le: bool, w: u32, h: u32) -> Vec<u8> {
    let exif_ifd = Ifd::neu(vec![
        (0x829A, rational_le(le, 1, 250)),
        (0x8827, Wert::Short(800)),
        (0x9003, Wert::Ascii("2024:07:15 13:45:30".to_owned())),
        (0xA434, Wert::Ascii("Testobjektiv 35 mm".to_owned())),
    ]);
    let n = (w * h * 3) as usize;
    let bps: Vec<u8> = [8u16, 8, 8]
        .iter()
        .flat_map(|v| if le { v.to_le_bytes() } else { v.to_be_bytes() })
        .collect();
    tiff(
        le,
        &Ifd::neu(vec![
            (0x0100, Wert::Long(w)),
            (0x0101, Wert::Long(h)),
            (
                0x0102,
                Wert::Roh {
                    typ: 3,
                    count: 3,
                    daten: bps,
                },
            ),
            (0x0103, Wert::Short(1)),
            (0x0106, Wert::Short(2)),
            (0x010F, Wert::Ascii("Lumen".to_owned())),
            (0x0110, Wert::Ascii("Scanner X".to_owned())),
            (
                0x0111,
                Wert::Roh {
                    typ: 4,
                    count: 1,
                    daten: vec![0x55; n],
                },
            ),
            (0x0115, Wert::Short(3)),
            (0x0116, Wert::Long(h)),
            (0x0117, Wert::Long(n as u32)),
            (0x8769, Wert::Ifd(exif_ifd)),
        ]),
    )
}

fn rational_le(le: bool, z: u32, n: u32) -> Wert {
    let b = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    Wert::Roh {
        typ: 5,
        count: 1,
        daten: [b(z), b(n)].concat(),
    }
}

/// Review r1 RAW-5: EXIF aus TIFF (beide Byte-Reihenfolgen) ueber den
/// Mini-TIFF-Leser, gleich in `read_meta` und Decode.
#[test]
fn tiff_exif_felder() {
    let reg = DecoderRegistry::with_builtin();
    for le in [true, false] {
        let tif = tiff_mit_exif(le, 6, 4);
        let m = read_meta(
            &RawSource::from_bytes("scan.tif", tif.clone()),
            &reg,
            &TaskCx::default(),
        )
        .expect("TIFF");
        assert_eq!(m.make, "Lumen", "le {le}");
        assert_eq!(m.model, "Scanner X");
        assert_eq!(m.iso, Some(800));
        assert_eq!(m.exposure_time.as_deref(), Some("1/250"));
        assert_eq!(m.lens.as_deref(), Some("Testobjektiv 35 mm"));
        assert_eq!(m.captured_at, Some(1_721_051_130));
        assert_eq!((m.width, m.height), (Some(6), Some(4)));
        let (_, voll) = reg
            .decode(
                &RawSource::from_bytes("scan.tif", tif),
                DecodeMode::Full,
                &TaskCx::default(),
            )
            .expect("decode");
        assert_eq!(voll, m, "le {le}");
    }
}

/// Review r1 RAW-3: `read_meta` auf einer gemappten Datei, die danach
/// gekuerzt wird, liefert einen Fehler bzw. leere Felder statt SIGBUS
/// (ohne Fix stirbt dieses Testbinary).
#[cfg(unix)]
#[test]
fn read_meta_ueberlebt_kuerzen() {
    let reg = DecoderRegistry::with_builtin();
    let pfad =
        |n: &str| std::env::temp_dir().join(format!("lumen-kuerzen-{}-{n}", std::process::id()));
    // TIFF: EXIF-IFD liegt hinter 4 MiB Bilddaten.
    let tif = tiff_mit_exif(true, 1024, 1366);
    let p = pfad("scan.tif");
    std::fs::write(&p, &tif).expect("schreiben");
    let src = RawSource::open(&p).expect("open");
    assert!(src.is_mapped());
    std::fs::OpenOptions::new()
        .write(true)
        .open(&p)
        .expect("oeffnen")
        .set_len(4096)
        .expect("kuerzen");
    let r = read_meta(&src, &reg, &TaskCx::default());
    eprintln!("TIFF gekuerzt: {r:?}");
    if let Ok(m) = &r {
        assert!(m.lens.is_none(), "EXIF hinter dem Ende gelesen: {m:?}");
    }
    drop(src);
    std::fs::remove_file(&p).ok();

    let Some(nef) = testutil::fixture("Nikon_D7100.NEF") else {
        assert!(!testutil::require_fixtures(), "Nikon_D7100.NEF fehlt");
        return;
    };
    let p = pfad("D7100.NEF");
    std::fs::copy(&nef, &p).expect("kopieren");
    let src = RawSource::open(&p).expect("open");
    std::fs::OpenOptions::new()
        .write(true)
        .open(&p)
        .expect("oeffnen")
        .set_len(4096)
        .expect("kuerzen");
    let r = read_meta(&src, &reg, &TaskCx::default());
    assert!(
        matches!(
            r,
            Err(RawError::Corrupt { .. } | RawError::Io(_) | RawError::Unsupported { .. })
        ),
        "{r:?}"
    );
    drop(src);
    std::fs::remove_file(&p).ok();
}

#[cfg(windows)]
#[test]
fn read_meta_ueberlebt_kuerzen() {
    eprintln!("SKIP read_meta_ueberlebt_kuerzen (Windows)");
}
