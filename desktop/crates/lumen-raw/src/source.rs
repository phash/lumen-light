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
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use memmap2::Mmap;

use crate::RawError;

/// Hoechstens so viele Bytes liefert `head()`.
const HEAD_LEN: usize = 4096;
/// So viele Bytes liest `open_read` beim Oeffnen.
pub(crate) const READ_PREFIX: usize = 256 * 1024;
/// Groesste Datei, die `read_all()` ganz in den Speicher liest (Review r1
/// RAW-2): LibRaw nimmt ohnehin hoechstens 2 GiB (DNG 4 GiB) als Puffer.
/// Groesser = `Unsupported` ohne zu lesen; sonst bricht eine riesige Datei
/// (Video als `.NEF`, BigTIFF-Scan) den Prozess per Allokationsfehler bzw.
/// OOM-Killer ab.
pub const MAX_SOURCE_BYTES: u64 = 4 << 30;
/// Stueckgroesse beim Ganz-Lesen; dazwischen wird der Abbruch geprueft.
const READ_CHUNK: usize = 8 << 20;

/// Fehler beim Ganz-Lesen, gemerkt fuer `open_read` (Review r1 RAW-6).
#[derive(Debug, Clone)]
enum Gemerkt {
    Io(std::io::ErrorKind, String),
    ZuGross(u64),
    /// Reservieren scheiterte (Review r2 RAW-3): nicht bei jedem `bytes()`
    /// erneut die ganze Datei lesen.
    OutOfMemory,
}

impl Gemerkt {
    fn fehler(&self) -> RawError {
        match self {
            Gemerkt::Io(k, m) => RawError::Io(std::io::Error::new(*k, m.clone())),
            Gemerkt::ZuGross(n) => zu_gross(*n),
            Gemerkt::OutOfMemory => RawError::OutOfMemory,
        }
    }
}

