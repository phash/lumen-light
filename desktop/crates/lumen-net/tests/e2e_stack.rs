//! Ende-zu-Ende gegen einen echten Stack (Backend + Keycloak unter `/auth` am selben Ursprung),
//! gestartet von `desktop/scripts/n9-e2e.sh`. Ohne den Stack laeuft der Test nicht (`#[ignore]`).
//!
//! Ablauf: Anmelden (Browser-Ersatz fuellt das echte Keycloak-Formular aus), Handle setzen,
//! veroeffentlichen, eigene Presets lesen, anonym listen, Vorschau und herunterladen,
//! zurueckziehen, abmelden.
//!
//! Umgebung: `LUMEN_SERVER_URL` (z. B. `http://127.0.0.1:18480`), `LUMEN_E2E_USER`,
//! `LUMEN_E2E_PASSWORD`.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lumen_net::wire::PublishRequest;
use lumen_net::{
    AccountSetup, AccountState, BrowserOpener, MemoryStore, Net, NetError, NetEvent, NetRequest,
    ServerUrl, Sort,
};
use semver::Version;

const PUBLISH: &str = include_str!("../../../../schemas/fixtures/marketplace/publish-request.json");
const JPEG: &[u8] = include_bytes!("../../../../tests-fixtures/test-samples/gradient.jpg");

/// Zahlen als f64 vergleichen: der Server (Python) liefert `0` als `0.0`.
fn zahlen_als_f64(v: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Number(n) => serde_json::json!(n.as_f64().expect("Zahl")),
        Value::Array(a) => Value::Array(a.iter().map(zahlen_als_f64).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| (k.clone(), zahlen_als_f64(v)))
                .collect(),
        ),
        v => v.clone(),
    }
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} fehlt (desktop/scripts/n9-e2e.sh)"))
}

/// Browser-Ersatz fuer echtes Keycloak: Authorize-Seite laden, Anmeldeformular mit Nutzer und
/// Passwort absenden (Cookies von Hand), der Weiterleitung auf den Loopback folgen.
#[derive(Clone)]
struct KeycloakFormular {
    user: String,
    password: String,
    /// Ergebnis des Callbacks (Status der Loopback-Antwort) oder Fehlertext.
    ergebnis: Arc<Mutex<Option<Result<u16, String>>>>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .proxy(None)
        .build()
        .new_agent()
}

/// Merkt sich `Set-Cookie` (nur Name=Wert, ohne Pfad-/Domain-Regeln: ein Host).
fn cookies_merken(jar: &mut BTreeMap<String, String>, antwort: &ureq::http::Response<ureq::Body>) {
    for v in antwort.headers().get_all("set-cookie") {
        let Ok(v) = v.to_str() else { continue };
        let paar = v.split(';').next().unwrap_or("");
        if let Some((k, w)) = paar.split_once('=') {
            if w.is_empty() {
                jar.remove(k.trim());
            } else {
                jar.insert(k.trim().to_string(), w.to_string());
            }
        }
    }
}

fn cookie_kopf(jar: &BTreeMap<String, String>) -> String {
    jar.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}

