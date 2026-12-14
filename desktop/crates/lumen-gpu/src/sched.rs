//! GPU-Scheduler: Tor fuer Hintergrund-Submits (N6 Spec „GPU-Scheduler
//! (minimal für N6)“, A18).
//!
//! Der interaktive Pfad (Editor, eframe) reicht seine Command-Buffer wie
//! bisher auf dem UI-Thread ein. Hintergrundarbeit (Vorschaubilder, spaeter
//! N8-Export-Kacheln und N11-Plugins) geht nur ueber `submit_background`:
//! hoechstens `MAX_BG_SUBMIT_MS` vorhergesagt je Submit, hoechstens einer in
//! Arbeit, Pause `PAUSE_AFTER_INTERACTION_MS` nach jeder interaktiven
//! Edit-Aenderung, Budget `min(4, 16,7 − interaktiv_p95 − 2)` ms, und keine
//! Arbeit, solange der Editor ein Bild dekodiert (Vordergrund-Gate der
//! Plugin-Spec). Gewartet wird nur auf dem aufrufenden Hintergrund-Thread,
//! nie auf dem UI-Thread; den Abschluss treibt `device.poll` dort selbst
//! (haengt nicht an UI-Frames, KWin/DPMS ohne Frame-Callbacks).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::error::GpuError;

/// Hoechstens so viel vorhergesagte GPU-Zeit je Hintergrund-Submit.
pub const MAX_BG_SUBMIT_MS: f64 = 4.0;
/// Pause nach jeder interaktiven Edit-Aenderung.
pub const PAUSE_AFTER_INTERACTION_MS: u64 = 250;
/// Bildzeit bei 60 Hz (Budget-Formel).
pub const FRAME_MS: f64 = 16.7;
/// Reserve fuer eframe und Treiber (Budget-Formel).
pub const RESERVE_MS: f64 = 2.0;
/// Hoechstens so lange wartet `submit_background` nach dem Submit auf die
/// GPU.
pub const BG_SUBMIT_TIMEOUT: Duration = Duration::from_secs(5);

/// Nach `BG_SUBMIT_TIMEOUT` wartet der Scheduler noch so lange auf die
/// Einreichung, bevor er den Platz „in Arbeit“ freigibt (Review r1 GPU-5 a).
pub const BG_SUBMIT_NACHLAUF: Duration = Duration::from_secs(60);
/// Laengstes einzelnes `device.poll(Wait)` (Review r2 GPU-1): wgpu haelt
/// waehrend des Wartens eine Lesesperre, die `SurfaceTexture::present` und
/// `Texture::destroy` auf dem UI-Thread brauchen; in kurzen Scheiben
/// gewartet, kommt der UI-Thread zwischendurch dran.
pub const BG_POLL_SLICE: Duration = Duration::from_millis(50);
/// Laengster Schlaf zwischen zwei Pruefungen des Tors (`Admit::Wait`).
const WAIT_SLICE_MS: u64 = 20;
/// Wartezeit, wenn nur das Budget fehlt (der naechste Editor-Frame
/// aendert `interactive_p95`).
const BUDGET_RETRY_MS: u64 = 16;

/// Uhr des Schedulers in Millisekunden (App: dieselbe Uhr wie die
/// Interaktion; Tests: Fake-Uhr).
pub trait SchedClock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// Monotone Systemuhr ab dem Anlegen.
#[derive(Debug)]
pub struct SystemSchedClock(Instant);

impl SystemSchedClock {
    pub fn new() -> SystemSchedClock {
        SystemSchedClock(Instant::now())
    }
}

impl Default for SystemSchedClock {
    fn default() -> Self {
        Self::new()
    }
}

impl SchedClock for SystemSchedClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// Antwort von `GpuScheduler::admit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    /// Jetzt einreichen.
    Go,
    /// Spaetestens nach so vielen Millisekunden erneut fragen (Pause nach
    /// Interaktion, Vordergrund-Decode, einer in Arbeit, Budget).
    Wait(u64),
    /// Vorhergesagt ueber `MAX_BG_SUBMIT_MS`: der Aufrufer soll die Arbeit
    /// verkleinern (Zielkante senken).
    TooBig,
}

#[derive(Debug)]
struct Zustand {
    interactive_p95: f64,
    last_interaction: Option<u64>,
    pause_enabled: bool,
    foreground_decode: bool,
}

