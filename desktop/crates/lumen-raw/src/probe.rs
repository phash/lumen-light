//! Formaterkennung nach Magic-Bytes (Port der Erkennung aus `raw.ts` plus der
//! Backend-Pruefung in `images.py`). Die Endung entscheidet nur bei einem
//! reinen TIFF-Kopf; alles andere bestimmt der Inhalt.

/// RAW-Formate, die LibRaw dekodiert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RawFormat {
    Cr2,
    Cr3,
    Nef,
    Arw,
    Dng,
    Raf,
    Rw2,
    Orf,
    /// Nikon Coolpix (TIFF-Kopf, nur per Endung).
    Nrw,
    /// Pentax (TIFF-Kopf, nur per Endung; Pentax-DNG wird per `refine_format`
    /// nicht umgedeutet, Endung `dng` gilt).
    Pef,
    /// Samsung (TIFF-Kopf, nur per Endung).
    Srw,
}

/// Art der Bildquelle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceFormat {
    Raw(RawFormat),
    Jpeg,
    Png,
    Tiff,
}

const RAF_MAGIC: &[u8] = b"FUJIFILMCCD-RAW";
const JPEG_MAGIC: &[u8] = &[0xFF, 0xD8, 0xFF];
const PNG_MAGIC: &[u8] = &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
const TIFF_II: &[u8] = b"II*\0";
const TIFF_MM: &[u8] = b"MM\0*";

/// Erkennt das Format aus dem Dateikopf; `ext` (beliebige Schreibweise, ohne
/// Punkt) zaehlt nur bei einem TIFF-Kopf ohne CR2-Kennung. Ein `Tiff` wird
/// spaeter per `refine_format` am IFD-Inhalt verfeinert (DNG).
pub fn detect_format(head: &[u8], ext: &str) -> Option<SourceFormat> {
    use RawFormat::*;
    use SourceFormat::*;

    if head.starts_with(RAF_MAGIC) {
        return Some(Raw(Raf));
    }
    if head.get(4..8) == Some(b"ftyp") && head.get(8..12) == Some(b"crx ") {
        return Some(Raw(Cr3));
    }
    if head.starts_with(JPEG_MAGIC) {
        return Some(Jpeg);
    }
    if head.starts_with(PNG_MAGIC) {
        return Some(Png);
    }
    if head.starts_with(b"IIU\0") {
        return Some(Raw(Rw2));
    }
    if head.starts_with(b"IIRO") || head.starts_with(b"IIRS") || head.starts_with(b"MMOR") {
        return Some(Raw(Orf));
    }
    if head.starts_with(TIFF_II) || head.starts_with(TIFF_MM) {
        if head.get(8..11) == Some(b"CR\x02") {
            return Some(Raw(Cr2));
        }
        return match ext.to_ascii_lowercase().as_str() {
            "cr2" => Some(Raw(Cr2)),
            "nef" => Some(Raw(Nef)),
            "arw" => Some(Raw(Arw)),
            "dng" => Some(Raw(Dng)),
            // Review r1 RAW-1: alle TIFF-basierten RAW-Endungen aus
            // `lumen_core::formats::SUPPORTED_EXT` (Test prueft den Abgleich).
            "nrw" => Some(Raw(Nrw)),
            "pef" => Some(Raw(Pef)),
            "srw" => Some(Raw(Srw)),
            "tif" | "tiff" => Some(Tiff),
            _ => None,
        };
    }
    None
}

/// Verfeinert ein Ergebnis von `detect_format` am Inhalt: ein `Tiff`, dessen
/// IFD0 `DNGVersion` (0xC612) traegt, ist ein DNG (eine umbenannte DNG darf nie
/// beim `image`-Crate landen, das still die kleine IFD0-Vorschau dekodieren
/// wuerde). Alle anderen Werte bleiben unveraendert.
pub fn refine_format(f: SourceFormat, src: &crate::RawSource) -> SourceFormat {
    match f {
        SourceFormat::Tiff if crate::tiff::is_dng(src.bytes()) => SourceFormat::Raw(RawFormat::Dng),
        other => other,
    }
}
