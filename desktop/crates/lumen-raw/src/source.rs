//! Quelldatei eines Bildes: mmap fuer Kopf und Vorschau, Kopie fuer den Decode.
//!
//! Ruling 18 (Entscheidung F7): Ein read-only mmap loest unter Linux SIGBUS aus,
//! wenn die Datei waehrend des Mappings gekuerzt oder das Medium entfernt wird.
//! Deshalb lesen nur kurze, begrenzte Zugriffe (Kopf, eingebettete Vorschau) aus
//! dem Mapping; Half/Full-Decode arbeitet auf `read_all()`, einer eigenen Kopie.
//!
//! N6 (A43, F7): Auf Wechseldatentraegern und Netzlaufwerken wird nie gemappt.
//! `open_read` liest beim Oeffnen nur einen Kopf-Praefix (256 KiB); `bytes()`
//! und `read_all()` lesen die Datei dann einmal ganz in den Speicher. Unter
//! Linux mit `O_NOATIME`, wenn erlaubt (A63).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use memmap2::Mmap;

use crate::RawError;

/// Hoechstens so viele Bytes liefert `head()`.
const HEAD_LEN: usize = 4096;
/// So viele Bytes liest `open_read` beim Oeffnen.
pub(crate) const READ_PREFIX: usize = 256 * 1024;

/// Oeffnet eine Datei nur lesend. Linux: mit `O_NOATIME` (A63); verweigert
/// das System es (`EPERM`, fremde Datei), still ohne.
pub(crate) fn open_file_read(path: &Path) -> std::io::Result<File> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOATIME)
            .open(path)
        {
            Err(e) if e.raw_os_error() == Some(libc::EPERM) => File::open(path),
            other => other,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        File::open(path)
    }
}

fn dateiname(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

enum Backing {
    /// Datei von der Platte, read-only gemappt. Der `File` bleibt offen, damit
    /// `read_all()` dieselbe Datei (denselben Inode) liest wie das Mapping.
    Mapped { map: Mmap, file: File },
    /// Leere Datei: kein mmap der Laenge 0 (unter Linux ein Fehler).
    Empty,
    /// Puffer aus dem Speicher (Tests, spaeter Plugins).
    Owned(Arc<[u8]>),
    /// Datei ohne mmap (`open_read`): Kopf-Praefix sofort, der ganze Inhalt
    /// beim ersten `bytes()`/`read_all()`, danach zwischengespeichert.
    Read {
        file: File,
        len: u64,
        prefix: Box<[u8]>,
        full: OnceLock<Arc<[u8]>>,
    },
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
            .field("len", &self.len())
            .field("mapped", &self.is_mapped())
            .finish_non_exhaustive()
    }
}

impl RawSource {
    /// Oeffnet eine Datei und mappt sie read-only.
    pub fn open(path: &Path) -> Result<RawSource, RawError> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let name = dateiname(path);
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

    /// Oeffnet eine Datei ohne mmap (Wechseldatentraeger, Netzlaufwerke,
    /// A43): liest sofort hoechstens 256 KiB Kopf, den Rest erst bei
    /// `bytes()`/`read_all()` (dann einmal ganz).
    pub fn open_read(path: &Path) -> Result<RawSource, RawError> {
        let file = open_file_read(path)?;
        let len = file.metadata()?.len();
        let mut prefix =
            Vec::with_capacity(READ_PREFIX.min(usize::try_from(len).unwrap_or(READ_PREFIX)));
        (&file).take(READ_PREFIX as u64).read_to_end(&mut prefix)?;
        Ok(RawSource {
            name: dateiname(path),
            backing: Backing::Read {
                file,
                len,
                prefix: prefix.into_boxed_slice(),
                full: OnceLock::new(),
            },
            copy: Mutex::new(None),
            disk_reads: AtomicUsize::new(0),
        })
    }

    /// `true`, wenn der Inhalt per mmap gelesen wird (nur `open`).
    pub fn is_mapped(&self) -> bool {
        matches!(self.backing, Backing::Mapped { .. })
    }

    /// Groesse in Bytes (bei `open_read` die Dateigroesse beim Oeffnen).
    fn len(&self) -> u64 {
        match &self.backing {
            Backing::Mapped { map, .. } => map.len() as u64,
            Backing::Empty => 0,
            Backing::Owned(buf) => buf.len() as u64,
            Backing::Read { len, full, .. } => full.get().map_or(*len, |f| f.len() as u64),
        }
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
    /// Bei `open_read` liest der erste Aufruf die Datei ganz (wie
    /// `read_all()`); schlaegt das fehl, bleibt es beim Kopf-Praefix (der
    /// Decoder meldet dann `Corrupt`, `read_all()` den Lesefehler).
    pub fn bytes(&self) -> &[u8] {
        match &self.backing {
            Backing::Mapped { map, .. } => map,
            Backing::Empty => &[],
            Backing::Owned(buf) => buf,
            Backing::Read { prefix, full, .. } => {
                if full.get().is_none() {
                    let _ = self.read_all();
                }
                full.get().map_or(prefix, |f| f)
            }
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
            Backing::Read {
                file, len, full, ..
            } => {
                if let Some(f) = full.get() {
                    return Ok(Arc::clone(f));
                }
                // Das Mutex verhindert, dass zwei Aufrufer gleichzeitig lesen.
                let _slot = self.copy.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(f) = full.get() {
                    return Ok(Arc::clone(f));
                }
                self.disk_reads.fetch_add(1, Ordering::Relaxed);
                let copy = ganz_lesen(file, usize::try_from(*len).unwrap_or(0))?;
                Ok(Arc::clone(full.get_or_init(|| copy)))
            }
            Backing::Mapped { map, file } => {
                // Ein vergiftetes Mutex haelt nur ein Option<Arc>; der Inhalt bleibt gueltig.
                let mut slot = self.copy.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(copy) = slot.as_ref() {
                    return Ok(Arc::clone(copy));
                }
                self.disk_reads.fetch_add(1, Ordering::Relaxed);
                let copy = ganz_lesen(file, map.len())?;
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

    /// Die ersten hoechstens 4096 Bytes (bei `open_read` aus dem Praefix,
    /// ohne die Datei ganz zu lesen).
    pub fn head(&self) -> &[u8] {
        let bytes = match &self.backing {
            Backing::Read { prefix, .. } => prefix,
            _ => self.bytes(),
        };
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

/// Liest `file` ab Anfang ganz; `groesse` ist nur die Kapazitaetsschaetzung.
fn ganz_lesen(file: &File, groesse: usize) -> Result<Arc<[u8]>, RawError> {
    let mut reader: &File = file;
    reader.seek(SeekFrom::Start(0))?;
    let mut buf = Vec::with_capacity(groesse);
    reader.read_to_end(&mut buf)?;
    Ok(buf.into())
}
