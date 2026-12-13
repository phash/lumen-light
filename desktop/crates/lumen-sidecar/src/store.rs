//! Suchen, Lesen und Schreiben der Begleitdatei eines Fotos (Spec „Name und
//! Ort“, „Lesen, Pruefen, Ausnahmen“, „Konflikt“).
//!
//! - Suche: zuerst neben dem Foto, dann im Ausweichordner. Gibt es beide:
//!   `Newer`/`Unreadable` auf einer Seite gewinnt (sperrt das Schreiben,
//!   daneben zuerst); beide `Ok` -> neueres `savedAt`, Gleichstand -> daneben
//!   (Plan-Ruling 10); eine gueltige Datei schlaegt eine `Corrupt`; beide
//!   `Corrupt` -> daneben. Eine Ausweichdatei zaehlt nur, wenn ihr
//!   `image.path` der kanonische Pfad des Fotos ist; sonst gilt sie als nicht
//!   vorhanden und wird nie geloescht, ueberschrieben oder nach `.bak`
//!   verschoben (auch ohne lesbaren Pfad, z. B. aus einer neueren Version
//!   mit anderem `image`-Aufbau: Final-Review 2).
//! - Schreiben: neben das Foto; scheitert schon das Anlegen oder Schreiben
//!   der Temp-Datei mit einem Schreibschutz-Fehler, still in den
//!   Ausweichordner (gemerkt je Ordner fuer die Lebenszeit des Stores). Ein
//!   gescheitertes Umbenennen (Sperre unter Windows) ist ein `Io`-Fehler zum
//!   Wiederholen. Ein `Corrupt`-Ziel wird vor dem Ersetzen nach `.bak`
//!   gesichert. Nach erfolgreichem Schreiben daneben wird die eigene
//!   Ausweichdatei geloescht, aber nur wenn sie gueltig (`Ok`) ist.
//! - Konflikt: vor dem Umbenennen wird der aktuelle Stand (wie `load` ihn
//!   findet, also die Datei, die die App verfolgt, nicht unbedingt das
//!   Schreibziel) mit dem erwarteten verglichen. `Newer` und `Unreadable`
//!   sind immer ein Konflikt.

use std::collections::HashSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use lumen_core::validate::Validate;
use sha2::{Digest, Sha256};

use crate::atomic::{Step, is_readonly_error, write_atomic_steps};
use crate::errors::WriteError;
use crate::format::{SidecarFile, to_bytes};
use crate::locate::{EXT, FALLBACK_SUBDIR, beside_path, fallback_name, fallback_path, path_text};
use crate::read::{Parsed, parse};
use crate::time::parse_rfc3339_millis;

/// Groesste Begleitdatei, die gelesen wird (Final-Review 3). Eine echte
/// Datei hat wenige KB (Masken, Kurvenpunkte, Rand bei 8 Punkten bzw. 4+4
/// Masken); 4 MiB lassen viel Luft, ohne dass eine riesige Datei neben dem
/// Foto den Speicher frisst. Groesser = `Unreadable` (nie ueberschrieben).
pub const MAX_SIDECAR_BYTES: u64 = 4 * 1024 * 1024;

/// Eigene Temp-Dateien, die aelter sind, gelten als liegen geblieben.
const TEMP_MAX_AGE: Duration = Duration::from_secs(10 * 60);
/// Endung der XMP-Dateien, die der Katalog schreibt (N6 Task 19).
const XMP_EXT: &str = ".xmp";

/// Stand einer Begleitdatei auf der Platte (zuletzt gelesen oder
/// geschrieben). Gleich = unveraendert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskState {
    pub len: u64,
    pub mtime: Option<SystemTime>,
    pub sha256: [u8; 32],
}

impl DiskState {
    fn of(bytes: &[u8], mtime: Option<SystemTime>) -> Self {
        Self {
            len: bytes.len() as u64,
            mtime,
            sha256: Sha256::digest(bytes).into(),
        }
    }
}

