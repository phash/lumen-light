//! Anmelden per PKCE/Loopback, Token-Erneuerung, Abmelden und Konto-Aufrufe gegen einen Testserver,
//! der Keycloak und die API spielt (Spec „Konto in der App“, „Tests und Gates“). Der Browser ist ein
//! Ersatz, der dem Authorize-Redirect selbst folgt; der Schluesselbund ist eine Attrappe.

#[path = "common/fake_slot.rs"]
mod fake_slot;
#[path = "common/testserver.rs"]
mod testserver;

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fake_slot::FakeSlot;
use lumen_net::wire::PublishRequest;
use lumen_net::{
    AccountNotice, AccountSetup, AccountState, BrowserOpener, CLIENT_ID, KeyringStore,
    LOGIN_TIMEOUT, Net, NetError, NetEvent, NetRequest, ServerUrl, Sort, challenge_s256,
};
use semver::Version;
use testserver::{Anfrage, Antwort, TestServer, dekodiere};
use uuid::Uuid;

const DETAIL: &str = include_str!("../../../../schemas/fixtures/marketplace/detail.json");
const LIST: &str = include_str!("../../../../schemas/fixtures/marketplace/list.json");
const DOWNLOAD: &str = include_str!("../../../../schemas/fixtures/marketplace/download.json");
const META: &str = include_str!("../../../../schemas/fixtures/marketplace/meta.json");
const PUBLISH: &str = include_str!("../../../../schemas/fixtures/marketplace/publish-request.json");
const ID: &str = "3f2b8c1e-5a47-4d0e-9b6a-7c1d2e4f8a90";
const JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0xFF, 0xD9,
];
const CODE: &str = "auth-code-1";
const OIDC: &str = "/auth/realms/lumen/protocol/openid-connect";

/// Zustand des gespielten Keycloak.
#[derive(Default)]
struct Kc {
    challenge: Mutex<Option<String>>,
    /// Erneuerungen per Refresh-Token.
    refreshes: AtomicUsize,
    /// Austausch Code -> Token.
    exchanges: AtomicUsize,
    reject_refresh: AtomicBool,
    /// Gueltiges Refresh-Token (Rotation) und gueltige Access-Tokens.
    refresh: Mutex<Option<String>>,
    access: Mutex<Vec<String>>,
    generation: AtomicUsize,
    revoked: Mutex<Vec<Anfrage>>,
    /// Token-Endpunkt auf fremdem Ursprung (Discovery-Pruefung).
    fremder_token_endpunkt: AtomicBool,
    /// Refresh antwortet 400 ohne `invalid_grant` (z. B. Proxy), Token bleibt gueltig.
    refresh_400_proxy: AtomicBool,
    /// Widerruf antwortet 500.
    revoke_scheitert: AtomicBool,
    /// Profil ohne Handle (`handle: null`).
    ohne_handle: AtomicBool,
    /// Liste antwortet erst nach 400 ms (Warteschlange vor Konto-Auftraegen).
    liste_langsam: AtomicBool,
    /// Veroeffentlichen antwortet erst nach 700 ms.
    publish_langsam: AtomicBool,
}

impl Kc {
    fn tokens(&self) -> String {
        let n = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let at = format!("geheimer-access-{n}-x7");
        let rt = format!("geheimer-refresh-{n}-x7");
        self.access.lock().expect("lock").push(at.clone());
        *self.refresh.lock().expect("lock") = Some(rt.clone());
        format!(
            r#"{{"access_token":"{at}","refresh_token":"{rt}","expires_in":300,"token_type":"Bearer"}}"#
        )
    }

