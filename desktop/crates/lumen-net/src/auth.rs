//! Anmelden in der App (Spec „Konto in der App“, M4–M7): OAuth2 Authorization Code + PKCE S256 ueber
//! den System-Browser und einen Loopback-Empfaenger, Refresh-Token im Schluesselbund, Access-Token nur
//! im Speicher. Lebt vollstaendig im Thread `lumen-net`; damit laeuft hoechstens ein Refresh gleichzeitig
//! (Keycloak rotiert Refresh-Tokens, `refreshTokenMaxReuse` 0).
//!
//! Tokens stehen nur in [`Secret`]: `Debug` zeigt nie den Inhalt, kein Token landet in Fehlern,
//! Ereignissen, Logs, `settings.toml` oder im Katalog.

use std::fmt;
use std::time::{Duration, Instant};

use serde::Deserialize;
use thiserror::Error;

use crate::browser::BrowserOpener;
use crate::client::{Client, ServerUrl};
use crate::error::NetError;
use crate::loopback::{CallbackResult, Loopback};
use crate::pkce::{Pkce, random_urlsafe};
use crate::token_store::TokenStore;
use crate::wire::Profile;
use crate::worker::NetEvent;

/// Keycloak-Client der App (public, PKCE S256 Pflicht, kein ROPC).
pub const CLIENT_ID: &str = "lumen-desktop";
/// `offline_access` liefert einen Offline-Refresh-Token (30 Tage Leerlauf, 90 Tage hoechstens, M6).
pub const SCOPE: &str = "openid offline_access";
/// OIDC-Discovery relativ zur Server-URL (Keycloak hinter `/auth`).
pub const DISCOVERY_PATH: &str = "/auth/realms/lumen/.well-known/openid-configuration";
/// Abbruch der Anmeldung ohne Callback.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Access-Token gilt etwas kuerzer als vom Server angegeben (Uhrversatz, Laufzeit).
const ACCESS_MARGIN: Duration = Duration::from_secs(30);
/// Ohne `expires_in`: kurz annehmen.
const ACCESS_DEFAULT: Duration = Duration::from_secs(60);

/// Geheimer Wert (Token, Code, Verifier). `Debug` verbirgt den Inhalt.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub(crate) fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// Anmeldestand fuer die Konto-Leiste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountState {
    LoggedOut,
    /// Browser ist offen, der Empfaenger wartet auf den Callback.
    LoggingIn,
    /// `display_name` = Handle aus dem Profil, nie E-Mail; `None` zeigt die App als „Angemeldet“.
    /// `persistent` = `false`: „Anmeldung wird nicht gespeichert.“ (M7.1).
    /// `account` = Konto-Merkmal ([`account_key`]), sobald das Profil bekannt ist; kein Token,
    /// keine E-Mail, kein Token-Claim.
    LoggedIn {
        display_name: Option<String>,
        persistent: bool,
        account: Option<String>,
    },
}

/// Stabiles Konto-Merkmal (Ruling R15): hex(SHA-256(Server-Ursprung, `"\n"`, Profil-ID)). Die
/// Profil-ID ist die Konto-ID des Servers (je Keycloak-Konto genau eine); der Ursprung trennt
/// gleiche IDs verschiedener Server. Die App merkt es an eigenen veroeffentlichten Presets.
pub fn account_key(server: &ServerUrl, profile_id: uuid::Uuid) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("{}\n{profile_id}", server.origin()).as_bytes());
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hinweis zu einem Wechsel des Anmeldestands (Text fuer den Nutzer).
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum AccountNotice {
    /// Refresh abgelehnt oder API 401: abgemeldet.
    #[error("Bitte erneut anmelden.")]
    ReloginRequired,
    /// Abmelden: Widerruf bei Keycloak gescheitert, lokal trotzdem geloescht (M7.2).
    #[error(
        "Abgemeldet. Der Server war nicht erreichbar, die Anmeldung wurde nur auf diesem Gerät gelöscht."
    )]
    RevokeFailed,
    /// Im Browser abgebrochen oder von Keycloak abgelehnt.
    #[error("Anmeldung abgebrochen.")]
    LoginCancelled,
    /// Kein Callback innerhalb von 5 Minuten.
    #[error("Anmeldung abgebrochen: keine Antwort nach 5 Minuten.")]
    LoginTimeout,
    /// Callback mit falschem `state` oder Token-Austausch abgelehnt.
    #[error("Anmeldung fehlgeschlagen. Bitte versuche es erneut.")]
    LoginRejected,
    #[error("Browser konnte nicht geöffnet werden.")]
    BrowserFailed,
    /// Netz- oder Serverfehler waehrend der Anmeldung.
    #[error("{0}")]
    LoginFailed(NetError),
}

