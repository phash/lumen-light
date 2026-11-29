//! JPEG-Bytes fuer Tests: Bilder mit dem `image`-Encoder bauen, ein EXIF-APP1
//! einsetzen und den SOF auf vier Komponenten (CMYK-Kopf) patchen.

#![allow(dead_code)]

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, RgbImage};

/// RGB-JPEG aus dem `image`-Encoder (Qualitaet 90).
pub fn rgb_jpeg(bild: RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
    DynamicImage::ImageRgb8(bild)
        .write_with_encoder(enc)
        .expect("JPEG kodieren");
    out
}

/// Kodiert `bild` im gegebenen Format (PNG fuer die Sonderfaelle).
pub fn kodiert(bild: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    bild.write_to(&mut out, format).expect("kodieren");
    out.into_inner()
}

/// Setzt `Exif\0\0` + `tiff` als APP1 direkt hinter SOI.
pub fn mit_exif(jpeg: &[u8], tiff: &[u8]) -> Vec<u8> {
    assert!(jpeg.starts_with(&[0xFF, 0xD8]), "kein JPEG");
    let mut nutzlast = b"Exif\0\0".to_vec();
    nutzlast.extend_from_slice(tiff);
    let laenge = u16::try_from(nutzlast.len() + 2).expect("APP1 zu lang");
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend_from_slice(&laenge.to_be_bytes());
    out.extend_from_slice(&nutzlast);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// Position des ersten SOF0/SOF1/SOF2-Markers (Index des `FF`).
fn sof_pos(jpeg: &[u8]) -> usize {
    let mut i = 2;
    loop {
        assert_eq!(jpeg[i], 0xFF, "Marker erwartet bei {i}");
        let m = jpeg[i + 1];
        if matches!(m, 0xC0..=0xC2) {
            return i;
        }
        assert_ne!(m, 0xDA, "kein SOF vor dem Scan");
        let len = usize::from(u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]));
        i += 2 + len;
    }
}

/// Komponentenzahl im SOF.
pub fn sof_komponenten(jpeg: &[u8]) -> u8 {
    jpeg[sof_pos(jpeg) + 9]
}

/// Macht aus dem SOF eines 3-Komponenten-JPEG einen CMYK-Kopf: Anzahl 4 und
/// ein vierter Komponenten-Eintrag (ID 4, Sampling 1x1, Tabelle 0). Der Scan
/// bleibt unveraendert; dekodierbar ist das Ergebnis nicht, es soll vorher
/// abgelehnt werden.
pub fn als_cmyk(jpeg: &[u8]) -> Vec<u8> {
    let p = sof_pos(jpeg);
    let len = usize::from(u16::from_be_bytes([jpeg[p + 2], jpeg[p + 3]]));
    assert_eq!(jpeg[p + 9], 3, "3 Komponenten erwartet");
    let mut out = jpeg[..p + 2 + len].to_vec();
    out[p + 9] = 4;
    let neu = u16::try_from(len + 3).expect("SOF-Laenge");
    out[p + 2..p + 4].copy_from_slice(&neu.to_be_bytes());
    out.extend_from_slice(&[4, 0x11, 0]);
    out.extend_from_slice(&jpeg[p + 2 + len..]);
    out
}