    fn access_ok(&self, a: &Anfrage) -> bool {
        a.kopf("authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| self.access.lock().expect("lock").iter().any(|x| x == t))
    }

    fn route(&self, a: &Anfrage) -> Antwort {
        let host = a.kopf("host").unwrap_or("127.0.0.1").to_string();
        let (pfad, _) = a.ziel.split_once('?').unwrap_or((a.ziel.as_str(), ""));
        let konto = |ok: Antwort| {
            if self.access_ok(a) {
                ok
            } else {
                Antwort::json(401, r#"{"detail":"Not authenticated"}"#)
            }
        };
        match (a.methode.as_str(), pfad) {
            ("GET", "/auth/realms/lumen/.well-known/openid-configuration") => {
                let token_host = if self.fremder_token_endpunkt.load(Ordering::SeqCst) {
                    "evil.example.org".to_string()
                } else {
                    host.clone()
                };
                Antwort::json(
                    200,
                    &format!(
                        r#"{{"issuer":"http://{host}/auth/realms/lumen",
                        "authorization_endpoint":"http://{host}{OIDC}/auth",
                        "token_endpoint":"http://{token_host}{OIDC}/token",
                        "revocation_endpoint":"http://{host}{OIDC}/revoke"}}"#
                    ),
                )
            }
            ("POST", p) if p == format!("{OIDC}/token") => self.token(a),
            ("POST", p) if p == format!("{OIDC}/revoke") => {
                self.revoked.lock().expect("lock").push(a.clone());
                if self.revoke_scheitert.load(Ordering::SeqCst) {
                    Antwort::bytes(500, "text/plain", b"")
                } else {
                    Antwort::bytes(200, "text/plain", b"")
                }
            }
            ("GET", "/api/v1/auth/me/profile") if self.ohne_handle.load(Ordering::SeqCst) => {
                konto(Antwort::json(
                    200,
                    r#"{"id":"0b6d4c9e-1111-4222-8333-944455556666","handle":null,"bio":null}"#,
                ))
            }
            ("GET", "/api/v1/auth/me/profile") => konto(Antwort::json(
                200,
                r#"{"id":"0b6d4c9e-1111-4222-8333-944455556666","handle":"anna","bio":null}"#,
            )),
            ("PATCH", "/api/v1/auth/me/profile") => konto(Antwort::json(
                200,
                r#"{"id":"0b6d4c9e-1111-4222-8333-944455556666","handle":"neu-name","bio":null}"#,
            )),
            ("GET", "/api/v1/auth/me/published-presets") => konto(Antwort::json(200, "[]")),
            ("POST", "/api/v1/marketplace/presets")
                if self.publish_langsam.load(Ordering::SeqCst) =>
            {
                Antwort::Verzoegert(
                    Duration::from_millis(700),
                    Box::new(konto(Antwort::json(201, DETAIL))),
                )
            }
            ("POST", "/api/v1/marketplace/presets") => konto(Antwort::json(201, DETAIL)),
            ("DELETE", p) if p == format!("/api/v1/marketplace/presets/{ID}") => {
                konto(Antwort::bytes(204, "text/plain", b""))
            }
            ("POST", p) if p == format!("/api/v1/marketplace/presets/{ID}/report") => {
                konto(Antwort::bytes(204, "text/plain", b""))
            }
            ("GET", "/api/v1/meta") => Antwort::json(200, META),
            ("GET", "/api/v1/marketplace/presets") if self.liste_langsam.load(Ordering::SeqCst) => {
                Antwort::Verzoegert(
                    Duration::from_millis(400),
                    Box::new(Antwort::json(200, LIST)),
                )
            }
            ("GET", "/api/v1/marketplace/presets") => Antwort::json(200, LIST),
            ("GET", p) if p == format!("/api/v1/marketplace/presets/{ID}") => {
                Antwort::json(200, DETAIL)
            }
            ("GET", p) if p == format!("/api/v1/marketplace/presets/{ID}/download") => {
                Antwort::json(200, DOWNLOAD)
            }
            ("GET", p) if p.ends_with("/preview.jpg") => Antwort::bytes(200, "image/jpeg", JPEG),
            _ => Antwort::json(404, r#"{"detail":{"code":"not_found","message":"Fehlt."}}"#),
        }
    }

    fn token(&self, a: &Anfrage) -> Antwort {
        let abgelehnt = || Antwort::json(400, r#"{"error":"invalid_grant"}"#);
        if a.feld("client_id").as_deref() != Some(CLIENT_ID) {
            return Antwort::json(401, r#"{"error":"invalid_client"}"#);
        }
        match a.feld("grant_type").as_deref() {
            Some("authorization_code") => {
                self.exchanges.fetch_add(1, Ordering::SeqCst);
                let challenge = self.challenge.lock().expect("lock").clone();
                let verifier = a.feld("code_verifier").unwrap_or_default();
                let redirect_ok = a.feld("redirect_uri").is_some_and(|r| {
                    r.starts_with("http://127.0.0.1:") && r.ends_with("/callback")
                });
                if a.feld("code").as_deref() == Some(CODE)
                    && redirect_ok
                    && challenge.is_some_and(|c| c == challenge_s256(&verifier))
                {
                    Antwort::json(200, &self.tokens())
                } else {
                    abgelehnt()
                }
            }
            Some("refresh_token") => {
                self.refreshes.fetch_add(1, Ordering::SeqCst);
                if self.refresh_400_proxy.load(Ordering::SeqCst) {
                    return Antwort::bytes(400, "text/html", b"<html>Bad Request (Proxy)</html>");
                }
                let gueltig = self.refresh.lock().expect("lock").clone();
                if self.reject_refresh.load(Ordering::SeqCst)
                    || gueltig.is_none()
                    || a.feld("refresh_token") != gueltig
                {
                    return abgelehnt();
                }
                Antwort::json(200, &self.tokens())
            }
            _ => abgelehnt(),
        }
    }
}

/// Status und Body je Callback (`Err` = Verbindung abgelehnt/abgebrochen).
type Antworten = Arc<Mutex<Vec<io::Result<(u16, String)>>>>;

/// Verhalten des Browser-Ersatzes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Modus {
    /// Folgt dem Redirect mit Code und richtigem `state`.
    Folgen,
    /// Schickt einen falschen `state`.
    FalscherState,
    /// Schickt den Callback zweimal.
    Zweimal,
    /// Merkt sich nur die Adresse (kein Callback).
    NurMerken,
}

/// Browser-Ersatz: liest die Authorize-Adresse und schickt den Callback selbst an den Loopback.
#[derive(Clone)]
struct FollowRedirect {
    kc: Arc<Kc>,
    modus: Arc<Mutex<Modus>>,
    urls: Arc<Mutex<Vec<String>>>,
    /// Status je Callback (`Err` = Verbindung abgelehnt/abgebrochen), dazu der Body.
    antworten: Antworten,
}

impl FollowRedirect {
    fn new(kc: &Arc<Kc>, modus: Modus) -> Self {
        Self {
            kc: Arc::clone(kc),
            modus: Arc::new(Mutex::new(modus)),
            urls: Arc::default(),
            antworten: Arc::default(),
        }
    }

    /// Wartet auf `n` beantwortete Callbacks.
    fn warte_antworten(&self, n: usize) {
        let start = Instant::now();
        while self.antworten.lock().expect("lock").len() < n {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "Callback ohne Antwort"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn url(&self) -> String {
        self.urls
            .lock()
            .expect("lock")
            .last()
            .cloned()
            .expect("Browser geoeffnet")
    }
}

fn query(url: &str) -> Vec<(String, String)> {
    let q = url.split_once('?').map(|(_, q)| q).unwrap_or("");
    q.split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_string(), dekodiere(v)))
        .collect()
}

fn param(url: &str, name: &str) -> String {
    query(url)
        .into_iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
        .unwrap_or_else(|| panic!("{name} fehlt in {url}"))
}

/// Port aus `redirect_uri`.
fn port_von(url: &str) -> u16 {
    let r = param(url, "redirect_uri");
    let rest = r.strip_prefix("http://127.0.0.1:").expect("Loopback-IP");
    rest.trim_end_matches("/callback").parse().expect("Port")
}

/// Einfaches HTTP-GET ueber TCP (wie ein Browser).
fn http_get(addr: SocketAddr, ziel: &str) -> io::Result<(u16, String)> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        s,
        "GET {ziel} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )?;
    let mut text = String::new();
    s.read_to_string(&mut text)?;
    let status = text
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or_else(|| io::Error::other("keine HTTP-Antwort"))?;
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default();
    Ok((status, body))
}

impl BrowserOpener for FollowRedirect {
    fn open(&self, url: &str) -> io::Result<()> {
        self.urls.lock().expect("lock").push(url.to_string());
        *self.kc.challenge.lock().expect("lock") = Some(param(url, "code_challenge"));
        let modus = *self.modus.lock().expect("lock");
        if modus == Modus::NurMerken {
            return Ok(());
        }
        let port = port_von(url);
        let state = if modus == Modus::FalscherState {
            "falscher-state".to_string()
        } else {
            param(url, "state")
        };
        let ziel = format!("/callback?code={CODE}&state={state}&session_state=x");
        let mal = if modus == Modus::Zweimal { 2 } else { 1 };
        let antworten = Arc::clone(&self.antworten);
        std::thread::spawn(move || {
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            for _ in 0..mal {
                let r = http_get(addr, &ziel);
                antworten.lock().expect("lock").push(r);
            }
        });
        Ok(())
    }
}

struct Aufbau {
    server: TestServer,
    kc: Arc<Kc>,
    browser: FollowRedirect,
    slot: FakeSlot,
    net: Net,
}

fn aufbau_mit(modus: Modus, slot: FakeSlot) -> Aufbau {
    let kc = Arc::new(Kc::default());
    let kc_server = Arc::clone(&kc);
    let server = TestServer::start(move |a| kc_server.route(a));
    let browser = FollowRedirect::new(&kc, modus);
    let store_slot = slot.clone();
    let net = Net::spawn_with(
        ServerUrl::parse(&server.url()).expect("Loopback-URL"),
        Version::new(0, 1, 0),
        AccountSetup {
            store: Box::new(move |_| KeyringStore::open_or_memory_with(Box::new(store_slot))),
            browser: Box::new(browser.clone()),
        },
    );
    Aufbau {
        server,
        kc,
        browser,
        slot,
        net,
    }
}

fn aufbau(modus: Modus) -> Aufbau {
    aufbau_mit(modus, FakeSlot::da())
}

/// Sammelt Ereignisse, bis `fertig` zutrifft (hoechstens 10 s).
fn bis(net: &mut Net, fertig: impl Fn(&[NetEvent]) -> bool) -> Vec<NetEvent> {
    let start = Instant::now();
    let mut alle = Vec::new();
    while !fertig(&alle) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Zeit abgelaufen, bisher: {alle:?}"
        );
        alle.extend(net.poll());
        std::thread::sleep(Duration::from_millis(5));
    }
    alle
}

