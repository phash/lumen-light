//! Minimale synthetische TIFFs fuer Tests (little und big endian): IFD0,
//! SubIFDs, ExifIFD mit Nikon-Makernote, Folge-IFD (IFD1).
//!
//! Der Schreiber legt jedes IFD an das Ende des Puffers und haengt externe
//! Daten und Kind-IFDs dahinter an. Offsets sind relativ zum TIFF-Kopf; die
//! Makernote wird als eigenes TIFF gebaut und mit `Nikon\0` + Version +
//! Fuellbytes davorgesetzt, ihre Offsets sind also relativ zu ihrem Kopf.

#![allow(dead_code)]

/// Ein IFD: Eintraege und optional das Folge-IFD.
#[derive(Debug, Clone, Default)]
pub struct Ifd {
    pub eintraege: Vec<(u16, Wert)>,
    pub naechstes: Option<Box<Ifd>>,
}

/// Wert eines Eintrags.
#[derive(Debug, Clone)]
pub enum Wert {
    /// SHORT, ein Wert.
    Short(u16),
    /// LONG, ein Wert.
    Long(u32),
    /// UNDEFINED, inline bis 4 Bytes, sonst ueber Offset.
    Undef(Vec<u8>),
    /// ASCII; der Schreiber haengt das abschliessende NUL an.
    Ascii(String),
    /// LONG-Offset auf ein Kind-IFD (ExifIFD 0x8769, Nikon PreviewIFD 0x11).
    Ifd(Ifd),
    /// LONG-Liste von Offsets auf Kind-IFDs (SubIFDs 0x14A).
    SubIfds(Vec<Ifd>),
    /// JPEG-Daten: der Eintrag wird `JPEGInterchangeFormat` (Offset), der
    /// Schreiber ergaenzt `JPEGInterchangeFormatLength` (0x202). Tag = 0x201.
    Jpeg(Vec<u8>),
    /// Nikon-Makernote (UNDEFINED) mit eingebettetem TIFF.
    NikonMakernote { le: bool, ifd: Ifd },
    /// Beliebiger Typ: `daten` schon in der Bytefolge des TIFF, inline bis
    /// 4 Bytes, sonst ueber Offset (z. B. SHORT-Listen, Bilddaten-Strip).
    Roh {
        typ: u16,
        count: u32,
        daten: Vec<u8>,
    },
}

impl Ifd {
    pub fn neu(eintraege: Vec<(u16, Wert)>) -> Ifd {
        Ifd {
            eintraege,
            naechstes: None,
        }
    }

    pub fn mit_naechstem(mut self, naechstes: Ifd) -> Ifd {
        self.naechstes = Some(Box::new(naechstes));
        self
    }
}

struct Schreiber {
    le: bool,
    out: Vec<u8>,
}

