//! Oeffnen in drei Stufen auf einem eigenen Worker-Thread: eingebettete
//! Vorschau, bearbeitbarer Proxy, volles Bild. Ereignisse kommen ueber einen
//! Kanal; nichts haengt an `ui()`.
//!
//! Entscheidung F3 (Task 8): der Proxy kommt aus dem vollen Decode, nicht
//! aus `half_size`. Der `half_size`-Proxy verfehlt die Golden-Toleranz
//! (Binning statt AHD an Kanten, andere Auto-Helligkeit; Zahlen im
//! N2-Ledger). Qualitaet geht vor Tempo: `Editable` kommt damit erst nach
//! dem vollen Decode, `Full` direkt danach.
//!
//! N3: Die Datei wird genau einmal gelesen (`read_all()`); aus dieser Kopie
//! dekodiert der Worker, und ein kurzlebiger Thread `lumen-hash` rechnet
//! parallel den SHA-256-Fingerabdruck (`OpenOptions::fingerprint`). Ein
//! Weckruf (`OpenOptions::notify`) kommt nach jedem gesendeten Ereignis und
//! beim Ende jedes Threads; `poll()` unterscheidet „noch nichts“ von „fertig“.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError, sync_channel,
};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::{
    DecodeMode, DecoderRegistry, PROXY_MAX_LONG_EDGE, RawError, RawMeta, RawSource, Rgb16Image,
    SourceFormat, TaskCx, box_downscale, decode_preview_rgba8, hash,
};

/// Kanal-Kapazitaet: Vorschau, Groesse, Fingerabdruck, Editable, Full und
/// ein Fehler. Damit blockiert kein Senden, auch wenn niemand liest.
const KANAL_PLAETZE: usize = 6;

/// Weckruf: laeuft nach jedem gesendeten Ereignis und beim Ende des Workers
/// bzw. von `lumen-hash` (die App ruft darin `ctx.request_repaint()`).
pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// Einstellungen fuer `open_staged`. Wegen `notify` nur `Clone`, nicht
/// `Copy` (Ruling 3).
#[derive(Clone)]
pub struct OpenOptions {
    /// Lange Kante des Proxys (`proxy_long_edge(anzeige, dpr)`), auch
    /// Mindestgroesse der eingebetteten Vorschau (Ruling 16).
    pub proxy_long_edge: u32,
    /// Nach dem Proxy auch das volle Bild senden (1:1, Export). Dekodiert
    /// wird ohnehin voll (F3); `false` spart nur das Halten des Bildes.
    pub full: bool,
    /// Hoechstens so viele OpenMP-Threads fuer den Decode, `None` = alle.
    pub max_threads: Option<u32>,
    /// Weckruf nach jedem Ereignis und beim Ende, auch nach Panik.
    pub notify: Option<Notify>,
    /// SHA-256 ueber den ganzen Dateiinhalt als `StageEvent::Fingerprint`.
    pub fingerprint: bool,
    /// Ohne mmap oeffnen (`RawSource::open_read`): Wechseldatentraeger und
    /// Netzlaufwerke (F7/A43).
    pub no_mmap: bool,
    /// Nur fuer Tests: `lumen-hash` wartet so lange vor dem Hashen.
    #[doc(hidden)]
    pub __hash_delay: Duration,
    /// Nur fuer Tests: `lumen-hash` wartet vor dem Hashen, bis der Test das
    /// Tor oeffnet (`HashGate::open`). Reihenfolge ohne Uhr-Wettlauf.
    #[doc(hidden)]
    pub __hash_gate: Option<HashGate>,
}

/// Nur fuer Tests: Tor, vor dem `lumen-hash` wartet (`OpenOptions::__hash_gate`).
/// Klone teilen den Zustand; einmal offen bleibt es offen.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct HashGate(Arc<(Mutex<bool>, Condvar)>);

impl HashGate {
    /// Oeffnet das Tor und weckt den wartenden Hash-Thread.
    pub fn open(&self) {
        let (m, c) = &*self.0;
        *m.lock().unwrap_or_else(|p| p.into_inner()) = true;
        c.notify_all();
    }

