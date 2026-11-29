//! Oeffnen in drei Stufen auf einem eigenen Worker-Thread: eingebettete
//! Vorschau, bearbeitbarer Proxy (`half_size`), voller Decode im Hintergrund.
//! Ereignisse kommen ueber einen Kanal; nichts haengt an `ui()`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{
    DecodeMode, DecoderRegistry, PROXY_MAX_LONG_EDGE, RawError, RawMeta, RawSource, Rgb16Image,
    TaskCx, box_downscale, decode_preview_rgba8,
};

/// Kanal-Kapazitaet: hoechstens drei Stufen plus ein Fehler.
const KANAL_PLAETZE: usize = 4;

/// Einstellungen fuer `open_staged`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenOptions {
    /// Lange Kante des Proxys (`proxy_long_edge(anzeige, dpr)`), auch
    /// Mindestgroesse der eingebetteten Vorschau (Ruling 16).
    pub proxy_long_edge: u32,
    /// Nach dem Proxy auch voll dekodieren (1:1, Export).
    pub full: bool,
    /// Hoechstens so viele OpenMP-Threads fuer den Decode, `None` = alle.
    pub max_threads: Option<u32>,
}

impl Default for OpenOptions {
    fn default() -> OpenOptions {
        OpenOptions {
            proxy_long_edge: PROXY_MAX_LONG_EDGE,
            full: true,
            max_threads: None,
        }
    }
}

/// Eine Stufe. `elapsed_ms` zaehlt ab dem Aufruf von `open_staged`, also vor
/// dem Oeffnen der Datei.
#[derive(Debug)]
pub enum StageEvent {
    /// Eingebettete Vorschau als RGBA8, Orientierung angewendet.
    Preview {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        elapsed_ms: f64,
    },
    /// Bearbeitbarer Proxy (lange Kante hoechstens `proxy_long_edge`).
    Editable {
        proxy: Rgb16Image,
        meta: RawMeta,
        elapsed_ms: f64,
    },
    /// Voller Decode.
    Full {
        image: Rgb16Image,
        meta: RawMeta,
        elapsed_ms: f64,
    },
    /// Oeffnen oder Decode fehlgeschlagen; danach kommt nichts mehr.
    Failed(RawError),
}

type ExitHook = Box<dyn FnOnce() + Send>;

/// Ende des Workers, fuer Tests beobachtbar.
#[derive(Default)]
struct Ende {
    /// `(fertig, Hook)` unter einem Lock, damit kein Hook verloren geht.
    zustand: Mutex<(bool, Option<ExitHook>)>,
    fertig: AtomicBool,
}

impl Ende {
    fn melden(&self) {
        let hook = {
            let mut z = self.zustand.lock().unwrap_or_else(|p| p.into_inner());
            z.0 = true;
            self.fertig.store(true, Ordering::Release);
            z.1.take()
        };
        if let Some(h) = hook {
            h();
        }
    }
}

/// Meldet das Ende des Workers in `Drop`, also auch bei Panic.
struct EndeWaechter(Arc<Ende>);

impl Drop for EndeWaechter {
    fn drop(&mut self) {
        self.0.melden();
    }
}

/// Laufendes Oeffnen. `Drop` bricht ab und wartet nicht auf den Worker; der
/// endet von selbst.
pub struct StagedOpen {
    rx: Receiver<StageEvent>,
    cancel: Arc<AtomicBool>,
    ende: Arc<Ende>,
}

impl std::fmt::Debug for StagedOpen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StagedOpen")
            .field("cancelled", &self.cancel.load(Ordering::Relaxed))
            .field("worker_finished", &self.__worker_finished())
            .finish_non_exhaustive()
    }
}

impl StagedOpen {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    /// Naechste Stufe, falls schon da. Nach `cancel()` immer `None`, auch wenn
    /// noch eine Stufe im Kanal liegt.
    pub fn try_next(&self) -> Option<StageEvent> {
        if self.cancelled() {
            return None;
        }
        self.rx.try_recv().ok().filter(|_| !self.cancelled())
    }

