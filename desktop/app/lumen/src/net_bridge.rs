//! `NetPort` (N9, Spec „Crate lumen-net“): die App spricht mit dem Netz nur
//! ueber diesen Port aus `logic()`. Echte Umsetzung `LazyNet` ueber
//! `lumen_net::Net`; Attrappe `FakeNet` in `tests/common/fake_net.rs`.
//!
//! Kein Netz beim Start: `LazyNet` startet den Thread `lumen-net` erst beim
//! ersten `send` (Nutzeraktion: Marketplace oeffnen, Preset-Dialog). Die
//! Server-Adresse wird erst dann geprueft; ist sie ungueltig, beantwortet
//! der Port jeden Auftrag sofort mit dem Fehler (kein Thread).

use lumen_net::{Net, NetError, NetEvent, NetRequest, ServerUrl};

/// Netz der App.
pub trait NetPort {
    /// Reiht einen Auftrag ein, liefert seine Nummer (steigend).
    fn send(&mut self, r: NetRequest) -> u64;
    /// Fertige Ereignisse (nie fuer abgebrochene Auftraege).
    fn poll(&mut self) -> Vec<NetEvent>;
    /// Bricht alle bisher gesendeten Auftraege ab (Bereich geschlossen).
    fn cancel_all(&mut self);
    /// Server-Adresse aus den Einstellungen (vor dem ersten `send`).
    fn set_server(&mut self, _server: &str) {}
}

/// Echter Port: `lumen_net::Net`, gestartet beim ersten `send`.
pub struct LazyNet {
    server: String,
    net: Option<Net>,
    /// Ungueltige Adresse: Ereignisse ohne Thread.
    local: Vec<NetEvent>,
    next_local: u64,
}

impl LazyNet {
    pub fn new(server: impl Into<String>) -> LazyNet {
        LazyNet {
            server: server.into(),
            net: None,
            local: Vec::new(),
            next_local: 1,
        }
    }

    /// Laeuft der Thread `lumen-net` schon?
    pub fn started(&self) -> bool {
        self.net.is_some()
    }
}

impl NetPort for LazyNet {
    fn send(&mut self, r: NetRequest) -> u64 {
        if self.net.is_none() {
            match ServerUrl::parse(&self.server) {
                Ok(url) => {
                    self.net = Some(Net::spawn(url, lumen_net::client_version!()));
                }
                Err(e) => {
                    let id = self.next_local;
                    self.next_local += 1;
                    self.local.extend(error_event(id, &r, e));
                    return id;
                }
            }
        }
        self.net.as_mut().map_or(0, |n| n.send(r))
    }

    fn poll(&mut self) -> Vec<NetEvent> {
        let mut out = std::mem::take(&mut self.local);
        if let Some(n) = self.net.as_mut() {
            out.extend(n.poll());
        }
        out
    }

    fn cancel_all(&mut self) {
        self.local.clear();
        if let Some(n) = self.net.as_mut() {
            n.cancel_all();
        }
    }

    fn set_server(&mut self, server: &str) {
        if self.net.is_none() {
            self.server = server.to_owned();
        }
    }
}

/// Fehlerantwort passend zum Auftrag (ungueltige Server-Adresse).
pub fn error_event(request_id: u64, r: &NetRequest, e: NetError) -> Option<NetEvent> {
    Some(match r {
        NetRequest::Meta => NetEvent::Meta {
            request_id,
            result: Err(e),
        },
        NetRequest::Releases => NetEvent::Releases {
            request_id,
            result: Err(e),
        },
        NetRequest::List { .. } => NetEvent::Page {
            request_id,
            result: Err(e),
        },
        NetRequest::Detail(_) => NetEvent::Detail {
            request_id,
            result: Err(e),
        },
        NetRequest::Preview { id, .. } => NetEvent::Preview {
            request_id,
            id: *id,
            result: Err(e),
        },
        NetRequest::Download(_) => NetEvent::Downloaded {
            request_id,
            result: Err(e),
        },
        NetRequest::Profile | NetRequest::SetHandle(_) => NetEvent::Profile {
            request_id,
            result: Err(e),
        },
        NetRequest::Publish { .. } => NetEvent::Published {
            request_id,
            result: Err(e),
        },
        NetRequest::Withdraw(id) => NetEvent::Withdrawn {
            request_id,
            id: *id,
            result: Err(e),
        },
        NetRequest::Report { id, .. } => NetEvent::Reported {
            request_id,
            id: *id,
            result: Err(e),
        },
        NetRequest::MyPublished => NetEvent::MyPublished {
            request_id,
            result: Err(e),
        },
        NetRequest::Login | NetRequest::CancelLogin | NetRequest::Logout => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kein_thread_vor_dem_ersten_auftrag() {
        let mut n = LazyNet::new("https://lumen.mr-development.de");
        assert!(!n.started());
        assert!(n.poll().is_empty());
        n.cancel_all();
        assert!(!n.started());
    }

    #[test]
    fn ungueltige_adresse_antwortet_ohne_thread() {
        let mut n = LazyNet::new("http://example.test");
        let id = n.send(NetRequest::Meta);
        assert!(!n.started());
        let e = n.poll();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].request_id(), Some(id));
        assert!(matches!(&e[0], NetEvent::Meta { result: Err(_), .. }));
    }
}
