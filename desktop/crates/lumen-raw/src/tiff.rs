//! Eigener, kleiner TIFF-Leser fuer Kopf-Fragen: JPEG-Vorschauen, Nikon-
//! Makernote, DNG-Kennung, Aufnahmedatum (`head.rs`). Arbeitet auf dem mmap
//! der Quelle (kurze Zugriffe, Ruling 18) bzw. auf dem Praefix des Kopf-Lesers.
//!
//! Feindliche Dateien: hoechstens 64 IFDs pro Lauf, 4096 Eintraege pro IFD,
//! jeder IFD-Offset wird nur einmal besucht (Schleifenschutz), jeder Zugriff
//! ist bereichsgeprueft (`get(..)`, nie Indexierung). Ein IFD, das eine Grenze
//! verletzt, gilt als nicht vorhanden.

use std::collections::HashSet;
use std::ops::Range;

/// Hoechstens so viele IFDs liest ein Lauf (alle Ebenen zusammen).
const MAX_IFDS: usize = 64;
/// Hoechstens so viele Eintraege pro IFD.
const MAX_EINTRAEGE: usize = 4096;

pub(crate) const TAG_JPEG_OFFSET: u16 = 0x0201;
pub(crate) const TAG_JPEG_LAENGE: u16 = 0x0202;
pub(crate) const TAG_SUB_IFDS: u16 = 0x014A;
pub(crate) const TAG_EXIF_IFD: u16 = 0x8769;
pub(crate) const TAG_MAKERNOTE: u16 = 0x927C;
pub(crate) const TAG_DNG_VERSION: u16 = 0xC612;
pub(crate) const TAG_ORIENTATION: u16 = 0x0112;
/// Nikon-Makernote: Offset des PreviewIFD.
pub(crate) const TAG_NIKON_PREVIEW_IFD: u16 = 0x0011;

/// Nikon-Makernote: `Nikon\0`, 2 Versionsbytes, 2 Fuellbytes, dann ein TIFF-Kopf.
const NIKON_PRAEFIX: &[u8] = b"Nikon\0";
const NIKON_TIFF_AB: usize = 10;

/// Ein IFD-Eintrag (12 Bytes, Wert bzw. Offset roh).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Eintrag {
    pub tag: u16,
    pub typ: u16,
    pub anzahl: u32,
    /// Absolute Position der 4 Wert-/Offset-Bytes in der Datei.
    wert_pos: usize,
}

/// Sicht auf ein TIFF in `buf`, dessen Kopf bei `basis` liegt. Offsets im TIFF
/// sind relativ zu `basis`; zurueckgegebene Positionen sind absolut in `buf`.
#[derive(Clone, Copy)]
pub(crate) struct Tiff<'a> {
    buf: &'a [u8],
    basis: usize,
    le: bool,
}

/// Besuchs-Buchhaltung fuer einen Lauf ueber eine Datei (auch ueber
/// eingebettete TIFFs hinweg): absolute IFD-Positionen und Zaehler.
#[derive(Default)]
pub(crate) struct Besuch {
    gesehen: HashSet<usize>,
}

impl Besuch {
    /// `true`, wenn `pos` neu ist und das Budget noch reicht.
    fn betreten(&mut self, pos: usize) -> bool {
        self.gesehen.len() < MAX_IFDS && self.gesehen.insert(pos)
    }
}

