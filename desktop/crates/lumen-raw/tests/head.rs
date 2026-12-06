//! Kopf-Leser `head`: Aufnahmedatum, Orientierung und Groesse aus einem
//! begrenzten Praefix (256 KiB, einmal 4 MiB), ohne LibRaw (A43).
//!
//! - `datum_wie_read_meta`: je Korpus-Datei gleiches `captured_at` wie
//!   `read_meta` (gezaehlt, Pflicht mit `LUMEN_REQUIRE_FIXTURES=1`), dazu
//!   gleiche Orientierung und, falls der Kopf eine Groesse liefert, je Kante
//!   hoechstens 2 % Abweichung (Sensorrand, wie in `read_meta.rs`).
//! - `hoechstens_4_mib`: Zaehl-Reader, gelesene Bytes <= `HEAD_MAX`.
//! - `kopf_unplausibles_datum_none`: synthetische TIFF/JPEG.
//! - `abgeschnitten_keine_panik`: Fuzz-Kurztest mit festem Seed.

#[path = "common/jpeg_patch.rs"]
mod jpeg_patch;
#[path = "common/tiff_builder.rs"]
mod tiff_builder;

use std::io::{Cursor, Read, Seek, SeekFrom};

use image::{ImageBuffer, Rgb};
use lumen_raw::{
    DecoderRegistry, HEAD_MAX, HEAD_PREFIX, HeadInfo, RawSource, TaskCx, read_head, read_head_path,
    read_meta, testutil,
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

/// Read + Seek, zaehlt gelesene Bytes.
struct Zaehler<R> {
    innen: R,
    gelesen: u64,
}

impl<R: Read> Read for Zaehler<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.innen.read(buf)?;
        self.gelesen += n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for Zaehler<R> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.innen.seek(pos)
    }
}

fn kopf(bytes: &[u8]) -> (HeadInfo, u64) {
    let mut z = Zaehler {
        innen: Cursor::new(bytes),
        gelesen: 0,
    };
    let info = read_head(&mut z, bytes.len() as u64);
    (info, z.gelesen)
}

#[test]
fn datum_wie_read_meta() {
    let reg = DecoderRegistry::with_builtin();
    let namen = manifest_namen();
    let mut checked = 0;
    for name in &namen {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        let h = read_head_path(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let m = read_meta(
            &RawSource::open(&path).expect("open"),
            &reg,
            &TaskCx::default(),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        eprintln!("{name}: {h:?} / read_meta {:?}", m.captured_at);
        assert!(m.captured_at.is_some(), "{name}: read_meta ohne Datum");
        assert_eq!(h.captured_at, m.captured_at, "{name}: captured_at");
        assert_eq!(
            h.orientation.unwrap_or(1),
            m.exif_orientation,
            "{name}: Orientierung"
        );
        if let (Some(w), Some(hh)) = (h.width, h.height) {
            let (mw, mh) = (m.width.expect("width"), m.height.expect("height"));
            let nah = |ist: u32, soll: u32| f64::from(ist.abs_diff(soll)) <= 0.02 * f64::from(soll);
            assert!(
                nah(w, mw) && nah(hh, mh),
                "{name}: Kopf {w}x{hh} / read_meta {mw}x{mh}"
            );
        }
        checked += 1;
    }
    eprintln!("Kopf-Datum wie read_meta: {checked} Dateien");
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }
}

#[test]
fn hoechstens_4_mib() {
    let namen = manifest_namen();
    let mut checked = 0;
    for name in &namen {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        let datei = std::fs::File::open(&path).expect("open");
        let len = datei.metadata().expect("metadata").len();
        let mut z = Zaehler {
            innen: datei,
            gelesen: 0,
        };
        let info = read_head(&mut z, len);
        eprintln!("{name}: {} Bytes gelesen", z.gelesen);
        assert!(z.gelesen <= HEAD_MAX as u64, "{name}: {} Bytes", z.gelesen);
        assert_eq!(info, read_head_path(&path).expect("pfad"), "{name}");
        checked += 1;
    }
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }

    // ExifIFD hinter dem ersten Praefix: einmal auf HEAD_MAX erweitert.
    let mit_luecke = |luecke: usize| {
        tiff(
            true,
            &Ifd::neu(vec![
                (0x02BC, Wert::Undef(vec![0x20; luecke])),
                (
                    0x8769,
                    Wert::Ifd(Ifd::neu(vec![(
                        0x9003,
                        Wert::Ascii("2024:03:01 08:00:00".to_owned()),
                    )])),
                ),
            ]),
        )
    };
    let nah = mit_luecke(1 << 20);
    let (info, gelesen) = kopf(&nah);
    assert_eq!(info.captured_at, Some(1_709_280_000), "1 MiB Luecke");
    assert!(gelesen > HEAD_PREFIX as u64 && gelesen <= HEAD_MAX as u64);
    // Hinter HEAD_MAX: nicht gefunden, trotzdem nie mehr als HEAD_MAX gelesen.
    let fern = mit_luecke(5 << 20);
    let (info, gelesen) = kopf(&fern);
    assert_eq!(info.captured_at, None, "5 MiB Luecke");
    assert!(gelesen <= HEAD_MAX as u64, "{gelesen}");
    // Kleiner Kopf mit Datum: nur das erste Praefix.
    let (info, gelesen) = kopf(&mit_luecke(16));
    assert_eq!(info.captured_at, Some(1_709_280_000));
    assert!(gelesen <= HEAD_PREFIX as u64);
}

