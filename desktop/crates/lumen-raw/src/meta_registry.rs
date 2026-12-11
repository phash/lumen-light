//! Schluessel-Wert-Metadaten (Plugin-Nahtstelle N6, Entscheidung F6):
//! `MetadataReader`-Trait und `MetadataRegistry`. Eingebaut sind LibRaw (RAW)
//! und EXIF (JPEG/PNG/TIFF) mit Schluesseln ohne Praefix (`BUILTIN_KEYS`);
//! fremde Leser duerfen nur Schluessel mit `x.`-Praefix liefern (Regel der
//! Plugin-Manifeste, `lumen-plugin-manifest` `validate.rs`), alles andere
//! wird verworfen. Der Katalog schreibt eingebaute Schluessel in Spalten,
//! `x.`-Schluessel nach `plugin_meta`.

use std::collections::HashSet;
use std::sync::Arc;

use crate::{DecoderRegistry, RawError, RawMeta, RawSource, TaskCx};

/// Schluessel eines Metadatums.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MetaKey(pub String);

/// Wert eines Metadatums. `Time` = naive Sekunden seit 1970 (Kamerazeit).
#[derive(Debug, Clone, PartialEq)]
pub enum MetaValue {
    Text(String),
    Int(i64),
    Real(f64),
    Time(i64),
}

/// Ein Metadaten-Leser (eingebaut oder spaeter Plugin).
pub trait MetadataReader: Send + Sync {
    /// Stabile Kennung (`libraw`, `exif`, Plugin-ID).
    fn id(&self) -> &str;
    /// Metadaten der Quelle, nie Pixel. Ein Fehler laesst nur diesen Leser aus.
    fn read_meta(
        &self,
        src: &RawSource,
        cx: &TaskCx,
    ) -> Result<Vec<(MetaKey, MetaValue)>, RawError>;
}

/// Schluessel der eingebauten Leser (= Spalten der Tabelle `images`).
pub const BUILTIN_KEYS: [&str; 12] = [
    "make",
    "model",
    "lens",
    "focal_len",
    "iso",
    "f_number",
    "exposure_time",
    "captured_at",
    "orientation",
    "width",
    "height",
    "compression",
];

/// `true` fuer einen gueltigen Plugin-Schluessel (`x.` plus mindestens ein Zeichen).
fn plugin_schluessel(k: &str) -> bool {
    k.len() > 2 && k.starts_with("x.")
}

/// `RawMeta` -> Schluessel-Wert-Paare; leere Felder fehlen.
fn paare(m: RawMeta) -> Vec<(MetaKey, MetaValue)> {
    let mut v = Vec::new();
    let text = |k: &str, t: String, v: &mut Vec<(MetaKey, MetaValue)>| {
        if !t.is_empty() {
            v.push((MetaKey(k.to_owned()), MetaValue::Text(t)));
        }
    };
    text("make", m.make, &mut v);
    text("model", m.model, &mut v);
    if let Some(l) = m.lens {
        text("lens", l, &mut v);
    }
    if let Some(e) = m.exposure_time {
        text("exposure_time", e, &mut v);
    }
    if let Some(c) = m.compression {
        text("compression", c.wire_name().to_owned(), &mut v);
    }
    let mut zahl = |k: &str, w: MetaValue| v.push((MetaKey(k.to_owned()), w));
    if let Some(f) = m.focal_len {
        zahl("focal_len", MetaValue::Real(f64::from(f)));
    }
    if let Some(i) = m.iso {
        zahl("iso", MetaValue::Int(i64::from(i)));
    }
    if let Some(f) = m.f_number {
        zahl("f_number", MetaValue::Real(f64::from(f)));
    }
    if let Some(t) = m.captured_at {
        zahl("captured_at", MetaValue::Time(t));
    }
    zahl("orientation", MetaValue::Int(i64::from(m.exif_orientation)));
    if let Some(w) = m.width {
        zahl("width", MetaValue::Int(i64::from(w)));
    }
    if let Some(h) = m.height {
        zahl("height", MetaValue::Int(i64::from(h)));
    }
    v
}

/// Eingebauter Leser fuer RAW ueber LibRaw (`open_buffer` ohne `unpack`).
#[derive(Debug)]
pub struct LibRawMetaReader {
    reg: DecoderRegistry,
}

impl Default for LibRawMetaReader {
    fn default() -> LibRawMetaReader {
        LibRawMetaReader {
            reg: DecoderRegistry::with_builtin(),
        }
    }
}

impl MetadataReader for LibRawMetaReader {
    fn id(&self) -> &str {
        "libraw"
    }

    /// Nicht-RAW-Quellen: leer (dafuer ist `ExifMetaReader` da).
    fn read_meta(
        &self,
        src: &RawSource,
        cx: &TaskCx,
    ) -> Result<Vec<(MetaKey, MetaValue)>, RawError> {
        if !DecoderRegistry::is_raw(src) {
            return Ok(Vec::new());
        }
        self.reg.read_meta(src, cx).map(paare)
    }
}

/// Eingebauter Leser fuer JPEG/PNG/TIFF (Bildkopf + EXIF ueber kamadak-exif).
#[derive(Debug)]
pub struct ExifMetaReader {
    reg: DecoderRegistry,
}

impl Default for ExifMetaReader {
    fn default() -> ExifMetaReader {
        ExifMetaReader {
            reg: DecoderRegistry::with_builtin(),
        }
    }
}

