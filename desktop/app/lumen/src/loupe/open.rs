//! Decode der Lupe (N7 Ruling 4): Thread `lumen-loupe-open` oeffnet die Bilder
//! des Fensters {aktuell, Nachbar in Blaetterrichtung, anderer} mit
//! `open_staged` (ein Decode zugleich, in dieser Reihenfolge) und meldet
//! Vorschau, Proxy, Vollbild oder Fehler je Bild und Generation (Task 5).
//!
//! Regeln des Threads: ein fertig dekodiertes Bild wird nicht erneut
//! dekodiert, solange es im Fenster bleibt; ein Bild, das das Fenster
//! verlaesst, wird abgebrochen und vergessen; ein laufender Nachbar-Decode
//! weicht, wenn das aktuelle Bild noch nicht dekodiert ist (er beginnt
//! spaeter von vorn). `cancel(id)` bricht ab, nimmt das Bild aus dem Fenster
//! und vergisst es (erst ein folgendes `request` dekodiert es erneut); fertig
//! heisst je ID und Pfad (umbenannte Datei = neuer Decode).
//!
//! `provide` (Fix-Runde 1 Task 16): ein schon dekodiertes `Full` (Bild der
//! ruhenden Editor-Sitzung) ersetzt den Decode dieses Bildes; der Thread
//! verkleinert es wie `open_staged` auf den Proxy und meldet `Editable` und
//! `Full` (dasselbe `Arc`) ohne Datei zu lesen. Laeuft der Decode des Bildes
//! schon, bricht `provide` ihn ab (nach gemeldetem Proxy kommt nur noch
//! `Full`); ein fertig dekodiertes Bild nimmt nichts an.
//!
//! Die App spricht nur ueber `LoupeOpenPort` (echt `LoupeOpener`, in Tests
//! `FakeLoupeOpen`).

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use lumen_core::library::loupe::NavDir;
use lumen_raw::{
    DecoderRegistry, OpenOptions, RawMeta, Rgb16Image, StageEvent, StagePoll, StagedOpen,
    open_staged,
};

use crate::io_worker::Waker;
use crate::strings;

/// Eintrag des Fensters: Katalog-ID, Pfad, ohne mmap lesen (Volume
/// `Removable`/`Network`, N6 A43).
pub type WindowEntry = (i64, PathBuf, bool);

/// Ergebnis eines Decodes.
#[derive(Debug, Clone)]
pub enum LoupeOpenEvent {
    /// Eingebettete Vorschau (RGBA8, sRGB).
    Preview {
        id: i64,
        generation: u64,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    /// Proxy dekodiert.
    Editable {
        id: i64,
        generation: u64,
        proxy: Arc<Rgb16Image>,
        meta: RawMeta,
    },
    /// Voller Decode.
    Full {
        id: i64,
        generation: u64,
        full: Arc<Rgb16Image>,
    },
    /// Nicht lesbar; `err` = Detail aus `lumen-raw`.
    Failed {
        id: i64,
        generation: u64,
        err: String,
    },
}

impl LoupeOpenEvent {
    pub fn id(&self) -> i64 {
        match self {
            LoupeOpenEvent::Preview { id, .. }
            | LoupeOpenEvent::Editable { id, .. }
            | LoupeOpenEvent::Full { id, .. }
            | LoupeOpenEvent::Failed { id, .. } => *id,
        }
    }