/// Liefert den Store beim ersten Konto-Auftrag (Schluesselbund nie beim Start beruehren).
pub type StoreFactory = Box<dyn FnOnce(&ServerUrl) -> Box<dyn TokenStore> + Send>;

/// Endpunkte aus der OIDC-Discovery.
#[derive(Deserialize)]
struct Discovery {
    authorization_endpoint: String,
    token_endpoint: String,
    revocation_endpoint: Option<String>,
}

struct Oidc {
    authorize: String,
    token: String,
    revoke: Option<String>,
}

/// Token-Antwort von Keycloak. Bewusst ohne `Debug`.
#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

struct Access {
    token: Secret,
    valid_until: Instant,
}

struct PendingLogin {
    id: u64,
    loopback: Loopback,
    verifier: Secret,
    redirect_uri: String,
}

/// Zustand des Kontos im Thread `lumen-net`.
pub(crate) struct Account {
    server: ServerUrl,
    store_factory: Option<StoreFactory>,
    store: Option<Box<dyn TokenStore>>,
    browser: Box<dyn BrowserOpener>,
    refresh: Option<Secret>,
    access: Option<Access>,
    persistent: bool,
    display_name: Option<String>,
    /// Konto-Merkmal aus dem Profil (`None` bis zum ersten Profil).
    account_key: Option<String>,
    oidc: Option<Oidc>,
    login: Option<PendingLogin>,
    next_login: u64,
    pub(crate) login_timeout: Duration,
}

/// Zustellt das Ergebnis des Empfaengers an den Thread `lumen-net` (Login-Nummer, Ergebnis).
pub(crate) type Deliver = Box<dyn FnOnce(CallbackResult) + Send>;

impl Account {
    pub(crate) fn new(
        server: ServerUrl,
        store: StoreFactory,
        browser: Box<dyn BrowserOpener>,
    ) -> Self {
        Self {
            server,
            store_factory: Some(store),
            store: None,
            browser,
            refresh: None,
            access: None,
            persistent: false,
            display_name: None,
            account_key: None,
            oidc: None,
            login: None,
            next_login: 1,
            login_timeout: LOGIN_TIMEOUT,
        }
    }

    /// Oeffnet den Store beim ersten Bedarf und liest das gespeicherte Refresh-Token.
    fn ensure_loaded(&mut self) {
        if let Some(factory) = self.store_factory.take() {
            let store = factory(&self.server);
            self.refresh = store.load().map(Secret::new);
            self.persistent = store.persistent();
            self.store = Some(store);
        }
    }

    pub(crate) fn state(&self) -> AccountState {
        if self.login.is_some() {
            AccountState::LoggingIn
        } else if self.refresh.is_some() {
            AccountState::LoggedIn {
                display_name: self.display_name.clone(),
                persistent: self.persistent,
                account: self.account_key.clone(),
            }
        } else {
            AccountState::LoggedOut
        }
    }

    fn emit_state(&self, emit: &mut dyn FnMut(NetEvent), notice: Option<AccountNotice>) {
        emit(NetEvent::LoginState {
            state: self.state(),
            notice,
        });
    }

    /// Testhaken: Access-Token gilt als abgelaufen.
    pub(crate) fn expire_access(&mut self) {
        if let Some(a) = self.access.as_mut() {
            a.valid_until = Instant::now();
        }
    }

    fn oidc(&mut self, client: &Client) -> Result<&Oidc, NetError> {
        if self.oidc.is_none() {
            let url = format!("{}{DISCOVERY_PATH}", self.server.as_str());
            let d: Discovery = client.get_absolute_json(&url)?;
            let fremd = !client.same_origin(&d.authorization_endpoint)
                || !client.same_origin(&d.token_endpoint)
                || d.revocation_endpoint
                    .as_deref()
                    .is_some_and(|r| !client.same_origin(r));
            if fremd {
                return Err(NetError::Invalid(
                    "Anmeldedienst liegt nicht auf dem Marketplace-Server.".to_string(),
                ));
            }
            self.oidc = Some(Oidc {
                authorize: d.authorization_endpoint,
                token: d.token_endpoint,
                revoke: d.revocation_endpoint,
            });
        }
        Ok(self.oidc.as_ref().expect("gerade gesetzt"))
    }

