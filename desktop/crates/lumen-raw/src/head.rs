//! Kopf-Leser: Aufnahmedatum, Orientierung und Groesse aus einem begrenzten
//! Praefix der Datei, ohne LibRaw und ohne mmap (A43). Fuer den Karten-Scan
//! des Kamera-Imports: LibRaw braeuchte die ganze Datei.
//!
//! Gelesen werden hoechstens `HEAD_PREFIX` Bytes; fehlt danach das Datum und
//! ist die Datei laenger, einmal bis `HEAD_MAX` (nur die fehlenden Bytes).
//! Formate: TIFF-basierte RAWs (NEF, NRW, CR2, ARW, DNG, ORF, RW2, PEF, SRW)
//! und TIFF ueber IFD0 + EXIF-IFD, JPEG ueber APP1-EXIF, CR3 ueber ISOBMFF
//! (`moov` -> `uuid` -> `CMT1`/`CMT2`), RAF ueber den Kopfverweis auf das
//! eingebettete JPEG. Datum wie `read_meta`: `DateTimeOriginal`, sonst
//! `DateTime`, als naive Sekunden seit 1970 (Kamerazeit, keine Zone).
//! Unplausibel (Jahr ausserhalb 1900..=2100, Monat/Tag 0, ungueltiger Tag)
//! -> `None`. Unbekannter oder kaputter Aufbau ergibt leere Felder, nie einen
//! Fehler und nie eine Panik.

use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use crate::meta::{naive_seconds, oriented_size};
use crate::source::open_file_read;
use crate::tiff::{Besuch, Eintrag, TAG_EXIF_IFD, TAG_ORIENTATION, Tiff, finde};

/// Erstes Praefix des Kopf-Lesers.
pub const HEAD_PREFIX: usize = 256 * 1024;
/// Hoechstens so viele Bytes liest der Kopf-Leser je Datei.
pub const HEAD_MAX: usize = 4 * 1024 * 1024;

const TAG_BREITE: u16 = 0x0100;
const TAG_HOEHE: u16 = 0x0101;
const TAG_NEW_SUBFILE_TYPE: u16 = 0x00FE;
const TAG_DATETIME: u16 = 0x0132;
const TAG_DATETIME_ORIGINAL: u16 = 0x9003;
const TAG_EXIF_BREITE: u16 = 0xA002;
const TAG_EXIF_HOEHE: u16 = 0xA003;

/// RAF: Offset und Laenge des eingebetteten JPEG (Big Endian) im Dateikopf.
const RAF_JPEG_OFFSET: usize = 84;
/// Canon-CR3: UUID des Metadaten-Kastens in `moov`.
const CR3_UUID: [u8; 16] = [
    0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B, 0x6A, 0x48,
];

/// Ergebnis des Kopf-Lesers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeadInfo {
    /// Aufnahmezeit der Kamera, naive Sekunden seit 1970 (wie
    /// `RawMeta::captured_at`); `None` wenn nicht gefunden oder unplausibel.
    pub captured_at: Option<i64>,
    /// EXIF-Orientierung 1..8.
    pub orientation: Option<u8>,
    /// Breite nach Orientierung. Schaetzung aus dem Kopf (EXIF-Bildgroesse,
    /// JPEG-SOF, IFD0 eines Vollbilds); kann um den Sensorrand von
    /// `read_meta` abweichen oder fehlen. Verbindlich ist `read_meta`.
    pub width: Option<u32>,
    /// Hoehe nach Orientierung.
    pub height: Option<u32>,
}

/// Liest den Kopf aus `r` (`len` = Dateilaenge). Hoechstens `HEAD_PREFIX`
/// Bytes, einmal auf `HEAD_MAX` erweitert, wenn das Datum fehlt.
/// Lesefehler ergeben das bis dahin Gefundene.
pub fn read_head(r: &mut (impl Read + Seek), len: u64) -> HeadInfo {
    let erstes = len.min(HEAD_PREFIX as u64) as usize;
    let mut buf = Vec::with_capacity(erstes);
    if r.seek(SeekFrom::Start(0)).is_err() || fuellen(r, &mut buf, erstes).is_err() {
        return HeadInfo::default();
    }
    let info = parse(&buf);
    // Datei zu Ende (auch kuerzer als angekuendigt) oder Datum gefunden.
    if info.captured_at.is_some() || buf.len() < erstes || buf.len() as u64 >= len {
        return info;
    }
    let ziel = len.min(HEAD_MAX as u64) as usize;
    buf.reserve_exact(ziel - buf.len());
    if fuellen(r, &mut buf, ziel).is_err() {
        return info;
    }
    parse(&buf)
}

