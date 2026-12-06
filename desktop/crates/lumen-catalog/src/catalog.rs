//! `Catalog`: Handle der App auf Schreib- und Lese-Thread. Alle Methoden
//! kehren sofort zurueck; Ergebnisse kommen als `CatalogEvent` ueber `poll()`
//! (nur aus `logic()`), jedes Ereignis weckt die App ueber `Notify`.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lumen_core::edit_state::ImageEditState;
use lumen_core::library::meta::ImageMetaPatch;
use rusqlite::ErrorCode;

use crate::Notify;
use crate::card::{CARD_ROOTS_ENV, CardId, card_roots_override};
use crate::db::CatalogPaths;
use crate::events::{CatalogEvent, Sink};
use crate::ids::ImageId;
use crate::query::LibraryQuery;
use crate::reader::{Reader, ReaderCmd};
use crate::volumes::{SystemVolumes, VolCmd, VolumeSource, VolumeWatch};
use crate::writer::{CatalogCmd, Writer};

pub struct Catalog {
    cmd: Sender<CatalogCmd>,
    read: Sender<ReaderCmd>,
    vol: Sender<VolCmd>,
    events: Mutex<Receiver<CatalogEvent>>,
    threads: Vec<JoinHandle<()>>,
    /// `lumen-volumes` getrennt: beim Beenden nur begrenzt warten.
    volumes: Option<JoinHandle<()>>,
}

/// So lange wartet das Beenden hoechstens auf `lumen-volumes`. Eine
/// Abfrage kann auf einem haengenden Laufwerk (Netz, defekte Karte) im
/// Systemaufruf stehen; danach laeuft der Thread losgeloest weiter (haelt
/// weder Datenbank noch Sperre) und endet mit dem Prozess.
const VOLUMES_JOIN: Duration = Duration::from_secs(1);

/// Testhaken `__hold_write`: solange der Wert lebt, haelt der Writer seine
/// Transaktion offen.
#[doc(hidden)]
pub struct WriteHold {
    _release: Sender<()>,
}

impl Catalog {
    /// Oeffnet asynchron auf `lumen-catalog-w` (Builder-Ruling 10): Ergebnis
    /// `CatalogEvent::Opened` bzw. `OpenFailed`. Auftraege davor werden
    /// danach abgearbeitet.
    /// Volumes kommen vom System (`SystemVolumes`), Karten bei gesetztem
    /// `LUMEN_CARD_ROOTS` aus dieser Liste.
    pub fn open(paths: CatalogPaths, notify: Notify) -> Catalog {
        Self::new_with_volumes(paths, notify, Box::new(SystemVolumes::new()))
    }

    /// Wie `open`, aber mit eigener Volume-Quelle (Tests: `FakeVolumes`).
    #[doc(hidden)]
    pub fn new_with_volumes(
        paths: CatalogPaths,
        notify: Notify,
        volumes: Box<dyn VolumeSource>,
    ) -> Catalog {
        let (ev_tx, ev_rx) = channel();
        let sink = Sink::new(ev_tx, notify);
        let (cmd, cmd_rx) = channel();
        let (read, read_rx) = channel();
        let corrupt = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::with_capacity(2);

        let reader = Reader::new(sink.clone(), Arc::clone(&corrupt));
        match std::thread::Builder::new()
            .name("lumen-catalog-read".to_owned())
            .spawn(move || reader.run(read_rx))
        {
            Ok(h) => threads.push(h),
            Err(e) => sink.send(CatalogEvent::Error(format!("Lese-Thread: {e}"))),
        }
        let writer = Writer::new(paths, sink.clone(), read.clone(), corrupt);
        let watch = VolumeWatch::new(
            volumes,
            card_roots_override(std::env::var_os(CARD_ROOTS_ENV)),
            sink.clone(),
            cmd.clone(),
        );
        match std::thread::Builder::new()
            .name("lumen-catalog-w".to_owned())
            .spawn(move || writer.run(cmd_rx))
        {
            Ok(h) => threads.push(h),
            Err(e) => sink.send(CatalogEvent::OpenFailed(crate::OpenError::Io(format!(
                "Schreib-Thread: {e}"
            )))),
        }
        let (vol, vol_rx) = channel();
        let volumes = match std::thread::Builder::new()
            .name("lumen-volumes".to_owned())
            .spawn(move || watch.run(vol_rx))
        {
            Ok(h) => Some(h),
            Err(e) => {
                sink.send(CatalogEvent::Error(format!("Volume-Thread: {e}")));
                None
            }
        };
        Catalog {
            cmd,
            read,
            vol,
            events: Mutex::new(ev_rx),
            threads,
            volumes,
        }
    }

    fn send(&self, c: CatalogCmd) {
        // Writer beendet: Auftrag verfaellt (nur nach shutdown/Panik).
        let _ = self.cmd.send(c);
    }

    /// Bearbeitung laden → `CatalogEvent::Edit` (ueber den Writer: sieht
    /// jedes vorher abgeschickte `upsert_edit`).
    pub fn load_edit(&self, id: ImageId, req: u64) {
        self.send(CatalogCmd::LoadEdit { id, req });
    }

