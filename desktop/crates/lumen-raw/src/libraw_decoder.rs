//! Eingebauter LibRaw-Decoder: `Primary` fuer alle RAW-Formate.

use libraw_sys as sys;

use crate::decoder::{Claim, Decoder, ImageSink, PixelFormat, TaskCx, VecSink};
use crate::handle::Handle;
use crate::meta::{flip_to_exif, wall_clock_from_mktime};
use crate::threads::with_thread_cap;
use crate::{
    DecodeMode, RawCompression, RawError, RawMeta, RawSource, Rgb16Image, SourceFormat,
    detect_format, jpeg_previews, nikon_compression, pick_preview, tiff,
};

/// LibRaw mit den Einstellungen von `RAW_DECODE_SETTINGS` (Kamera-WB, sRGB,
/// Auto-Helligkeit 0.005, 16 bit).
#[derive(Debug, Clone, Copy, Default)]
pub struct LibRawDecoder;

impl Decoder for LibRawDecoder {
    fn id(&self) -> &str {
        "libraw"
    }

    fn probe(&self, head: &[u8], ext: &str) -> Claim {
        match detect_format(head, ext) {
            Some(SourceFormat::Raw(_)) => Claim::Primary,
            _ => Claim::No,
        }
    }

    /// Zuerst der eigene IFD-Leser auf dem mmap (NEF auch HE/HE★, DNG, CR2,
    /// ARW). Ist dort keine Vorschau gross genug (CR2 legt die grosse JPEG
    /// in Strips ab, CR3/RAF haben kein TIFF), dazu LibRaw `unpack_thumb`;
    /// genommen wird dann die groessere der beiden.
    fn embedded_preview(
        &self,
        src: &RawSource,
        min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, RawError> {
        let bytes = src.bytes();
        let previews = jpeg_previews(bytes);
        let eigene = pick_preview(&previews, min_long_edge);
        if let Some(p) = eigene
            && p.width.max(p.height) >= min_long_edge
        {
            return Ok(bytes.get(p.range.clone()).map(<[u8]>::to_vec));
        }
        let libraw = match libraw_thumb(src) {
            Ok(t) => t,
            // LibRaw lehnt die Datei ab (z. B. HE): die eigene Vorschau reicht.
            Err(_) if eigene.is_some() => None,
            Err(e) => return Err(e),
        };
        let lange = |j: &[u8]| tiff::jpeg_masse(j).map_or(0, |(w, h)| w.max(h));
        match (eigene, libraw) {
            (Some(p), Some(t)) if lange(&t) <= p.width.max(p.height) => {
                Ok(bytes.get(p.range.clone()).map(<[u8]>::to_vec))
            }
            (_, Some(t)) => Ok(Some(t)),
            (Some(p), None) => Ok(bytes.get(p.range.clone()).map(<[u8]>::to_vec)),
            (None, None) => Ok(None),
        }
    }

    fn decode(
        &self,
        src: &RawSource,
        mode: DecodeMode,
        cx: &TaskCx,
        out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        // Ruling 18: Decode auf eigener Kopie, nicht auf dem mmap.
        let bytes = src.read_all()?;
        with_thread_cap(cx.max_threads, || {
            decode_libraw(&bytes, mode, cx, out).map_err(|e| he_statt(e, &bytes))
        })
    }
}

impl LibRawDecoder {
    /// Half, dann Full aus einem `unpack` (Ruling 17). `on_half` bekommt das
    /// Half-Bild; `false` haelt vor dem vollen Decode an (Ergebnis dann
    /// `Err(Cancelled)`). Liest die eigene Kopie der Datei (Ruling 18).
    pub(crate) fn decode_half_then_full(
        &self,
        src: &RawSource,
        cx: &TaskCx,
        on_half: impl FnOnce(Rgb16Image, RawMeta) -> bool,
    ) -> Result<(Rgb16Image, RawMeta), RawError> {
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        let bytes = src.read_all()?;
        with_thread_cap(cx.max_threads, || {
            half_then_full_libraw(&bytes, cx, on_half).map_err(|e| he_statt(e, &bytes))
        })
    }
}

/// Masse und CFA-Muster nach `libraw_open_buffer` ohne `half_size`:
/// `(sizes.width, sizes.height, idata.filters)`. Nur fuer Tests: zeigt, ob
/// die Rundung in `Handle::set_half_size` (ungerade Bayer-Kante) greift.
#[doc(hidden)]
pub fn __libraw_sizes(path: &std::path::Path) -> Result<(u16, u16, u32), RawError> {
    let src = RawSource::open(path)?;
    let bytes = src.read_all()?;
    let handle = Handle::open(&bytes, false)?;
    Ok(handle.sizes_and_filters())
}

/// LibRaw-Fehler bei Nikon HE/HE★ -> `UnsupportedCompression` mit der
/// festen Meldung. Abbruch und Speichermangel bleiben, wie sie sind.
fn he_statt(e: RawError, bytes: &[u8]) -> RawError {
    match e {
        RawError::Unsupported { .. } | RawError::Corrupt { .. } => match nikon_compression(bytes) {
            Some(c @ (RawCompression::HighEfficiency | RawCompression::HighEfficiencyStar)) => {
                RawError::UnsupportedCompression(c)
            }
            _ => e,
        },
        other => other,
    }
}

/// LibRaw-Vorschau (nur JPEG) aus dem mmap; `None` ohne JPEG-Vorschau.
fn libraw_thumb(src: &RawSource) -> Result<Option<Vec<u8>>, RawError> {
    let mut handle = Handle::open(src.bytes(), false)?;
    if !handle.unpack_thumb()? {
        return Ok(None);
    }
    let mem = handle.make_mem_thumb()?;
    if mem.kind() != sys::LIBRAW_IMAGE_JPEG {
        return Ok(None);
    }
    Ok(Some(mem.bytes().to_vec()))
}

/// Decode ohne die Vorpruefung des Abbruch-Flags (Abbruch nur ueber den
/// LibRaw-Callback).
fn decode_libraw(
    bytes: &[u8],
    mode: DecodeMode,
    cx: &TaskCx,
    out: &mut dyn ImageSink,
) -> Result<RawMeta, RawError> {
    let mut handle = Handle::open(bytes, mode == DecodeMode::Half)?;
    handle.set_cancel(&cx.cancel);
    handle.unpack()?;
    handle.dcraw_process()?;
    ausgeben(&mut handle, bytes, out)
}

/// Half und Full auf einem Handle mit einem `unpack` (Ruling 17): geoeffnet
/// ohne `half_size`, dann `dcraw_process` mit `half_size = 1`, Bild
/// herauskopieren, `on_half`, dann `half_size = 0` und `dcraw_process`
/// noch einmal (`Handle::set_half_size` belegt, warum das geht).
fn half_then_full_libraw(
    bytes: &[u8],
    cx: &TaskCx,
    on_half: impl FnOnce(Rgb16Image, RawMeta) -> bool,
) -> Result<(Rgb16Image, RawMeta), RawError> {
    let abbruch = || {
        if cx.is_cancelled() {
            Err(RawError::Cancelled)
        } else {
            Ok(())
        }
    };
    let mut handle = Handle::open(bytes, false)?;
    handle.set_cancel(&cx.cancel);
    abbruch()?;
    handle.unpack()?;
    abbruch()?;
    handle.set_half_size(true);
    handle.dcraw_process()?;
    let mut sink = VecSink::new();
    let meta = ausgeben(&mut handle, bytes, &mut sink)?;
    let halb = sink.into_image().ok_or_else(kein_bild)?;
    if !on_half(halb, meta) {
        return Err(RawError::Cancelled);
    }
    abbruch()?;
    handle.set_half_size(false);
    handle.dcraw_process()?;
    let mut sink = VecSink::new();
    let meta = ausgeben(&mut handle, bytes, &mut sink)?;
    let voll = sink.into_image().ok_or_else(kein_bild)?;
    Ok((voll, meta))
}

fn kein_bild() -> RawError {
    RawError::Corrupt {
        code: sys::LIBRAW_UNSPECIFIED_ERROR,
        detail: "LibRaw lieferte kein Bild".to_owned(),
    }
}

/// `dcraw_make_mem_image` nach `dcraw_process`, 16 bit RGB in den Puffer.
fn ausgeben(
    handle: &mut Handle<'_>,
    bytes: &[u8],
    out: &mut dyn ImageSink,
) -> Result<RawMeta, RawError> {
    let mem = handle.make_mem_image()?;

    if mem.kind() != sys::LIBRAW_IMAGE_BITMAP || mem.colors() != 3 || mem.bits() != 16 {
        return Err(RawError::Corrupt {
            code: sys::LIBRAW_UNSPECIFIED_ERROR,
            detail: format!(
                "unerwartetes Bildformat: Typ {}, {} Kanaele, {} bit",
                mem.kind(),
                mem.colors(),
                mem.bits()
            ),
        });
    }
    let (width, height) = (mem.width(), mem.height());
    let expected = width as usize * height as usize * 3;
    let raw = mem.bytes();
    if raw.len() < expected * 2 {
        return Err(RawError::Corrupt {
            code: sys::LIBRAW_UNSPECIFIED_ERROR,
            detail: format!(
                "Bildpuffer zu kurz: {} Bytes fuer {width}x{height}",
                raw.len()
            ),
        });
    }
    let ziel = out.alloc(width, height, PixelFormat::Rgb16)?;
    if ziel.len() != expected {
        return Err(RawError::Corrupt {
            code: sys::LIBRAW_UNSPECIFIED_ERROR,
            detail: format!("Ausgabepuffer {} statt {expected} Werte", ziel.len()),
        });
    }
    // LibRaw liefert 16 bit in nativer Byte-Reihenfolge.
    let (pairs, _) = raw[..expected * 2].as_chunks::<2>();
    for (z, c) in ziel.iter_mut().zip(pairs) {
        *z = u16::from_ne_bytes(*c);
    }
    drop(mem);
    Ok(meta_aus(handle, bytes))
}

fn meta_aus(handle: &Handle<'_>, bytes: &[u8]) -> RawMeta {
    let make = handle.make();
    let compression = if make.eq_ignore_ascii_case("nikon") {
        match handle.nef_compression() {
            0 => nikon_compression(bytes),
            v => Some(RawCompression::from_nikon(v)),
        }
    } else {
        None
    };
    RawMeta {
        model: handle.model(),
        focal_len: handle.focal_len(),
        orientation_applied: handle.flip() != 0,
        lens: handle.lens(),
        captured_at: wall_clock_from_mktime(handle.timestamp()),
        exif_orientation: flip_to_exif(handle.flip()),
        compression,
        make,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::testutil;

    /// Abbruch waehrend des Decodes ueber den LibRaw-Callback: das Flag wird
    /// gesetzt, bevor `decode_libraw` startet, die Vorpruefung in `decode`
    /// wird dabei umgangen.
    #[test]
    fn abbruch_ueber_progress_handler() {
        let Some(path) = testutil::fixture("Nikon_D7100.NEF") else {
            assert!(!testutil::require_fixtures(), "Nikon_D7100.NEF fehlt");
            return;
        };
        let bytes = std::fs::read(path).expect("lesbar");
        let cx = TaskCx {
            cancel: Arc::new(AtomicBool::new(true)),
            max_threads: None,
        };
        let mut sink = VecSink::new();
        let res = decode_libraw(&bytes, DecodeMode::Half, &cx, &mut sink);
        assert!(matches!(res, Err(RawError::Cancelled)), "{res:?}");
        assert!(sink.into_image().is_none());

        // Ohne Flag laeuft derselbe Pfad durch.
        cx.cancel.store(false, Ordering::Relaxed);
        let mut sink = VecSink::new();
        decode_libraw(&bytes, DecodeMode::Half, &cx, &mut sink).expect("ohne Abbruch");
        assert!(sink.into_image().is_some());
    }
}