    /// Wartet hoechstens `d` auf die naechste Stufe. `None` bei Zeitablauf,
    /// nach dem letzten Ereignis (Kanal zu) und nach `cancel()`.
    pub fn recv_timeout(&self, d: Duration) -> Option<StageEvent> {
        if self.cancelled() {
            return None;
        }
        match self.rx.recv_timeout(d) {
            Ok(e) if !self.cancelled() => Some(e),
            Ok(_) | Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Bricht ab: keine weiteren Stufen, LibRaw stoppt am naechsten Callback.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    /// Nur fuer Tests: `true`, sobald der Worker-Thread zu Ende ist.
    #[doc(hidden)]
    pub fn __worker_finished(&self) -> bool {
        self.ende.fertig.load(Ordering::Acquire)
    }

    /// Nur fuer Tests: `f` laeuft, wenn der Worker endet (sofort, wenn er
    /// schon zu Ende ist), auch nach dem Drop dieses `StagedOpen`.
    #[doc(hidden)]
    pub fn __on_worker_exit(&self, f: ExitHook) {
        let sofort = {
            let mut z = self.ende.zustand.lock().unwrap_or_else(|p| p.into_inner());
            if z.0 {
                Some(f)
            } else {
                z.1 = Some(f);
                None
            }
        };
        if let Some(f) = sofort {
            f();
        }
    }
}

impl Drop for StagedOpen {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Oeffnet `path` in Stufen auf dem Thread `lumen-open`: Vorschau (nur RAW,
/// falls vorhanden), Editable (`Half` -> `box_downscale` auf
/// `opts.proxy_long_edge`), Full (falls `opts.full`). Eine fehlende oder
/// kaputte Vorschau ist kein Fehler. Ein Fehler beim Oeffnen oder Decode
/// kommt als `Failed` und beendet die Folge. Nicht-RAW-Quellen haben keine
/// Vorschau-Stufe; Full sind dort dieselben Pixel wie der Decode des Proxys.
pub fn open_staged(path: PathBuf, opts: OpenOptions, registry: Arc<DecoderRegistry>) -> StagedOpen {
    let start = Instant::now();
    let (tx, rx) = sync_channel(KANAL_PLAETZE);
    let cancel = Arc::new(AtomicBool::new(false));
    let ende = Arc::new(Ende::default());
    let job = Job {
        tx: tx.clone(),
        cancel: Arc::clone(&cancel),
        start,
    };
    let waechter = EndeWaechter(Arc::clone(&ende));
    let gestartet = std::thread::Builder::new()
        .name("lumen-open".to_owned())
        .spawn(move || {
            let _waechter = waechter;
            job.run(&path, opts, &registry);
        });
    if let Err(e) = gestartet {
        // Der Closure (mit Waechter) ist verworfen, das Ende ist gemeldet.
        let _ = tx.try_send(StageEvent::Failed(RawError::Io(e)));
    }
    drop(tx);
    StagedOpen { rx, cancel, ende }
}

/// Zustand des Workers.
struct Job {
    tx: SyncSender<StageEvent>,
    cancel: Arc<AtomicBool>,
    start: Instant,
}

impl Job {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    fn ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    /// Sendet, solange nicht abgebrochen. `false` nach Abbruch oder wenn der
    /// Empfaenger weg ist (zaehlt als Abbruch).
    fn senden(&self, e: StageEvent) -> bool {
        if self.cancelled() {
            return false;
        }
        // Der Kanal hat Platz fuer alle Stufen; voll heisst: niemand liest.
        // Dann blockierend senden, aber ein Drop des Empfaengers beendet das.
        let ok = match self.tx.try_send(e) {
            Ok(()) => true,
            Err(TrySendError::Full(e)) => self.tx.send(e).is_ok(),
            Err(TrySendError::Disconnected(_)) => false,
        };
        if !ok {
            self.cancel.store(true, Ordering::Release);
        }
        ok && !self.cancelled()
    }

    fn fehler(&self, e: RawError) {
        if !matches!(e, RawError::Cancelled) {
            self.senden(StageEvent::Failed(e));
        }
    }

    fn run(&self, path: &std::path::Path, opts: OpenOptions, registry: &DecoderRegistry) {
        if self.cancelled() {
            return;
        }
        let src = match RawSource::open(path) {
            Ok(s) => s,
            Err(e) => return self.fehler(e),
        };
        let cx = TaskCx {
            cancel: Arc::clone(&self.cancel),
            max_threads: opts.max_threads,
        };
        if DecoderRegistry::is_raw(&src) {
            self.raw(&src, opts, registry, &cx);
        } else {
            self.bild(&src, opts, registry, &cx);
        }
    }

    /// RAW: Vorschau aus dem mmap, dann Half und Full aus einem `unpack`.
    fn raw(&self, src: &RawSource, opts: OpenOptions, registry: &DecoderRegistry, cx: &TaskCx) {
        // Eine fehlende oder kaputte Vorschau ist kein Fehler.
        if let Ok(Some(p)) = registry.embedded_preview(src, opts.proxy_long_edge)
            && !self.cancelled()
            && let Ok((width, height, rgba)) = decode_preview_rgba8(&p)
        {
            let ereignis = StageEvent::Preview {
                width,
                height,
                rgba,
                elapsed_ms: self.ms(),
            };
            if !self.senden(ereignis) {
                return;
            }
        }
        if self.cancelled() {
            return;
        }
        let res = registry.decode_half_then_full(src, cx, |halb, meta| {
            if self.cancelled() {
                return false;
            }
            let proxy = box_downscale(&halb, opts.proxy_long_edge);
            drop(halb);
            let ereignis = StageEvent::Editable {
                proxy,
                meta,
                elapsed_ms: self.ms(),
            };
            self.senden(ereignis) && opts.full
        });
        match res {
            Ok((image, meta)) => {
                let ereignis = StageEvent::Full {
                    image,
                    meta,
                    elapsed_ms: self.ms(),
                };
                self.senden(ereignis);
            }
            // Ohne `full` endet die Folge nach Editable mit Cancelled.
            Err(e) => self.fehler(e),
        }
    }

    /// JPEG/PNG/TIFF: ein Decode, Proxy daraus, Full = dieselben Pixel.
    fn bild(&self, src: &RawSource, opts: OpenOptions, registry: &DecoderRegistry, cx: &TaskCx) {
        let (image, meta) = match registry.decode(src, DecodeMode::Full, cx) {
            Ok(a) => a,
            Err(e) => return self.fehler(e),
        };
        if self.cancelled() {
            return;
        }
        let ereignis = StageEvent::Editable {
            proxy: box_downscale(&image, opts.proxy_long_edge),
            meta: meta.clone(),
            elapsed_ms: self.ms(),
        };
        if !self.senden(ereignis) || !opts.full {
            return;
        }
        let ereignis = StageEvent::Full {
            image,
            meta,
            elapsed_ms: self.ms(),
        };
        self.senden(ereignis);
    }
}
