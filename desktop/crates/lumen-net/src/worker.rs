//! Thread `lumen-net`: einziger Netz-Thread. Auftraege per Kanal, Antworten als Ereignisse,
//! die App liest sie per [`Net::poll`] aus `logic()`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use uuid::Uuid;

use crate::auth::{Account, AccountNotice, AccountState, Deliver, StoreFactory, fetch_profile};
use crate::browser::{BrowserOpener, SystemBrowser};
use crate::client::{Client, Method, PRESETS_PATH, Payload, ServerUrl};
use crate::error::NetError;
use crate::loopback::CallbackResult;
use crate::pkce::random_urlsafe;
use crate::releases::Releases;
use crate::token_store::KeyringStore;
use crate::wire::{
    Meta, OwnPreset, PresetDownload, PresetPage, PresetSummary, Profile, PublishRequest,
};
use crate::{CONNECT_TIMEOUT, PUBLISH_TIMEOUT, TOTAL_TIMEOUT};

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

/// Auftrag an den Netz-Thread. Anonym: `Meta` bis `Download`; alle anderen brauchen ein Konto
/// (nur sie tragen `Authorization`).
#[derive(Clone, Debug, PartialEq)]
pub enum NetRequest {
    Meta,
    /// `GET /downloads/releases.json` (Update-Hinweis); ueberlebt [`Net::cancel_all`].
    Releases,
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
    /// Anmelden im System-Browser; Ergebnis als [`NetEvent::LoginState`].
    Login,
    /// Bricht eine laufende Browser-Anmeldung ab; ein bestehendes Konto bleibt angemeldet.
    CancelLogin,
    /// Abmelden: lokal loeschen, bei Keycloak widerrufen.
    Logout,
    /// Eigenes Profil (Handle). Bei Erfolg und ohne Anmeldung kommt vor der Antwort immer
    /// [`NetEvent::LoginState`]; ohne Anmeldung kein Netz.
    Profile,
    /// Handle setzen (`PATCH /api/v1/auth/me/profile`).
    SetHandle(String),
    /// Veroeffentlichen (Multipart: `preset` JSON, `preview` JPEG).
    Publish {
        preset: PublishRequest,
        preview_jpeg: Vec<u8>,
    },
    /// Eigenes Preset zurueckziehen.
    Withdraw(Uuid),
    Report {
        id: Uuid,
        reason: String,
    },
    /// `GET /api/v1/auth/me/published-presets`.
    MyPublished,
}

impl NetRequest {
    /// Konto-Befehle (`Login`, `CancelLogin`, `Logout`) ueberleben [`Net::cancel_all`]: der Nutzer
    /// hat sie ausdruecklich ausgeloest, ihr Ergebnis ist ein [`NetEvent::LoginState`] ohne
    /// Auftragsnummer (Final-Review N9, Befund crates#0).
    pub fn survives_cancel(&self) -> bool {
        matches!(
            self,
            Self::Login | Self::CancelLogin | Self::Logout | Self::Releases
        )
    }
}

/// Antwort des Netz-Threads, je mit der Nummer aus [`Net::send`].
#[derive(Debug)]
pub enum NetEvent {
    Meta {
        request_id: u64,
        result: Result<Meta, NetError>,
    },
    Releases {
        request_id: u64,
        result: Result<Releases, NetError>,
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
    /// Anmeldestand hat sich geaendert (ohne Auftragsnummer, wird nie verworfen).
    LoginState {
        state: AccountState,
        notice: Option<AccountNotice>,
    },
    /// Antwort auf `Profile` und `SetHandle`.
    Profile {
        request_id: u64,
        result: Result<Profile, NetError>,
    },
    Published {
        request_id: u64,
        result: Result<PresetSummary, NetError>,
    },
    Withdrawn {
        request_id: u64,
        id: Uuid,
        result: Result<(), NetError>,
    },
    Reported {
        request_id: u64,
        id: Uuid,
        result: Result<(), NetError>,
    },
    MyPublished {
        request_id: u64,
        result: Result<Vec<OwnPreset>, NetError>,
    },
}

impl NetEvent {
    /// Antworten, die ein [`Net::cancel_all`] nicht verwirft (Gegenstueck zu
    /// [`NetRequest::survives_cancel`] fuer Auftraege mit Auftragsnummer).
    fn survives_cancel(&self) -> bool {
        matches!(self, Self::Releases { .. })
    }