/// Tor fuer Hintergrund-Submits, siehe Modulkommentar. Geteilt per `Arc`
/// zwischen UI-Thread (Interaktion, p95, Vordergrund-Decode) und den
/// Hintergrund-Threads (`submit_background`).
pub struct GpuScheduler {
    clock: Arc<dyn SchedClock>,
    z: Mutex<Zustand>,
    /// Aufrufer, die gerade in `submit_background*` auf das Tor warten
    /// (Testhaken `__waiting`).
    wartend: AtomicUsize,
    /// Platz „in Arbeit“. Gesetzt nur unter der Sperre `z` (`belegen`);
    /// geteilt, damit nach einem Abbruch im Nachlauf der Abschluss-Callback
    /// der Einreichung ihn freigeben kann (Review r2 GPU-1).
    in_flight: Arc<AtomicBool>,
    /// Grenze bis zum Nachlauf in Millisekunden (`BG_SUBMIT_TIMEOUT`,
    /// Testhaken `__set_submit_timeout`).
    submit_timeout_ms: AtomicU64,
}

impl std::fmt::Debug for GpuScheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuScheduler")
            .field("z", &*self.sperre())
            .finish()
    }
}

impl GpuScheduler {
    pub fn new(clock: Arc<dyn SchedClock>) -> Arc<GpuScheduler> {
        Arc::new(GpuScheduler {
            clock,
            z: Mutex::new(Zustand {
                interactive_p95: 0.0,
                last_interaction: None,
                pause_enabled: true,
                foreground_decode: false,
            }),
            wartend: AtomicUsize::new(0),
            in_flight: Arc::new(AtomicBool::new(false)),
            submit_timeout_ms: AtomicU64::new(BG_SUBMIT_TIMEOUT.as_millis() as u64),
        })
    }

    fn sperre(&self) -> MutexGuard<'_, Zustand> {
        self.z.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `max(0, min(4, 16,7 − interactive_p95 − 2))` Millisekunden.
    pub fn budget_ms(&self) -> f64 {
        budget_aus(self.sperre().interactive_p95)
    }

    /// p95 der GPU-Zeit der letzten Editor-Frames (App: 120 Frames, ohne
    /// Editor-Sitzung 0). Nicht endliche oder negative Werte gelten als 0.
    pub fn set_interactive_p95(&self, ms: f64) {
        self.sperre().interactive_p95 = if ms.is_finite() && ms > 0.0 { ms } else { 0.0 };
    }

    /// Interaktive Edit-Aenderung: Hintergrund pausiert
    /// `PAUSE_AFTER_INTERACTION_MS` ab jetzt.
    pub fn on_interaction(&self) {
        let now = self.clock.now_ms();
        self.sperre().last_interaction = Some(now);
    }

    /// Pause nach Interaktion an/aus (Bench G9 misst ohne Pause).
    pub fn set_pause_enabled(&self, on: bool) {
        self.sperre().pause_enabled = on;
    }

    /// Der Editor dekodiert ein Bild (Oeffnen bis `Full`): Hintergrund-
    /// Submits und Hintergrund-Decodes pausieren.
    pub fn set_foreground_decode(&self, on: bool) {
        self.sperre().foreground_decode = on;
    }

    /// Laeuft gerade ein Vordergrund-Decode?
    pub fn foreground_decode(&self) -> bool {
        self.sperre().foreground_decode
    }

    /// Laeuft interaktive Last (Manuel 2026-12-09, 5A)? Editor-Frames
    /// (`interactive_p95` > 0), eine Interaktion in den letzten
    /// `PAUSE_AFTER_INTERACTION_MS` (auch bei abgeschalteter Pause) oder ein
    /// Vordergrund-Decode. Unter Last gemessene Hintergrund-Paesse fliessen
    /// nicht in die Vorhersage; unter Last zu teure Auftraege stellt der
    /// Hintergrund-Renderer zurueck.
    pub fn loaded(&self) -> bool {
        let z = self.sperre();
        if z.foreground_decode || z.interactive_p95 > 0.0 {
            return true;
        }
        z.last_interaction
            .is_some_and(|t| self.clock.now_ms() < t.saturating_add(PAUSE_AFTER_INTERACTION_MS))
    }

    /// Ist ein Hintergrund-Submit in Arbeit?
    pub fn in_flight(&self) -> bool {
        self.in_flight.load(Ordering::SeqCst)
    }

    /// Darf jetzt ein Hintergrund-Submit mit `predicted_ms` laufen?
    pub fn admit(&self, predicted_ms: f64) -> Admit {
        let z = self.sperre();
        self.pruefe(&z, predicted_ms)
    }