/// `read_head` auf einer Datei, nur lesend (Linux mit `O_NOATIME`, A63).
pub fn read_head_path(path: &Path) -> io::Result<HeadInfo> {
    let mut f = open_file_read(path)?;
    let len = f.metadata()?.len();
    Ok(read_head(&mut f, len))
}

/// Liest weiter, bis `buf` `ziel` Bytes hat oder die Datei endet.
fn fuellen(r: &mut impl Read, buf: &mut Vec<u8>, ziel: usize) -> io::Result<()> {
    let fehlt = ziel.saturating_sub(buf.len()) as u64;
    r.take(fehlt).read_to_end(buf).map(|_| ())
}

fn parse(b: &[u8]) -> HeadInfo {
    if b.starts_with(b"FUJIFILMCCD-RAW") {
        raf(b)
    } else if b.get(4..12) == Some(b"ftypcrx ") {
        cr3(b)
    } else if b.starts_with(&[0xFF, 0xD8]) {
        jpeg(b, true)
    } else {
        let t = teile(b, 0, false);
        let groesse = t.exif_groesse.or(t.ifd0_groesse);
        t.info(groesse)
    }
}

/// Was ein TIFF (IFD0 + EXIF-IFD) hergibt.
#[derive(Default)]
struct Teile {
    orientation: Option<u8>,
    original: Option<i64>,
    datetime: Option<i64>,
    exif_groesse: Option<(u32, u32)>,
    /// IFD0-Groesse nur, wenn IFD0 kein verkleinertes Bild ist
    /// (`NewSubfileType` fehlt oder 0).
    ifd0_groesse: Option<(u32, u32)>,
}

impl Teile {
    fn info(&self, groesse: Option<(u32, u32)>) -> HeadInfo {
        let (width, height) = match groesse {
            Some((w, h)) => {
                let (w, h) = oriented_size(w, h, self.orientation.unwrap_or(1));
                (Some(w), Some(h))
            }
            None => (None, None),
        };
        HeadInfo {
            captured_at: self.original.or(self.datetime),
            orientation: self.orientation,
            width,
            height,
        }
    }
}

fn groesse(t: &Tiff<'_>, e: &[Eintrag], tag_w: u16, tag_h: u16) -> Option<(u32, u32)> {
    let w = t.zahl(finde(e, tag_w)?)?;
    let h = t.zahl(finde(e, tag_h)?)?;
    (w > 0 && h > 0).then_some((w, h))
}

fn datum(t: &Tiff<'_>, e: &[Eintrag], tag: u16) -> Option<i64> {
    parse_datum(t.ascii(finde(e, tag)?)?)
}

/// TIFF mit Kopf bei `basis`. `exif_ist_ifd0`: IFD0 ist selbst das EXIF-IFD
/// (CR3 `CMT2`).
fn teile(b: &[u8], basis: usize, exif_ist_ifd0: bool) -> Teile {
    let Some(t) = Tiff::bei_roh(b, basis) else {
        return Teile::default();
    };
    let mut besuch = Besuch::default();
    let Some((e0, _)) = t.ifd0().and_then(|o| t.ifd(o, &mut besuch)) else {
        return Teile::default();
    };
    let exif = if exif_ist_ifd0 {
        Some(e0.clone())
    } else {
        finde(&e0, TAG_EXIF_IFD)
            .and_then(|e| t.zahl(e))
            .and_then(|o| t.ifd(o, &mut besuch))
            .map(|(e, _)| e)
    };
    let vollbild = finde(&e0, TAG_NEW_SUBFILE_TYPE)
        .and_then(|e| t.zahl(e))
        .is_none_or(|v| v == 0);
    Teile {
        orientation: finde(&e0, TAG_ORIENTATION)
            .and_then(|e| t.zahl(e))
            .and_then(|o| u8::try_from(o).ok())
            .filter(|o| (1..=8).contains(o)),
        original: exif
            .as_deref()
            .and_then(|x| datum(&t, x, TAG_DATETIME_ORIGINAL)),
        datetime: datum(&t, &e0, TAG_DATETIME),
        exif_groesse: exif
            .as_deref()
            .and_then(|x| groesse(&t, x, TAG_EXIF_BREITE, TAG_EXIF_HOEHE)),
        ifd0_groesse: if vollbild {
            groesse(&t, &e0, TAG_BREITE, TAG_HOEHE)
        } else {
            None
        },
    }
}

