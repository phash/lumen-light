//! Konto im Marketplace-Bereich (N9 Task 13, Spec „Konto in der App“,
//! „Zurückziehen“, „Melden“, M5–M7): Anmeldestand aus
//! `NetEvent::LoginState`, Konto-Leiste, „Meine veröffentlichten Presets“
//! mit „Zurückziehen“ und „Melden“ im Detail.
//!
//! - Anmelden/Abmelden kommen als Befehle (`builtin.account.*`) und laufen
//!   auch bei geschlossenem Bereich im naechsten `logic()`.
//! - Den gespeicherten Stand (Schluesselbund) fragt der Bereich einmal nach
//!   `Meta` mit `NetRequest::Profile` ab. Ohne Anmeldung kein Netz; der
//!   Thread meldet danach immer den Stand. Nur `LoginState` bestimmt den
//!   Stand; den Handle nach einer Browser-Anmeldung holt `finish_login`.
//! - Nie E-Mail oder Token-Claims: angezeigt wird nur der Handle aus dem
//!   Profil, sonst „Angemeldet“.
//! - Zurueckziehen fragt nach (endgueltig); nach 204 verschwindet das Preset
//!   aus beiden Listen und die lokale `remote_id` am eigenen Preset wird
//!   ueber den Katalog geloescht (Liste lesen, dann `set_preset_remote`).
//! - Abgleich (Review T13): nach jeder erfolgreichen eigenen Liste (Server
//!   liefert `public` + `hidden` vollstaendig, ohne Seiten) verliert jedes
//!   eigene Preset (`own`/`yaml`) mit Server-ID, die nicht in der Liste
//!   steht, seine Verknuepfung. Faengt verworfene `Withdrawn`-Antworten
//!   (Bereich zu), Zurueckziehen ohne Katalog und im Web ab.
//!   Marketplace-Kopien bleiben unberuehrt.
//! - Konto-Merkmal (Ruling R15): der Abgleich beruehrt nur eigene Presets,
//!   deren Merkmal (`RemoteInfo::account`) gleich dem des angemeldeten
//!   Kontos ist; ohne Merkmal (Preset oder Stand) bleibt alles stehen. Was
//!   in dieser Sitzung veroeffentlicht wurde, zaehlt fuer laufende und
//!   kuenftige Abgleiche als vorhanden (Wettlauf eigene Liste ->
//!   Veroeffentlichen -> Katalog-Liste).

use lumen_catalog::{PresetDbError, PresetOrigin, PresetRow, RemoteInfo};
use lumen_net::wire::OwnPreset;
use lumen_net::{AccountNotice, AccountState, NetError, NetEvent, NetRequest};
use uuid::Uuid;

use super::state::{MarketplaceState, Notice, error_text};
use crate::catalog_bridge::CatalogPort;
use crate::net_bridge::NetPort;
use crate::strings;

/// Feste Gruende fuer „Melden“ (Ruling R7); der Text geht als `reason`.
pub const REPORT_REASONS: [&str; 5] = [
    strings::REPORT_REASON_SPAM,
    strings::REPORT_REASON_COPY,
    strings::REPORT_REASON_PREVIEW,
    strings::REPORT_REASON_MISLEADING,
    strings::REPORT_REASON_OTHER,
];

/// Konto-Auftraege aus Befehlen und Knoepfen (laufen auch bei
/// geschlossenem Bereich).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountCmd {
    Login,
    CancelLogin,
    Logout,
}

/// Offenes „Melden“ im Detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub id: Uuid,
    /// Index in `REPORT_REASONS`.
    pub reason: Option<usize>,
    /// Laufender Auftrag.
    pub req: Option<u64>,
}

/// Welche eigenen Presets ihre Server-ID verlieren.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Unlink {
    /// Genau diese Server-ID (eben zurueckgezogen).
    Only(String),
    /// Jede Server-ID des Kontos `account` ausser diesen (vollstaendige
    /// eigene Liste).
    NotIn { ids: Vec<String>, account: String },
}

