//! Server-Adresse und HTTP-Client (ureq + rustls mit `ring`, Wurzeln ueber `rustls-platform-verifier`).
//!
//! Nur der Thread `lumen-net` ([`crate::Net`]) benutzt den Client.

use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use uuid::Uuid;

use crate::auth::Secret;
use crate::error::{NetError, TEXT_INVALID_ANSWER};
use crate::releases::{RELEASES_LIMIT, Releases, parse_releases};
use crate::wire::{Meta, PresetDownload, PresetPage, PresetSummary};

/// Hoechstgroesse einer JSON-Antwort (Server-Bodies liegen weit darunter).
const JSON_LIMIT: u64 = 4 * 1024 * 1024;
/// Hoechstgroesse eines Vorschaubilds (Server: max. 1600 px, JPEG).
const PREVIEW_LIMIT: u64 = 8 * 1024 * 1024;
/// Pfad der einzelnen Marketplace-Presets (Detail, Download, Vorschau, Zurueckziehen, Melden).
/// Vorschaubilder kommen nur von unterhalb dieses Pfads desselben Servers.
pub(crate) const PRESETS_PATH: &str = "/api/v1/marketplace/presets/";

const TEXT_URL_INVALID: &str = "Server-Adresse ist ungültig.";
const TEXT_URL_HTTPS: &str = "Server-Adresse muss mit https:// beginnen.";

/// Geprueft: `https://<host>[:port][/pfad]`, `http://` nur fuer `127.0.0.1` und `localhost`.
/// Ohne Nutzerinfo, Query, Fragment und abschliessenden Schraegstrich.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerUrl {
    url: String,
    loopback: bool,
}

impl ServerUrl {
    pub fn parse(text: &str) -> Result<Self, NetError> {
        let ungueltig = || NetError::Invalid(TEXT_URL_INVALID.to_string());
        let text = text.trim();
        let (schema, rest) = text.split_once("://").ok_or_else(ungueltig)?;
        let schema = schema.to_ascii_lowercase();
        if rest
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '@' | '\\'))
        {
            return Err(ungueltig());
        }
        let (autoritaet, pfad) = match rest.find('/') {
            Some(i) => rest.split_at(i),
            None => (rest, ""),
        };
        let (host, port) = match autoritaet.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (autoritaet, None),
        };
        let host_ok = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
        let port_ok = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0));
        if !host_ok || !port_ok {
            return Err(ungueltig());
        }
        let loopback = host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost");
        match schema.as_str() {
            "https" => {}
            "http" if loopback => {}
            "http" => return Err(NetError::Invalid(TEXT_URL_HTTPS.to_string())),
            _ => return Err(NetError::Invalid(TEXT_URL_HTTPS.to_string())),
        }
        let pfad = pfad.trim_end_matches('/');
        Ok(Self {
            url: format!("{schema}://{autoritaet}{pfad}"),
            loopback,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.url
    }

    /// `schema://host[:port]` ohne Pfad.
    pub fn origin(&self) -> &str {
        let nach_schema = self.url.find("://").map_or(0, |i| i + 3);
        match self.url[nach_schema..].find('/') {
            Some(i) => &self.url[..nach_schema + i],
            None => &self.url,
        }
    }

    /// `true` fuer `127.0.0.1`/`localhost` (Tests, lokaler Server).
    pub fn is_loopback(&self) -> bool {
        self.loopback
    }
}

/// Blockierender Client, lebt im Thread `lumen-net`.
pub(crate) struct Client {
    agent: ureq::Agent,
    base: ServerUrl,
    version: semver::Version,
}

impl Client {
    pub(crate) fn new(
        base: ServerUrl,
        version: semver::Version,
        connect: Duration,
        total: Duration,
    ) -> Self {
        // Spec: rustls mit Provider ring. rustls 0.23.48 markiert ring als veraltet, weil es keinen
        // Post-Quanten-Schluesseltausch kann; der dafuer noetige aws-lc-rs braucht cmake/NASM im
        // Windows-Build und ist hier bewusst nicht gewaehlt.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let mut config = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_connect(Some(connect))
            .timeout_global(Some(total))
            .http_status_as_error(false)
            .https_only(!base.is_loopback())
            // Keine Weiterleitungen: nie zu einem anderen Host, 3xx wird ein Server-Fehler.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent(format!("Lumen/{version}"));
        if base.is_loopback() {
            config = config.proxy(None);
        }
        Self {
            agent: config.build().new_agent(),
            base,
            version,
        }
    }

