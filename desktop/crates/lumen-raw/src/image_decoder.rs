//! Eingebauter Decoder fuer JPEG, PNG und TIFF ueber das `image`-Crate.
//!
//! Ruling 15: EXIF-Orientierung wird angewendet (wie `createImageBitmap` im
//! Browser), 8 bit wird `v * 257`, Grau wird auf RGB verteilt, Alpha faellt
//! weg, CMYK-JPEG ist `Unsupported`. `Half` und `Full` liefern hier dasselbe
//! Bild in voller Groesse (kein `half_size` ausserhalb von LibRaw).

use std::io::Cursor;

use image::ImageDecoder as _;

use crate::decoder::{Claim, Decoder, ImageSink, MAX_EDGE, MAX_IMAGE_PIXELS, PixelFormat, TaskCx};
use crate::meta::exif_meta;
use crate::{DecodeMode, RawError, RawMeta, RawSource, SourceFormat, detect_format, tiff};

/// `image`-Crate mit den Formaten jpeg, png, tiff.
#[derive(Debug, Clone, Copy, Default)]
pub struct ImageDecoder;

fn bildformat(head: &[u8], ext: &str) -> Option<image::ImageFormat> {
    match detect_format(head, ext)? {
        SourceFormat::Jpeg => Some(image::ImageFormat::Jpeg),
        SourceFormat::Png => Some(image::ImageFormat::Png),
        SourceFormat::Tiff => Some(image::ImageFormat::Tiff),
        SourceFormat::Raw(_) => None,
    }
}

fn bildfehler(e: image::ImageError) -> RawError {
    match e {
        image::ImageError::Unsupported(u) => RawError::Unsupported {
            detail: u.to_string(),
        },
        image::ImageError::IoError(io) => RawError::Io(io),
        image::ImageError::Limits(l) => {
            if matches!(l.kind(), image::error::LimitErrorKind::InsufficientMemory) {
                RawError::OutOfMemory
            } else {
                RawError::Corrupt {
                    code: -1,
                    detail: l.to_string(),
                }
            }
        }
        other => RawError::Corrupt {
            code: -1,
            detail: other.to_string(),
        },
    }
}

impl Decoder for ImageDecoder {
    fn id(&self) -> &str {
        "image"
    }

    fn probe(&self, head: &[u8], ext: &str) -> Claim {
        if bildformat(head, ext).is_some() {
            Claim::Primary
        } else {
            Claim::No
        }
    }

    /// JPEG/PNG/TIFF haben keine eigene Vorschau-Stufe: das Bild selbst ist klein genug.
    fn embedded_preview(
        &self,
        _src: &RawSource,
        _min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, RawError> {
        Ok(None)
    }

    fn decode(
        &self,
        src: &RawSource,
        _mode: DecodeMode,
        cx: &TaskCx,
        out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        let format = bildformat(src.head(), &src.ext()).ok_or_else(|| RawError::Unsupported {
            detail: format!("{} ist kein JPEG/PNG/TIFF", src.name()),
        })?;
        // Ruling 18: eigene Kopie, nicht das mmap.
        let bytes = src.read_all()?;
        if format == image::ImageFormat::Jpeg {
            // CMYK/YCCK (4 Komponenten) wuerde zune still umrechnen: vorher ablehnen.
            match tiff::jpeg_sof(&bytes) {
                Some((_, _, 1 | 3)) => {}
                Some((_, _, n)) => {
                    return Err(RawError::Unsupported {
                        detail: format!(
                            "JPEG mit {n} Farbkomponenten (CMYK) wird nicht unterstützt"
                        ),
                    });
                }
                None => {
                    return Err(RawError::Corrupt {
                        code: -1,
                        detail: "JPEG ohne lesbaren SOF".to_owned(),
                    });
                }
            }
        }

        let mut reader = image::ImageReader::with_format(Cursor::new(&bytes[..]), format);
        // Keine max_image_width/height: image prueft sie schon in
        // into_decoder und meldet DimensionError (= Corrupt). Die eigene
        // Kantenpruefung unten liefert TooLarge mit den echten Massen.
        let mut limits = image::Limits::default();
        // MAX_IMAGE_PIXELS * RGBA16 passt; groesser verhindert die
        // Pixelpruefung unten schon vor dem Dekodieren.
        limits.max_alloc = Some(MAX_IMAGE_PIXELS * 8 + (64 << 20));
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(bildfehler)?;
        let (w, h) = decoder.dimensions();
        if w > MAX_EDGE || h > MAX_EDGE || u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS {
            return Err(RawError::TooLarge {
                width: w,
                height: h,
            });
        }
        let orientation = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut img = image::DynamicImage::from_decoder(decoder).map_err(bildfehler)?;
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        img.apply_orientation(orientation);
        // into_rgb16 verbraucht img: das dekodierte Bild ist frei, bevor
        // der Ausgabepuffer angelegt wird (Spitze = RGB16 + Ausgabe).
        let rgb = img.into_rgb16();
        let ziel = out.alloc(rgb.width(), rgb.height(), PixelFormat::Rgb16)?;
        let quelle = rgb.as_raw();
        if ziel.len() != quelle.len() {
            return Err(RawError::Corrupt {
                code: -1,
                detail: format!("Ausgabepuffer {} statt {} Werte", ziel.len(), quelle.len()),
            });
        }
        ziel.copy_from_slice(quelle);

        let exif = exif_meta(&bytes);
        Ok(RawMeta {
            make: exif.make,
            model: exif.model,
            focal_len: exif.focal_len,
            orientation_applied: true,
            lens: exif.lens,
            captured_at: exif.captured_at,
            exif_orientation: orientation.to_exif(),
            compression: None,
        })
    }
}
