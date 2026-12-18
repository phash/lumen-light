//! Paritaetsregel Kachel gegen Ganzes (N8 Task 6, aus `export_tiles.rs`
//! herausgezogen in N7 Task 1, damit N7 dieselbe Regel nutzt und nicht
//! kopiert: `export_tiles.rs`, `zoom_tile.rs`, der Spike
//! `spikes/n7-viewwindow` per `#[path]`).
//!
//! Regel (Ruling N8 Task 6, Option A und Fixrunde 1; die Spec ueberlaesst
//! die 16-bit-Toleranz dem Builder). Bitgleich sind Kachel und Ganzes nicht:
//! die Kachel-UV-Matrix und `src_win` werden je Kachel in f32 neu gerechnet
//! (wenige ULP Abstand), anv filtert bilinear nur mit 8 Bit
//! Subtexel-Genauigkeit (ein ULP kann die Gewichte um 1/256 springen lassen),
//! und die Lichterrettung ist unstetig (einzelne Ausreisser beliebiger
//! Groesse, deshalb keine harte Obergrenze; ein einzelner roter Wert ist
//! zuerst dort zu suchen). Nach 8-bit-Rundung gilt:
//! - hoechstens 0,01 % aller Kanalwerte weichen um mehr als 1/255 ab;
//! - Naht: an jeder inneren Kachelkante (die anliegende Zeile bzw. Spalte
//!   der Kachel, also beide Seiten jeder Grenze) hoechstens `NAHT_MAX`
//!   Werte > 1/255.
//!
//! Software-Adapter: hoechstens 0,1 % statt 0,01 % (`ANTEIL_SW`), die
//! Naht-Pruefung bleibt.

#![allow(dead_code)]

use lumen_raw::Rgb16Image;

/// Hoechstens so viele Kanalwerte > 1/255 je Kachelkante (Naht-Pruefung).
pub const NAHT_MAX: usize = 2;

/// Anteil der Kanalwerte > 1/255 in 1/10 000: Hardware 1 (0,01 %).
pub const ANTEIL_HW: usize = 1;
/// Software-Adapter (WARP, lavapipe): 10 (0,1 %). Fixrunde N8 Task 10,
/// `diagnose_software`: WARP rundet die Lesepunkte des Samplers anders
/// (Subtexel-Genauigkeit), gemessen 0,0375 % (Kachel 256) und 0,0244 %
/// (Kachel 100 ausserhalb); bei Identitaets-Geometrie sind Kacheln und
/// Ganzes auf WARP bitgleich (alle Stufen), die Abweichung kommt nur aus
/// Lesepunkten zwischen Texeln. lavapipe misst 0.
pub const ANTEIL_SW: usize = 10;

/// 16 -> 8 bit: `(v / 65535 * 255).round()` (einzige Rundung der Regel).
pub fn acht(v: u16) -> u8 {
    (f64::from(v) / 65535.0 * 255.0).round() as u8
}

/// RGB16 -> RGBA8 ueber `acht`.
pub fn auf_rgba8(img: &Rgb16Image) -> Vec<u8> {
    let mut out = Vec::with_capacity(img.data.len() / 3 * 4);
    for px in img.data.as_chunks::<3>().0 {
        for c in px {
            out.push(acht(*c));
        }
        out.push(255);
    }
    out
}

/// Groesste 16-bit-Abweichung und Anzahl ungleicher Werte.
pub fn max_abw16(a: &Rgb16Image, b: &Rgb16Image) -> (u16, usize) {
    assert_eq!([a.width, a.height], [b.width, b.height]);
    let mut max = 0u16;
    let mut anders = 0usize;
    for (x, y) in a.data.iter().zip(&b.data) {
        let d = x.abs_diff(*y);
        max = max.max(d);
        if d != 0 {
            anders += 1;
        }
    }
    (max, anders)
}

/// Kennzahlen eines Vergleichs nach der Regel oben.
#[derive(Debug, Clone, PartialEq)]
pub struct ParitaetBericht {
    /// Anzahl Kanalwerte (RGB) im Vergleich.
    pub werte: usize,
    pub max16: u16,
    /// Werte mit 16-bit-Abweichung != 0.
    pub ungleich: usize,
    pub max8: u8,
    /// Werte mit 8-bit-Abweichung > 1/255.
    pub ausreisser: usize,
    /// Groesste Zahl Werte > 1/255 an einer inneren Kachelkante.
    pub naht_max: usize,
    /// Kanten ueber `NAHT_MAX` („[x, y, w, h] seite: n“).
    pub naehte: Vec<String>,
}

impl ParitaetBericht {
    /// `true`: bitgleich (Identitaet).
    pub fn bitgleich(&self) -> bool {
        self.ungleich == 0
    }

    /// Erlaubter Anteil in 1/10 000 (`ANTEIL_SW` auf Software-Adaptern).
    pub fn anteil_grenze(software: bool) -> usize {
        if software { ANTEIL_SW } else { ANTEIL_HW }
    }