    /// Nur nach `OpenFailed(Corrupt)` bzw. `Corrupt`: Sicherung einsetzen
    /// (`db::restore_backup`), dann erneut oeffnen.
    pub fn restore_backup(&self, backup: PathBuf) {
        self.send(CatalogCmd::RestoreBackup(backup));
    }

    /// Nur nach `OpenFailed(Corrupt)` bzw. `Corrupt`: beschaedigten Katalog
    /// beiseitelegen (`db::quarantine_and_recreate`), neu anlegen.
    pub fn recreate(&self) {
        self.send(CatalogCmd::Recreate);
    }

    /// Abfrage → `QueryDone`/`QueryFailed` mit dieser Generation.
    pub fn query(&self, q: LibraryQuery, generation: u64) {
        let _ = self.read.send(ReaderCmd::Query { q, generation });
    }

    /// Zeilen → `Rows`/`QueryFailed` mit dieser Generation.
    pub fn fetch_rows(&self, ids: Vec<ImageId>, generation: u64) {
        let _ = self.read.send(ReaderCmd::Rows { ids, generation });
    }

    /// Meta-Stapel → `MetaDone`, bei Erfolg `ImagesChanged`.
    pub fn set_meta(&self, ids: Vec<ImageId>, patch: ImageMetaPatch, req: u64) {
        self.send(CatalogCmd::SetMeta { ids, patch, req });
    }

    /// Bearbeitung speichern → `EditStored` + `ImagesChanged`, sonst `Error`.
    pub fn upsert_edit(&self, id: ImageId, state: &ImageEditState, at_ms: i64, req: u64) {
        self.send(CatalogCmd::UpsertEdit {
            id,
            state: Box::new(state.clone()),
            at_ms,
            req,
        });
    }

    /// Nur aus dem Katalog (O2 = a) → `MetaDone`, `ImagesRemoved`, `Folders`.
    pub fn remove_images(&self, ids: Vec<ImageId>, req: u64) {
        self.send(CatalogCmd::RemoveImages { ids, req });
    }

    /// Karte bis zu ihrem Aushaengen ignorieren: kein weiteres
    /// `CardDetected` fuer sie (auch nicht nach Neu-Einhaengen an anderer
    /// Stelle), bis `CardGone` kam. Unbekannte Karten: ohne Wirkung.
    pub fn dismiss_card(&self, card: CardId) {
        let _ = self.vol.send(VolCmd::Dismiss(card));
    }

    /// Alle angefallenen Ereignisse (nur aus `logic()`).
    pub fn poll(&self) -> Vec<CatalogEvent> {
        match self.events.lock() {
            Ok(rx) => rx.try_iter().collect(),
            Err(p) => p.into_inner().try_iter().collect(),
        }
    }

    /// Warteschlange abarbeiten, sauber schliessen (`db::close`), Threads
    /// beenden. Blockiert bis dahin (auf `lumen-volumes` hoechstens
    /// `VOLUMES_JOIN`).
    pub fn shutdown(self) {
        drop(self);
    }

    /// Testhaken: `Writer::volume_for_path` (Volume-Zeile finden oder
    /// anlegen). Blockiert bis zur Antwort; Fehler → `None`.
    #[doc(hidden)]
    pub fn __volume_for_path(&self, path: PathBuf) -> Option<(crate::VolumeId, String)> {
        let (reply, answer) = sync_channel(1);
        self.send(CatalogCmd::VolumeForPath { path, reply });
        answer.recv().ok().and_then(Result::ok).flatten()
    }

    /// Testhaken: der naechste Schreibvorgang scheitert mit `SQLITE_FULL`.
    #[doc(hidden)]
    pub fn __inject_sqlite_full(&self) {
        self.send(CatalogCmd::InjectFault(ErrorCode::DiskFull));
    }

    /// Testhaken: der naechste Schreibvorgang scheitert mit `SQLITE_CORRUPT`.
    #[doc(hidden)]
    pub fn __inject_sqlite_corrupt(&self) {
        self.send(CatalogCmd::InjectFault(ErrorCode::DatabaseCorrupt));
    }

    /// Testhaken: Writer fuegt `rows` Zeilen in eine Transaktion ein und haelt
    /// sie offen, bis der Rueckgabewert fallen gelassen wird (dann Rollback).
    /// Kehrt zurueck, sobald die Zeilen eingefuegt sind.
    #[doc(hidden)]
    pub fn __hold_write(&self, rows: usize) -> WriteHold {
        let (ready, is_ready) = sync_channel(1);
        let (release, wait) = channel();
        self.send(CatalogCmd::Hold {
            rows,
            ready,
            release: wait,
        });
        let _ = is_ready.recv();
        WriteHold { _release: release }
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        let _ = self.cmd.send(CatalogCmd::Shutdown);
        let _ = self.vol.send(VolCmd::Stop);
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
        if let Some(h) = self.volumes.take() {
            let end = Instant::now() + VOLUMES_JOIN;
            while !h.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}
