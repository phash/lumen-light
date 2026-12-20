//! `lumen-net` gegen einen lokalen Testserver: Liste, Detail, Vorschau, Download, Fehler,
//! Zeitlimit, Abbruch (Spec „Tests und Gates“).

#[path = "common/testserver.rs"]
mod testserver;

use std::net::TcpListener;
use std::time::{Duration, Instant};

use lumen_net::{
    AccountSetup, BrowserOpener, MemoryStore, Net, NetError, NetEvent, NetRequest, ServerUrl, Sort,
};
use semver::Version;
use testserver::{Anfrage, Antwort, TestServer};
use uuid::Uuid;

const META: &str = include_str!("../../../../schemas/fixtures/marketplace/meta.json");
const LIST: &str = include_str!("../../../../schemas/fixtures/marketplace/list.json");
const DETAIL: &str = include_str!("../../../../schemas/fixtures/marketplace/detail.json");
const DOWNLOAD: &str = include_str!("../../../../schemas/fixtures/marketplace/download.json");
const ERR_NAME: &str =
    include_str!("../../../../schemas/fixtures/marketplace/error-name-taken.json");

const ID: &str = "3f2b8c1e-5a47-4d0e-9b6a-7c1d2e4f8a90";
const JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0xFF, 0xD9,
];

fn v010() -> Version {
    Version::new(0, 1, 0)
}

/// Nie `AccountSetup::default()`: kein echter Schluesselbund, kein echter Browser in Tests.
fn spawn_mem(url: ServerUrl, version: Version) -> Net {
    Net::spawn_with(
        url,
        version,
        AccountSetup {
            store: Box::new(|_| Box::new(MemoryStore::new())),
            browser: Box::new(KeinBrowser),
        },
    )
}

struct KeinBrowser;

impl BrowserOpener for KeinBrowser {
    fn open(&self, _url: &str) -> std::io::Result<()> {
        Err(std::io::Error::other("kein Browser im Test"))
    }
}

fn net_fuer(server: &TestServer) -> Net {
    spawn_mem(
        ServerUrl::parse(&server.url()).expect("Loopback-URL"),
        v010(),
    )
}

