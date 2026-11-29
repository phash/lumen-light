//! NEF-Kompression aus der Nikon-Makernote, JPEG-Vorschauen aus den IFDs,
//! DNG-Verfeinerung eines TIFF-Kopfs und Robustheit des TIFF-Lesers.

#[path = "common/tiff_builder.rs"]
mod tiff_builder;

use std::time::{Duration, Instant};

use lumen_raw::{
    __nikon_compression_fundstelle, JpegPreview, RawCompression, RawFormat, RawSource,
    SourceFormat, is_dng, jpeg_previews, largest_jpeg_preview, nikon_compression, pick_preview,
    refine_format, testutil,
};
use tiff_builder::{Ifd, Wert, mini_jpeg, tag_0x51, tiff};

/// Erwartete Kompression je Korpus-Datei, abgelesen mit exiftool 13.50
/// (`exiftool -v3 <datei>`, testbox 2026-11-29): (Datei, Tag, absolute
/// Byte-Position des Werts, Wert).
const EXIFTOOL_KOMPRESSION: [(&str, u16, usize, u16); 4] = [
    // MakerNotes0x51 (24 bytes) ab 0x92f0; "NEFCompression = 13",
    // "- Tag 0x000a (2 bytes, int16u[1]): 92fa: 0d 00"
    ("Nikon_Z6III_HE.NEF", 0x51, 0x92fa, 13),
    // "NEFCompression = 14", "92fa: 0e 00"
    ("Nikon_Z6III_HEstar.NEF", 0x51, 0x92fa, 14),
    // MakerNotes0x51 ab 0x92fc; "NEFCompression = 3", "9306: 03 00"
    ("Nikon_Z6III_lossless.NEF", 0x51, 0x9306, 3),
    // "38) NEFCompression = 3", "- Tag 0x0093 (2 bytes, int16u[1]): 0e6c: 03 00"
    ("Nikon_D7100.NEF", 0x93, 0x0e6c, 3),
];

/// JPEG-Vorschauen der Z6III-lossless-Datei laut exiftool 13.50
/// (`-b -ThumbnailImage/-PreviewImage/-OtherImage/-JpgFromRaw | exiftool -ImageSize -`):
/// IFD0 160x120, PreviewIFD 640x424, SubIFD2 1620x1080, SubIFD 6048x4032.
const Z6III_VORSCHAUEN: [(u32, u32); 4] = [(160, 120), (640, 424), (1620, 1080), (6048, 4032)];

fn lesen(name: &str) -> Option<Vec<u8>> {
    let path = testutil::fixture(name)?;
    Some(std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}")))
}

fn lange_kante(p: &JpegPreview) -> u32 {
    p.width.max(p.height)
}