impl Unlink {
    fn matches(&self, remote: &RemoteInfo, published: &[String]) -> bool {
        match self {
            Unlink::Only(r) => *r == remote.id,
            Unlink::NotIn { ids, account } => {
                remote.account.as_deref() == Some(account.as_str())
                    && !ids.contains(&remote.id)
                    && !published.contains(&remote.id)
            }
        }
    }
}

/// Konto-Zustand des Bereichs.
pub struct Account {
    state: AccountState,
    /// Stand schon bekannt (`LoginState` gesehen).
    known: bool,
    pending: Vec<AccountCmd>,
    profile_req: Option<u64>,
    my_req: Option<u64>,
    /// `None` = nicht geladen.
    my_list: Option<Vec<OwnPreset>>,
    my_error: Option<String>,
    /// „Endgültig zurückziehen“ steht fuer dieses Preset.
    confirm: Option<Uuid>,
    withdraw_req: Option<(u64, Uuid)>,
    /// Katalog-Listen fuer Zurueckziehen bzw. Abgleich.
    unlink: Vec<(u64, Unlink)>,
    /// Laufende `set_preset_remote(.., None, req)`.
    remote_reqs: Vec<u64>,
    report: Option<Report>,
    /// In dieser Sitzung veroeffentlichte Server-IDs (R15: nie vom Abgleich
    /// entkoppeln, auch wenn die eigene Liste sie noch nicht kannte).
    published: Vec<String>,
}

impl Default for Account {
    fn default() -> Self {
        Account {
            state: AccountState::LoggedOut,
            known: false,
            pending: Vec::new(),
            profile_req: None,
            my_req: None,
            my_list: None,
            my_error: None,
            confirm: None,
            withdraw_req: None,
            unlink: Vec::new(),
            remote_reqs: Vec::new(),
            report: None,
            published: Vec::new(),
        }
    }
}

impl Account {
    pub fn state(&self) -> &AccountState {
        &self.state
    }
    /// Stand schon gemeldet (`LoginState` gesehen)? Sonst fragt
    /// Veroeffentlichen erst nach (Schluesselbund).
    pub fn known(&self) -> bool {
        self.known
    }
    /// Konto-Merkmal des angemeldeten Kontos (R15).
    pub fn key(&self) -> Option<&str> {
        match &self.state {
            AccountState::LoggedIn { account, .. } => account.as_deref(),
            _ => None,
        }
    }
    /// Angemeldet, aber ohne Handle: Veroeffentlichen braucht „Name im
    /// Marketplace“.
    pub fn needs_handle(&self) -> bool {
        matches!(
            &self.state,
            AccountState::LoggedIn { display_name, .. }
                if display_name.as_deref().is_none_or(|n| n.trim().is_empty())
        )
    }
    pub fn logged_in(&self) -> bool {
        matches!(self.state, AccountState::LoggedIn { .. })
    }
    /// Text der Konto-Leiste: Handle, sonst „Angemeldet“; `None` abgemeldet.
    pub fn display_name(&self) -> Option<&str> {
        match &self.state {
            AccountState::LoggedIn { display_name, .. } => Some(
                display_name
                    .as_deref()
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or(strings::ACCOUNT_LOGGED_IN),
            ),
            _ => None,
        }
    }
    /// Angemeldet ohne Schluesselbund (M7.1).
    pub fn not_persistent(&self) -> bool {
        matches!(
            self.state,
            AccountState::LoggedIn {
                persistent: false,
                ..
            }
        )
    }
    pub fn my_list(&self) -> Option<&[OwnPreset]> {
        self.my_list.as_deref()
    }
    pub fn my_error(&self) -> Option<&str> {
        self.my_error.as_deref()
    }
    pub fn confirm(&self) -> Option<Uuid> {
        self.confirm
    }
    pub fn withdrawing(&self) -> Option<Uuid> {
        self.withdraw_req.map(|(_, id)| id)
    }
    pub fn report(&self) -> Option<&Report> {
        self.report.as_ref()
    }