/// Wartet, bis `anzahl` Ereignisse da sind (hoechstens `frist`).
fn warte(net: &mut Net, anzahl: usize, frist: Duration) -> Vec<NetEvent> {
    let start = Instant::now();
    let mut alle = Vec::new();
    while alle.len() < anzahl && start.elapsed() < frist {
        alle.extend(net.poll());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(alle.len(), anzahl, "Ereignisse: {alle:?}");
    alle
}

fn eins(net: &mut Net) -> NetEvent {
    warte(net, 1, Duration::from_secs(10)).remove(0)
}

fn fixtures(a: &Anfrage) -> Antwort {
    let (pfad, query) = a.ziel.split_once('?').unwrap_or((a.ziel.as_str(), ""));
    match pfad {
        "/api/v1/meta" => Antwort::json(200, META),
        "/api/v1/marketplace/presets" if query.contains("cursor=2") => {
            let mut v: serde_json::Value = serde_json::from_str(LIST).expect("JSON");
            v["items"].as_array_mut().expect("items").truncate(1);
            v["nextCursor"] = serde_json::Value::Null;
            Antwort::json(200, &v.to_string())
        }
        "/api/v1/marketplace/presets" => Antwort::json(200, LIST),
        p if p == format!("/api/v1/marketplace/presets/{ID}") => Antwort::json(200, DETAIL),
        p if p == format!("/api/v1/marketplace/presets/{ID}/download") => {
            Antwort::json(200, DOWNLOAD)
        }
        p if p.starts_with(&format!("/api/v1/marketplace/presets/{ID}/preview.jpg")) => {
            Antwort::bytes(200, "image/jpeg", JPEG)
        }
        _ => Antwort::json(
            404,
            r#"{"detail":{"code":"not_found","message":"Preset nicht gefunden."}}"#,
        ),
    }
}

#[test]
fn liste_und_download() {
    let server = TestServer::start(fixtures);
    let mut net = net_fuer(&server);
    let id = Uuid::parse_str(ID).expect("uuid");

    let r_meta = net.send(NetRequest::Meta);
    let r_liste = net.send(NetRequest::List {
        genre: Some("nature".into()),
        sort: Sort::Popular,
        cursor: None,
    });
    let r_weiter = net.send(NetRequest::List {
        genre: None,
        sort: Sort::New,
        cursor: Some("2".into()),
    });
    let r_detail = net.send(NetRequest::Detail(id));
    let r_vorschau = net.send(NetRequest::Preview {
        id,
        url: format!("/api/v1/marketplace/presets/{ID}/preview.jpg?v=0123456789abcdef"),
    });
    let r_download = net.send(NetRequest::Download(id));
    let ids = [r_meta, r_liste, r_weiter, r_detail, r_vorschau, r_download];
    assert!(
        ids.windows(2).all(|w| w[0] < w[1]),
        "Auftragsnummern steigen"
    );

    let ereignisse = warte(&mut net, 6, Duration::from_secs(20));
    for e in ereignisse {
        match e {
            NetEvent::Meta { request_id, result } => {
                assert_eq!(request_id, r_meta);
                assert_eq!(result.expect("meta").preset_schema_version, 1);
            }
            NetEvent::Page { request_id, result } if request_id == r_liste => {
                let seite = result.expect("Seite");
                assert_eq!(seite.items.len(), 2);
                assert_eq!(seite.next_cursor.as_deref(), Some("2"));
            }
            NetEvent::Page { request_id, result } => {
                assert_eq!(request_id, r_weiter);
                let seite = result.expect("letzte Seite");
                assert_eq!(seite.items.len(), 1);
                assert_eq!(seite.next_cursor, None);
            }
            NetEvent::Detail { request_id, result } => {
                assert_eq!(request_id, r_detail);
                assert_eq!(result.expect("Detail").id, id);
            }
            NetEvent::Preview {
                request_id,
                id: vid,
                result,
            } => {
                assert_eq!(request_id, r_vorschau);
                assert_eq!(vid, id);
                assert_eq!(result.expect("JPEG"), JPEG);
            }
            NetEvent::Downloaded { request_id, result } => {
                assert_eq!(request_id, r_download);
                let d = result.expect("Download");
                assert_eq!(d.preset.id, id);
                let body: lumen_core::presets::PresetBody =
                    serde_json::from_value(d.body).expect("PresetBody");
                assert_eq!(body.masks.len(), 1);
            }
            e => panic!("unerwartet: {e:?}"),
        }
    }

    let ziele: Vec<String> = server.anfragen().into_iter().map(|a| a.ziel).collect();
    let liste = ziele
        .iter()
        .find(|z| z.contains("genre="))
        .expect("Listenanfrage mit Genre");
    assert!(liste.contains("genre=nature"), "{liste}");
    assert!(liste.contains("sort=popular"), "{liste}");
    assert!(!liste.contains("cursor="), "{liste}");
    let weiter = ziele
        .iter()
        .find(|z| z.contains("cursor="))
        .expect("Folgeseite");
    assert!(weiter.contains("sort=new"), "{weiter}");
    assert!(!weiter.contains("genre="), "{weiter}");
}

#[test]
fn anfragen_tragen_user_agent_ohne_anmeldung() {
    let server = TestServer::start(fixtures);
    let mut net = net_fuer(&server);
    net.send(NetRequest::Meta);
    let _ = eins(&mut net);
    let a = server.anfragen().remove(0);
    let ua = a
        .kopf
        .iter()
        .find(|(k, _)| k == "user-agent")
        .map(|(_, v)| v.clone())
        .expect("User-Agent");
    assert_eq!(ua, "Lumen/0.1.0");
    assert!(a.kopf.iter().all(|(k, _)| k != "authorization"));
}

#[test]
fn server_aus_offline_fehler() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        l.local_addr().expect("addr").port()
    };
    let url = ServerUrl::parse(&format!("http://127.0.0.1:{port}")).expect("url");
    let mut net = spawn_mem(url, v010());
    net.send(NetRequest::Meta);
    match eins(&mut net) {
        NetEvent::Meta { result, .. } => {
            let e = result.expect_err("Port geschlossen");
            assert_eq!(e, NetError::Offline);
            assert_eq!(e.to_string(), "Marketplace nicht erreichbar.");
        }
        e => panic!("unerwartet: {e:?}"),
    }
}