fn tiff_mit(datum: &str, in_exif: bool) -> Vec<u8> {
    let mut ifd0 = vec![(0x0112, Wert::Short(6))];
    if in_exif {
        ifd0.push((
            0x8769,
            Wert::Ifd(Ifd::neu(vec![(0x9003, Wert::Ascii(datum.to_owned()))])),
        ));
    } else {
        ifd0.push((0x0132, Wert::Ascii(datum.to_owned())));
    }
    tiff(false, &Ifd::neu(ifd0))
}

fn jpeg_mit(datum: &str) -> Vec<u8> {
    let exif = tiff(
        true,
        &Ifd::neu(vec![
            (0x0112, Wert::Short(6)),
            (
                0x8769,
                Wert::Ifd(Ifd::neu(vec![(0x9003, Wert::Ascii(datum.to_owned()))])),
            ),
        ]),
    );
    let bild: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(40, 16, Rgb([9, 99, 199]));
    jpeg_patch::mit_exif(&jpeg_patch::rgb_jpeg(bild), &exif)
}

#[test]
fn kopf_unplausibles_datum_none() {
    for datum in [
        "0000:00:00 00:00:00",
        "1899:12:31 23:59:59",
        "2101:01:01 00:00:00",
        "2026:00:10 12:00:00",
        "2026:10:00 12:00:00",
        "    :  :     :  :  ",
        "2026:02:30 12:00:00",
        "kein Datum",
    ] {
        assert_eq!(
            kopf(&tiff_mit(datum, true)).0.captured_at,
            None,
            "TIFF {datum}"
        );
        assert_eq!(
            kopf(&tiff_mit(datum, false)).0.captured_at,
            None,
            "TIFF DateTime {datum}"
        );
        assert_eq!(kopf(&jpeg_mit(datum)).0.captured_at, None, "JPEG {datum}");
    }
    let gut = "2026:12:05 14:31:07";
    // Python calendar.timegm((2026, 12, 5, 14, 31, 7, 0, 0, 0)).
    let soll = Some(1_796_481_067);
    let t = kopf(&tiff_mit(gut, true)).0;
    assert_eq!(t.captured_at, soll, "TIFF");
    assert_eq!(t.orientation, Some(6));
    assert_eq!(kopf(&tiff_mit(gut, false)).0.captured_at, soll, "DateTime");
    let j = kopf(&jpeg_mit(gut)).0;
    assert_eq!(j.captured_at, soll, "JPEG");
    assert_eq!(j.orientation, Some(6));
    // Groesse aus dem SOF, nach Orientierung 6 vertauscht.
    assert_eq!((j.width, j.height), (Some(16), Some(40)));
    // Grenzen des Bereichs sind gueltig.
    assert!(
        kopf(&tiff_mit("1900:01:01 00:00:00", true))
            .0
            .captured_at
            .is_some()
    );
    assert!(
        kopf(&tiff_mit("2100:12:31 23:59:59", true))
            .0
            .captured_at
            .is_some()
    );
    // DateTimeOriginal gewinnt vor DateTime (wie read_meta).
    let beide = tiff(
        true,
        &Ifd::neu(vec![
            (0x0132, Wert::Ascii("2001:01:01 00:00:00".to_owned())),
            (
                0x8769,
                Wert::Ifd(Ifd::neu(vec![(0x9003, Wert::Ascii(gut.to_owned()))])),
            ),
        ]),
    );
    assert_eq!(kopf(&beide).0.captured_at, soll, "DateTimeOriginal zuerst");
    // Unbekannter Aufbau: leer.
    assert_eq!(kopf(b"kein Bild").0, HeadInfo::default());
    assert_eq!(kopf(b"").0, HeadInfo::default());
}

/// xorshift64, fester Seed.
struct Zufall(u64);

impl Zufall {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn bis(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn abgeschnitten_keine_panik() {
    let mut quellen: Vec<(String, Vec<u8>)> = Vec::new();
    for name in manifest_namen() {
        let Some(path) = testutil::fixture(&name) else {
            continue;
        };
        let mut b = Vec::new();
        std::fs::File::open(&path)
            .expect("open")
            .take(HEAD_MAX as u64)
            .read_to_end(&mut b)
            .expect("lesen");
        quellen.push((name, b));
    }
    // Synthetische Koepfe laufen immer mit (auch ohne Korpus).
    quellen.push(("tiff".to_owned(), tiff_mit("2026:12:05 14:31:07", true)));
    quellen.push(("jpeg".to_owned(), jpeg_mit("2026:12:05 14:31:07")));
    for (name, b) in &quellen {
        for n in [1usize, 7, 64, 4096, 65_536] {
            let kurz = &b[..n.min(b.len())];
            let _ = kopf(kurz);
            // Laenge groesser als die Daten (Datei schrumpft beim Lesen).
            let mut c = Cursor::new(kurz);
            let _ = read_head(&mut c, b.len() as u64);
        }
        eprintln!("{name}: abgeschnitten ok");
    }
    let mut r = Zufall(0x9E37_79B9_7F4A_7C15);
    for i in 0..1000 {
        let (_, b) = &quellen[i % quellen.len()];
        let mut m = b.clone();
        // Struktur liegt vorn: Mutationen meist in den ersten 64 KiB.
        let bereich = if r.bis(4) == 0 {
            m.len()
        } else {
            m.len().min(65_536)
        };
        for _ in 0..=r.bis(16) {
            let p = r.bis(bereich.max(1));
            if let Some(x) = m.get_mut(p) {
                *x = r.next() as u8;
            }
        }
        if r.bis(8) == 0 {
            let neu = r.bis(m.len().max(1));
            m.truncate(neu);
        }
        let _ = kopf(&m);
    }
    eprintln!("Fuzz: 1000 Mutationen ueber {} Quellen", quellen.len());
}
