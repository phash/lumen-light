//! `lumen-thumb-io` (Spec N6 „Vorschaubild-Cache“, „Anzeige“): vier
//! Threads (Manuel 2026-12-10, G3b = A) mit eigener Lese-Verbindung auf `thumbs.sqlite`
//! (`ThumbCache::open_reader`, keine Reparatur: der Katalog ist der einzige
//! reparierende Oeffner). Je Auftrag: die 1600er-Datei, wenn die Kachel
//! mindestens 480 Geraetepixel braucht (Builder-Ruling 13) und die Datei
//! existiert, sonst der 400er-BLOB; dekodieren, per Box-Filter auf die
//! Anzeigegroesse verkleinern (nie vergroessern), RGBA8 an `logic()`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use lumen_catalog::thumbs::{THUMB_EDGE, THUMB_PREVIEW_EDGE, ThumbEntry};
use lumen_catalog::{ImageId, ThumbCache, ThumbKind, ThumbReader};
use lumen_core::auto_adjust::area_average_rgba;

use crate::io_worker::Waker;

/// Ab so vielen Geraetepixeln (lange Kante der Kachel) zaehlt die 1600er.
pub const HIRES_MIN_DEVICE_PX: u32 = 480;
/// Zahl der Lese-Threads (2 -> 4: Manuel 2026-12-10, G3b = A; nach einem
/// Sprung dekodieren sie ~30 sichtbare 400er moeglichst in einem Frame).
pub const THREADS: usize = 4;

/// Kachel in logischen Pixeln × Pixeldichte ≥ 480?
pub fn wants_1600(tile_logical: f32, dpr: f32) -> bool {
    device_px(tile_logical, dpr) >= HIRES_MIN_DEVICE_PX
}

/// Geraetepixel einer Kachel (gerundet; ungueltig → 0).
pub fn device_px(tile_logical: f32, dpr: f32) -> u32 {
    let v = (tile_logical * dpr).round();
    if v.is_finite() && v > 0.0 {
        v.min(u32::MAX as f32) as u32
    } else {
        0
    }
}

/// Ein geladenes, auf Anzeigegroesse verkleinertes Vorschaubild.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbLoaded {
    pub id: ImageId,
    pub kind: ThumbKind,
    pub edit_hash: Option<[u8; 32]>,
    pub src_sig: [u8; 32],
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// Aus der 1600er-Datei (sonst aus dem 400er-BLOB).
    pub is_1600: bool,
}

struct Request {
    id: ImageId,
    size_px: u32,
}

enum Answer {
    Loaded(ThumbLoaded),
    /// Kein Eintrag im Cache (bzw. nicht dekodierbar): Platzhalter.
    Missing(ImageId),
    /// Cache-Datei nicht lesbar: spaeter erneut versuchen.
    Unavailable(ImageId),
    /// Verworfen (ausserhalb von Sicht und Vorlauf).
    Dropped(ImageId),
}

/// Gemeinsamer Filter der Threads: nur diese Bilder laden (`None` = alle).
type Keep = Arc<Mutex<Option<HashSet<ImageId>>>>;

