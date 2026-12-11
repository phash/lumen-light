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

fn ascii(exif: &exif::Exif, tag: exif::Tag) -> Option<String> {
    let f = exif.get_field(tag, exif::In::PRIMARY)?;
    let exif::Value::Ascii(teile) = &f.value else {
        return None;
    };
    let roh = teile.first()?;
    let ende = roh.iter().position(|b| *b == 0).unwrap_or(roh.len());
    let text = String::from_utf8_lossy(&roh[..ende]).trim().to_owned();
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

/// Liest EXIF aus einem JPEG/TIFF/PNG. Fehlendes oder kaputtes EXIF ergibt
/// leere Felder, nie einen Fehler.
pub(crate) fn exif_meta(bytes: &[u8]) -> ExifMeta {
    let Ok(exif) = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(bytes)) else {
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
