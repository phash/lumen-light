//! Vorschaubilder des Marketplace: JPEG dekodieren auf dem Kurzlaeufer-Muster
//! von `lumen-thumb-io` (eigener Thread `lumen-mkt-img`, gestartet beim ersten
//! Bild), Texturen in einer kleinen LRU mit Byte-Grenze.
//!
//! Die Bytes kommen anonym vom Server (`NetRequest::Preview`); dekodiert wird
//! nie auf dem UI-Thread. Hochgeladen wird in `logic()`, hoechstens
//! `UPLOADS_PER_FRAME` je Frame (wie die Bibliothek).

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};

use lumen_core::auto_adjust::area_average_rgba;
use uuid::Uuid;

use crate::catalog_bridge::textures::UPLOADS_PER_FRAME;
use crate::io_worker::Waker;

/// Groesse einer Vorschau: Karten klein, das Detail gross (Review Task 12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreviewSize {
    Card,
    Detail,
}

impl PreviewSize {
    /// Lange Kante der dekodierten Vorschau.
    pub fn edge(self) -> u32 {
        match self {
            PreviewSize::Card => CARD_EDGE,
            PreviewSize::Detail => DETAIL_EDGE,
        }
    }
}

/// Schluessel einer Vorschau-Textur.
pub type PreviewKey = (Uuid, PreviewSize);

/// Lange Kante der Karten-Vorschau (Karte 220 px, HiDPI-Reserve).
pub const CARD_EDGE: u32 = 320;
/// Lange Kante der Detail-Vorschau.
pub const DETAIL_EDGE: u32 = 800;
/// Byte-Grenze der Vorschau-Texturen (RGBA8): ~180 Karten zu 320 x 213 oder
/// ~29 Detailbilder. Bewusste Ausnahme neben dem Bibliotheks-Budget (Review
/// Task 12); `clear()` beim Verlassen des Bereichs gibt alles frei.
pub const PREVIEW_BUDGET: u64 = 48 * 1024 * 1024;

/// Dekodiertes Bild fuer den Upload.
pub struct Decoded {
    pub key: PreviewKey,
    /// Generation von `Previews::clear` beim Auftrag.
    generation: u64,
    /// `None` = nicht dekodierbar.
    pub image: Option<(u32, u32, Vec<u8>)>,
}

/// Thread `lumen-mkt-img`.
struct Decoder {
    jobs: Sender<(PreviewKey, u64, Vec<u8>)>,
    done: Receiver<Decoded>,
}

impl Decoder {
    fn spawn(waker: Waker) -> Option<Decoder> {
        let (jobs, job_rx) = mpsc::channel::<(PreviewKey, u64, Vec<u8>)>();
        let (done_tx, done) = mpsc::channel::<Decoded>();
        std::thread::Builder::new()
            .name("lumen-mkt-img".into())
            .spawn(move || {
                while let Ok((key, generation, bytes)) = job_rx.recv() {
                    let image = decode(&bytes, key.1.edge());
                    let d = Decoded {
                        key,
                        generation,
                        image,
                    };
                    if done_tx.send(d).is_err() {
                        return;
                    }
                    waker();
                }
            })
            .ok()?;
        Some(Decoder { jobs, done })
    }
}

/// JPEG -> RGBA8, lange Kante hoechstens `edge` (nie vergroessert).
pub fn decode(jpeg: &[u8], edge: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let long = w.max(h);
    if long == 0 {
        return None;
    }
    if long <= edge {
        return Some((w, h, img.into_raw()));
    }
    let s = f64::from(edge) / f64::from(long);
    let tw = ((f64::from(w) * s).round() as u32).max(1);
    let th = ((f64::from(h) * s).round() as u32).max(1);
    let rgba = area_average_rgba(img.as_raw(), w, h, tw, th);
    (rgba.len() == tw as usize * th as usize * 4).then_some((tw, th, rgba))
}

/// Zustand eines Vorschaubilds.
pub enum Slot<T> {
    Ready { tex: T, w: u32, h: u32 },
    Failed,
}

/// Vorschau-Texturen mit Byte-Grenze (zuletzt benutzte bleiben).
pub struct Previews<T> {
    waker: Option<Waker>,
    decoder: Option<Decoder>,
    /// Zaehlt `clear()`; spaete Ergebnisse alter Generationen fallen weg.
    generation: u64,
    /// Dekodiert, wartet auf Upload.
    queued: VecDeque<Decoded>,
    /// LRU: vorne die am laengsten nicht benutzte.
    slots: VecDeque<(PreviewKey, Slot<T>)>,
    /// Seit `take_evicted` aus der LRU verdraengt.
    evicted: Vec<PreviewKey>,
    /// Sichtbare Karten und offenes Detail: nie verdraengt, auch wenn das
    /// Budget dann kurz ueberschritten ist (Review Task 12, Runde 2).
    pinned: HashSet<PreviewKey>,
    bytes: u64,
}