/// Letzter Stand ohne Konto-Merkmal (das prueft `konto_merkmal_*`).
fn letzter_zustand(e: &[NetEvent]) -> Option<(AccountState, Option<AccountNotice>)> {
    e.iter().rev().find_map(|e| match e {
        NetEvent::LoginState { state, notice } => Some((ohne_merkmal(state), notice.clone())),
        _ => None,
    })
}

fn ohne_merkmal(s: &AccountState) -> AccountState {
    match s {
        AccountState::LoggedIn {
            display_name,
            persistent,
            ..
        } => AccountState::LoggedIn {
            display_name: display_name.clone(),
            persistent: *persistent,
            account: None,
        },
        s => s.clone(),
    }
}

/// Konto-Merkmal des letzten Stands.
fn letztes_merkmal(e: &[NetEvent]) -> Option<String> {
    e.iter().rev().find_map(|e| match e {
        NetEvent::LoginState {
            state: AccountState::LoggedIn { account, .. },
            ..
        } => Some(account.clone()),
        NetEvent::LoginState { .. } => Some(None),
        _ => None,
    })?
}

/// Profil-ID des Testservers.
const PROFIL_ID: &str = "0b6d4c9e-1111-4222-8333-944455556666";

/// Erwartetes Merkmal, unabhaengig gerechnet: hex(SHA-256(Ursprung "\n" Profil-ID)).
fn merkmal(server: &str) -> String {
    use sha2::{Digest, Sha256};
    let url = ServerUrl::parse(server).expect("URL");
    let h = Sha256::digest(format!("{}\n{PROFIL_ID}", url.origin()).as_bytes());
    h.iter().map(|b| format!("{b:02x}")).collect()
}

fn ist_ende_der_anmeldung(e: &[NetEvent]) -> bool {
    letzter_zustand(e).is_some_and(|(s, n)| s != AccountState::LoggingIn || n.is_some())
}

/// Meldet an und liefert alle Ereignisse bis zum Ende der Anmeldung.
fn anmelden(a: &mut Aufbau) -> Vec<NetEvent> {
    a.net.send(NetRequest::Login);
    bis(&mut a.net, ist_ende_der_anmeldung)
}

fn angemeldet(persistent: bool) -> AccountState {
    AccountState::LoggedIn {
        display_name: Some("anna".into()),
        persistent,
        account: None,
    }
}

fn publish_request() -> PublishRequest {
    serde_json::from_str(PUBLISH).expect("Fixture")
}