    /// Wartet das Konto auf Antworten (Frames bestellen)? Auch waehrend der
    /// Anmeldung im Browser: `lumen-net` weckt die App nicht.
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
            || self.profile_req.is_some()
            || self.my_req.is_some()
            || self.withdraw_req.is_some()
            || self.report.as_ref().is_some_and(|r| r.req.is_some())
            || matches!(self.state, AccountState::LoggingIn)
    }

    /// Abgemeldet bzw. Anmeldung laeuft: alles Konto-Gebundene weg.
    fn forget_account_data(&mut self) {
        self.profile_req = None;
        self.my_req = None;
        self.my_list = None;
        self.my_error = None;
        self.confirm = None;
        self.withdraw_req = None;
        self.report = None;
    }

    /// Bereich geschlossen (`cancel_all`): laufende Auftraege kommen nie an.
    pub(super) fn on_close(&mut self) {
        self.profile_req = None;
        self.my_req = None;
        self.withdraw_req = None;
        self.confirm = None;
        self.report = None;
    }
}

impl<T> MarketplaceState<T> {
    pub fn account(&self) -> &Account {
        &self.account
    }

    /// `builtin.account.login` (auch ohne offenen Bereich).
    pub fn request_login(&mut self) {
        self.account.pending.push(AccountCmd::Login);
    }

    /// `builtin.account.logout`.
    pub fn request_logout(&mut self) {
        self.account.pending.push(AccountCmd::Logout);
    }

    /// Eben veroeffentlicht (Task 14): diese Server-ID entkoppelt kein
    /// Abgleich, auch kein schon laufender (R15).
    pub fn note_published(&mut self, remote_id: &str) {
        if !self.account.published.iter().any(|r| r == remote_id) {
            self.account.published.push(remote_id.to_owned());
        }
    }

    /// Konto-Auftraege senden (`tick`, auch bei geschlossenem Bereich).
    pub(super) fn run_account_cmds(&mut self, net: &mut dyn NetPort) {
        for c in std::mem::take(&mut self.account.pending) {
            match c {
                AccountCmd::Login => {
                    if !self.account.logged_in()
                        && !matches!(self.account.state, AccountState::LoggingIn)
                    {
                        net.send(NetRequest::Login);
                    }
                }
                AccountCmd::CancelLogin => {
                    net.send(NetRequest::CancelLogin);
                }
                AccountCmd::Logout => {
                    net.send(NetRequest::Logout);
                }
            }
        }
    }

    /// Nach `Meta` (Bereich offen): Stand einmal erfragen, angemeldet die
    /// eigene Liste neu laden.
    pub(super) fn account_after_meta(&mut self, net: &mut dyn NetPort) {
        if !self.account.known {
            if self.account.profile_req.is_none() {
                self.account.profile_req = Some(net.send(NetRequest::Profile));
            }
        } else if self.account.logged_in() {
            // Neu laden = auch neu abgleichen.
            self.request_my_list(net);
        }
    }

    fn request_my_list(&mut self, net: &mut dyn NetPort) {
        if self.is_open() && self.account.my_req.is_none() {
            self.account.my_req = Some(net.send(NetRequest::MyPublished));
        }
    }

    pub(super) fn account_action(&mut self, a: AccountAction, net: &mut dyn NetPort) {
        match a {
            AccountAction::CancelLogin => self.account.pending.push(AccountCmd::CancelLogin),
            AccountAction::AskWithdraw(id) => self.account.confirm = Some(id),
            AccountAction::CancelWithdraw => self.account.confirm = None,
            AccountAction::Withdraw(id) => {
                if self.account.logged_in()
                    && self.account.withdraw_req.is_none()
                    && self.account.confirm == Some(id)
                {
                    self.account.confirm = None;
                    self.notice = None;
                    let r = net.send(NetRequest::Withdraw(id));
                    self.account.withdraw_req = Some((r, id));
                }
            }
            AccountAction::OpenReport(id) => {
                if self.account.logged_in() {
                    self.account.report = Some(Report {
                        id,
                        reason: None,
                        req: None,
                    });
                }
            }
            AccountAction::ReportReason(i) => {
                if let Some(r) = self.account.report.as_mut()
                    && i < REPORT_REASONS.len()
                    && r.req.is_none()
                {
                    r.reason = Some(i);
                }
            }
            AccountAction::SendReport => {
                if !self.account.logged_in() {
                    return;
                }
                if let Some(r) = self.account.report.as_mut()
                    && r.req.is_none()
                    && let Some(i) = r.reason
                {
                    self.notice = None;
                    r.req = Some(net.send(NetRequest::Report {
                        id: r.id,
                        reason: REPORT_REASONS[i].to_owned(),
                    }));
                }
            }
            AccountAction::CloseReport => {
                // Laufender Auftrag: Antwort wird verworfen.
                self.account.report = None;
            }
        }
    }