#[test]
fn zeitlimit() {
    let server = TestServer::start(|_| Antwort::Haengen);
    let mut net = net_fuer(&server);
    net.__set_timeouts(Duration::from_millis(200), Duration::from_millis(500));
    let start = Instant::now();
    net.send(NetRequest::Download(Uuid::nil()));
    match eins(&mut net) {
        NetEvent::Downloaded { result, .. } => {
            let e = result.expect_err("Zeitlimit");
            assert_eq!(e, NetError::Timeout);
            assert_eq!(e.to_string(), "Marketplace nicht erreichbar.");
        }
        e => panic!("unerwartet: {e:?}"),
    }
    let dauer = start.elapsed();
    assert!(dauer >= Duration::from_millis(400), "zu frueh: {dauer:?}");
    assert!(
        dauer < Duration::from_secs(5),
        "Zeitlimit greift nicht: {dauer:?}"
    );
}

#[test]
fn fehler_json_wird_server_fehler() {
    let server = TestServer::start(|a| {
        if a.ziel.ends_with("/download") {
            Antwort::json(409, ERR_NAME)
        } else if a.ziel.contains("/presets/") {
            Antwort::bytes(502, "text/html", b"<html>Bad Gateway</html>")
        } else if a.ziel.starts_with("/api/v1/meta") {
            Antwort::json(
                429,
                r#"{"detail":{"code":"rate_limited","message":"Zu viele Anfragen. Bitte versuche es später erneut."}}"#,
            )
        } else {
            Antwort::json(200, r#"{"items": "kein Array"}"#)
        }
    });
    let mut net = net_fuer(&server);
    let id = Uuid::parse_str(ID).expect("uuid");
    let r_download = net.send(NetRequest::Download(id));
    let r_detail = net.send(NetRequest::Detail(id));
    let r_meta = net.send(NetRequest::Meta);
    let r_liste = net.send(NetRequest::List {
        genre: None,
        sort: Sort::New,
        cursor: None,
    });
    for e in warte(&mut net, 4, Duration::from_secs(20)) {
        match e {
            NetEvent::Downloaded { request_id, result } => {
                assert_eq!(request_id, r_download);
                let e = result.expect_err("409");
                assert_eq!(
                    e,
                    NetError::Server {
                        code: "name_taken".into(),
                        message: "Du hast schon ein Preset mit diesem Namen.".into(),
                    }
                );
                assert_eq!(e.to_string(), "Du hast schon ein Preset mit diesem Namen.");
            }
            NetEvent::Detail { request_id, result } => {
                assert_eq!(request_id, r_detail);
                let e = result.expect_err("502");
                match &e {
                    NetError::Server { code, message } => {
                        assert_eq!(code, "http_502");
                        assert_eq!(
                            message,
                            "Der Marketplace hat mit einem Fehler geantwortet (HTTP 502)."
                        );
                    }
                    andere => panic!("unerwartet: {andere:?}"),
                }
            }
            NetEvent::Meta { request_id, result } => {
                assert_eq!(request_id, r_meta);
                let e = result.expect_err("429");
                assert_eq!(
                    e.to_string(),
                    "Zu viele Anfragen. Bitte versuche es später erneut."
                );
            }
            NetEvent::Page { request_id, result } => {
                assert_eq!(request_id, r_liste);
                assert!(matches!(result, Err(NetError::Invalid(_))), "{result:?}");
            }
            e => panic!("unerwartet: {e:?}"),
        }
    }
}

#[test]
fn meta_min_version_zu_hoch_too_old() {
    let server = TestServer::start(|_| {
        Antwort::json(
            200,
            r#"{"apiVersion":1,"presetSchemaVersion":1,"minClientVersion":"0.2.0"}"#,
        )
    });
    let url = ServerUrl::parse(&server.url()).expect("url");
    let mut alt = spawn_mem(url.clone(), Version::new(0, 1, 9));
    alt.send(NetRequest::Meta);
    match eins(&mut alt) {
        NetEvent::Meta { result, .. } => {
            let e = result.expect_err("zu alt");
            assert_eq!(e, NetError::TooOld);
            assert_eq!(e.to_string(), "Bitte Lumen aktualisieren.");
        }
        e => panic!("unerwartet: {e:?}"),
    }
    let mut passend = spawn_mem(url, Version::new(0, 2, 0));
    passend.send(NetRequest::Meta);
    match eins(&mut passend) {
        NetEvent::Meta { result, .. } => {
            assert_eq!(
                result.expect("gleiche Version reicht").min_client_version,
                Version::new(0, 2, 0)
            );
        }
        e => panic!("unerwartet: {e:?}"),
    }
}

#[test]
fn nur_https_ausser_loopback() {
    for gut in [
        "https://lumen.mr-development.de",
        "https://lumen.mr-development.de/",
        "https://example.org:8443/lumen",
        "http://127.0.0.1:8000",
        "http://localhost:5173/",
        "http://localhost",
        "HTTPS://Lumen.example.org",
    ] {
        let u = ServerUrl::parse(gut).unwrap_or_else(|e| panic!("{gut}: {e}"));
        assert!(!u.as_str().ends_with('/'), "{gut} -> {}", u.as_str());
    }
    assert_eq!(
        ServerUrl::parse("https://lumen.mr-development.de/")
            .expect("url")
            .as_str(),
        "https://lumen.mr-development.de"
    );
    for schlecht in [
        "http://lumen.mr-development.de",
        "http://127.0.0.2:8000",
        "http://localhost.evil.org",
        "http://localhost@evil.org",
        "http://user@127.0.0.1",
        "http://[::1]:8000",
        "ftp://lumen.mr-development.de",
        "lumen.mr-development.de",
        "https://",
        "https://host?x=1",
        "https://host#frag",
        "https://exa mple.org",
        "",
    ] {
        match ServerUrl::parse(schlecht) {
            Err(NetError::Invalid(text)) => assert!(!text.is_empty()),
            andere => panic!("{schlecht:?} haette abgelehnt werden muessen: {andere:?}"),
        }
    }
}

#[test]
fn vorschau_nur_vom_eigenen_server() {
    let server = TestServer::start(fixtures);
    let mut net = net_fuer(&server);
    let id = Uuid::parse_str(ID).expect("uuid");
    net.send(NetRequest::Preview {
        id,
        url: "https://evil.example.org/x.jpg".into(),
    });
    net.send(NetRequest::Preview {
        id,
        url: "//evil.example.org/x.jpg".into(),
    });
    for e in warte(&mut net, 2, Duration::from_secs(10)) {
        match e {
            NetEvent::Preview { result, .. } => {
                assert!(matches!(result, Err(NetError::Invalid(_))), "{result:?}");
            }
            e => panic!("unerwartet: {e:?}"),
        }
    }
    assert!(
        server.anfragen().is_empty(),
        "keine Anfrage an fremde Ziele"
    );
}

#[test]
fn vorschau_ohne_jpeg_ist_ungueltig() {
    let server = TestServer::start(|_| Antwort::bytes(200, "image/png", b"\x89PNG\r\n\x1a\n"));
    let mut net = net_fuer(&server);
    net.send(NetRequest::Preview {
        id: Uuid::nil(),
        url: "/api/v1/marketplace/presets/x/preview.jpg".into(),
    });
    match eins(&mut net) {
        NetEvent::Preview { result, .. } => {
            assert!(matches!(result, Err(NetError::Invalid(_))), "{result:?}");
        }
        e => panic!("unerwartet: {e:?}"),
    }
}

#[test]
fn cancel_all_liefert_keine_events_mehr() {
    let server = TestServer::start(|a| {
        Antwort::Verzoegert(Duration::from_millis(300), Box::new(fixtures(a)))
    });
    let mut net = net_fuer(&server);
    for _ in 0..3 {
        net.send(NetRequest::Meta);
    }
    std::thread::sleep(Duration::from_millis(50));
    net.cancel_all();
    std::thread::sleep(Duration::from_millis(1200));
    let nach_abbruch = net.poll();
    assert!(nach_abbruch.is_empty(), "{nach_abbruch:?}");
    // Hoechstens der schon laufende Auftrag hat den Server erreicht.
    assert!(server.anfragen().len() <= 1, "{:?}", server.anfragen());

    // Neue Auftraege nach dem Abbruch laufen normal.
    let r = net.send(NetRequest::Meta);
    match eins(&mut net) {
        NetEvent::Meta { request_id, result } => {
            assert_eq!(request_id, r);
            assert!(result.is_ok());
        }
        e => panic!("unerwartet: {e:?}"),
    }
}

#[test]
fn vorschau_ohne_punkt_segmente() {
    let server = TestServer::start(fixtures);
    let mut net = net_fuer(&server);
    let id = Uuid::parse_str(ID).expect("uuid");
    let boese = [
        "/api/v1/marketplace/presets/../../meta",
        "/api/v1/marketplace/presets/x/../../../admin",
        "/api/v1/marketplace/presets/./x.jpg",
        "/api/v1/marketplace/presets/%2e%2e/meta",
        "/api/v1/marketplace/presets/%2E%2E/meta",
        "/api/v1/marketplace/presets/.%2E/meta",
        "/api/v1/marketplace/presets/x%2Fy.jpg",
        "/api/v1/marketplace/presets/x%5cy.jpg",
        "/api/v1/marketplace/presets/x\\y.jpg",
        "/api/v1/marketplace/../presets/x.jpg",
    ];
    for url in boese {
        net.send(NetRequest::Preview {
            id,
            url: url.into(),
        });
    }
    for e in warte(&mut net, boese.len(), Duration::from_secs(10)) {
        match e {
            NetEvent::Preview { result, .. } => {
                assert!(matches!(result, Err(NetError::Invalid(_))), "{result:?}");
            }
            e => panic!("unerwartet: {e:?}"),
        }
    }
    assert!(server.anfragen().is_empty(), "{:?}", server.anfragen());
}

#[test]
fn fehler_ohne_json_eigener_text() {
    let server = TestServer::start(|a| {
        if a.ziel.starts_with("/api/v1/meta") {
            Antwort::bytes(429, "text/html", b"<html>Too Many Requests</html>")
        } else if a.ziel.ends_with("/download") {
            Antwort::bytes(404, "text/plain", b"")
        } else if a.ziel.contains("/presets/") {
            Antwort::bytes(429, "text/plain", b"")
        } else {
            Antwort::bytes(404, "text/html", b"<html>Not Found</html>")
        }
    });
    let mut net = net_fuer(&server);
    let id = Uuid::parse_str(ID).expect("uuid");
    net.send(NetRequest::Meta);
    net.send(NetRequest::Download(id));
    net.send(NetRequest::Detail(id));
    net.send(NetRequest::List {
        genre: None,
        sort: Sort::New,
        cursor: None,
    });
    let zu_viele = "Zu viele Anfragen. Bitte versuche es später erneut.";
    let fehlt = "Preset nicht gefunden.";
    for e in warte(&mut net, 4, Duration::from_secs(10)) {
        let (fehler, text, code) = match e {
            NetEvent::Meta { result, .. } => (result.expect_err("429").to_string(), zu_viele, 429),
            NetEvent::Detail { result, .. } => {
                (result.expect_err("429").to_string(), zu_viele, 429)
            }
            NetEvent::Downloaded { result, .. } => {
                let e = result.expect_err("404");
                assert_eq!(
                    e,
                    NetError::Server {
                        code: "http_404".into(),
                        message: fehlt.into()
                    }
                );
                (e.to_string(), fehlt, 404)
            }
            NetEvent::Page { result, .. } => (result.expect_err("404").to_string(), fehlt, 404),
            e => panic!("unerwartet: {e:?}"),
        };
        assert_eq!(fehler, text, "HTTP {code}");
    }
}

#[test]
fn fehler_detail_als_text() {
    let server =
        TestServer::start(|_| Antwort::json(409, r#"{"detail":"Handle bereits vergeben."}"#));
    let mut net = net_fuer(&server);
    net.send(NetRequest::Meta);
    match eins(&mut net) {
        NetEvent::Meta { result, .. } => {
            assert_eq!(
                result.expect_err("409"),
                NetError::Server {
                    code: "http_409".into(),
                    message: "Handle bereits vergeben.".into()
                }
            );
        }
        e => panic!("unerwartet: {e:?}"),
    }
}

#[test]
fn kopf_gesendet_body_haengt_gesamtlimit() {
    let server = TestServer::start(|_| Antwort::KopfDannHaengen);
    let mut net = net_fuer(&server);
    net.__set_timeouts(Duration::from_millis(200), Duration::from_millis(600));
    let start = Instant::now();
    net.send(NetRequest::Detail(Uuid::nil()));
    match eins(&mut net) {
        NetEvent::Detail { result, .. } => {
            assert_eq!(result.expect_err("Zeitlimit"), NetError::Timeout);
        }
        e => panic!("unerwartet: {e:?}"),
    }
    let dauer = start.elapsed();
    assert!(dauer >= Duration::from_millis(500), "zu frueh: {dauer:?}");
    assert!(
        dauer < Duration::from_secs(5),
        "Gesamtlimit greift nicht: {dauer:?}"
    );
}

const RELEASES: &str = include_str!("../../../../schemas/fixtures/releases/valid/all-three.json");

fn releases_ereignis(server: &TestServer) -> NetEvent {
    let mut net = net_fuer(server);
    net.send(NetRequest::Releases);
    eins(&mut net)
}

#[test]
fn releases_gueltige_datei_ergibt_version() {
    let server = TestServer::start(|a| {
        assert_eq!(a.ziel, "/downloads/releases.json");
        Antwort::json(200, RELEASES)
    });
    match releases_ereignis(&server) {
        NetEvent::Releases { result, .. } => {
            let r = result.expect("gueltig");
            assert_eq!(r.version, Version::new(0, 1, 0));
            assert_eq!(r.files.len(), 3);
        }
        e => panic!("unerwartet: {e:?}"),
    }
}

#[test]
fn releases_kaputtes_json_ist_invalid() {
    let server = TestServer::start(|_| Antwort::json(200, "{kaputt"));
    match releases_ereignis(&server) {
        NetEvent::Releases { result, .. } => {
            assert!(matches!(result, Err(NetError::Invalid(_))), "{result:?}");
        }
        e => panic!("unerwartet: {e:?}"),
    }
}

#[test]
fn releases_404_ist_fehler() {
    let server = TestServer::start(|_| Antwort::json(404, r#"{"detail":"weg"}"#));
    match releases_ereignis(&server) {
        NetEvent::Releases { result, .. } => assert!(result.is_err(), "{result:?}"),
        e => panic!("unerwartet: {e:?}"),
    }
}

#[test]
fn releases_ueber_limit_ist_fehler() {
    let gross = format!(
        r#"{{"version":"0.1.0","pad":"{}"}}"#,
        "x".repeat(lumen_net::RELEASES_LIMIT as usize + 10)
    );
    let server = TestServer::start(move |_| Antwort::json(200, &gross));
    match releases_ereignis(&server) {
        NetEvent::Releases { result, .. } => assert!(result.is_err(), "{result:?}"),
        e => panic!("unerwartet: {e:?}"),
    }
}

#[test]
fn releases_ueberlebt_cancel_all() {
    let server = TestServer::start(|_| {
        Antwort::Verzoegert(
            Duration::from_millis(200),
            Box::new(Antwort::json(200, RELEASES)),
        )
    });
    let mut net = net_fuer(&server);
    let id = net.send(NetRequest::Releases);
    std::thread::sleep(Duration::from_millis(50));
    net.cancel_all();
    match eins(&mut net) {
        NetEvent::Releases { request_id, result } => {
            assert_eq!(request_id, id);
            assert!(result.is_ok());
        }
        e => panic!("unerwartet: {e:?}"),
    }
}
