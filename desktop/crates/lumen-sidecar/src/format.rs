//! Begleitdatei-Format Version 1 (Spec „Format (Version 1)“).
//!
//! Schreiben: UTF-8, LF, 2 Leerzeichen Einzug, abschliessender Zeilenumbruch,
//! Schluessel in fester Reihenfolge. Unbekannte Schluessel oben und in
//! `image` werden beim Lesen ignoriert und beim Schreiben nicht erhalten;
//! `editState` ist streng (`deny_unknown_fields`, siehe `read`).

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use lumen_core::edit_state::ImageEditState;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Formatversion; jede Aenderung an `editState` erhoeht sie.
pub const SIDECAR_VERSION: u64 = 1;

const FINGERPRINT_PREFIX: &str = "sha256:";

/// SHA-256 ueber den gesamten Inhalt der Bilddatei.
/// Wire-Form: `sha256:` + 64 Hex-Zeichen (klein).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Fingerabdruck muss „sha256:“ plus 64 kleine Hex-Zeichen sein.")]
pub struct FingerprintError;

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(FINGERPRINT_PREFIX)?;
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl FromStr for Fingerprint {
    type Err = FingerprintError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let hex = s
            .strip_prefix(FINGERPRINT_PREFIX)
            .ok_or(FingerprintError)?
            .as_bytes();
        if hex.len() != 64 {
            return Err(FingerprintError);
        }
        let nibble = |c: u8| match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            _ => Err(FingerprintError),
        };
        let mut out = [0u8; 32];
        let (pairs, _) = hex.as_chunks::<2>();
        for (o, pair) in out.iter_mut().zip(pairs) {
            *o = nibble(pair[0])? << 4 | nibble(pair[1])?;
        }
        Ok(Self(out))
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = Cow::<'de, str>::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Fingerprint {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Fingerprint".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "SHA-256 ueber den gesamten Dateiinhalt des Fotos",
            "type": "string",
            "pattern": "^sha256:[0-9a-f]{64}$"
        })
    }
}

/// Bezug auf das Foto. Nur Information bzw. Pruefung, nicht Schluessel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageRef {
    /// Dateiname des Fotos beim Schreiben (Information fuer N6).
    pub file_name: String,
    /// Nur im Ausweichordner: absoluter Pfad des Fotos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Bytes der Bilddatei.
    pub size: u64,
    /// SHA-256 ueber den gesamten Dateiinhalt.
    pub fingerprint: Fingerprint,
}

/// Inhalt einer Begleitdatei (ohne die Versionsnummer, die immer
/// `SIDECAR_VERSION` ist).
#[derive(Clone, Debug, PartialEq)]
pub struct SidecarFile {
    /// App und Version, nur Information.
    pub writer: String,
    /// RFC 3339 UTC mit Millisekunden (`rfc3339_utc_millis`).
    pub saved_at: String,
    pub image: ImageRef,
    pub edit_state: ImageEditState,
}

/// Schreibform in fester Schluesselreihenfolge.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WireOut<'a> {
    lumen_sidecar: u64,
    writer: &'a str,
    saved_at: &'a str,
    image: &'a ImageRef,
    edit_state: &'a ImageEditState,
}

/// Leseform (Stufe 4 in `read`); unbekannte Schluessel oben werden ignoriert,
/// `lumenSidecar` hat `read` schon geprueft.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIn {
    pub writer: String,
    pub saved_at: String,
    pub image: ImageRef,
    pub edit_state: ImageEditState,
}

/// Lumen-Begleitdatei `<foto>.lumen` (Format Version 1). Unbekannte
/// Schluessel oben und in `image` sind erlaubt und werden ignoriert;
/// `editState` ist streng.
#[derive(JsonSchema)]
#[schemars(rename = "LumenSidecar")]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct SchemaRoot {
    /// Formatversion, heute 1.
    #[schemars(schema_with = "version_schema")]
    lumen_sidecar: u64,
    /// App und Version, nur Information.
    writer: String,
    /// RFC 3339 UTC mit Millisekunden, Zeitpunkt des Schreibens.
    saved_at: String,
    image: ImageRef,
    /// Bearbeitungsstand (`ImageEditState`, wie `GET /images/{id}/edit`
    /// ohne `revision`).
    edit_state: ImageEditState,
}

fn version_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "integer", "const": SIDECAR_VERSION })
}

/// Bytes der Datei: 2 Leerzeichen Einzug, LF, abschliessender Zeilenumbruch.
pub fn to_bytes(f: &SidecarFile) -> Vec<u8> {
    let wire = WireOut {
        lumen_sidecar: SIDECAR_VERSION,
        writer: &f.writer,
        saved_at: &f.saved_at,
        image: &f.image,
        edit_state: &f.edit_state,
    };
    let mut out = serde_json::to_vec_pretty(&wire).expect("Begleitdatei serialisierbar");
    out.push(b'\n');
    out
}

/// JSON-Schema der Begleitdatei (aus den serde-Typen erzeugt).
pub fn json_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(SchemaRoot)).expect("Schema serialisierbar")
}
