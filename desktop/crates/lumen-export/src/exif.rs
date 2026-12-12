//! EXIF "Kamera und Objektiv" als TIFF-Struktur (little endian).
//!
//! Ergebnis beginnt mit `II*\0`, OHNE `Exif\0\0`-Praefix: `image` 0.25.10
//! (`codecs/jpeg/encoder.rs`, `write_exif`) stellt `EXIF_HEADER` selbst voran,
//! `set_exif_metadata` erwartet also genau diese Bytes. Geschrieben werden nur
//! Make, Model, LensModel, DateTimeOriginal, ExposureTime, FNumber, ISO,
//! FocalLength, Orientation = 1, Software, ColorSpace = 1; nie GPS,
//! Seriennummern, MakerNotes oder Besitzer. Leere Texte fehlen in der Datei
//! (Spec „Fehlende Werte fehlen“). ISO ueber 65 535 zusaetzlich als
//! `SensitivityType` 3 + `ISOSpeed` (LONG, EXIF 2.3).
//!
//! Das JPEG-APP1-Segment fasst hoechstens `MAX_APP1_EXIF` Byte (Laenge als
//! u16 inkl. 2 Byte Laenge und 6 Byte `Exif\0\0`). Wird es laenger (z. B.
//! ueberlange Texte einer TIFF-Quelle), fallen Objektiv, Modell, Hersteller
//! in dieser Reihenfolge weg (Review r1 EB-1), nie wird das Segment zu lang.

use lumen_raw::RawMeta;

/// Metadaten, die in die Ausgabedatei wandern.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportMeta {
    pub make: String,
    pub model: String,
    pub lens: Option<String>,
    /// Naive Kamerasekunden seit 1970-01-01T00:00:00.
    pub captured_at: Option<i64>,
    /// Wie `RawMeta::exposure_time` (`1/250`, `2.5`, `30`).
    pub exposure_time: Option<String>,
    pub f_number: Option<f32>,
    pub iso: Option<u32>,
    pub focal_len: Option<f32>,
}

impl From<&RawMeta> for ExportMeta {
    fn from(m: &RawMeta) -> ExportMeta {
        ExportMeta {
            make: m.make.clone(),
            model: m.model.clone(),
            lens: m.lens.clone(),
            captured_at: m.captured_at,
            exposure_time: m.exposure_time.clone(),
            f_number: m.f_number,
            iso: m.iso,
            focal_len: m.focal_len,
        }
    }
}

/// Hoechstlaenge der TIFF-Bytes fuer `set_exif_metadata`: 65 535 (u16)
/// minus 2 Byte Segmentlaenge minus 6 Byte `Exif\0\0`.
pub const MAX_APP1_EXIF: usize = 65_535 - 2 - 6;

const ASCII: u16 = 2;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;

struct Entry {
    tag: u16,
    typ: u16,
    count: u32,
    data: Vec<u8>,
}

fn ascii(tag: u16, s: &str) -> Entry {
    // Nur ASCII ohne NUL; Rest wird ersetzt, damit das Feld gueltig bleibt.
    let mut data: Vec<u8> = s
        .chars()
        .map(|c| {
            if c.is_ascii() && c != '\0' {
                c as u8
            } else {
                b'?'
            }
        })
        .collect();
    data.push(0);
    Entry {
        tag,
        typ: ASCII,
        count: data.len() as u32,
        data,
    }
}

fn short(tag: u16, v: u16) -> Entry {
    Entry {
        tag,
        typ: SHORT,
        count: 1,
        data: v.to_le_bytes().to_vec(),
    }
}

fn long(tag: u16, v: u32) -> Entry {
    Entry {
        tag,
        typ: LONG,
        count: 1,
        data: v.to_le_bytes().to_vec(),
    }
}

fn rational(tag: u16, num: u32, den: u32) -> Entry {
    let mut data = num.to_le_bytes().to_vec();
    data.extend_from_slice(&den.to_le_bytes());
    Entry {
        tag,
        typ: RATIONAL,
        count: 1,
        data,
    }
}

/// Groesse der IFD-Struktur (Zaehler, Eintraege, Folgezeiger, Datenbereich).
fn ifd_size(entries: &[Entry]) -> usize {
    let mut n = 2 + 12 * entries.len() + 4;
    for e in entries {
        if e.data.len() > 4 {
            n += e.data.len().next_multiple_of(2);
        }
    }
    n
}

/// Schreibt eine IFD, die im TIFF bei `offset` beginnt.
fn write_ifd(entries: &[Entry], offset: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(ifd_size(entries));
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut data_off = offset + 2 + 12 * entries.len() + 4;
    let mut area: Vec<u8> = Vec::new();
    for e in entries {
        out.extend_from_slice(&e.tag.to_le_bytes());
        out.extend_from_slice(&e.typ.to_le_bytes());
        out.extend_from_slice(&e.count.to_le_bytes());
        if e.data.len() <= 4 {
            let mut v = e.data.clone();
            v.resize(4, 0);
            out.extend_from_slice(&v);
        } else {
            out.extend_from_slice(&(data_off as u32).to_le_bytes());
            area.extend_from_slice(&e.data);
            if e.data.len() % 2 == 1 {
                area.push(0);
            }
            data_off += e.data.len().next_multiple_of(2);
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&area);
    out
}

/// Tage seit 1970-01-01 -> (Jahr, Monat, Tag), proleptisch gregorianisch.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub(crate) fn exif_datetime(secs: i64) -> Option<String> {
    let (y, mo, d) = civil_from_days(secs.div_euclid(86_400));
    if !(0..=9999).contains(&y) {
        return None;
    }
    let t = secs.rem_euclid(86_400);
    Some(format!(
        "{y:04}:{mo:02}:{d:02} {:02}:{:02}:{:02}",
        t / 3600,
        (t / 60) % 60,
        t % 60
    ))
}

