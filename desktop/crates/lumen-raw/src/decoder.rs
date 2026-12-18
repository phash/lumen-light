//! Decoder-Schicht nach den Naehten der Plugin-Spec (§6, reduziert):
//! `Decoder`-Trait, `ImageSink`, `DecoderRegistry` mit LibRaw und `image`
//! eingebaut, Antwortpruefung im Host.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::image_decoder::ImageDecoder;
use crate::libraw_decoder::LibRawDecoder;
use crate::{
    DecodeMode, EmbeddedPreview, RawError, RawMeta, RawSource, Rgb16Image, SourceFormat,
    detect_format, refine_format, tiff,
};

/// Hoechstens so viele Pixel je Kante darf eine Decoder-Antwort haben.
pub const MAX_EDGE: u32 = 16384;
/// Hoechstens so viele Pixel darf eine Bilddatei (JPEG/PNG/TIFF) haben.
/// Sicherheits-Review N2: eine Datei nahe MAX_EDGE^2 braeuchte mehrere GiB
/// (dekodiertes Bild + RGB16 + Ausgabe). 100 MP = 600 MB als RGB16.
pub const MAX_IMAGE_PIXELS: u64 = 100_000_000;
/// Hoechstens so viele Pixel darf eine eingebettete Vorschau haben (Review
/// r2 RAW-2): ein paar KB JPEG mit 16384x16384 im Kopf ergaeben sonst ueber
/// 1 GiB je Vorschaubild-Job. 64 MP deckt volle Kamera-Vorschauen bis
/// 60-MP-Sensoren; groessere Vorschauen sind `TooLarge`.
pub const MAX_PREVIEW_PIXELS: u64 = 64_000_000;
/// Reserve ueber dem dekodierten Bild fuer den JPEG-Decoder selbst.
const PREVIEW_ALLOC_RESERVE: u64 = 32 << 20;
/// Hoechstens so viele Bytes Text (Hersteller, Modell, Objektiv) in `RawMeta`.
pub const MAX_META_BYTES: usize = 65536;

/// Fehlercode fuer `Corrupt`, wenn kein LibRaw-Code vorliegt.
const OHNE_CODE: i32 = -1;

/// Zustaendigkeit eines Decoders fuer eine Datei.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    No,
    Fallback,
    Primary,
}

/// Kontext eines Decode-Auftrags: Abbruch und Threadgrenze.
#[derive(Debug, Clone, Default)]
pub struct TaskCx {
    pub cancel: Arc<AtomicBool>,
    /// Hoechstens so viele OpenMP-Threads (nur LibRaw), `None` = alle.
    pub max_threads: Option<u32>,
}

impl TaskCx {
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// Pixelformat, das ein Decoder anfordert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// 16 bit RGB verschachtelt, `w * h * 3` Werte.
    Rgb16,
}

/// Ausgabepuffer, den der Host bereitstellt.
pub trait ImageSink {
    fn alloc(&mut self, w: u32, h: u32, f: PixelFormat) -> Result<&mut [u16], RawError>;
}

/// `ImageSink` in einen `Vec`; prueft die Kanten vor dem Allokieren.
#[derive(Debug, Default)]
pub struct VecSink {
    image: Option<Rgb16Image>,
}

impl VecSink {
    pub fn new() -> VecSink {
        VecSink::default()
    }

    /// Das zuletzt angeforderte Bild, `None` ohne `alloc`.
    pub fn into_image(self) -> Option<Rgb16Image> {
        self.image
    }
}

impl ImageSink for VecSink {
    fn alloc(&mut self, w: u32, h: u32, f: PixelFormat) -> Result<&mut [u16], RawError> {
        let PixelFormat::Rgb16 = f;
        if w > MAX_EDGE || h > MAX_EDGE {
            return Err(RawError::TooLarge {
                width: w,
                height: h,
            });
        }
        if w == 0 || h == 0 {
            return Err(corrupt(format!("leeres Bild {w}x{h}")));
        }
        let n = w as usize * h as usize * 3;
        // Alten Puffer zuerst freigeben, dann fehlbar reservieren statt abzubrechen.
        self.image = None;
        let mut data = Vec::new();
        data.try_reserve_exact(n)
            .map_err(|_| RawError::OutOfMemory)?;
        data.resize(n, 0);
        let img = self.image.insert(Rgb16Image {
            width: w,
            height: h,
            data,
        });
        Ok(&mut img.data)
    }
}