impl<T> Previews<T> {
    pub fn new(waker: Option<Waker>) -> Self {
        Previews {
            waker,
            decoder: None,
            generation: 0,
            queued: VecDeque::new(),
            slots: VecDeque::new(),
            evicted: Vec::new(),
            pinned: HashSet::new(),
            bytes: 0,
        }
    }

    /// Bytes vom Server: zum Dekodieren geben (Thread beim ersten Bild).
    pub fn decode_later(&mut self, key: PreviewKey, bytes: Vec<u8>) {
        if self.decoder.is_none() {
            let waker = self
                .waker
                .clone()
                .unwrap_or_else(|| std::sync::Arc::new(|| {}));
            self.decoder = Decoder::spawn(waker);
        }
        let generation = self.generation;
        match &self.decoder {
            Some(d) if d.jobs.send((key, generation, bytes)).is_ok() => {}
            _ => self.queued.push_back(Decoded {
                key,
                generation,
                image: None,
            }),
        }
    }

    /// Fehlgeschlagen (Netz): kein weiterer Versuch in dieser Liste.
    pub fn mark_failed(&mut self, key: PreviewKey) {
        self.remove(key);
        self.slots.push_back((key, Slot::Failed));
    }

    /// Fertige Dekodierungen abholen und hochladen (`make`: Textur anlegen).
    /// Liefert die Zahl der Uploads.
    pub fn upload_frame(
        &mut self,
        mut make: impl FnMut(PreviewKey, u32, u32, &[u8]) -> T,
    ) -> usize {
        if let Some(d) = &self.decoder {
            while let Ok(x) = d.done.try_recv() {
                if x.generation == self.generation {
                    self.queued.push_back(x);
                }
            }
        }
        let mut n = 0;
        while n < UPLOADS_PER_FRAME {
            let Some(d) = self.queued.pop_front() else {
                break;
            };
            self.remove(d.key);
            match d.image {
                Some((w, h, rgba)) => {
                    let tex = make(d.key, w, h, &rgba);
                    self.bytes += u64::from(w) * u64::from(h) * 4;
                    self.slots.push_back((d.key, Slot::Ready { tex, w, h }));
                    n += 1;
                }
                None => self.slots.push_back((d.key, Slot::Failed)),
            }
        }
        // Aelteste nicht angeheftete zuerst; nur angeheftete uebrig = Ende.
        while self.bytes > PREVIEW_BUDGET {
            let Some(i) = self
                .slots
                .iter()
                .position(|(k, s)| matches!(s, Slot::Ready { .. }) && !self.pinned.contains(k))
            else {
                break;
            };
            if let Some((key, Slot::Ready { w, h, .. })) = self.slots.remove(i) {
                self.bytes -= u64::from(w) * u64::from(h) * 4;
                self.evicted.push(key);
            }
        }
        n
    }

    pub fn get(&self, key: PreviewKey) -> Option<&Slot<T>> {
        self.slots.iter().find(|(k, _)| *k == key).map(|(_, s)| s)
    }

    /// Bekannt (fertig, gescheitert oder dekodiert vor dem Upload)?
    pub fn known(&self, key: PreviewKey) -> bool {
        self.get(key).is_some() || self.queued.iter().any(|d| d.key == key)
    }

    /// Zuletzt benutzt: ans Ende der LRU (aus `logic()` fuer sichtbare Karten).
    pub fn touch(&mut self, key: PreviewKey) {
        if let Some(i) = self.slots.iter().position(|(k, _)| *k == key)
            && let Some(e) = self.slots.remove(i)
        {
            self.slots.push_back(e);
        }
    }

    /// Angeheftet (sichtbare Karten, offenes Detail; aus `logic()`): diese
    /// verdraengt die LRU nie. Ersetzt die vorige Menge.
    pub fn set_pinned(&mut self, keys: impl IntoIterator<Item = PreviewKey>) {
        self.pinned.clear();
        self.pinned.extend(keys);
    }

    /// Testhaken: `key` verdraengen wie die LRU.
    #[doc(hidden)]
    pub fn __evict_for_test(&mut self, key: PreviewKey) {
        self.remove(key);
        self.evicted.push(key);
    }

    /// Seit dem letzten Aufruf verdraengte Vorschauen (duerfen neu geholt werden).
    pub fn take_evicted(&mut self) -> Vec<PreviewKey> {
        std::mem::take(&mut self.evicted)
    }

