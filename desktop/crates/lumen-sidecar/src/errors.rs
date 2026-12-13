//! Fehler beim Schreiben einer Begleitdatei.

use std::io;

use crate::store::Loaded;

/// Ergebnis von `SidecarStore::write` im Fehlerfall. `Conflict` traegt den
/// aktuellen Stand auf der Platte; er entsteht einmal je Schreibversuch, ein
/// `Box` waere nur Laerm an jeder Musterstelle.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// Die Begleitdatei hat sich seit dem letzten Lesen oder Schreiben
    /// geaendert (oder ist nicht lesbar): nichts geschrieben.
    #[error("Begleitdatei wurde ausserhalb geaendert")]
    Conflict { current: Loaded },
    /// Ordner nicht beschreibbar und kein Datenordner zum Ausweichen.
    #[error("Ordner nicht beschreibbar und kein Ausweichordner vorhanden")]
    NoFallbackDir,
    /// Bearbeitungsstand ungueltig (nicht endlich, ausserhalb des Bereichs):
    /// nichts geschrieben, keine Datei angefasst. Eine Wiederholung mit
    /// demselben Stand scheitert wieder (CORE-2, Ruling).
    #[error("Bearbeitungsstand ungültig, nicht gespeichert: {0}")]
    Invalid(#[from] lumen_core::validate::ValidationError),
    /// Echter E/A-Fehler (voll, Netz weg, ...): Wiederholung beim Aufrufer.
    #[error(transparent)]
    Io(#[from] io::Error),
}