    fn pruefe(&self, z: &Zustand, predicted_ms: f64) -> Admit {
        if predicted_ms.is_nan() || predicted_ms > MAX_BG_SUBMIT_MS {
            return Admit::TooBig;
        }
        if let Some(rest) = self.pause_rest(z) {
            return Admit::Wait(rest);
        }
        if self.in_flight.load(Ordering::SeqCst) {
            return Admit::Wait(1);
        }
        if predicted_ms > budget_aus(z.interactive_p95) {
            return Admit::Wait(BUDGET_RETRY_MS);
        }
        Admit::Go
    }

    /// Restzeit der Pause (Vordergrund-Decode oder Interaktion), `None` =
    /// keine Pause.
    fn pause_rest(&self, z: &Zustand) -> Option<u64> {
        if z.foreground_decode {
            return Some(WAIT_SLICE_MS);
        }
        if !z.pause_enabled {
            return None;
        }
        let t = z.last_interaction?;
        let now = self.clock.now_ms();
        let ende = t.saturating_add(PAUSE_AFTER_INTERACTION_MS);
        (now < ende).then(|| ende - now)
    }

    /// Wartet, bis ein Hintergrund-Decode starten darf (kein Vordergrund-
    /// Decode, keine Pause nach Interaktion) oder `stop()` true liefert.
    /// Rueckgabe: `false` bei Abbruch.
    pub fn wait_decode_allowed(&self, stop: &dyn Fn() -> bool) -> bool {
        loop {
            if stop() {
                return false;
            }
            let rest = {
                let z = self.sperre();
                self.pause_rest(&z)
            };
            match rest {
                None => return true,
                Some(ms) => std::thread::sleep(Duration::from_millis(ms.clamp(1, WAIT_SLICE_MS))),
            }
        }
    }

    /// Belegt den Platz „in Arbeit“, wenn das Tor offen ist. Ein Auftrag
    /// ueber `MAX_BG_SUBMIT_MS` (Vorhersage zu klein geschaetzt oder nicht
    /// weiter teilbar) laeuft nur bei vollem Budget wie einer mit genau
    /// `MAX_BG_SUBMIT_MS`.
    fn belegen(&self, predicted_ms: f64) -> Admit {
        let z = self.sperre();
        let p = if predicted_ms.is_finite() {
            predicted_ms.min(MAX_BG_SUBMIT_MS)
        } else {
            MAX_BG_SUBMIT_MS
        };
        let a = self.pruefe(&z, p);
        if a == Admit::Go {
            self.in_flight.store(true, Ordering::SeqCst);
        }
        a
    }

    fn freigeben(&self) {
        self.in_flight.store(false, Ordering::SeqCst);
    }

    /// Nur Tests: Grenze bis zum Nachlauf statt `BG_SUBMIT_TIMEOUT`.
    #[doc(hidden)]
    pub fn __set_submit_timeout(&self, d: Duration) {
        self.submit_timeout_ms.store(
            u64::try_from(d.as_millis()).unwrap_or(u64::MAX),
            Ordering::SeqCst,
        );
    }

    /// Nur Tests: belegt den Platz „in Arbeit“ wie `submit_background`
    /// (Antwort `Go`) bzw. meldet, warum nicht.
    #[doc(hidden)]
    pub fn __acquire(&self, predicted_ms: f64) -> Admit {
        self.belegen(predicted_ms)
    }

    /// Nur Tests: gibt den mit `__acquire` belegten Platz frei.
    #[doc(hidden)]
    pub fn __release(&self) {
        self.freigeben();
    }

    /// Nur Tests: wie viele Aufrufer warten gerade in
    /// `submit_background*` auf das Tor.
    #[doc(hidden)]
    pub fn __waiting(&self) -> usize {
        self.wartend.load(Ordering::SeqCst)
    }

    /// Reicht `cmd` ein, sobald das Tor offen ist (blockiert den
    /// aufrufenden Hintergrund-Thread, nie den UI-Thread), und wartet per
    /// `device.poll(Wait)` auf genau diese Einreichung (hoechstens
    /// `BG_SUBMIT_TIMEOUT`). Rueckgabe: Wandzeit vom Submit bis fertig in
    /// Millisekunden (Messwert fuer die ns/px-Vorhersage). Ohne
    /// Abbruchmoeglichkeit: Hintergrund-Threads, die beendet werden koennen,
    /// nutzen `submit_background_or_stop`.
    pub fn submit_background(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cmd: wgpu::CommandBuffer,
        predicted_ms: f64,
    ) -> Result<f64, GpuError> {
        self.submit_background_or_stop(device, queue, cmd, predicted_ms, &|| false)
    }