#[test]
fn pkce_s256_challenge_korrekt() {
    // RFC 7636 Anhang B.
    assert_eq!(
        challenge_s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}

#[test]
fn login_erfolgreich_speichert_refresh() {
    let mut a = aufbau(Modus::Folgen);
    let e = anmelden(&mut a);
    assert!(
        matches!(
            e.first(),
            Some(NetEvent::LoginState {
                state: AccountState::LoggingIn,
                notice: None
            })
        ),
        "{e:?}"
    );
    assert_eq!(letzter_zustand(&e), Some((angemeldet(true), None)));
    assert_eq!(a.slot.wert().as_deref(), Some("geheimer-refresh-1-x7"));
    assert_eq!(a.kc.exchanges.load(Ordering::SeqCst), 1);

    let url = a.browser.url();
    assert!(
        url.starts_with(&format!("{}{OIDC}/auth?", a.server.url())),
        "{url}"
    );
    assert_eq!(param(&url, "response_type"), "code");
    assert_eq!(param(&url, "client_id"), "lumen-desktop");
    assert_eq!(param(&url, "scope"), "openid offline_access");
    assert_eq!(param(&url, "code_challenge_method"), "S256");
    assert_eq!(param(&url, "code_challenge").len(), 43);
    assert!(param(&url, "state").len() >= 43, "state mit 256 bit");
    assert!(
        param(&url, "redirect_uri").starts_with("http://127.0.0.1:")
            && param(&url, "redirect_uri").ends_with("/callback")
    );

    a.browser.warte_antworten(1);
    let antworten = a.browser.antworten.lock().expect("lock");
    let (status, body) = antworten[0].as_ref().expect("Callback beantwortet");
    assert_eq!(*status, 200);
    assert!(
        body.contains("Anmeldung abgeschlossen, du kannst zur App zurück."),
        "{body}"
    );
}

#[test]
fn falscher_state_abgelehnt_nichts_gespeichert() {
    let mut a = aufbau(Modus::FalscherState);
    let e = anmelden(&mut a);
    assert_eq!(
        letzter_zustand(&e),
        Some((AccountState::LoggedOut, Some(AccountNotice::LoginRejected)))
    );
    assert_eq!(a.slot.wert(), None);
    assert_eq!(
        a.kc.exchanges.load(Ordering::SeqCst),
        0,
        "kein Token-Austausch"
    );
    a.browser.warte_antworten(1);
    let antworten = a.browser.antworten.lock().expect("lock");
    assert_eq!(antworten[0].as_ref().expect("Antwort").0, 400);
    // Port ist danach frei.
    let port = port_von(&a.browser.url());
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn zweiter_callback_abgelehnt() {
    let mut a = aufbau(Modus::Zweimal);
    let e = anmelden(&mut a);
    assert_eq!(letzter_zustand(&e), Some((angemeldet(true), None)));
    a.browser.warte_antworten(2);
    let antworten = a.browser.antworten.lock().expect("lock");
    assert_eq!(antworten[0].as_ref().expect("erster Callback").0, 200);
    assert!(
        !matches!(antworten[1], Ok((200, _))),
        "zweiter Callback darf nicht angenommen werden: {:?}",
        antworten[1]
    );
    assert_eq!(
        a.kc.exchanges.load(Ordering::SeqCst),
        1,
        "genau ein Austausch"
    );
}

#[test]
fn timeout_5_min_gibt_port_frei() {
    assert_eq!(LOGIN_TIMEOUT, Duration::from_secs(300));
    let mut a = aufbau(Modus::NurMerken);
    a.net.__set_login_timeout(Duration::from_millis(300));
    let start = Instant::now();
    let e = anmelden(&mut a);
    assert!(start.elapsed() >= Duration::from_millis(250));
    assert_eq!(
        letzter_zustand(&e),
        Some((AccountState::LoggedOut, Some(AccountNotice::LoginTimeout)))
    );
    let port = port_von(&a.browser.url());
    // Callback nach dem Zeitlimit kommt nicht mehr an, der Port ist frei.
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    TcpListener::bind(("127.0.0.1", port)).expect("Port wieder frei");
    assert_eq!(a.slot.wert(), None);
}

#[test]
fn loopback_bindet_nur_127_0_0_1() {
    let mut a = aufbau(Modus::NurMerken);
    a.net.send(NetRequest::Login);
    let e = bis(&mut a.net, |e| letzter_zustand(e).is_some());
    assert_eq!(letzter_zustand(&e), Some((AccountState::LoggingIn, None)));
    let url = a.browser.url();
    let port = port_von(&url);
    assert!(port > 0);
    // Erreichbar ueber 127.0.0.1 ...
    drop(TcpStream::connect(("127.0.0.1", port)).expect("127.0.0.1 erreichbar"));
    // ... nicht ueber IPv6-Loopback ...
    assert!(
        TcpStream::connect_timeout(
            &SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port)),
            Duration::from_secs(3)
        )
        .is_err()
    );
    // ... und (Linux: ganzes 127/8 ist lokal) nicht ueber eine andere Loopback-Adresse.
    #[cfg(target_os = "linux")]
    assert!(TcpStream::connect(("127.0.0.2", port)).is_err());

    a.net.send(NetRequest::Logout);
    let e = bis(&mut a.net, |e| {
        letzter_zustand(e).is_some_and(|(s, _)| s == AccountState::LoggedOut)
    });
    assert_eq!(letzter_zustand(&e), Some((AccountState::LoggedOut, None)));
    let start = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "Port bleibt offen"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn zwei_aufrufe_gleichzeitig_ein_refresh() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    assert_eq!(a.kc.refreshes.load(Ordering::SeqCst), 0);
    a.net.__expire_access();
    let r1 = a.net.send(NetRequest::Publish {
        preset: publish_request(),
        preview_jpeg: JPEG.to_vec(),
    });
    let r2 = a.net.send(NetRequest::Publish {
        preset: publish_request(),
        preview_jpeg: JPEG.to_vec(),
    });
    let e = bis(&mut a.net, |e| {
        e.iter()
            .filter(|e| matches!(e, NetEvent::Published { .. }))
            .count()
            == 2
    });
    let mut ids = Vec::new();
    for ev in e {
        if let NetEvent::Published { request_id, result } = ev {
            ids.push(request_id);
            assert_eq!(result.expect("veroeffentlicht").id.to_string(), ID);
        }
    }
    assert_eq!(ids, vec![r1, r2]);
    assert_eq!(
        a.kc.refreshes.load(Ordering::SeqCst),
        1,
        "genau ein Refresh"
    );
    assert_eq!(
        a.slot.wert().as_deref(),
        Some("geheimer-refresh-2-x7"),
        "rotiertes Refresh-Token gespeichert"
    );
}

#[test]
fn api_401_ein_refresh_dann_wiederholung() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    // Server verwirft den Access-Token (z. B. Sitzung neu): 401, dann ein Refresh und ein zweiter Versuch.
    a.kc.access.lock().expect("lock").clear();
    a.net.send(NetRequest::MyPublished);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    });
    let liste = e
        .into_iter()
        .find_map(|e| match e {
            NetEvent::MyPublished { result, .. } => Some(result),
            _ => None,
        })
        .expect("Antwort");
    assert_eq!(liste.expect("Liste"), vec![]);
    assert_eq!(a.kc.refreshes.load(Ordering::SeqCst), 1);
}

