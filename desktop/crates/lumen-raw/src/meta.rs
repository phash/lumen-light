//! Metadaten einer Bildquelle: LibRaw fuer RAW, EXIF (kamadak-exif) fuer
//! JPEG/TIFF/PNG (Ruling 11). Der Schluessel-Wert-`MetadataReader` steht in
//! `meta_registry.rs` (N6, Entscheidung F6). `read_meta` liest nur Kopf und
//! Metadaten, nie Pixel.

use crate::{DecoderRegistry, RawCompression, RawError, RawSource, TaskCx};

/// Metadaten aus dem Bild.
#[derive(Debug, Clone, PartialEq)]
pub struct RawMeta {
    pub make: String,
    pub model: String,
    pub focal_len: Option<f32>,
    /// `true`, wenn die Pixel bereits gemaess EXIF-Orientierung gedreht/gespiegelt sind.
    pub orientation_applied: bool,
    /// Objektiv (LibRaw `lens.Lens` bzw. EXIF `LensModel`), `None` wenn leer.
    pub lens: Option<String>,
    /// Aufnahmezeit als Uhrzeit der Kamera: naive Sekunden seit
    /// 1970-01-01T00:00:00 ohne Zeitzone (EXIF kennt keine).
    pub captured_at: Option<i64>,
    /// EXIF-Orientierung 1..8, `1` wenn unbekannt.
    pub exif_orientation: u8,
    /// Kompression des RAW (bisher nur Nikon).
    pub compression: Option<RawCompression>,
    /// ISO-Empfindlichkeit.
    pub iso: Option<u32>,
    /// Blende (f-Zahl).
    pub f_number: Option<f32>,
    /// Belichtungszeit wie exiftool: `1/250` unter 0,25001 s, sonst eine
    /// Nachkommastelle ohne `.0` (`2.5`, `30`).
    pub exposure_time: Option<String>,
    /// Bildbreite nach Orientierung (Ausgabe des vollen Decodes).
    pub width: Option<u32>,
    /// Bildhoehe nach Orientierung.
    pub height: Option<u32>,
}

impl Default for RawMeta {
    fn default() -> RawMeta {
        RawMeta {
            make: String::new(),
            model: String::new(),
            focal_len: None,
            orientation_applied: false,
            lens: None,
            captured_at: None,
            exif_orientation: 1,
            compression: None,
            iso: None,
            f_number: None,
            exposure_time: None,
            width: None,
            height: None,
        }
    }
}

impl RawMeta {
    /// Bytes aller Text-Felder (fuer die Antwortpruefung).
    pub(crate) fn text_bytes(&self) -> usize {
        self.make.len()
            + self.model.len()
            + self.lens.as_ref().map_or(0, String::len)
            + self.exposure_time.as_ref().map_or(0, String::len)
    }
}

/// Metadaten ohne Pixel-Decode: LibRaw `open_buffer` ohne `unpack` fuer RAW,
/// EXIF und Bildkopf fuer JPEG/PNG/TIFF. Gleiche Werte wie die Meta des
/// vollen Decodes ueber dieselbe Registry.
pub fn read_meta(src: &RawSource, reg: &DecoderRegistry, cx: &TaskCx) -> Result<RawMeta, RawError> {
    reg.read_meta(src, cx)
}

/// Belichtungszeit in Sekunden -> Text wie exiftool `PrintExposureTime`.
pub(crate) fn format_exposure(secs: f64) -> Option<String> {
    if !secs.is_finite() || secs <= 0.0 {
        return None;
    }
    if secs < 0.25001 {
        let n = (0.5 + 1.0 / secs).floor();
        return Some(format!("1/{n:.0}"));
    }
    let t = format!("{secs:.1}");
    Some(
        t.strip_suffix(".0")
            .map_or_else(|| t.clone(), str::to_owned),
    )
}