    /// Ohne Anmeldung (nie ein `Authorization`-Kopf).
    fn get_bytes(
        &self,
        pfad: &str,
        query: &[(&str, &str)],
        limit: u64,
    ) -> Result<Vec<u8>, NetError> {
        let url = format!("{}{}", self.base.as_str(), pfad);
        let mut req = self.agent.get(&url);
        for (k, v) in query {
            req = req.query(*k, *v);
        }
        ok_or_error(read_answer(req.call(), limit)?)
    }

    fn get_json<T: DeserializeOwned>(
        &self,
        pfad: &str,
        query: &[(&str, &str)],
    ) -> Result<T, NetError> {
        let bytes = self.get_bytes(pfad, query, JSON_LIMIT)?;
        serde_json::from_slice(&bytes)
            .map_err(|_| NetError::Invalid(TEXT_INVALID_ANSWER.to_string()))
    }

    /// `GET /api/v1/meta`; App aelter als `minClientVersion` = [`NetError::TooOld`].
    pub(crate) fn meta(&self) -> Result<Meta, NetError> {
        let meta: Meta = self.get_json("/api/v1/meta", &[])?;
        if self.version < meta.min_client_version {
            return Err(NetError::TooOld);
        }
        Ok(meta)
    }

    /// `GET /downloads/releases.json` (Update-Hinweis); ungueltige Datei = `Invalid`.
    pub(crate) fn releases(&self) -> Result<Releases, NetError> {
        let bytes = self.get_bytes("/downloads/releases.json", &[], RELEASES_LIMIT)?;
        parse_releases(&bytes).ok_or_else(|| NetError::Invalid(TEXT_INVALID_ANSWER.to_string()))
    }

    pub(crate) fn list(
        &self,
        genre: Option<&str>,
        sort: &str,
        cursor: Option<&str>,
    ) -> Result<PresetPage, NetError> {
        let mut query = vec![("sort", sort)];
        if let Some(g) = genre {
            query.push(("genre", g));
        }
        if let Some(c) = cursor {
            query.push(("cursor", c));
        }
        self.get_json("/api/v1/marketplace/presets", &query)
    }

    pub(crate) fn detail(&self, id: Uuid) -> Result<PresetSummary, NetError> {
        self.get_json(&format!("{PRESETS_PATH}{id}"), &[])
    }

    pub(crate) fn download(&self, id: Uuid) -> Result<PresetDownload, NetError> {
        self.get_json(&format!("{PRESETS_PATH}{id}/download"), &[])
    }

    /// Vorschaubild ueber die `previewUrl` des Servers (nur relativer Pfad desselben Servers,
    /// ohne Punkt-Segmente, auch nicht kodiert). Nie mit Anmeldung.
    pub(crate) fn preview(&self, url: &str) -> Result<Vec<u8>, NetError> {
        if !preview_url_ok(url) {
            return Err(NetError::Invalid(TEXT_INVALID_ANSWER.to_string()));
        }
        let jpeg = self.get_bytes(url, &[], PREVIEW_LIMIT)?;
        if !jpeg.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Err(NetError::Invalid(TEXT_INVALID_ANSWER.to_string()));
        }
        Ok(jpeg)
    }
}

/// Status und Body (begrenzt) einer Antwort.
fn read_answer(
    antwort: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    limit: u64,
) -> Result<(u16, Vec<u8>), NetError> {
    let mut antwort = antwort?;
    let status = antwort.status().as_u16();
    let bytes = antwort
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()?;
    Ok((status, bytes))
}

fn ok_or_error((status, bytes): (u16, Vec<u8>)) -> Result<Vec<u8>, NetError> {
    if !(200..300).contains(&status) {
        return Err(NetError::from_status(status, &bytes));
    }
    Ok(bytes)
}

fn parse_json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, NetError> {
    serde_json::from_slice(bytes).map_err(|_| NetError::Invalid(TEXT_INVALID_ANSWER.to_string()))
}

/// `previewUrl` nur als Pfad unterhalb von [`PRESETS_PATH`]: kein Schema, kein `\\`,
/// keine Punkt-Segmente (`..`, `.`), auch nicht prozentkodiert (`%2e`, `%2f`, `%5c`).
pub(crate) fn preview_url_ok(url: &str) -> bool {
    if !url.starts_with(PRESETS_PATH) || url.contains("://") || url.contains('\\') {
        return false;
    }
    let klein = url.to_ascii_lowercase();
    if ["%2e", "%2f", "%5c"].iter().any(|k| klein.contains(k)) {
        return false;
    }
    let pfad = url.split(['?', '#']).next().unwrap_or(url);
    !pfad.split('/').any(|seg| seg == ".." || seg == ".")
}

/// HTTP-Methode der Konto-Aufrufe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Get,
    Post,
    Patch,
    Delete,
}