#[test]
fn refresh_abgelehnt_abgemeldet_hinweis() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    a.kc.reject_refresh.store(true, Ordering::SeqCst);
    a.net.__expire_access();
    a.net.send(NetRequest::MyPublished);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    });
    assert_eq!(
        letzter_zustand(&e),
        Some((
            AccountState::LoggedOut,
            Some(AccountNotice::ReloginRequired)
        ))
    );
    assert_eq!(
        AccountNotice::ReloginRequired.to_string(),
        "Bitte erneut anmelden."
    );
    let fehler = e
        .iter()
        .find_map(|e| match e {
            NetEvent::MyPublished { result, .. } => result.clone().err(),
            _ => None,
        })
        .expect("Fehler");
    assert_eq!(fehler, NetError::Unauthorized);
    assert_eq!(a.slot.wert(), None, "Schluesselbund geleert");

    // Danach kein Netz mehr fuer Konto-Aufrufe.
    let vorher = a.server.anfragen().len();
    a.net
        .send(NetRequest::Withdraw(Uuid::parse_str(ID).expect("uuid")));
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::Withdrawn { .. }))
    });
    assert!(e.iter().any(|e| matches!(
        e,
        NetEvent::Withdrawn {
            result: Err(NetError::NotLoggedIn),
            ..
        }
    )));
    assert_eq!(a.server.anfragen().len(), vorher);
}

#[test]
fn logout_widerruft_und_loescht() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    a.net.send(NetRequest::Logout);
    let e = bis(&mut a.net, |e| {
        letzter_zustand(e).is_some_and(|(s, _)| s == AccountState::LoggedOut)
    });
    assert_eq!(letzter_zustand(&e), Some((AccountState::LoggedOut, None)));
    assert_eq!(a.slot.wert(), None);
    let widerrufen = a.kc.revoked.lock().expect("lock").clone();
    assert_eq!(widerrufen.len(), 1);
    assert_eq!(
        widerrufen[0].feld("token").as_deref(),
        Some("geheimer-refresh-1-x7")
    );
    assert_eq!(
        widerrufen[0].feld("token_type_hint").as_deref(),
        Some("refresh_token")
    );
    assert_eq!(widerrufen[0].feld("client_id").as_deref(), Some(CLIENT_ID));
}

fn langsame_liste(net: &mut Net) {
    net.send(NetRequest::List {
        genre: None,
        sort: Sort::New,
        cursor: None,
    });
}

/// Final-Review N9: Bereich verlassen (`cancel_all`) verwirft keine wartende Abmeldung.
#[test]
fn cancel_all_verwirft_wartendes_logout_nicht() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    a.kc.liste_langsam.store(true, Ordering::SeqCst);
    langsame_liste(&mut a.net);
    a.net.send(NetRequest::Logout);
    a.net.cancel_all();
    let e = bis(&mut a.net, |e| {
        letzter_zustand(e).is_some_and(|(s, _)| s == AccountState::LoggedOut)
    });
    assert_eq!(letzter_zustand(&e), Some((AccountState::LoggedOut, None)));
    assert_eq!(a.slot.wert(), None, "Token geloescht");
    assert_eq!(a.kc.revoked.lock().expect("lock").len(), 1, "widerrufen");
    assert!(
        e.iter().all(|e| !matches!(e, NetEvent::Page { .. })),
        "abgebrochene Liste meldet nichts"
    );
}

/// Ebenso eine wartende Anmeldung.
#[test]
fn cancel_all_verwirft_wartendes_login_nicht() {
    let mut a = aufbau(Modus::Folgen);
    a.kc.liste_langsam.store(true, Ordering::SeqCst);
    langsame_liste(&mut a.net);
    a.net.send(NetRequest::Login);
    a.net.cancel_all();
    let e = bis(&mut a.net, ist_ende_der_anmeldung);
    assert_eq!(letzter_zustand(&e), Some((angemeldet(true), None)));
    assert!(a.slot.wert().is_some(), "Token gespeichert");
}

#[test]
fn logout_offline_loescht_lokal_und_meldet() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    a.net
        .__set_timeouts(Duration::from_millis(300), Duration::from_millis(800));
    let Aufbau {
        server,
        slot,
        mut net,
        ..
    } = a;
    drop(server);
    // Accept-Schleife endet mit der naechsten Verbindung; danach ist der Port zu.
    std::thread::sleep(Duration::from_millis(100));
    net.send(NetRequest::Logout);
    let e = bis(&mut net, |e| {
        letzter_zustand(e).is_some_and(|(s, _)| s == AccountState::LoggedOut)
    });
    assert_eq!(
        letzter_zustand(&e),
        Some((AccountState::LoggedOut, Some(AccountNotice::RevokeFailed)))
    );
    assert_eq!(slot.wert(), None, "lokal geloescht");
    assert!(
        AccountNotice::RevokeFailed
            .to_string()
            .contains("nur auf diesem Gerät gelöscht")
    );
}

#[test]
fn ohne_schluesselbund_memory_store_nicht_persistent() {
    let mut a = aufbau_mit(Modus::Folgen, FakeSlot::fehlt());
    let e = anmelden(&mut a);
    assert_eq!(letzter_zustand(&e), Some((angemeldet(false), None)));
    assert_eq!(a.slot.wert(), None);
    // Konto-Aufrufe funktionieren trotzdem (Token im Speicher).
    a.net.send(NetRequest::MyPublished);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    });
    assert!(
        e.iter()
            .any(|e| matches!(e, NetEvent::MyPublished { result: Ok(_), .. }))
    );
}

#[test]
fn token_nie_in_debug_ausgabe() {
    let mut a = aufbau(Modus::Folgen);
    let mut alle = anmelden(&mut a);
    a.net.send(NetRequest::Profile);
    a.net.send(NetRequest::Publish {
        preset: publish_request(),
        preview_jpeg: JPEG.to_vec(),
    });
    alle.extend(bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::Published { .. }))
    }));
    a.kc.reject_refresh.store(true, Ordering::SeqCst);
    a.net.__expire_access();
    a.net.send(NetRequest::MyPublished);
    alle.extend(bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    }));
    let text = format!("{alle:?}");
    assert!(text.contains("LoggedIn"), "{text}");
    for verboten in ["geheimer-access", "geheimer-refresh", CODE] {
        assert!(!text.contains(verboten), "{verboten} in {text}");
    }
}

