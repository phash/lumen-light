//! Vorschaubild fuers Veroeffentlichen (N9 Task 14, Spec „Veröffentlichen aus
//! der App“): JPEG, lange Kante hoechstens 1600 px, Stufen Q85 -> Q75 -> Q65
//! (1600 px) -> 1280 px Q75, danach `PreviewTooBig`; ohne EXIF/XMP.

use std::io::Cursor;

use image::ImageDecoder;
use image::codecs::jpeg::JpegDecoder;
use lumen_export::{
    Format, MULTIPART_RESERVE, PREVIEW_STEPS, PreviewTooBig, REQUEST_LIMIT, SRGB_ICC, Size, encode,
    encode_preview_under, preview_limit, resize_to,
};
use lumen_raw::Rgb16Image;

/// Verlauf mit deterministischem Rauschen der Amplitude `amp` (xorshift).
fn rauschbild(w: u32, h: u32, amp: u32) -> Rgb16Image {
    let mut s = 0x2545_F491_4F6C_DD1Du64;
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let basis = [
                (x * 40_000 / w) + 8_000,
                (y * 40_000 / h) + 8_000,
                ((x + y) * 20_000 / (w + h)) + 16_000,
            ];
            for b in basis {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                let r = (s >> 40) as u32 % (2 * amp + 1);
                data.push((b + r).saturating_sub(amp).min(65_535) as u16);
            }
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

/// Segmente bis SOS: (Marker, Laenge).
fn segmente(jpeg: &[u8]) -> Vec<u8> {
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "SOI");
    let mut i = 2;
    let mut out = Vec::new();
    while i + 4 <= jpeg.len() {
        assert_eq!(jpeg[i], 0xFF);
        let m = jpeg[i + 1];
        out.push(m);
        if m == 0xDA {
            break;
        }
        let len = usize::from(jpeg[i + 2]) << 8 | usize::from(jpeg[i + 3]);
        i += 2 + len;
    }
    out
}

#[test]
fn grenze_aus_preset_teil() {
    assert_eq!(REQUEST_LIMIT, 1024 * 1024);
    assert_eq!(MULTIPART_RESERVE, 4 * 1024);
    assert_eq!(preview_limit(1000), 1024 * 1024 - 1000 - 4096);
    assert_eq!(preview_limit(usize::MAX), 0);
}

#[test]
fn stufen_exakt() {
    assert_eq!(
        PREVIEW_STEPS,
        [(1600, 85), (1600, 75), (1600, 65), (1280, 75)]
    );
}

#[test]
fn rauschbild_6000x4000_passt_ohne_exif_und_xmp() {
    let img = rauschbild(6000, 4000, 6_000);
    let limit = preview_limit(3_000);
    let jpeg = encode_preview_under(&img, limit).expect("passt");
    assert!(jpeg.len() <= limit, "{} > {limit}", jpeg.len());
    let mut d = JpegDecoder::new(Cursor::new(&jpeg)).unwrap();
    let (w, h) = d.dimensions();
    assert!(w.max(h) <= 1600, "{w}x{h}");
    assert_eq!(w.max(h), 1600, "erste Stufen mit 1600 px");
    // sRGB-Kennzeichnung bleibt, sonst keine Metadaten.
    assert_eq!(d.icc_profile().unwrap().unwrap(), SRGB_ICC);
    assert!(d.exif_metadata().unwrap().is_none(), "kein EXIF");
    let seg = segmente(&jpeg);
    assert!(!seg.contains(&0xE1), "kein APP1 (EXIF/XMP): {seg:x?}");
}

#[test]
fn naechste_stufe_wenn_zu_gross() {
    let img = rauschbild(3200, 2000, 12_000);
    let klein = resize_to(&img, Size::LongEdge(1600));
    let q85 = encode(&klein, Format::Jpeg { quality: 85 }, None).unwrap();
    let q75 = encode(&klein, Format::Jpeg { quality: 75 }, None).unwrap();
    assert!(q75.len() < q85.len());
    // Grenze zwischen Q75 und Q85: Ergebnis ist genau die Q75-Stufe.
    let r = encode_preview_under(&img, q85.len() - 1).expect("Q75 passt");
    assert_eq!(r, q75);
    // Genau passend: Q85.
    assert_eq!(encode_preview_under(&img, q85.len()).unwrap(), q85);
    // Zwischen 1280/Q75 und 1600/Q65: letzte Stufe.
    let k1280 = resize_to(&img, Size::LongEdge(1280));
    let letzte = encode(&k1280, Format::Jpeg { quality: 75 }, None).unwrap();
    let q65 = encode(&klein, Format::Jpeg { quality: 65 }, None).unwrap();
    assert!(letzte.len() < q65.len());
    assert_eq!(encode_preview_under(&img, letzte.len()).unwrap(), letzte);
}

#[test]
fn extrembild_zu_gross() {
    let img = rauschbild(6000, 4000, 30_000);
    let k1280 = resize_to(&img, Size::LongEdge(1280));
    let letzte = encode(&k1280, Format::Jpeg { quality: 75 }, None).unwrap();
    assert_eq!(
        encode_preview_under(&img, letzte.len() - 1),
        Err(PreviewTooBig)
    );
    assert_eq!(encode_preview_under(&img, 0), Err(PreviewTooBig));
}
