//! Kleiner HTTP/1.1-Testserver auf 127.0.0.1 (std `TcpListener`, ein Thread je Verbindung).
//!
//! Jede Verbindung bedient genau eine Anfrage und schliesst danach (`Connection: close`).
//! Die Antwort liefert eine Routen-Funktion; `Antwort::Haengen` beantwortet nie.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Antwort einer Route.
pub enum Antwort {
    /// Status, Content-Type, Inhalt.
    Daten {
        status: u16,
        content_type: &'static str,
        body: Vec<u8>,
    },
    /// Wartet die angegebene Zeit und antwortet dann mit dem inneren Ergebnis.
    Verzoegert(Duration, Box<Antwort>),
    /// Antwortet nie (Verbindung bleibt offen, bis der Server endet).
    Haengen,
    /// Schickt Status und Kopf (mit `Content-Length`), der Body kommt nie.
    KopfDannHaengen,
}

impl Antwort {
    pub fn json(status: u16, body: &str) -> Self {
        Self::Daten {
            status,
            content_type: "application/json",
            body: body.as_bytes().to_vec(),
        }
    }

    pub fn bytes(status: u16, content_type: &'static str, body: &[u8]) -> Self {
        Self::Daten {
            status,
            content_type,
            body: body.to_vec(),
        }
    }
}

/// Eingegangene Anfrage (Methode, Ziel inkl. Query, Kopf, Body nach `Content-Length`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anfrage {
    pub methode: String,
    pub ziel: String,
    pub kopf: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Anfrage {
    /// Erster Kopfwert (Name klein geschrieben).
    pub fn kopf(&self, name: &str) -> Option<&str> {
        self.kopf
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Body als `application/x-www-form-urlencoded` (ohne Prozent-Dekodierung von `+`).
    pub fn formular(&self) -> Vec<(String, String)> {
        String::from_utf8_lossy(&self.body)
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (k, v) = p.split_once('=').unwrap_or((p, ""));
                (dekodiere(k), dekodiere(v))
            })
            .collect()
    }

    pub fn feld(&self, name: &str) -> Option<String> {
        self.formular()
            .into_iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
    }
}

/// `%XX` und `+` dekodieren.
pub fn dekodiere(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

type Routen = dyn Fn(&Anfrage) -> Antwort + Send + Sync + 'static;

pub struct TestServer {
    addr: SocketAddr,
    anfragen: Arc<Mutex<Vec<Anfrage>>>,
    ende: Arc<AtomicBool>,
}

impl TestServer {
    pub fn start(routen: impl Fn(&Anfrage) -> Antwort + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        let addr = listener.local_addr().expect("local_addr");
        let anfragen = Arc::new(Mutex::new(Vec::new()));
        let ende = Arc::new(AtomicBool::new(false));
        let routen: Arc<Routen> = Arc::new(routen);
        {
            let anfragen = Arc::clone(&anfragen);
            let ende = Arc::clone(&ende);
            thread::Builder::new()
                .name("testserver".into())
                .spawn(move || {
                    for stream in listener.incoming() {
                        if ende.load(Ordering::SeqCst) {
                            break;
                        }
                        let Ok(stream) = stream else { continue };
                        let routen = Arc::clone(&routen);
                        let anfragen = Arc::clone(&anfragen);
                        let ende = Arc::clone(&ende);
                        thread::spawn(move || bediene(stream, &*routen, &anfragen, &ende));
                    }
                })
                .expect("testserver-Thread");
        }
        Self {
            addr,
            anfragen,
            ende,
        }
    }

    /// Basis-URL `http://127.0.0.1:<port>`.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn anfragen(&self) -> Vec<Anfrage> {
        self.anfragen.lock().expect("lock").clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.ende.store(true, Ordering::SeqCst);
        // Accept-Schleife aufwecken.
        let _ = TcpStream::connect(self.addr);
    }
}

fn lies_kopf(stream: &mut TcpStream) -> Option<Anfrage> {
    let mut puffer = Vec::new();
    let mut byte = [0u8; 1];
    while !puffer.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(0) | Err(_) => return None,
            Ok(_) => puffer.push(byte[0]),
        }
        if puffer.len() > 64 * 1024 {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&puffer);
    let mut zeilen = text.split("\r\n");
    let erste = zeilen.next()?;
    let mut teile = erste.split(' ');
    let methode = teile.next()?.to_string();
    let ziel = teile.next()?.to_string();
    let kopf: Vec<(String, String)> = zeilen
        .filter_map(|z| z.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let laenge = kopf
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    if laenge > 4 * 1024 * 1024 {
        return None;
    }
    let mut body = vec![0u8; laenge];
    stream.read_exact(&mut body).ok()?;
    Some(Anfrage {
        methode,
        ziel,
        kopf,
        body,
    })
}

fn bediene(
    mut stream: TcpStream,
    routen: &Routen,
    anfragen: &Mutex<Vec<Anfrage>>,
    ende: &AtomicBool,
) {
    let Some(anfrage) = lies_kopf(&mut stream) else {
        return;
    };
    anfragen.lock().expect("lock").push(anfrage.clone());
    let mut antwort = routen(&anfrage);
    loop {
        match antwort {
            Antwort::Verzoegert(dauer, innen) => {
                thread::sleep(dauer);
                antwort = *innen;
            }
            Antwort::Haengen => {
                while !ende.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(20));
                }
                return;
            }
            Antwort::KopfDannHaengen => {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1000\r\n\r\n{",
                );
                let _ = stream.flush();
                while !ende.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(20));
                }
                return;
            }
            Antwort::Daten {
                status,
                content_type,
                body,
            } => {
                let kopf = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(kopf.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
                return;
            }
        }
    }
}
