//! Loopback-Empfaenger fuer den Login-Callback (RFC 8252 7.3), Kurzlaeufer `lumen-net-login`.
//!
//! - bindet nur `127.0.0.1` auf einem ephemeren Port (Keycloak 26.8 ignoriert den Port bei Loopback-IP,
//!   `localhost` und `[::1]` lehnt der Client `lumen-desktop` ab),
//! - nimmt genau einen Callback `GET /callback?...` an und schliesst danach sofort,
//! - prueft `state` (falsch = Abbruch, kein Code wird weitergegeben),
//! - gibt nach dem Zeitlimit (5 min) oder beim Abbruch den Port frei.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::auth::Secret;

/// Ergebnis des Empfaengers.
#[derive(Debug)]
pub(crate) enum CallbackResult {
    /// Gueltiger Callback mit passendem `state`.
    Code(Secret),
    /// Keycloak meldet einen Fehler (`error=...`, z. B. abgebrochen).
    Denied,
    /// `state` fehlt oder passt nicht.
    BadState,
    /// Kein Callback innerhalb des Zeitlimits.
    Timeout,
    /// Von der App abgebrochen (Abmelden, neue Anmeldung, Ende).
    Cancelled,
}

const PAGE_OK: &str = "Anmeldung abgeschlossen, du kannst zur App zurück.";
const PAGE_FAILED: &str = "Anmeldung fehlgeschlagen. Bitte starte sie in Lumen neu.";
/// Hoechstgroesse des Anfragekopfs.
const HEAD_LIMIT: usize = 16 * 1024;
/// Gesamtfrist je Verbindung ab Annahme (auch gegen Sender, die Byte fuer Byte troepfeln);
/// zusaetzlich nie ueber das Ende der Anmeldung hinaus.
const CONN_DEADLINE: Duration = Duration::from_secs(5);
/// Schreibfrist fuer die Antwortseite.
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(25);

/// Laufender Empfaenger. Drop bricht nicht ab, dafuer [`Loopback::cancel`].
pub(crate) struct Loopback {
    pub(crate) port: u16,
    cancel: Arc<AtomicBool>,
}

impl Loopback {
    /// Bindet `127.0.0.1:0` und startet den Kurzlaeufer. `deliver` wird genau einmal gerufen,
    /// nachdem der Port geschlossen ist.
    pub(crate) fn start(
        expected_state: String,
        timeout: Duration,
        deliver: impl FnOnce(CallbackResult) + Send + 'static,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let cancel = Arc::new(AtomicBool::new(false));
        let abbruch = Arc::clone(&cancel);
        thread::Builder::new()
            .name("lumen-net-login".into())
            .spawn(move || {
                let ergebnis = accept_one(&listener, &expected_state, timeout, &abbruch);
                drop(listener);
                deliver(ergebnis);
            })?;
        Ok(Self { port, cancel })
    }

    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn accept_one(
    listener: &TcpListener,
    expected_state: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> CallbackResult {
    let ende = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return CallbackResult::Cancelled;
        }
        if Instant::now() >= ende {
            return CallbackResult::Timeout;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let frist = (Instant::now() + CONN_DEADLINE).min(ende);
                if let Some(ergebnis) = handle(stream, expected_state, frist) {
                    return ergebnis;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
            Err(_) => thread::sleep(POLL),
        }
    }
}

/// `None` = keine Callback-Anfrage (z. B. `/favicon.ico`), weiter warten.
fn handle(mut stream: TcpStream, expected_state: &str, frist: Instant) -> Option<CallbackResult> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let Some(ziel) = read_target(&mut stream, frist) else {
        respond(&mut stream, 400, PAGE_FAILED);
        return None;
    };
    let (pfad, query) = ziel.split_once('?').unwrap_or((ziel.as_str(), ""));
    if pfad != "/callback" {
        respond(&mut stream, 404, "Nicht gefunden.");
        return None;
    }
    let mut state = None;
    let mut code = None;
    let mut error = false;
    for paar in query.split('&') {
        let (k, v) = paar.split_once('=').unwrap_or((paar, ""));
        match k {
            "state" => state = Some(percent_decode(v)),
            "code" => code = Some(percent_decode(v)),
            "error" => error = true,
            _ => {}
        }
    }
    let state_ok = state.is_some_and(|s| constant_time_eq(s.as_bytes(), expected_state.as_bytes()));
    if !state_ok {
        respond(&mut stream, 400, PAGE_FAILED);
        return Some(CallbackResult::BadState);
    }
    if error {
        respond(&mut stream, 400, PAGE_FAILED);
        return Some(CallbackResult::Denied);
    }
    match code.filter(|c| !c.is_empty()) {
        Some(c) => {
            respond(&mut stream, 200, PAGE_OK);
            Some(CallbackResult::Code(Secret::new(c)))
        }
        None => {
            respond(&mut stream, 400, PAGE_FAILED);
            Some(CallbackResult::Denied)
        }
    }
}