/// `JJJJ:MM:TT hh:mm:ss` (auch `-`/`/` im Datum, `T` als Trenner) ->
/// naive Sekunden; `None` wenn unplausibel.
fn parse_datum(roh: &[u8]) -> Option<i64> {
    let ende = roh.iter().position(|&c| c == 0).unwrap_or(roh.len());
    let s = roh.get(..ende)?.trim_ascii();
    let zahl = |r: Range<usize>| -> Option<u32> {
        let t = s.get(r)?;
        if !t.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(t).ok()?.parse().ok()
    };
    let trenner = |i: usize, erlaubt: &[u8]| s.get(i).is_some_and(|c| erlaubt.contains(c));
    if !(trenner(4, b":-/")
        && trenner(7, b":-/")
        && trenner(10, b" T")
        && trenner(13, b":")
        && trenner(16, b":"))
    {
        return None;
    }
    let jahr = zahl(0..4)?;
    if !(1900..=2100).contains(&jahr) {
        return None;
    }
    naive_seconds(
        i64::from(jahr),
        zahl(5..7)?,
        zahl(8..10)?,
        zahl(11..13)?,
        zahl(14..16)?,
        zahl(17..19)?,
    )
}

/// JPEG: EXIF aus dem ersten APP1 `Exif\0\0`; Groesse aus dem SOF, wenn
/// `sof_groesse` (bei eingebetteten Vorschauen nicht: das waere die Groesse
/// der Vorschau).
fn jpeg(b: &[u8], sof_groesse: bool) -> HeadInfo {
    let t = app1_exif(b).map_or_else(Teile::default, |basis| teile(b, basis, false));
    let groesse = if sof_groesse {
        crate::tiff::jpeg_masse(b)
    } else {
        None
    };
    t.info(groesse)
}

/// Lage des TIFF-Kopfs im ersten APP1-EXIF-Segment vor dem ersten Scan.
fn app1_exif(b: &[u8]) -> Option<usize> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2usize;
    // Jeder Schritt rueckt mindestens ein Byte vor: endet in O(len).
    loop {
        if *b.get(i)? != 0xFF {
            return None;
        }
        let marker = *b.get(i + 1)?;
        match marker {
            0xFF => i += 1,
            0x01 | 0xD0..=0xD8 => i += 2,
            0xD9 | 0xDA => return None,
            _ => {
                let laenge = usize::from(u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]));
                if laenge < 2 {
                    return None;
                }
                if marker == 0xE1 && b.get(i + 4..i + 10) == Some(b"Exif\0\0") {
                    return Some(i + 10);
                }
                i = i.checked_add(2 + laenge)?;
            }
        }
    }
}

/// RAF: Kopfverweis (Offset 84, Laenge 88, Big Endian) auf das eingebettete
/// JPEG, dessen APP1 das EXIF traegt.
fn raf(b: &[u8]) -> HeadInfo {
    let be = |p: usize| -> Option<usize> {
        let w: [u8; 4] = b.get(p..p.checked_add(4)?)?.try_into().ok()?;
        usize::try_from(u32::from_be_bytes(w)).ok()
    };
    let Some(off) = be(RAF_JPEG_OFFSET) else {
        return HeadInfo::default();
    };
    let laenge = be(RAF_JPEG_OFFSET + 4).unwrap_or(0);
    let ende = off.saturating_add(laenge).min(b.len());
    match b.get(off..ende) {
        Some(j) => jpeg(j, false),
        None => HeadInfo::default(),
    }
}