/// Final-Review N9 (crates#1): Veroeffentlichen hat ein eigenes Gesamt-Zeitlimit
/// (`PUBLISH_TIMEOUT`), alle anderen Aufrufe behalten das allgemeine.
#[test]
fn publish_eigenes_zeitlimit_andere_aufrufe_allgemeines() {
    assert_eq!(lumen_net::PUBLISH_TIMEOUT, Duration::from_secs(120));
    assert_eq!(lumen_net::TOTAL_TIMEOUT, Duration::from_secs(30));
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    a.net
        .__set_timeouts(Duration::from_secs(2), Duration::from_millis(300));
    a.kc.publish_langsam.store(true, Ordering::SeqCst);
    a.kc.liste_langsam.store(true, Ordering::SeqCst);
    a.net.send(NetRequest::Publish {
        preset: publish_request(),
        preview_jpeg: JPEG.to_vec(),
    });
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::Published { .. }))
    });
    assert!(
        e.iter()
            .any(|e| matches!(e, NetEvent::Published { result: Ok(_), .. })),
        "{e:?}"
    );
    langsame_liste(&mut a.net);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::Page { .. }))
    });
    assert!(
        e.iter().any(|e| matches!(
            e,
            NetEvent::Page {
                result: Err(NetError::Timeout),
                ..
            }
        )),
        "{e:?}"
    );
}

#[test]
fn publish_multipart_teile_preset_und_preview() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    let preset = publish_request();
    a.net.send(NetRequest::Publish {
        preset: preset.clone(),
        preview_jpeg: JPEG.to_vec(),
    });
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::Published { .. }))
    });
    assert!(
        e.iter()
            .any(|e| matches!(e, NetEvent::Published { result: Ok(_), .. }))
    );
    let anfrage = a
        .server
        .anfragen()
        .into_iter()
        .find(|r| r.methode == "POST" && r.ziel == "/api/v1/marketplace/presets")
        .expect("Veroeffentlichen");
    assert_eq!(
        anfrage.kopf("authorization"),
        Some("Bearer geheimer-access-1-x7")
    );
    let ct = anfrage.kopf("content-type").expect("Content-Type");
    let grenze = ct
        .strip_prefix("multipart/form-data; boundary=")
        .expect("multipart");
    let teile = zerlege(&anfrage.body, grenze);
    assert_eq!(teile.len(), 2, "genau zwei Teile");
    let (kopf, inhalt) = &teile[0];
    assert!(kopf.contains(r#"name="preset""#), "{kopf}");
    assert!(kopf.contains("Content-Type: application/json"), "{kopf}");
    let json: serde_json::Value = serde_json::from_slice(inhalt).expect("JSON");
    assert_eq!(json, serde_json::to_value(&preset).expect("serde"));
    let (kopf, inhalt) = &teile[1];
    assert!(kopf.contains(r#"name="preview""#), "{kopf}");
    assert!(kopf.contains("Content-Type: image/jpeg"), "{kopf}");
    assert_eq!(inhalt.as_slice(), JPEG);
}

/// Zerlegt einen Multipart-Body in (Kopf, Inhalt) je Teil und prueft das Ende.
fn zerlege(body: &[u8], grenze: &str) -> Vec<(String, Vec<u8>)> {
    let start = format!("--{grenze}\r\n");
    let trenner = format!("\r\n--{grenze}");
    assert!(body.starts_with(start.as_bytes()));
    assert!(body.ends_with(format!("\r\n--{grenze}--\r\n").as_bytes()));
    let mut rest = &body[start.len() - 2..];
    let mut teile = Vec::new();
    loop {
        // rest beginnt mit "\r\n" nach der Grenze oder mit "--" am Ende.
        if rest.starts_with(b"--") {
            break;
        }
        rest = &rest[2..];
        let kopf_ende = rest
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("Kopf");
        let kopf = String::from_utf8_lossy(&rest[..kopf_ende]).into_owned();
        rest = &rest[kopf_ende + 4..];
        let ende = rest
            .windows(trenner.len())
            .position(|w| w == trenner.as_bytes())
            .expect("Grenze");
        teile.push((kopf, rest[..ende].to_vec()));
        rest = &rest[ende + trenner.len()..];
    }
    teile
}

#[test]
fn authorization_nur_bei_konto_aufrufen() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    let id = Uuid::parse_str(ID).expect("uuid");
    a.net.send(NetRequest::Meta);
    a.net.send(NetRequest::List {
        genre: None,
        sort: Sort::New,
        cursor: None,
    });
    a.net.send(NetRequest::Detail(id));
    a.net.send(NetRequest::Preview {
        id,
        url: format!("/api/v1/marketplace/presets/{ID}/preview.jpg?v=1"),
    });
    a.net.send(NetRequest::Download(id));
    a.net.send(NetRequest::MyPublished);
    a.net.send(NetRequest::SetHandle("neu-name".into()));
    a.net.send(NetRequest::Report {
        id,
        reason: "spam".into(),
    });
    a.net.send(NetRequest::Withdraw(id));
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::Withdrawn { .. }))
    });
    for ev in &e {
        match ev {
            NetEvent::Meta { result, .. } => assert!(result.is_ok()),
            NetEvent::Page { result, .. } => assert!(result.is_ok()),
            NetEvent::Detail { result, .. } => assert!(result.is_ok()),
            NetEvent::Preview { result, .. } => assert!(result.is_ok()),
            NetEvent::Downloaded { result, .. } => assert!(result.is_ok()),
            NetEvent::MyPublished { result, .. } => assert!(result.is_ok()),
            NetEvent::Profile { result, .. } => {
                assert_eq!(
                    result.as_ref().expect("Profil").handle.as_deref(),
                    Some("neu-name")
                );
            }
            NetEvent::Reported { result, .. } => assert!(result.is_ok(), "{result:?}"),
            NetEvent::Withdrawn { result, .. } => assert!(result.is_ok(), "{result:?}"),
            NetEvent::LoginState { state, .. } => assert_eq!(
                state,
                &AccountState::LoggedIn {
                    display_name: Some("neu-name".into()),
                    persistent: true,
                    account: Some(merkmal(&a.server.url())),
                }
            ),
            andere => panic!("unerwartet: {andere:?}"),
        }
    }
    for r in a.server.anfragen() {
        let konto = r.ziel.starts_with("/api/v1/auth/me/")
            || (r.methode != "GET" && r.ziel.starts_with("/api/v1/marketplace/"));
        assert_eq!(
            r.kopf("authorization").is_some(),
            konto,
            "{} {}: Authorization nur bei Konto-Aufrufen",
            r.methode,
            r.ziel
        );
    }
    let report = a
        .server
        .anfragen()
        .into_iter()
        .find(|r| r.ziel.ends_with("/report"))
        .expect("Meldung");
    let json: serde_json::Value = serde_json::from_slice(&report.body).expect("JSON");
    assert_eq!(json, serde_json::json!({ "reason": "spam" }));
}

