//! N11 Schaerfe-Check (Spec „Schärfe prüfen“): Urteil je Bild und
//! Messversion, rein und ohne GPU. Die Messung selbst (`lumen_gpu::sharpness`)
//! liefert das Urteil; Katalog und App speichern bzw. zeigen es.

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