/// Groesse nach Orientierung: 5..8 vertauschen Breite und Hoehe.
pub(crate) fn oriented_size(w: u32, h: u32, exif_orientation: u8) -> (u32, u32) {
    if (5..=8).contains(&exif_orientation) {
        (h, w)
    } else {
        (w, h)
    }
}

/// Tage seit 1970-01-01 im proleptischen gregorianischen Kalender
/// (Howard Hinnant, `days_from_civil`).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn tage_im_monat(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// Uhrzeitfelder -> naive Sekunden seit 1970 (UTC-Kalenderformel, keine
/// Zeitzone). `None` bei ungueltigen Feldern (Monat 13, 30. Februar, ...).
pub(crate) fn naive_seconds(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> Option<i64> {
    if !(1..=12).contains(&mo) || d == 0 || d > tage_im_monat(y, mo) {
        return None;
    }
    // Sekunde 60 = Schaltsekunde, wie EXIF sie erlaubt.
    if h > 23 || mi > 59 || s > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + i64::from(h * 3600 + mi * 60 + s))
}

/// LibRaw `sizes.flip` -> EXIF-Orientierung. LibRaw bildet EXIF auf `flip`
/// mit `"50132467"[o & 7]` ab; hier die Umkehrung (0->1, 3->3, 5->8, 6->6).
pub(crate) fn flip_to_exif(flip: i32) -> u8 {
    match flip {
        1 => 2,
        3 => 3,
        2 => 4,
        4 => 5,
        6 => 6,
        7 => 7,
        5 => 8,
        _ => 1,
    }
}

/// Unix-Sekunden als Uhrzeit der lokalen Zeitzone in naiven Sekunden (dieselbe
/// Skala wie `RawMeta::captured_at`); fuer den Rueckfall „mtime in Ortszeit“
/// des Katalogs (Spec N6 A8). `None` fuer Zeiten bis 1970 oder bei Fehlern.
pub fn local_wall_clock(unix_secs: i64) -> Option<i64> {
    wall_clock_from_mktime(libc::time_t::try_from(unix_secs).ok()?)
}

/// LibRaw `other.timestamp` (mit `mktime` gebaut, also lokale Zeit der
/// dekodierenden Maschine) zurueck in die Uhrzeit der Kamera.
pub(crate) fn wall_clock_from_mktime(ts: libc::time_t) -> Option<i64> {
    if ts <= 0 {
        return None;
    }
    // SAFETY: tm ist ein reines C-Struct ohne Invarianten; Null ist gueltig.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    #[cfg(unix)]
    {
        // SAFETY: beide Zeiger sind gueltig; localtime_r ist threadsicher.
        if unsafe { libc::localtime_r(&ts, &mut tm) }.is_null() {
            return None;
        }
    }
    #[cfg(windows)]
    {
        // SAFETY: beide Zeiger sind gueltig; localtime_s ist threadsicher.
        if unsafe { libc::localtime_s(&mut tm, &ts) } != 0 {
            return None;
        }
    }
    let feld = |v: libc::c_int| u32::try_from(v).ok();
    naive_seconds(
        i64::from(tm.tm_year) + 1900,
        feld(tm.tm_mon)? + 1,
        feld(tm.tm_mday)?,
        feld(tm.tm_hour)?,
        feld(tm.tm_min)?,
        feld(tm.tm_sec)?,
    )
}

/// Ergebnis des EXIF-Lesens fuer Nicht-RAW-Quellen.
#[derive(Debug, Default)]
pub(crate) struct ExifMeta {
    pub make: String,
    pub model: String,
    pub lens: Option<String>,
    pub focal_len: Option<f32>,
    pub captured_at: Option<i64>,
    pub iso: Option<u32>,
    pub f_number: Option<f32>,
    pub exposure_time: Option<String>,
}

/// Hoechstlaenge von Make, Model und LensModel in Bytes (Review r1 EB-1):
/// EXIF-ASCII kann beliebig lang sein und landet sonst ungekuerzt im
/// Katalog und im Export-EXIF.
pub const MAX_META_TEXT_BYTES: usize = 256;

