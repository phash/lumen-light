//! Quelldatei eines Bildes: mmap fuer Kopf und Vorschau, Kopie fuer den Decode.
//!
//! Ruling 18 (Entscheidung F7): Ein read-only mmap loest unter Linux SIGBUS aus,
//! wenn die Datei waehrend des Mappings gekuerzt oder das Medium entfernt wird.
//! Deshalb lesen nur kurze, begrenzte Zugriffe (Kopf, eingebettete Vorschau) aus
//! dem Mapping; Half/Full-Decode arbeitet auf `read_all()`, einer eigenen Kopie.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use memmap2::Mmap;

use crate::RawError;

/// Hoechstens so viele Bytes liefert `head()`.
const HEAD_LEN: usize = 4096;

enum Backing {
    /// Datei von der Platte, read-only gemappt. Der `File` bleibt offen, damit
    /// `read_all()` dieselbe Datei (denselben Inode) liest wie das Mapping.
    Mapped { map: Mmap, file: File },
    /// Leere Datei: kein mmap der Laenge 0 (unter Linux ein Fehler).
    Empty,
    /// Puffer aus dem Speicher (Tests, spaeter Plugins).
    Owned(Arc<[u8]>),
}

/// Geoeffnete Bildquelle.
pub struct RawSource {
    name: String,
    backing: Backing,
    /// Zwischengespeicherte Kopie fuer den Decode (nur `Mapped`).
    copy: Mutex<Option<Arc<[u8]>>>,
    /// Anzahl echter Lesevorgaenge in `read_all()` (Tests: Datei nur einmal gelesen).
    disk_reads: AtomicUsize,
}

impl std::fmt::Debug for RawSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawSource")
            .field("name", &self.name)
            .field("len", &self.bytes().len())
            .finish_non_exhaustive()
    }
}

impl RawSource {
    /// Oeffnet eine Datei und mappt sie read-only.
    pub fn open(path: &Path) -> Result<RawSource, RawError> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let backing = if len == 0 {
            Backing::Empty
        } else {
            // SAFETY: Das Mapping ist read-only. Eine andere Anwendung kann die
            // Datei trotzdem aendern oder kuerzen; ein Zugriff hinter das neue
            // Dateiende loest SIGBUS aus. Darum lesen nur Kopf und Vorschau
            // (kurz, begrenzt) aus dem Mapping, der Decode nutzt `read_all()`
            // (Ruling 18). Dieses Restrisiko ist im Plan benannt.
            let map = unsafe { Mmap::map(&file)? };
            Backing::Mapped { map, file }
        };
        Ok(RawSource {
            name,
            backing,
            copy: Mutex::new(None),
            disk_reads: AtomicUsize::new(0),
        })
    }

    /// Quelle aus einem Puffer im Speicher; `read_all()` gibt ihn ohne Kopie zurueck.
    pub fn from_bytes(name: &str, bytes: Vec<u8>) -> RawSource {
        RawSource {
            name: name.to_string(),
            backing: Backing::Owned(bytes.into()),
            copy: Mutex::new(None),
            disk_reads: AtomicUsize::new(0),
        }
    }

    /// Sicht auf den gesamten Inhalt. Bei Dateien ist das das mmap: nur fuer
    /// Kopf- und Vorschau-Zugriffe verwenden, nicht fuer den Decode (Ruling 18).
    pub fn bytes(&self) -> &[u8] {
        match &self.backing {
            Backing::Mapped { map, .. } => map,
            Backing::Empty => &[],
            Backing::Owned(buf) => buf,
        }
    }

    /// Eigene Kopie des Inhalts fuer Half/Full-Decode. Wird beim ersten Aufruf
    /// aus der offenen Datei gelesen und danach zwischengespeichert. Eine
    /// inzwischen gekuerzte Datei liefert eine kuerzere Kopie (dann meldet der
    /// Decoder `Corrupt`), nie SIGBUS.
    pub fn read_all(&self) -> Result<Arc<[u8]>, RawError> {
        match &self.backing {
            Backing::Owned(buf) => Ok(Arc::clone(buf)),
            Backing::Empty => Ok(Arc::from(Vec::new())),
            Backing::Mapped { map, file } => {
                // Ein vergiftetes Mutex haelt nur ein Option<Arc>; der Inhalt bleibt gueltig.
                let mut slot = self.copy.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(copy) = slot.as_ref() {
                    return Ok(Arc::clone(copy));
                }
                self.disk_reads.fetch_add(1, Ordering::Relaxed);
                let mut reader: &File = file;
                reader.seek(SeekFrom::Start(0))?;
                let mut buf = Vec::with_capacity(map.len());
                reader.read_to_end(&mut buf)?;
                let copy: Arc<[u8]> = buf.into();
                *slot = Some(Arc::clone(&copy));
                Ok(copy)
            }
        }
    }

    /// Nur fuer Tests: wie oft `read_all()` die Datei wirklich gelesen hat.
    #[doc(hidden)]
    pub fn __disk_reads(&self) -> usize {
        self.disk_reads.load(Ordering::Relaxed)
    }

    /// Die ersten hoechstens 4096 Bytes.
    pub fn head(&self) -> &[u8] {
        let bytes = self.bytes();
        &bytes[..bytes.len().min(HEAD_LEN)]
    }

    /// Dateiendung klein geschrieben, ohne Punkt; leer ohne Endung.
    pub fn ext(&self) -> String {
        match self.name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
            _ => String::new(),
        }
    }

    /// Dateiname (ohne Verzeichnis) bzw. der Name aus `from_bytes`.
    pub fn name(&self) -> &str {
        &self.name
    }
}