    pub fn generation(&self) -> u64 {
        match self {
            LoupeOpenEvent::Preview { generation, .. }
            | LoupeOpenEvent::Editable { generation, .. }
            | LoupeOpenEvent::Full { generation, .. }
            | LoupeOpenEvent::Failed { generation, .. } => *generation,
        }
    }
}

/// Naht zwischen App und Decode der Lupe.
pub trait LoupeOpenPort {
    /// Fenster {aktuell, naechster, voriger} fuer `generation`; Bilder, die
    /// das Fenster verlassen, werden abgebrochen.
    fn request(&self, window: [Option<WindowEntry>; 3], dir: NavDir, generation: u64);
    /// Decode dieses Bildes abbrechen.
    fn cancel(&self, id: i64);
    /// Fertige Ereignisse abholen (nur `logic()`).
    fn poll(&self) -> Vec<LoupeOpenEvent>;
    /// Lange Kante des Proxys (wie der Editor, `proxy_long_edge`).
    fn set_proxy_edge(&self, _edge: u32) {}
    /// Schon dekodiertes Vollbild fuer `id` unter `path`: ersetzt den
    /// naechsten Decode dieses Bildes, solange es im Fenster bleibt (ein
    /// spaeteres `request` ohne das Bild vergisst es).
    fn provide(&self, id: i64, path: PathBuf, full: Arc<Rgb16Image>, meta: RawMeta);
}

enum Cmd {
    Request {
        window: [Option<WindowEntry>; 3],
        generation: u64,
    },
    Cancel(i64),
    Provide {
        id: i64,
        path: PathBuf,
        full: Arc<Rgb16Image>,
        meta: Box<RawMeta>,
    },
    /// Ein Decode meldet ein Ereignis.
    Wake,
    /// Thread beenden (der Weckruf haelt selbst einen Sender).
    Stop,
}

/// Laufender Decode des Threads.
struct Laufend {
    id: i64,
    path: PathBuf,
    generation: u64,
    open: StagedOpen,
    /// `Editable` bzw. `Full` schon gemeldet (`provide` waehrend des
    /// Decodes, Abschluss-Review R1).
    editable: bool,
    full: bool,
}

/// Echter Decode auf `lumen-loupe-open`.
pub struct LoupeOpener {
    tx: Option<Sender<Cmd>>,
    rx: Receiver<LoupeOpenEvent>,
    edge: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl LoupeOpener {
    /// Startet den Thread; `waker` weckt die App nach jedem Ereignis.
    pub fn spawn(registry: Arc<DecoderRegistry>, waker: Waker) -> LoupeOpener {
        let (tx, cmds) = channel::<Cmd>();
        let (events, rx) = channel::<LoupeOpenEvent>();
        let edge = Arc::new(AtomicU32::new(lumen_raw::PROXY_MAX_LONG_EDGE));
        let kante = Arc::clone(&edge);
        let wecker_tx = Mutex::new(tx.clone());
        let notify: lumen_raw::Notify = Arc::new(move || {
            let _ = wecker_tx
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .send(Cmd::Wake);
        });
        let thread = std::thread::Builder::new()
            .name("lumen-loupe-open".to_owned())
            .spawn(move || {
                let mut laufend: Option<Laufend> = None;
                // Fenster und schon fertig dekodierte Bilder darin.
                let mut fenster: [Option<WindowEntry>; 3] = [None, None, None];
                let mut fenster_gen = 0u64;
                // Schluessel ID + Pfad: eine umbenannte Datei wird neu dekodiert.
                let mut dekodiert: HashSet<(i64, PathBuf)> = HashSet::new();
                // Bereitgestellte Vollbilder (`provide`), Schluessel wie oben.
                let mut bereit: HashMap<(i64, PathBuf), (Arc<Rgb16Image>, Box<RawMeta>)> =
                    HashMap::new();
                // Ein Decode endete: das naechste Bild ohne Warten starten.
                let mut sofort = false;
                // Eine Panik (Verkleinern, Fensterlogik) beendet den Thread
                // nicht: jedes noch nicht fertige Fensterbild bekommt `Failed`
                // (sonst wartete die Lupe ewig) und gilt als erledigt, danach
                // laeuft die Schleife weiter (Abschluss-Review R1).
                loop {
                    let ende = catch_unwind(AssertUnwindSafe(|| {
                        loop {
                            // Ohne Decode warten bis zum naechsten Befehl, sonst
                            // hoechstens kurz (Weckruf kommt ueber `notify`).
                            let c = if std::mem::take(&mut sofort) {
                                cmds.try_recv().ok()
                            } else if laufend.is_some() {
                                match cmds.recv_timeout(Duration::from_millis(50)) {
                                    Ok(c) => Some(c),
                                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                                    Err(_) => return,
                                }
                            } else {
                                match cmds.recv() {
                                    Ok(c) => Some(c),
                                    Err(_) => return,
                                }
                            };
                            // Alle anstehenden Befehle vor dem naechsten Start
                            // (Schliessen schickt drei `cancel` hintereinander).
                            let mut c = c;
                            loop {
                                match c {
                                    Some(Cmd::Request { window, generation }) => {
                                        let drin = |f: &(i64, PathBuf)| {
                                            window
                                                .iter()
                                                .flatten()
                                                .any(|e| e.0 == f.0 && e.1 == f.1)
                                        };
                                        dekodiert.retain(drin);
                                        bereit.retain(|k, _| drin(k));
                                        // Laufender Decode: weiter, wenn er im Fenster
                                        // bleibt und nicht dem ungelesenen aktuellen
                                        // Bild im Weg steht; sonst abbrechen.
                                        if let Some(l) = laufend.as_mut() {
                                            let gleich = window
                                                .iter()
                                                .flatten()
                                                .any(|e| e.0 == l.id && e.1 == l.path);
                                            let weicht = window[0].as_ref().is_some_and(|a| {
                                                a.0 != l.id
                                                    && !dekodiert.contains(&(a.0, a.1.clone()))
                                            });
                                            if gleich && !weicht {
                                                l.generation = generation;
                                            } else {
                                                laufend = None;
                                            }
                                        }
                                        fenster = window;
                                        fenster_gen = generation;
                                    }
                                    Some(Cmd::Cancel(id)) => {
                                        // Abbrechen und vergessen: auch aus dem Fenster,
                                        // sonst startete der Decode gleich wieder.
                                        if laufend.as_ref().is_some_and(|l| l.id == id) {
                                            laufend = None;
                                        }
                                        dekodiert.retain(|f| f.0 != id);
                                        bereit.retain(|k, _| k.0 != id);
                                        for e in &mut fenster {
                                            if e.as_ref().is_some_and(|e| e.0 == id) {
                                                *e = None;
                                            }
                                        }
                                    }
                                    Some(Cmd::Provide {
                                        id,
                                        path,
                                        full,
                                        meta,
                                    }) => {
                                        // Laeuft gerade der Decode dieses Bildes,
                                        // ersetzt das Vollbild ihn (kein zweiter
                                        // Decode parallel zum Loader, Abschluss-Review
                                        // R1); ein schon fertiges Bild nimmt nichts.
                                        let key = (id, path);
                                        let laeuft = laufend
                                            .as_ref()
                                            .filter(|l| l.id == key.0 && l.path == key.1)
                                            .map(|l| (l.editable, l.full, l.generation));
                                        match laeuft {
                                            _ if dekodiert.contains(&key) => {}
                                            Some((_, true, _)) => {}
                                            Some((true, false, generation)) => {
                                                // Proxy schon gemeldet: nur `Full`.
                                                laufend = None;
                                                let ev = LoupeOpenEvent::Full {
                                                    id: key.0,
                                                    generation,
                                                    full,
                                                };
                                                if events.send(ev).is_err() {
                                                    return;
                                                }
                                                waker();
                                                dekodiert.insert(key);
                                                sofort = true;
                                            }
                                            Some((false, false, _)) => {
                                                laufend = None;
                                                bereit.insert(key, (full, meta));
                                            }
                                            None => {
                                                bereit.insert(key, (full, meta));
                                            }
                                        }
                                    }
                                    Some(Cmd::Stop) => return,
                                    Some(Cmd::Wake) | None => {}
                                }
                                match cmds.try_recv() {
                                    Ok(n) => c = Some(n),
                                    Err(_) => break,
                                }
                            }
                            // Bereitgestelltes Vollbild statt Decode (Fenster-
                            // reihenfolge wie beim Decode).
                            if laufend.is_none()
                                && let Some((id, path, _)) = fenster
                                    .iter()
                                    .flatten()
                                    .find(|e| !dekodiert.contains(&(e.0, e.1.clone())))
                                    .cloned()
                                && let Some((full, meta)) = bereit.remove(&(id, path.clone()))
                            {
                                let kante = kante.load(Ordering::Relaxed).max(1);
                                let proxy = Arc::new(lumen_raw::box_downscale(&full, kante));
                                for ev in [
                                    LoupeOpenEvent::Editable {
                                        id,
                                        generation: fenster_gen,
                                        proxy,
                                        meta: *meta,
                                    },
                                    LoupeOpenEvent::Full {
                                        id,
                                        generation: fenster_gen,
                                        full,
                                    },
                                ] {
                                    if events.send(ev).is_err() {
                                        return;
                                    }
                                }
                                waker();
                                dekodiert.insert((id, path));
                                sofort = true;
                                continue;
                            }
                            if laufend.is_none()
                                && let Some((id, path, no_mmap)) = fenster
                                    .iter()
                                    .flatten()
                                    .find(|e| !dekodiert.contains(&(e.0, e.1.clone())))
                                    .cloned()
                            {
                                let opts = OpenOptions {
                                    proxy_long_edge: kante.load(Ordering::Relaxed).max(1),
                                    full: true,
                                    max_threads: None,
                                    notify: Some(Arc::clone(&notify)),
                                    fingerprint: false,
                                    no_mmap,
                                    ..OpenOptions::default()
                                };
                                let open = open_staged(path.clone(), opts, Arc::clone(&registry));
                                laufend = Some(Laufend {
                                    id,
                                    path,
                                    generation: fenster_gen,
                                    open,
                                    editable: false,
                                    full: false,
                                });
                            }
                            let mut fertig = false;
                            if let Some(l) = laufend.as_mut() {
                                loop {
                                    match l.open.poll() {
                                        StagePoll::Pending => break,
                                        StagePoll::Finished => {
                                            fertig = true;
                                            break;
                                        }
                                        StagePoll::Event(e) => {
                                            if let Some(ev) = umsetzen(l.id, l.generation, e) {
                                                match &ev {
                                                    LoupeOpenEvent::Editable { .. } => {
                                                        l.editable = true
                                                    }
                                                    LoupeOpenEvent::Full { .. } => l.full = true,
                                                    _ => {}
                                                }
                                                if events.send(ev).is_err() {
                                                    return;
                                                }
                                                waker();
                                            }
                                        }
                                    }
                                }
                            }
                            if fertig {
                                if let Some(l) = laufend.take() {
                                    dekodiert.insert((l.id, l.path));
                                }
                                sofort = true;
                            }
                        }
                    }));
                    if ende.is_ok() {
                        return;
                    }
                    laufend = None;
                    sofort = true;
                    for (id, path, _) in fenster.iter().flatten() {
                        if dekodiert.insert((*id, path.clone())) {
                            let ev = LoupeOpenEvent::Failed {
                                id: *id,
                                generation: fenster_gen,
                                err: strings::ERR_WORKER_PANIC.to_owned(),
                            };
                            if events.send(ev).is_err() {
                                return;
                            }
                        }
                    }
                    waker();
                }
            });
        let thread = match thread {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("lumen-loupe-open: {e}");
                None
            }
        };
        LoupeOpener {
            tx: Some(tx),
            rx,
            edge,
            thread,
        }
    }
}

/// `StageEvent` als Ereignis der Lupe; Groesse und Fingerabdruck braucht sie
/// nicht.
fn umsetzen(id: i64, generation: u64, e: StageEvent) -> Option<LoupeOpenEvent> {
    Some(match e {
        StageEvent::Preview {
            width,
            height,
            rgba,
            ..
        } => LoupeOpenEvent::Preview {
            id,
            generation,
            width,
            height,
            rgba,
        },
        StageEvent::Editable { proxy, meta, .. } => LoupeOpenEvent::Editable {
            id,
            generation,
            proxy: Arc::new(proxy),
            meta,
        },
        StageEvent::Full { image, .. } => LoupeOpenEvent::Full {
            id,
            generation,
            full: Arc::new(image),
        },
        StageEvent::Failed(err) => LoupeOpenEvent::Failed {
            id,
            generation,
            err: err.to_string(),
        },
        StageEvent::FileSize(_) | StageEvent::Fingerprint(_) => return None,
    })
}

impl LoupeOpenPort for LoupeOpener {
    fn request(&self, window: [Option<WindowEntry>; 3], _dir: NavDir, generation: u64) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Request { window, generation });
        }
    }

    fn cancel(&self, id: i64) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Cancel(id));
        }
    }

    fn poll(&self) -> Vec<LoupeOpenEvent> {
        self.rx.try_iter().collect()
    }

    fn set_proxy_edge(&self, edge: u32) {
        self.edge.store(edge, Ordering::Relaxed);
    }

    fn provide(&self, id: i64, path: PathBuf, full: Arc<Rgb16Image>, meta: RawMeta) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Provide {
                id,
                path,
                full,
                meta: Box::new(meta),
            });
        }
    }
}