/// Wo eine Begleitdatei liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Location {
    /// `<foto>.lumen` neben dem Foto.
    Beside,
    /// `data_dir/sidecars/<hash>.lumen`.
    Fallback,
}

/// Ergebnis von `load`. `Ok` ist gross, entsteht aber einmal je Lesen und
/// wird sofort ausgepackt (wie `Parsed`).
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Loaded {
    /// Keine (eigene) Begleitdatei.
    Missing,
    /// Gelesen und geprueft.
    Ok {
        file: SidecarFile,
        at: Location,
        disk: DiskState,
    },
    /// Aus einer neueren Lumen-Version: nie ueberschreiben.
    Newer { at: Location, disk: DiskState },
    /// Kaputt: vor dem ersten Schreiben nach `.bak` sichern.
    Corrupt {
        at: Location,
        disk: DiskState,
        reason: String,
    },
    /// E/A-Fehler beim Lesen: nie ueberschreiben.
    Unreadable { at: Location, error: io::Error },
}

impl Loaded {
    fn disk(&self) -> Option<&DiskState> {
        match self {
            Loaded::Ok { disk, .. } | Loaded::Newer { disk, .. } | Loaded::Corrupt { disk, .. } => {
                Some(disk)
            }
            Loaded::Missing | Loaded::Unreadable { .. } => None,
        }
    }
}

/// Erfolgreich geschrieben.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    pub at: Location,
    pub disk: DiskState,
}

/// Sucht die Begleitdatei eines Fotos (daneben, dann im Ausweichordner unter
/// `data_dir`).
pub fn load(photo: &Path, data_dir: Option<&Path>) -> Loaded {
    let canonical = std::fs::canonicalize(photo).ok();
    load_inner(photo, canonical.as_deref(), data_dir)
}

/// Legt `data_dir/sidecars` bei Bedarf an (Linux 0700, auch fuer neu
/// angelegte Elternordner) und liefert den Pfad.
pub fn ensure_fallback_dir(data_dir: &Path) -> io::Result<PathBuf> {
    let dir = data_dir.join(FALLBACK_SUBDIR);
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(&dir)?;
    Ok(dir)
}

