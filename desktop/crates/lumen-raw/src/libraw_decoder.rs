//! Eingebauter LibRaw-Decoder: `Primary` fuer alle RAW-Formate.

use libraw_sys as sys;

use crate::decoder::{
    Claim, Decoder, ImageSink, MAX_EDGE, OrientedPreview, PixelFormat, TaskCx, jpeg_orientation,
};
use crate::handle::Handle;
use crate::meta::{flip_to_exif, format_exposure, oriented_size, wall_clock_from_mktime};
use crate::threads::with_thread_cap;
use crate::{
    DecodeMode, RawCompression, RawError, RawMeta, RawSource, SourceFormat, detect_format,
    jpeg_previews, nikon_compression, pick_preview, tiff,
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
        Ok(self
            .embedded_preview_oriented(src, min_long_edge)?
            .map(|(jpeg, _)| jpeg))
    }

    /// Wie `embedded_preview`; Orientierung aus `sizes.flip` des Handles,
    /// das LibRaw fuer die Vorschau ohnehin oeffnet (CR3, RAF ohne EXIF im
    /// JPEG), ohne zweites `open_buffer` (Review r2 RAW-6).
    fn embedded_preview_oriented(
        &self,
        src: &RawSource,
        min_long_edge: u32,
    ) -> Result<Option<OrientedPreview>, RawError> {
        let bytes = src.bytes();
        let previews = jpeg_previews(bytes);
        let eigene = pick_preview(&previews, min_long_edge);
        let eigene_jpeg = |p: &crate::JpegPreview| bytes.get(p.range.clone()).map(<[u8]>::to_vec);
        if let Some(p) = eigene
            && p.width.max(p.height) >= min_long_edge
        {
            let Some(j) = eigene_jpeg(p) else {
                return Ok(None);
            };
            // LibRaw nur fragen, wenn weder IFD0 noch das JPEG eine
            // Orientierung tragen (selten, ein Oeffnen ohne `unpack_thumb`).
            let flip = if tiff::ifd0_orientation(bytes).is_none() && jpeg_orientation(&j).is_none()
            {
                Handle::open(bytes, false)
                    .ok()
                    .map(|h| flip_to_exif(h.flip()))
            } else {
                None
            };
            return Ok(Some((j, flip)));
        }
        let (libraw, flip) = match libraw_thumb(src) {
            Ok((t, flip)) => (t, Some(flip)),
            // LibRaw lehnt die Datei ab (z. B. HE): die eigene Vorschau reicht.
            Err(_) if eigene.is_some() => (None, None),
            Err(e) => return Err(e),
        };
        let lange = |j: &[u8]| tiff::jpeg_masse(j).map_or(0, |(w, h)| w.max(h));
        let jpeg = match (eigene, libraw) {
            (Some(p), Some(t)) if lange(&t) <= p.width.max(p.height) => eigene_jpeg(p),
            (_, Some(t)) => Some(t),
            (Some(p), None) => eigene_jpeg(p),
            (None, None) => None,
        };
        Ok(jpeg.map(|j| (j, flip)))
    }

    /// `open_buffer` ohne `unpack`: Kopf und Makernote, nie Pixel. Liest auf
    /// der eigenen Kopie (`read_all`), nicht auf dem mmap: LibRaw folgt
    /// Offsets durch die ganze Datei, und eine waehrenddessen gekuerzte Datei
    /// loeste auf dem Mapping SIGBUS aus (Review r1 RAW-3, Ruling 18 erlaubt
    /// das mmap nur fuer kurze Kopf-/Vorschau-Zugriffe). Die Kopie bleibt in
    /// der Quelle fuer einen folgenden Decode.
    ///
    /// Gemappte Dateien (Linux): LibRaw oeffnet denselben Inode selbst
    /// (`Handle::open_file`) und liest nur, was der Kopf-Parser braucht.
    /// Die Ganzkopie kostete im Import je Bild die volle Dateigroesse an
    /// Lesen und Speicher (Review r2 perf: G3 und RSS). Die Kopie gibt es
    /// nur noch, wenn sie gebraucht wird: Nikon-Kompression ohne LibRaw-Wert
    /// und jeder Fehler (HE-Erkennung `he_statt`, gleicher Fehler wie zuvor).
    fn read_meta(&self, src: &RawSource, cx: &TaskCx) -> Result<RawMeta, RawError> {
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        if let Some(pfad) = src.libraw_reopen_path()
            && let Ok(handle) = Handle::open_file(&pfad)
        {
            let size = handle.size();
            return meta_aus(&handle, || src.read_all_cancellable(&cx.cancel), size);
        }
        let bytes = src.read_all_cancellable(&cx.cancel)?;
        let handle = Handle::open(&bytes, false).map_err(|e| he_statt(e, &bytes))?;
        let size = handle.size();
        meta_aus(&handle, || Ok(&bytes[..]), size)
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
        let bytes = src.read_all_cancellable(&cx.cancel)?;
        with_thread_cap(cx.max_threads, || {
            decode_libraw(&bytes, mode, cx, out).map_err(|e| he_statt(e, &bytes))
        })
    }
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
/// LibRaw-Vorschau (nur JPEG) und die EXIF-Orientierung aus `sizes.flip`
/// desselben Handles.
fn libraw_thumb(src: &RawSource) -> Result<(Option<Vec<u8>>, u8), RawError> {
    let mut handle = Handle::open(src.bytes(), false)?;
    let flip = flip_to_exif(handle.flip());
    if !handle.unpack_thumb()? {
        return Ok((None, flip));
    }
    let mem = handle.make_mem_thumb()?;
    if mem.kind() != sys::LIBRAW_IMAGE_JPEG {
        return Ok((None, flip));
    }
    Ok((Some(mem.bytes().to_vec()), flip))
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
    // Groesse nach `open_buffer` (voll, auch bei `half_size`), wie `read_meta`.
    let size = handle.size();
    // Riesige Kanten vor `unpack`/`dcraw_process` ablehnen (Review r1 RAW-7),
    // nicht erst beim Ausgabepuffer nach Sekunden Demosaic und GB Spitze.
    let (aw, ah) = if mode == DecodeMode::Half {
        (size.0.div_ceil(2), size.1.div_ceil(2))
    } else {
        size
    };
    if aw > MAX_EDGE || ah > MAX_EDGE {
        return Err(RawError::TooLarge {
            width: aw,
            height: ah,
        });
    }
    handle.set_cancel(&cx.cancel);
    UNPACKS.with(|n| n.set(n.get() + 1));
    handle.unpack()?;
    handle.dcraw_process()?;
    ausgeben(&mut handle, bytes, size, out)
}