    /// Ist das Tor schon offen?
    pub fn is_open(&self) -> bool {
        *self.0.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Blockiert, bis das Tor offen ist.
    fn wait(&self) {
        let (m, c) = &*self.0;
        let mut offen = m.lock().unwrap_or_else(|p| p.into_inner());
        while !*offen {
            offen = c.wait(offen).unwrap_or_else(|p| p.into_inner());
        }
    }
}

impl Default for OpenOptions {
    fn default() -> OpenOptions {
        OpenOptions {
            proxy_long_edge: PROXY_MAX_LONG_EDGE,
            full: true,
            max_threads: None,
            notify: None,
            fingerprint: false,
            no_mmap: false,
            __hash_delay: Duration::ZERO,
            __hash_gate: None,
        }
    }
}

impl std::fmt::Debug for OpenOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenOptions")
            .field("proxy_long_edge", &self.proxy_long_edge)
            .field("full", &self.full)
            .field("max_threads", &self.max_threads)
            .field("notify", &self.notify.as_ref().map(|_| "Fn"))
            .field("fingerprint", &self.fingerprint)
            .field("no_mmap", &self.no_mmap)
            .field("__hash_delay", &self.__hash_delay)
            .field(
                "__hash_gate",
                &self.__hash_gate.as_ref().map(HashGate::is_open),
            )
            .finish()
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
        /// Quellformat nach Magic-Bytes und Inhalt (`detect_format` +
        /// `refine_format`); `None`, wenn nur ein fremder Decoder die Datei
        /// erkannt hat (N4: Profil-Automatik nur bei `Some(Raw(_))`).
        format: Option<SourceFormat>,
        elapsed_ms: f64,
    },
    /// Voller Decode.
    Full {
        image: Rgb16Image,
        meta: RawMeta,
        elapsed_ms: f64,
    },
    /// Oeffnen oder Decode fehlgeschlagen; danach kommt keine Stufe mehr
    /// (ein schon laufender Fingerabdruck kann noch folgen).
    Failed(RawError),
    /// Groesse der gelesenen Datei in Bytes, sofort nach dem Lesen. Kein
    /// Endereignis; nur `poll()` liefert es.
    FileSize(u64),
    /// SHA-256 ueber den ganzen Dateiinhalt (nur mit
    /// `OpenOptions::fingerprint`). Kein Endereignis, kann vor oder nach
    /// `Editable` kommen; nur `poll()` liefert es.
    Fingerprint([u8; 32]),
}

impl StageEvent {
    /// Groesse und Fingerabdruck: kommen auch nach `cancel()` noch ueber
    /// `poll()`, `try_next`/`recv_timeout` ueberspringen sie (Ruling 21).
    fn nebenbei(&self) -> bool {
        matches!(self, StageEvent::FileSize(_) | StageEvent::Fingerprint(_))
    }
}

/// Ergebnis von `StagedOpen::poll`.
// N6: `RawMeta` (in `Editable`/`Full`) ist um ISO, Blende, Zeit und Masse
// gewachsen, das Ereignis hat 208 statt unter 200 Bytes. `StagePoll` lebt nur
// kurz auf dem Stack von `logic()`; ein Box je Ereignis braechte nichts und
// aenderte jeden Aufrufer in der App.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum StagePoll {
    /// Naechstes Ereignis.
    Event(StageEvent),
    /// Gerade nichts da, es kommt aber noch etwas (oder das Ende); der
    /// naechste Weckruf sagt Bescheid.
    Pending,
    /// Kanal leer und getrennt, Worker und `lumen-hash` beendet.
    Finished,
}

type ExitHook = Box<dyn FnOnce() + Send>;

