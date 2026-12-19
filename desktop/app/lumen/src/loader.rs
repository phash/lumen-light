//! Laden in Stufen (Spec „Ablauf je Bild“, „Bildwechsel“ 3–4, Ruling 2).
//!
//! Der `Loader` besitzt das aktive `StagedOpen`, einen Platz fuer ein
//! abgebrochenes, noch auslaufendes Oeffnen (`draining`) und den langlebigen
//! Thread `lumen-prepare`, der Vorschau und Proxy hochlaedt (bzw. den Proxy
//! aus dem behaltenen Vollbild neu baut). Alles ist nach Generation markiert;
//! Ergebnisse alter Generationen fallen weg, nur Groesse und Fingerabdruck
//! kommen auch fuer alte Generationen durch (Autosave, Task 15).
//!
//! Hoechstens ein aktiver und ein auslaufender Decode: sind beide belegt,
//! wartet die neue Ladung; es zaehlt nur die zuletzt gewuenschte.
//!
//! N5 (Task 9): beim `Full` reiht der Loader selbst den `Noise`-Auftrag
//! (Rauschschaetzung auf dem vollen Decode, `Arc`, keine Kopie) ein.
//!
//! N7 (Task 16, Fix-Runde 2, Ruling A): solange Lupe oder Vergleich offen
//! sind, gibt die ruhende Sitzung ihr `Full` ab (`take_full`). Beim
//! Zurueckwechseln kommt es zurueck (`restore_full`, wenn die Lupe es noch
//! haelt) oder wird im Hintergrund neu dekodiert (`reload_full`, eigener
//! Platz, nur `Full` zaehlt, gleiche Generation, danach wie beim Oeffnen
//! `Noise` und ein wartender Neuaufbau).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use lumen_raw::{
    DecoderRegistry, OpenOptions, RawError, RawMeta, Rgb16Image, SourceFormat, StageEvent,
    StagePoll, StagedOpen, box_downscale, drag_proxy_long_edge, open_staged,
};

use crate::io_worker::Waker;
use crate::render::{
    PrepareJob, PreparedKind, PreparedValue, Preparer, ProxyOutputs, RenderError, denoise_drag_edge,
};

/// Ereignis des Loaders fuer die App.
#[derive(Debug)]
pub enum LoaderEvent<P> {
    /// Eingebettete Vorschau ist dekodiert (das Hochladen folgt als `Prepared`).
    Preview {
        generation: u64,
    },
    /// Proxy ist dekodiert; `size` = Proxy-Groesse.
    Editable {
        generation: u64,
        meta: RawMeta,
        size: [u32; 2],
        /// Quellformat aus `StageEvent::Editable` (N4: Profil-Automatik nur
        /// bei `Some(SourceFormat::Raw(_))`).
        format: Option<SourceFormat>,
        /// Der Proxy selbst, geteilt mit dem Proxy-Auftrag: die Sitzung
        /// behaelt ihn fuer den Neuaufbau nach der Lupe (N7 Ruling 5).
        proxy: Arc<Rgb16Image>,
    },
    /// Vollbild behalten (Neuaufbau moeglich).
    Full {
        generation: u64,
    },
    FileSize {
        generation: u64,
        size: u64,
    },
    Fingerprint {
        generation: u64,
        fingerprint: lumen_sidecar::Fingerprint,
    },
    Failed {
        generation: u64,
        error: RawError,
    },
    /// Worker endete ohne Endereignis (Panik).
    PanicEnd {
        generation: u64,
    },
    /// Der Neu-Decode des Vollbilds (`reload_full`) der aktuellen Generation
    /// brachte kein `Full` (Fehler, `error`, bzw. Ende ohne Ereignis, `None`):
    /// die Sitzung bleibt ohne Vollbild (Abschluss-Review R2 app-data 3).
    RefillFailed {
        generation: u64,
        error: Option<RawError>,
    },
    /// Worker und `lumen-hash` sind zu Ende (auch abgebrochen); danach kommt
    /// fuer diese Generation weder Groesse noch Fingerabdruck (Autosave:
    /// fehlt er, wird nicht geschrieben).
    Finished {
        generation: u64,
    },
    Prepared {
        generation: u64,
        kind: PreparedKind,
        value: P,
    },
    /// Ein Auftrag scheiterte; `kind` = Art des Auftrags (ein gescheiterter
    /// `Noise`-Auftrag ist kein Fehler des Bildes).
    PrepareFailed {
        generation: u64,
        kind: PreparedKind,
        error: RenderError,
    },
}