/// Eingebettete JPEG-Vorschau und die EXIF-Orientierung 1..8, die der
/// Decoder dazu kennt (`None` = keine eigene).
pub type OrientedPreview = (Vec<u8>, Option<u8>);

/// Ein Decoder (eingebaut oder spaeter Plugin).
pub trait Decoder: Send + Sync {
    /// Stabile Kennung (`libraw`, `image`, Plugin-ID).
    fn id(&self) -> &str;
    /// Zustaendigkeit nach Kopf (erste 4 KiB) und Endung (klein, ohne Punkt).
    fn probe(&self, head: &[u8], ext: &str) -> Claim;
    /// Eingebettete JPEG-Vorschau; die kleinste mit langer Kante
    /// `>= min_long_edge`, sonst die groesste (Ruling 16).
    fn embedded_preview(
        &self,
        src: &RawSource,
        min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, RawError>;
    /// Metadaten ohne Pixel-Decode (`RawMeta` wie nach `decode`). Standard:
    /// `Unsupported`, dann versucht die Registry den naechsten Kandidaten.
    fn read_meta(&self, src: &RawSource, cx: &TaskCx) -> Result<RawMeta, RawError> {
        let _ = cx;
        Err(RawError::Unsupported {
            detail: format!(
                "{} liest keine Metadaten ohne Decode ({})",
                self.id(),
                src.name()
            ),
        })
    }
    /// Wie `embedded_preview`, dazu die EXIF-Orientierung 1..8, die der
    /// Decoder beim Lesen der Vorschau ohnehin kennt (LibRaw: `sizes.flip`
    /// des Vorschau-Handles, Review r1 RAW-4). Die Registry nimmt sie nur,
    /// wenn weder IFD0 noch das Vorschau-JPEG eine tragen. Ein eigenes
    /// zweites Oeffnen der Datei nur fuer die Orientierung entfaellt damit
    /// (Review r2 RAW-6). Standard: `embedded_preview` ohne Orientierung.
    fn embedded_preview_oriented(
        &self,
        src: &RawSource,
        min_long_edge: u32,
    ) -> Result<Option<OrientedPreview>, RawError> {
        Ok(self
            .embedded_preview(src, min_long_edge)?
            .map(|jpeg| (jpeg, None)))
    }
    /// Dekodiert in den Puffer des Hosts.
    fn decode(
        &self,
        src: &RawSource,
        mode: DecodeMode,
        cx: &TaskCx,
        out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError>;
}

fn corrupt(detail: String) -> RawError {
    RawError::Corrupt {
        code: OHNE_CODE,
        detail,
    }
}

/// Prueft eine Metadaten-Antwort: Text hoechstens 64 KiB, Orientierung 1..8,
/// Masse hoechstens 16384.
pub(crate) fn check_meta(meta: &RawMeta) -> Result<(), RawError> {
    if meta.text_bytes() > MAX_META_BYTES {
        return Err(corrupt(format!(
            "Metadaten-Text {} Bytes (hoechstens {MAX_META_BYTES})",
            meta.text_bytes()
        )));
    }
    if !(1..=8).contains(&meta.exif_orientation) {
        return Err(corrupt(format!(
            "EXIF-Orientierung {} ausserhalb 1..8",
            meta.exif_orientation
        )));
    }
    if let (Some(width), Some(height)) = (meta.width, meta.height)
        && (width > MAX_EDGE || height > MAX_EDGE)
    {
        return Err(RawError::TooLarge { width, height });
    }
    Ok(())
}

/// Prueft die Antwort eines Decoders: Kanten 1..=16384, Pufferlaenge
/// `w * h * 3`, Metadaten-Text hoechstens 64 KiB, Orientierung 1..8.
pub fn check_answer(img: &Rgb16Image, meta: &RawMeta) -> Result<(), RawError> {
    if img.width > MAX_EDGE || img.height > MAX_EDGE {
        return Err(RawError::TooLarge {
            width: img.width,
            height: img.height,
        });
    }
    if img.width == 0 || img.height == 0 {
        return Err(corrupt(format!("leeres Bild {}x{}", img.width, img.height)));
    }
    let erwartet = img.width as usize * img.height as usize * 3;
    if img.data.len() != erwartet {
        return Err(corrupt(format!(
            "Puffer hat {} Werte, erwartet {erwartet} fuer {}x{}",
            img.data.len(),
            img.width,
            img.height
        )));
    }
    if meta.text_bytes() > MAX_META_BYTES {
        return Err(corrupt(format!(
            "Metadaten-Text {} Bytes (hoechstens {MAX_META_BYTES})",
            meta.text_bytes()
        )));
    }
    if !(1..=8).contains(&meta.exif_orientation) {
        return Err(corrupt(format!(
            "EXIF-Orientierung {} ausserhalb 1..8",
            meta.exif_orientation
        )));
    }
    Ok(())
}

/// Fehler, nach denen der naechste Kandidat versucht wird.
fn weiter_versuchen(e: &RawError) -> bool {
    matches!(
        e,
        RawError::Unsupported { .. } | RawError::UnsupportedCompression(_)
    )
}

struct Eintrag {
    decoder: Arc<dyn Decoder>,
    priority: i32,
}

/// Geordnete Decoder: Primary nach Prioritaet (hoeher zuerst), dann Fallback
/// nach Prioritaet; bei Gleichstand die Registrierungsreihenfolge.
pub struct DecoderRegistry {
    decoders: Vec<Eintrag>,
}

impl std::fmt::Debug for DecoderRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.decoders.iter().map(|e| (e.decoder.id(), e.priority)))
            .finish()
    }
}