    /// Konto-Ereignisse des Netz-Threads; liefert nicht verarbeitete zurueck.
    pub(super) fn on_account_event(
        &mut self,
        e: NetEvent,
        catalog: Option<&dyn CatalogPort>,
        next_req: &mut dyn FnMut() -> u64,
        net: &mut dyn NetPort,
    ) -> Option<NetEvent> {
        match e {
            NetEvent::LoginState { state, notice } => self.on_login_state(state, notice, net),
            NetEvent::Profile { request_id, .. }
                if self.account.profile_req == Some(request_id) =>
            {
                // Den Stand meldet `lumen-net` vorher als `LoginState`.
                self.account.profile_req = None;
                // Fehler (Netz): Stand bleibt unbekannt, das naechste
                // Oeffnen fragt neu.
            }
            NetEvent::MyPublished { request_id, result }
                if self.account.my_req == Some(request_id) =>
            {
                self.account.my_req = None;
                match result {
                    Ok(list) => {
                        self.reconcile(&list, catalog, next_req);
                        self.account.my_list = Some(list);
                        self.account.my_error = None;
                    }
                    Err(e) => self.account.my_error = Some(error_text(&e)),
                }
            }
            NetEvent::Withdrawn {
                request_id,
                id,
                result,
            } if self.account.withdraw_req.map(|(r, _)| r) == Some(request_id) => {
                self.account.withdraw_req = None;
                match result {
                    Ok(()) => self.on_withdrawn(id, catalog, next_req),
                    Err(e) => self.set_error(&e),
                }
            }
            NetEvent::Reported {
                request_id, result, ..
            } if self
                .account
                .report
                .as_ref()
                .is_some_and(|r| r.req == Some(request_id)) =>
            {
                match result {
                    Ok(()) => {
                        self.account.report = None;
                        self.notice = Some(Notice {
                            text: strings::REPORT_SENT.to_owned(),
                            error: false,
                            preset: None,
                        });
                    }
                    Err(e) => {
                        if let Some(r) = self.account.report.as_mut() {
                            r.req = None;
                        }
                        // Server-Text 1:1 (403 Konto zu neu, schon gemeldet …).
                        self.set_error(&e);
                    }
                }
            }
            other => return Some(other),
        }
        None
    }

    fn set_error(&mut self, e: &NetError) {
        self.notice = Some(Notice {
            text: error_text(e),
            error: true,
            preset: None,
        });
    }

    fn on_login_state(
        &mut self,
        state: AccountState,
        notice: Option<AccountNotice>,
        net: &mut dyn NetPort,
    ) {
        let war = self.account.logged_in();
        self.account.known = true;
        self.account.state = state;
        if let Some(n) = notice {
            let error = !matches!(
                n,
                AccountNotice::RevokeFailed | AccountNotice::LoginCancelled
            );
            self.notice = Some(Notice {
                text: n.to_string(),
                error,
                preset: None,
            });
        }
        match &self.account.state {
            AccountState::LoggedIn { .. } => {
                // Frisch angemeldet: eigene Liste laden (den Handle hat
                // `finish_login` schon geholt, er steht im Stand).
                if !war {
                    self.request_my_list(net);
                }
            }
            AccountState::LoggedOut | AccountState::LoggingIn => {
                self.account.forget_account_data();
            }
        }
    }