/// Kinder-Kaesten in `b[bereich]` als (Typ, Lage des Inhalts). Der Inhalt
/// wird am Pufferende abgeschnitten.
fn kaesten(b: &[u8], bereich: Range<usize>) -> Vec<([u8; 4], Range<usize>)> {
    let mut out = Vec::new();
    let ende = bereich.end.min(b.len());
    let mut p = bereich.start;
    while let Some(kopf) = b.get(p..p.saturating_add(8)) {
        if p + 8 > ende {
            break;
        }
        let groesse = u64::from(u32::from_be_bytes([kopf[0], kopf[1], kopf[2], kopf[3]]));
        let typ = [kopf[4], kopf[5], kopf[6], kopf[7]];
        let (kopf_len, groesse) = match groesse {
            // Bis zum Ende des Bereichs.
            0 => (8u64, (ende - p) as u64),
            // 64-bit-Groesse hinter dem Typ.
            1 => {
                let Some(g) = b.get(p + 8..p + 16) else {
                    break;
                };
                let mut w = [0u8; 8];
                w.copy_from_slice(g);
                (16, u64::from_be_bytes(w))
            }
            g => (8, g),
        };
        if groesse < kopf_len {
            break;
        }
        let start = p + kopf_len as usize;
        let box_ende = usize::try_from(groesse)
            .ok()
            .and_then(|g| p.checked_add(g))
            .unwrap_or(usize::MAX);
        out.push((typ, start..box_ende.min(ende)));
        if box_ende >= ende {
            break;
        }
        p = box_ende;
    }
    out
}

/// CR3: `moov` -> `uuid` (Canon) -> `CMT1` (IFD0) und `CMT2` (EXIF-IFD).
fn cr3(b: &[u8]) -> HeadInfo {
    let Some((_, moov)) = kaesten(b, 0..b.len())
        .into_iter()
        .find(|(t, _)| t == b"moov")
    else {
        return HeadInfo::default();
    };
    let Some((_, canon)) = kaesten(b, moov).into_iter().find(|(t, r)| {
        t == b"uuid" && b.get(r.start..r.start.saturating_add(16)) == Some(&CR3_UUID[..])
    }) else {
        return HeadInfo::default();
    };
    let kinder = kaesten(b, canon.start + 16..canon.end);
    let finde_box = |name: &[u8; 4]| kinder.iter().find(|(t, _)| t == name).map(|(_, r)| r);
    let cmt1 = finde_box(b"CMT1").map_or_else(Teile::default, |r| teile(b, r.start, false));
    let cmt2 = finde_box(b"CMT2").map_or_else(Teile::default, |r| teile(b, r.start, true));
    let t = Teile {
        orientation: cmt1.orientation,
        original: cmt2.original,
        datetime: cmt1.datetime,
        exif_groesse: cmt2.exif_groesse,
        ifd0_groesse: None,
    };
    t.info(t.exif_groesse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datum_formen() {
        // Python calendar.timegm((2026, 12, 5, 14, 31, 7, 0, 0, 0)).
        let soll = Some(1_796_481_067);
        assert_eq!(parse_datum(b"2026:12:05 14:31:07\0"), soll);
        assert_eq!(parse_datum(b"2026-12-05T14:31:07"), soll);
        assert_eq!(parse_datum(b" 2026:12:05 14:31:07 "), soll);
        assert_eq!(parse_datum(b"2026:12:05 14:31:07.123"), soll);
        assert_eq!(parse_datum(b"2026:12:05"), None);
        assert_eq!(parse_datum(b"2026:12:05 14:31:0x"), None);
        assert_eq!(parse_datum(b"+026:12:05 14:31:07"), None);
        assert_eq!(parse_datum(b"2026:12:05 24:00:00"), None);
        assert_eq!(parse_datum(b""), None);
    }

    #[test]
    fn kaesten_grenzen() {
        // Groesse 0 = bis zum Ende, Groesse kleiner als der Kopf = Abbruch.
        let mut b = vec![0, 0, 0, 0];
        b.extend_from_slice(b"moov");
        b.extend_from_slice(&[1, 2, 3]);
        assert_eq!(kaesten(&b, 0..b.len()), vec![(*b"moov", 8..11)]);
        let kaputt = [0, 0, 0, 4, b'f', b't', b'y', b'p', 0, 0];
        assert!(kaesten(&kaputt, 0..kaputt.len()).is_empty());
        // Groesser als der Puffer: abgeschnitten.
        let mut gross = vec![0, 0, 0x10, 0];
        gross.extend_from_slice(b"moov");
        gross.extend_from_slice(&[7; 4]);
        assert_eq!(kaesten(&gross, 0..gross.len()), vec![(*b"moov", 8..12)]);
        // Bereich ausserhalb des Puffers.
        assert!(kaesten(&gross, 100..200).is_empty());
    }
}