impl Drop for LoupeOpener {
    fn drop(&mut self) {
        // Ein laufender Decode wird beim Drop seines `StagedOpen`
        // abgebrochen.
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Cmd::Stop);
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

/// Aufgezeichneter Aufruf der Attrappe.
#[derive(Debug, Clone, PartialEq)]
pub enum FakeOpenCall {
    Request {
        window: [Option<WindowEntry>; 3],
        dir: NavDir,
        generation: u64,
    },
    Cancel(i64),
}

#[derive(Default)]
struct FakeZustand {
    calls: Vec<FakeOpenCall>,
    events: Vec<LoupeOpenEvent>,
    provided: Vec<(i64, PathBuf, Arc<Rgb16Image>)>,
}

/// Attrappe fuer kittest-Tests: zeichnet Auftraege auf, Ereignisse legt der
/// Test mit `push` hinein.
#[derive(Clone, Default)]
pub struct FakeLoupeOpen(Arc<Mutex<FakeZustand>>);

impl FakeLoupeOpen {
    fn z(&self) -> std::sync::MutexGuard<'_, FakeZustand> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn calls(&self) -> Vec<FakeOpenCall> {
        self.z().calls.clone()
    }

    /// Gemeldete, von der App noch nicht abgeholte Ereignisse.
    pub fn pending(&self) -> usize {
        self.z().events.len()
    }