/// Kuerzt `s` auf hoechstens `max` Bytes, an einer Zeichengrenze.
pub(crate) fn kuerzen(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mut ende = max;
        while !s.is_char_boundary(ende) {
            ende -= 1;
        }
        s.truncate(ende);
    }
    s
}

fn ascii(exif: &exif::Exif, tag: exif::Tag) -> Option<String> {
    let f = exif.get_field(tag, exif::In::PRIMARY)?;
    let exif::Value::Ascii(teile) = &f.value else {
        return None;
    };
    let roh = teile.first()?;
    let ende = roh.iter().position(|b| *b == 0).unwrap_or(roh.len());
    let text = String::from_utf8_lossy(&roh[..ende]).trim().to_owned();
    let text = kuerzen(text, MAX_META_TEXT_BYTES).trim_end().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Erste Rational-Zahl eines Tags als f64, nur endlich und > 0.
fn rational(exif: &exif::Exif, tag: exif::Tag) -> Option<f64> {
    let f = exif.get_field(tag, exif::In::PRIMARY)?;
    match &f.value {
        exif::Value::Rational(r) => r.first().map(exif::Rational::to_f64),
        _ => None,
    }
    .filter(|v| v.is_finite() && *v > 0.0)
}

fn zeit(exif: &exif::Exif, tag: exif::Tag) -> Option<i64> {
    let f = exif.get_field(tag, exif::In::PRIMARY)?;
    let exif::Value::Ascii(teile) = &f.value else {
        return None;
    };
    let dt = exif::DateTime::from_ascii(teile.first()?).ok()?;
    naive_seconds(
        i64::from(dt.year),
        u32::from(dt.month),
        u32::from(dt.day),
        u32::from(dt.hour),
        u32::from(dt.minute),
        u32::from(dt.second),
    )
}

/// Liest EXIF aus einem JPEG/TIFF/PNG im Speicher. Fehlendes oder kaputtes
/// EXIF ergibt leere Felder, nie einen Fehler.
pub(crate) fn exif_meta(bytes: &[u8]) -> ExifMeta {
    let lesen = |off: u64, len: usize| -> Option<Vec<u8>> {
        let start = usize::try_from(off).ok()?;
        bytes
            .get(start..start.checked_add(len)?)
            .map(<[u8]>::to_vec)
    };
    if let Some(mini) = mini_tiff(&lesen) {
        return exif_aus(exif::Reader::new().read_raw(mini));
    }
    if ist_tiff(bytes) {
        return ExifMeta::default();
    }
    exif_aus(exif::Reader::new().read_from_container(&mut std::io::Cursor::new(bytes)))
}

/// Wie `exif_meta`, liest aber ueber `RawSource::read_at` (positionell, kein
/// mmap, Review r1 RAW-3) und bei TIFF nur die benoetigten Eintraege statt
/// der ganzen Datei (Review r1 RAW-5).
pub(crate) fn exif_meta_src(src: &RawSource) -> ExifMeta {
    let lesen = |off: u64, len: usize| -> Option<Vec<u8>> {
        let mut buf = vec![0; len];
        src.read_at(off, &mut buf).ok()?;
        Some(buf)
    };
    if let Some(mini) = mini_tiff(&lesen) {
        return exif_aus(exif::Reader::new().read_raw(mini));
    }
    if ist_tiff(src.head()) {
        return ExifMeta::default();
    }
    let mut r = std::io::BufReader::new(src.reader());
    exif_aus(exif::Reader::new().read_from_container(&mut r))
}

fn ist_tiff(kopf: &[u8]) -> bool {
    kopf.starts_with(b"II*\0") || kopf.starts_with(b"MM\0*")
}

fn exif_aus(r: Result<exif::Exif, exif::Error>) -> ExifMeta {
    let Ok(exif) = r else {
        return ExifMeta::default();
    };
    let focal_len = rational(&exif, exif::Tag::FocalLength).map(|f| f as f32);
    let iso = exif
        .get_field(exif::Tag::PhotographicSensitivity, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .filter(|v| *v > 0);
    ExifMeta {
        iso,
        f_number: rational(&exif, exif::Tag::FNumber).map(|f| f as f32),
        exposure_time: rational(&exif, exif::Tag::ExposureTime).and_then(format_exposure),
        make: ascii(&exif, exif::Tag::Make).unwrap_or_default(),
        model: ascii(&exif, exif::Tag::Model).unwrap_or_default(),
        lens: ascii(&exif, exif::Tag::LensModel),
        focal_len,
        // Wie LibRaw: DateTimeOriginal, sonst DateTime.
        captured_at: zeit(&exif, exif::Tag::DateTimeOriginal)
            .or_else(|| zeit(&exif, exif::Tag::DateTime)),
    }
}

/// IFD0-Tags, die `exif_aus` braucht: Make, Model, DateTime, ExifIFD-Zeiger.
const IFD0_TAGS: [u16; 4] = [0x010F, 0x0110, 0x0132, 0x8769];
/// ExifIFD-Tags: ExposureTime, FNumber, ISO, DateTimeOriginal, FocalLength,
/// LensModel.
const EXIF_TAGS: [u16; 6] = [0x829A, 0x829D, 0x8827, 0x9003, 0x920A, 0xA434];
/// Obergrenzen fuer den Mini-TIFF-Leser.
const MINI_MAX_EINTRAEGE: usize = 4096;
const MINI_MAX_WERT: usize = 64 * 1024;
/// ASCII-Werte (Make, Model, LensModel, Zeiten) werden nur bis hierhin
/// gelesen; `ascii` kuerzt ohnehin auf `MAX_META_TEXT_BYTES` (Review r2
/// RAW-1).
const MINI_MAX_ASCII: usize = 1024;
/// Gesamtbudget aller kopierten Wertbytes ueber IFD0 und ExifIFD (Review r2
/// RAW-1: ohne Budget erzeugten 4096 gleiche Tags auf denselben Offset
/// GiB-Allokationen aus einer winzigen Datei).
const MINI_BUDGET: usize = 256 * 1024;

/// Bytes je Wert eines TIFF-Typs.
fn typ_groesse(typ: u16) -> Option<usize> {
    Some(match typ {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => return None,
    })
}

/// Ein kopierter IFD-Eintrag: Tag, Typ, Anzahl, Wertbytes (Byte-Reihenfolge
/// der Quelle).
type MiniEintrag = (u16, u16, u32, Vec<u8>);

/// Baut aus einer TIFF-Quelle ein kleines TIFF nur mit den Eintraegen aus
/// `IFD0_TAGS`/`EXIF_TAGS` (Werte unveraendert, gleiche Byte-Reihenfolge).
/// `lesen(offset, laenge)` liest einen Ausschnitt der Quelle. `None`, wenn
/// die Quelle kein TIFF ist oder IFD0 nicht lesbar ist. Ersetzt
/// `read_from_container`, das bei TIFF die ganze Datei kopiert (Review r1
/// RAW-5).
fn mini_tiff(lesen: &dyn Fn(u64, usize) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let kopf = lesen(0, 8)?;
    let le = match &kopf[..4] {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_ = |b: &[u8]| {
        let a = [b[0], b[1]];
        if le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        }
    };
    let u32_ = |b: &[u8]| {
        let a = [b[0], b[1], b[2], b[3]];
        if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        }
    };
    // Verbleibendes Budget fuer Wertbytes, gemeinsam fuer beide IFDs.
    let budget = std::cell::Cell::new(MINI_BUDGET);
    let lies_ifd = |off: u32, tags: &[u16]| -> Option<Vec<MiniEintrag>> {
        let n = usize::from(u16_(&lesen(u64::from(off), 2)?));
        if n == 0 || n > MINI_MAX_EINTRAEGE {
            return None;
        }
        let roh = lesen(u64::from(off) + 2, n * 12)?;
        let mut out: Vec<MiniEintrag> = Vec::new();
        for e in roh.as_chunks::<12>().0 {
            let tag = u16_(&e[0..2]);
            // Je Tag nur das erste Vorkommen (wie kamadak-exif beim Lesen).
            if !tags.contains(&tag) || out.iter().any(|m| m.0 == tag) {
                continue;
            }
            let typ = u16_(&e[2..4]);
            let mut count = u32_(&e[4..8]);
            let Some(mut groesse) = typ_groesse(typ)
                .and_then(|g| g.checked_mul(usize::try_from(count).ok()?))
                .filter(|g| *g > 0 && *g <= MINI_MAX_WERT)
            else {
                continue;
            };
            // Lange ASCII-Werte gekuerzt lesen, mit NUL abgeschlossen.
            let ascii_gekuerzt = typ == 2 && groesse > MINI_MAX_ASCII;
            if ascii_gekuerzt {
                groesse = MINI_MAX_ASCII;
                count = MINI_MAX_ASCII as u32;
            }
            if groesse > budget.get() {
                break;
            }
            let wert = if groesse <= 4 {
                e[8..8 + groesse].to_vec()
            } else {
                let laenge = if ascii_gekuerzt { groesse - 1 } else { groesse };
                match lesen(u64::from(u32_(&e[8..12])), laenge) {
                    Some(mut w) => {
                        if ascii_gekuerzt {
                            w.push(0);
                        }
                        w
                    }
                    None => continue,
                }
            };
            budget.set(budget.get() - groesse);
            out.push((tag, typ, count, wert));
        }
        Some(out)
    };
    let mut ifd0 = lies_ifd(u32_(&kopf[4..8]), &IFD0_TAGS)?;
    let exif_off = ifd0
        .iter()
        .find(|e| e.0 == 0x8769 && matches!(e.1, 4 | 13) && e.2 == 1)
        .map(|e| u32_(&e.3));
    let exif_ifd = exif_off
        .and_then(|o| lies_ifd(o, &EXIF_TAGS))
        .unwrap_or_default();
    ifd0.retain(|e| e.0 != 0x8769);

    let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let ifd_len = |n: usize| 2 + 12 * n + 4;
    let n0 = ifd0.len() + usize::from(!exif_ifd.is_empty());
    let exif_start = 8 + ifd_len(n0);
    let mut daten_pos = exif_start
        + if exif_ifd.is_empty() {
            0
        } else {
            ifd_len(exif_ifd.len())
        };
    let mut daten = Vec::new();
    let mut schreibe_ifd =
        |out: &mut Vec<u8>, eintraege: Vec<MiniEintrag>, exif_zeiger: Option<u32>| {
            let mut alle = eintraege;
            if let Some(z) = exif_zeiger {
                alle.push((0x8769, 4, 1, w32(z).to_vec()));
            }
            alle.sort_by_key(|e| e.0);
            out.extend_from_slice(&w16(alle.len() as u16));
            for (tag, typ, count, wert) in &alle {
                out.extend_from_slice(&w16(*tag));
                out.extend_from_slice(&w16(*typ));
                out.extend_from_slice(&w32(*count));
                if wert.len() <= 4 {
                    let mut feld = [0u8; 4];
                    feld[..wert.len()].copy_from_slice(wert);
                    out.extend_from_slice(&feld);
                } else {
                    out.extend_from_slice(&w32(daten_pos as u32));
                    daten.extend_from_slice(wert);
                    daten_pos += wert.len();
                    if wert.len() % 2 == 1 {
                        daten.push(0);
                        daten_pos += 1;
                    }
                }
            }
            out.extend_from_slice(&w32(0));
        };
    let mut out = kopf[..4].to_vec();
    out.extend_from_slice(&w32(8));
    let zeiger = (!exif_ifd.is_empty()).then_some(exif_start as u32);
    let mit_exif = !exif_ifd.is_empty();
    schreibe_ifd(&mut out, ifd0, zeiger);
    if mit_exif {
        schreibe_ifd(&mut out, exif_ifd, None);
    }
    out.extend_from_slice(&daten);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kalenderformel_wie_timegm() {
        // Werte aus Python calendar.timegm.
        assert_eq!(naive_seconds(1970, 1, 1, 0, 0, 0), Some(0));
        assert_eq!(naive_seconds(1969, 12, 31, 23, 59, 59), Some(-1));
        assert_eq!(naive_seconds(2000, 2, 29, 23, 59, 59), Some(951_868_799));
        assert_eq!(naive_seconds(2017, 10, 22, 16, 3, 21), Some(1_508_688_201));
        assert_eq!(naive_seconds(2024, 7, 15, 13, 45, 30), Some(1_721_051_130));
    }

    #[test]
    fn ungueltige_felder_ergeben_none() {
        assert_eq!(naive_seconds(2023, 2, 29, 0, 0, 0), None);
        assert_eq!(naive_seconds(1900, 2, 29, 0, 0, 0), None);
        assert_eq!(naive_seconds(2024, 13, 1, 0, 0, 0), None);
        assert_eq!(naive_seconds(2024, 0, 1, 0, 0, 0), None);
        assert_eq!(naive_seconds(2024, 4, 31, 0, 0, 0), None);
        assert_eq!(naive_seconds(2024, 1, 1, 24, 0, 0), None);
    }

    #[test]
    fn belichtung_wie_exiftool() {
        assert_eq!(format_exposure(0.004).as_deref(), Some("1/250"));
        assert_eq!(format_exposure(1.0 / 3.0).as_deref(), Some("0.3"));
        assert_eq!(format_exposure(0.25).as_deref(), Some("1/4"));
        assert_eq!(format_exposure(2.5).as_deref(), Some("2.5"));
        assert_eq!(format_exposure(30.0).as_deref(), Some("30"));
        assert_eq!(format_exposure(0.066_666_67).as_deref(), Some("1/15"));
        assert_eq!(format_exposure(0.0), None);
        assert_eq!(format_exposure(f64::NAN), None);
    }

    /// Baut ein little-endian TIFF: IFD0 mit `n` Make-Eintraegen (ASCII,
    /// 65536 Bytes, alle auf denselben Offset) und ExifIFD mit `n`
    /// LensModel-Eintraegen auf denselben Offset.
    fn bomben_tiff(n: u16) -> Vec<u8> {
        let wert_len = 65_536u32;
        let ifd0 = 8u32;
        let ifd_len = |k: u32| 2 + 12 * k + 4;
        let exif = ifd0 + ifd_len(u32::from(n) + 1);
        let daten = exif + ifd_len(u32::from(n));
        let mut out = b"II*\0".to_vec();
        out.extend_from_slice(&ifd0.to_le_bytes());
        let eintrag = |out: &mut Vec<u8>, tag: u16, typ: u16, count: u32, wert: u32| {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&typ.to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&wert.to_le_bytes());
        };
        out.extend_from_slice(&(n + 1).to_le_bytes());
        eintrag(&mut out, 0x8769, 4, 1, exif);
        for _ in 0..n {
            eintrag(&mut out, 0x010F, 2, wert_len, daten);
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        for _ in 0..n {
            eintrag(&mut out, 0xA434, 2, wert_len, daten);
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut text = vec![b'M'; wert_len as usize];
        text[wert_len as usize - 1] = 0;
        out.extend_from_slice(&text);
        out
    }

    /// Zaehlt die Eintraege je Tag im ersten IFD eines (little-endian)
    /// Mini-TIFFs.
    fn tags_im_ifd(t: &[u8], off: usize) -> Vec<u16> {
        let n = usize::from(u16::from_le_bytes([t[off], t[off + 1]]));
        (0..n)
            .map(|i| {
                let e = off + 2 + 12 * i;
                u16::from_le_bytes([t[e], t[e + 1]])
            })
            .collect()
    }

    #[test]
    fn mini_tiff_hoechstens_ein_eintrag_je_tag() {
        let bombe = bomben_tiff(1000);
        let lesen = |off: u64, len: usize| -> Option<Vec<u8>> {
            let start = usize::try_from(off).ok()?;
            bombe
                .get(start..start.checked_add(len)?)
                .map(<[u8]>::to_vec)
        };
        let mini = mini_tiff(&lesen).expect("Mini-TIFF");
        let ifd0 = tags_im_ifd(&mini, 8);
        assert_eq!(ifd0, vec![0x010F, 0x8769], "IFD0 {ifd0:x?}");
        let exif_off = 8 + 2 + 12 * ifd0.len() + 4;
        assert_eq!(tags_im_ifd(&mini, exif_off), vec![0xA434]);
        assert!(
            mini.len() <= 2 * MINI_MAX_ASCII + 256,
            "{} Bytes",
            mini.len()
        );
        // Gekuerzter Wert, NUL-terminiert, gelesen wie bisher.
        let m = exif_meta(&bombe);
        assert_eq!(m.make, "M".repeat(MAX_META_TEXT_BYTES));
        assert_eq!(m.lens, Some("M".repeat(MAX_META_TEXT_BYTES)));
    }

    #[test]
    fn mini_tiff_gesamtbudget() {
        // Alle sechs ExifIFD-Tags mit je 64 KiB (zusammen 384 KiB): nie mehr
        // als MINI_BUDGET Wertbytes.
        let mut t = b"II*\0".to_vec();
        t.extend_from_slice(&8u32.to_le_bytes());
        let tags = EXIF_TAGS;
        let exif = 8u32 + 2 + 12 + 4;
        let daten = exif + 2 + 12 * tags.len() as u32 + 4;
        t.extend_from_slice(&1u16.to_le_bytes());
        for v in [
            0x8769u16.to_le_bytes().as_slice(),
            &4u16.to_le_bytes(),
            &1u32.to_le_bytes(),
            &exif.to_le_bytes(),
        ] {
            t.extend_from_slice(v);
        }
        t.extend_from_slice(&0u32.to_le_bytes());
        t.extend_from_slice(&(tags.len() as u16).to_le_bytes());
        for tag in tags {
            // RATIONAL, 8192 Werte = 64 KiB.
            for v in [
                tag.to_le_bytes().as_slice(),
                &5u16.to_le_bytes(),
                &8192u32.to_le_bytes(),
                &daten.to_le_bytes(),
            ] {
                t.extend_from_slice(v);
            }
        }
        t.extend_from_slice(&0u32.to_le_bytes());
        t.extend(std::iter::repeat_n(1u8, 65_536));
        let lesen = |off: u64, len: usize| -> Option<Vec<u8>> {
            let start = usize::try_from(off).ok()?;
            t.get(start..start.checked_add(len)?).map(<[u8]>::to_vec)
        };
        let mini = mini_tiff(&lesen).expect("Mini-TIFF");
        assert!(mini.len() <= MINI_BUDGET + 1024, "{} Bytes", mini.len());
    }

    #[test]
    fn flip_wird_exif() {
        // EXIF o -> flip ueber "50132467"[o]; zurueck muss o herauskommen.
        let tabelle = b"50132467";
        for o in 1u8..=8 {
            let flip = i32::from(tabelle[usize::from(o & 7)] - b'0');
            assert_eq!(flip_to_exif(flip), o, "EXIF {o}");
        }
        assert_eq!(flip_to_exif(0), 1);
        assert_eq!(flip_to_exif(-1), 1);
    }
}