    fn cancel_login(&mut self) {
        if let Some(l) = self.login.take() {
            l.loopback.cancel();
        }
    }

    /// Bricht eine laufende Anmeldung ab (Ende des Threads).
    pub(crate) fn shutdown(&mut self) {
        self.cancel_login();
    }

    /// Startet die Anmeldung: Discovery, PKCE, Empfaenger auf `127.0.0.1`, Browser.
    pub(crate) fn begin_login(
        &mut self,
        client: &Client,
        make_deliver: &dyn Fn(u64) -> Deliver,
        emit: &mut dyn FnMut(NetEvent),
    ) {
        self.ensure_loaded();
        self.cancel_login();
        let authorize = match self.oidc(client) {
            Ok(o) => o.authorize.clone(),
            Err(e) => {
                self.emit_state(emit, Some(AccountNotice::LoginFailed(e)));
                return;
            }
        };
        let pkce = Pkce::new();
        let state = random_urlsafe(32);
        let id = self.next_login;
        self.next_login += 1;
        let loopback = match Loopback::start(state.clone(), self.login_timeout, make_deliver(id)) {
            Ok(l) => l,
            Err(_) => {
                self.emit_state(
                    emit,
                    Some(AccountNotice::LoginFailed(NetError::Invalid(
                        "Anmeldung konnte nicht gestartet werden.".to_string(),
                    ))),
                );
                return;
            }
        };
        let redirect_uri = format!("http://127.0.0.1:{}/callback", loopback.port);
        let trenner = if authorize.contains('?') { '&' } else { '?' };
        let url = format!(
            "{authorize}{trenner}response_type=code&client_id={}&redirect_uri={}&scope={}&state={}\
             &code_challenge={}&code_challenge_method=S256",
            form_encode(CLIENT_ID),
            form_encode(&redirect_uri),
            form_encode(SCOPE),
            form_encode(&state),
            form_encode(&pkce.challenge),
        );
        if self.browser.open(&url).is_err() {
            loopback.cancel();
            self.emit_state(emit, Some(AccountNotice::BrowserFailed));
            return;
        }
        self.login = Some(PendingLogin {
            id,
            loopback,
            verifier: pkce.verifier,
            redirect_uri,
        });
        self.emit_state(emit, None);
    }

    /// Ergebnis des Empfaengers. Veraltete Anmeldungen (abgebrochen, ersetzt) werden ignoriert.
    pub(crate) fn finish_login(
        &mut self,
        client: &Client,
        login_id: u64,
        result: CallbackResult,
        emit: &mut dyn FnMut(NetEvent),
    ) {
        if self.login.as_ref().is_none_or(|l| l.id != login_id) {
            return;
        }
        let login = self.login.take().expect("gerade geprueft");
        let code = match result {
            CallbackResult::Code(code) => code,
            CallbackResult::Denied | CallbackResult::Cancelled => {
                self.emit_state(emit, Some(AccountNotice::LoginCancelled));
                return;
            }
            CallbackResult::BadState => {
                self.emit_state(emit, Some(AccountNotice::LoginRejected));
                return;
            }
            CallbackResult::Timeout => {
                self.emit_state(emit, Some(AccountNotice::LoginTimeout));
                return;
            }
        };
        let token_url = match self.oidc(client) {
            Ok(o) => o.token.clone(),
            Err(e) => {
                self.emit_state(emit, Some(AccountNotice::LoginFailed(e)));
                return;
            }
        };
        let antwort = client.post_form(
            &token_url,
            &[
                ("grant_type", "authorization_code"),
                ("code", code.expose()),
                ("redirect_uri", &login.redirect_uri),
                ("client_id", CLIENT_ID),
                ("code_verifier", login.verifier.expose()),
            ],
        );
        let tokens = match antwort {
            Ok((200, body)) => match serde_json::from_slice::<TokenAnswer>(&body) {
                Ok(t) if t.refresh_token.as_deref().is_some_and(|r| !r.is_empty()) => t,
                _ => {
                    self.emit_state(emit, Some(AccountNotice::LoginRejected));
                    return;
                }
            },
            Ok(_) => {
                self.emit_state(emit, Some(AccountNotice::LoginRejected));
                return;
            }
            Err(e) => {
                self.emit_state(emit, Some(AccountNotice::LoginFailed(e)));
                return;
            }
        };
        self.display_name = None;
        self.account_key = None;
        let altes = self.refresh.take();
        self.take_tokens(tokens);
        // Anmeldung ueber eine bestehende: altes Refresh-Token bestmoeglich widerrufen; ein Fehler
        // aendert nichts an der neuen Anmeldung.
        if let Some(alt) = altes.filter(|alt| Some(alt) != self.refresh.as_ref()) {
            let _ = self.revoke(client, &alt);
        }
        // Anzeigename = Handle; ohne Handle oder bei Fehler zeigt die App „Angemeldet“.
        if let Ok(p) = self.with_auth(client, emit, fetch_profile) {
            self.display_name = p.handle;
            self.account_key = Some(account_key(&self.server, p.id));
        }
        if self.refresh.is_some() {
            self.emit_state(emit, None);
        }
    }