/// Loescht in `dir` eigene Temp-Dateien (`.*.lumen.<pid>.<zaehler>.tmp`,
/// seit N6 auch `.*.xmp.<pid>.<zaehler>.tmp` der XMP-Schreibvorgaenge des
/// Katalogs, A62), die aelter als 10 Minuten sind. Andere Dateien bleiben. Liefert die Zahl
/// der geloeschten Dateien.
pub fn cleanup_temp(dir: &Path, now: SystemTime) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for e in rd.flatten() {
        if !e.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        if !is_own_temp(&e.file_name().to_string_lossy()) {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age > TEMP_MAX_AGE);
        if old && std::fs::remove_file(e.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// `.<stamm>.lumen.<ziffern>.<ziffern>.tmp` bzw. `.<stamm>.xmp.<ziffern>.<ziffern>.tmp`
fn is_own_temp(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('.').and_then(|r| r.strip_suffix(".tmp")) else {
        return false;
    };
    let digits =
        |s: Option<&str>| s.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
    let mut it = rest.rsplitn(3, '.');
    let (counter, pid, stem) = (it.next(), it.next(), it.next());
    let own_ext = |s: &str| {
        [EXT, XMP_EXT]
            .iter()
            .any(|e| s.len() > e.len() && s.ends_with(e))
    };
    digits(counter) && digits(pid) && stem.is_some_and(own_ext)
}

/// Schreibt Begleitdateien und merkt sich schreibgeschuetzte Ordner.
#[derive(Debug, Default)]
pub struct SidecarStore {
    data_dir: Option<PathBuf>,
    readonly_dirs: HashSet<PathBuf>,
    rename_fault: Option<io::Error>,
}

impl SidecarStore {
    /// `data_dir`: Datenordner der App (`app_dirs::data_dir()`); `None` =
    /// kein Ausweichen moeglich.
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        Self {
            data_dir,
            readonly_dirs: HashSet::new(),
            rename_fault: None,
        }
    }

    /// Datenordner, mit dem der Store angelegt wurde.
    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    /// Testnaht: das naechste `rename` eines Schreibvorgangs scheitert mit
    /// `e` (z. B. Sperre durch Virenscanner unter Windows).
    #[doc(hidden)]
    pub fn fail_next_rename(&mut self, e: io::Error) {
        self.rename_fault = Some(e);
    }

    /// Schreibt `file` fuer `photo`. `expected` = zuletzt gelesener oder
    /// geschriebener Stand (`None`: es gab keine Datei). Weicht der aktuelle
    /// Stand ab, wird nichts geschrieben (`Conflict`); eine fehlende Datei
    /// ist kein Konflikt. `image.path` setzt der Store je Ort (daneben
    /// keiner, im Ausweichordner der kanonische Pfad).
    // Grosser Err (`Conflict` traegt `Loaded`): ein Aufruf je Autosave,
    // Interface laut Plan Task 3.
    #[allow(clippy::result_large_err)]
    pub fn write(
        &mut self,
        photo: &Path,
        file: &SidecarFile,
        expected: Option<&DiskState>,
    ) -> Result<Written, WriteError> {
        // Nie einen Stand schreiben, den der Leser als defekt verwirft
        // (`null` fuer NaN): sonst ginge beim naechsten Oeffnen die ganze
        // Bearbeitung verloren (CORE-2). Vor jedem Zugriff auf die Platte.
        file.edit_state.validate()?;
        let canonical = std::fs::canonicalize(photo)?;
        let folder = canonical
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let mut file = file.clone();

        if !self.readonly_dirs.contains(&folder) {
            file.image.path = None;
            let target = beside_path(photo);
            match self.try_write(
                photo,
                &canonical,
                &target,
                &file,
                expected,
                Location::Beside,
            ) {
                Ok(w) => {
                    self.remove_own_fallback(&canonical);
                    return Ok(w);
                }
                Err(Attempt::NotWritable(_)) => {
                    self.readonly_dirs.insert(folder);
                }
                Err(Attempt::Failed(e)) => return Err(e),
            }
        }
        self.write_fallback_canonical(photo, &canonical, file, expected)
    }

    /// Wie `write`, aber immer in den Ausweichordner, nie neben das Foto
    /// (Karten-Volumes, N6 A47: Lumen schreibt dort nichts). Ohne
    /// Datenordner `NoFallbackDir`.
    #[allow(clippy::result_large_err)]
    pub fn write_fallback(
        &mut self,
        photo: &Path,
        file: &SidecarFile,
        expected: Option<&DiskState>,
    ) -> Result<Written, WriteError> {
        file.edit_state.validate()?;
        let canonical = std::fs::canonicalize(photo)?;
        self.write_fallback_canonical(photo, &canonical, file.clone(), expected)
    }

    #[allow(clippy::result_large_err)]
    fn write_fallback_canonical(
        &mut self,
        photo: &Path,
        canonical: &Path,
        mut file: SidecarFile,
        expected: Option<&DiskState>,
    ) -> Result<Written, WriteError> {
        file.edit_state.validate()?;
        let data = self.data_dir.as_deref().ok_or(WriteError::NoFallbackDir)?;
        let dir = ensure_fallback_dir(data)?;
        let target = dir.join(fallback_name(canonical));
        let canonical_text = path_text(canonical);
        if let Some(Ok(raw)) = read_file(&target)
            && owner(&raw.bytes, &canonical_text) != Owner::Ours
        {
            // Ruling 10: eine Ausweichdatei eines anderen Fotos wird nie
            // ueberschrieben (praktisch nur bei Hash-Kollision oder Kopie).
            // Final-Review 2: ebenso eine ohne lesbaren Eigentuemer (neuere
            // Version mit anderem Aufbau, kein JSON); `load` ignoriert sie.
            return Err(not_ours());
        }
        file.image.path = Some(canonical_text);
        self.try_write(
            photo,
            canonical,
            &target,
            &file,
            expected,
            Location::Fallback,
        )
        .map_err(|a| match a {
            Attempt::Failed(e) => e,
            // Auch der Ausweichordner nicht beschreibbar: echter Fehler.
            Attempt::NotWritable(e) => WriteError::Io(e),
        })
    }

    /// Benennt eine Begleitdatei nach `<name>.bak` um (ersetzt ein aelteres
    /// `.bak`).
    pub fn backup(&self, sidecar: &Path) -> io::Result<()> {
        std::fs::rename(sidecar, bak_path(sidecar))
    }

    /// Aktueller Stand der Begleitdatei des Fotos (fuer die Pruefung bei
    /// Fokus-Rueckkehr); `None`, wenn keine da oder nicht lesbar.
    pub fn disk_state(&self, photo: &Path) -> Option<DiskState> {
        load(photo, self.data_dir.as_deref()).disk().copied()
    }

    #[allow(clippy::result_large_err)]
    fn try_write(
        &mut self,
        photo: &Path,
        canonical: &Path,
        target: &Path,
        file: &SidecarFile,
        expected: Option<&DiskState>,
        at: Location,
    ) -> Result<Written, Attempt> {
        let bytes = to_bytes(file);
        let mut conflict = None;
        let data_dir = self.data_dir.as_deref();
        let fault = self.rename_fault.take();
        // Im Ausweichordner muss eine vorhandene Zieldatei diesem Foto
        // gehoeren (Final-Review 2).
        let guard = (at == Location::Fallback).then(|| path_text(canonical));
        let res = write_atomic_steps(
            target,
            &bytes,
            |_| {
                let current = load_inner(photo, Some(canonical), data_dir);
                if is_conflict(&current, expected) {
                    conflict = Some(current);
                    return Err(io::Error::other("Konflikt"));
                }
                backup_if_corrupt(target, guard.as_deref())
            },
            |from, to| match fault {
                Some(e) => Err(e),
                None => std::fs::rename(from, to),
            },
        );
        match res {
            Ok(()) => {
                let mtime = std::fs::metadata(target).and_then(|m| m.modified()).ok();
                Ok(Written {
                    at,
                    disk: DiskState::of(&bytes, mtime),
                })
            }
            Err(e) => Err(match conflict {
                Some(current) => Attempt::Failed(WriteError::Conflict { current }),
                None if e.step == Step::Temp && is_readonly_error(&e.error) => {
                    Attempt::NotWritable(e.error)
                }
                None => Attempt::Failed(WriteError::Io(e.error)),
            }),
        }
    }

    fn remove_own_fallback(&self, canonical: &Path) {
        let Some(data) = self.data_dir.as_deref() else {
            return;
        };
        let p = fallback_path(canonical, data);
        if let Some(Ok(raw)) = read_file(&p)
            && owner(&raw.bytes, &path_text(canonical)) == Owner::Ours
            && matches!(classify(raw, Location::Fallback), Loaded::Ok { .. })
        {
            // Fehler egal: beim naechsten Lesen gewinnt die neuere Datei
            // daneben.
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// Ausgang eines Schreibversuchs an einem Ort.
#[allow(clippy::large_enum_variant)]
enum Attempt {
    /// Temp-Datei nicht anlegbar/schreibbar wegen Schreibschutz: ausweichen.
    NotWritable(io::Error),
    Failed(WriteError),
}

/// Konflikt = aktueller Stand weicht vom erwarteten ab. Fehlende Datei ist
/// keiner; eine nicht lesbare oder aus einer neueren Version immer einer
/// (nie ueberschreiben).
fn is_conflict(current: &Loaded, expected: Option<&DiskState>) -> bool {
    match current {
        Loaded::Missing => false,
        Loaded::Unreadable { .. } | Loaded::Newer { .. } => true,
        other => other.disk() != expected,
    }
}

/// Ein kaputtes Ziel wird nie ohne Sicherung ersetzt (Spec „defekt: vor dem
/// ersten Schreiben nach `.bak`“), auch wenn `load` die andere Datei gewaehlt
/// hat. Hat die App schon gesichert, fehlt das Ziel und es passiert nichts.
/// `owner`: im Ausweichordner der kanonische Pfad des Fotos; eine Zieldatei,
/// die ihn nicht als `image.path` traegt, wird weder gesichert noch ersetzt
/// (auch wenn sie seit der Pruefung in `write` dort aufgetaucht ist).
fn backup_if_corrupt(target: &Path, owner_text: Option<&str>) -> io::Result<()> {
    match read_file(target) {
        Some(Ok(raw)) => {
            if let Some(c) = owner_text
                && owner(&raw.bytes, c) != Owner::Ours
            {
                return Err(not_ours_io());
            }
            if matches!(classify(raw, Location::Beside), Loaded::Corrupt { .. }) {
                std::fs::rename(target, bak_path(target))?;
            }
            Ok(())
        }
        // Fehlt: nichts zu sichern. Nicht lesbar: hat `is_conflict` schon
        // abgefangen, falls es die verfolgte Datei ist; sonst nie ersetzen.
        None => Ok(()),
        Some(Err(e)) => Err(e),
    }
}

/// Fehler fuer eine Ausweichdatei, die nicht (nachweislich) diesem Foto
/// gehoert.
fn not_ours() -> WriteError {
    WriteError::Io(not_ours_io())
}

fn not_ours_io() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "Ausweichdatei gehoert nicht nachweislich zu diesem Foto",
    )
}

fn bak_path(sidecar: &Path) -> PathBuf {
    let mut bak = sidecar.as_os_str().to_os_string();
    bak.push(".bak");
    PathBuf::from(bak)
}

struct RawFile {
    bytes: Vec<u8>,
    disk: DiskState,
}

/// `None` = Datei fehlt. Gelesen wird nur eine regulaere Datei (kein
/// Symlink, FIFO, Geraet: sonst haengt das Oeffnen oder Lesen) bis
/// `MAX_SIDECAR_BYTES`; alles andere ist ein Fehler, also `Unreadable` und
/// nie ueberschrieben (Final-Review 3).
fn read_file(p: &Path) -> Option<io::Result<RawFile>> {
    read_regular(p, MAX_SIDECAR_BYTES).map(|r| {
        r.map(|(bytes, meta)| {
            let disk = DiskState::of(&bytes, meta.modified().ok());
            RawFile { bytes, disk }
        })
    })
}

/// Liest eine regulaere Datei sicher (auch fuer XMP-Dateien des Katalogs):
/// `None` = fehlt. Kein Symlink (auch nicht zwischen Pruefung und Oeffnen
/// untergeschoben, `O_NOFOLLOW`), kein FIFO/Geraet (`O_NONBLOCK`, Typ am
/// Handle geprueft), hoechstens `max` Byte (sonst `FileTooLarge`). Liefert
/// Inhalt und die Metadaten des Handles.
pub fn read_regular(p: &Path, max: u64) -> Option<io::Result<(Vec<u8>, std::fs::Metadata)>> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if !m.file_type().is_file() => return Some(Err(not_regular())),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => return Some(Err(e)),
    }
    let f = match open_no_follow(p) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => return Some(Err(e)),
    };
    Some(read_open(f, max))
}