/// Endung, die ein am Inhalt verfeinertes Format eindeutig macht (eine
/// umbenannte DNG heisst fuer `probe` dann `dng`).
fn endung_fuer(f: SourceFormat) -> Option<&'static str> {
    use crate::RawFormat::*;
    match f {
        SourceFormat::Raw(Dng) => Some("dng"),
        SourceFormat::Raw(Nef) => Some("nef"),
        SourceFormat::Raw(Cr2) => Some("cr2"),
        SourceFormat::Raw(Arw) => Some("arw"),
        SourceFormat::Raw(Nrw) => Some("nrw"),
        SourceFormat::Raw(Pef) => Some("pef"),
        SourceFormat::Raw(Srw) => Some("srw"),
        _ => None,
    }
}

impl DecoderRegistry {
    /// LibRaw (`Primary` fuer RAW, Prioritaet 0) und `image` (`Primary` fuer
    /// JPEG/PNG/TIFF, Prioritaet 0).
    pub fn with_builtin() -> DecoderRegistry {
        let mut r = DecoderRegistry {
            decoders: Vec::new(),
        };
        r.decoders.push(Eintrag {
            decoder: Arc::new(LibRawDecoder),
            priority: 0,
        });
        r.register(Arc::new(ImageDecoder), 0);
        r
    }

    /// Ohne Decoder (Hosts und Tests, die alles selbst registrieren).
    pub fn empty() -> DecoderRegistry {
        DecoderRegistry {
            decoders: Vec::new(),
        }
    }

    pub fn register(&mut self, d: Arc<dyn Decoder>, priority: i32) {
        self.decoders.push(Eintrag {
            decoder: d,
            priority,
        });
    }

    /// `true`, wenn die Quelle nach Magic-Bytes und Inhalt ein RAW ist.
    pub(crate) fn is_raw(src: &RawSource) -> bool {
        matches!(Self::source_format(src), Some(SourceFormat::Raw(_)))
    }

    /// Format nach Magic-Bytes und Inhalt (`refine_format(detect_format(..))`).
    pub(crate) fn source_format(src: &RawSource) -> Option<SourceFormat> {
        Self::probe_args(src).1
    }

    /// `(head, ext)` fuer `probe`: das Format kommt immer aus
    /// `refine_format(detect_format(head, ext), src)`. Hat die Verfeinerung
    /// das Format geaendert (TIFF-Kopf mit DNGVersion), bekommt `probe` die
    /// passende Endung, damit es dasselbe Format sieht.
    fn probe_args(src: &RawSource) -> (String, Option<SourceFormat>) {
        let ext = src.ext();
        let erkannt = detect_format(src.head(), &ext);
        let verfeinert = erkannt.map(|f| refine_format(f, src));
        let ext = match (erkannt, verfeinert) {
            (Some(a), Some(b)) if a != b => endung_fuer(b).map_or(ext, str::to_owned),
            _ => ext,
        };
        (ext, verfeinert)
    }