/// `dcraw_make_mem_image` nach `dcraw_process`, 16 bit RGB in den Puffer.
fn ausgeben(
    handle: &mut Handle<'_>,
    bytes: &[u8],
    size: (u32, u32),
    out: &mut dyn ImageSink,
) -> Result<RawMeta, RawError> {
    let mem = handle.make_mem_image()?;
    // Arbeitsbild vor dem Ausgabepuffer freigeben: Spitze des vollen Decodes
    // ohne eine 4 x 16-bit-Kopie (Z6III: 195 MB weniger).
    handle.free_image();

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
    meta_aus(handle, || Ok(bytes), size)
}

/// Metadaten aus dem Handle; `size` = sichtbare Groesse nach dem Oeffnen
/// (vor der Drehung), 0 = unbekannt. `bytes` liefert den Dateiinhalt nur,
/// wenn LibRaw fuer ein Nikon-RAW keine Kompression kennt.
fn meta_aus<B: AsRef<[u8]>>(
    handle: &Handle<'_>,
    bytes: impl FnOnce() -> Result<B, RawError>,
    size: (u32, u32),
) -> Result<RawMeta, RawError> {
    let make = handle.make();
    let compression = if make.eq_ignore_ascii_case("nikon") {
        match handle.nef_compression() {
            0 => nikon_compression(bytes()?.as_ref()),
            v => Some(RawCompression::from_nikon(v)),
        }
    } else {
        None
    };
    let exif_orientation = flip_to_exif(handle.flip());
    let (width, height) = match size {
        (0, _) | (_, 0) => (None, None),
        (w, h) => {
            let (w, h) = oriented_size(w, h, exif_orientation);
            (Some(w), Some(h))
        }
    };
    Ok(RawMeta {
        model: handle.model(),
        focal_len: handle.focal_len(),
        orientation_applied: handle.flip() != 0,
        lens: handle.lens(),
        captured_at: wall_clock_from_mktime(handle.timestamp()),
        exif_orientation,
        compression,
        make,
        iso: handle.iso(),
        f_number: handle.aperture(),
        exposure_time: handle.shutter().and_then(format_exposure),
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::decoder::VecSink;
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

thread_local! {
    /// Anzahl `unpack`-Aufrufe auf diesem Thread (Testhaken, Review r1 RAW-7).
    static UNPACKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Nur fuer Tests: `unpack`-Aufrufe von LibRaw auf dem aufrufenden Thread.
#[doc(hidden)]
pub fn __unpacks_on_this_thread() -> usize {
    UNPACKS.with(std::cell::Cell::get)
}
