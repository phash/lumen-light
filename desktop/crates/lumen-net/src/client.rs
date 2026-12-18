//! Server-Adresse und HTTP-Client (ureq + rustls mit `ring`, Wurzeln ueber `rustls-platform-verifier`).
//!
//! Nur der Thread `lumen-net` ([`crate::Net`]) benutzt den Client.

use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use uuid::Uuid;

use crate::error::{NetError, TEXT_INVALID_ANSWER};
use crate::wire::{Meta, PresetDownload, PresetPage, PresetSummary};

/// Hoechstgroesse einer JSON-Antwort (Server-Bodies liegen weit darunter).
const JSON_LIMIT: u64 = 4 * 1024 * 1024;
/// Hoechstgroesse eines Vorschaubilds (Server: max. 1600 px, JPEG).
const PREVIEW_LIMIT: u64 = 8 * 1024 * 1024;
/// Vorschaubilder nur von diesem Pfad desselben Servers.
const PREVIEW_PREFIX: &str = "/api/v1/marketplace/presets/";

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
        let mut antwort = req.call()?;
        let status = antwort.status().as_u16();
        let bytes = antwort
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()?;
        if !(200..300).contains(&status) {
            return Err(NetError::from_status(status, &bytes));
        }
        Ok(bytes)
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
        self.get_json(&format!("{PREVIEW_PREFIX}{id}"), &[])
    }

    pub(crate) fn download(&self, id: Uuid) -> Result<PresetDownload, NetError> {
        self.get_json(&format!("{PREVIEW_PREFIX}{id}/download"), &[])
    }

    /// Vorschaubild ueber die `previewUrl` des Servers (nur relativer Pfad desselben Servers).
    pub(crate) fn preview(&self, url: &str) -> Result<Vec<u8>, NetError> {
        if !url.starts_with(PREVIEW_PREFIX) || url.contains("://") || url.contains('\\') {
            return Err(NetError::Invalid(TEXT_INVALID_ANSWER.to_string()));
        }
        let jpeg = self.get_bytes(url, &[], PREVIEW_LIMIT)?;
        if !jpeg.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Err(NetError::Invalid(TEXT_INVALID_ANSWER.to_string()));
        }
        Ok(jpeg)
    }
}