    /// Kandidaten in Aufrufreihenfolge.
    fn kandidaten(&self, src: &RawSource) -> Vec<&Eintrag> {
        let (ext, _) = Self::probe_args(src);
        let head = src.head();
        let mut liste: Vec<(u8, i32, usize, &Eintrag)> = self
            .decoders
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let rang = match e.decoder.probe(head, &ext) {
                    Claim::Primary => 0,
                    Claim::Fallback => 1,
                    Claim::No => return None,
                };
                Some((rang, e.priority, i, e))
            })
            .collect();
        liste.sort_by_key(|(rang, prio, i, _)| (*rang, std::cmp::Reverse(*prio), *i));
        liste.into_iter().map(|(_, _, _, d)| d).collect()
    }

    /// Nur fuer Tests: Decoder-IDs in Aufrufreihenfolge.
    #[doc(hidden)]
    pub fn __candidates(&self, src: &RawSource) -> Vec<String> {
        self.kandidaten(src)
            .into_iter()
            .map(|e| e.decoder.id().to_owned())
            .collect()
    }

    /// Dekodiert mit dem ersten passenden Decoder. Der naechste Kandidat
    /// kommt nur nach `Unsupported`/`UnsupportedCompression`; jede Antwort
    /// geht durch `check_answer`.
    pub fn decode(
        &self,
        src: &RawSource,
        mode: DecodeMode,
        cx: &TaskCx,
    ) -> Result<(Rgb16Image, RawMeta), RawError> {
        let r = self.decode_ohne_trim(src, mode, cx);
        // Voller Decode: Decoder-Puffer (LibRaw, Ausgabe, ~440 MB bei 24 MP)
        // sind frei, zurueck an das System (N7 Task 16, Ruling B; gilt fuer
        // App und `lumen-bench` gleich).
        if mode == DecodeMode::Full {
            crate::alloc::trim();
        }
        r
    }

    fn decode_ohne_trim(
        &self,
        src: &RawSource,
        mode: DecodeMode,
        cx: &TaskCx,
    ) -> Result<(Rgb16Image, RawMeta), RawError> {
        let mut letzter: Option<RawError> = None;
        for e in self.kandidaten(src) {
            if cx.is_cancelled() {
                return Err(RawError::Cancelled);
            }
            match einmal(e.decoder.as_ref(), src, mode, cx) {
                Ok(antwort) => return Ok(antwort),
                Err(e) if weiter_versuchen(&e) => letzter = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(letzter.unwrap_or_else(|| kein_decoder(src)))
    }

    /// Metadaten ohne Pixel vom ersten Kandidaten, der sie liefert (gleiche
    /// Reihenfolge und Weiter-Regel wie `decode`), Antwort geprueft.
    pub fn read_meta(&self, src: &RawSource, cx: &TaskCx) -> Result<RawMeta, RawError> {
        let mut letzter: Option<RawError> = None;
        for e in self.kandidaten(src) {
            if cx.is_cancelled() {
                return Err(RawError::Cancelled);
            }
            match e.decoder.read_meta(src, cx) {
                Ok(meta) => {
                    check_meta(&meta)?;
                    return Ok(meta);
                }
                Err(e) if weiter_versuchen(&e) => letzter = Some(e),
                Err(e) => return Err(e),
            }
        }
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        Err(letzter.unwrap_or_else(|| kein_decoder(src)))
    }

    /// Eingebettete Vorschau vom ersten Kandidaten, der eine liefert. Masse
    /// aus dem eigenen SOF-Leser, Orientierung aus IFD0 (0x0112) der Quelle,
    /// sonst aus dem EXIF der Vorschau selbst, sonst 1.
    pub fn embedded_preview(
        &self,
        src: &RawSource,
        min_long_edge: u32,
    ) -> Result<Option<EmbeddedPreview>, RawError> {
        for e in self.kandidaten(src) {
            let (jpeg, decoder_orientation) =
                match e.decoder.embedded_preview_oriented(src, min_long_edge) {
                    Ok(Some(j)) => j,
                    Ok(None) => continue,
                    Err(e) if weiter_versuchen(&e) => continue,
                    Err(e) => return Err(e),
                };
            let Some((width, height)) = tiff::jpeg_masse(&jpeg) else {
                continue;
            };
            if width > MAX_EDGE || height > MAX_EDGE {
                return Err(RawError::TooLarge { width, height });
            }
            let orientation = tiff::ifd0_orientation(src.bytes())
                .or_else(|| jpeg_orientation(&jpeg))
                .or_else(|| decoder_orientation.filter(|o| (1..=8).contains(o)))
                .unwrap_or(1);
            return Ok(Some(EmbeddedPreview {
                width,
                height,
                orientation,
                jpeg,
            }));
        }
        Ok(None)
    }
}

/// Ein Decode mit einem Decoder in einen `VecSink`, Antwort geprueft.
fn einmal(
    d: &dyn Decoder,
    src: &RawSource,
    mode: DecodeMode,
    cx: &TaskCx,
) -> Result<(Rgb16Image, RawMeta), RawError> {
    let mut sink = VecSink::new();
    let meta = d.decode(src, mode, cx, &mut sink)?;
    let img = sink
        .into_image()
        .ok_or_else(|| corrupt(format!("Decoder {} lieferte kein Bild", d.id())))?;
    check_answer(&img, &meta)?;
    Ok((img, meta))
}

fn kein_decoder(src: &RawSource) -> RawError {
    RawError::Unsupported {
        detail: format!("kein Decoder fuer {}", src.name()),
    }
}

/// EXIF-Orientierung im JPEG selbst (z. B. RAF: Vorschau mit vollem EXIF).
pub(crate) fn jpeg_orientation(jpeg: &[u8]) -> Option<u8> {
    let exif = exif::Reader::new()
        .read_from_container(&mut std::io::Cursor::new(jpeg))
        .ok()?;
    let o = exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
        .value
        .get_uint(0)?;
    u8::try_from(o).ok().filter(|o| (1..=8).contains(o))
}

/// Dekodiert eine eingebettete Vorschau zu RGBA8 und wendet ihre
/// Orientierung (die des RAW, `EmbeddedPreview::orientation`) an.
pub fn decode_preview_rgba8(p: &EmbeddedPreview) -> Result<(u32, u32, Vec<u8>), RawError> {
    let Some((w, h, komponenten)) = tiff::jpeg_sof(&p.jpeg) else {
        return Err(corrupt("Vorschau ohne lesbaren JPEG-Kopf".to_owned()));
    };
    if w > MAX_EDGE || h > MAX_EDGE || u64::from(w) * u64::from(h) > MAX_PREVIEW_PIXELS {
        return Err(RawError::TooLarge {
            width: w,
            height: h,
        });
    }
    if !matches!(komponenten, 1 | 3) {
        return Err(RawError::Unsupported {
            detail: format!("JPEG-Vorschau mit {komponenten} Komponenten"),
        });
    }
    // Decoder mit Grenzen: die Masse aus dem eigenen SOF-Leser koennen von
    // denen abweichen, die der Decoder liest (zweites SOF o. ae.).
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(&p.jpeg), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(w);
    limits.max_image_height = Some(h);
    limits.max_alloc =
        Some(u64::from(w) * u64::from(h) * u64::from(komponenten) + PREVIEW_ALLOC_RESERVE);
    reader.limits(limits);
    let mut img = reader.decode().map_err(|e| match e {
        image::ImageError::Limits(_) => RawError::TooLarge {
            width: w,
            height: h,
        },
        e => corrupt(format!("Vorschau: {e}")),
    })?;
    // Drehen auf dem kleineren Quellbild, dann verbrauchend nach RGBA:
    // Spitze hoechstens 2x Quelle bzw. Quelle + RGBA (<= 7 Bytes/Pixel).
    if let Some(o) = image::metadata::Orientation::from_exif(p.orientation) {
        img.apply_orientation(o);
    }
    let rgba = img.into_rgba8();
    Ok((rgba.width(), rgba.height(), rgba.into_raw()))
}