/// Wie `read_regular`, folgt aber einem Symlink (nur zum Lesen, z. B. eine
/// als Link abgelegte XMP-Datei, CATB-5): das Ziel muss eine regulaere
/// Datei sein (am Handle geprueft), ein FIFO haengt nicht (`O_NONBLOCK`),
/// hoechstens `max` Byte. `None` = fehlt (auch ein Link ins Leere).
/// Schreiben ersetzt einen Link nie; dafuer bleibt `read_regular`.
pub fn read_regular_follow(p: &Path, max: u64) -> Option<io::Result<(Vec<u8>, std::fs::Metadata)>> {
    let f = match open_follow(p) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => return Some(Err(e)),
    };
    Some(read_open(f, max))
}

/// Oeffnet zum Lesen (folgt Links), ohne an einem FIFO zu warten.
#[cfg(unix)]
fn open_follow(p: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(p)
}

#[cfg(not(unix))]
fn open_follow(p: &Path) -> io::Result<std::fs::File> {
    std::fs::File::open(p)
}

/// Liest ein offenes Handle. Zwischen Pruefung und Oeffnen ausgetauscht:
/// am Handle nochmals pruefen.
fn read_open(f: std::fs::File, max: u64) -> io::Result<(Vec<u8>, std::fs::Metadata)> {
    let meta = f.metadata()?;
    if !meta.file_type().is_file() {
        return Err(not_regular());
    }
    let mut bytes = Vec::new();
    f.take(max.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("Datei groesser als {max} Byte"),
        ));
    }
    Ok((bytes, meta))
}

