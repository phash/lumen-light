//! Konto im Marketplace-Bereich (N9 Task 13, Spec „Konto in der App“,
//! „Zurückziehen“, „Melden“, M5–M7): Anmeldestand aus
//! `NetEvent::LoginState`, Konto-Leiste, „Meine veröffentlichten Presets“
//! mit „Zurückziehen“ und „Melden“ im Detail.
//!
//! - Anmelden/Abmelden kommen als Befehle (`builtin.account.*`) und laufen
//!   auch bei geschlossenem Bereich im naechsten `logic()`.
//! - Den gespeicherten Stand (Schluesselbund) fragt der Bereich einmal nach
//!   `Meta` mit `NetRequest::Profile` ab. Ohne Anmeldung kein Netz, der Thread
//!   meldet nur den Stand. Bei gespeicherter Anmeldung ohne Handle meldet
//!   `lumen-net` keinen neuen Stand: dann zeigt das Profil allein die
//!   Anmeldung (`persistent` bleibt, bis `LoginState` etwas anderes sagt).
//! - Nie E-Mail oder Token-Claims: angezeigt wird nur der Handle aus dem
//!   Profil, sonst „Angemeldet“.
//! - Zurueckziehen fragt nach (endgueltig); nach 204 verschwindet das Preset
//!   aus beiden Listen und die lokale `remote_id` am eigenen Preset wird
//!   ueber den Katalog geloescht (Liste lesen, dann `set_preset_remote`).

use lumen_catalog::{PresetOrigin, PresetRow};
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

/// Konto-Zustand des Bereichs.
pub struct Account {
    state: AccountState,
    /// Stand schon bekannt (`LoginState` oder Profil gesehen).
    known: bool,
    /// Profil dieser Anmeldung schon geholt (Handle bekannt oder keiner).
    profile_done: bool,
    pending: Vec<AccountCmd>,
    profile_req: Option<u64>,
    my_req: Option<u64>,
    /// `None` = nicht geladen.
    my_list: Option<Vec<OwnPreset>>,
    my_error: Option<String>,
    /// „Endgültig zurückziehen“ steht fuer dieses Preset.
    confirm: Option<Uuid>,
    withdraw_req: Option<(u64, Uuid)>,
    /// Katalog-Liste angefragt, um die `remote_id` zu loeschen.
    unlink: Vec<(u64, String)>,
    report: Option<Report>,
}

impl Default for Account {
    fn default() -> Self {
        Account {
            state: AccountState::LoggedOut,
            known: false,
            profile_done: false,
            pending: Vec::new(),
            profile_req: None,
            my_req: None,
            my_list: None,
            my_error: None,
            confirm: None,
            withdraw_req: None,
            unlink: Vec::new(),
            report: None,
        }
    }
}

impl Account {
    pub fn state(&self) -> &AccountState {
        &self.state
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
        self.profile_done = false;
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
            // Angemeldet, waehrend der Bereich zu war: Handle nachholen.
            if !self.account.profile_done && self.account.profile_req.is_none() {
                self.account.profile_req = Some(net.send(NetRequest::Profile));
            }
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
            NetEvent::Profile { request_id, result }
                if self.account.profile_req == Some(request_id) =>
            {
                self.account.profile_req = None;
                // Waehrend einer Browser-Anmeldung zaehlt nur `LoginState`.
                if let Ok(p) = result
                    && !matches!(self.account.state, AccountState::LoggingIn)
                {
                    // Profil ok = angemeldet (gespeicherte Anmeldung ohne
                    // Handle meldet `lumen-net` nicht als neuen Stand).
                    let persistent = match self.account.state {
                        AccountState::LoggedIn { persistent, .. } => persistent,
                        _ => true,
                    };
                    let war = self.account.logged_in();
                    self.account.known = true;
                    self.account.profile_done = true;
                    self.account.state = AccountState::LoggedIn {
                        display_name: p.handle,
                        persistent,
                    };
                    if !war {
                        self.request_my_list(net);
                    }
                }
                // Fehler: Stand bleibt unbekannt, `Meta` fragt beim naechsten
                // Oeffnen neu; `NotLoggedIn` kam schon als `LoginState`.
            }
            NetEvent::MyPublished { request_id, result }
                if self.account.my_req == Some(request_id) =>
            {
                self.account.my_req = None;
                match result {
                    Ok(list) => {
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
            });
        }
        match &self.account.state {
            AccountState::LoggedIn { display_name, .. } => {
                if display_name.is_some() {
                    self.account.profile_done = true;
                }
                if !war {
                    // Frisch angemeldet: Handle holen (der Thread holt ihn
                    // nicht selbst), eigene Liste laden. Ein noch offenes
                    // Profil von vor der Anmeldung endet mit `NotLoggedIn`
                    // und wird ersetzt (seine Antwort zaehlt nicht mehr).
                    if display_name.is_none() && self.is_open() {
                        self.account.profile_req = Some(net.send(NetRequest::Profile));
                    }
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
        });
        // Lokale `remote_id` am eigenen Preset loeschen (Spec „Zurückziehen“).
        if let Some(c) = catalog {
            let req = next_req();
            c.list_presets(req);
            self.account.unlink.push((req, id.to_string()));
        }
    }

    /// `CatalogEvent::PresetsListed`: zu einem Zurueckziehen gehoerig ->
    /// `remote_id` an eigenen Presets mit dieser Server-ID loeschen.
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
        let (_, remote) = self.account.unlink.remove(i);
        let Some(c) = catalog else {
            return;
        };
        for p in presets {
            let eigen = matches!(p.origin, PresetOrigin::Own | PresetOrigin::Yaml);
            if eigen && p.remote.as_ref().is_some_and(|r| r.id == remote) {
                c.set_preset_remote(p.id, None, next_req());
            }
        }
    }

    /// `CatalogEvent::PresetFailed` fuer die Liste eines Zurueckziehens.
    pub fn on_presets_failed(&mut self, req: u64) {
        self.account.unlink.retain(|(r, _)| *r != req);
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
