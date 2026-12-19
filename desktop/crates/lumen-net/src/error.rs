//! Fehler des Marketplace-Zugriffs. `Display` ist der Text fuer den Nutzer (echte Umlaute).

use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NetError {
    /// Server nicht erreichbar (Verbindung abgelehnt, Name unbekannt, TLS, Abbruch).
    #[error("Marketplace nicht erreichbar.")]
    Offline,
    /// Zeitlimit (Verbinden 10 s, gesamt 30 s) ueberschritten.
    #[error("Marketplace nicht erreichbar.")]
    Timeout,
    /// Server hat mit Fehlerstatus geantwortet. `message` kommt 1:1 vom Server
    /// (`{"detail": {"code", "message"}}`), sonst eigener Text, `code` dann `http_<status>`.
    #[error("{message}")]
    Server { code: String, message: String },
    /// App ist aelter als `minClientVersion` des Servers.
    #[error("Bitte Lumen aktualisieren.")]
    TooOld,
    /// Ungueltige Eingabe oder Antwort (fertiger Text fuer den Nutzer).
    #[error("{0}")]
    Invalid(String),
    /// Konto-Aufruf ohne Anmeldung.
    #[error("Bitte melde dich an.")]
    NotLoggedIn,
    /// Anmeldung ungueltig (API 401, Refresh abgelehnt); die App ist danach abgemeldet.
    #[error("Bitte erneut anmelden.")]
    Unauthorized,
}

impl NetError {
    /// Fehler aus einer HTTP-Fehlerantwort: Server-Format bevorzugt, sonst eigener Text.
    pub(crate) fn from_status(status: u16, body: &[u8]) -> Self {
        if status == 401 {
            return Self::Unauthorized;
        }
        if let Ok(e) = serde_json::from_slice::<crate::wire::ApiError>(body)
            && !e.detail.message.trim().is_empty()
        {
            return Self::Server {
                code: e.detail.code,
                message: e.detail.message,
            };
        }
        // Aeltere Routen antworten mit `{"detail": "Text"}`.
        if let Ok(serde_json::Value::Object(o)) = serde_json::from_slice::<serde_json::Value>(body)
            && let Some(serde_json::Value::String(text)) = o.get("detail")
            && !text.trim().is_empty()
        {
            return Self::Server {
                code: format!("http_{status}"),
                message: text.clone(),
            };
        }
        let message = match status {
            429 => "Zu viele Anfragen. Bitte versuche es später erneut.".to_string(),
            404 => "Preset nicht gefunden.".to_string(),
            _ => format!("Der Marketplace hat mit einem Fehler geantwortet (HTTP {status})."),
        };
        Self::Server {
            code: format!("http_{status}"),
            message,
        }
    }
}

impl From<ureq::Error> for NetError {
    fn from(e: ureq::Error) -> Self {
        use std::io::ErrorKind;
        match e {
            ureq::Error::Timeout(_) => Self::Timeout,
            ureq::Error::Io(io)
                if matches!(io.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
            {
                Self::Timeout
            }
            ureq::Error::BodyExceedsLimit(_) => {
                Self::Invalid("Antwort des Marketplace ist zu groß.".to_string())
            }
            _ => Self::Offline,
        }
    }
}

/// Text fuer Antworten, die nicht zum Wire-Format passen.
pub(crate) const TEXT_INVALID_ANSWER: &str = "Antwort des Marketplace ist ungültig.";