fn zu_gross(len: u64) -> RawError {
    RawError::Unsupported {
        detail: format!(
            "Datei zu groß: {} MiB (höchstens {} MiB)",
            len >> 20,
            MAX_SOURCE_BYTES >> 20
        ),
    }
}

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
    /// beim ersten `bytes()`/`read_all()`, danach zwischengespeichert. Ein
    /// Lesefehler wird ebenfalls gemerkt und nicht bei jedem Aufruf neu
    /// versucht (Review r1 RAW-6); ein Abbruch wird nicht gemerkt.
    Read {
        file: File,
        len: u64,
        prefix: Box<[u8]>,
        full: OnceLock<Result<Arc<[u8]>, Gemerkt>>,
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

    /// Pfad, ueber den LibRaw denselben Inode wie das Mapping mit eigenen
    /// Lesezugriffen oeffnen kann (`libraw_open_file`), ohne mmap und ohne
    /// Ganzkopie: Linux `/proc/self/fd/<n>` der offenen Datei, also kein
    /// Wettlauf mit einer umbenannten oder ersetzten Datei. `None` (andere
    /// Systeme, `open_read`, Speicherquelle): `read_all()` verwenden.
    pub(crate) fn libraw_reopen_path(&self) -> Option<std::ffi::CString> {
        #[cfg(target_os = "linux")]
        if let Backing::Mapped { file, .. } = &self.backing {
            use std::os::fd::AsRawFd;
            return std::ffi::CString::new(format!("/proc/self/fd/{}", file.as_raw_fd())).ok();
        }
        None
    }

    /// Groesse in Bytes (bei `open_read` die Dateigroesse beim Oeffnen).
    fn len(&self) -> u64 {
        match &self.backing {
            Backing::Mapped { map, .. } => map.len() as u64,
            Backing::Empty => 0,
            Backing::Owned(buf) => buf.len() as u64,
            Backing::Read { len, full, .. } => match full.get() {
                Some(Ok(f)) => f.len() as u64,
                _ => *len,
            },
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
    /// `read_all()`); schlaegt das fehl (oder ist die Datei groesser als
    /// `MAX_SOURCE_BYTES`), bleibt es beim Kopf-Praefix, ohne erneuten
    /// Leseversuch (der Decoder meldet dann `Corrupt`, `read_all()` den
    /// gemerkten Fehler).
    pub fn bytes(&self) -> &[u8] {
        match &self.backing {
            Backing::Mapped { map, .. } => map,
            Backing::Empty => &[],
            Backing::Owned(buf) => buf,
            Backing::Read { prefix, full, .. } => {
                if full.get().is_none() {
                    let _ = self.read_all();
                }
                match full.get() {
                    Some(Ok(f)) => f,
                    _ => prefix,
                }
            }
        }
    }

    /// Eigene Kopie des Inhalts fuer Half/Full-Decode. Wird beim ersten Aufruf
    /// aus der offenen Datei gelesen und danach zwischengespeichert. Eine
    /// inzwischen gekuerzte Datei liefert eine kuerzere Kopie (dann meldet der
    /// Decoder `Corrupt`), nie SIGBUS. Dateien ueber `MAX_SOURCE_BYTES`
    /// ergeben `Unsupported`, ohne gelesen zu werden.
    pub fn read_all(&self) -> Result<Arc<[u8]>, RawError> {
        self.read_all_cancellable(&AtomicBool::new(false))
    }

    /// Wie `read_all`, liest aber in Stuecken und bricht mit
    /// `RawError::Cancelled` ab, sobald `cancel` gesetzt ist (Review r1
    /// RAW-10: grosse Dateien auf langsamen Laufwerken). Ein Abbruch wird
    /// nicht zwischengespeichert, ein spaeterer Aufruf liest erneut.
    pub fn read_all_cancellable(&self, cancel: &AtomicBool) -> Result<Arc<[u8]>, RawError> {
        match &self.backing {
            Backing::Owned(buf) => Ok(Arc::clone(buf)),
            Backing::Empty => Ok(Arc::from(Vec::new())),
            Backing::Read {
                file, len, full, ..
            } => {
                if let Some(f) = full.get() {
                    return f.clone().map_err(|g| g.fehler());
                }
                // Das Mutex verhindert, dass zwei Aufrufer gleichzeitig lesen.
                let _slot = self.copy.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(f) = full.get() {
                    return f.clone().map_err(|g| g.fehler());
                }
                if *len <= MAX_SOURCE_BYTES {
                    self.disk_reads.fetch_add(1, Ordering::Relaxed);
                }
                let gemerkt = match ganz_lesen(file, *len, cancel) {
                    Ok(copy) => Ok(copy),
                    Err(RawError::Cancelled) => return Err(RawError::Cancelled),
                    Err(RawError::Io(e)) => Err(Gemerkt::Io(e.kind(), e.to_string())),
                    Err(RawError::Unsupported { .. }) => Err(Gemerkt::ZuGross(*len)),
                    Err(RawError::OutOfMemory) => Err(Gemerkt::OutOfMemory),
                    Err(e) => return Err(e),
                };
                full.get_or_init(|| gemerkt).clone().map_err(|g| g.fehler())
            }
            Backing::Mapped { map, file } => {
                // Ein vergiftetes Mutex haelt nur ein Option<Arc>; der Inhalt bleibt gueltig.
                let mut slot = self.copy.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(copy) = slot.as_ref() {
                    return Ok(Arc::clone(copy));
                }
                if map.len() as u64 > MAX_SOURCE_BYTES {
                    return Err(zu_gross(map.len() as u64));
                }
                self.disk_reads.fetch_add(1, Ordering::Relaxed);
                let copy = ganz_lesen(file, map.len() as u64, cancel)?;
                *slot = Some(Arc::clone(&copy));
                Ok(copy)
            }
        }
    }

    /// Liest `buf.len()` Bytes ab `offset` ohne das mmap (positionelles
    /// Lesen auf der offenen Datei bzw. aus dem Speicher). Fuer Metadaten-
    /// Zugriffe ueber die ganze Datei (`read_meta`, Review r1 RAW-3): eine
    /// inzwischen gekuerzte Datei ergibt `UnexpectedEof` statt SIGBUS.
    pub(crate) fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        fn aus_speicher(b: &[u8], offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
            let start = usize::try_from(offset).map_err(|_| eof())?;
            let ende = start.checked_add(buf.len()).ok_or_else(eof)?;
            buf.copy_from_slice(b.get(start..ende).ok_or_else(eof)?);
            Ok(())
        }
        match &self.backing {
            Backing::Mapped { file, .. } => datei_lesen_bei(file, offset, buf),
            Backing::Empty => aus_speicher(&[], offset, buf),
            Backing::Owned(b) => aus_speicher(b, offset, buf),
            Backing::Read {
                file, prefix, full, ..
            } => {
                if let Some(Ok(f)) = full.get() {
                    return aus_speicher(f, offset, buf);
                }
                let ende = offset.saturating_add(buf.len() as u64);
                if ende <= prefix.len() as u64 {
                    aus_speicher(prefix, offset, buf)
                } else {
                    datei_lesen_bei(file, offset, buf)
                }
            }
        }
    }

    /// Groesse fuer `read_at`-Leser (bei `open_read` beim Oeffnen).
    pub(crate) fn source_len(&self) -> u64 {
        self.len()
    }

    /// `Read + Seek` ueber `read_at` (ohne mmap), fuer Kopfleser fremder
    /// Crates (`image`, kamadak-exif).
    pub(crate) fn reader(&self) -> SourceReader<'_> {
        SourceReader { src: self, pos: 0 }
    }

    /// Nur fuer Tests (Review r1 RAW-6): `open_read`-Quelle mit fremder
    /// Datei (z. B. ein Verzeichnis, dessen Lesen scheitert), vorgegebenem
    /// Kopf-Praefix und vorgegebener Groesse.
    #[doc(hidden)]
    pub fn __open_read_parts(name: &str, file: File, len: u64, prefix: Vec<u8>) -> RawSource {
        RawSource {
            name: name.to_string(),
            backing: Backing::Read {
                file,
                len,
                prefix: prefix.into_boxed_slice(),
                full: OnceLock::new(),
            },
            copy: Mutex::new(None),
            disk_reads: AtomicUsize::new(0),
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

fn eof() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        "Datei kuerzer als erwartet",
    )
}

/// Positionelles Lesen ohne den gemeinsamen Dateizeiger.
fn datei_lesen_bei(file: &File, mut offset: u64, mut buf: &mut [u8]) -> std::io::Result<()> {
    while !buf.is_empty() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(file, buf, offset)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(file, buf, offset)?;
        if n == 0 {
            return Err(eof());
        }
        buf = &mut buf[n..];
        offset += n as u64;
    }
    Ok(())
}

