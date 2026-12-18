//! Vorschaubilder des Marketplace: JPEG dekodieren auf dem Kurzlaeufer-Muster
//! von `lumen-thumb-io` (eigener Thread `lumen-mkt-img`, gestartet beim ersten
//! Bild), Texturen in einer kleinen LRU mit Byte-Grenze.
//!
//! Die Bytes kommen anonym vom Server (`NetRequest::Preview`); dekodiert wird
//! nie auf dem UI-Thread. Hochgeladen wird in `logic()`, hoechstens
//! `UPLOADS_PER_FRAME` je Frame (wie die Bibliothek).

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};

use lumen_core::auto_adjust::area_average_rgba;
use uuid::Uuid;

use crate::catalog_bridge::textures::UPLOADS_PER_FRAME;
use crate::io_worker::Waker;

/// Lange Kante der dekodierten Vorschau (Karte und Detail).
pub const PREVIEW_EDGE: u32 = 800;
/// Byte-Grenze der Vorschau-Texturen (RGBA8): ~20 Vorschauen zu 800 x 533.
pub const PREVIEW_BUDGET: u64 = 48 * 1024 * 1024;

/// Dekodiertes Bild fuer den Upload.
pub struct Decoded {
    pub id: Uuid,
    /// `None` = nicht dekodierbar.
    pub image: Option<(u32, u32, Vec<u8>)>,
}

/// Thread `lumen-mkt-img`.
struct Decoder {
    jobs: Sender<(Uuid, Vec<u8>)>,
    done: Receiver<Decoded>,
}

impl Decoder {
    fn spawn(waker: Waker) -> Option<Decoder> {
        let (jobs, job_rx) = mpsc::channel::<(Uuid, Vec<u8>)>();
        let (done_tx, done) = mpsc::channel::<Decoded>();
        std::thread::Builder::new()
            .name("lumen-mkt-img".into())
            .spawn(move || {
                while let Ok((id, bytes)) = job_rx.recv() {
                    let image = decode(&bytes, PREVIEW_EDGE);
                    if done_tx.send(Decoded { id, image }).is_err() {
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

/// Vorschau-Texturen mit Byte-Grenze (aelteste zuerst raus).
pub struct Previews<T> {
    waker: Option<Waker>,
    decoder: Option<Decoder>,
    /// Dekodiert, wartet auf Upload.
    queued: VecDeque<Decoded>,
    /// LRU: vorne die aelteste.
    slots: VecDeque<(Uuid, Slot<T>)>,
    bytes: u64,
}

impl<T> Previews<T> {
    pub fn new(waker: Option<Waker>) -> Self {
        Previews {
            waker,
            decoder: None,
            queued: VecDeque::new(),
            slots: VecDeque::new(),
            bytes: 0,
        }
    }

    /// Bytes vom Server: zum Dekodieren geben (Thread beim ersten Bild).
    pub fn decode_later(&mut self, id: Uuid, bytes: Vec<u8>) {
        if self.decoder.is_none() {
            let waker = self
                .waker
                .clone()
                .unwrap_or_else(|| std::sync::Arc::new(|| {}));
            self.decoder = Decoder::spawn(waker);
        }
        match &self.decoder {
            Some(d) if d.jobs.send((id, bytes)).is_ok() => {}
            _ => self.queued.push_back(Decoded { id, image: None }),
        }
    }

    /// Fehlgeschlagen (Netz): kein weiterer Versuch in dieser Liste.
    pub fn mark_failed(&mut self, id: Uuid) {
        self.remove(id);
        self.slots.push_back((id, Slot::Failed));
    }

    /// Fertige Dekodierungen abholen und hochladen (`make`: Textur anlegen).
    /// Liefert die Zahl der Uploads.
    pub fn upload_frame(&mut self, mut make: impl FnMut(Uuid, u32, u32, &[u8]) -> T) -> usize {
        if let Some(d) = &self.decoder {
            while let Ok(x) = d.done.try_recv() {
                self.queued.push_back(x);
            }
        }
        let mut n = 0;
        while n < UPLOADS_PER_FRAME {
            let Some(d) = self.queued.pop_front() else {
                break;
            };
            self.remove(d.id);
            match d.image {
                Some((w, h, rgba)) => {
                    let tex = make(d.id, w, h, &rgba);
                    self.bytes += u64::from(w) * u64::from(h) * 4;
                    self.slots.push_back((d.id, Slot::Ready { tex, w, h }));
                    n += 1;
                }
                None => self.slots.push_back((d.id, Slot::Failed)),
            }
        }
        while self.bytes > PREVIEW_BUDGET && self.slots.len() > 1 {
            if let Some((_, s)) = self.slots.pop_front()
                && let Slot::Ready { w, h, .. } = s
            {
                self.bytes -= u64::from(w) * u64::from(h) * 4;
            }
        }
        n
    }

    pub fn get(&self, id: Uuid) -> Option<&Slot<T>> {
        self.slots.iter().find(|(i, _)| *i == id).map(|(_, s)| s)
    }

    /// Bekannt (fertig oder gescheitert)?
    pub fn known(&self, id: Uuid) -> bool {
        self.get(id).is_some() || self.queued.iter().any(|d| d.id == id)
    }

    /// Zuletzt benutzt: ans Ende der LRU.
    pub fn touch(&mut self, id: Uuid) {
        if let Some(i) = self.slots.iter().position(|(x, _)| *x == id)
            && let Some(e) = self.slots.remove(i)
        {
            self.slots.push_back(e);
        }
    }

    fn remove(&mut self, id: Uuid) {
        if let Some(i) = self.slots.iter().position(|(x, _)| *x == id)
            && let Some((_, s)) = self.slots.remove(i)
            && let Slot::Ready { w, h, .. } = s
        {
            self.bytes -= u64::from(w) * u64::from(h) * 4;
        }
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Alles verwerfen (Liste neu).
    pub fn clear(&mut self) {
        self.slots.clear();
        self.queued.clear();
        self.bytes = 0;
    }
}
