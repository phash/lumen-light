//! Thread `lumen-net`: einziger Netz-Thread. Auftraege per Kanal, Antworten als Ereignisse,
//! die App liest sie per [`Net::poll`] aus `logic()`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use uuid::Uuid;

use crate::client::{Client, ServerUrl};
use crate::error::NetError;
use crate::wire::{Meta, PresetDownload, PresetPage, PresetSummary};
use crate::{CONNECT_TIMEOUT, TOTAL_TIMEOUT};

/// Sortierung der Liste.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// Veroeffentlichung absteigend.
    #[default]
    New,
    /// Download-Zaehler absteigend, bei Gleichstand `New`.
    Popular,
}

impl Sort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Popular => "popular",
        }
    }
}

/// Auftrag an den Netz-Thread (anonym; Konto-Auftraege folgen mit Task 10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetRequest {
    Meta,
    List {
        genre: Option<String>,
        sort: Sort,
        cursor: Option<String>,
    },
    Detail(Uuid),
    /// `url` = `previewUrl` aus Liste/Detail (relativer Pfad).
    Preview {
        id: Uuid,
        url: String,
    },
    Download(Uuid),
}

/// Antwort des Netz-Threads, je mit der Nummer aus [`Net::send`].
#[derive(Debug)]
pub enum NetEvent {
    Meta {
        request_id: u64,
        result: Result<Meta, NetError>,
    },
    Page {
        request_id: u64,
        result: Result<PresetPage, NetError>,
    },
    Detail {
        request_id: u64,
        result: Result<PresetSummary, NetError>,
    },
    Preview {
        request_id: u64,
        id: Uuid,
        result: Result<Vec<u8>, NetError>,
    },
    Downloaded {
        request_id: u64,
        result: Result<PresetDownload, NetError>,
    },
}

impl NetEvent {
    pub fn request_id(&self) -> u64 {
        match self {
            Self::Meta { request_id, .. }
            | Self::Page { request_id, .. }
            | Self::Detail { request_id, .. }
            | Self::Preview { request_id, .. }
            | Self::Downloaded { request_id, .. } => *request_id,
        }
    }
}

enum Job {
    Request { id: u64, request: NetRequest },
    SetTimeouts { connect: Duration, total: Duration },
}

/// Griff der App auf den Thread `lumen-net`. Drop beendet den Thread nach dem laufenden Auftrag.
pub struct Net {
    jobs: Sender<Job>,
    events: Receiver<NetEvent>,
    next_id: u64,
    /// Auftraege mit kleinerer Nummer sind abgebrochen.
    cancelled_below: Arc<AtomicU64>,
}

impl Net {
    /// Startet den Thread `lumen-net`. Netz erst mit dem ersten [`Net::send`].
    /// `client_version` = Version der App (siehe [`crate::client_version!`]).
    pub fn spawn(server: ServerUrl, client_version: semver::Version) -> Net {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (event_tx, events) = mpsc::channel::<NetEvent>();
        let cancelled_below = Arc::new(AtomicU64::new(0));
        let cancelled = Arc::clone(&cancelled_below);
        thread::Builder::new()
            .name("lumen-net".into())
            .spawn(move || run(server, client_version, &job_rx, &event_tx, &cancelled))
            .expect("Thread lumen-net starten");
        Net {
            jobs,
            events,
            next_id: 1,
            cancelled_below,
        }
    }

    /// Reiht einen Auftrag ein und liefert seine Nummer (steigend).
    pub fn send(&mut self, request: NetRequest) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        // Thread weg (Panik): Auftrag geht verloren, die App sieht kein Ereignis.
        let _ = self.jobs.send(Job::Request { id, request });
        id
    }

    /// Fertige Ereignisse; nie fuer abgebrochene Auftraege.
    pub fn poll(&mut self) -> Vec<NetEvent> {
        let grenze = self.cancelled_below.load(Ordering::SeqCst);
        self.events
            .try_iter()
            .filter(|e| e.request_id() >= grenze)
            .collect()
    }

    /// Bricht alle bisher gesendeten Auftraege ab (Bereich geschlossen). Wartende laufen nicht mehr,
    /// ein laufender endet spaetestens mit dem Zeitlimit; Ereignisse dazu kommen nie an.
    pub fn cancel_all(&mut self) {
        self.cancelled_below.store(self.next_id, Ordering::SeqCst);
    }

    /// Testhaken: Zeitlimits fuer alle folgenden Auftraege.
    #[doc(hidden)]
    pub fn __set_timeouts(&mut self, connect: Duration, total: Duration) {
        let _ = self.jobs.send(Job::SetTimeouts { connect, total });
    }
}

fn run(
    server: ServerUrl,
    version: semver::Version,
    jobs: &Receiver<Job>,
    events: &Sender<NetEvent>,
    cancelled_below: &AtomicU64,
) {
    let mut client = Client::new(
        server.clone(),
        version.clone(),
        CONNECT_TIMEOUT,
        TOTAL_TIMEOUT,
    );
    while let Ok(job) = jobs.recv() {
        let (id, request) = match job {
            Job::SetTimeouts { connect, total } => {
                client = Client::new(server.clone(), version.clone(), connect, total);
                continue;
            }
            Job::Request { id, request } => (id, request),
        };
        if id < cancelled_below.load(Ordering::SeqCst) {
            continue;
        }
        let event = execute(&client, id, request);
        if id < cancelled_below.load(Ordering::SeqCst) {
            continue;
        }
        if events.send(event).is_err() {
            break;
        }
    }
}

fn execute(client: &Client, request_id: u64, request: NetRequest) -> NetEvent {
    match request {
        NetRequest::Meta => NetEvent::Meta {
            request_id,
            result: client.meta(),
        },
        NetRequest::List {
            genre,
            sort,
            cursor,
        } => NetEvent::Page {
            request_id,
            result: client.list(genre.as_deref(), sort.as_str(), cursor.as_deref()),
        },
        NetRequest::Detail(id) => NetEvent::Detail {
            request_id,
            result: client.detail(id),
        },
        NetRequest::Preview { id, url } => NetEvent::Preview {
            request_id,
            id,
            result: client.preview(&url),
        },
        NetRequest::Download(id) => NetEvent::Downloaded {
            request_id,
            result: client.download(id),
        },
    }
}