/// Ende des Workers und von `lumen-hash`.
#[derive(Default)]
struct Ende {
    /// `(fertig, Hook)` unter einem Lock, damit kein Hook verloren geht.
    zustand: Mutex<(bool, Option<ExitHook>)>,
    /// Worker `lumen-open` beendet.
    fertig: AtomicBool,
    /// `lumen-hash` laeuft noch. Der Worker setzt es vor dem Start, also vor
    /// seinem eigenen `fertig`.
    hash_offen: AtomicBool,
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

fn wecken(notify: Option<&Notify>) {
    if let Some(n) = notify {
        n();
    }
}

/// Meldet das Ende des Workers in `Drop`, also auch bei Panik, und weckt
/// danach. Muss nach dem `SyncSender` des Workers fallen, damit `poll()`
/// nach dem letzten Weckruf `Finished` sieht.
struct EndeWaechter {
    ende: Arc<Ende>,
    notify: Option<Notify>,
}

impl Drop for EndeWaechter {
    fn drop(&mut self) {
        self.ende.melden();
        wecken(self.notify.as_ref());
    }
}

/// Wie `EndeWaechter`, fuer `lumen-hash`.
struct HashWaechter {
    ende: Arc<Ende>,
    notify: Option<Notify>,
}

impl Drop for HashWaechter {
    fn drop(&mut self) {
        self.ende.hash_offen.store(false, Ordering::Release);
        wecken(self.notify.as_ref());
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
            .field("finished", &self.is_finished())
            .finish_non_exhaustive()
    }
}

impl StagedOpen {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    /// Naechste Stufe, falls schon da. Nach `cancel()` immer `None`, auch wenn
    /// noch eine Stufe im Kanal liegt. `FileSize`/`Fingerprint` werden
    /// uebersprungen (nur `poll()` liefert sie).
    pub fn try_next(&self) -> Option<StageEvent> {
        loop {
            if self.cancelled() {
                return None;
            }
            match self.rx.try_recv() {
                Ok(e) if e.nebenbei() => {}
                Ok(e) => return (!self.cancelled()).then_some(e),
                Err(_) => return None,
            }
        }
    }