    /// Uebernimmt eine Token-Antwort; ein neues Refresh-Token (Rotation) geht sofort in den Store.
    fn take_tokens(&mut self, t: TokenAnswer) {
        let gueltig = t
            .expires_in
            .map_or(ACCESS_DEFAULT, Duration::from_secs)
            .saturating_sub(ACCESS_MARGIN);
        self.access = Some(Access {
            token: Secret::new(t.access_token),
            valid_until: Instant::now() + gueltig,
        });
        if let Some(r) = t.refresh_token.filter(|r| !r.is_empty()) {
            let r = Secret::new(r);
            self.persistent = match self.store.as_ref() {
                Some(s) => match s.save(r.expose()) {
                    Ok(()) => s.persistent(),
                    Err(_) => {
                        // Nach einer Rotation ist das gespeicherte Token tot: Eintrag loeschen,
                        // die Anmeldung gilt nur noch im Speicher.
                        s.clear();
                        false
                    }
                },
                None => false,
            };
            self.refresh = Some(r);
        }
    }

    /// Lokal abmelden: Store, Refresh- und Access-Token weg.
    fn clear_local(&mut self) -> Option<Secret> {
        if let Some(s) = self.store.as_ref() {
            s.clear();
        }
        self.access = None;
        self.display_name = None;
        self.account_key = None;
        self.refresh.take()
    }