pub struct ThumbIo {
    tx: Option<Sender<Request>>,
    loaded: Receiver<ThumbLoaded>,
    missing: Receiver<ImageId>,
    retry: Receiver<ImageId>,
    dropped: Receiver<ImageId>,
    keep: Keep,
    /// `Drop`: wartende Auftraege nicht mehr abarbeiten.
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl ThumbIo {
    /// Startet die Threads; die Cache-Datei wird erst beim ersten Auftrag
    /// geoeffnet (und nach einem Fehler beim naechsten erneut versucht; der
    /// gescheiterte Auftrag kommt ueber `try_recv_retry` zurueck).
    pub fn new(db: PathBuf, waker: Waker) -> ThumbIo {
        Self::with_threads(db, waker, THREADS)
    }

    /// Wie `new` mit `n` Lese-Threads (die Lupe liest mit einem, N7).
    pub fn with_threads(db: PathBuf, waker: Waker, n: usize) -> ThumbIo {
        let (tx, rx) = mpsc::channel::<Request>();
        let rx = Arc::new(Mutex::new(rx));
        let (loaded_tx, loaded) = mpsc::channel();
        let (missing_tx, missing) = mpsc::channel();
        let (retry_tx, retry) = mpsc::channel();
        let (dropped_tx, dropped) = mpsc::channel();
        let keep: Keep = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::with_capacity(n);
        for i in 0..n {
            let rx = Arc::clone(&rx);
            let db = db.clone();
            let waker = Arc::clone(&waker);
            let loaded_tx = loaded_tx.clone();
            let missing_tx = missing_tx.clone();
            let retry_tx = retry_tx.clone();
            let dropped_tx = dropped_tx.clone();
            let keep = Arc::clone(&keep);
            let stop = Arc::clone(&stop);
            let h = std::thread::Builder::new()
                .name(format!("lumen-thumb-io-{i}"))
                .spawn(move || {
                    let mut reader: Option<ThumbReader> = None;
                    loop {
                        let req = match rx.lock() {
                            Ok(r) => r.recv(),
                            Err(p) => p.into_inner().recv(),
                        };
                        let Ok(req) = req else {
                            return;
                        };
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let gewollt = keep
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .as_ref()
                            .is_none_or(|k| k.contains(&req.id));
                        let answer = if !gewollt {
                            Answer::Dropped(req.id)
                        } else {
                            if reader.is_none() {
                                reader = ThumbCache::open_reader(&db).ok();
                            }
                            match reader.as_ref() {
                                Some(r) => load(r, req.id, req.size_px),
                                None => Answer::Unavailable(req.id),
                            }
                        };
                        let sent = match answer {
                            Answer::Loaded(l) => loaded_tx.send(l).is_ok(),
                            Answer::Missing(id) => missing_tx.send(id).is_ok(),
                            Answer::Unavailable(id) => retry_tx.send(id).is_ok(),
                            Answer::Dropped(id) => dropped_tx.send(id).is_ok(),
                        };
                        if !sent {
                            return;
                        }
                        waker();
                    }
                });
            match h {
                Ok(h) => threads.push(h),
                Err(e) => eprintln!("lumen-thumb-io: {e}"),
            }
        }
        ThumbIo {
            tx: Some(tx),
            loaded,
            missing,
            retry,
            dropped,
            keep,
            stop,
            threads,
        }
    }

    /// Testhaken: Namen der eigenen, noch laufenden Lese-Threads (Review r2
    /// APPLIBRARY-7: unabhaengig von ThumbIo paralleler Tests).
    #[doc(hidden)]
    pub fn __live_threads(&self) -> Vec<String> {
        self.threads
            .iter()
            .filter(|h| !h.is_finished())
            .map(|h| h.thread().name().unwrap_or_default().to_owned())
            .collect()
    }

    /// Nur noch Auftraege fuer diese Bilder laden (Sicht und Vorlauf);
    /// andere werden verworfen und ueber `try_recv_dropped` gemeldet.
    /// `None` = alle laden.
    pub fn keep_only(&self, ids: Option<HashSet<ImageId>>) {
        *self.keep.lock().unwrap_or_else(PoisonError::into_inner) = ids;
    }

    /// Vorschaubild fuer eine Kachel mit `size_px_device` Geraetepixeln
    /// (lange Kante) laden.
    pub fn request(&self, id: ImageId, size_px_device: u32) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Request {
                id,
                size_px: size_px_device,
            });
        }
    }

    pub fn try_recv(&self) -> Option<ThumbLoaded> {
        self.loaded.try_recv().ok()
    }

    /// Bild ohne Eintrag im Cache: Platzhalter.
    pub fn try_recv_missing(&self) -> Option<ImageId> {
        self.missing.try_recv().ok()
    }

    /// Cache-Datei nicht lesbar (noch nicht da, gesperrt): spaeter erneut.
    pub fn try_recv_retry(&self) -> Option<ImageId> {
        self.retry.try_recv().ok()
    }

    /// Auftrag verworfen (`keep_only`).
    pub fn try_recv_dropped(&self) -> Option<ImageId> {
        self.dropped.try_recv().ok()
    }
}

impl Drop for ThumbIo {
    /// Wartet nur auf die gerade laufenden Auftraege, nicht auf den
    /// Rueckstand (Beenden, Katalog neu).
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.tx = None;
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

fn load(r: &ThumbReader, id: ImageId, size_px: u32) -> Answer {
    if size_px >= HIRES_MIN_DEVICE_PX
        && let Some(e) = r.get(id, THUMB_PREVIEW_EDGE)
        && let Some(file) = e.file.as_ref()
        && let Ok(bytes) = std::fs::read(file)
        && let Some(l) = decode(id, &e, &bytes, size_px, true)
    {
        return Answer::Loaded(l);
    }
    match r.get(id, THUMB_EDGE) {
        Some(e) => match e
            .jpeg
            .as_deref()
            .and_then(|j| decode(id, &e, j, size_px, false))
        {
            Some(l) => Answer::Loaded(l),
            None => Answer::Missing(id),
        },
        None => Answer::Missing(id),
    }
}

/// Zielgroesse: lange Kante `edge`, Seitenverhaeltnis gerundet, nie
/// groesser als die Quelle.
fn fit(w: u32, h: u32, edge: u32) -> (u32, u32) {
    let long = w.max(h);
    if edge == 0 || long <= edge {
        return (w, h);
    }
    let s = f64::from(edge) / f64::from(long);
    let tw = (f64::from(w) * s).round().max(1.0) as u32;
    let th = (f64::from(h) * s).round().max(1.0) as u32;
    (tw, th)
}

fn decode(
    id: ImageId,
    e: &ThumbEntry,
    jpeg: &[u8],
    size_px: u32,
    is_1600: bool,
) -> Option<ThumbLoaded> {
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let (tw, th) = fit(w, h, size_px);
    let rgba = if (tw, th) == (w, h) {
        img.into_raw()
    } else {
        area_average_rgba(img.as_raw(), w, h, tw, th)
    };
    if rgba.len() != tw as usize * th as usize * 4 {
        return None;
    }
    Some(ThumbLoaded {
        id,
        kind: e.kind,
        edit_hash: e.edit_hash,
        src_sig: e.src_sig,
        w: tw,
        h: th,
        rgba,
        is_1600,
    })
}