/// `Read + Seek` ueber `RawSource::read_at`.
pub(crate) struct SourceReader<'a> {
    src: &'a RawSource,
    pos: u64,
}

impl Read for SourceReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let rest = self.src.source_len().saturating_sub(self.pos);
        let n = usize::try_from(rest).unwrap_or(usize::MAX).min(buf.len());
        if n == 0 {
            return Ok(0);
        }
        self.src.read_at(self.pos, &mut buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for SourceReader<'_> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let ziel = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => self.src.source_len().checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = ziel.ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "Position vor Dateianfang")
        })?;
        Ok(self.pos)
    }
}

thread_local! {
    /// Testhaken: das naechste Reservieren in `ganz_lesen` auf diesem Thread
    /// scheitert (Review r2 RAW-3).
    static RESERVE_SCHEITERT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Nur fuer Tests: laesst das naechste Reservieren beim Ganz-Lesen auf dem
/// aufrufenden Thread mit `OutOfMemory` scheitern.
#[doc(hidden)]
pub fn __fail_next_reserve_on_this_thread() {
    RESERVE_SCHEITERT.with(|f| f.set(true));
}

/// Prueft fehlbar, ob `n` Bytes zu haben sind (unter Windows zaehlt die
/// Commit-Grenze), ohne sie zu behalten.
fn reserve_pruefen(n: usize) -> Result<(), RawError> {
    if RESERVE_SCHEITERT.with(|f| f.replace(false)) {
        return Err(RawError::OutOfMemory);
    }
    let mut probe: Vec<u8> = Vec::new();
    probe
        .try_reserve_exact(n)
        .map_err(|_| RawError::OutOfMemory)
}

/// Liest `file` ab Anfang ganz, hoechstens `MAX_SOURCE_BYTES`; `groesse` ist
/// die Groesse beim Oeffnen (Vorpruefung). Liest in Stuecken und prueft
/// dazwischen `cancel`. Reservieren ist fehlbar (`OutOfMemory` statt
/// Prozessabbruch).
///
/// Review r2 RAW-3: liest direkt in den `Arc` (eine Allokation in
/// Dateigroesse, keine Kopie danach); das Dateiende wird mit einem kleinen
/// Stapelpuffer geprueft statt durch Vergroessern des Puffers (das
/// verdoppelte die Kapazitaet). Nur wenn die Datei seit dem Oeffnen
/// gewachsen oder geschrumpft ist, folgt eine Kopie.
fn ganz_lesen(file: &File, groesse: u64, cancel: &AtomicBool) -> Result<Arc<[u8]>, RawError> {
    if groesse > MAX_SOURCE_BYTES {
        return Err(zu_gross(groesse));
    }
    let n = usize::try_from(groesse).map_err(|_| RawError::OutOfMemory)?;
    let mut reader: &File = file;
    reader.seek(SeekFrom::Start(0))?;
    reserve_pruefen(n)?;
    let genullt = Arc::<[u8]>::new_zeroed_slice(n);
    // SAFETY: der Speicher ist genullt, und Null ist ein gueltiges u8.
    let mut arc: Arc<[u8]> = unsafe { genullt.assume_init() };
    // Frisch angelegt, also einziger Besitzer.
    let ziel = Arc::get_mut(&mut arc).ok_or(RawError::OutOfMemory)?;
    let mut gelesen = 0usize;
    while gelesen < n {
        if cancel.load(Ordering::Relaxed) {
            return Err(RawError::Cancelled);
        }
        let ende = n.min(gelesen + READ_CHUNK);
        match reader.read(&mut ziel[gelesen..ende]) {
            Ok(0) => break,
            Ok(k) => gelesen += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    // Dateiende pruefen: ein Byte mehr bedeutet, die Datei ist gewachsen.
    let mut probe = [0u8; 1];
    let mehr = loop {
        match reader.read(&mut probe) {
            Ok(k) => break k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    };
    if mehr == 0 {
        if gelesen == n {
            return Ok(arc);
        }
        // Geschrumpft: kuerzere Kopie (selten).
        return Ok(Arc::from(&arc[..gelesen]));
    }
    // Gewachsen (selten): weiter in einen Vec, hoechstens ein Byte ueber der
    // Grenze, dann ablehnen.
    let mut buf: Vec<u8> = Vec::new();
    buf.try_reserve_exact(gelesen + 1 + READ_CHUNK)
        .map_err(|_| RawError::OutOfMemory)?;
    buf.extend_from_slice(&arc[..gelesen]);
    drop(arc);
    buf.push(probe[0]);
    let mut begrenzt = reader.take((MAX_SOURCE_BYTES + 1).saturating_sub(buf.len() as u64));
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(RawError::Cancelled);
        }
        if buf.len() == buf.capacity() {
            buf.try_reserve(READ_CHUNK)
                .map_err(|_| RawError::OutOfMemory)?;
        }
        let k = (&mut begrenzt)
            .take(READ_CHUNK as u64)
            .read_to_end(&mut buf)?;
        if k == 0 {
            break;
        }
    }
    if buf.len() as u64 > MAX_SOURCE_BYTES {
        return Err(zu_gross(buf.len() as u64));
    }
    Ok(buf.into())
}