/// Masse aus dem SOF der JPEG-Bytes (unabhaengig vom Leser in lumen-raw).
fn sof_masse(jpeg: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 4 <= jpeg.len() {
        if jpeg[i] != 0xFF {
            return None;
        }
        let m = jpeg[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]));
        if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            let h = u16::from_be_bytes([*jpeg.get(i + 5)?, *jpeg.get(i + 6)?]);
            let w = u16::from_be_bytes([*jpeg.get(i + 7)?, *jpeg.get(i + 8)?]);
            return Some((u32::from(w), u32::from(h)));
        }
        if m == 0xDA {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// Makernote mit den gegebenen Eintraegen in einem EXIF-IFD unter IFD0.
fn nef_mit_makernote(le: bool, mn_le: bool, makernote: Vec<(u16, Wert)>) -> Vec<u8> {
    let exif = Ifd::neu(vec![(
        0x927C,
        Wert::NikonMakernote {
            le: mn_le,
            ifd: Ifd::neu(makernote),
        },
    )]);
    tiff(
        le,
        &Ifd::neu(vec![
            (0x010F, Wert::Undef(b"NIKON\0".to_vec())),
            (0x8769, Wert::Ifd(exif)),
        ]),
    )
}

#[test]
fn kompression_wie_exiftool() {
    let mut checked = 0;
    for (name, tag, pos, wert) in EXIFTOOL_KOMPRESSION {
        let Some(bytes) = lesen(name) else {
            continue;
        };
        assert_eq!(
            __nikon_compression_fundstelle(&bytes),
            Some((tag, pos, wert)),
            "{name}: Fundstelle (Tag, Position, Wert)"
        );
        assert_eq!(
            nikon_compression(&bytes),
            Some(RawCompression::from_nikon(wert)),
            "{name}"
        );
        eprintln!("{name}: Tag {tag:#06x} @ {pos:#x} = {wert}");
        checked += 1;
    }
    if testutil::require_fixtures() {
        assert_eq!(checked, 4, "nicht alle Kompressions-Fixtures geprueft");
    }
}

#[test]
fn he_dateien_sind_high_efficiency() {
    let erwartet = [
        ("Nikon_Z6III_HE.NEF", RawCompression::HighEfficiency, true),
        (
            "Nikon_Z6III_HEstar.NEF",
            RawCompression::HighEfficiencyStar,
            true,
        ),
        ("Nikon_Z6III_lossless.NEF", RawCompression::Lossless, false),
    ];
    let mut checked = 0;
    for (name, kompression, he) in erwartet {
        let Some(bytes) = lesen(name) else {
            continue;
        };
        let k = nikon_compression(&bytes).unwrap_or_else(|| panic!("{name}: keine Kompression"));
        assert_eq!(k, kompression, "{name}");
        assert_eq!(k.is_high_efficiency(), he, "{name}");
        checked += 1;
    }
    if testutil::require_fixtures() {
        assert_eq!(checked, 3, "nicht alle Z6III-Fixtures geprueft");
    }
}

#[test]
fn kompressionswerte_tabelle() {
    use RawCompression::*;
    let faelle = [
        (1, Lossy),
        (2, Uncompressed),
        (3, Lossless),
        (4, Lossy),
        (5, Uncompressed),
        (6, Uncompressed),
        (7, Uncompressed),
        (8, Unknown(8)),
        (9, Uncompressed),
        (10, Uncompressed),
        (11, Unknown(11)),
        (12, Unknown(12)),
        (13, HighEfficiency),
        (14, HighEfficiencyStar),
        (15, Unknown(15)),
        (0, Unknown(0)),
        (65535, Unknown(65535)),
    ];
    for (v, k) in faelle {
        assert_eq!(RawCompression::from_nikon(v), k, "Wert {v}");
    }
    assert!(HighEfficiency.is_high_efficiency());
    assert!(HighEfficiencyStar.is_high_efficiency());
    for k in [Lossless, Lossy, Uncompressed, Unknown(13)] {
        assert!(!k.is_high_efficiency(), "{k:?}");
    }
}

#[test]
fn tag_0x51_vor_0x93() {
    for (le, mn_le) in [(true, true), (false, false), (true, false)] {
        // 0x93 = 3 (lossless), 0x51 = 13 (HE): 0x51 gewinnt.
        let nef = nef_mit_makernote(
            le,
            mn_le,
            vec![
                (0x93, Wert::Short(3)),
                (0x51, Wert::Undef(tag_0x51(mn_le, 13))),
            ],
        );
        assert_eq!(
            nikon_compression(&nef),
            Some(RawCompression::HighEfficiency),
            "le={le} mn_le={mn_le}"
        );
        // Nur 0x93.
        let nef = nef_mit_makernote(le, mn_le, vec![(0x93, Wert::Short(3))]);
        assert_eq!(nikon_compression(&nef), Some(RawCompression::Lossless));
        // 0x51 zu kurz fuer den Wert an +10 -> 0x93 zaehlt.
        let nef = nef_mit_makernote(
            le,
            mn_le,
            vec![
                (0x51, Wert::Undef(b"0102050".to_vec())),
                (0x93, Wert::Short(4)),
            ],
        );
        assert_eq!(nikon_compression(&nef), Some(RawCompression::Lossy));
        // Keine der beiden Marken.
        let nef = nef_mit_makernote(le, mn_le, vec![(0x01, Wert::Undef(b"0211".to_vec()))]);
        assert_eq!(nikon_compression(&nef), None);
    }
}

#[test]
fn he_vorschau_gefunden() {
    let mut checked = 0;
    for name in ["Nikon_Z6III_HE.NEF", "Nikon_Z6III_HEstar.NEF"] {
        let Some(bytes) = lesen(name) else {
            continue;
        };
        let range =
            largest_jpeg_preview(&bytes).unwrap_or_else(|| panic!("{name}: keine Vorschau"));
        let jpeg = &bytes[range.clone()];
        assert!(jpeg.starts_with(&[0xFF, 0xD8]), "{name}: kein SOI");
        assert!(jpeg.ends_with(&[0xFF, 0xD9]), "{name}: kein EOI am Ende");
        let (w, h) = sof_masse(jpeg).unwrap_or_else(|| panic!("{name}: kein SOF"));
        assert!(w.max(h) >= 1920, "{name}: Vorschau nur {w}x{h}");
        assert_eq!((w, h), (6048, 4032), "{name}: JpgFromRaw laut exiftool");
        eprintln!(
            "{name}: Vorschau {w}x{h}, {} Bytes @ {:?}",
            jpeg.len(),
            range
        );
        checked += 1;
    }
    if testutil::require_fixtures() {
        assert_eq!(checked, 2, "nicht alle HE-Fixtures geprueft");
    }
}

#[test]
fn kleinste_ausreichende_vorschau() {
    // Synthetische Liste: lange Kanten 640, 1620, 6048.
    let liste = [
        JpegPreview {
            range: 0..10,
            width: 640,
            height: 424,
        },
        JpegPreview {
            range: 10..20,
            width: 1080,
            height: 1620,
        },
        JpegPreview {
            range: 20..30,
            width: 6048,
            height: 4032,
        },
    ];
    assert_eq!(pick_preview(&liste, 1000).map(lange_kante), Some(1620));
    assert_eq!(pick_preview(&liste, 1620).map(lange_kante), Some(1620));
    assert_eq!(pick_preview(&liste, 7000).map(lange_kante), Some(6048));
    assert_eq!(pick_preview(&liste, 0).map(lange_kante), Some(640));
    assert_eq!(pick_preview(&liste, u32::MAX).map(lange_kante), Some(6048));
    assert!(pick_preview(&[], 1000).is_none());

    let Some(bytes) = lesen("Nikon_Z6III_lossless.NEF") else {
        assert!(
            !testutil::require_fixtures(),
            "Nikon_Z6III_lossless.NEF fehlt"
        );
        return;
    };
    let vorschauen = jpeg_previews(&bytes);
    for p in &vorschauen {
        eprintln!("Z6III lossless: {}x{} @ {:?}", p.width, p.height, p.range);
        assert_eq!(
            sof_masse(&bytes[p.range.clone()]),
            Some((p.width, p.height)),
            "Masse aus dem SOF"
        );
    }
    assert!(vorschauen.len() >= 2, "nur {} Vorschauen", vorschauen.len());
    let mut masse: Vec<(u32, u32)> = vorschauen.iter().map(|p| (p.width, p.height)).collect();
    masse.sort();
    assert_eq!(masse, Z6III_VORSCHAUEN, "Vorschauen wie exiftool");
    let p = pick_preview(&vorschauen, 1600).expect("Vorschau >= 1600");
    assert_eq!((p.width, p.height), (1620, 1080));
    let gross = largest_jpeg_preview(&bytes).expect("groesste Vorschau");
    assert_eq!(sof_masse(&bytes[gross]), Some((6048, 4032)));
}

#[test]
fn vorschauen_aus_allen_ifds() {
    for le in [true, false] {
        let preview_ifd = Ifd::neu(vec![(0x0201, Wert::Jpeg(mini_jpeg(640, 424)))]);
        let exif = Ifd::neu(vec![(
            0x927C,
            Wert::NikonMakernote {
                le,
                ifd: Ifd::neu(vec![(0x0011, Wert::Ifd(preview_ifd))]),
            },
        )]);
        let ifd0 = Ifd::neu(vec![
            (0x0201, Wert::Jpeg(mini_jpeg(160, 120))),
            (
                0x014A,
                Wert::SubIfds(vec![
                    Ifd::neu(vec![(0x0201, Wert::Jpeg(mini_jpeg(6048, 4032)))]),
                    Ifd::neu(vec![(0x0100, Wert::Long(6064))]),
                    Ifd::neu(vec![(0x0201, Wert::Jpeg(mini_jpeg(1620, 1080)))]),
                ]),
            ),
            (0x8769, Wert::Ifd(exif)),
        ])
        .mit_naechstem(Ifd::neu(vec![(0x0201, Wert::Jpeg(mini_jpeg(320, 200)))]));
        let bytes = tiff(le, &ifd0);
        let mut masse: Vec<(u32, u32)> = jpeg_previews(&bytes)
            .iter()
            .map(|p| (p.width, p.height))
            .collect();
        masse.sort();
        assert_eq!(
            masse,
            [
                (160, 120),
                (320, 200),
                (640, 424),
                (1620, 1080),
                (6048, 4032)
            ],
            "le={le}"
        );
        // Ein JPEG-Offset hinter das Dateiende und ein Nicht-JPEG zaehlen nicht.
        let kaputt = tiff(
            le,
            &Ifd::neu(vec![
                (0x0201, Wert::Long(1 << 30)),
                (0x0202, Wert::Long(100)),
            ]),
        );
        assert!(jpeg_previews(&kaputt).is_empty());
        let kein_jpeg = tiff(le, &Ifd::neu(vec![(0x0201, Wert::Jpeg(vec![0x00; 64]))]));
        assert!(jpeg_previews(&kein_jpeg).is_empty());
    }
}

#[test]
fn tiff_inhalt_schlaegt_endung() {
    for le in [true, false] {
        let dng = tiff(le, &Ifd::neu(vec![(0xC612, Wert::Undef(vec![1, 4, 0, 0]))]));
        let tif = tiff(le, &Ifd::neu(vec![(0x0100, Wert::Long(16))]));
        assert!(is_dng(&dng));
        assert!(!is_dng(&tif));
        let src = RawSource::from_bytes("bild.tif", dng);
        assert_eq!(
            refine_format(SourceFormat::Tiff, &src),
            SourceFormat::Raw(RawFormat::Dng),
            "le={le}"
        );
        let src = RawSource::from_bytes("bild.tif", tif);
        assert_eq!(refine_format(SourceFormat::Tiff, &src), SourceFormat::Tiff);
        // Nur `Tiff` wird verfeinert.
        let src = RawSource::from_bytes(
            "bild.nef",
            tiff(le, &Ifd::neu(vec![(0xC612, Wert::Undef(vec![1, 4, 0, 0]))])),
        );
        assert_eq!(
            refine_format(SourceFormat::Raw(RawFormat::Nef), &src),
            SourceFormat::Raw(RawFormat::Nef)
        );
        assert_eq!(refine_format(SourceFormat::Jpeg, &src), SourceFormat::Jpeg);
    }
}

/// xorshift64*: fester Seed, keine Abhaengigkeit.
struct Zufall(u64);

impl Zufall {
    fn naechste(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

/// Alle Leser auf `bytes`: nichts gefunden, keine Panik.
fn nichts_gefunden(bytes: &[u8], fall: &str) {
    assert_eq!(nikon_compression(bytes), None, "{fall}: Kompression");
    assert!(jpeg_previews(bytes).is_empty(), "{fall}: Vorschauen");
    assert!(
        largest_jpeg_preview(bytes).is_none(),
        "{fall}: groesste Vorschau"
    );
    assert!(!is_dng(bytes), "{fall}: DNG");
}

fn le_u16(b: &mut [u8], pos: usize, v: u16) {
    b[pos..pos + 2].copy_from_slice(&v.to_le_bytes());
}

fn le_u32(b: &mut [u8], pos: usize, v: u32) {
    b[pos..pos + 4].copy_from_slice(&v.to_le_bytes());
}

/// IFD mit einem Eintrag (tag 0x0100) und Folge-Offset `next` an `pos`.
fn ifd_an(b: &mut Vec<u8>, pos: usize, next: u32) {
    b.resize(b.len().max(pos + 18), 0);
    le_u16(b, pos, 1);
    le_u16(b, pos + 2, 0x0100);
    le_u16(b, pos + 4, 4);
    le_u32(b, pos + 6, 1);
    le_u32(b, pos + 10, 1);
    le_u32(b, pos + 14, next);
}

#[test]
fn kaputtes_tiff_ohne_panik() {
    let start = Instant::now();

    // IFD-Schleife A -> B -> A, dazu ExifIFD und SubIFDs, die auf sich selbst zeigen.
    let mut schleife = b"II*\0\x08\0\0\0".to_vec();
    ifd_an(&mut schleife, 8, 26);
    ifd_an(&mut schleife, 26, 8);
    nichts_gefunden(&schleife, "Schleife A-B-A");

    let mut selbst = b"II*\0\x08\0\0\0".to_vec();
    selbst.resize(8 + 2 + 3 * 12 + 4, 0);
    le_u16(&mut selbst, 8, 3);
    for (i, tag) in [0x014Au16, 0x8769, 0x0011].into_iter().enumerate() {
        let p = 10 + i * 12;
        le_u16(&mut selbst, p, tag);
        le_u16(&mut selbst, p + 2, 4);
        le_u32(&mut selbst, p + 4, 1);
        le_u32(&mut selbst, p + 8, 8);
    }
    le_u32(&mut selbst, 10 + 36, 8);
    nichts_gefunden(&selbst, "Selbstverweis");

    // IFD-Offset hinter dem Dateiende.
    let mut hinten = b"II*\0".to_vec();
    hinten.extend_from_slice(&0xFFFF_FF00u32.to_le_bytes());
    nichts_gefunden(&hinten, "Offset hinter Ende");

    // Eintragszahl ueber der Grenze. Das Feld ist u16, 70 000 passt nicht hinein:
    // 65 535 (Maximum) und 70 000 mod 65 536 = 4 464, beide > 4096.
    for anzahl in [u16::MAX, (70_000u32 % 65_536) as u16, 4097] {
        let mut viele = b"II*\0\x08\0\0\0".to_vec();
        viele.resize(8 + 2 + usize::from(anzahl) * 12 + 4, 0);
        le_u16(&mut viele, 8, anzahl);
        for i in 0..usize::from(anzahl) {
            let p = 10 + i * 12;
            // Alle Eintraege waeren DNGVersion bzw. JPEG-Zeiger: muss trotzdem verworfen werden.
            le_u16(&mut viele, p, if i % 2 == 0 { 0xC612 } else { 0x0201 });
            le_u16(&mut viele, p + 2, 4);
            le_u32(&mut viele, p + 4, 1);
        }
        nichts_gefunden(&viele, &format!("{anzahl} Eintraege"));
    }

    // Makernote mit 9 Bytes (`Nikon\0` + 3 Bytes, kein eingebettetes TIFF).
    for mn in [
        &b"Nikon\0\x02\x10\0"[..],
        b"Nikon\0\x02\x10\0\0",
        b"Nikon\0\x02\x10\0\0II*\0",
    ] {
        let exif = Ifd::neu(vec![(0x927C, Wert::Undef(mn.to_vec()))]);
        let bytes = tiff(true, &Ifd::neu(vec![(0x8769, Wert::Ifd(exif))]));
        nichts_gefunden(&bytes, &format!("Makernote {} Bytes", mn.len()));
    }

    // Nur der Kopf, kuerzer als der Kopf, leer.
    for kopf in [
        &b"II*\0\x08\0\0\0"[..],
        b"MM\0*\0\0\0\x08",
        b"II*\0",
        b"II",
        b"",
    ] {
        nichts_gefunden(kopf, &format!("Kopf {} Bytes", kopf.len()));
    }

    // Zufallsbytes mit festem Seed, teils mit gueltigem TIFF-Kopf.
    let mut z = Zufall(0x5EED_1234_ABCD_0001);
    for runde in 0..1000 {
        let len = (z.naechste() % 4096) as usize;
        let mut bytes: Vec<u8> = (0..len).map(|_| z.naechste() as u8).collect();
        if runde % 2 == 0 && len >= 8 {
            bytes[..4].copy_from_slice(if runde % 4 == 0 { b"II*\0" } else { b"MM\0*" });
            // IFD0 meist innerhalb der Datei.
            let off = (z.naechste() % len as u64) as u32;
            let b = if runde % 4 == 0 {
                off.to_le_bytes()
            } else {
                off.to_be_bytes()
            };
            bytes[4..8].copy_from_slice(&b);
        }
        nichts_gefunden(&bytes, &format!("Zufall Runde {runde}"));
    }

    let dauer = start.elapsed();
    eprintln!("kaputtes_tiff_ohne_panik: {dauer:?}");
    assert!(
        dauer < Duration::from_secs(1),
        "kaputte TIFFs brauchten {dauer:?}"
    );
}
