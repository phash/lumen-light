//! NEF-Kompression aus der Nikon-Makernote (HE/HE★ erkennen, bevor LibRaw
//! daran scheitert).

use crate::tiff::{Tiff, finde, nikon_makernote_der_datei};

/// Kompressionsart eines NEF, Werte wie exiftools `NEFCompression`-Tabelle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RawCompression {
    Lossless,
    Lossy,
    Uncompressed,
    /// Nikon „High Efficiency“ (TicoRAW), LibRaw kann es nicht dekodieren.
    HighEfficiency,
    /// Nikon „High Efficiency★“.
    HighEfficiencyStar,
    Unknown(u16),
}

impl RawCompression {
    /// Wert aus Makernote-Tag 0x51 (+10) bzw. 0x93.
    pub fn from_nikon(v: u16) -> RawCompression {
        match v {
            3 => RawCompression::Lossless,
            1 | 4 => RawCompression::Lossy,
            2 | 5 | 6 | 7 | 9 | 10 => RawCompression::Uncompressed,
            13 => RawCompression::HighEfficiency,
            14 => RawCompression::HighEfficiencyStar,
            other => RawCompression::Unknown(other),
        }
    }

    /// Wire-Name (Plugin-Spec Anhang, WIT-`variant compression`, kebab-case);
    /// `Unknown(_)` ergibt `unknown`.
    pub fn wire_name(self) -> &'static str {
        match self {
            RawCompression::Lossless => "lossless",
            RawCompression::Lossy => "lossy",
            RawCompression::Uncompressed => "uncompressed",
            RawCompression::HighEfficiency => "high-efficiency",
            RawCompression::HighEfficiencyStar => "high-efficiency-star",
            RawCompression::Unknown(_) => "unknown",
        }
    }

    /// HE oder HE★.
    pub fn is_high_efficiency(self) -> bool {
        matches!(
            self,
            RawCompression::HighEfficiency | RawCompression::HighEfficiencyStar
        )
    }
}

/// Nikon-Makernote: Tag mit Binaerblock, Wert (int16u) an Byte 10 (Z-Kameras).
const TAG_NEF_INFO_51: u16 = 0x0051;
const WERT_IN_0X51: usize = 10;
/// Nikon-Makernote: `NEFCompression` als int16u (aeltere Kameras).
const TAG_NEF_COMPRESSION: u16 = 0x0093;

/// Fundstelle der Kompression: (Tag, absolute Byte-Position, Rohwert).
fn fundstelle(bytes: &[u8]) -> Option<(u16, usize, u16)> {
    let (mn, eintraege): (Tiff<'_>, _) = nikon_makernote_der_datei(bytes)?;
    if let Some(e) = finde(&eintraege, TAG_NEF_INFO_51)
        && let Some(daten) = mn.daten(e)
        && daten.len() >= WERT_IN_0X51 + 2
    {
        let pos = daten.start + WERT_IN_0X51;
        if let Some(v) = mn.u16_bei(pos) {
            return Some((TAG_NEF_INFO_51, pos, v));
        }
    }
    let e = finde(&eintraege, TAG_NEF_COMPRESSION)?;
    if e.typ != 3 {
        return None;
    }
    let pos = mn.daten(e)?.start;
    Some((TAG_NEF_COMPRESSION, pos, mn.u16_bei(pos)?))
}

/// Kompression eines NEF aus der Makernote: zuerst Tag 0x51 (Wert an +10),
/// dann 0x93. `None`, wenn keine Nikon-Makernote oder keines der Tags da ist.
pub fn nikon_compression(bytes: &[u8]) -> Option<RawCompression> {
    fundstelle(bytes).map(|(_, _, v)| RawCompression::from_nikon(v))
}

/// Nur fuer Tests: (Tag, absolute Position, Wert) der gelesenen Kompression.
#[doc(hidden)]
pub fn __nikon_compression_fundstelle(bytes: &[u8]) -> Option<(u16, usize, u16)> {
    fundstelle(bytes)
}