/// Auftrag an `lumen-prepare`.
enum Auftrag {
    Job(PrepareJob),
    /// Proxy aus dem Vollbild neu bauen (`box_downscale` laeuft hier, nicht
    /// auf dem UI-Thread).
    Neuaufbau {
        generation: u64,
        full: Arc<Rgb16Image>,
        edge: u32,
    },
}

impl Auftrag {
    fn generation(&self) -> u64 {
        match self {
            Auftrag::Job(j) => j.generation(),
            Auftrag::Neuaufbau { generation, .. } => *generation,
        }
    }
}

type Ergebnis<P> = (u64, PreparedKind, Result<P, RenderError>);

/// Ein laufendes Oeffnen.
struct Slot {
    generation: u64,
    open: StagedOpen,
    /// `Full` oder `Failed` gesehen.
    ended: bool,
    /// Abgebrochen (neues Bild gewuenscht): nur noch Groesse und
    /// Fingerabdruck, kein `PanicEnd`.
    cancelled: bool,
}

/// Wartende Ladung.
struct Wunsch {
    path: PathBuf,
    generation: u64,
    proxy_edge: u32,
    /// Ohne mmap oeffnen (Volume `Removable`/`Network`, F7/A43).
    no_mmap: bool,
}

pub struct Loader<P: Send + 'static> {
    registry: Arc<DecoderRegistry>,
    waker: Waker,
    open_tweak: Option<fn(&mut OpenOptions)>,
    active: Option<Slot>,
    draining: Option<Slot>,
    waiting: Option<Wunsch>,
    current: Arc<AtomicU64>,
    prepare_tx: Sender<Auftrag>,
    prepare_rx: Receiver<Ergebnis<P>>,
    full: Option<(u64, Arc<Rgb16Image>)>,
    /// Neu-Decode nur fuer `Full` (`reload_full`).
    refill: Option<Slot>,
    /// Gestartete Neu-Dekodierungen (Testhaken `__reloads`).
    reloads: u64,
    pending_rebuild: Option<(u64, u32)>,
    /// `lumen-prepare`; `Drop` wartet auf sein Ende (der Preparer haelt die
    /// GPU, sie darf nicht erst nach dem Ende von `main` fallen).
    prepare_thread: Option<JoinHandle<()>>,
    /// `OpenOptions::no_mmap` des zuletzt gestarteten Oeffnens (Tests).
    last_no_mmap: Option<bool>,
    /// Testhaken: solange `false`, haelt `poll` Fingerabdruecke (und ein
    /// danach kommendes `Finished`) zurueck (Review r2 APPEDITOR-4: Tor
    /// statt fester Hash-Verzoegerung).
    fp_gate: Option<Arc<std::sync::atomic::AtomicBool>>,
    fp_held: Vec<LoaderEvent<P>>,
}