    fn remove(&mut self, key: PreviewKey) {
        if let Some(i) = self.slots.iter().position(|(k, _)| *k == key)
            && let Some((_, s)) = self.slots.remove(i)
            && let Slot::Ready { w, h, .. } = s
        {
            self.bytes -= u64::from(w) * u64::from(h) * 4;
        }
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Alles verwerfen (Bereich verlassen): Texturen frei, Dekodierungen
    /// unterwegs fallen beim Abholen weg.
    pub fn clear(&mut self) {
        self.generation += 1;
        self.slots.clear();
        self.queued.clear();
        self.evicted.clear();
        self.pinned.clear();
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([x as u8, y as u8, 99]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    }

    /// Hochladen, bis `n` Uploads durch sind (Decoder-Thread).
    fn hochladen(p: &mut Previews<()>, n: usize, mut nach: impl FnMut(&mut Previews<()>)) {
        let mut fertig = 0;
        let ende = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while fertig < n {
            assert!(std::time::Instant::now() < ende, "Dekodieren haengt");
            let k = p.upload_frame(|_, _, _, _| ());
            fertig += k;
            if k > 0 {
                nach(p);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }

    #[test]
    fn karte_klein_detail_gross() {
        let j = jpeg(800, 533);
        assert_eq!(
            decode(&j, PreviewSize::Card.edge()).map(|(w, h, _)| (w, h)),
            Some((320, 213))
        );
        assert_eq!(
            decode(&j, PreviewSize::Detail.edge()).map(|(w, h, _)| (w, h)),
            Some((800, 533))
        );
    }

    // 100 Karten zu 320 x 213 passen ohne Verdraengung (zur Uebersetzungszeit).
    const _: () = assert!(100 * 320 * 213 * 4 < PREVIEW_BUDGET);

    #[test]
    fn beruehrte_bleiben_verdraengte_werden_gemeldet() {
        let j = jpeg(800, 533);
        let mut p: Previews<()> = Previews::new(None);
        let ids: Vec<Uuid> = (0..32).map(|i| Uuid::from_u128(i + 1)).collect();
        let sichtbar = (ids[0], PreviewSize::Detail);
        for id in &ids {
            p.decode_later((*id, PreviewSize::Detail), j.clone());
        }
        hochladen(&mut p, ids.len(), |p| p.touch(sichtbar));
        assert!(p.bytes() <= PREVIEW_BUDGET);
        assert!(p.known(sichtbar), "beruehrte Vorschau bleibt");
        let raus = p.take_evicted();
        assert!(!raus.is_empty());
        assert!(raus.contains(&(ids[1], PreviewSize::Detail)), "{raus:?}");
        assert!(!raus.contains(&sichtbar));
        for k in &raus {
            assert!(!p.known(*k));
        }
        assert!(p.take_evicted().is_empty(), "nur einmal gemeldet");
    }

    #[test]
    fn angeheftete_werden_nie_verdraengt() {
        // Review Runde 2: mehr angeheftete Detailbilder als ins Budget passen.
        let j = jpeg(800, 800);
        let mut p: Previews<()> = Previews::new(None);
        let keys: Vec<PreviewKey> = (0..24)
            .map(|i| (Uuid::from_u128(i + 1), PreviewSize::Detail))
            .collect();
        p.set_pinned(keys.iter().copied());
        for k in &keys {
            p.decode_later(*k, j.clone());
        }
        hochladen(&mut p, keys.len(), |_| {});
        assert!(p.bytes() > PREVIEW_BUDGET);
        assert!(p.take_evicted().is_empty());
        for k in &keys {
            assert!(p.known(*k));
        }
        // Nicht mehr angeheftet: beim naechsten Upload raus bis zum Budget.
        p.set_pinned(keys[..2].iter().copied());
        p.decode_later((Uuid::from_u128(99), PreviewSize::Card), jpeg(320, 213));
        hochladen(&mut p, 1, |_| {});
        assert!(p.bytes() <= PREVIEW_BUDGET);
        assert!(p.known(keys[0]) && p.known(keys[1]));
        assert!(!p.take_evicted().is_empty());
    }

    #[test]
    fn karte_und_detail_getrennt() {
        let j = jpeg(800, 533);
        let mut p: Previews<()> = Previews::new(None);
        let id = Uuid::from_u128(7);
        p.decode_later((id, PreviewSize::Card), j.clone());
        hochladen(&mut p, 1, |_| {});
        assert!(p.known((id, PreviewSize::Card)));
        assert!(!p.known((id, PreviewSize::Detail)));
        assert_eq!(p.bytes(), 320 * 213 * 4);
    }

    #[test]
    fn clear_gibt_frei_und_verwirft_spaete_dekodierungen() {
        let j = jpeg(800, 533);
        let mut p: Previews<()> = Previews::new(None);
        p.decode_later((Uuid::from_u128(1), PreviewSize::Card), j.clone());
        hochladen(&mut p, 1, |_| {});
        assert!(p.bytes() > 0);
        p.decode_later((Uuid::from_u128(2), PreviewSize::Card), j);
        p.clear();
        assert_eq!(p.bytes(), 0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(
            p.upload_frame(|_, _, _, _| ()),
            0,
            "alte Generation faellt weg"
        );
        assert_eq!(p.bytes(), 0);
        assert!(!p.known((Uuid::from_u128(2), PreviewSize::Card)));
    }
}