fn typ_groesse(typ: u16) -> Option<usize> {
    match typ {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 | 13 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

impl<'a> Tiff<'a> {
    /// TIFF-Kopf bei `basis` (`II*\0` oder `MM\0*`).
    pub fn bei(buf: &'a [u8], basis: usize) -> Option<Tiff<'a>> {
        let kopf = buf.get(basis..basis.checked_add(4)?)?;
        let le = match kopf {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        Some(Tiff { buf, basis, le })
    }

    /// Wie `bei`, kennt zusaetzlich die Kopf-Varianten der RAW-Formate mit
    /// eigener Kennung statt 42: Olympus ORF (`IIRO`, `IIRS`, `MMOR`) und
    /// Panasonic RW2 (`IIU\0`). Nur fuer den Kopf-Leser (`head.rs`); die
    /// Vorschau-Suche bleibt bei `bei`.
    pub(crate) fn bei_roh(buf: &'a [u8], basis: usize) -> Option<Tiff<'a>> {
        let kopf = buf.get(basis..basis.checked_add(4)?)?;
        let le = match kopf {
            b"II*\0" | b"IIRO" | b"IIRS" | b"IIU\0" => true,
            b"MM\0*" | b"MMOR" => false,
            _ => return None,
        };
        Some(Tiff { buf, basis, le })
    }

    /// Bytes eines ASCII-Eintrags (Typ 2, auch UNDEFINED 7 wie LibRaw), samt
    /// abschliessendem NUL, wie gespeichert.
    pub(crate) fn ascii(&self, e: &Eintrag) -> Option<&'a [u8]> {
        if !matches!(e.typ, 2 | 7) {
            return None;
        }
        self.buf.get(self.daten(e)?)
    }

    pub fn u16_bei(&self, pos: usize) -> Option<u16> {
        let b: [u8; 2] = self.buf.get(pos..pos.checked_add(2)?)?.try_into().ok()?;
        Some(if self.le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn u32_bei(&self, pos: usize) -> Option<u32> {
        let b: [u8; 4] = self.buf.get(pos..pos.checked_add(4)?)?.try_into().ok()?;
        Some(if self.le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }

    /// Absolute Position eines TIFF-relativen Offsets.
    fn absolut(&self, off: u32) -> Option<usize> {
        self.basis.checked_add(usize::try_from(off).ok()?)
    }

    /// Offset von IFD0 (relativ).
    pub fn ifd0(&self) -> Option<u32> {
        self.u32_bei(self.basis.checked_add(4)?)
    }

    /// Liest das IFD am relativen Offset `off`: Eintraege und Offset des
    /// Folge-IFD (0 = keines). `None` bei bereits besuchtem Offset, ausserhalb
    /// der Datei, mehr als `MAX_EINTRAEGE` oder erschoepftem Budget.
    pub fn ifd(&self, off: u32, besuch: &mut Besuch) -> Option<(Vec<Eintrag>, u32)> {
        let pos = self.absolut(off)?;
        let anzahl = usize::from(self.u16_bei(pos)?);
        if anzahl > MAX_EINTRAEGE {
            return None;
        }
        let ende = pos.checked_add(2 + anzahl * 12)?;
        // Ganzes IFD samt Folge-Offset muss in der Datei liegen.
        self.buf.get(pos..ende.checked_add(4)?)?;
        if !besuch.betreten(pos) {
            return None;
        }
        let eintraege = (0..anzahl)
            .filter_map(|i| {
                let e = pos + 2 + i * 12;
                Some(Eintrag {
                    tag: self.u16_bei(e)?,
                    typ: self.u16_bei(e + 2)?,
                    anzahl: self.u32_bei(e + 4)?,
                    wert_pos: e + 8,
                })
            })
            .collect();
        Some((eintraege, self.u32_bei(ende)?))
    }

    /// Absolute Lage der Daten eines Eintrags (inline oder ueber Offset).
    pub fn daten(&self, e: &Eintrag) -> Option<Range<usize>> {
        let laenge = typ_groesse(e.typ)?.checked_mul(usize::try_from(e.anzahl).ok()?)?;
        let start = if laenge <= 4 {
            e.wert_pos
        } else {
            self.absolut(self.u32_bei(e.wert_pos)?)?
        };
        let range = start..start.checked_add(laenge)?;
        self.buf.get(range.clone())?;
        Some(range)
    }

    /// Erster Wert eines SHORT/LONG/IFD-Eintrags.
    pub fn zahl(&self, e: &Eintrag) -> Option<u32> {
        if e.anzahl == 0 {
            return None;
        }
        match e.typ {
            3 => self.u16_bei(e.wert_pos).map(u32::from),
            4 | 13 => self.u32_bei(e.wert_pos),
            _ => None,
        }
    }

    /// Alle Werte eines LONG/IFD-Eintrags (SubIFDs), hoechstens `MAX_IFDS`.
    fn zahlen(&self, e: &Eintrag) -> Vec<u32> {
        if !matches!(e.typ, 4 | 13) {
            return self.zahl(e).into_iter().collect();
        }
        let Some(r) = self.daten(e) else {
            return Vec::new();
        };
        (0..r.len() / 4)
            .take(MAX_IFDS)
            .filter_map(|i| self.u32_bei(r.start + i * 4))
            .collect()
    }

    /// JPEG-Vorschau aus einem `0x201`/`0x202`-Paar des IFD.
    fn jpeg_paar(&self, eintraege: &[Eintrag]) -> Option<Range<usize>> {
        let off = self.zahl(finde(eintraege, TAG_JPEG_OFFSET)?)?;
        let laenge = self.zahl(finde(eintraege, TAG_JPEG_LAENGE)?)?;
        let start = self.absolut(off)?;
        let range = start..start.checked_add(usize::try_from(laenge).ok()?)?;
        let jpeg = self.buf.get(range.clone())?;
        jpeg.starts_with(&[0xFF, 0xD8]).then_some(range)
    }
}

pub(crate) fn finde(eintraege: &[Eintrag], tag: u16) -> Option<&Eintrag> {
    eintraege.iter().find(|e| e.tag == tag)
}

/// IFD0 einer Datei mit TIFF-Kopf bei 0.
fn ifd0<'a>(bytes: &'a [u8], besuch: &mut Besuch) -> Option<(Tiff<'a>, Vec<Eintrag>, u32)> {
    let t = Tiff::bei(bytes, 0)?;
    let (eintraege, next) = t.ifd(t.ifd0()?, besuch)?;
    Some((t, eintraege, next))
}

/// Eingebettetes TIFF der Nikon-Makernote aus dem ExifIFD unter `eintraege`.
pub(crate) fn nikon_makernote<'a>(
    t: &Tiff<'a>,
    eintraege: &[Eintrag],
    besuch: &mut Besuch,
) -> Option<(Tiff<'a>, Vec<Eintrag>)> {
    let exif_off = t.zahl(finde(eintraege, TAG_EXIF_IFD)?)?;
    let (exif, _) = t.ifd(exif_off, besuch)?;
    let mn = t.daten(finde(&exif, TAG_MAKERNOTE)?)?;
    let mn_bytes = t.buf.get(mn.clone())?;
    if !mn_bytes.starts_with(NIKON_PRAEFIX) || mn_bytes.len() < NIKON_TIFF_AB + 8 {
        return None;
    }
    // Offsets im eingebetteten TIFF sind relativ zu dessen Kopf, duerfen aber
    // hinter die Makernote zeigen (die PreviewIFD-JPEGs liegen oft dort):
    // geprueft wird gegen die ganze Datei.
    let innen = Tiff::bei(t.buf, mn.start + NIKON_TIFF_AB)?;
    let (mn_eintraege, _) = innen.ifd(innen.ifd0()?, besuch)?;
    Some((innen, mn_eintraege))
}

/// Eingebettete JPEG-Vorschau mit Massen aus dem eigenen SOF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JpegPreview {
    /// Absolute Lage in der Datei.
    pub range: Range<usize>,
    pub width: u32,
    pub height: u32,
}

/// Breite und Hoehe aus dem ersten SOF-Segment vor dem ersten Scan.
pub(crate) fn jpeg_masse(jpeg: &[u8]) -> Option<(u32, u32)> {
    jpeg_sof(jpeg).map(|(w, h, _)| (w, h))
}

/// Breite, Hoehe und Komponentenzahl (0, wenn abgeschnitten) aus dem ersten
/// SOF-Segment vor dem ersten Scan.
pub(crate) fn jpeg_sof(jpeg: &[u8]) -> Option<(u32, u32, u8)> {
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2usize;
    // Jeder Schritt rueckt mindestens ein Byte vor: endet in O(len).
    loop {
        if *jpeg.get(i)? != 0xFF {
            return None;
        }
        let marker = *jpeg.get(i + 1)?;
        match marker {
            // Fuellbyte.
            0xFF => i += 1,
            // Marker ohne Laenge.
            0x01 | 0xD0..=0xD8 => i += 2,
            0xD9 | 0xDA => return None,
            _ => {
                let laenge =
                    usize::from(u16::from_be_bytes([*jpeg.get(i + 2)?, *jpeg.get(i + 3)?]));
                if laenge < 2 {
                    return None;
                }
                // SOF0..SOF15 ausser DHT (C4), JPG (C8), DAC (CC).
                if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                    let h = u16::from_be_bytes([*jpeg.get(i + 5)?, *jpeg.get(i + 6)?]);
                    let w = u16::from_be_bytes([*jpeg.get(i + 7)?, *jpeg.get(i + 8)?]);
                    // Fehlt das Byte (abgeschnitten), 0: die Masse bleiben lesbar,
                    // der Decoder lehnt 0 Komponenten ab.
                    let komponenten = jpeg.get(i + 9).copied().unwrap_or(0);
                    if w == 0 || h == 0 {
                        return None;
                    }
                    return Some((u32::from(w), u32::from(h), komponenten));
                }
                i = i.checked_add(2 + laenge)?;
            }
        }
    }
}

/// Alle eingebetteten JPEG-Vorschauen: `JPEGInterchangeFormat`/`Length`-Paare
/// aus IFD0, dessen SubIFDs, den Folge-IFDs (IFD1, ...) und dem Nikon-PreviewIFD
/// der Makernote. Nur Bereiche innerhalb der Datei, die mit `FF D8` beginnen und
/// ein lesbares SOF haben; jeder Bereich hoechstens einmal.
pub fn jpeg_previews(bytes: &[u8]) -> Vec<JpegPreview> {
    let mut besuch = Besuch::default();
    let mut bereiche: Vec<Range<usize>> = Vec::new();
    let mut merke = |r: Option<Range<usize>>| {
        if let Some(r) = r
            && !bereiche.contains(&r)
        {
            bereiche.push(r);
        }
    };

    let Some((t, ifd0_eintraege, mut next)) = ifd0(bytes, &mut besuch) else {
        return Vec::new();
    };
    merke(t.jpeg_paar(&ifd0_eintraege));
    if let Some(sub) = finde(&ifd0_eintraege, TAG_SUB_IFDS) {
        for off in t.zahlen(sub) {
            if let Some((e, _)) = t.ifd(off, &mut besuch) {
                merke(t.jpeg_paar(&e));
            }
        }
    }
    if let Some((mn, mn_eintraege)) = nikon_makernote(&t, &ifd0_eintraege, &mut besuch)
        && let Some(p) = finde(&mn_eintraege, TAG_NIKON_PREVIEW_IFD)
        && let Some(off) = mn.zahl(p)
        && let Some((e, _)) = mn.ifd(off, &mut besuch)
    {
        merke(mn.jpeg_paar(&e));
    }
    // Folge-IFDs (IFD1 = Thumbnail bei vielen Kameras).
    while next != 0 {
        let Some((e, n)) = t.ifd(next, &mut besuch) else {
            break;
        };
        merke(t.jpeg_paar(&e));
        next = n;
    }

    bereiche
        .into_iter()
        .filter_map(|range| {
            let (width, height) = jpeg_masse(bytes.get(range.clone())?)?;
            Some(JpegPreview {
                range,
                width,
                height,
            })
        })
        .collect()
}

fn lange_kante(p: &JpegPreview) -> u32 {
    p.width.max(p.height)
}

/// Kleinste Vorschau mit langer Kante >= `min_long_edge`, sonst die groesste
/// (Ruling 16).
pub fn pick_preview(previews: &[JpegPreview], min_long_edge: u32) -> Option<&JpegPreview> {
    let gross_genug = previews
        .iter()
        .filter(|p| lange_kante(p) >= min_long_edge)
        .min_by_key(|p| (lange_kante(p), u64::from(p.width) * u64::from(p.height)));
    gross_genug.or_else(|| {
        previews
            .iter()
            .max_by_key(|p| (lange_kante(p), u64::from(p.width) * u64::from(p.height)))
    })
}

/// Lage der groessten eingebetteten JPEG-Vorschau.
pub fn largest_jpeg_preview(bytes: &[u8]) -> Option<Range<usize>> {
    pick_preview(&jpeg_previews(bytes), u32::MAX).map(|p| p.range.clone())
}

/// `true`, wenn IFD0 das Tag `DNGVersion` (0xC612) traegt.
pub fn is_dng(bytes: &[u8]) -> bool {
    let mut besuch = Besuch::default();
    ifd0(bytes, &mut besuch).is_some_and(|(_, e, _)| finde(&e, TAG_DNG_VERSION).is_some())
}

/// EXIF-Orientierung (Tag 0x0112) aus IFD0, nur Werte 1..8.
/// Kennt auch die ORF-/RW2-Kopfvarianten (`bei_roh`, Review r1 RAW-4).
pub(crate) fn ifd0_orientation(bytes: &[u8]) -> Option<u8> {
    let mut besuch = Besuch::default();
    let t = Tiff::bei_roh(bytes, 0)?;
    let (e, _) = t.ifd(t.ifd0()?, &mut besuch)?;
    let o = t.zahl(finde(&e, TAG_ORIENTATION)?)?;
    u8::try_from(o).ok().filter(|o| (1..=8).contains(o))
}

/// Nikon-Makernote der Datei (ueber IFD0 -> ExifIFD -> 0x927C).
pub(crate) fn nikon_makernote_der_datei(bytes: &[u8]) -> Option<(Tiff<'_>, Vec<Eintrag>)> {
    let mut besuch = Besuch::default();
    let (t, e, _) = ifd0(bytes, &mut besuch)?;
    nikon_makernote(&t, &e, &mut besuch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sof_nach_app_segmenten() {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x04, 0, 0, 0xFF, 0xFF];
        j.extend_from_slice(&[0xFF, 0xC2, 0x00, 0x11, 8, 0x01, 0x00, 0x02, 0x00]);
        assert_eq!(jpeg_masse(&j), Some((512, 256)));
    }

    #[test]
    fn sof_mit_komponenten() {
        let j = [
            0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x14, 8, 0x00, 0x02, 0x00, 0x03, 4, 1, 0x11, 0, 2, 0x11,
            0, 3, 0x11, 0, 4, 0x11, 0,
        ];
        assert_eq!(jpeg_sof(&j), Some((3, 2, 4)));
        assert_eq!(jpeg_masse(&j), Some((3, 2)));
    }

    #[test]
    fn orientierung_aus_ifd0() {
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        // 1 Eintrag: 0x0112 SHORT 1 = 6, Folge-IFD 0.
        t.extend_from_slice(&[
            1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        assert_eq!(ifd0_orientation(&t), Some(6));
        t[18] = 9;
        assert_eq!(ifd0_orientation(&t), None);
        assert_eq!(ifd0_orientation(b"kein tiff"), None);
    }

    #[test]
    fn sof_fehlt_oder_kaputt() {
        assert_eq!(jpeg_masse(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]), None);
        assert_eq!(jpeg_masse(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]), None);
        assert_eq!(jpeg_masse(&[0xFF, 0xD8, 0xFF, 0xC0, 0, 0x11, 8]), None);
        assert_eq!(jpeg_masse(&[0xFF, 0xD8]), None);
        assert_eq!(
            jpeg_masse(&[0xFF, 0xD8, 0xFF, 0xC4, 0, 2, 0xFF, 0xD9]),
            None
        );
    }
}