impl<P: PreparedValue + Send + 'static> Loader<P> {
    /// Startet `lumen-prepare` mit `preparer` (aus `Renderer::preparer`).
    /// `open_tweak` ist ein Testhaken fuer die `OpenOptions`.
    pub fn new(
        preparer: Preparer<P>,
        registry: Arc<DecoderRegistry>,
        waker: Waker,
        open_tweak: Option<fn(&mut OpenOptions)>,
    ) -> Self {
        let (prepare_tx, jobs) = channel::<Auftrag>();
        let (results, prepare_rx) = channel::<Ergebnis<P>>();
        let current = Arc::new(AtomicU64::new(0));
        let aktuell = Arc::clone(&current);
        let wecken = Arc::clone(&waker);
        let gestartet = std::thread::Builder::new()
            .name("lumen-prepare".to_owned())
            .spawn(move || {
                for a in jobs {
                    let generation = a.generation();
                    // Veraltete Auftraege gar nicht erst hochladen.
                    if generation != aktuell.load(Ordering::Acquire) {
                        continue;
                    }
                    let (kind, r) = match a {
                        Auftrag::Job(j) => (j.kind(), preparer(j)),
                        Auftrag::Neuaufbau {
                            generation,
                            full,
                            edge,
                        } => {
                            let proxy = Arc::new(box_downscale(&full, edge));
                            drop(full);
                            let drag_edge = drag_proxy_long_edge(proxy.width.max(proxy.height));
                            let job = PrepareJob::Proxy {
                                generation,
                                proxy,
                                drag_edge,
                                denoise_drag_edge: denoise_drag_edge(drag_edge),
                                outputs: ProxyOutputs::Editor,
                            };
                            (PreparedKind::Proxy, preparer(job))
                        }
                    };
                    if results.send((generation, kind, r)).is_err() {
                        break;
                    }
                    wecken();
                }
            });
        let prepare_thread = match gestartet {
            Ok(h) => Some(h),
            Err(e) => {
                // Ohne Thread kommt nie ein Upload; das meldet jeder Auftrag
                // als Fehler (siehe `prepare`).
                eprintln!("lumen-prepare: {e}");
                None
            }
        };
        Loader {
            registry,
            waker,
            open_tweak,
            active: None,
            draining: None,
            waiting: None,
            current,
            prepare_tx,
            prepare_rx,
            full: None,
            refill: None,
            reloads: 0,
            pending_rebuild: None,
            prepare_thread,
            last_no_mmap: None,
            fp_gate: None,
            fp_held: Vec::new(),
        }
    }

    /// Neues Bild laden. Das bisherige aktive Oeffnen wird abgebrochen und
    /// laeuft aus; sind beide Plaetze belegt, wartet die Ladung (nur die
    /// neueste). `no_mmap`: Datei ohne mmap lesen (`RawSource::open_read`,
    /// Wechseldatentraeger und Netzlaufwerke, F7/A43).
    pub fn request(&mut self, path: PathBuf, generation: u64, proxy_edge: u32, no_mmap: bool) {
        self.current.store(generation, Ordering::Release);
        self.full = None;
        self.refill = None;
        self.pending_rebuild = None;
        if let Some(a) = self.active.as_mut() {
            a.open.cancel();
            a.cancelled = true;
        }
        self.waiting = Some(Wunsch {
            path,
            generation,
            proxy_edge,
            no_mmap,
        });
        self.pump();
    }

    /// `no_mmap` des zuletzt gestarteten Oeffnens (`None` = noch keins).
    pub fn last_no_mmap(&self) -> Option<bool> {
        self.last_no_mmap
    }

    /// `(aktiv, auslaufend)` belegt.
    pub fn busy_slots(&self) -> (bool, bool) {
        (self.active.is_some(), self.draining.is_some())
    }

    /// Generation der wartenden Ladung (beide Plaetze belegt), fuer Tests.
    pub fn waiting_generation(&self) -> Option<u64> {
        self.waiting.as_ref().map(|w| w.generation)
    }

    /// Generation, fuer die gerade geladen wird.
    pub fn generation(&self) -> u64 {
        self.current.load(Ordering::Acquire)
    }

    /// Vollbild der Generation ist da.
    pub fn full_available(&self, generation: u64) -> bool {
        self.full.as_ref().is_some_and(|(g, _)| *g == generation)
    }

    /// Testhaken: Vollbild vergessen (offenes Bild „noch ohne Vollbild“,
    /// Export-Rueckfall N8 Task 9).
    #[doc(hidden)]
    pub fn __forget_full(&mut self) {
        self.full = None;
    }

    /// Vollbild abgeben (Ruling A): `(Generation, Full)`, danach ohne.
    pub fn take_full(&mut self) -> Option<(u64, Arc<Rgb16Image>)> {
        self.full.take()
    }

    /// Abgegebenes Vollbild zurueck (nur fuer die aktuelle Generation);
    /// ein wartender Neuaufbau laeuft dann. `false` = alte Generation.
    pub fn restore_full(&mut self, generation: u64, full: Arc<Rgb16Image>) -> bool {
        if generation != self.generation() {
            return false;
        }
        self.refill = None;
        self.full = Some((generation, full));
        if let Some((g, edge)) = self.pending_rebuild
            && g == generation
        {
            self.rebuild(g, edge);
        }
        true
    }

    /// `Full` der aktuellen Generation im Hintergrund neu dekodieren (ohne
    /// Vorschau, Proxy, Groesse, Fingerabdruck). Nichts, wenn es da ist, ein
    /// Neu-Decode schon laeuft, die Generation alt ist oder das erste
    /// Oeffnen noch laeuft (dessen `Full` kommt ohnehin).
    pub fn reload_full(&mut self, path: PathBuf, generation: u64, no_mmap: bool) {
        if generation != self.generation()
            || self.full.is_some()
            || self.refill.is_some()
            || self
                .active
                .as_ref()
                .is_some_and(|a| a.generation == generation && !a.ended)
        {
            return;
        }
        let mut opts = OpenOptions {
            full: true,
            max_threads: None,
            notify: Some(Arc::clone(&self.waker)),
            fingerprint: false,
            no_mmap,
            ..OpenOptions::default()
        };
        if let Some(t) = self.open_tweak {
            t(&mut opts);
        }
        let open = open_staged(path, opts, Arc::clone(&self.registry));
        self.reloads += 1;
        self.refill = Some(Slot {
            generation,
            open,
            ended: false,
            cancelled: false,
        });
    }

    /// Laeuft ein Neu-Decode (`reload_full`)? (Tests, Diagnose.)
    /// Zahl der gestarteten Neu-Dekodierungen (Veroeffentlichen: hoechstens
    /// ein Versuch je Auftrag).
    pub fn reloads(&self) -> u64 {
        self.reloads
    }

    pub fn refilling(&self) -> bool {
        self.refill.is_some()
    }

    /// Ereignisse des Neu-Decodes: nur `Full` der aktuellen Generation zaehlt.
    /// Kommt keins (Fehler, Ende ohne `Full`), meldet `RefillFailed` es der
    /// App (sonst bliebe die Sitzung still ohne Vollbild, ein Export des
    /// offenen Bildes wartete ewig).
    fn drain_refill(&mut self, out: &mut Vec<LoaderEvent<P>>) {
        let Some(mut slot) = self.refill.take() else {
            return;
        };
        loop {
            match slot.open.poll() {
                StagePoll::Pending => {
                    self.refill = Some(slot);
                    return;
                }
                StagePoll::Finished => {
                    if !slot.ended && slot.generation == self.generation() {
                        out.push(LoaderEvent::RefillFailed {
                            generation: slot.generation,
                            error: None,
                        });
                    }
                    return;
                }
                StagePoll::Event(e @ StageEvent::Full { .. })
                    if slot.generation == self.generation() =>
                {
                    slot.ended = true;
                    self.slot_event(slot.generation, true, e, out);
                }
                StagePoll::Event(StageEvent::Failed(e)) => {
                    eprintln!("lumen: Vollbild neu dekodieren: {e}");
                    if !slot.ended && slot.generation == self.generation() {
                        out.push(LoaderEvent::RefillFailed {
                            generation: slot.generation,
                            error: Some(e),
                        });
                    }
                    slot.ended = true;
                }
                StagePoll::Event(_) => {}
            }
        }
    }

    /// Vollbild der Generation (Export des offenen Bildes, N8).
    pub fn full_image(&self, generation: u64) -> Option<Arc<Rgb16Image>> {
        self.full
            .as_ref()
            .filter(|(g, _)| *g == generation)
            .map(|(_, f)| Arc::clone(f))
    }

    /// Wartender Neuaufbau-Wunsch `(Generation, Kante)` (laeuft bei `Full`).
    pub fn pending_rebuild(&self) -> Option<(u64, u32)> {
        self.pending_rebuild
    }

    /// Proxy mit langer Kante `edge` aus dem Vollbild neu bauen. `false`,
    /// solange `Full` fehlt; der Wunsch bleibt dann stehen und laeuft bei
    /// `Full` (ein spaeterer Wunsch ersetzt ihn).
    pub fn rebuild(&mut self, generation: u64, edge: u32) -> bool {
        if generation != self.generation() {
            return false;
        }
        match &self.full {
            Some((g, full)) if *g == generation => {
                let a = Auftrag::Neuaufbau {
                    generation,
                    full: Arc::clone(full),
                    edge,
                };
                self.pending_rebuild = None;
                let _ = self.prepare_tx.send(a);
                true
            }
            _ => {
                self.pending_rebuild = Some((generation, edge));
                false
            }
        }
    }

    /// Belegt freie Plaetze mit der wartenden Ladung.
    fn pump(&mut self) {
        if self.waiting.is_none() {
            return;
        }
        if self.active.is_some() && self.draining.is_none() {
            self.draining = self.active.take();
        }
        if self.active.is_some() {
            return;
        }
        let Some(w) = self.waiting.take() else {
            return;
        };
        let mut opts = OpenOptions {
            proxy_long_edge: w.proxy_edge.max(1),
            full: true,
            max_threads: None,
            notify: Some(Arc::clone(&self.waker)),
            fingerprint: true,
            no_mmap: w.no_mmap,
            ..OpenOptions::default()
        };
        if let Some(t) = self.open_tweak {
            t(&mut opts);
        }
        self.last_no_mmap = Some(opts.no_mmap);
        let open = open_staged(w.path, opts, Arc::clone(&self.registry));
        self.active = Some(Slot {
            generation: w.generation,
            open,
            ended: false,
            cancelled: false,
        });
    }

    fn prepare(&self, job: PrepareJob, out: &mut Vec<LoaderEvent<P>>) {
        let generation = job.generation();
        let kind = job.kind();
        if self.prepare_tx.send(Auftrag::Job(job)).is_err() {
            out.push(LoaderEvent::PrepareFailed {
                generation,
                kind,
                error: RenderError::gpu("lumen-prepare"),
            });
        }
    }

    /// Ein Ereignis eines Platzes; `live = false` (abgebrochen): nur Groesse
    /// und Fingerabdruck.
    fn slot_event(
        &mut self,
        generation: u64,
        live: bool,
        e: StageEvent,
        out: &mut Vec<LoaderEvent<P>>,
    ) {
        match e {
            StageEvent::FileSize(size) => out.push(LoaderEvent::FileSize { generation, size }),
            StageEvent::Fingerprint(h) => out.push(LoaderEvent::Fingerprint {
                generation,
                fingerprint: lumen_sidecar::Fingerprint(h),
            }),
            _ if !live => {}
            StageEvent::Preview {
                width,
                height,
                rgba,
                ..
            } => {
                out.push(LoaderEvent::Preview { generation });
                self.prepare(
                    PrepareJob::Preview {
                        generation,
                        width,
                        height,
                        rgba,
                    },
                    out,
                );
            }
            StageEvent::Editable {
                proxy,
                meta,
                format,
                ..
            } => {
                let size = [proxy.width, proxy.height];
                let proxy = Arc::new(proxy);
                out.push(LoaderEvent::Editable {
                    generation,
                    meta,
                    size,
                    format,
                    proxy: Arc::clone(&proxy),
                });
                let drag_edge = drag_proxy_long_edge(proxy.width.max(proxy.height));
                self.prepare(
                    PrepareJob::Proxy {
                        generation,
                        proxy,
                        drag_edge,
                        denoise_drag_edge: denoise_drag_edge(drag_edge),
                        outputs: ProxyOutputs::Editor,
                    },
                    out,
                );
            }
            StageEvent::Full { image, .. } => {
                let image = Arc::new(image);
                self.full = Some((generation, Arc::clone(&image)));
                out.push(LoaderEvent::Full { generation });
                // Ruling 3: Rauschmodell aus dem vollen Decode, auf
                // `lumen-prepare` (nie auf dem UI-Thread).
                self.prepare(PrepareJob::Noise { generation, image }, out);
                if let Some((g, edge)) = self.pending_rebuild
                    && g == generation
                {
                    self.rebuild(g, edge);
                }
            }
            StageEvent::Failed(error) => out.push(LoaderEvent::Failed { generation, error }),
        }
    }

    /// Pollt einen Platz bis `Pending`; `true` = beendet (Platz frei).
    fn drain_slot(&mut self, slot: &mut Slot, out: &mut Vec<LoaderEvent<P>>) -> bool {
        loop {
            match slot.open.poll() {
                StagePoll::Pending => return false,
                StagePoll::Finished => {
                    if !slot.ended && !slot.cancelled {
                        out.push(LoaderEvent::PanicEnd {
                            generation: slot.generation,
                        });
                    }
                    out.push(LoaderEvent::Finished {
                        generation: slot.generation,
                    });
                    return true;
                }
                StagePoll::Event(e) => {
                    if matches!(e, StageEvent::Full { .. } | StageEvent::Failed(_)) {
                        slot.ended = true;
                    }
                    let live = !slot.cancelled;
                    self.slot_event(slot.generation, live, e, out);
                }
            }
        }
    }

    /// Holt alle Ereignisse ab (Oeffnen und Hochladen).
    pub fn poll(&mut self) -> Vec<LoaderEvent<P>> {
        let mut out = Vec::new();
        if let Some(mut s) = self.draining.take()
            && !self.drain_slot(&mut s, &mut out)
        {
            self.draining = Some(s);
        }
        if let Some(mut s) = self.active.take()
            && !self.drain_slot(&mut s, &mut out)
        {
            self.active = Some(s);
        }
        self.drain_refill(&mut out);
        self.pump();
        // Ein gerade gestartetes Oeffnen kann schon etwas haben.
        if let Some(mut s) = self.active.take()
            && !self.drain_slot(&mut s, &mut out)
        {
            self.active = Some(s);
        }
        let aktuell = self.generation();
        while let Ok((generation, kind, r)) = self.prepare_rx.try_recv() {
            if generation != aktuell {
                continue;
            }
            out.push(match r {
                Ok(value) => LoaderEvent::Prepared {
                    generation,
                    kind,
                    value,
                },
                Err(error) => LoaderEvent::PrepareFailed {
                    generation,
                    kind,
                    error,
                },
            });
        }
        self.gate_fingerprints(out)
    }

    /// Testhaken: Fingerabdruecke erst nach `gate = true` ausliefern.
    #[doc(hidden)]
    pub fn __set_fingerprint_gate(&mut self, gate: Arc<std::sync::atomic::AtomicBool>) {
        self.fp_gate = Some(gate);
    }

    fn gate_fingerprints(&mut self, out: Vec<LoaderEvent<P>>) -> Vec<LoaderEvent<P>> {
        let Some(gate) = &self.fp_gate else {
            return out;
        };
        if gate.load(Ordering::Acquire) {
            let mut alle = std::mem::take(&mut self.fp_held);
            alle.extend(out);
            return alle;
        }
        let mut rest = Vec::with_capacity(out.len());
        for e in out {
            let halten = matches!(e, LoaderEvent::Fingerprint { .. })
                || (matches!(e, LoaderEvent::Finished { .. }) && !self.fp_held.is_empty());
            if halten {
                self.fp_held.push(e);
            } else {
                rest.push(e);
            }
        }
        rest
    }
}