#[test]
fn konto_aufruf_ohne_anmeldung_kein_netz() {
    let mut a = aufbau(Modus::Folgen);
    a.net.send(NetRequest::Profile);
    a.net.send(NetRequest::MyPublished);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    });
    assert_eq!(letzter_zustand(&e), Some((AccountState::LoggedOut, None)));
    assert!(e.iter().any(|e| matches!(
        e,
        NetEvent::Profile {
            result: Err(NetError::NotLoggedIn),
            ..
        }
    )));
    assert!(a.server.anfragen().is_empty(), "{:?}", a.server.anfragen());
}

#[test]
fn gespeicherte_anmeldung_ohne_netz_beim_start() {
    let slot = FakeSlot::da();
    *slot.inhalt.lock().expect("lock") = Some("altes-refresh".into());
    let mut a = aufbau_mit(Modus::Folgen, slot);
    std::thread::sleep(Duration::from_millis(100));
    assert!(a.server.anfragen().is_empty(), "kein Netz beim Start");
    // Erster Konto-Aufruf erneuert mit dem gespeicherten Token; der Testserver kennt es nicht.
    a.net.send(NetRequest::Profile);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::Profile { .. }))
    });
    assert_eq!(
        letzter_zustand(&e),
        Some((
            AccountState::LoggedOut,
            Some(AccountNotice::ReloginRequired)
        ))
    );
    assert_eq!(a.kc.refreshes.load(Ordering::SeqCst), 1);
}

#[test]
fn profil_meldet_immer_den_anmeldestand_auch_ohne_handle() {
    // Gespeicherte Anmeldung (Schluesselbund), Profil ohne Handle: der Name
    // aendert sich nicht (None -> None), der Stand kommt trotzdem (Review T13).
    let slot = FakeSlot::da();
    *slot.inhalt.lock().expect("lock") = Some("altes-refresh".into());
    let mut a = aufbau_mit(Modus::Folgen, slot);
    *a.kc.refresh.lock().expect("lock") = Some("altes-refresh".into());
    a.kc.ohne_handle.store(true, Ordering::SeqCst);
    a.net.send(NetRequest::Profile);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::Profile { .. }))
    });
    assert!(e.iter().any(|e| matches!(
        e,
        NetEvent::Profile {
            result: Ok(p),
            ..
        } if p.handle.is_none()
    )));
    assert_eq!(
        letzter_zustand(&e),
        Some((
            AccountState::LoggedIn {
                display_name: None,
                persistent: true,
                account: None,
            },
            None
        ))
    );
    assert_eq!(letztes_merkmal(&e), Some(merkmal(&a.server.url())));
    // Stand kommt vor der Profil-Antwort (die App sieht ihn zuerst).
    let stand = e
        .iter()
        .position(|e| matches!(e, NetEvent::LoginState { .. }))
        .expect("Stand");
    let profil = e
        .iter()
        .position(|e| matches!(e, NetEvent::Profile { .. }))
        .expect("Profil");
    assert!(stand < profil);
}

#[test]
fn discovery_fremder_ursprung_abgelehnt() {
    let mut a = aufbau(Modus::Folgen);
    a.kc.fremder_token_endpunkt.store(true, Ordering::SeqCst);
    let e = anmelden(&mut a);
    match letzter_zustand(&e) {
        Some((AccountState::LoggedOut, Some(AccountNotice::LoginFailed(NetError::Invalid(_))))) => {
        }
        andere => panic!("unerwartet: {andere:?}"),
    }
    assert!(
        a.browser.urls.lock().expect("lock").is_empty(),
        "Browser nicht geoeffnet"
    );
}

#[test]
fn rotation_nicht_gespeichert_loescht_alten_eintrag() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    assert_eq!(a.slot.wert().as_deref(), Some("geheimer-refresh-1-x7"));
    a.slot.set_scheitert.store(true, Ordering::SeqCst);
    a.net.__expire_access();
    a.net.send(NetRequest::MyPublished);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    });
    assert!(
        e.iter()
            .any(|e| matches!(e, NetEvent::MyPublished { result: Ok(_), .. }))
    );
    assert_eq!(letzter_zustand(&e), Some((angemeldet(false), None)));
    // Das alte Token ist nach der Rotation tot und darf nicht im Schluesselbund bleiben.
    assert_eq!(a.slot.wert(), None);
}

#[test]
fn neue_anmeldung_widerruft_altes_refresh() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    let e = anmelden(&mut a);
    assert_eq!(letzter_zustand(&e), Some((angemeldet(true), None)));
    assert_eq!(a.slot.wert().as_deref(), Some("geheimer-refresh-2-x7"));
    let widerrufen = a.kc.revoked.lock().expect("lock").clone();
    assert_eq!(widerrufen.len(), 1);
    assert_eq!(
        widerrufen[0].feld("token").as_deref(),
        Some("geheimer-refresh-1-x7")
    );
}

#[test]
fn neue_anmeldung_widerruf_scheitert_bleibt_angemeldet() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    a.kc.revoke_scheitert.store(true, Ordering::SeqCst);
    let e = anmelden(&mut a);
    assert_eq!(letzter_zustand(&e), Some((angemeldet(true), None)));
    assert_eq!(a.slot.wert().as_deref(), Some("geheimer-refresh-2-x7"));
    assert_eq!(a.kc.revoked.lock().expect("lock").len(), 1);
}

