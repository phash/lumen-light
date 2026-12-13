//! Decoder-Registry: Reihenfolge nach Claim und Prioritaet, Fallback nur nach
//! `Unsupported`, Antwortpruefung, HE-Meldung, Abbruch und Nicht-RAW-Quellen.

#[path = "common/jpeg_patch.rs"]
mod jpeg_patch;
#[path = "common/tiff_builder.rs"]
mod tiff_builder;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use image::{DynamicImage, GrayImage, ImageBuffer, ImageFormat, Rgb, RgbImage, RgbaImage};
use lumen_raw::{
    Claim, DecodeMode, Decoder, DecoderRegistry, HE_UNSUPPORTED_MESSAGE, ImageSink, LibRawDecoder,
    MAX_EDGE, MAX_IMAGE_PIXELS, OrientedPreview, PixelFormat, RawCompression, RawError, RawMeta,
    RawSource, Rgb16Image, TaskCx, check_answer, decode_preview_rgba8, jpeg_previews, pick_preview,
    testutil,
};
use tiff_builder::{Ifd, Wert, tiff};

/// Antwort eines Test-Decoders.
#[derive(Clone, Copy)]
enum Antwort {
    /// Bild der gegebenen Groesse, alle Werte 1000.
    Bild(u32, u32),
    /// `Ok` ohne `alloc`.
    OhneBild,
    Corrupt,
    Unsupported,
    He,
}

struct Testdecoder {
    id: &'static str,
    claim: Claim,
    antwort: Antwort,
    aufrufe: Arc<AtomicUsize>,
}

impl Testdecoder {
    fn neu(
        id: &'static str,
        claim: Claim,
        antwort: Antwort,
    ) -> (Arc<Testdecoder>, Arc<AtomicUsize>) {
        let aufrufe = Arc::new(AtomicUsize::new(0));
        let d = Testdecoder {
            id,
            claim,
            antwort,
            aufrufe: Arc::clone(&aufrufe),
        };
        (Arc::new(d), aufrufe)
    }
}

impl Decoder for Testdecoder {
    fn id(&self) -> &str {
        self.id
    }

    fn probe(&self, _head: &[u8], _ext: &str) -> Claim {
        self.claim
    }