/// Liest den Kopf bis `frist` und liefert das Ziel einer `GET`-Anfrage.
fn read_target(stream: &mut TcpStream, frist: Instant) -> Option<String> {
    let mut kopf = Vec::with_capacity(1024);
    let mut puffer = [0u8; 1024];
    while !kopf.windows(4).any(|w| w == b"\r\n\r\n") {
        let rest = frist.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            return None;
        }
        // Lesefrist = Restzeit (nie 0: das hiesse „ohne Frist“).
        stream.set_read_timeout(Some(rest)).ok()?;
        let n = stream.read(&mut puffer).ok()?;
        if n == 0 {
            return None;
        }
        kopf.extend_from_slice(&puffer[..n]);
        if kopf.len() > HEAD_LIMIT {
            return None;
        }
    }
    let erste = kopf.split(|&b| b == b'\r').next()?;
    let erste = std::str::from_utf8(erste).ok()?;
    let mut teile = erste.split(' ');
    let methode = teile.next()?;
    let ziel = teile.next()?;
    let version = teile.next()?;
    (methode == "GET" && version.starts_with("HTTP/1.")).then(|| ziel.to_string())
}

fn respond(stream: &mut TcpStream, status: u16, text: &str) {
    let grund = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Bad Request",
    };
    let body = format!(
        "<!DOCTYPE html><html lang=\"de\"><head><meta charset=\"utf-8\"><title>Lumen</title></head>\
         <body><p>{text}</p></body></html>"
    );
    let antwort = format!(
        "HTTP/1.1 {status} {grund}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'none'\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(antwort.as_bytes());
    let _ = stream.flush();
}

/// `%XX` und `+` dekodieren; ungueltige Folgen bleiben stehen.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len()
                && b[i + 1].is_ascii_hexdigit()
                && b[i + 2].is_ascii_hexdigit() =>
            {
                let hex = [b[i + 1], b[i + 2]];
                let wert = std::str::from_utf8(&hex)
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                    .unwrap_or(b'%');
                out.push(wert);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Sendet alle `takt` ein Byte eines nie endenden Anfragekopfs.
    fn langsamer_sender(port: u16, takt: Duration, dauer: Duration) {
        thread::spawn(move || {
            let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else {
                return;
            };
            let start = Instant::now();
            for b in b"GET /callback?state=x".iter().cycle() {
                if start.elapsed() > dauer || s.write_all(&[*b]).is_err() {
                    return;
                }
                thread::sleep(takt);
            }
        });
    }

    #[test]
    fn langsamer_sender_haelt_gesamtfrist_nicht_auf() {
        let (tx, rx) = mpsc::channel();
        let start = Instant::now();
        let l = Loopback::start("s".into(), Duration::from_millis(800), move |r| {
            let _ = tx.send(r);
        })
        .expect("start");
        langsamer_sender(l.port, Duration::from_millis(200), Duration::from_secs(20));
        let r = rx
            .recv_timeout(Duration::from_secs(4))
            .expect("Gesamtfrist muss trotz langsamem Sender greifen");
        assert!(matches!(r, CallbackResult::Timeout), "{r:?}");
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn langsamer_sender_blockiert_echten_callback_nicht_lange() {
        let (tx, rx) = mpsc::channel();
        let l = Loopback::start("s".into(), Duration::from_secs(60), move |r| {
            let _ = tx.send(r);
        })
        .expect("start");
        langsamer_sender(l.port, Duration::from_millis(200), Duration::from_secs(60));
        thread::sleep(Duration::from_millis(100));
        let port = l.port;
        thread::spawn(move || {
            if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
                let _ = s.write_all(b"GET /callback?code=c1&state=s HTTP/1.1\r\nHost: x\r\n\r\n");
                let mut rest = Vec::new();
                let _ = s.read_to_end(&mut rest);
            }
        });
        // Frist je Verbindung 5 s: danach kommt der echte Callback dran.
        let r = rx
            .recv_timeout(Duration::from_secs(9))
            .expect("Callback nach der Frist je Verbindung");
        assert!(matches!(r, CallbackResult::Code(_)), "{r:?}");
        l.cancel();
    }

    #[test]
    fn prozent_dekodieren() {
        assert_eq!(percent_decode("a%2Bb+c"), "a+b c");
        assert_eq!(percent_decode("abc%"), "abc%");
        assert_eq!(percent_decode("abc%4"), "abc%4");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("%+5"), "% 5");
        assert_eq!(percent_decode("x.y-z_~"), "x.y-z_~");
    }

    #[test]
    fn vergleich_zeitkonstant_korrekt() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }
}
