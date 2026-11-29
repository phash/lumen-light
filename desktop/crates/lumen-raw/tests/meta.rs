//! Metadaten: LibRaw fuer RAW, EXIF (kamadak-exif) fuer JPEG/TIFF/PNG.

#[path = "common/jpeg_patch.rs"]
mod jpeg_patch;
#[path = "common/tiff_builder.rs"]
mod tiff_builder;

use image::{ImageBuffer, Rgb};
use lumen_raw::{
    DecodeMode, DecoderRegistry, RawCompression, RawSource, TaskCx, nikon_compression, testutil,
};
use tiff_builder::{Ifd, Wert, tiff};

/// exiftool 13.50 `-DateTimeOriginal Nikon_D7100.NEF` (testbox 2026-11-29):
/// 2017:10:22 16:03:21 = naive Sekunden seit 1970-01-01T00:00:00.
const D7100_AUFNAHME: i64 = 1_508_688_201;
/// exiftool `-DateTimeOriginal Nikon_1_S2_portrait.NEF`: 2015:01:03 09:27:59.
const PORTRAIT_AUFNAHME: i64 = 1_420_277_279;

#[test]
fn meta_aus_libraw() {
    let reg = DecoderRegistry::with_builtin();
    let mut checked = 0;
    if let Some(path) = testutil::fixture("Nikon_D7100.NEF") {
        checked += 1;
        let src = RawSource::open(&path).expect("oeffnen");
        let (_, meta) = reg
            .decode(&src, DecodeMode::Half, &TaskCx::default())
            .expect("D7100");
        eprintln!(
            "D7100: {meta:?} (TZ={:?})",
            std::env::var("TZ").unwrap_or_default()
        );
        assert_eq!(meta.make, "Nikon");
        assert!(meta.model.contains("D7100"), "{}", meta.model);
        assert_eq!(meta.captured_at, Some(D7100_AUFNAHME), "Aufnahmezeit");
        let eigen = nikon_compression(src.bytes());
        assert!(
            matches!(
                meta.compression,
                Some(RawCompression::Lossless | RawCompression::Lossy)
            ),
            "{:?}",
            meta.compression
        );
        assert_eq!(meta.compression, eigen, "LibRaw und eigener Leser");
        assert_eq!(meta.exif_orientation, 1);
        assert!(meta.focal_len.is_some_and(|f| f > 0.0));
    }
    if let Some(path) = testutil::fixture("Nikon_1_S2_portrait.NEF") {
        checked += 1;
        let src = RawSource::open(&path).expect("oeffnen");
        let (img, meta) = reg
            .decode(&src, DecodeMode::Half, &TaskCx::default())
            .expect("Portrait");
        eprintln!("Portrait: {meta:?}");
        assert!(
            matches!(meta.exif_orientation, 6 | 8),
            "{}",
            meta.exif_orientation
        );
        assert!(meta.orientation_applied && img.height > img.width);
        assert_eq!(meta.captured_at, Some(PORTRAIT_AUFNAHME), "Aufnahmezeit");
        // exiftool: LensModel "1 NIKKOR 11-27.5mm f/3.5-5.6".
        assert_eq!(meta.lens.as_deref(), Some("1 NIKKOR 11-27.5mm f/3.5-5.6"));
    }
    assert!(
        checked == 2 || !testutil::require_fixtures(),
        "LUMEN_REQUIRE_FIXTURES gesetzt, aber nur {checked} von 2 Dateien geprueft"
    );
}

#[test]
fn meta_aus_exif_fuer_jpeg() {
    let exif_ifd = Ifd::neu(vec![
        (0x9003, Wert::Ascii("2024:07:15 13:45:30".to_owned())),
        (0xA434, Wert::Ascii("NIKKOR Z 24-70mm f/4 S".to_owned())),
    ]);
    let exif = tiff(
        true,
        &Ifd::neu(vec![
            (0x010F, Wert::Ascii("NIKON CORPORATION".to_owned())),
            (0x0110, Wert::Ascii("NIKON Z 6_3".to_owned())),
            (0x8769, Wert::Ifd(exif_ifd)),
        ]),
    );
    let bild: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(8, 8, Rgb([90, 120, 150]));
    let jpeg = jpeg_patch::mit_exif(&jpeg_patch::rgb_jpeg(bild), &exif);
    let (img, meta) = DecoderRegistry::with_builtin()
        .decode(
            &RawSource::from_bytes("exif.jpg", jpeg),
            DecodeMode::Full,
            &TaskCx::default(),
        )
        .expect("JPEG");
    assert_eq!((img.width, img.height), (8, 8));
    // 2024-07-15T13:45:30 ohne Zeitzone.
    assert_eq!(meta.captured_at, Some(1_721_051_130));
    assert_eq!(meta.lens.as_deref(), Some("NIKKOR Z 24-70mm f/4 S"));
    assert_eq!(meta.make, "NIKON CORPORATION");
    assert_eq!(meta.model, "NIKON Z 6_3");
    assert_eq!(meta.exif_orientation, 1);
    assert_eq!(meta.compression, None);

    // Ohne EXIF: alles leer, Orientierung 1.
    let ohne = jpeg_patch::rgb_jpeg(ImageBuffer::from_pixel(4, 4, Rgb([1, 2, 3])));
    let (_, meta) = DecoderRegistry::with_builtin()
        .decode(
            &RawSource::from_bytes("ohne.jpg", ohne),
            DecodeMode::Half,
            &TaskCx::default(),
        )
        .expect("JPEG ohne EXIF");
    assert_eq!(
        (
            meta.captured_at,
            meta.lens.as_deref(),
            meta.exif_orientation
        ),
        (None, None, 1)
    );
}