#[test]
fn refresh_400_ohne_invalid_grant_bleibt_angemeldet() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    a.kc.refresh_400_proxy.store(true, Ordering::SeqCst);
    a.net.__expire_access();
    a.net.send(NetRequest::MyPublished);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    });
    let fehler = e
        .iter()
        .find_map(|e| match e {
            NetEvent::MyPublished { result, .. } => result.clone().err(),
            _ => None,
        })
        .expect("Fehler");
    assert!(
        matches!(fehler, NetError::Server { .. }),
        "voruebergehend, nicht abgemeldet: {fehler:?}"
    );
    assert!(
        !e.iter().any(|e| matches!(
            e,
            NetEvent::LoginState {
                state: AccountState::LoggedOut,
                ..
            }
        )),
        "{e:?}"
    );
    assert_eq!(a.slot.wert().as_deref(), Some("geheimer-refresh-1-x7"));
    // Danach klappt es wieder.
    a.kc.refresh_400_proxy.store(false, Ordering::SeqCst);
    a.net.send(NetRequest::MyPublished);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    });
    assert!(
        e.iter()
            .any(|e| matches!(e, NetEvent::MyPublished { result: Ok(_), .. }))
    );
}

#[test]
fn cancel_login_ohne_konto_gibt_port_frei() {
    let mut a = aufbau(Modus::NurMerken);
    a.net.send(NetRequest::Login);
    bis(&mut a.net, |e| letzter_zustand(e).is_some());
    let port = port_von(&a.browser.url());
    a.net.send(NetRequest::CancelLogin);
    let e = bis(&mut a.net, |e| {
        letzter_zustand(e).is_some_and(|(s, _)| s != AccountState::LoggingIn)
    });
    assert_eq!(letzter_zustand(&e), Some((AccountState::LoggedOut, None)));
    let start = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "Port bleibt offen"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // Spaeteres Ergebnis des Empfaengers (Cancelled) aendert nichts mehr.
    std::thread::sleep(Duration::from_millis(200));
    assert!(a.net.poll().is_empty());
}

#[test]
fn cancel_login_laesst_bestehendes_konto_angemeldet() {
    let mut a = aufbau(Modus::Folgen);
    anmelden(&mut a);
    *a.browser.modus.lock().expect("lock") = Modus::NurMerken;
    a.net.send(NetRequest::Login);
    let e = bis(&mut a.net, |e| letzter_zustand(e).is_some());
    assert_eq!(letzter_zustand(&e), Some((AccountState::LoggingIn, None)));
    a.net.send(NetRequest::CancelLogin);
    let e = bis(&mut a.net, |e| {
        letzter_zustand(e).is_some_and(|(s, _)| s != AccountState::LoggingIn)
    });
    assert_eq!(letzter_zustand(&e), Some((angemeldet(true), None)));
    assert_eq!(a.slot.wert().as_deref(), Some("geheimer-refresh-1-x7"));
    assert!(
        a.kc.revoked.lock().expect("lock").is_empty(),
        "nichts widerrufen"
    );
    // Konto funktioniert weiter.
    a.net.send(NetRequest::MyPublished);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    });
    assert!(
        e.iter()
            .any(|e| matches!(e, NetEvent::MyPublished { result: Ok(_), .. }))
    );
}

#[test]
fn konto_merkmal_aus_ursprung_und_profil_id() {
    let mut a = aufbau(Modus::Folgen);
    let e = anmelden(&mut a);
    let erwartet = merkmal(&a.server.url());
    assert_eq!(erwartet.len(), 64);
    assert_eq!(letztes_merkmal(&e), Some(erwartet.clone()));
    let id = Uuid::parse_str(PROFIL_ID).expect("uuid");
    let url = ServerUrl::parse(&a.server.url()).expect("URL");
    assert_eq!(lumen_net::account_key(&url, id), erwartet);
    // Anderer Server, gleiche Profil-ID: anderes Merkmal.
    let anderer = ServerUrl::parse("https://lumen.example.org").expect("URL");
    assert_ne!(lumen_net::account_key(&anderer, id), erwartet);
    // Abgemeldet: kein Merkmal.
    a.net.send(NetRequest::Logout);
    let e = bis(&mut a.net, |e| {
        letzter_zustand(e).is_some_and(|(s, _)| s == AccountState::LoggedOut)
    });
    assert_eq!(letztes_merkmal(&e), None);
}

#[test]
fn konto_merkmal_vor_eigener_liste_und_veroeffentlichen() {
    // Gespeicherte Anmeldung ohne bekanntes Profil: die eigene Liste bzw. das
    // Veroeffentlichen holt zuerst das Profil, damit die App weiss, zu welchem
    // Konto die Antwort gehoert (Ruling R15).
    let slot = FakeSlot::da();
    *slot.inhalt.lock().expect("lock") = Some("altes-refresh".into());
    let mut a = aufbau_mit(Modus::Folgen, slot);
    *a.kc.refresh.lock().expect("lock") = Some("altes-refresh".into());
    a.net.send(NetRequest::MyPublished);
    let e = bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::MyPublished { .. }))
    });
    let stand = e
        .iter()
        .position(|e| {
            matches!(
                e,
                NetEvent::LoginState {
                    state: AccountState::LoggedIn {
                        account: Some(_),
                        ..
                    },
                    ..
                }
            )
        })
        .expect("Stand mit Merkmal");
    let liste = e
        .iter()
        .position(|e| matches!(e, NetEvent::MyPublished { result: Ok(_), .. }))
        .expect("Liste");
    assert!(stand < liste);
    assert_eq!(letztes_merkmal(&e), Some(merkmal(&a.server.url())));
    let profile = |a: &Aufbau| {
        a.server
            .anfragen()
            .iter()
            .filter(|r| r.ziel == "/api/v1/auth/me/profile")
            .count()
    };
    assert_eq!(profile(&a), 1);
    // Merkmal bekannt: kein weiteres Profil vor dem Veroeffentlichen.
    a.net.send(NetRequest::Publish {
        preset: publish_request(),
        preview_jpeg: JPEG.to_vec(),
    });
    bis(&mut a.net, |e| {
        e.iter().any(|e| matches!(e, NetEvent::Published { .. }))
    });
    assert_eq!(profile(&a), 1);
}