impl<P: Send + 'static> Drop for Loader<P> {
    /// Schliesst den Auftragskanal und wartet, bis `lumen-prepare` endet und
    /// seinen Preparer (samt GPU) fallen laesst. Sonst zerstoert der Thread
    /// das Geraet womoeglich, waehrend `exit()` schon die atexit-Handler des
    /// Treibers laufen laesst (Mesa anv: Heap-Fehler beim Beenden, Task 21).
    fn drop(&mut self) {
        let (leer, _) = channel();
        drop(std::mem::replace(&mut self.prepare_tx, leer));
        if let Some(h) = self.prepare_thread.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    use super::*;
    use crate::render::FakePrepared;

    /// Setzt beim Fallenlassen (nach einer Pause) die Marke.
    struct Spaet(Arc<AtomicBool>);

    impl Drop for Spaet {
        fn drop(&mut self) {
            std::thread::sleep(Duration::from_millis(200));
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn drop_wartet_auf_prepare_thread() {
        // Der Preparer haelt die GPU; faellt sie erst nach dem Ende von
        // main auf `lumen-prepare`, laeuft Mesa in seine atexit-Handler.
        let weg = Arc::new(AtomicBool::new(false));
        let halter = Spaet(Arc::clone(&weg));
        let preparer: Preparer<FakePrepared> = Arc::new(move |_job| {
            let _ = &halter;
            Err(RenderError::new("nie"))
        });
        let loader = Loader::new(
            preparer,
            Arc::new(DecoderRegistry::with_builtin()),
            Arc::new(|| {}),
            None,
        );
        drop(loader);
        assert!(
            weg.load(Ordering::SeqCst),
            "lumen-prepare lief nach dem Drop des Loaders weiter"
        );
    }
}
