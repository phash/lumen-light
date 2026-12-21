//! N11 Schaerfe-Check (Spec „Schärfe prüfen“): Urteil je Bild und
//! Messversion, rein und ohne GPU. Die Messung selbst (`lumen_gpu::sharpness`)
//! liefert das Urteil; Katalog und App speichern bzw. zeigen es.

use serde::{Deserialize, Serialize};

/// Urteil des Schaerfe-Checks fuer eine Quelldatei.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SharpnessVerdict {
    /// Ein zusammenhaengender Bereich ist scharf.
    Sharp,
    /// Strukturierte Bloecke, aber kein ausreichend grosser scharfer Bereich.
    Unsharp,
    /// Keine strukturierten Bloecke: nicht beurteilbar (kein Rahmen).
    Unknown,
}

impl SharpnessVerdict {
    /// Name im Katalog (Migration 004) und in Berichten.
    pub fn wire_name(self) -> &'static str {
        match self {
            SharpnessVerdict::Sharp => "sharp",
            SharpnessVerdict::Unsharp => "unsharp",
            SharpnessVerdict::Unknown => "unknown",
        }
    }

    /// Gegenstueck zu `wire_name`; unbekannter Name = `None`.
    pub fn from_wire(s: &str) -> Option<SharpnessVerdict> {
        match s {
            "sharp" => Some(SharpnessVerdict::Sharp),
            "unsharp" => Some(SharpnessVerdict::Unsharp),
            "unknown" => Some(SharpnessVerdict::Unknown),
            _ => None,
        }
    }
}

/// Messversion der Urteilsregel (Konstanten `SHARP_MIN_BLOCKS`, Schwelle,
/// Messverfahren). Aendert sie sich, gelten gespeicherte Urteile als veraltet.
pub const SHARPNESS_VERDICT_VERSION: u32 = 1;

/// Schaerfe-Zustand eines Bildes fuer Filter und Rahmen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SharpnessState {
    /// Kein gueltiges Urteil: nie gemessen, Datei seither geaendert oder
    /// Messversion veraltet.
    #[default]
    Unchecked,
    Sharp,
    Unsharp,
    /// Gemessen, aber nicht beurteilbar (keine strukturierten Bloecke).
    Unknown,
}

/// Filter „Schärfe: alle / scharf / unscharf / ungeprüft“ (`[library.filter]`
/// Schluessel `sharpness`, Wire `all|sharp|unsharp|unchecked`).
/// `Unknown`-Bilder passen nur zu `All`: weder „unscharf“ (Aussortieren
/// trifft nie ein nicht beurteilbares Bild) noch „ungeprueft“.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SharpnessFilter {
    #[default]
    All,
    Sharp,
    Unsharp,
    Unchecked,
}

impl SharpnessFilter {
    /// Alle Werte in Anzeige-Reihenfolge.
    pub const ALL: [SharpnessFilter; 4] = [
        SharpnessFilter::All,
        SharpnessFilter::Sharp,
        SharpnessFilter::Unsharp,
        SharpnessFilter::Unchecked,
    ];

    /// Wire-Name (`all`, `sharp`, `unsharp`, `unchecked`).
    pub fn wire_name(self) -> &'static str {
        match self {
            SharpnessFilter::All => "all",
            SharpnessFilter::Sharp => "sharp",
            SharpnessFilter::Unsharp => "unsharp",
            SharpnessFilter::Unchecked => "unchecked",
        }
    }

    /// `true` fuer `All` (auch `skip_serializing_if` in `LibraryFilter`).
    pub fn is_all(&self) -> bool {
        *self == SharpnessFilter::All
    }

    /// Passt ein Bild mit Zustand `s` zum Filter?
    pub fn matches(self, s: SharpnessState) -> bool {
        match self {
            SharpnessFilter::All => true,
            SharpnessFilter::Sharp => s == SharpnessState::Sharp,
            SharpnessFilter::Unsharp => s == SharpnessState::Unsharp,
            SharpnessFilter::Unchecked => s == SharpnessState::Unchecked,
        }
    }
}

/// Gespeichertes Urteil (Katalog-Spalten `sharp_*`, Migration 004): Urteil,
/// Messversion und die Datei-Merkmale zur Messzeit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SharpnessRecord {
    pub verdict: SharpnessVerdict,
    pub version: u32,
    pub size: u64,
    pub mtime_ns: i64,
    /// Inhalts-Hash der Datei zur Messzeit, falls schon bekannt.
    pub sha256: Option<[u8; 32]>,
}

/// Zustand aus gespeichertem Urteil und aktuellen Datei-Merkmalen. Gueltig
/// ist ein Urteil der aktuellen `SHARPNESS_VERDICT_VERSION` fuer dieselbe
/// Datei: haben Urteil und Bild einen Inhalts-Hash, zaehlt nur dessen
/// Gleichheit, sonst Groesse + mtime (Spec „Inhalts-Hash, solange keiner da
/// ist Größe + mtime“, Preflight F12). Gleiche Regel wie das SQL in
/// `lumen-catalog::query` (`sharp_valid_sql`).
pub fn sharpness_state(
    rec: Option<&SharpnessRecord>,
    size: u64,
    mtime_ns: i64,
    content_sha256: Option<[u8; 32]>,
) -> SharpnessState {
    let Some(r) = rec else {
        return SharpnessState::Unchecked;
    };
    if r.version != SHARPNESS_VERDICT_VERSION {
        return SharpnessState::Unchecked;
    }
    let gleiche_datei = match (r.sha256, content_sha256) {
        (Some(a), Some(b)) => a == b,
        _ => r.size == size && r.mtime_ns == mtime_ns,
    };
    if !gleiche_datei {
        return SharpnessState::Unchecked;
    }
    match r.verdict {
        SharpnessVerdict::Sharp => SharpnessState::Sharp,
        SharpnessVerdict::Unsharp => SharpnessState::Unsharp,
        SharpnessVerdict::Unknown => SharpnessState::Unknown,
    }
}