fn not_regular() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Begleitdatei ist keine regulaere Datei",
    )
}

/// Oeffnet zum Lesen, ohne einem Symlink zu folgen und ohne an einem FIFO
/// auf einen Schreiber zu warten.
#[cfg(unix)]
fn open_no_follow(p: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(p)
}

/// Windows: `FILE_FLAG_OPEN_REPARSE_POINT` oeffnet einen nach der Pruefung
/// untergeschobenen Symlink/Reparse-Punkt selbst statt seines Ziels; das
/// Handle meldet dann keine regulaere Datei und `read_open` lehnt ab.
#[cfg(windows)]
fn open_no_follow(p: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    /// `FILE_FLAG_OPEN_REPARSE_POINT` (winbase.h).
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(p)
}

#[cfg(not(any(unix, windows)))]
fn open_no_follow(p: &Path) -> io::Result<std::fs::File> {
    std::fs::File::open(p)
}

fn classify(raw: RawFile, at: Location) -> Loaded {
    let disk = raw.disk;
    match parse(&raw.bytes) {
        Parsed::Ok(file) => Loaded::Ok { file, at, disk },
        Parsed::Newer => Loaded::Newer { at, disk },
        Parsed::Corrupt(reason) => Loaded::Corrupt { at, disk, reason },
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Owner {
    /// `image.path` = kanonischer Pfad des Fotos.
    Ours,
    /// `image.path` nennt ein anderes Foto.
    Foreign,
    /// Kein lesbarer Pfad (kein JSON, Feld fehlt).
    Unknown,
}

fn owner(bytes: &[u8], canonical_text: &str) -> Owner {
    let v: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(_) => return Owner::Unknown,
    };
    match v.pointer("/image/path").and_then(serde_json::Value::as_str) {
        Some(p) if p == canonical_text => Owner::Ours,
        Some(_) => Owner::Foreign,
        None => Owner::Unknown,
    }
}

fn load_inner(photo: &Path, canonical: Option<&Path>, data_dir: Option<&Path>) -> Loaded {
    let beside = read_file(&beside_path(photo)).map(|r| match r {
        Ok(raw) => classify(raw, Location::Beside),
        Err(error) => Loaded::Unreadable {
            at: Location::Beside,
            error,
        },
    });
    let fallback = match (canonical, data_dir) {
        (Some(c), Some(d)) => match read_file(&fallback_path(c, d)) {
            Some(Ok(raw)) if owner(&raw.bytes, &path_text(c)) == Owner::Ours => {
                Some(classify(raw, Location::Fallback))
            }
            // Fremde oder pfadlose Ausweichdatei: gilt als nicht vorhanden.
            Some(Ok(_)) | None => None,
            Some(Err(error)) => Some(Loaded::Unreadable {
                at: Location::Fallback,
                error,
            }),
        },
        _ => None,
    };
    match (beside, fallback) {
        (None, None) => Loaded::Missing,
        (Some(b), None) => b,
        (None, Some(f)) => f,
        (Some(b), Some(f)) => choose(b, f),
    }
}

/// Beide Dateien da: welche gilt (Modulkommentar).
fn choose(beside: Loaded, fallback: Loaded) -> Loaded {
    let blocks = |l: &Loaded| matches!(l, Loaded::Newer { .. } | Loaded::Unreadable { .. });
    if blocks(&beside) {
        return beside;
    }
    if blocks(&fallback) {
        return fallback;
    }
    match (&beside, &fallback) {
        (Loaded::Ok { file: bf, .. }, Loaded::Ok { file: ff, .. }) => {
            // Nur vergleichbare Zeitstempel entscheiden; ist einer nicht
            // lesbar, gilt wie beim Gleichstand die Datei daneben (CATB-10).
            match (
                parse_rfc3339_millis(&ff.saved_at),
                parse_rfc3339_millis(&bf.saved_at),
            ) {
                (Some(f), Some(b)) if f > b => fallback,
                _ => beside,
            }
        }
        (Loaded::Corrupt { .. }, Loaded::Ok { .. }) => fallback,
        _ => beside,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir()
                .join(format!("lumen-sidecar-unit-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Ein nach der Pruefung untergeschobener Symlink wird nicht verfolgt
    /// (Unix `O_NOFOLLOW`; Windows `FILE_FLAG_OPEN_REPARSE_POINT`, dort
    /// meldet das Handle den Link selbst und `read_open` lehnt ab).
    #[cfg(unix)]
    #[test]
    fn oeffnen_folgt_keinem_symlink() {
        let d = Dir::new("nofollow");
        std::fs::write(d.0.join("ziel"), b"{}").unwrap();
        std::os::unix::fs::symlink(d.0.join("ziel"), d.0.join("link")).unwrap();
        let r = open_no_follow(&d.0.join("link")).and_then(|f| read_open(f, MAX_SIDECAR_BYTES));
        assert!(r.is_err(), "Symlink verfolgt");
    }

    /// Ein nach der Pruefung untergeschobenes FIFO: Oeffnen wartet nicht
    /// auf einen Schreiber, das Handle ist keine regulaere Datei.
    #[cfg(unix)]
    #[test]
    fn oeffnen_wartet_nicht_an_fifo() {
        use std::os::unix::ffi::OsStrExt;
        let d = Dir::new("fifo");
        let p = d.0.join("fifo");
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
        let f = open_no_follow(&p).expect("oeffnet ohne zu warten");
        let Err(e) = read_open(f, MAX_SIDECAR_BYTES) else {
            panic!("FIFO gelesen");
        };
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    }

    /// Wettlauf-Schutz vor dem Umbenennen (Ruling 10, R-F2): eine
    /// Ausweichdatei, die seit der Pruefung in `write` einem anderen Foto
    /// gehoert oder keinen lesbaren Eigentuemer hat, bleibt unberuehrt.
    #[test]
    fn sicherung_vor_dem_umbenennen_nur_fuer_eigene_datei() {
        let d = Dir::new("bak-guard");
        let ziel = d.0.join("x.lumen");
        for inhalt in [
            br#"{"image":{"path":"/anderes/foto.NEF"}}"#.as_slice(),
            b"kein json".as_slice(),
        ] {
            std::fs::write(&ziel, inhalt).unwrap();
            let e = backup_if_corrupt(&ziel, Some("/mein/foto.NEF")).expect_err("abgelehnt");
            assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(std::fs::read(&ziel).unwrap(), inhalt);
            assert!(!bak_path(&ziel).exists());
        }
        // Eigene, aber kaputte Ausweichdatei: gesichert.
        let eigen = br#"{"image":{"path":"/mein/foto.NEF"}}"#;
        std::fs::write(&ziel, eigen).unwrap();
        backup_if_corrupt(&ziel, Some("/mein/foto.NEF")).unwrap();
        assert!(!ziel.exists());
        assert_eq!(std::fs::read(bak_path(&ziel)).unwrap(), eigen);
    }
}