fn location(antwort: &ureq::http::Response<ureq::Body>) -> Option<String> {
    antwort
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

/// `action` des Formulars `kc-form-login` (HTML-Entitaeten `&amp;` aufgeloest).
fn form_action(html: &str) -> Option<String> {
    let start = html.find("id=\"kc-form-login\"")?;
    let rest = &html[start..];
    let a = rest.find("action=\"")? + "action=\"".len();
    let ende = rest[a..].find('"')?;
    Some(rest[a..a + ende].replace("&amp;", "&"))
}

impl KeycloakFormular {
    fn anmelden(&self, authorize: &str) -> Result<u16, String> {
        let agent = agent();
        let mut jar = BTreeMap::new();
        // 1. Authorize -> Anmeldeseite (200), Weiterleitungen innerhalb von Keycloak folgen.
        let mut url = authorize.to_string();
        let html = loop {
            let mut a = agent
                .get(&url)
                .header("cookie", cookie_kopf(&jar))
                .call()
                .map_err(|e| format!("authorize: {e}"))?;
            cookies_merken(&mut jar, &a);
            match a.status().as_u16() {
                200 => break a.body_mut().read_to_string().map_err(|e| e.to_string())?,
                300..=399 => url = location(&a).ok_or("authorize: Weiterleitung ohne Ziel")?,
                s => return Err(format!("authorize: Status {s}")),
            }
        };
        let action = form_action(&html).ok_or("Anmeldeformular kc-form-login fehlt")?;
        // 2. Formular absenden -> 302 auf http://127.0.0.1:<port>/callback?...
        let a = agent
            .post(&action)
            .header("cookie", cookie_kopf(&jar))
            .send_form([
                ("username", self.user.as_str()),
                ("password", self.password.as_str()),
                ("credentialId", ""),
            ])
            .map_err(|e| format!("Formular: {e}"))?;
        let ziel = location(&a).ok_or_else(|| {
            format!(
                "Formular: keine Weiterleitung (Status {}), falsches Passwort oder Pflichtaktion?",
                a.status()
            )
        })?;
        if !ziel.starts_with("http://127.0.0.1:") || !ziel.contains("/callback?") {
            return Err(format!("unerwartetes Ziel {ziel}"));
        }
        // 3. Callback an den Loopback-Empfaenger der App.
        let a = agent
            .get(&ziel)
            .call()
            .map_err(|e| format!("Callback: {e}"))?;
        Ok(a.status().as_u16())
    }
}

impl BrowserOpener for KeycloakFormular {
    fn open(&self, url: &str) -> io::Result<()> {
        let me = self.clone();
        let url = url.to_string();
        // Wie ein echter Browser: getrennt vom Thread lumen-net.
        std::thread::spawn(move || {
            let r = me.anmelden(&url);
            *me.ergebnis.lock().expect("lock") = Some(r);
        });
        Ok(())
    }
}

/// Browser, den der anonyme Client nie oeffnen darf.
struct KeinBrowser;

impl BrowserOpener for KeinBrowser {
    fn open(&self, url: &str) -> io::Result<()> {
        panic!("anonymer Client oeffnet Browser: {url}");
    }
}

fn net(server: &ServerUrl, browser: Box<dyn BrowserOpener>) -> Net {
    Net::spawn_with(
        server.clone(),
        Version::new(0, 1, 0),
        AccountSetup {
            store: Box::new(|_| Box::new(MemoryStore::new())),
            browser,
        },
    )
}

/// Wartet auf die Antwort zu `id` (Login-Staende werden gesammelt), hoechstens 60 s.
fn antwort(net: &mut Net, id: u64, staende: &mut Vec<AccountState>) -> NetEvent {
    let start = Instant::now();
    loop {
        for e in net.poll() {
            match e {
                NetEvent::LoginState { state, .. } => staende.push(state),
                e if e.request_id() == Some(id) => return e,
                _ => {}
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "keine Antwort auf {id}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn warte_zustand(
    net: &mut Net,
    staende: &mut Vec<AccountState>,
    fertig: impl Fn(&AccountState) -> bool,
    browser: Option<&KeycloakFormular>,
) {
    let start = Instant::now();
    loop {
        for e in net.poll() {
            if let NetEvent::LoginState { state, notice } = e {
                assert!(notice.is_none(), "Hinweis beim Anmelden: {notice:?}");
                staende.push(state);
            }
        }
        if staende.last().is_some_and(&fertig) {
            return;
        }
        if let Some(b) = browser
            && let Some(Err(e)) = b.ergebnis.lock().expect("lock").as_ref()
        {
            panic!("Browser-Ersatz: {e}");
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "Zustand nicht erreicht, bisher {staende:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "braucht den echten Stack (desktop/scripts/n9-e2e.sh)"]
fn e2e_echter_stack() {
    let server = ServerUrl::parse(&env("LUMEN_SERVER_URL")).expect("LUMEN_SERVER_URL");
    let browser = KeycloakFormular {
        user: env("LUMEN_E2E_USER"),
        password: env("LUMEN_E2E_PASSWORD"),
        ergebnis: Arc::default(),
    };
    let mut konto = net(&server, Box::new(browser.clone()));
    let mut anonym = net(&server, Box::new(KeinBrowser));
    let mut staende = Vec::new();
    let mut ohne = Vec::new();

    // Anmelden ueber das echte Keycloak-Formular.
    konto.send(NetRequest::Login);
    warte_zustand(
        &mut konto,
        &mut staende,
        |s| matches!(s, AccountState::LoggedIn { .. }),
        Some(&browser),
    );
    assert_eq!(
        browser.ergebnis.lock().expect("lock").clone(),
        Some(Ok(200)),
        "Loopback-Antwort"
    );
    let AccountState::LoggedIn { persistent, .. } = staende.last().cloned().expect("Stand") else {
        unreachable!()
    };
    assert!(!persistent, "nur Speicher (kein Schluesselbund im Test)");

    // Handle setzen (Pflicht fuers Veroeffentlichen), eindeutig je Lauf.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("Uhr")
        .as_nanos();
    let handle = format!("e2e-{nanos:x}");
    let id = konto.send(NetRequest::SetHandle(handle.clone()));
    match antwort(&mut konto, id, &mut staende) {
        NetEvent::Profile { result: Ok(p), .. } => {
            assert_eq!(p.handle.as_deref(), Some(handle.as_str()))
        }
        e => panic!("Handle: {e:?}"),
    }

    // Veroeffentlichen mit echter JPEG-Vorschau.
    let mut preset: PublishRequest = serde_json::from_str(PUBLISH).expect("Fixture");
    preset.name = format!("E2E {}", &handle[4..]);
    let id = konto.send(NetRequest::Publish {
        preset: preset.clone(),
        preview_jpeg: JPEG.to_vec(),
    });
    let veroeffentlicht = match antwort(&mut konto, id, &mut staende) {
        NetEvent::Published { result: Ok(p), .. } => p,
        e => panic!("Veroeffentlichen: {e:?}"),
    };
    assert_eq!(veroeffentlicht.name, preset.name);
    assert_eq!(veroeffentlicht.author.display_name, handle);
    let preset_id = veroeffentlicht.id;

    // Eigene Presets (Abgleich der App).
    let id = konto.send(NetRequest::MyPublished);
    match antwort(&mut konto, id, &mut staende) {
        NetEvent::MyPublished { result: Ok(l), .. } => {
            let eigen = l
                .iter()
                .find(|p| p.id == preset_id)
                .expect("eigenes Preset");
            assert_eq!(eigen.status, "public");
        }
        e => panic!("Eigene Presets: {e:?}"),
    }

    // Anonym: Liste (neueste zuerst), Vorschau, Herunterladen.
    let id = anonym.send(NetRequest::List {
        genre: None,
        sort: Sort::New,
        cursor: None,
    });
    let seite = match antwort(&mut anonym, id, &mut ohne) {
        NetEvent::Page { result: Ok(p), .. } => p,
        e => panic!("Liste: {e:?}"),
    };
    let eintrag = seite
        .items
        .iter()
        .find(|p| p.id == preset_id)
        .expect("neues Preset in der Liste");
    let id = anonym.send(NetRequest::Preview {
        id: preset_id,
        url: eintrag.preview_url.clone(),
    });
    match antwort(&mut anonym, id, &mut ohne) {
        NetEvent::Preview { result: Ok(b), .. } => {
            assert!(b.starts_with(&[0xFF, 0xD8]), "Vorschau ist JPEG")
        }
        e => panic!("Vorschau: {e:?}"),
    }
    let id = anonym.send(NetRequest::Download(preset_id));
    match antwort(&mut anonym, id, &mut ohne) {
        NetEvent::Downloaded { result: Ok(d), .. } => {
            assert_eq!(d.preset.id, preset_id);
            assert_eq!(
                zahlen_als_f64(&d.body),
                zahlen_als_f64(&preset.body),
                "Body unveraendert"
            );
        }
        e => panic!("Herunterladen: {e:?}"),
    }

    // Zurueckziehen; danach anonym nicht mehr sichtbar.
    let id = konto.send(NetRequest::Withdraw(preset_id));
    match antwort(&mut konto, id, &mut staende) {
        NetEvent::Withdrawn { result: Ok(()), .. } => {}
        e => panic!("Zurueckziehen: {e:?}"),
    }
    let id = anonym.send(NetRequest::Detail(preset_id));
    match antwort(&mut anonym, id, &mut ohne) {
        NetEvent::Detail {
            result: Err(NetError::Server { code, message }),
            ..
        } => {
            // GET /presets/{id} antwortet 404 mit {"detail": "Text"} (aeltere Form).
            assert_eq!(code, "http_404");
            assert_eq!(message, "Marketplace-Preset nicht gefunden.");
        }
        e => panic!("Detail nach Zurueckziehen: {e:?}"),
    }

    // Abmelden.
    konto.send(NetRequest::Logout);
    warte_zustand(
        &mut konto,
        &mut staende,
        |s| *s == AccountState::LoggedOut,
        None,
    );
    assert!(
        ohne.is_empty(),
        "anonymer Client ohne Login-Stand: {ohne:?}"
    );

    // Update-Abruf: releases.json aus dem E2E-nginx (deployment/e2e/downloads).
    let id = anonym.send(NetRequest::Releases);
    match antwort(&mut anonym, id, &mut ohne) {
        NetEvent::Releases { result: Ok(r), .. } => {
            assert_eq!(r.version.to_string(), "9.9.9");
            assert_eq!(r.files.len(), 3);
        }
        e => panic!("Update-Abruf: {e:?}"),
    }
}
