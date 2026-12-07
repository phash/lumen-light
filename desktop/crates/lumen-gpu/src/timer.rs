//! GPU-Zeit des Kern-Passes per Zeitstempel-Abfrage, `core_p95`.
//!
//! Ein Ring aus 3 Plaetzen (Query-Set mit 2 Zeitstempeln, Resolve- und
//! abbildbarer Puffer). `Developer::render_timed` nimmt den naechsten freien
//! Platz, schreibt Anfang und Ende des Develop-Passes, loest im selben Submit
//! auf und startet `map_async`. Sind alle Plaetze unterwegs, laeuft der Frame
//! ungemessen; es wird nie gewartet. Die App ruft `poll_results` einmal pro
//! Frame nach `device.poll(Poll)` auf (Plugin-Spec: asynchron aus einem Ring).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use crate::device::Gpu;

/// Anzahl Frames, ueber die `core_p95` gebildet wird.
pub const CORE_WINDOW: usize = 30;

/// Plaetze im Ring (in Arbeit befindliche Messungen).
const RING: usize = 3;

/// Zwei Zeitstempel zu je `wgpu::QUERY_SIZE` (8) Bytes.
const PAAR_BYTES: u64 = 2 * wgpu::QUERY_SIZE as u64;

/// p95 nach naechstem Rang: sortieren, Rang `ceil(0.95 n)` (1-basiert).
///
/// `None` fuer eine leere Liste. Rang ganzzahlig gerechnet, damit
/// `0.95 * 20` nicht an der Gleitkommadarstellung haengt.
pub fn p95_nearest_rank(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let rang = (95 * v.len()).div_ceil(100).max(1);
    Some(v[rang - 1])
}

/// Die letzten `CORE_WINDOW` Messwerte in Millisekunden.
#[derive(Clone, Debug, Default)]
pub struct CoreWindow {
    werte: VecDeque<f64>,
}

impl CoreWindow {
    pub fn new() -> CoreWindow {
        CoreWindow {
            werte: VecDeque::with_capacity(CORE_WINDOW),
        }
    }

    /// Nimmt einen Wert auf; der aelteste faellt nach 30 Werten heraus.
    /// Nicht endliche oder negative Werte werden ignoriert.
    pub fn record(&mut self, ms: f64) {
        if !ms.is_finite() || ms < 0.0 {
            return;
        }
        if self.werte.len() == CORE_WINDOW {
            self.werte.pop_front();
        }
        self.werte.push_back(ms);
    }

    /// `None`, bis 30 Werte da sind; dann p95 nach naechstem Rang.
    pub fn core_p95(&self) -> Option<f64> {
        if self.werte.len() < CORE_WINDOW {
            return None;
        }
        let werte: Vec<f64> = self.werte.iter().copied().collect();
        p95_nearest_rank(&werte)
    }

    /// `None`, bis 30 Werte da sind; dann der Median (Mittel der beiden
    /// mittleren Werte). Nur Diagnose (Bench `denoise_pass_*`, N5 Task 8).
    pub fn p50(&self) -> Option<f64> {
        if self.werte.len() < CORE_WINDOW {
            return None;
        }
        let mut v: Vec<f64> = self.werte.iter().copied().collect();
        v.sort_by(f64::total_cmp);
        let i = v.len() / 2;
        Some(if v.len().is_multiple_of(2) {
            (v[i - 1] + v[i]) / 2.0
        } else {
            v[i]
        })
    }

    /// Leert das Fenster (Stufe an/aus, Proxygroesse oder DPR geaendert).
    pub fn invalidate(&mut self) {
        self.werte.clear();
    }

    pub fn len(&self) -> usize {
        self.werte.len()
    }

    pub fn is_empty(&self) -> bool {
        self.werte.is_empty()
    }
}

/// Zustand eines Ringplatzes.
enum Platz {
    /// Frei, Puffer nicht abgebildet.
    Frei,
    /// Abgeschickt, `map_async` wartet auf einen Poll.
    Offen,
    /// Map-Callback ist gekommen; noch nicht ausgewertet.
    Fertig(Result<(), wgpu::BufferAsyncError>),
}

struct Slot {
    query_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    zustand: Arc<Mutex<Platz>>,
    /// `GpuTimer::generation` beim Abschicken; aeltere werden verworfen.
    generation: u64,
    /// Laufende Nummer beim Abschicken (Auswertung in Submit-Reihenfolge).
    seq: u64,
}

/// Misst die GPU-Zeit des Develop-Passes, siehe Modulkommentar.
pub struct GpuTimer {
    slots: Vec<Slot>,
    fenster: CoreWindow,
    /// Nanosekunden pro Zeitstempel-Tick (`Queue::get_timestamp_period`).
    periode_ns: f64,
    generation: u64,
    seq: u64,
    /// Werte seit dem letzten `drain_recorded` (N6: Fenster `interactive_p95`
    /// des GPU-Schedulers, 120 Frames), hoechstens `NEU_MAX`.
    neu: Vec<f64>,
}

/// Hoechstens so viele ungelesene Werte haelt `GpuTimer::neu`.
const NEU_MAX: usize = 240;

