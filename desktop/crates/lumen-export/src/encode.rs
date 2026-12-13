//! Kodieren nach JPEG/PNG (8 bit) und TIFF (16 bit), immer mit sRGB-ICC.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use lumen_raw::Rgb16Image;
use tiff::encoder::{Compression, DeflateLevel, TiffEncoder, colortype};
use tiff::tags::{Tag, Type};

use crate::exif::{ExportMeta, exif_bytes, exif_datetime};
use crate::icc::SRGB_ICC;
use crate::options::Format;
use crate::write::ExportError;

fn software() -> String {
    format!("Lumen {}", env!("CARGO_PKG_VERSION"))
}

fn enc<E: std::fmt::Display>(e: E) -> ExportError {
    ExportError::Encode(e.to_string())
}

/// 16 -> 8 bit, gerundet: `(v + 128) / 257` (65535 -> 255).
fn to_8bit(img: &Rgb16Image) -> Vec<u8> {
    img.data
        .iter()
        .map(|&v| ((u32::from(v) + 128) / 257) as u8)
        .collect()
}

pub fn encode(
    img: &Rgb16Image,
    format: Format,
    meta: Option<&ExportMeta>,
) -> Result<Vec<u8>, ExportError> {
    match format {
        Format::Jpeg { quality } => {
            let mut out = Vec::new();
            // image 0.25.10: alle drei Komponenten 1x1 = keine Chroma-Unterabtastung (4:4:4),
            // trotz der Doku "4:2:2" im Quelltext des Encoders.
            let mut e = JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
            meta_and_icc(&mut e, meta)?;
            e.write_image(
                &to_8bit(img),
                img.width,
                img.height,
                ExtendedColorType::Rgb8,
            )
            .map_err(enc)?;
            Ok(out)
        }
        Format::Png => {
            let mut out = Vec::new();
            let mut e = PngEncoder::new(&mut out);
            meta_and_icc(&mut e, meta)?;
            e.write_image(
                &to_8bit(img),
                img.width,
                img.height,
                ExtendedColorType::Rgb8,
            )
            .map_err(enc)?;
            Ok(out)
        }
        Format::Tiff { deflate } => encode_tiff(img, deflate, meta),
    }
}

fn meta_and_icc<E: ImageEncoder>(e: &mut E, meta: Option<&ExportMeta>) -> Result<(), ExportError> {
    e.set_icc_profile(SRGB_ICC.to_vec())
        .map_err(|e| enc(format!("icc: {e:?}")))?;
    if let Some(m) = meta {
        e.set_exif_metadata(exif_bytes(m, &software()))
            .map_err(|e| enc(format!("exif: {e:?}")))?;
    }
    Ok(())
}

fn encode_tiff(
    img: &Rgb16Image,
    deflate: bool,
    meta: Option<&ExportMeta>,
) -> Result<Vec<u8>, ExportError> {
    let mut cur = Cursor::new(Vec::new());
    let mut t = TiffEncoder::new(&mut cur).map_err(enc)?;
    t = t.with_compression(if deflate {
        Compression::Deflate(DeflateLevel::Balanced)
    } else {
        Compression::Uncompressed
    });
    let mut image = t
        .new_image::<colortype::RGB16>(img.width, img.height)
        .map_err(enc)?;
    {
        let d = image.encoder();
        // ICC als UNDEFINED (Tag 34675), nicht BYTE.
        let entry = d
            .write_entry_bytes(Type::UNDEFINED, SRGB_ICC)
            .map_err(enc)?;
        let mut dir = tiff::Directory::empty();
        dir.extend([(Tag::IccProfile, entry)]);
        d.extend_from(&dir);
        if let Some(m) = meta {
            // Leere Texte fehlen (Spec „Fehlende Werte fehlen“).
            if !m.make.is_empty() {
                d.write_tag(Tag::Make, m.make.as_str()).map_err(enc)?;
            }
            if !m.model.is_empty() {
                d.write_tag(Tag::Model, m.model.as_str()).map_err(enc)?;
            }
            if let Some(dt) = m.captured_at.and_then(exif_datetime) {
                d.write_tag(Tag::DateTime, dt.as_str()).map_err(enc)?;
            }
            d.write_tag(Tag::Software, software().as_str())
                .map_err(enc)?;
        }
    }
    image.write_data(&img.data).map_err(enc)?;
    Ok(cur.into_inner())
}