    /// Refresh (serialisiert, weil nur dieser Thread ihn ausfuehrt). Abgelehnt = abgemeldet.
    fn refresh(
        &mut self,
        client: &Client,
        emit: &mut dyn FnMut(NetEvent),
    ) -> Result<Secret, NetError> {
        let Some(refresh) = self.refresh.clone() else {
            return Err(NetError::NotLoggedIn);
        };
        let token_url = self.oidc(client)?.token.clone();
        let antwort = client.post_form(
            &token_url,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh.expose()),
                ("client_id", CLIENT_ID),
            ],
        )?;
        match antwort {
            (200, body) => {
                let t: TokenAnswer = serde_json::from_slice(&body).map_err(|_| {
                    NetError::Invalid(crate::error::TEXT_INVALID_ANSWER.to_string())
                })?;
                let vorher = self.persistent;
                self.take_tokens(t);
                if vorher != self.persistent {
                    self.emit_state(emit, None);
                }
                Ok(self.access.as_ref().expect("gerade gesetzt").token.clone())
            }
            (401, _) => Err(self.reject(emit)),
            (400, body) if oauth_error(&body).as_deref() == Some("invalid_grant") => {
                Err(self.reject(emit))
            }
            (status, body) => Err(NetError::from_status(status, &body)),
        }
    }

    /// Fuehrt einen Konto-Aufruf aus: gueltiger Access-Token (sonst ein Refresh), bei 401 genau ein
    /// Refresh und ein zweiter Versuch; danach 401 = abgemeldet.
    pub(crate) fn with_auth<T>(
        &mut self,
        client: &Client,
        emit: &mut dyn FnMut(NetEvent),
        f: impl Fn(&Client, &Secret) -> Result<T, NetError>,
    ) -> Result<T, NetError> {
        self.ensure_loaded();
        if self.refresh.is_none() {
            return Err(NetError::NotLoggedIn);
        }
        let gueltig = self
            .access
            .as_ref()
            .filter(|a| Instant::now() < a.valid_until)
            .map(|a| a.token.clone());
        let (token, frisch) = match gueltig {
            Some(t) => (t, false),
            None => (self.refresh(client, emit)?, true),
        };
        match f(client, &token) {
            Err(NetError::Unauthorized) if !frisch => {
                self.access = None;
                let token = self.refresh(client, emit)?;
                match f(client, &token) {
                    Err(NetError::Unauthorized) => Err(self.reject(emit)),
                    r => r,
                }
            }
            Err(NetError::Unauthorized) => Err(self.reject(emit)),
            r => r,
        }
    }

    fn reject(&mut self, emit: &mut dyn FnMut(NetEvent)) -> NetError {
        self.clear_local();
        self.emit_state(emit, Some(AccountNotice::ReloginRequired));
        NetError::Unauthorized
    }

    /// Meldet den aktuellen Stand (z. B. nach `Profile` ohne Anmeldung).
    pub(crate) fn announce(&mut self, emit: &mut dyn FnMut(NetEvent)) {
        self.ensure_loaded();
        self.emit_state(emit, None);
    }

    /// Uebernimmt Handle und Konto-Merkmal aus einer Profil-Antwort; meldet den Stand nur bei
    /// einer Aenderung (`announce` meldet immer).
    pub(crate) fn note_profile(&mut self, p: &Profile, emit: &mut dyn FnMut(NetEvent)) {
        if self.refresh.is_none() {
            return;
        }
        let key = Some(account_key(&self.server, p.id));
        if self.display_name != p.handle || self.account_key != key {
            self.display_name = p.handle.clone();
            self.account_key = key;
            self.emit_state(emit, None);
        }
    }

    /// Vor Konto-Aufrufen, deren Antwort einem Konto zugeordnet wird (eigene Liste,
    /// Veroeffentlichen): Profil holen, falls das Konto-Merkmal noch fehlt (gespeicherte
    /// Anmeldung). Fehler hier aendern nichts; der eigentliche Aufruf meldet sie.
    pub(crate) fn ensure_account_key(&mut self, client: &Client, emit: &mut dyn FnMut(NetEvent)) {
        self.ensure_loaded();
        if self.refresh.is_none() || self.account_key.is_some() {
            return;
        }
        if let Ok(p) = self.with_auth(client, emit, fetch_profile) {
            self.note_profile(&p, emit);
        }
    }

    /// Widerruft ein Refresh-Token bei Keycloak; `true` bei 2xx.
    fn revoke(&mut self, client: &Client, token: &Secret) -> bool {
        let url = match self.oidc(client) {
            Ok(Oidc {
                revoke: Some(url), ..
            }) => url.clone(),
            _ => return false,
        };
        matches!(
            client.post_form(
                &url,
                &[
                    ("token", token.expose()),
                    ("token_type_hint", "refresh_token"),
                    ("client_id", CLIENT_ID),
                ],
            ),
            Ok((200..=299, _))
        )
    }

    /// Beendet eine laufende Browser-Anmeldung, ohne ein bestehendes Konto abzumelden.
    pub(crate) fn cancel_pending_login(&mut self, emit: &mut dyn FnMut(NetEvent)) {
        self.ensure_loaded();
        self.cancel_login();
        self.emit_state(emit, None);
    }

    /// Abmelden (M7.2): lokal loeschen, dann bei Keycloak widerrufen; scheitert der Widerruf, bleibt
    /// es abgemeldet und die App bekommt [`AccountNotice::RevokeFailed`].
    pub(crate) fn logout(&mut self, client: &Client, emit: &mut dyn FnMut(NetEvent)) {
        self.ensure_loaded();
        self.cancel_login();
        let Some(refresh) = self.clear_local() else {
            self.emit_state(emit, None);
            return;
        };
        let widerrufen = self.revoke(client, &refresh);
        let notice = (!widerrufen).then_some(AccountNotice::RevokeFailed);
        self.emit_state(emit, notice);
    }
}

/// Feld `error` einer OAuth-Fehlerantwort (RFC 6749 5.2).
fn oauth_error(body: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct OAuthError {
        error: String,
    }
    serde_json::from_slice::<OAuthError>(body)
        .ok()
        .map(|e| e.error)
}

pub(crate) fn fetch_profile(client: &Client, token: &Secret) -> Result<Profile, NetError> {
    client.authed_json(
        crate::client::Method::Get,
        "/api/v1/auth/me/profile",
        token,
        None,
    )
}

/// `application/x-www-form-urlencoded`-Kodierung eines Werts (nur unreservierte Zeichen bleiben).
pub(crate) fn form_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_debug_verbirgt_inhalt() {
        let s = Secret::new("geheim-123");
        assert_eq!(format!("{s:?}"), "Secret(***)");
        assert_eq!(s.expose(), "geheim-123");
    }

    #[test]
    fn form_kodierung() {
        assert_eq!(
            form_encode("openid offline_access"),
            "openid%20offline_access"
        );
        assert_eq!(
            form_encode("http://127.0.0.1:1/callback"),
            "http%3A%2F%2F127.0.0.1%3A1%2Fcallback"
        );
    }
}