    /// Nummer des Auftrags; `None` fuer Zustandsmeldungen ([`NetEvent::LoginState`]).
    pub fn request_id(&self) -> Option<u64> {
        match self {
            Self::Meta { request_id, .. }
            | Self::Releases { request_id, .. }
            | Self::Page { request_id, .. }
            | Self::Detail { request_id, .. }
            | Self::Preview { request_id, .. }
            | Self::Downloaded { request_id, .. }
            | Self::Profile { request_id, .. }
            | Self::Published { request_id, .. }
            | Self::Withdrawn { request_id, .. }
            | Self::Reported { request_id, .. }
            | Self::MyPublished { request_id, .. } => Some(*request_id),
            Self::LoginState { .. } => None,
        }
    }
}

/// Konto-Teile fuer [`Net::spawn_with`]: Ablage des Refresh-Tokens und Browser.
pub struct AccountSetup {
    /// Wird erst beim ersten Konto-Auftrag aufgerufen (kein Schluesselbund-Zugriff beim Start).
    pub store: StoreFactory,
    pub browser: Box<dyn BrowserOpener>,
}

impl Default for AccountSetup {
    /// OS-Schluesselbund (sonst nur Speicher) und System-Browser.
    fn default() -> Self {
        Self {
            store: Box::new(|server: &ServerUrl| KeyringStore::open_or_memory(server)),
            browser: Box::new(SystemBrowser),
        }
    }
}

enum Job {
    Request { id: u64, request: NetRequest },
    SetTimeouts { connect: Duration, total: Duration },
    SetLoginTimeout(Duration),
    ExpireAccess,
    Callback { login: u64, result: CallbackResult },
    Shutdown,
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
        Self::spawn_with(server, client_version, AccountSetup::default())
    }

    /// Wie [`Net::spawn`] mit eigener Token-Ablage und eigenem Browser (Tests, App-Einstellungen).
    pub fn spawn_with(
        server: ServerUrl,
        client_version: semver::Version,
        account: AccountSetup,
    ) -> Net {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (event_tx, events) = mpsc::channel::<NetEvent>();
        let cancelled_below = Arc::new(AtomicU64::new(0));
        let cancelled = Arc::clone(&cancelled_below);
        let self_tx = jobs.clone();
        thread::Builder::new()
            .name("lumen-net".into())
            .spawn(move || {
                let account = Account::new(server.clone(), account.store, account.browser);
                let mut w = Worker {
                    client: Client::new(
                        server.clone(),
                        client_version.clone(),
                        CONNECT_TIMEOUT,
                        TOTAL_TIMEOUT,
                    ),
                    server,
                    version: client_version,
                    events: event_tx,
                    self_tx,
                    account,
                };
                w.run(&job_rx, &cancelled);
            })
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

    /// Fertige Ereignisse; nie fuer abgebrochene Auftraege. [`NetEvent::LoginState`] kommt immer an.
    pub fn poll(&mut self) -> Vec<NetEvent> {
        let grenze = self.cancelled_below.load(Ordering::SeqCst);
        self.events
            .try_iter()
            .filter(|e| e.survives_cancel() || e.request_id().is_none_or(|id| id >= grenze))
            .collect()
    }

    /// Bricht alle bisher gesendeten Auftraege ab (Bereich geschlossen). Wartende laufen nicht mehr,
    /// ein laufender endet spaetestens mit dem Zeitlimit; Ereignisse dazu kommen nie an.
    /// Eine laufende Anmeldung im Browser bleibt bestehen (Ende per `Logout` oder nach 5 Minuten),
    /// wartende Konto-Befehle laufen trotzdem ([`NetRequest::survives_cancel`]).
    pub fn cancel_all(&mut self) {
        self.cancelled_below.store(self.next_id, Ordering::SeqCst);
    }

    /// Testhaken: Zeitlimits fuer alle folgenden Auftraege.
    #[doc(hidden)]
    pub fn __set_timeouts(&mut self, connect: Duration, total: Duration) {
        let _ = self.jobs.send(Job::SetTimeouts { connect, total });
    }

    /// Testhaken: Abbruch der Anmeldung ohne Callback nach `timeout` (Standard 5 Minuten).
    #[doc(hidden)]
    pub fn __set_login_timeout(&mut self, timeout: Duration) {
        let _ = self.jobs.send(Job::SetLoginTimeout(timeout));
    }

    /// Testhaken: der Access-Token gilt ab sofort als abgelaufen.
    #[doc(hidden)]
    pub fn __expire_access(&mut self) {
        let _ = self.jobs.send(Job::ExpireAccess);
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        // Der Thread haelt selbst einen Sender (fuer den Login-Empfaenger), endet also nur hierueber.
        let _ = self.jobs.send(Job::Shutdown);
    }
}

struct Worker {
    server: ServerUrl,
    version: semver::Version,
    client: Client,
    events: Sender<NetEvent>,
    self_tx: Sender<Job>,
    account: Account,
}

impl Worker {
    fn run(&mut self, jobs: &Receiver<Job>, cancelled_below: &AtomicU64) {
        while let Ok(job) = jobs.recv() {
            let (id, request) = match job {
                Job::SetTimeouts { connect, total } => {
                    self.client =
                        Client::new(self.server.clone(), self.version.clone(), connect, total);
                    continue;
                }
                Job::SetLoginTimeout(t) => {
                    self.account.login_timeout = t;
                    continue;
                }
                Job::ExpireAccess => {
                    self.account.expire_access();
                    continue;
                }
                Job::Callback { login, result } => {
                    let events = self.events.clone();
                    let mut emit = |e: NetEvent| {
                        let _ = events.send(e);
                    };
                    self.account
                        .finish_login(&self.client, login, result, &mut emit);
                    continue;
                }
                Job::Shutdown => break,
                Job::Request { id, request } => (id, request),
            };
            if id < cancelled_below.load(Ordering::SeqCst) && !request.survives_cancel() {
                continue;
            }
            let mut fertig = Vec::new();
            self.execute(id, request, &mut |e| fertig.push(e));
            let abgebrochen = id < cancelled_below.load(Ordering::SeqCst);
            for e in fertig {
                if abgebrochen && !e.survives_cancel() && e.request_id().is_some() {
                    continue;
                }
                if self.events.send(e).is_err() {
                    self.account.shutdown();
                    return;
                }
            }
        }
        self.account.shutdown();
    }