impl Schreiber {
    fn u16(&self, v: u16) -> [u8; 2] {
        if self.le {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    }

    fn u32(&self, v: u32) -> [u8; 4] {
        if self.le {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    }

    fn setze_u32(&mut self, pos: usize, v: u32) {
        let b = self.u32(v);
        self.out[pos..pos + 4].copy_from_slice(&b);
    }

    fn anhaengen(&mut self, daten: &[u8]) -> u32 {
        // Wortausrichtung wie in echten TIFFs.
        if self.out.len() % 2 == 1 {
            self.out.push(0);
        }
        let off = self.out.len() as u32;
        self.out.extend_from_slice(daten);
        off
    }

    /// Schreibt ein IFD ans Ende und liefert seinen Offset.
    fn ifd(&mut self, ifd: &Ifd) -> u32 {
        let mut eintraege: Vec<(u16, &Wert)> = ifd.eintraege.iter().map(|(t, w)| (*t, w)).collect();
        eintraege.sort_by_key(|(t, _)| *t);
        // JPEG-Laengen als eigene Eintraege mitzaehlen.
        let anzahl = eintraege.len()
            + eintraege
                .iter()
                .filter(|(_, w)| matches!(w, Wert::Jpeg(_)))
                .count();
        if self.out.len() % 2 == 1 {
            self.out.push(0);
        }
        let start = self.out.len();
        let n = self.u16(anzahl as u16);
        self.out.extend_from_slice(&n);
        self.out.resize(start + 2 + anzahl * 12 + 4, 0);
        let mut slot = start + 2;
        for (tag, wert) in eintraege {
            let mut eintrag = |s: &mut Schreiber, tag: u16, typ: u16, count: u32, wert: [u8; 4]| {
                let t = s.u16(tag);
                let ty = s.u16(typ);
                let c = s.u32(count);
                s.out[slot..slot + 2].copy_from_slice(&t);
                s.out[slot + 2..slot + 4].copy_from_slice(&ty);
                s.out[slot + 4..slot + 8].copy_from_slice(&c);
                s.out[slot + 8..slot + 12].copy_from_slice(&wert);
                slot += 12;
            };
            match wert {
                Wert::Short(v) => {
                    let mut w = [0u8; 4];
                    w[..2].copy_from_slice(&self.u16(*v));
                    eintrag(self, tag, 3, 1, w);
                }
                Wert::Long(v) => {
                    let w = self.u32(*v);
                    eintrag(self, tag, 4, 1, w);
                }
                Wert::Undef(daten) => {
                    let w = self.undef_wert(daten);
                    eintrag(self, tag, 7, daten.len() as u32, w);
                }
                Wert::Ascii(text) => {
                    let mut daten = text.as_bytes().to_vec();
                    daten.push(0);
                    let w = self.undef_wert(&daten);
                    eintrag(self, tag, 2, daten.len() as u32, w);
                }
                Wert::Ifd(kind) => {
                    let off = self.ifd(kind);
                    let w = self.u32(off);
                    eintrag(self, tag, 4, 1, w);
                }
                Wert::SubIfds(kinder) => {
                    let offs: Vec<u32> = kinder.iter().map(|k| self.ifd(k)).collect();
                    if offs.len() == 1 {
                        let w = self.u32(offs[0]);
                        eintrag(self, tag, 4, 1, w);
                    } else {
                        let daten: Vec<u8> = offs.iter().flat_map(|o| self.u32(*o)).collect();
                        let off = self.anhaengen(&daten);
                        let w = self.u32(off);
                        eintrag(self, tag, 4, offs.len() as u32, w);
                    }
                }
                Wert::Jpeg(daten) => {
                    let off = self.anhaengen(daten);
                    let w = self.u32(off);
                    eintrag(self, tag, 4, 1, w);
                    let l = self.u32(daten.len() as u32);
                    eintrag(self, tag + 1, 4, 1, l);
                }
                Wert::Roh { typ, count, daten } => {
                    let w = self.undef_wert(daten);
                    eintrag(self, tag, *typ, *count, w);
                }
                Wert::NikonMakernote { le, ifd } => {
                    let mut daten = b"Nikon\0\x02\x10\0\0".to_vec();
                    daten.extend(tiff(*le, ifd));
                    let w = self.undef_wert(&daten);
                    eintrag(self, tag, 7, daten.len() as u32, w);
                }
            }
        }
        if let Some(naechstes) = &ifd.naechstes {
            let off = self.ifd(naechstes);
            self.setze_u32(start + 2 + anzahl * 12, off);
        }
        start as u32
    }

    fn undef_wert(&mut self, daten: &[u8]) -> [u8; 4] {
        if daten.len() <= 4 {
            let mut w = [0u8; 4];
            w[..daten.len()].copy_from_slice(daten);
            w
        } else {
            let off = self.anhaengen(daten);
            self.u32(off)
        }
    }
}

/// Baut ein TIFF mit `ifd0` (samt Kindern und Folge-IFDs).
pub fn tiff(le: bool, ifd0: &Ifd) -> Vec<u8> {
    let mut s = Schreiber {
        le,
        out: if le {
            b"II*\0\0\0\0\0".to_vec()
        } else {
            b"MM\0*\0\0\0\0".to_vec()
        },
    };
    let off = s.ifd(ifd0);
    s.setze_u32(4, off);
    s.out
}

/// Kleinstes "JPEG" mit SOI, SOF0 (`breite` x `hoehe`) und EOI. Nicht
/// dekodierbar, reicht aber fuer die Masse aus dem SOF.
pub fn mini_jpeg(breite: u16, hoehe: u16) -> Vec<u8> {
    let mut j = vec![0xFF, 0xD8];
    // APP0 mit Laenge, damit der SOF-Leser ein Segment ueberspringen muss.
    j.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x06, b'J', b'F', b'I', b'F']);
    j.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    j.extend_from_slice(&hoehe.to_be_bytes());
    j.extend_from_slice(&breite.to_be_bytes());
    j.extend_from_slice(&[0x03, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    j.extend_from_slice(&[0xFF, 0xD9]);
    j
}

/// Daten-Block des Nikon-Tags 0x51 (24 Bytes): Firmware-String, Wert an +10.
pub fn tag_0x51(le: bool, wert: u16) -> Vec<u8> {
    let mut d = b"01020501".to_vec();
    d.extend_from_slice(&[0, 0]);
    d.extend_from_slice(&if le {
        wert.to_le_bytes()
    } else {
        wert.to_be_bytes()
    });
    d.resize(24, 0);
    d
}