/// `1/250` -> (1, 250); `2.5` -> (25, 10); `30` -> (30, 1).
fn parse_exposure(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    if let Some((a, b)) = s.split_once('/') {
        let (n, d) = (a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?);
        return (d != 0).then_some((n, d));
    }
    match s.split_once('.') {
        None => Some((s.parse().ok()?, 1)),
        Some((i, f)) => {
            if f.is_empty() || f.len() > 6 || !f.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let den = 10u32.pow(f.len() as u32);
            let num = i
                .parse::<u32>()
                .ok()?
                .checked_mul(den)?
                .checked_add(f.parse::<u32>().ok()?)?;
            Some((num, den))
        }
    }
}

/// Ganzzahl -> n/1, sonst auf 1/100 gerundet (2.8 -> 28/10, 1.85 -> 185/100).
fn parse_float(v: f32) -> Option<(u32, u32)> {
    if !v.is_finite() || v <= 0.0 || v > 1.0e8 {
        return None;
    }
    if v.fract() == 0.0 {
        Some((v as u32, 1))
    } else {
        let n = (f64::from(v) * 100.0).round() as u32;
        // Zehntel bleiben Zehntel (2.8 -> 28/10), sonst Hundertstel.
        Some(if n.is_multiple_of(10) {
            (n / 10, 10)
        } else {
            (n, 100)
        })
    }
}

/// TIFF-Bytes (`II*\0`, IFD0 + Exif-IFD) fuer `set_exif_metadata`; nie
/// laenger als `MAX_APP1_EXIF` (optionale Texte fallen sonst weg).
pub fn exif_bytes(m: &ExportMeta, software: &str) -> Vec<u8> {
    let mut m = m.clone();
    loop {
        let out = exif_bytes_roh(&m, software);
        if out.len() <= MAX_APP1_EXIF {
            return out;
        }
        if m.lens.take().is_some() {
            continue;
        }
        if !m.model.is_empty() {
            m.model.clear();
            continue;
        }
        if !m.make.is_empty() {
            m.make.clear();
            continue;
        }
        // Ohne Texte bleiben nur Felder fester Groesse plus `software`
        // (eigener, kurzer Text); laenger geht nicht.
        return out;
    }
}

fn exif_bytes_roh(m: &ExportMeta, software: &str) -> Vec<u8> {
    let mut sub: Vec<Entry> = Vec::new();
    if let Some((n, d)) = m.exposure_time.as_deref().and_then(parse_exposure) {
        sub.push(rational(0x829A, n, d));
    }
    if let Some((n, d)) = m.f_number.and_then(parse_float) {
        sub.push(rational(0x829D, n, d));
    }
    if let Some(iso) = m.iso {
        sub.push(short(0x8827, iso.min(u16::MAX as u32) as u16));
        if iso > u32::from(u16::MAX) {
            // EXIF 2.3: SHORT klemmt, echter Wert als ISOSpeed (LONG).
            sub.push(short(0x8830, 3));
            sub.push(long(0x8833, iso));
        }
    }
    if let Some(dt) = m.captured_at.and_then(exif_datetime) {
        sub.push(ascii(0x9003, &dt));
    }
    if let Some((n, d)) = m.focal_len.and_then(parse_float) {
        sub.push(rational(0x920A, n, d));
    }
    sub.push(short(0xA001, 1));
    if let Some(l) = m.lens.as_deref().filter(|l| !l.is_empty()) {
        sub.push(ascii(0xA434, l));
    }

    let mut ifd0 = Vec::new();
    if !m.make.is_empty() {
        ifd0.push(ascii(0x010F, &m.make));
    }
    if !m.model.is_empty() {
        ifd0.push(ascii(0x0110, &m.model));
    }
    ifd0.push(short(0x0112, 1));
    ifd0.push(ascii(0x0131, software));
    // Zeiger auf die Exif-IFD: Offset haengt nur von der Groesse der IFD0 ab.
    ifd0.push(Entry {
        tag: 0x8769,
        typ: LONG,
        count: 1,
        data: vec![0; 4],
    });
    let sub_off = 8 + ifd_size(&ifd0);
    if let Some(p) = ifd0.last_mut() {
        p.data = (sub_off as u32).to_le_bytes().to_vec();
    }

    let mut out = b"II*\0".to_vec();
    out.extend_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&write_ifd(&ifd0, 8));
    out.extend_from_slice(&write_ifd(&sub, sub_off));
    out
}