    /// Wie `submit_background`, aber das Warten auf das Tor endet, sobald
    /// `stop()` true liefert (Beenden, Geraeteverlust): dann wird `cmd`
    /// nicht eingereicht und `GpuError::Cancelled` kommt zurueck. Sonst
    /// bliebe der Thread bei dauerhaft geschlossenem Tor (Vordergrund-
    /// Decode ohne Ende, Budget 0) haengen und `Drop` des Besitzers mit.
    /// Auch im Nachlauf nach `BG_SUBMIT_TIMEOUT` wird `stop()` je Poll-Scheibe
    /// gefragt (`Cancelled`; der Platz „in Arbeit“ wird frei, sobald die
    /// Einreichung fertig ist, Review r2 GPU-1).
    pub fn submit_background_or_stop(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cmd: wgpu::CommandBuffer,
        predicted_ms: f64,
        stop: &dyn Fn() -> bool,
    ) -> Result<f64, GpuError> {
        self.warte_auf_tor(predicted_ms, stop)?;
        let start = Instant::now();
        let idx = queue.submit([cmd]);
        let timeout = Duration::from_millis(self.submit_timeout_ms.load(Ordering::SeqCst));
        // Bis `timeout` normal warten, danach Nachlauf bis `BG_SUBMIT_NACHLAUF`:
        // die Einreichung laeuft noch, der Platz „in Arbeit“ bleibt belegt,
        // bis sie fertig ist (Review r1 GPU-5 a), sonst liefe der naechste
        // Hintergrund-Submit parallel an. Beides in kurzen Scheiben (Review
        // r2 GPU-1), im Nachlauf mit `stop()` je Scheibe.
        let mut im_nachlauf = false;
        let ergebnis = loop {
            match device.poll(wgpu::PollType::Wait {
                submission_index: Some(idx.clone()),
                timeout: Some(BG_POLL_SLICE),
            }) {
                // Fertig erst im Nachlauf: wie bisher als Zeitueberschreitung.
                Ok(_) if im_nachlauf => break Err(zu_lang()),
                Ok(_) => break Ok(start.elapsed().as_secs_f64() * 1e3),
                Err(wgpu::PollError::Timeout) => {}
                Err(e) => break Err(GpuError::Readback(format!("Warten auf die GPU: {e}"))),
            }
            let vergangen = start.elapsed();
            if vergangen < timeout {
                continue;
            }
            im_nachlauf = true;
            if vergangen >= timeout + BG_SUBMIT_NACHLAUF {
                // Haengender Treiber: Platz nach dem Nachlauf freigeben.
                break Err(zu_lang());
            }
            if stop() {
                // Abbruch im Nachlauf: nicht weiter warten, den Platz gibt
                // der Abschluss der Einreichung frei (naechster Poll eines
                // beliebigen Threads).
                let platz = Arc::clone(&self.in_flight);
                queue.on_submitted_work_done(move || platz.store(false, Ordering::SeqCst));
                return Err(GpuError::Cancelled);
            }
        };
        self.freigeben();
        ergebnis
    }

    /// Wartet, bis `belegen` den Platz „in Arbeit“ vergibt, oder bricht bei
    /// `stop()` mit `GpuError::Cancelled` ab (Platz dann nicht belegt).
    fn warte_auf_tor(&self, predicted_ms: f64, stop: &dyn Fn() -> bool) -> Result<(), GpuError> {
        self.wartend.fetch_add(1, Ordering::SeqCst);
        let ergebnis = loop {
            if stop() {
                break Err(GpuError::Cancelled);
            }
            match self.belegen(predicted_ms) {
                Admit::Go => break Ok(()),
                Admit::Wait(ms) => {
                    std::thread::sleep(Duration::from_millis(ms.clamp(1, WAIT_SLICE_MS)));
                }
                // `belegen` klemmt auf MAX_BG_SUBMIT_MS, TooBig kommt nicht.
                Admit::TooBig => std::thread::sleep(Duration::from_millis(BUDGET_RETRY_MS)),
            }
        };
        self.wartend.fetch_sub(1, Ordering::SeqCst);
        ergebnis
    }
}

fn zu_lang() -> GpuError {
    GpuError::Readback("Hintergrund-Submit nach 5 s nicht fertig".into())
}

/// Budget-Formel (A18).
fn budget_aus(p95: f64) -> f64 {
    (FRAME_MS - p95 - RESERVE_MS).clamp(0.0, MAX_BG_SUBMIT_MS)
}