impl GpuTimer {
    /// `None`, wenn das Geraet ohne `TIMESTAMP_QUERY` angelegt wurde.
    pub fn new(gpu: &Gpu) -> Option<GpuTimer> {
        if !gpu
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return None;
        }
        let device = &gpu.device;
        let slots = (0..RING)
            .map(|i| Slot {
                query_set: device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some(&format!("timer-queries-{i}")),
                    ty: wgpu::QueryType::Timestamp,
                    count: 2,
                }),
                resolve: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&format!("timer-resolve-{i}")),
                    size: PAAR_BYTES,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                readback: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&format!("timer-readback-{i}")),
                    size: PAAR_BYTES,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                zustand: Arc::new(Mutex::new(Platz::Frei)),
                generation: 0,
                seq: 0,
            })
            .collect();
        Some(GpuTimer {
            slots,
            fenster: CoreWindow::new(),
            periode_ns: f64::from(gpu.queue.get_timestamp_period()),
            generation: 0,
            seq: 0,
            neu: Vec::new(),
        })
    }

    /// Gibt die seit dem letzten Aufruf aufgenommenen Messwerte (ms) zurueck
    /// und vergisst sie (N6: `interactive_p95` ueber 120 Frames).
    pub fn drain_recorded(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.neu)
    }

    fn merke(&mut self, ms: f64) {
        if self.neu.len() >= NEU_MAX {
            self.neu.remove(0);
        }
        self.neu.push(ms);
    }

    /// Nimmt einen Messwert in Millisekunden ins Fenster auf.
    pub fn record(&mut self, ms: f64) {
        self.fenster.record(ms);
    }

    /// `None`, bis 30 Werte da sind; p95 nach naechstem Rang ueber die letzten 30.
    pub fn core_p95(&self) -> Option<f64> {
        self.fenster.core_p95()
    }

    /// Median der letzten 30 Werte (`CoreWindow::p50`), nur Diagnose.
    pub fn p50(&self) -> Option<f64> {
        self.fenster.p50()
    }

    /// Leert das Fenster und verwirft Messungen, die noch unterwegs sind.
    pub fn invalidate(&mut self) {
        self.fenster.invalidate();
        self.generation += 1;
    }

    /// Nicht blockierend: wertet jeden abgebildeten Platz aus, nimmt die
    /// Zeit ins Fenster auf und gibt den Platz frei. Rueckgabe: Anzahl
    /// aufgenommener Werte.
    pub fn poll_results(&mut self) -> usize {
        let mut fertig: Vec<(u64, usize, bool)> = Vec::new();
        for (i, s) in self.slots.iter().enumerate() {
            let z = s.zustand.lock().unwrap_or_else(PoisonError::into_inner);
            if let Platz::Fertig(r) = &*z {
                fertig.push((s.seq, i, r.is_ok()));
            }
        }
        fertig.sort_unstable();
        let mut aufgenommen = 0;
        for (_, i, ok) in fertig {
            let ms = if ok { self.lies(i) } else { None };
            let slot = &self.slots[i];
            *slot.zustand.lock().unwrap_or_else(PoisonError::into_inner) = Platz::Frei;
            if let Some(ms) = ms
                && slot.generation == self.generation
            {
                self.fenster.record(ms);
                self.merke(ms);
                aufgenommen += 1;
            }
        }
        aufgenommen
    }

    /// Liest das Zeitstempelpaar eines abgebildeten Platzes und gibt den
    /// Puffer frei. `None`, wenn Ende nicht nach Anfang liegt (Treiber
    /// schrieb nichts oder der Zaehler sprang).
    fn lies(&self, i: usize) -> Option<f64> {
        let slot = &self.slots[i];
        let ms = {
            let daten = slot.readback.slice(..).get_mapped_range().ok()?;
            let ticks: Vec<u64> = bytemuck::pod_collect_to_vec(&daten);
            match ticks.as_slice() {
                [anfang, ende] if ende > anfang => {
                    Some((ende - anfang) as f64 * self.periode_ns / 1e6)
                }
                _ => None,
            }
        };
        slot.readback.unmap();
        ms
    }

    /// Index des naechsten freien Platzes, `None`, wenn alle unterwegs sind.
    pub(crate) fn freier_platz(&self) -> Option<usize> {
        self.slots.iter().position(|s| {
            matches!(
                *s.zustand.lock().unwrap_or_else(PoisonError::into_inner),
                Platz::Frei
            )
        })
    }

    /// Zeitstempel-Schreibstellen des Platzes `i` fuer den Render-Pass.
    pub(crate) fn timestamp_writes(&self, i: usize) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites {
            query_set: &self.slots[i].query_set,
            beginning_of_pass_write_index: Some(0),
            end_of_pass_write_index: Some(1),
        }
    }

    /// Haengt Aufloesen und Kopie des Platzes `i` an den Encoder.
    pub(crate) fn resolve(&self, i: usize, encoder: &mut wgpu::CommandEncoder) {
        let s = &self.slots[i];
        encoder.resolve_query_set(&s.query_set, 0..2, &s.resolve, 0);
        encoder.copy_buffer_to_buffer(&s.resolve, 0, &s.readback, 0, PAAR_BYTES);
    }

    /// Nach dem Submit: Platz `i` als unterwegs markieren, `map_async` starten.
    pub(crate) fn submitted(&mut self, i: usize) {
        self.seq += 1;
        let (generation, seq) = (self.generation, self.seq);
        let s = &mut self.slots[i];
        s.generation = generation;
        s.seq = seq;
        *s.zustand.lock().unwrap_or_else(PoisonError::into_inner) = Platz::Offen;
        let slot = Arc::clone(&s.zustand);
        s.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Platz::Fertig(r);
            });
    }
}