    fn embedded_preview(
        &self,
        _src: &RawSource,
        _min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, RawError> {
        Ok(None)
    }

    fn decode(
        &self,
        _src: &RawSource,
        _mode: DecodeMode,
        _cx: &TaskCx,
        out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        self.aufrufe.fetch_add(1, Ordering::SeqCst);
        match self.antwort {
            Antwort::Bild(w, h) => {
                out.alloc(w, h, PixelFormat::Rgb16)?.fill(1000);
                Ok(RawMeta::default())
            }
            Antwort::OhneBild => Ok(RawMeta::default()),
            Antwort::Corrupt => Err(RawError::Corrupt {
                code: -1,
                detail: "test".to_owned(),
            }),
            Antwort::Unsupported => Err(RawError::Unsupported {
                detail: "test".to_owned(),
            }),
            Antwort::He => Err(RawError::UnsupportedCompression(
                RawCompression::HighEfficiency,
            )),
        }
    }
}

fn unbekannte_quelle() -> RawSource {
    RawSource::from_bytes("x.bin", vec![0x42; 64])
}

fn gestreift(w: u32, h: u32) -> RgbImage {
    // Links rot, rechts blau.
    ImageBuffer::from_fn(w, h, |x, _| {
        if x < w / 2 {
            Rgb([250, 10, 10])
        } else {
            Rgb([10, 10, 250])
        }
    })
}

fn pixel(img: &Rgb16Image, x: u32, y: u32) -> [u16; 3] {
    let i = (y as usize * img.width as usize + x as usize) * 3;
    [img.data[i], img.data[i + 1], img.data[i + 2]]
}

#[test]
fn libraw_fuer_raw_bild_fuer_jpeg() {
    let (zaehler, aufrufe) = Testdecoder::neu("zaehler", Claim::Fallback, Antwort::Bild(1, 1));
    let mut reg = DecoderRegistry::with_builtin();
    reg.register(zaehler, -1);

    let jpeg = jpeg_patch::rgb_jpeg(gestreift(64, 48));
    let src = RawSource::from_bytes("bild.jpg", jpeg);
    assert_eq!(reg.__candidates(&src), ["image", "zaehler"]);
    let (img, _) = reg
        .decode(&src, DecodeMode::Full, &TaskCx::default())
        .expect("JPEG dekodiert");
    assert_eq!((img.width, img.height), (64, 48));
    assert_eq!(img.data.len(), 64 * 48 * 3);

    match testutil::fixture("Nikon_D7100.NEF") {
        Some(path) => {
            let src = RawSource::open(&path).expect("oeffnen");
            assert_eq!(reg.__candidates(&src), ["libraw", "zaehler"]);
            let (img, meta) = reg
                .decode(&src, DecodeMode::Half, &TaskCx::default())
                .expect("D7100 dekodiert");
            assert_eq!(meta.make, "Nikon");
            assert_eq!(img.data.len(), img.width as usize * img.height as usize * 3);
        }
        None => assert!(!testutil::require_fixtures(), "Nikon_D7100.NEF fehlt"),
    }
    assert_eq!(aufrufe.load(Ordering::SeqCst), 0, "Fallback aufgerufen");
}

#[test]
fn fallback_nur_nach_unsupported() {
    for (antwort, fallback_laeuft) in [
        (Antwort::Corrupt, false),
        (Antwort::Unsupported, true),
        (Antwort::He, true),
    ] {
        let (primaer, p_aufrufe) = Testdecoder::neu("primaer", Claim::Primary, antwort);
        let (ersatz, f_aufrufe) = Testdecoder::neu("ersatz", Claim::Fallback, Antwort::Bild(2, 1));
        let mut reg = DecoderRegistry::with_builtin();
        reg.register(ersatz, 5);
        reg.register(primaer, 10);
        let src = unbekannte_quelle();
        assert_eq!(reg.__candidates(&src), ["primaer", "ersatz"]);
        let res = reg.decode(&src, DecodeMode::Full, &TaskCx::default());
        assert_eq!(p_aufrufe.load(Ordering::SeqCst), 1);
        if fallback_laeuft {
            let (img, _) = res.expect("Fallback liefert");
            assert_eq!((img.width, img.height, img.data.len()), (2, 1, 6));
            assert_eq!(f_aufrufe.load(Ordering::SeqCst), 1);
        } else {
            assert!(
                matches!(res, Err(RawError::Corrupt { .. })),
                "Corrupt muss bleiben: {res:?}"
            );
            assert_eq!(f_aufrufe.load(Ordering::SeqCst), 0);
        }
    }
}

#[test]
fn prioritaet_ordnet_primaere_decoder() {
    let (a, _) = Testdecoder::neu("a", Claim::Primary, Antwort::Unsupported);
    let (b, _) = Testdecoder::neu("b", Claim::Primary, Antwort::Unsupported);
    let (c, _) = Testdecoder::neu("c", Claim::Fallback, Antwort::Unsupported);
    let (d, _) = Testdecoder::neu("d", Claim::No, Antwort::Bild(1, 1));
    let mut reg = DecoderRegistry::with_builtin();
    reg.register(c, 100);
    reg.register(a, 1);
    reg.register(d, 50);
    reg.register(b, 2);
    let src = unbekannte_quelle();
    assert_eq!(reg.__candidates(&src), ["b", "a", "c"]);
    // Alle sagen Unsupported: der letzte Unsupported-Fehler kommt durch.
    assert!(matches!(
        reg.decode(&src, DecodeMode::Half, &TaskCx::default()),
        Err(RawError::Unsupported { .. })
    ));
    // Niemand zustaendig: Unsupported mit Text.
    let leer = DecoderRegistry::with_builtin();
    match leer.decode(&src, DecodeMode::Half, &TaskCx::default()) {
        Err(RawError::Unsupported { detail }) => assert!(detail.contains("x.bin"), "{detail}"),
        other => panic!("erwartet Unsupported, bekommen {other:?}"),
    }
}

#[test]
fn he_meldung_wortgleich() {
    assert_eq!(
        HE_UNSUPPORTED_MESSAGE,
        "Nikon HE/HE★ wird noch nicht unterstützt – Kamera auf ‚verlustfrei komprimiert‘ \
         stellen. Die eingebettete Vorschau wird angezeigt."
    );
    for c in [
        RawCompression::HighEfficiency,
        RawCompression::HighEfficiencyStar,
    ] {
        assert_eq!(
            RawError::UnsupportedCompression(c).to_string(),
            HE_UNSUPPORTED_MESSAGE
        );
    }

    let reg = DecoderRegistry::with_builtin();
    let mut checked = 0;
    for (name, erwartet) in [
        ("Nikon_Z6III_HE.NEF", RawCompression::HighEfficiency),
        ("Nikon_Z6III_HEstar.NEF", RawCompression::HighEfficiencyStar),
    ] {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        checked += 1;
        let src = RawSource::open(&path).expect("oeffnen");
        match reg.decode(&src, DecodeMode::Half, &TaskCx::default()) {
            Err(e @ RawError::UnsupportedCompression(c)) => {
                assert_eq!(c, erwartet, "{name}");
                assert_eq!(e.to_string(), HE_UNSUPPORTED_MESSAGE, "{name}");
            }
            other => panic!("{name}: erwartet UnsupportedCompression, bekommen {other:?}"),
        }
        // Vorschau ueber den eigenen IFD-Leser, LibRaw lehnt die Datei ab.
        let jpeg = LibRawDecoder
            .embedded_preview(&src, 2560)
            .expect("Vorschau ohne Fehler")
            .unwrap_or_else(|| panic!("{name}: keine Vorschau"));
        let previews = jpeg_previews(src.bytes());
        let p = pick_preview(&previews, 2560).expect("IFD-Leser findet Vorschau");
        assert_eq!(
            jpeg,
            src.bytes()[p.range.clone()],
            "{name}: nicht die IFD-Vorschau"
        );
        let ep = reg
            .embedded_preview(&src, 2560)
            .expect("Registry-Vorschau")
            .expect("Registry findet Vorschau");
        assert_eq!((ep.width, ep.height), (p.width, p.height));
        eprintln!("{name}: Vorschau {}x{}", ep.width, ep.height);
    }
    assert!(
        checked == 2 || !testutil::require_fixtures(),
        "LUMEN_REQUIRE_FIXTURES gesetzt, aber nur {checked} von 2 HE-Dateien geprueft"
    );
}

#[test]
fn umbenanntes_dng_geht_an_libraw() {
    let reg = DecoderRegistry::with_builtin();
    let dng = tiff(
        true,
        &Ifd::neu(vec![
            (0x0100, Wert::Short(16)),
            (0xC612, Wert::Undef(vec![1, 4, 0, 0])),
        ]),
    );
    let ids = reg.__candidates(&RawSource::from_bytes("x.tif", dng));
    assert_eq!(ids.first().map(String::as_str), Some("libraw"), "{ids:?}");
    assert!(!ids.iter().any(|i| i == "image"), "{ids:?}");

    let tif = tiff(true, &Ifd::neu(vec![(0x0100, Wert::Short(16))]));
    assert_eq!(
        reg.__candidates(&RawSource::from_bytes("x.tif", tif)),
        ["image"]
    );
}

#[test]
fn antwort_ueber_16384_abgelehnt() {
    let (riese, _) = Testdecoder::neu("riese", Claim::Primary, Antwort::Bild(MAX_EDGE + 1, 1));
    let mut reg = DecoderRegistry::with_builtin();
    reg.register(riese, 10);
    match reg.decode(&unbekannte_quelle(), DecodeMode::Full, &TaskCx::default()) {
        Err(RawError::TooLarge { width, height }) => assert_eq!((width, height), (16385, 1)),
        other => panic!("erwartet TooLarge, bekommen {other:?}"),
    }

    // Echtes Panorama-PNG ueber den image-Decoder: TooLarge, nicht Corrupt.
    let panorama =
        GrayImage::from_raw(MAX_EDGE + 1, 1, vec![0; (MAX_EDGE + 1) as usize]).expect("panorama");
    let png = jpeg_patch::kodiert(&DynamicImage::ImageLuma8(panorama), ImageFormat::Png);
    let reg = DecoderRegistry::with_builtin();
    match reg.decode(
        &RawSource::from_bytes("panorama.png", png),
        DecodeMode::Full,
        &TaskCx::default(),
    ) {
        Err(RawError::TooLarge { width, height }) => assert_eq!((width, height), (16385, 1)),
        other => panic!("Panorama-PNG: erwartet TooLarge, bekommen {other:?}"),
    }

    let (leer, _) = Testdecoder::neu("leer", Claim::Primary, Antwort::OhneBild);
    let mut reg = DecoderRegistry::with_builtin();
    reg.register(leer, 10);
    assert!(matches!(
        reg.decode(&unbekannte_quelle(), DecodeMode::Full, &TaskCx::default()),
        Err(RawError::Corrupt { .. })
    ));

    let bild = |w: u32, h: u32, n: usize| Rgb16Image {
        width: w,
        height: h,
        data: vec![0; n],
    };
    let meta = RawMeta::default();
    assert!(check_answer(&bild(10, 10, 300), &meta).is_ok());
    assert!(matches!(
        check_answer(&bild(10, 10, 299), &meta),
        Err(RawError::Corrupt { .. })
    ));
    assert!(matches!(
        check_answer(&bild(16385, 1, 16385 * 3), &meta),
        Err(RawError::TooLarge {
            width: 16385,
            height: 1
        })
    ));
    assert!(matches!(
        check_answer(&bild(0, 0, 0), &meta),
        Err(RawError::Corrupt { .. })
    ));
    let lang = RawMeta {
        model: "x".repeat(lumen_raw::MAX_META_BYTES + 1),
        ..RawMeta::default()
    };
    assert!(matches!(
        check_answer(&bild(1, 1, 3), &lang),
        Err(RawError::Corrupt { .. })
    ));
    let kaputt = RawMeta {
        exif_orientation: 9,
        ..RawMeta::default()
    };
    assert!(matches!(
        check_answer(&bild(1, 1, 3), &kaputt),
        Err(RawError::Corrupt { .. })
    ));
}

/// CRC-32 (PNG) fuer gepatchte Chunks.
fn crc32(daten: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in daten {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

#[test]
fn bilddatei_ueber_pixelgrenze_abgelehnt() {
    // Sicherheits-Review N2: Kanten unter MAX_EDGE, aber 12000 x 12000 =
    // 144 MP liegt ueber MAX_IMAGE_PIXELS. Nur der IHDR wird gepatcht, die
    // Ablehnung muss vor dem Dekodieren kommen (keine 864-MB-Puffer).
    const _: () = assert!(12_000 <= MAX_EDGE);
    const _: () = assert!(12_000u64 * 12_000 > MAX_IMAGE_PIXELS);
    let klein = GrayImage::from_raw(1, 1, vec![0]).expect("1x1");
    let mut png = jpeg_patch::kodiert(&DynamicImage::ImageLuma8(klein), ImageFormat::Png);
    // Signatur 8, Laenge 4, "IHDR" 4, dann Breite/Hoehe; CRC nach 13 Bytes.
    assert_eq!(&png[12..16], b"IHDR");
    png[16..20].copy_from_slice(&12_000u32.to_be_bytes());
    png[20..24].copy_from_slice(&12_000u32.to_be_bytes());
    let crc = crc32(&png[12..29]);
    png[29..33].copy_from_slice(&crc.to_be_bytes());
    let reg = DecoderRegistry::with_builtin();
    match reg.decode(
        &RawSource::from_bytes("riesig.png", png),
        DecodeMode::Full,
        &TaskCx::default(),
    ) {
        Err(RawError::TooLarge { width, height }) => assert_eq!((width, height), (12_000, 12_000)),
        other => panic!("erwartet TooLarge, bekommen {other:?}"),
    }
}

#[test]
fn abbruch_vor_decode() {
    let Some(path) = testutil::fixture("Nikon_D7100.NEF") else {
        assert!(!testutil::require_fixtures(), "Nikon_D7100.NEF fehlt");
        return;
    };
    let src = RawSource::open(&path).expect("oeffnen");
    let cx = TaskCx {
        cancel: Arc::new(AtomicBool::new(true)),
        max_threads: None,
    };
    assert!(cx.is_cancelled());
    let reg = DecoderRegistry::with_builtin();
    assert!(matches!(
        reg.decode(&src, DecodeMode::Full, &cx),
        Err(RawError::Cancelled)
    ));
}

#[test]
fn bildquellen_sonderfaelle() {
    let reg = DecoderRegistry::with_builtin();
    let cx = TaskCx::default();
    let dekodiere = |name: &str, bytes: Vec<u8>| {
        reg.decode(&RawSource::from_bytes(name, bytes), DecodeMode::Full, &cx)
    };

    // Grau 8 bit: gleiche Kanaele, v * 257.
    let grau = GrayImage::from_raw(3, 2, vec![0, 1, 127, 128, 254, 255]).expect("grau");
    let (img, meta) = dekodiere(
        "grau.png",
        jpeg_patch::kodiert(&DynamicImage::ImageLuma8(grau), ImageFormat::Png),
    )
    .expect("Grau-PNG");
    assert_eq!((img.width, img.height), (3, 2));
    let erwartet: Vec<u16> = [0u16, 1, 127, 128, 254, 255]
        .iter()
        .flat_map(|v| [v * 257; 3])
        .collect();
    assert_eq!(img.data, erwartet);
    assert!(meta.orientation_applied);
    assert_eq!(meta.exif_orientation, 1);

    // RGBA: Alpha faellt weg.
    let rgba = RgbaImage::from_raw(2, 1, vec![10, 20, 30, 0, 40, 50, 60, 255]).expect("rgba");
    let (img, _) = dekodiere(
        "a.png",
        jpeg_patch::kodiert(&DynamicImage::ImageRgba8(rgba), ImageFormat::Png),
    )
    .expect("RGBA-PNG");
    assert_eq!(
        img.data,
        [10u16, 20, 30, 40, 50, 60].map(|v| v * 257).to_vec()
    );

    // 16 bit: Werte unveraendert.
    let werte = vec![0u16, 1, 12345, 65535, 32768, 7];
    let rgb16: ImageBuffer<Rgb<u16>, Vec<u16>> =
        ImageBuffer::from_raw(2, 1, werte.clone()).expect("rgb16");
    let (img, _) = dekodiere(
        "b.png",
        jpeg_patch::kodiert(&DynamicImage::ImageRgb16(rgb16), ImageFormat::Png),
    )
    .expect("16-bit-PNG");
    assert_eq!(img.data, werte);

    // JPEG mit EXIF-Orientierung 6 (90 Grad im Uhrzeigersinn): Breite und
    // Hoehe getauscht, links (rot) wird oben.
    let jpeg = jpeg_patch::rgb_jpeg(gestreift(32, 16));
    let exif = tiff(false, &Ifd::neu(vec![(0x0112, Wert::Short(6))]));
    let (img, meta) = dekodiere("dreh.jpg", jpeg_patch::mit_exif(&jpeg, &exif)).expect("JPEG");
    assert_eq!((img.width, img.height), (16, 32));
    assert!(meta.orientation_applied);
    assert_eq!(meta.exif_orientation, 6);
    let oben = pixel(&img, 8, 2);
    let unten = pixel(&img, 8, 29);
    assert!(oben[0] > 2 * oben[2], "oben nicht rot: {oben:?}");
    assert!(unten[2] > 2 * unten[0], "unten nicht blau: {unten:?}");

    // CMYK-JPEG: vor `image` abgelehnt.
    let cmyk = jpeg_patch::als_cmyk(&jpeg_patch::rgb_jpeg(gestreift(16, 16)));
    assert_eq!(jpeg_patch::sof_komponenten(&cmyk), 4);
    match dekodiere("cmyk.jpg", cmyk) {
        Err(RawError::Unsupported { detail }) => eprintln!("CMYK: {detail}"),
        other => panic!("erwartet Unsupported, bekommen {other:?}"),
    }
}

#[test]
fn vorschau_hochformat_gedreht() {
    let Some(path) = testutil::fixture("Nikon_1_S2_portrait.NEF") else {
        assert!(
            !testutil::require_fixtures(),
            "Nikon_1_S2_portrait.NEF fehlt"
        );
        return;
    };
    let src = RawSource::open(&path).expect("oeffnen");
    let p = DecoderRegistry::with_builtin()
        .embedded_preview(&src, 0)
        .expect("Vorschau")
        .expect("Vorschau vorhanden");
    assert!(
        matches!(p.orientation, 6 | 8),
        "Orientierung {}",
        p.orientation
    );
    assert!(p.width > p.height, "Vorschau liegt quer im NEF");
    let (w, h, rgba) = decode_preview_rgba8(&p).expect("Vorschau dekodiert");
    assert_eq!((w, h), (p.height, p.width), "gedreht");
    assert_eq!(rgba.len(), w as usize * h as usize * 4);
}

/// Review r1 RAW-1: eine PEF/SRW/NRW-Quelle mit TIFF-Kopf geht an LibRaw.
#[test]
fn pef_srw_nrw_gehen_an_libraw() {
    let reg = DecoderRegistry::with_builtin();
    for (name, kopf) in [
        ("x.pef", b"MM\0*\0\0\0\x08".to_vec()),
        ("x.SRW", b"II*\0\x08\0\0\0".to_vec()),
        ("x.nrw", b"II*\0\x08\0\0\0".to_vec()),
    ] {
        let mut daten = kopf;
        daten.resize(64, 0);
        assert_eq!(
            reg.__candidates(&RawSource::from_bytes(name, daten)),
            ["libraw"],
            "{name}"
        );
    }
}

/// Review r1 RAW-4: IFD0-Orientierung auch bei ORF- und RW2-Kopf.
#[test]
fn ifd0_orientierung_bei_orf_und_rw2_kopf() {
    for (kopf, le) in [
        (b"IIRO", true),
        (b"IIRS", true),
        (b"IIU\0", true),
        (b"MMOR", false),
    ] {
        let mut t = tiff(le, &Ifd::neu(vec![(0x0112, Wert::Short(6))]));
        t[..4].copy_from_slice(kopf);
        assert_eq!(
            lumen_raw::__ifd0_orientation(&t),
            Some(6),
            "{}",
            String::from_utf8_lossy(kopf)
        );
    }
}

/// Nur ein JPEG-Kopf (SOI, SOF0, SOS) mit den gegebenen Massen, ein paar
/// Bytes Muell als Scan: ein Decoder, der es versucht, scheitert oder
/// allokiert das volle Bild.
fn jpeg_kopf(w: u16, h: u16, komponenten: u8) -> Vec<u8> {
    let mut j = vec![0xFF, 0xD8, 0xFF, 0xC0];
    let len = 8 + 3 * u16::from(komponenten);
    j.extend_from_slice(&len.to_be_bytes());
    j.push(8);
    j.extend_from_slice(&h.to_be_bytes());
    j.extend_from_slice(&w.to_be_bytes());
    j.push(komponenten);
    for k in 1..=komponenten {
        j.extend_from_slice(&[k, 0x11, 0]);
    }
    j.extend_from_slice(&[0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 0x3F, 0]);
    j.extend_from_slice(&[0x55; 4096]);
    j.extend_from_slice(&[0xFF, 0xD9]);
    j
}

/// Review r2 RAW-2: eine Vorschau ueber MAX_PREVIEW_PIXELS (Kanten unter
/// MAX_EDGE) wird vor dem Decode abgelehnt, schnell.
#[test]
fn vorschau_bombe_abgelehnt() {
    use lumen_raw::{EmbeddedPreview, MAX_PREVIEW_PIXELS};
    for (w, h, k) in [
        (16384u16, 12000u16, 3u8),
        (13000, 13000, 3),
        (16384, 16384, 1),
    ] {
        assert!(u64::from(w) * u64::from(h) > MAX_PREVIEW_PIXELS);
        let p = EmbeddedPreview {
            width: u32::from(w),
            height: u32::from(h),
            orientation: 6,
            jpeg: jpeg_kopf(w, h, k),
        };
        let t = std::time::Instant::now();
        let res = decode_preview_rgba8(&p);
        let ms = t.elapsed().as_millis();
        assert!(
            matches!(res, Err(RawError::TooLarge { .. })),
            "{w}x{h}: {:?}",
            res.map(|(w, h, _)| (w, h))
        );
        // Abgelehnt vor jedem Decode (die Zeit deckt eine Allokation in
        // Bildgroesse auf; VmHWM ist in diesem Binary nicht aussagekraeftig,
        // andere Tests dekodieren parallel).
        assert!(ms < 100, "{w}x{h}: {ms} ms");
    }
}

/// Liefert eine Vorschau ohne EXIF und eine eigene Orientierung (wie LibRaw
/// `sizes.flip` bei CR3/RAF).
struct OrientierungsDecoder {
    jpeg: Vec<u8>,
}

impl Decoder for OrientierungsDecoder {
    fn id(&self) -> &str {
        "orientierung"
    }

    fn probe(&self, _head: &[u8], _ext: &str) -> Claim {
        Claim::Primary
    }

    fn embedded_preview(
        &self,
        _src: &RawSource,
        _min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, RawError> {
        Ok(Some(self.jpeg.clone()))
    }

    fn embedded_preview_oriented(
        &self,
        _src: &RawSource,
        _min_long_edge: u32,
    ) -> Result<Option<OrientedPreview>, RawError> {
        Ok(Some((self.jpeg.clone(), Some(6))))
    }

    fn decode(
        &self,
        _src: &RawSource,
        _mode: DecodeMode,
        _cx: &TaskCx,
        _out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        Err(RawError::Unsupported {
            detail: "test".to_owned(),
        })
    }
}

/// Review r2 RAW-6: die Orientierung, die der Decoder mit der Vorschau
/// liefert, kommt an, wenn weder IFD0 noch das JPEG eine tragen.
#[test]
fn vorschau_orientierung_aus_decoder() {
    let mut jpeg = Vec::new();
    DynamicImage::ImageRgb8(gestreift(8, 4))
        .write_to(&mut std::io::Cursor::new(&mut jpeg), ImageFormat::Jpeg)
        .expect("JPEG");
    let mut reg = DecoderRegistry::with_builtin();
    reg.register(Arc::new(OrientierungsDecoder { jpeg }), 100);
    let p = reg
        .embedded_preview(&unbekannte_quelle(), 0)
        .expect("Vorschau")
        .expect("Vorschau vorhanden");
    assert_eq!((p.width, p.height, p.orientation), (8, 4, 6));
    let (w, h, _) = decode_preview_rgba8(&p).expect("dekodiert");
    assert_eq!((w, h), (4, 8), "gedreht");
}

/// Review r2 RAW-6: eine CR3-Vorschau (LibRaw `unpack_thumb`, Orientierung
/// aus `sizes.flip`) oeffnet LibRaw genau einmal.
#[test]
fn cr3_vorschau_eine_libraw_oeffnung() {
    use lumen_raw::__libraw_opens_on_this_thread;
    let Some(path) = testutil::fixture("Canon_EOS_R.CR3") else {
        assert!(!testutil::require_fixtures(), "Canon_EOS_R.CR3 fehlt");
        return;
    };
    let src = RawSource::open(&path).expect("oeffnen");
    let vorher = __libraw_opens_on_this_thread();
    let p = DecoderRegistry::with_builtin()
        .embedded_preview(&src, 0)
        .expect("Vorschau")
        .expect("Vorschau vorhanden");
    assert!((1..=8).contains(&p.orientation));
    assert_eq!(
        __libraw_opens_on_this_thread() - vorher,
        1,
        "LibRaw-Oeffnungen"
    );
}
