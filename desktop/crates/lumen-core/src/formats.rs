//! Unterstuetzte Dateiendungen (Plan N6 Builder-Ruling 15): eine Liste fuer
//! App (Ordner blaettern, Dialogfilter) und Katalog (Import). Klein, ohne
//! Punkt; Gross/Klein der Datei ist egal.

/// Inhalt und Reihenfolge wie N3 `folder.rs`: die ersten `RAW_EXT_COUNT`
/// sind RAW, danach JPEG, PNG, TIFF.
pub const SUPPORTED_EXT: [&str; 16] = [
    "nef", "nrw", "cr2", "cr3", "arw", "raf", "dng", "orf", "rw2", "pef", "srw", "jpg", "jpeg",
    "png", "tif", "tiff",
];

/// Anzahl der RAW-Endungen am Anfang von `SUPPORTED_EXT`.
pub const RAW_EXT_COUNT: usize = 11;