    /// `None`, wenn die Regel haelt, sonst der Grund.
    pub fn verletzung(&self, software: bool) -> Option<String> {
        let anteil = Self::anteil_grenze(software);
        if self.ausreisser * 10_000 > self.werte * anteil {
            return Some(format!(
                "{} von {} Werten > 1/255 (Grenze {anteil}/10 000, Software {software})",
                self.ausreisser, self.werte
            ));
        }
        if !self.naehte.is_empty() {
            return Some(format!(
                "Kachelkanten mit mehr als {NAHT_MAX} Werten > 1/255: {}",
                self.naehte.join(", ")
            ));
        }
        None
    }
}

/// Vergleicht `k` (aus Kacheln) mit `ganz`; `rects` = Kacheln in
/// `ganz`-Koordinaten fuer die Naht-Pruefung (nur innere Kanten).
pub fn paritaet_bericht(ganz: &Rgb16Image, k: &Rgb16Image, rects: &[[u32; 4]]) -> ParitaetBericht {
    let (max16, ungleich) = max_abw16(ganz, k);
    let a8: Vec<u8> = ganz.data.iter().map(|v| acht(*v)).collect();
    let b8: Vec<u8> = k.data.iter().map(|v| acht(*v)).collect();
    let mut b = bericht_8(&a8, &b8, [ganz.width, ganz.height], 3, rects);
    b.max16 = max16;
    b.ungleich = ungleich;
    b
}

/// Wie `paritaet_bericht` fuer 8-bit-Bilder mit 4 Kanaelen (RGBA8, z. B.
/// das Schaerfe-Overlay, N7 Task 7b): alle vier Kanaele zaehlen, `max16` =
/// `max8`, `ungleich` = ungleiche 8-bit-Werte.
pub fn paritaet_bericht_rgba8(
    ganz: &[u8],
    k: &[u8],
    size: [u32; 2],
    rects: &[[u32; 4]],
) -> ParitaetBericht {
    assert_eq!(ganz.len(), k.len());
    let mut b = bericht_8(ganz, k, size, 4, rects);
    b.max16 = u16::from(b.max8);
    b.ungleich = ganz.iter().zip(k).filter(|(x, y)| x != y).count();
    b
}

/// Regel auf 8-bit-Werten (`kanaele` je Pixel); `max16`/`ungleich` setzt
/// der Aufrufer.
fn bericht_8(
    ganz: &[u8],
    k: &[u8],
    size: [u32; 2],
    kanaele: usize,
    rects: &[[u32; 4]],
) -> ParitaetBericht {
    let [bw, bh] = size;
    let w = bw as usize;
    let abw = |x: u32, y: u32, c: usize| {
        let i = (y as usize * w + x as usize) * kanaele + c;
        ganz[i].abs_diff(k[i])
    };
    let mut max8 = 0u8;
    let mut ausreisser = 0usize;
    for (a, b) in ganz.iter().zip(k) {
        let d = a.abs_diff(*b);
        max8 = max8.max(d);
        if d > 1 {
            ausreisser += 1;
        }
    }
    let mut naht_max = 0usize;
    let mut naehte = Vec::new();
    for t in rects {
        let [x, y, tw, th] = *t;
        // (Name, Pixel der Kante) je innerer Kante der Kachel.
        let mut kanten: Vec<(&str, Vec<(u32, u32)>)> = Vec::new();
        if x > 0 {
            kanten.push(("links", (y..y + th).map(|j| (x, j)).collect()));
        }
        if x + tw < bw {
            kanten.push(("rechts", (y..y + th).map(|j| (x + tw - 1, j)).collect()));
        }
        if y > 0 {
            kanten.push(("oben", (x..x + tw).map(|i| (i, y)).collect()));
        }
        if y + th < bh {
            kanten.push(("unten", (x..x + tw).map(|i| (i, y + th - 1)).collect()));
        }
        for (seite, px) in kanten {
            let n = px
                .iter()
                .flat_map(|&(i, j)| (0..kanaele).map(move |c| (i, j, c)))
                .filter(|&(i, j, c)| abw(i, j, c) > 1)
                .count();
            naht_max = naht_max.max(n);
            if n > NAHT_MAX {
                naehte.push(format!("{t:?} {seite}: {n}"));
            }
        }
    }
    ParitaetBericht {
        werte: ganz.len(),
        max16: 0,
        ungleich: 0,
        max8,
        ausreisser,
        naht_max,
        naehte,
    }
}

/// Prueft die Regel und druckt max 16 bit, max 8 bit und die Ausreisser
/// (Ledger).
pub fn pruefe_paritaet(
    gpu: &lumen_gpu::Gpu,
    name: &str,
    ganz: &Rgb16Image,
    k: &Rgb16Image,
    rects: &[[u32; 4]],
) {
    let b = paritaet_bericht(ganz, k, rects);
    eprintln!(
        "{name}: {} Kacheln; max |d| 16 bit = {}/65535, {} Werte ungleich; \
         max |d| 8 bit = {}/255, {} von {} Werten > 1/255, \
         max je Kachelkante {}",
        rects.len(),
        b.max16,
        b.ungleich,
        b.max8,
        b.ausreisser,
        b.werte,
        b.naht_max
    );
    let software = gpu.adapter_info.device_type == wgpu::DeviceType::Cpu;
    if let Some(grund) = b.verletzung(software) {
        panic!("{name}: {grund}");
    }
}