/// Body eines Konto-Aufrufs: Content-Type und Bytes.
pub(crate) struct Payload {
    pub(crate) content_type: String,
    pub(crate) bytes: Vec<u8>,
    /// Eigenes Gesamt-Zeitlimit dieser Anfrage statt des Agent-Limits (Veroeffentlichen).
    pub(crate) total: Option<Duration>,
}

impl Client {
    /// Konto-Aufruf mit `Authorization: Bearer`. Nur fuer Pfade, die ein Konto brauchen.
    pub(crate) fn authed(
        &self,
        method: Method,
        pfad: &str,
        bearer: &Secret,
        payload: Option<Payload>,
    ) -> Result<Vec<u8>, NetError> {
        let url = format!("{}{}", self.base.as_str(), pfad);
        let auth = format!("Bearer {}", bearer.expose());
        let antwort = match (method, payload) {
            (Method::Get, _) => self.agent.get(&url).header("Authorization", &auth).call(),
            (Method::Delete, _) => self
                .agent
                .delete(&url)
                .header("Authorization", &auth)
                .call(),
            (Method::Post, p) | (Method::Patch, p) => {
                let req = if method == Method::Post {
                    self.agent.post(&url)
                } else {
                    self.agent.patch(&url)
                };
                let req = req.header("Authorization", &auth);
                match p {
                    Some(Payload {
                        content_type,
                        bytes,
                        total: Some(total),
                    }) => req
                        .config()
                        .timeout_global(Some(total))
                        .build()
                        .content_type(content_type)
                        .send(bytes),
                    Some(p) => req.content_type(p.content_type).send(p.bytes),
                    None => req.send_empty(),
                }
            }
        };
        ok_or_error(read_answer(antwort, JSON_LIMIT)?)
    }

    pub(crate) fn authed_json<T: DeserializeOwned>(
        &self,
        method: Method,
        pfad: &str,
        bearer: &Secret,
        payload: Option<Payload>,
    ) -> Result<T, NetError> {
        parse_json(&self.authed(method, pfad, bearer, payload)?)
    }

    /// `true`, wenn `url` auf demselben Ursprung (Schema, Host, Port) wie der Server liegt.
    pub(crate) fn same_origin(&self, url: &str) -> bool {
        // Auf Bytes vergleichen: ein Mehrbyte-Zeichen an der Grenze darf nie zu einer Panik fuehren.
        let origin = self.base.origin().as_bytes();
        let url_b = url.as_bytes();
        url_b
            .get(..origin.len())
            .is_some_and(|kopf| kopf.eq_ignore_ascii_case(origin))
            && url_b.get(origin.len()) == Some(&b'/')
            && !url
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    }

    /// GET einer absoluten Adresse desselben Ursprungs (OIDC-Discovery), ohne Anmeldung.
    pub(crate) fn get_absolute_json<T: DeserializeOwned>(&self, url: &str) -> Result<T, NetError> {
        if !self.same_origin(url) {
            return Err(NetError::Invalid(TEXT_INVALID_ANSWER.to_string()));
        }
        parse_json(&ok_or_error(read_answer(
            self.agent.get(url).call(),
            JSON_LIMIT,
        )?)?)
    }

    /// POST `application/x-www-form-urlencoded` an Keycloak (Token, Widerruf). Liefert auch
    /// Fehlerstatus zurueck, damit der Aufrufer `invalid_grant` erkennt.
    pub(crate) fn post_form(
        &self,
        url: &str,
        form: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), NetError> {
        if !self.same_origin(url) {
            return Err(NetError::Invalid(TEXT_INVALID_ANSWER.to_string()));
        }
        read_answer(
            self.agent.post(url).send_form(form.iter().copied()),
            JSON_LIMIT,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> Client {
        Client::new(
            ServerUrl::parse("http://127.0.0.1:8000").expect("url"),
            semver::Version::new(0, 1, 0),
            Duration::from_secs(1),
            Duration::from_secs(1),
        )
    }

    #[test]
    fn same_origin_ohne_panik_bei_mehrbyte_zeichen() {
        let c = client();
        // 'ä' (2 Byte) liegt genau auf der Grenze der Ursprungslaenge.
        assert!(!c.same_origin("http://127.0.0.1:800ä/x"));
        assert!(!c.same_origin("http://127.0.0.1:80ää"));
        assert!(!c.same_origin("ä"));
        assert!(!c.same_origin("http://127.0.0.1:8000ä/x"));
        assert!(c.same_origin("http://127.0.0.1:8000/auth/x"));
        assert!(c.same_origin("HTTP://127.0.0.1:8000/auth/x"));
        assert!(!c.same_origin("http://127.0.0.1:8000"));
        assert!(!c.same_origin("http://127.0.0.1:80001/x"));
        assert!(!c.same_origin("http://127.0.0.1:8000.evil.org/x"));
    }
}