    fn execute(&mut self, request_id: u64, request: NetRequest, emit: &mut dyn FnMut(NetEvent)) {
        let client = &self.client;
        match request {
            NetRequest::Meta => emit(NetEvent::Meta {
                request_id,
                result: client.meta(),
            }),
            NetRequest::Releases => emit(NetEvent::Releases {
                request_id,
                result: client.releases(),
            }),
            NetRequest::List {
                genre,
                sort,
                cursor,
            } => emit(NetEvent::Page {
                request_id,
                result: client.list(genre.as_deref(), sort.as_str(), cursor.as_deref()),
            }),
            NetRequest::Detail(id) => emit(NetEvent::Detail {
                request_id,
                result: client.detail(id),
            }),
            NetRequest::Preview { id, url } => emit(NetEvent::Preview {
                request_id,
                id,
                result: client.preview(&url),
            }),
            NetRequest::Download(id) => emit(NetEvent::Downloaded {
                request_id,
                result: client.download(id),
            }),
            NetRequest::Login => {
                let tx = self.self_tx.clone();
                let make = move |login: u64| -> Deliver {
                    let tx = tx.clone();
                    Box::new(move |result| {
                        let _ = tx.send(Job::Callback { login, result });
                    })
                };
                self.account.begin_login(client, &make, emit);
            }
            NetRequest::CancelLogin => self.account.cancel_pending_login(emit),
            NetRequest::Logout => self.account.logout(client, emit),
            NetRequest::Profile => {
                let result = self.account.with_auth(client, emit, fetch_profile);
                match &result {
                    // Stand immer melden, auch wenn der Name gleich bleibt (gespeicherte
                    // Anmeldung ohne Handle: sonst erfuhr die App nie davon, Review T13).
                    Ok(p) => {
                        self.account.note_profile(p, &mut |_| {});
                        self.account.announce(emit);
                    }
                    Err(NetError::NotLoggedIn) => self.account.announce(emit),
                    Err(_) => {}
                }
                emit(NetEvent::Profile { request_id, result });
            }
            NetRequest::SetHandle(handle) => {
                let body = serde_json::json!({ "handle": handle })
                    .to_string()
                    .into_bytes();
                let result: Result<Profile, NetError> =
                    self.account.with_auth(client, emit, |c, t| {
                        c.authed_json(
                            Method::Patch,
                            "/api/v1/auth/me/profile",
                            t,
                            Some(json_payload(body.clone())),
                        )
                    });
                if let Ok(p) = &result {
                    self.account.note_profile(p, emit);
                }
                emit(NetEvent::Profile { request_id, result });
            }
            NetRequest::Publish {
                preset,
                preview_jpeg,
            } => {
                // Konto-Merkmal vor der Antwort (die App merkt es am Preset, R15).
                self.account.ensure_account_key(client, emit);
                let result = match serde_json::to_vec(&preset) {
                    Ok(json) => {
                        let teile = multipart(&json, &preview_jpeg);
                        self.account.with_auth(client, emit, |c, t| {
                            c.authed_json(
                                Method::Post,
                                "/api/v1/marketplace/presets",
                                t,
                                Some(Payload {
                                    content_type: teile.0.clone(),
                                    bytes: teile.1.clone(),
                                    total: Some(PUBLISH_TIMEOUT),
                                }),
                            )
                        })
                    }
                    Err(_) => Err(NetError::Invalid("Preset ungültig.".to_string())),
                };
                emit(NetEvent::Published { request_id, result });
            }
            NetRequest::Withdraw(id) => {
                let pfad = format!("{PRESETS_PATH}{id}");
                let result = self
                    .account
                    .with_auth(client, emit, |c, t| {
                        c.authed(Method::Delete, &pfad, t, None)
                    })
                    .map(|_| ());
                emit(NetEvent::Withdrawn {
                    request_id,
                    id,
                    result,
                });
            }
            NetRequest::Report { id, reason } => {
                let pfad = format!("{PRESETS_PATH}{id}/report");
                let body = serde_json::json!({ "reason": reason })
                    .to_string()
                    .into_bytes();
                let result = self
                    .account
                    .with_auth(client, emit, |c, t| {
                        c.authed(Method::Post, &pfad, t, Some(json_payload(body.clone())))
                    })
                    .map(|_| ());
                emit(NetEvent::Reported {
                    request_id,
                    id,
                    result,
                });
            }
            NetRequest::MyPublished => {
                // Ohne Merkmal kann die App die Liste keinem Konto zuordnen (R15).
                self.account.ensure_account_key(client, emit);
                let result = self.account.with_auth(client, emit, |c, t| {
                    c.authed_json(Method::Get, "/api/v1/auth/me/published-presets", t, None)
                });
                emit(NetEvent::MyPublished { request_id, result });
            }
        }
    }
}

fn json_payload(bytes: Vec<u8>) -> Payload {
    Payload {
        content_type: "application/json".to_string(),
        bytes,
        total: None,
    }
}

/// `multipart/form-data` mit Teil `preset` (JSON) und `preview` (JPEG); Grenze zufaellig und
/// garantiert in keinem Teil enthalten. Liefert (Content-Type, Body).
pub(crate) fn multipart(preset_json: &[u8], jpeg: &[u8]) -> (String, Vec<u8>) {
    let grenze = loop {
        let g = format!("lumen-{}", random_urlsafe(24));
        let gb = g.as_bytes();
        if !preset_json.windows(gb.len()).any(|w| w == gb)
            && !jpeg.windows(gb.len()).any(|w| w == gb)
        {
            break g;
        }
    };
    let mut body = Vec::with_capacity(preset_json.len() + jpeg.len() + 512);
    body.extend_from_slice(
        format!(
            "--{grenze}\r\nContent-Disposition: form-data; name=\"preset\"\r\n\
             Content-Type: application/json\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(preset_json);
    body.extend_from_slice(
        format!(
            "\r\n--{grenze}\r\nContent-Disposition: form-data; name=\"preview\"; filename=\"preview.jpg\"\r\n\
             Content-Type: image/jpeg\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(jpeg);
    body.extend_from_slice(format!("\r\n--{grenze}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={grenze}"), body)
}