    fn on_withdrawn(
        &mut self,
        id: Uuid,
        catalog: Option<&dyn CatalogPort>,
        next_req: &mut dyn FnMut() -> u64,
    ) {
        if let Some(l) = self.account.my_list.as_mut() {
            l.retain(|p| p.id != id);
        }
        self.remove_item(id);
        self.notice = Some(Notice {
            text: strings::MY_PUBLISHED_WITHDRAWN.to_owned(),
            error: false,
            preset: None,
        });
        // Lokale `remote_id` am eigenen Preset loeschen (Spec „Zurückziehen“).
        if let Some(c) = catalog {
            let req = next_req();
            c.list_presets(req);
            self.account
                .unlink
                .push((req, Unlink::Only(id.to_string())));
        }
    }

    /// Abgleich nach vollstaendiger eigener Liste: Katalog lesen, dann
    /// Verknuepfungen ohne Gegenstueck auf dem Server loeschen.
    fn reconcile(
        &mut self,
        list: &[OwnPreset],
        catalog: Option<&dyn CatalogPort>,
        next_req: &mut dyn FnMut() -> u64,
    ) {
        let Some(c) = catalog else {
            return;
        };
        // Ohne Konto-Merkmal ist unklar, wessen Presets die Liste meint.
        let Some(account) = self.account.key().map(str::to_owned) else {
            return;
        };
        let req = next_req();
        c.list_presets(req);
        let ids = list.iter().map(|p| p.id.to_string()).collect();
        self.account
            .unlink
            .push((req, Unlink::NotIn { ids, account }));
    }

    /// `CatalogEvent::PresetsListed`: zu Zurueckziehen bzw. Abgleich
    /// gehoerig -> `remote_id` an eigenen Presets loeschen (nie an
    /// Marketplace-Kopien).
    pub fn on_presets_listed(
        &mut self,
        req: u64,
        presets: &[PresetRow],
        catalog: Option<&dyn CatalogPort>,
        next_req: &mut dyn FnMut() -> u64,
    ) {
        let Some(i) = self.account.unlink.iter().position(|(r, _)| *r == req) else {
            return;
        };
        let (_, wahl) = self.account.unlink.remove(i);
        let Some(c) = catalog else {
            return;
        };
        for p in presets {
            let eigen = matches!(p.origin, PresetOrigin::Own | PresetOrigin::Yaml);
            let published = &self.account.published;
            if eigen
                && p.remote
                    .as_ref()
                    .is_some_and(|r| wahl.matches(r, published))
            {
                let r = next_req();
                if c.set_preset_remote(p.id, None, r) {
                    self.account.remote_reqs.push(r);
                }
            }
        }
    }

    /// `CatalogEvent::PresetChanged` zu einem `set_preset_remote`: erledigt.
    pub fn on_preset_changed(&mut self, req: u64) {
        self.account.remote_reqs.retain(|r| *r != req);
    }

    /// `CatalogEvent::PresetFailed`: Liste eines Abgleichs verwerfen bzw.
    /// gescheitertes Loeschen der Verknuepfung zeigen (`NotFound` = Preset
    /// inzwischen geloescht, nichts zu tun).
    pub fn on_presets_failed(&mut self, req: u64, err: &PresetDbError) {
        self.account.unlink.retain(|(r, _)| *r != req);
        if let Some(i) = self.account.remote_reqs.iter().position(|r| *r == req) {
            self.account.remote_reqs.remove(i);
            if *err != PresetDbError::NotFound {
                self.notice = Some(Notice {
                    text: err.text().to_owned(),
                    error: true,
                    preset: None,
                });
            }
        }
    }
}

/// Bereichsinterne Konto-Aktionen ohne Taste/Menue (Ruling R12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountAction {
    CancelLogin,
    AskWithdraw(Uuid),
    CancelWithdraw,
    Withdraw(Uuid),
    OpenReport(Uuid),
    ReportReason(usize),
    SendReport,
    CloseReport,
}