impl MetadataReader for ExifMetaReader {
    fn id(&self) -> &str {
        "exif"
    }

    /// RAW-Quellen: leer (dafuer ist `LibRawMetaReader` da).
    fn read_meta(
        &self,
        src: &RawSource,
        cx: &TaskCx,
    ) -> Result<Vec<(MetaKey, MetaValue)>, RawError> {
        if DecoderRegistry::is_raw(src) {
            return Ok(Vec::new());
        }
        self.reg.read_meta(src, cx).map(paare)
    }
}

struct Eintrag {
    reader: Arc<dyn MetadataReader>,
    builtin: bool,
}

/// Geordnete Metadaten-Leser: eingebaute zuerst, dann registrierte in
/// Registrierungsreihenfolge. Bei doppeltem Schluessel gewinnt der erste.
pub struct MetadataRegistry {
    readers: Vec<Eintrag>,
}

impl std::fmt::Debug for MetadataRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.readers.iter().map(|e| e.reader.id()))
            .finish()
    }
}

impl MetadataRegistry {
    /// `LibRawMetaReader` und `ExifMetaReader`.
    pub fn with_builtin() -> MetadataRegistry {
        let builtin = |reader: Arc<dyn MetadataReader>| Eintrag {
            reader,
            builtin: true,
        };
        MetadataRegistry {
            readers: vec![
                builtin(Arc::new(LibRawMetaReader::default())),
                builtin(Arc::new(ExifMetaReader::default())),
            ],
        }
    }

    /// Fremder Leser: nur `x.`-Schluessel werden uebernommen.
    pub fn register(&mut self, reader: Arc<dyn MetadataReader>) {
        self.readers.push(Eintrag {
            reader,
            builtin: false,
        });
    }

    /// Nur die fremden (registrierten) Leser, nur `x.`-Schluessel, jeder
    /// hoechstens einmal. Fuer Aufrufer, die die eingebauten Werte schon
    /// ueber `read_meta` haben (Katalog-Import Phase 2): kein zweites
    /// Oeffnen/Parsen durch LibRaw bzw. EXIF; ohne Plugins eine leere
    /// Schleife.
    pub fn read_plugins(&self, src: &RawSource, cx: &TaskCx) -> Vec<(MetaKey, MetaValue)> {
        let mut gesehen: HashSet<MetaKey> = HashSet::new();
        let mut out = Vec::new();
        for e in self.readers.iter().filter(|e| !e.builtin) {
            if cx.is_cancelled() {
                break;
            }
            let Ok(paare) = e.reader.read_meta(src, cx) else {
                continue;
            };
            for (k, v) in paare {
                if plugin_schluessel(&k.0) && gesehen.insert(k.clone()) {
                    out.push((k, v));
                }
            }
        }
        out
    }

    /// Alle Leser nacheinander; Fehler eines Lesers lassen nur ihn aus.
    /// Eingebaute liefern nur `BUILTIN_KEYS`, fremde nur `x.`-Schluessel;
    /// jeder Schluessel hoechstens einmal (der erste gewinnt).
    pub fn read_all(&self, src: &RawSource, cx: &TaskCx) -> Vec<(MetaKey, MetaValue)> {
        let mut gesehen: HashSet<MetaKey> = HashSet::new();
        let mut out = Vec::new();
        for e in &self.readers {
            if cx.is_cancelled() {
                break;
            }
            let Ok(paare) = e.reader.read_meta(src, cx) else {
                continue;
            };
            for (k, v) in paare {
                let erlaubt = if e.builtin {
                    BUILTIN_KEYS.contains(&k.0.as_str())
                } else {
                    plugin_schluessel(&k.0)
                };
                if erlaubt && gesehen.insert(k.clone()) {
                    out.push((k, v));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Eingebauter Leser, der seine Aufrufe zaehlt.
    struct Zaehler(Arc<AtomicUsize>);

    impl MetadataReader for Zaehler {
        fn id(&self) -> &str {
            "zaehler"
        }

        fn read_meta(
            &self,
            _src: &RawSource,
            _cx: &TaskCx,
        ) -> Result<Vec<(MetaKey, MetaValue)>, RawError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(vec![
                (MetaKey("make".to_owned()), MetaValue::Text("A".to_owned())),
                (MetaKey("x.a".to_owned()), MetaValue::Int(1)),
            ])
        }
    }

    #[test]
    fn plugins_ohne_eingebaute_leser() {
        let n = Arc::new(AtomicUsize::new(0));
        let mut reg = MetadataRegistry {
            readers: vec![Eintrag {
                reader: Arc::new(Zaehler(Arc::clone(&n))),
                builtin: true,
            }],
        };
        let src = RawSource::from_bytes("a.jpg", vec![0xFF, 0xD8, 0xFF]);
        let cx = TaskCx::default();
        assert!(reg.read_plugins(&src, &cx).is_empty());
        assert_eq!(
            n.load(Ordering::SeqCst),
            0,
            "eingebauter Leser nicht gerufen"
        );
        let m = Arc::new(AtomicUsize::new(0));
        reg.register(Arc::new(Zaehler(Arc::clone(&m))));
        let v = reg.read_plugins(&src, &cx);
        assert_eq!(
            v,
            vec![(MetaKey("x.a".to_owned()), MetaValue::Int(1))],
            "nur x.-Schluessel"
        );
        assert_eq!((n.load(Ordering::SeqCst), m.load(Ordering::SeqCst)), (0, 1));
        let _ = reg.read_all(&src, &cx);
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }
}