    /// Wartet hoechstens `d` auf die naechste Stufe. `None` bei Zeitablauf,
    /// nach dem letzten Ereignis (Kanal zu) und nach `cancel()`.
    /// `FileSize`/`Fingerprint` werden uebersprungen.
    pub fn recv_timeout(&self, d: Duration) -> Option<StageEvent> {
        let bis = Instant::now().checked_add(d);
        loop {
            if self.cancelled() {
                return None;
            }
            let rest = bis.map_or(d, |b| b.saturating_duration_since(Instant::now()));
            match self.rx.recv_timeout(rest) {
                Ok(_) if self.cancelled() => return None,
                Ok(e) if e.nebenbei() => {}
                Ok(e) => return Some(e),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// Naechstes Ereignis ohne Warten. `Finished` erst, wenn der Kanal leer
    /// und getrennt ist und Worker und `lumen-hash` beendet sind; vorher
    /// `Pending` (ein Weckruf folgt). Nach `cancel()` nur noch
    /// `FileSize`/`Fingerprint`, dann `Finished` (Ruling 2).
    pub fn poll(&self) -> StagePoll {
        loop {
            match self.rx.try_recv() {
                Ok(e) if self.cancelled() && !e.nebenbei() => {}
                Ok(e) => return StagePoll::Event(e),
                Err(TryRecvError::Empty) => return StagePoll::Pending,
                Err(TryRecvError::Disconnected) if self.is_finished() => {
                    return StagePoll::Finished;
                }
                // Sender schon weg, Ende-Flag noch nicht gesetzt: der
                // Weckruf des Waechters kommt gleich.
                Err(TryRecvError::Disconnected) => return StagePoll::Pending,
            }
        }
    }

    /// `true`, sobald der Worker und `lumen-hash` (falls gestartet) zu Ende
    /// sind, auch nach Panik.
    pub fn is_finished(&self) -> bool {
        self.ende.fertig.load(Ordering::Acquire) && !self.ende.hash_offen.load(Ordering::Acquire)
    }

    /// Bricht ab: keine weiteren Stufen, LibRaw stoppt am naechsten Callback.
    /// Ein laufender Fingerabdruck rechnet zu Ende (`poll()`).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    /// Alter Name von `is_finished` (Tests aus N2).
    #[doc(hidden)]
    pub fn __worker_finished(&self) -> bool {
        self.is_finished()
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
/// falls vorhanden), Groesse (und mit `opts.fingerprint` den Fingerabdruck
/// von `lumen-hash`), Editable (`Full` -> `box_downscale` auf
/// `opts.proxy_long_edge`, F3), Full (falls `opts.full`, dieselben Pixel wie
/// die Quelle des Proxys). Eine fehlende oder kaputte Vorschau ist kein
/// Fehler. Ein Fehler beim Oeffnen oder Decode kommt als `Failed` und
/// beendet die Folge. Nicht-RAW-Quellen haben keine Vorschau-Stufe.
pub fn open_staged(path: PathBuf, opts: OpenOptions, registry: Arc<DecoderRegistry>) -> StagedOpen {
    starten(Quelle::Pfad(path), opts, registry)
}

/// Nur fuer Tests: wie `open_staged`, aber mit einer schon geoeffneten
/// Quelle, damit der Test `RawSource::__disk_reads` lesen kann.
#[doc(hidden)]
pub fn __open_staged_source(
    src: RawSource,
    opts: OpenOptions,
    registry: Arc<DecoderRegistry>,
) -> (StagedOpen, Arc<RawSource>) {
    let src = Arc::new(src);
    let open = starten(Quelle::Offen(Arc::clone(&src)), opts, registry);
    (open, src)
}

/// Oeffnet die Quelle so, wie der Worker es tut: `open_read` bei
/// `opts.no_mmap`, sonst `open` (mmap).
fn quelle_oeffnen(path: &Path, opts: &OpenOptions) -> Result<RawSource, RawError> {
    if opts.no_mmap {
        RawSource::open_read(path)
    } else {
        RawSource::open(path)
    }
}

/// Nur fuer Tests: oeffnet `path` wie der Worker von `open_staged`.
#[doc(hidden)]
pub fn __staged_source(path: &Path, opts: &OpenOptions) -> Result<RawSource, RawError> {
    quelle_oeffnen(path, opts)
}

/// Woher der Worker die Quelle nimmt.
enum Quelle {
    Pfad(PathBuf),
    Offen(Arc<RawSource>),
}

fn starten(quelle: Quelle, opts: OpenOptions, registry: Arc<DecoderRegistry>) -> StagedOpen {
    let start = Instant::now();
    let (tx, rx) = sync_channel(KANAL_PLAETZE);
    let cancel = Arc::new(AtomicBool::new(false));
    let ende = Arc::new(Ende::default());
    let job = Job {
        tx: tx.clone(),
        cancel: Arc::clone(&cancel),
        start,
        ende: Arc::clone(&ende),
        notify: opts.notify.clone(),
    };
    let waechter = EndeWaechter {
        ende: Arc::clone(&ende),
        notify: opts.notify.clone(),
    };
    let notify = opts.notify.clone();
    let gestartet = std::thread::Builder::new()
        .name("lumen-open".to_owned())
        .spawn(move || {
            // Reihenfolge: `job` (mit dem Sender) faellt vor dem Waechter,
            // auch bei Panik (Locals fallen rueckwaerts).
            let _waechter = waechter;
            let job = job;
            job.run(&quelle, &opts, &registry);
        });
    if let Err(e) = gestartet {
        // Der Closure (mit Waechter) ist verworfen, das Ende ist gemeldet;
        // der Fehler liegt erst danach im Kanal, also noch einmal wecken.
        if tx.try_send(StageEvent::Failed(RawError::Io(e))).is_ok() {
            wecken(notify.as_ref());
        }
    }
    drop(tx);
    StagedOpen { rx, cancel, ende }
}

/// Zustand des Workers.
struct Job {
    tx: SyncSender<StageEvent>,
    cancel: Arc<AtomicBool>,
    start: Instant,
    ende: Arc<Ende>,
    notify: Option<Notify>,
}

/// Sendet blockierend, falls der Kanal voll ist (kommt bei
/// `KANAL_PLAETZE` nicht vor); `false`, wenn der Empfaenger weg ist.
fn senden_an(tx: &SyncSender<StageEvent>, e: StageEvent) -> bool {
    match tx.try_send(e) {
        Ok(()) => true,
        Err(TrySendError::Full(e)) => tx.send(e).is_ok(),
        Err(TrySendError::Disconnected(_)) => false,
    }
}

impl Job {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    fn ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    /// Sendet, solange nicht abgebrochen, und weckt danach. `false` nach
    /// Abbruch oder wenn der Empfaenger weg ist (zaehlt als Abbruch).
    fn senden(&self, e: StageEvent) -> bool {
        if self.cancelled() {
            return false;
        }
        let ok = senden_an(&self.tx, e);
        if ok {
            wecken(self.notify.as_ref());
        } else {
            self.cancel.store(true, Ordering::Release);
        }
        ok && !self.cancelled()
    }

    fn fehler(&self, e: RawError) {
        if !matches!(e, RawError::Cancelled) {
            self.senden(StageEvent::Failed(e));
        }
    }

    fn run(&self, quelle: &Quelle, opts: &OpenOptions, registry: &DecoderRegistry) {
        if self.cancelled() {
            return;
        }
        let geoeffnet;
        let src: &RawSource = match quelle {
            Quelle::Offen(s) => s,
            Quelle::Pfad(path) => match quelle_oeffnen(path, opts) {
                Ok(s) => {
                    geoeffnet = s;
                    &geoeffnet
                }
                Err(e) => return self.fehler(e),
            },
        };
        let cx = TaskCx {
            cancel: Arc::clone(&self.cancel),
            max_threads: opts.max_threads,
        };
        if DecoderRegistry::is_raw(src) {
            self.raw(src, opts, registry, &cx);
        } else if self.lesen(src, opts) {
            self.voll(src, opts, registry, &cx);
        }
    }

    /// Liest die Datei einmal (`read_all()`, die Decoder bekommen danach
    /// dieselbe Kopie), meldet die Groesse und startet bei Bedarf
    /// `lumen-hash`. `false` bei Fehler oder Abbruch.
    ///
    /// Ist die Datei gelesen, kommen Groesse und Fingerabdruck auch dann,
    /// wenn `cancel()` waehrenddessen kam: der Hash im Speicher ist billig,
    /// und ein ausstehender Schreibauftrag wartet darauf (Ruling 2). Sonst
    /// haengt es am Zufall, ob ein `cancel()` direkt nach `FileSize` den
    /// Hash noch bekommt.
    fn lesen(&self, src: &RawSource, opts: &OpenOptions) -> bool {
        // Bewusst ohne Abbruch (Ruling 2: Groesse und Fingerabdruck kommen
        // auch nach `cancel()`, ein Schreibauftrag wartet darauf).
        let daten = match src.read_all() {
            Ok(d) => d,
            Err(e) => {
                self.fehler(e);
                return false;
            }
        };
        if senden_an(&self.tx, StageEvent::FileSize(daten.len() as u64)) {
            wecken(self.notify.as_ref());
        } else {
            self.cancel.store(true, Ordering::Release);
            return false;
        }
        if opts.fingerprint {
            self.hash_starten(daten, opts.__hash_delay, opts.__hash_gate.clone());
        }
        !self.cancelled()
    }

    /// Startet `lumen-hash`: SHA-256 ueber `daten`, unabhaengig von
    /// `cancel` (ein ausstehender Schreibauftrag braucht den Hash).
    fn hash_starten(&self, daten: Arc<[u8]>, delay: Duration, gate: Option<HashGate>) {
        let tx = self.tx.clone();
        let notify = self.notify.clone();
        // Vor dem Start und damit vor dem `fertig` des Workers setzen.
        self.ende.hash_offen.store(true, Ordering::Release);
        let waechter = HashWaechter {
            ende: Arc::clone(&self.ende),
            notify: self.notify.clone(),
        };
        // Schlaegt der Start fehl, faellt der Closure samt Waechter: das
        // Ende ist gemeldet, es kommt nur kein Fingerabdruck.
        let _ = std::thread::Builder::new()
            .name("lumen-hash".to_owned())
            .spawn(move || {
                // Der Sender faellt vor dem Waechter (Locals rueckwaerts).
                let _waechter = waechter;
                let tx = tx;
                if let Some(gate) = gate {
                    gate.wait();
                }
                if !delay.is_zero() {
                    std::thread::sleep(delay);
                }
                // Eigener Kontext ohne Abbruch: der Hash ist unabhaengig von
                // `cancel` (Ruling 2). Aus dem Speicher kann nur Abbruch scheitern.
                let ergebnis = hash::sha256_reader(&daten[..], &TaskCx::default());
                drop(daten);
                if let Ok(hash) = ergebnis
                    && senden_an(&tx, StageEvent::Fingerprint(hash))
                {
                    wecken(notify.as_ref());
                }
            });
    }

    /// RAW: Vorschau aus dem mmap, dann die Datei lesen, dann ein voller
    /// Decode fuer Proxy und Full.
    fn raw(&self, src: &RawSource, opts: &OpenOptions, registry: &DecoderRegistry, cx: &TaskCx) {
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
        if self.cancelled() || !self.lesen(src, opts) {
            return;
        }
        self.voll(src, opts, registry, cx);
    }

    /// Ein voller Decode, Proxy daraus, Full = dieselben Pixel (RAW wie
    /// JPEG/PNG/TIFF).
    fn voll(&self, src: &RawSource, opts: &OpenOptions, registry: &DecoderRegistry, cx: &TaskCx) {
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
            format: DecoderRegistry::source_format(src),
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