    /// Alle `request`-Auftraege (Fenster, Generation).
    pub fn requests(&self) -> Vec<([Option<WindowEntry>; 3], u64)> {
        self.z()
            .calls
            .iter()
            .filter_map(|c| match c {
                FakeOpenCall::Request {
                    window, generation, ..
                } => Some((window.clone(), *generation)),
                FakeOpenCall::Cancel(_) => None,
            })
            .collect()
    }

    /// Generation des letzten Auftrags fuer `id` als aktuelles Bild.
    pub fn generation_of(&self, id: i64) -> Option<u64> {
        self.requests()
            .into_iter()
            .rev()
            .find(|(w, _)| w[0].as_ref().is_some_and(|e| e.0 == id))
            .map(|(_, g)| g)
    }

    /// Generation des letzten Auftrags, der `id` an irgendeiner Stelle des
    /// Fensters enthaelt (Vergleich: beide Bilder im selben Auftrag).
    pub fn generation_in_window(&self, id: i64) -> Option<u64> {
        self.requests()
            .into_iter()
            .rev()
            .find(|(w, _)| w.iter().flatten().any(|e| e.0 == id))
            .map(|(_, g)| g)
    }

    pub fn push(&self, e: LoupeOpenEvent) {
        self.z().events.push(e);
    }

    /// Alle `provide`-Aufrufe (ID, Pfad, Vollbild).
    pub fn provided(&self) -> Vec<(i64, PathBuf, Arc<Rgb16Image>)> {
        self.z().provided.clone()
    }
}

impl LoupeOpenPort for FakeLoupeOpen {
    fn request(&self, window: [Option<WindowEntry>; 3], dir: NavDir, generation: u64) {
        self.z().calls.push(FakeOpenCall::Request {
            window,
            dir,
            generation,
        });
    }

    fn cancel(&self, id: i64) {
        self.z().calls.push(FakeOpenCall::Cancel(id));
    }

    fn poll(&self) -> Vec<LoupeOpenEvent> {
        std::mem::take(&mut self.z().events)
    }

    fn provide(&self, id: i64, path: PathBuf, full: Arc<Rgb16Image>, _meta: RawMeta) {
        self.z().provided.push((id, path, full));
    }
}
