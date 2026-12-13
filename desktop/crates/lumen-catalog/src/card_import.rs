//! Kamera-Import (Spec N6 „Kamera-Import“, A25–A27, A44, A46, A47, A58,
//! A59, A63, A70): Karten-Scan fuer den Dialog und Kopieren nach
//! `<photo_root>/JJJJ/JJJJ-MM-TT/`.
//!
//! **Scan** (`run_scan`, Thread `lumen-card-scan`): alle Dateien unter
//! `DCIM/` (rekursiv, nur `read`, kein mmap, keine versteckten Eintraege,
//! keine Links), Groesse, mtime, Aufnahmedatum ueber den Kopf-Leser
//! `lumen_raw::read_head_path` (begrenzter Praefix, Linux `O_NOATIME`).
//! Gruppen je Aufnahmetag (Kamerazeit, sonst mtime in Ortszeit), absteigend;
//! „vermutlich schon da“ = jede Datei der Gruppe hat einen Name+Groesse-
//! Treffer im Katalog (`source_name` oder `file_name`) oder im Zielordner.
//!
//! **Kopie** (`run_import`, Thread `lumen-card-copy`, daneben
//! `lumen-card-hash`): je Datei nach Aufnahmezeit sortiert
//! 1. Duplikat-Kandidaten: Katalog (gleiche Groesse, Kartenname in
//!    `source_name` oder `file_name`, gefaltet auf `case_insensitive`-
//!    Volumes) und Zielordner (gleiche Groesse, Name oder Suffix-Form). Keine
//!    Kandidaten → neu, sonst SHA-256 der Kartendatei gegen die Kandidaten;
//!    fehlender Kandidaten-Hash wird gerechnet, wenn die Datei erreichbar ist
//!    (und als Fingerabdruck uebernommen); offline/fehlt ohne Hash = kein
//!    Treffer, gezaehlt als `dup_unchecked` (A59).
//! 2. Namenskonflikt → `-2`, `-3` …, vor jeder Stufe Inhaltsvergleich einer
//!    gleich grossen Datei (gleich → ueberspringen, A46).
//! 3. `.lumen-tmp-<16 hex>-<name>` (`create_new`), Quelle nur lesend (Linux
//!    `O_NOATIME`, `EPERM` → still ohne), Puffer 4 MiB an Schreiben und
//!    Hash-Kanal, `sync_all`, mtime der Quelle, Umbenennen ohne Ersetzen
//!    (`rename_noreplace`; belegt → naechster Suffix), Linux
//!    Verzeichnis-`fsync`; zwischen zwei Dateien bleibt kein Handle offen.
//!    Namen mit Katalogzeile (auch „fehlt“) gelten als belegt.
//!
//! Ziel auf einer Karte (erkannte Karte, `LUMEN_CARD_ROOTS`, Volume mit
//! `DCIM/`) → abgelehnt, bevor etwas angelegt wird (A47,
//! `card::TargetError::OnCard`).
//! 4. Erst dann die Zeile (Importer-Upsert, A44) mit `content_sha256`,
//!    `hash_state='done'`, `source_name`, Aufnahmedatum aus dem Scan,
//!    `meta_state='pending'`; Phase 2 liest danach die Metadaten der lokalen
//!    Kopie, das 400er entsteht dabei schon unter `src_sig = content_sha256`
//!    (kein Umschluesseln, A70).
//!
//! Fehler je Datei: Temp loeschen, `failed`. Platte voll → Abbruch. Karte
//! gezogen (Quellordner oder `DCIM/` weg) → Abbruch mit `card_removed`.
//! Nutzer-Abbruch: Temp loeschen, Fertiges bleibt. Der Hash-Job pausiert
//! waehrend des Imports (`Jobs::importing`).

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lumen_raw::hash::StreamHasher;
use lumen_raw::{TaskCx, read_head_path};
use rusqlite::{Connection, OptionalExtension, params};

use crate::DISK_FULL_TEXT;
use crate::card::{CardId, CardInfo};
use crate::events::CatalogEvent;
use crate::ids::{FolderId, ImageId, ImportId, JobId, VolumeId};
use crate::import::{self, ImportStart, NewRow, Progress, ask, sort_time_from_mtime};
use crate::jobs::{JobKind, JobSummary, Jobs, MetaItem};
use crate::query::ordner_pfad;
use crate::volumes::VolumeKind;
use crate::walk::{Candidate as WalkCandidate, is_candidate, mtime_ns};
use crate::writer::CatalogCmd;

/// Kopierpuffer (Spec: 4 MiB, jeder Puffer an Schreiben und Hash).
const COPY_BUF: usize = 4 << 20;
/// Liegengebliebene Temp-Dateien, die aelter sind, loescht der Start (A26).
pub const TMP_MAX_AGE: Duration = Duration::from_secs(3600);
/// Praefix der Temp-Dateien.
pub const TMP_PREFIX: &str = ".lumen-tmp-";

// ------------------------------------------------------------ Typen

/// Eine unterstuetzte Datei auf der Karte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardFile {
    /// Pfad relativ zur Kartenwurzel ('/'-getrennt, z. B.
    /// `DCIM/100NIKON/DSC_0001.NEF`).
    pub rel: String,
    pub name: String,
    pub size: u64,
    pub mtime_ns: i64,
    /// Aufnahmezeit der Kamera (naive Sekunden), `None` = nicht gefunden
    /// oder unplausibel (dann zaehlt die mtime in Ortszeit).
    pub captured_at: Option<i64>,
}

impl CardFile {
    /// Zeit fuer Gruppe und Zielordner: Aufnahmezeit, sonst mtime (Ortszeit).
    pub fn time(&self) -> i64 {
        self.captured_at
            .unwrap_or_else(|| sort_time_from_mtime(self.mtime_ns))
    }

    pub fn date(&self) -> (i32, u8, u8) {
        date_of(self.time())
    }
}

/// Dateien eines Aufnahmetags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardGroup {
    pub date: (i32, u8, u8),
    pub files: Vec<CardFile>,
    pub bytes: u64,
    /// Jede Datei hat einen Name+Groesse-Treffer (Katalog oder Ziel).
    pub likely_present: bool,
    /// So viele Dateien ohne Aufnahmedatum (Hinweis „Datum aus Dateizeit“).
    pub from_mtime: u64,
}

/// Ergebnis des Karten-Scans (`CatalogEvent::CardScan`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardScanResult {
    pub card: CardInfo,
    /// Absteigend nach Datum.
    pub groups: Vec<CardGroup>,
    /// Nicht unterstuetzte Dateien (MOV, MP4, NKSC, THM …).
    pub other_files: u64,
    pub total_bytes: u64,
    /// `free_bytes(target_root)`.
    pub free_at_target: Option<u64>,
}

/// Auftrag des Dialogs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardImportPlan {
    pub card: CardId,
    pub target_root: PathBuf,
    /// Gewaehlte Aufnahmetage.
    pub dates: Vec<(i32, u8, u8)>,
}

/// Testhaken des Kamera-Imports.
#[allow(clippy::type_complexity)]
#[derive(Default)]
pub(crate) struct CardHooks {
    /// Vor jeder Datei (Index in der sortierten Liste, Quellpfad).
    pub before_copy: Option<Arc<dyn Fn(usize, &Path) + Send + Sync>>,
    /// Direkt nach dem `rename` (Endname), vor der Katalogzeile.
    pub after_rename: Option<Arc<dyn Fn(&Path) + Send + Sync>>,
    /// Die n-te Kopie (0-basiert) scheitert vor dem `rename` → Abbruch.
    pub fail_before_rename: Option<usize>,
    /// Direkt vor jedem Umbenennungsversuch (Endname).
    pub before_rename: Option<Arc<dyn Fn(&Path) + Send + Sync>>,
    /// Nach jedem geschriebenen Kopierpuffer (Quellpfad, Bytes bisher).
    pub after_buffer: Option<Arc<dyn Fn(&Path, u64) + Send + Sync>>,
    /// Das Schreiben der n-ten Kopie (0-basiert) scheitert mit
    /// `StorageFull` (Platte voll ohne echtes volles Dateisystem).
    pub fail_write_full: Option<usize>,
}

/// Zugriffe auf Kartendateien beim Kamera-Import (Testhaken; nur die Kopie
/// und das Hashen fuer die Duplikatpruefung, nicht der Scan).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardReadStats {
    pub opens: u64,
    /// Mit `O_NOATIME` geoeffnet (Linux).
    pub noatime: u64,
    /// `O_NOATIME` verweigert (`EPERM`), ohne geoeffnet.
    pub eperm_fallback: u64,
    pub opens_by: HashMap<PathBuf, u64>,
    pub bytes: HashMap<PathBuf, u64>,
}

// ------------------------------------------------------------ Reine Funktionen

/// (Jahr, Monat, Tag) naiver Sekunden seit 1970.
pub fn date_of(secs: i64) -> (i32, u8, u8) {
    let (y, m, d) = crate::db::civil_from_days(secs.div_euclid(86_400));
    (
        i32::try_from(y).unwrap_or(i32::MAX),
        u8::try_from(m).unwrap_or(1),
        u8::try_from(d).unwrap_or(1),
    )
}

/// `JJJJ/JJJJ-MM-TT` eines Datums.
pub fn date_rel(date: (i32, u8, u8)) -> (String, String) {
    let (y, m, d) = date;
    (format!("{y:04}"), format!("{y:04}-{m:02}-{d:02}"))
}

/// Zielordner `<root>/JJJJ/JJJJ-MM-TT` aus der Aufnahmezeit, sonst der mtime
/// in Ortszeit (beides naive Sekunden).
pub fn target_dir(root: &Path, captured_at: Option<i64>, mtime_local: i64) -> PathBuf {
    let (jahr, tag) = date_rel(date_of(captured_at.unwrap_or(mtime_local)));
    root.join(jahr).join(tag)
}

/// `DSC_0001.NEF`, 2 → `DSC_0001-2.NEF` (1 = unveraendert).
pub fn suffix_name(name: &str, n: u32) -> String {
    if n <= 1 {
        return name.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem}-{n}.{ext}"),
        _ => format!("{name}-{n}"),
    }
}

/// Namen gleich; auf `case_insensitive`-Volumes gefaltet (A58).
pub fn names_equal(a: &str, b: &str, case_insensitive: bool) -> bool {
    if case_insensitive {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

/// `cand` ist eine Suffix-Form von `name` (`DSC_0001-2.NEF`, `-3` …).
pub fn is_suffix_form(cand: &str, name: &str, case_insensitive: bool) -> bool {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, Some(e)),
        _ => (name, None),
    };
    let (c_stem, c_ext) = match (cand.rsplit_once('.'), ext) {
        (Some((s, e)), Some(_)) => (s, Some(e)),
        (_, None) => (cand, None),
        (None, Some(_)) => return false,
    };
    let ext_ok = match (c_ext, ext) {
        (Some(a), Some(b)) => names_equal(a, b, case_insensitive),
        (None, None) => true,
        _ => false,
    };
    let Some((basis, zahl)) = c_stem.rsplit_once('-') else {
        return false;
    };
    ext_ok
        && names_equal(basis, stem, case_insensitive)
        && zahl.parse::<u32>().is_ok_and(|n| n >= 2)
        && !zahl.starts_with('0')
}

/// Freie Bytes fuer den Nutzer am Pfad; existiert er nicht, am naechsten
/// existierenden Vorfahren (Linux `statvfs` → `f_bavail * f_frsize`,
/// Windows `GetDiskFreeSpaceExW`). `None` = nicht ermittelbar.
pub fn free_bytes(path: &Path) -> Option<u64> {
    let mut p = path;
    while !p.exists() {
        p = p.parent()?;
    }
    free_bytes_at(p)
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)]
fn free_bytes_at(p: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    // SAFETY: `statvfs` ist eine reine Ausgabestruktur; Nullen sind gueltig.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` ist ein gueltiger C-String, `st` beschreibbar.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    (st.f_bavail as u64).checked_mul(st.f_frsize as u64)
}

#[cfg(windows)]
fn free_bytes_at(p: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut frei: u64 = 0;
    // SAFETY: nullterminierter Pfad, Ausgabe-Zeiger gueltig bzw. NULL.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut frei,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(frei)
}

#[cfg(not(any(unix, windows)))]
fn free_bytes_at(_p: &Path) -> Option<u64> {
    None
}

/// 16 zufaellige Hex-Zeichen fuer den Temp-Namen.
fn hex16() -> String {
    use std::hash::{BuildHasher, Hasher};
    static N: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, Ordering::Relaxed));
    h.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    format!("{:016x}", h.finish())
}

/// `a/b` ('/'-getrennt, `''` = Wurzel).
fn rel_join(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_owned()
    } else {
        format!("{a}/{b}")
    }
}

// ------------------------------------------------------------ Dateizugriffe

/// Kartendatei nur lesend oeffnen (Linux `O_NOATIME`, `EPERM` → still
/// ohne, A63) und zaehlen.
fn open_card(jobs: &Jobs, path: &Path) -> std::io::Result<File> {
    #[cfg(target_os = "linux")]
    let (f, noatime) = {
        use std::os::unix::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOATIME)
            .open(path)
        {
            Ok(f) => (f, Some(true)),
            Err(e) if e.raw_os_error() == Some(libc::EPERM) => (File::open(path)?, Some(false)),
            Err(e) => return Err(e),
        }
    };
    #[cfg(not(target_os = "linux"))]
    let (f, noatime): (File, Option<bool>) = (File::open(path)?, None);
    let mut st = jobs
        .card_reads
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    st.opens += 1;
    match noatime {
        Some(true) => st.noatime += 1,
        Some(false) => st.eperm_fallback += 1,
        None => {}
    }
    *st.opens_by.entry(path.to_path_buf()).or_default() += 1;
    Ok(f)
}

fn count_read(jobs: &Jobs, path: &Path, n: usize) {
    let mut st = jobs
        .card_reads
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    *st.bytes.entry(path.to_path_buf()).or_default() += n as u64;
}

/// Liest, bis `buf` voll ist oder die Datei endet.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// SHA-256 einer Kartendatei (Duplikatpruefung), gezaehlt wie die Kopie.
fn hash_card_file(jobs: &Jobs, path: &Path, cancel: &AtomicBool) -> Result<[u8; 32], CopyError> {
    let mut f = open_card(jobs, path).map_err(CopyError::Source)?;
    let mut h = StreamHasher::new();
    let mut buf = vec![0u8; COPY_BUF];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(CopyError::Cancelled);
        }
        let n = read_full(&mut f, &mut buf).map_err(CopyError::Source)?;
        if n == 0 {
            return Ok(h.finish());
        }
        count_read(jobs, path, n);
        h.update(&buf[..n]);
    }
}

/// `ENOSPC` bzw. Windows `ERROR_DISK_FULL`/`ERROR_HANDLE_DISK_FULL`.
fn is_disk_full(e: &std::io::Error) -> bool {
    if e.kind() == ErrorKind::StorageFull {
        return true;
    }
    if cfg!(windows) {
        matches!(e.raw_os_error(), Some(112 | 39))
    } else {
        e.raw_os_error() == Some(28)
    }
}

/// Fehler einer Datei beim Kopieren.
enum CopyError {
    Cancelled,
    DiskFull,
    /// Lesefehler der Kartendatei.
    Source(std::io::Error),
    /// Schreibfehler am Ziel (ausser Platte voll).
    Target(String),
}

fn target_err(e: &std::io::Error) -> CopyError {
    if is_disk_full(e) {
        CopyError::DiskFull
    } else {
        CopyError::Target(e.to_string())
    }
}

/// Nachricht an `lumen-card-hash`.
enum HashMsg {
    Data(Arc<Vec<u8>>),
    /// Datei fertig: Hash zurueck, danach neu.
    Finish(SyncSender<[u8; 32]>),
    /// Neue Datei (nach einem Fehler).
    Reset,
}

fn hash_thread(rx: &Receiver<HashMsg>) {
    let mut h = StreamHasher::new();
    while let Ok(m) = rx.recv() {
        match m {
            HashMsg::Data(b) => h.update(&b),
            HashMsg::Finish(tx) => {
                let fertig = std::mem::take(&mut h);
                let _ = tx.send(fertig.finish());
            }
            HashMsg::Reset => h = StreamHasher::new(),
        }
    }
}

/// Kopiert `src` nach `<dir>/.lumen-tmp-<hex>-<name>` (Puffer an Schreiben
/// und Hash-Kanal, `sync_all`, mtime der Quelle). Liefert Temp-Pfad und
/// Hash; im Fehlerfall ist die Temp-Datei geloescht.
fn copy_to_temp(
    jobs: &Jobs,
    src: &Path,
    dir: &Path,
    name: &str,
    cancel: &AtomicBool,
    hash: &SyncSender<HashMsg>,
    index: usize,
) -> Result<(PathBuf, [u8; 32]), CopyError> {
    let (after_buffer, fail_full) = {
        let h = jobs
            .card_hooks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (h.after_buffer.clone(), h.fail_write_full == Some(index))
    };
    let mut written = 0u64;
    let mut f = open_card(jobs, src).map_err(CopyError::Source)?;
    let src_meta = f.metadata().map_err(CopyError::Source)?;
    let tmp = dir.join(format!("{TMP_PREFIX}{}-{name}", hex16()));
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| target_err(&e))?;
    let _ = hash.send(HashMsg::Reset);
    let r = (|| {
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(CopyError::Cancelled);
            }
            let mut buf = vec![0u8; COPY_BUF];
            let n = read_full(&mut f, &mut buf).map_err(CopyError::Source)?;
            if n == 0 {
                break;
            }
            count_read(jobs, src, n);
            buf.truncate(n);
            let buf = Arc::new(buf);
            if hash.send(HashMsg::Data(Arc::clone(&buf))).is_err() {
                return Err(CopyError::Target("Hash-Thread beendet".to_owned()));
            }
            if fail_full {
                return Err(target_err(&std::io::Error::from(ErrorKind::StorageFull)));
            }
            out.write_all(&buf).map_err(|e| target_err(&e))?;
            written += buf.len() as u64;
            if let Some(h) = &after_buffer {
                h(src, written);
            }
        }
        out.sync_all().map_err(|e| target_err(&e))?;
        if let Ok(m) = src_meta.modified() {
            out.set_modified(m).map_err(|e| target_err(&e))?;
        }
        Ok(())
    })();
    drop(out);
    drop(f);
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    let (tx, rx) = sync_channel(1);
    let sha = if hash.send(HashMsg::Finish(tx)).is_ok() {
        rx.recv().ok()
    } else {
        None
    };
    match sha {
        Some(s) => Ok((tmp, s)),
        None => {
            let _ = std::fs::remove_file(&tmp);
            Err(CopyError::Target("Hash-Thread beendet".to_owned()))
        }
    }
}

/// Umbenennen ohne ein vorhandenes Ziel zu ersetzen: `Ok(true)` =
/// umbenannt, `Ok(false)` = Name belegt (auch als Gross/Klein-Zwilling auf
/// faltenden Dateisystemen). Harter Link + Entfernen der Temp-Datei ist
/// atomar „anlegen, falls frei“. Dateisysteme ohne harte Links (FAT/exFAT,
/// manche SMB-Freigaben): Existenzpruefung + `rename` mit kleinem
/// Restfenster wie bisher.
///
/// Uebergang (CATALOGA-2): `lumen_export::write` hat dieselbe Operation
/// mit `renameat2(RENAME_NOREPLACE)` bzw. `MoveFileExW` ohne
/// `MOVEFILE_REPLACE_EXISTING` (privat `rename_noreplace`); sobald sie
/// oeffentlich ist, diese Funktion durch sie ersetzen.
fn rename_noreplace(from: &Path, to: &Path) -> std::io::Result<bool> {
    match std::fs::hard_link(from, to) {
        Ok(()) => {
            // Fehlschlag laesst nur eine Temp-Datei zurueck (Start raeumt).
            let _ = std::fs::remove_file(from);
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(_) => {
            if std::fs::symlink_metadata(to).is_ok() {
                return Ok(false);
            }
            std::fs::rename(from, to).map(|()| true)
        }
    }
}

/// Linux: Verzeichnis-Eintrag dauerhaft machen.
fn fsync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Eintrag eines Zielordners.
#[derive(Clone, Debug)]
struct DirEntry {
    name: String,
    size: u64,
    path: PathBuf,
}

/// Dateien eines Ordners (fehlt er: leer).
fn list_dir(dir: &Path) -> Vec<DirEntry> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            if !m.is_file() {
                return None;
            }
            Some(DirEntry {
                name: e.file_name().to_str()?.to_owned(),
                size: m.len(),
                path: e.path(),
            })
        })
        .collect()
}

/// Belegt `cand` einen Namen im Ordner (gefaltet auf ci-Volumes)?
fn occupied<'a>(listing: &'a [DirEntry], cand: &str, ci: bool) -> Option<&'a DirEntry> {
    listing.iter().find(|e| names_equal(&e.name, cand, ci))
}

// ------------------------------------------------------------ Scan

/// Alle Dateien unter `<root>/DCIM` (rekursiv, keine versteckten Eintraege,
/// keine Links): unterstuetzte (absolut + `CardFile` ohne Datum) und die
/// Zahl der anderen.
fn list_card(root: &Path, cancel: &AtomicBool) -> (Vec<(PathBuf, CardFile)>, u64) {
    let mut out = Vec::new();
    let mut other = 0u64;
    // `DCIM` selbst als Link (praeparierte Karte, Ziel z. B. der
    // Home-Ordner) wird nicht verfolgt (CATALOGA-11).
    if !crate::card::is_card_root(root) {
        return (out, other);
    }
    let mut stapel = vec![(root.join("DCIM"), "DCIM".to_owned())];
    while let Some((dir, rel)) = stapel.pop() {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut eintraege: Vec<_> = rd.flatten().collect();
        eintraege.sort_by_key(std::fs::DirEntry::file_name);
        for e in eintraege {
            let Ok(ft) = e.file_type() else {
                continue;
            };
            let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                other += 1;
                continue;
            };
            if name.starts_with('.') || ft.is_symlink() {
                continue;
            }
            let path = e.path();
            let r = rel_join(&rel, &name);
            if ft.is_dir() {
                stapel.push((path, r));
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            if is_candidate(&name, false) != WalkCandidate::Image {
                other += 1;
                continue;
            }
            let Ok(m) = e.metadata() else {
                continue;
            };
            out.push((
                path,
                CardFile {
                    rel: r,
                    name,
                    size: m.len(),
                    mtime_ns: mtime_ns(&m),
                    captured_at: None,
                },
            ));
        }
    }
    (out, other)
}

/// Koepfe lesen (Aufnahmedatum); Fortschritt ueber `progress`. `None` =
/// abgebrochen.
fn read_heads(
    list: Vec<(PathBuf, CardFile)>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Option<Vec<CardFile>> {
    let total = list.len() as u64;
    let mut out = Vec::with_capacity(list.len());
    progress(0, total);
    for (i, (path, mut f)) in list.into_iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return None;
        }
        f.captured_at = read_head_path(&path).ok().and_then(|h| h.captured_at);
        out.push(f);
        progress(i as u64 + 1, total);
    }
    Some(out)
}

/// Karten-Scan fuer den Dialog → `CardScan`, dann `JobDone { CardScan }`.
pub(crate) fn run_scan(
    jobs: &Arc<Jobs>,
    job: JobId,
    cancel: &Arc<AtomicBool>,
    card_id: &CardId,
    target: &Path,
) {
    let mut summary = JobSummary::default();
    let ende = |summary: JobSummary| {
        jobs.finish(job);
        jobs.sink.send(CatalogEvent::JobDone {
            job,
            kind: JobKind::CardScan,
            summary,
        });
    };
    let Some(card) = jobs.card(card_id) else {
        summary.push_error(PathBuf::new(), CARD_GONE_TEXT.to_owned());
        return ende(summary);
    };
    let mut progress = Progress {
        jobs,
        job,
        kind: JobKind::CardScan,
        label: SCAN_LABEL.to_owned(),
        last: None,
    };
    let (list, other_files) = list_card(&card.root, cancel);
    let Some(files) = read_heads(list, cancel, |done, total| {
        progress.emit(1, done, total, 0, done == 0 || done == total);
    }) else {
        summary.cancelled = true;
        return ende(summary);
    };
    let target_c = crate::card::resolve_lenient(target);
    let wanted: Vec<(String, u64)> = files.iter().map(|f| (f.name.clone(), f.size)).collect();
    let (im_katalog, ci) = ask(jobs, |reply| CatalogCmd::CardPresence {
        target: target_c.clone(),
        files: wanted,
        reply,
    })
    .unwrap_or_else(|| (vec![false; files.len()], cfg!(windows)));
    let mut ordner: HashMap<PathBuf, Vec<DirEntry>> = HashMap::new();
    let mut groups: BTreeMap<(i32, u8, u8), CardGroup> = BTreeMap::new();
    let mut total_bytes = 0u64;
    for (i, f) in files.iter().enumerate() {
        let dir = target_dir(&target_c, Some(f.time()), 0);
        let listing = ordner.entry(dir.clone()).or_insert_with(|| list_dir(&dir));
        let im_ziel = listing.iter().any(|e| {
            e.size == f.size
                && (names_equal(&e.name, &f.name, ci) || is_suffix_form(&e.name, &f.name, ci))
        });
        let da = im_katalog.get(i).copied().unwrap_or(false) || im_ziel;
        let g = groups.entry(f.date()).or_insert_with(|| CardGroup {
            date: f.date(),
            files: Vec::new(),
            bytes: 0,
            likely_present: true,
            from_mtime: 0,
        });
        g.files.push(f.clone());
        g.bytes += f.size;
        g.likely_present &= da;
        if f.captured_at.is_none() {
            g.from_mtime += 1;
        }
        total_bytes += f.size;
    }
    let mut groups: Vec<CardGroup> = groups.into_values().rev().collect();
    for g in &mut groups {
        g.files
            .sort_by(|a, b| (a.time(), &a.name).cmp(&(b.time(), &b.name)));
    }
    jobs.last_scan
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(card.id.clone(), (target.to_path_buf(), files));
    let result = CardScanResult {
        card,
        groups,
        other_files,
        total_bytes,
        free_at_target: free_bytes(target),
    };
    jobs.sink.send(CatalogEvent::CardScan {
        job,
        result: Box::new(result),
    });
    ende(summary);
}

/// Text, wenn die Karte beim Start eines Scans/Imports nicht mehr da ist.
pub const CARD_GONE_TEXT: &str = "Die Karte ist nicht mehr verbunden.";
/// Bezeichnung des Scan-Jobs (die App zeigt „… 312 von 1 234“).
pub const SCAN_LABEL: &str = "Aufnahmedaten werden gelesen";
/// Text des Testhakens `__fail_before_rename`.
const INJECTED_TEXT: &str = "Abbruch vor dem Umbenennen.";

// ------------------------------------------------------------ Kopie

/// Antwort auf `BeginCardImport`.
#[derive(Clone, Debug)]
pub(crate) struct CardStart {
    pub start: ImportStart,
    /// Ziel-Volume faltet Namen (A58).
    pub case_insensitive: bool,
    pub kind: VolumeKind,
}

/// Ein Duplikat-Kandidat aus dem Katalog.
#[derive(Clone, Debug)]
pub(crate) struct Candidate {
    pub id: ImageId,
    pub path: PathBuf,
    pub sha: Option<[u8; 32]>,
    /// Volume eingehaengt und Datei nicht „fehlt“.
    pub reachable: bool,
}

/// Hoechstzahl Umbenennungsversuche je Datei, wenn der gewaehlte Name
/// immer wieder belegt ist.
const MAX_RENAME_TRIES: u32 = 32;

/// Meldung nach `MAX_RENAME_TRIES` belegten Namen.
const NO_FREE_NAME_TEXT: &str = "Kein freier Zielname gefunden.";

/// Namenswahl ohne freien Namen.
enum PickErr {
    /// Gleicher Inhalt liegt schon unter einer Stufe (A46).
    Skip,
    /// Kartendatei nicht hashbar.
    Hash(CopyError),
}

/// Wie eine Datei endet.
enum FileOutcome {
    Copied,
    Skipped,
    Failed,
    /// Job beenden (Platte voll, Karte weg, Testhaken, Nutzer, Writer weg).
    Abort,
}

/// Kamera-Import (Steuer-Thread `lumen-card-copy`).
pub(crate) fn run_import(
    jobs: &Arc<Jobs>,
    job: JobId,
    cancel: &Arc<AtomicBool>,
    plan: CardImportPlan,
) {
    let mut summary = JobSummary::default();
    let ende = |summary: JobSummary| {
        jobs.finish(job);
        jobs.sink.send(CatalogEvent::JobDone {
            job,
            kind: JobKind::CardImport,
            summary,
        });
        jobs.wake_hash();
    };
    let Some(card) = jobs.card(&plan.card) else {
        summary.push_error(PathBuf::new(), CARD_GONE_TEXT.to_owned());
        return ende(summary);
    };
    let label = format!("Von Karte importieren „{}“", card.label);
    let mut progress = Progress {
        jobs,
        job,
        kind: JobKind::CardImport,
        label,
        last: None,
    };
    // Dateien aus dem letzten Scan dieser Karte, sonst neu lesen.
    let cached = jobs
        .last_scan
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&card.id)
        .map(|(_, f)| f.clone());
    let files = match cached {
        Some(f) => f,
        None => {
            let (list, _) = list_card(&card.root, cancel);
            match read_heads(list, cancel, |_, _| {}) {
                Some(f) => f,
                None => {
                    summary.cancelled = true;
                    return ende(summary);
                }
            }
        }
    };
    let mut files: Vec<CardFile> = files
        .into_iter()
        .filter(|f| plan.dates.contains(&f.date()))
        .collect();
    files.sort_by(|a, b| (a.time(), &a.name).cmp(&(b.time(), &b.name)));
    // Nie auf eine Karte schreiben (A47): pruefen, bevor irgendetwas
    // angelegt wird.
    if let Err(msg) = jobs.check_target(&plan.target_root, Duration::from_secs(5)) {
        summary.failed += 1;
        summary.target_on_card = msg == crate::card::TARGET_ON_CARD_TEXT;
        summary.push_error(plan.target_root.clone(), msg);
        return ende(summary);
    }
    if let Err(e) = std::fs::create_dir_all(&plan.target_root) {
        summary.failed += 1;
        let msg = if is_disk_full(&e) {
            DISK_FULL_TEXT.to_owned()
        } else {
            format!("Zielordner nicht anlegbar: {e}")
        };
        summary.push_error(plan.target_root.clone(), msg);
        return ende(summary);
    }
    let root = match std::fs::canonicalize(&plan.target_root) {
        Ok(p) => p,
        Err(e) => {
            summary.failed += 1;
            summary.push_error(plan.target_root.clone(), e.to_string());
            return ende(summary);
        }
    };
    let begun = begin(jobs, cancel, &root, &card.label, job);
    let cs = match begun {
        Ok(cs) => cs,
        Err(Some(msg)) => {
            summary.failed += 1;
            summary.target_on_card = msg == crate::card::TARGET_ON_CARD_TEXT;
            summary.push_error(root, msg);
            return ende(summary);
        }
        Err(None) => {
            summary.cancelled = true;
            return ende(summary);
        }
    };
    *jobs
        .photo_root
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(root.clone());
    summary.import_id = Some(cs.start.import_id);
    let guard = jobs.importing();
    let (hash_tx, hash_rx) = sync_channel::<HashMsg>(4);
    let hasher = std::thread::Builder::new()
        .name("lumen-card-hash".to_owned())
        .spawn(move || hash_thread(&hash_rx));
    let total = files.len() as u64;
    progress.emit(1, 0, total, 0, true);
    let mut copier = Copier {
        jobs,
        cancel,
        card: &card,
        root: &root,
        cs: &cs,
        hash: hash_tx,
        folders: HashMap::new(),
        copies: 0,
        items: Vec::new(),
    };
    for (i, f) in files.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let src = card.root.join(&f.rel);
        let hook = jobs
            .card_hooks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .before_copy
            .clone();
        if let Some(h) = hook {
            h(i, &src);
        }
        match copier.one(f, &src, &mut summary) {
            FileOutcome::Copied => summary.added += 1,
            FileOutcome::Skipped => summary.skipped += 1,
            FileOutcome::Failed => {}
            FileOutcome::Abort => break,
        }
        progress.emit(
            1,
            i as u64 + 1,
            total,
            summary.failed,
            i as u64 + 1 == total,
        );
    }
    let items = std::mem::take(&mut copier.items);
    drop(copier);
    if let Ok(h) = hasher {
        let _ = h.join();
    }
    if !items.is_empty() && !cancel.load(Ordering::SeqCst) {
        jobs.phase2.refresh_fallback();
        import::phase2(jobs, job, cancel, items, &mut summary, &mut progress);
    }
    summary.cancelled = cancel.load(Ordering::SeqCst);
    drop(guard);
    let s = summary.clone();
    let _ = ask(jobs, |reply| CatalogCmd::FinishImport {
        import: cs.start.import_id,
        summary: s,
        reply,
    });
    jobs.hooks.import_done(cs.start.import_id, summary.added);
    ende(summary);
}

/// `BeginCardImport` mit Warten auf die erste Volume-Liste. `Err(None)` =
/// abgebrochen bzw. Writer weg.
fn begin(
    jobs: &Jobs,
    cancel: &AtomicBool,
    root: &Path,
    label: &str,
    job: JobId,
) -> Result<CardStart, Option<String>> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(None);
        }
        let r = ask(jobs, |reply| CatalogCmd::BeginCardImport {
            root: root.to_path_buf(),
            label: label.to_owned(),
            job,
            reply,
        })
        .ok_or(None)?;
        match r {
            Ok(cs) => return Ok(cs),
            Err(import::BeginError::NoVolumes) if Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(import::BeginError::NoVolumes) => {
                return Err(Some("Das Laufwerk wurde nicht erkannt.".to_owned()));
            }
            Err(import::BeginError::Text(t)) => return Err(Some(t)),
        }
    }
}

/// Zustand der Kopierschleife.
struct Copier<'a> {
    jobs: &'a Arc<Jobs>,
    cancel: &'a Arc<AtomicBool>,
    card: &'a CardInfo,
    root: &'a Path,
    cs: &'a CardStart,
    hash: SyncSender<HashMsg>,
    /// `rel_path` → Ordner-ID.
    folders: HashMap<String, FolderId>,
    /// Begonnene Kopien (fuer `fail_before_rename`).
    copies: usize,
    /// Kopierte Bilder fuer Phase 2.
    items: Vec<MetaItem>,
}

impl Copier<'_> {
    /// Quelle nicht lesbar: Karte weg → Abbruch, sonst Fehler der Datei.
    fn source_failed(&self, src: &Path, e: &std::io::Error, s: &mut JobSummary) -> FileOutcome {
        let karte_weg =
            !self.card.root.join("DCIM").is_dir() || src.parent().is_none_or(|p| !p.is_dir());
        if karte_weg {
            s.card_removed = true;
            return FileOutcome::Abort;
        }
        s.failed += 1;
        s.push_error(src.to_path_buf(), format!("Lesefehler: {e}"));
        FileOutcome::Failed
    }

    fn map_err(&self, e: CopyError, src: &Path, dst: &Path, s: &mut JobSummary) -> FileOutcome {
        match e {
            CopyError::Cancelled => FileOutcome::Abort,
            CopyError::DiskFull => {
                s.failed += 1;
                s.push_error(dst.to_path_buf(), DISK_FULL_TEXT.to_owned());
                FileOutcome::Abort
            }
            CopyError::Source(e) => self.source_failed(src, &e, s),
            CopyError::Target(msg) => {
                s.failed += 1;
                s.push_error(dst.to_path_buf(), msg);
                FileOutcome::Failed
            }
        }
    }

    /// Ordnerzeile `rel` (unter der Wurzel) finden oder anlegen.
    fn folder(&mut self, rel: &str) -> Result<FolderId, String> {
        if let Some(id) = self.folders.get(rel) {
            return Ok(*id);
        }
        let start = &self.cs.start;
        let id = ask(self.jobs, |reply| CatalogCmd::CardFolder {
            volume: start.volume,
            top: start.root_rel.clone(),
            top_id: start.root_folder,
            rel: rel.to_owned(),
            reply,
        })
        .unwrap_or_else(|| Err(String::new()))?;
        self.folders.insert(rel.to_owned(), id);
        Ok(id)
    }

    /// Eine Datei: Duplikat, Name, Kopie, Zeile.
    #[allow(clippy::too_many_lines)]
    fn one(&mut self, f: &CardFile, src: &Path, s: &mut JobSummary) -> FileOutcome {
        let ci = self.cs.case_insensitive;
        let (jahr, tag) = date_rel(f.date());
        let dir = self.root.join(&jahr).join(&tag);
        let listing = list_dir(&dir);
        let mut hashes: HashMap<PathBuf, [u8; 32]> = HashMap::new();
        let mut card_sha: Option<[u8; 32]> = None;
        // Kartendatei hashen (hoechstens einmal je Datei).
        macro_rules! card_hash {
            () => {
                match card_sha {
                    Some(h) => h,
                    None => match hash_card_file(self.jobs, src, self.cancel) {
                        Ok(h) => {
                            card_sha = Some(h);
                            h
                        }
                        Err(e) => return self.map_err(e, src, &dir, s),
                    },
                }
            };
        }
        // 1. Kandidaten.
        let cands = ask(self.jobs, |reply| CatalogCmd::CardCandidates {
            name: f.name.clone(),
            size: f.size,
            reply,
        })
        .unwrap_or_default();
        let dir_cands: Vec<&DirEntry> = listing
            .iter()
            .filter(|e| {
                e.size == f.size
                    && (names_equal(&e.name, &f.name, ci) || is_suffix_form(&e.name, &f.name, ci))
            })
            .collect();
        let mut unchecked = false;
        if !cands.is_empty() || !dir_cands.is_empty() {
            let mine = card_hash!();
            for c in &cands {
                let sha = match c.sha {
                    Some(h) => Some(h),
                    None if c.reachable => self.hash_candidate(c),
                    None => None,
                };
                match sha {
                    Some(h) => {
                        hashes.insert(c.path.clone(), h);
                        if h == mine {
                            return FileOutcome::Skipped;
                        }
                    }
                    None => unchecked |= !c.reachable,
                }
            }
            for e in dir_cands {
                let h = match hashes.get(&e.path) {
                    Some(h) => *h,
                    None => match lumen_raw::hash::sha256_file(&e.path, &self.cx()) {
                        Ok(h) => {
                            hashes.insert(e.path.clone(), h);
                            h
                        }
                        Err(_) => continue,
                    },
                };
                if h == mine {
                    return FileOutcome::Skipped;
                }
            }
        }
        // 2. Name: `-2`, `-3` … mit Inhaltsvergleich vor jeder Stufe. Namen
        // mit Katalogzeile (auch „fehlt“) gelten als belegt: das Upsert
        // traefe sonst die alte Zeile samt Bewertung/Bearbeitung
        // (CATALOGA-6).
        let rel_tag = rel_join(&self.cs.start.root_rel, &format!("{jahr}/{tag}"));
        let taken = ask(self.jobs, |reply| CatalogCmd::CardDirNames {
            volume: self.cs.start.volume,
            rel: rel_tag.clone(),
            reply,
        })
        .unwrap_or_default();
        let mut picked = match self.pick_name(f, src, &listing, &taken, 1, &hashes, &mut card_sha) {
            Ok(v) => v,
            Err(PickErr::Skip) => return FileOutcome::Skipped,
            Err(PickErr::Hash(e)) => return self.map_err(e, src, &dir, s),
        };
        if self.cancel.load(Ordering::SeqCst) {
            return FileOutcome::Abort;
        }
        // 3. Ordner (Datei und Katalog), Kopie.
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return self.map_err(target_err(&e), src, &dir, s);
        }
        let folder = match self
            .folder(&rel_join(&self.cs.start.root_rel, &jahr))
            .and_then(|_| self.folder(&rel_tag))
        {
            Ok(id) => id,
            Err(msg) => {
                if !msg.is_empty() {
                    s.push_error(dir.clone(), msg);
                }
                return FileOutcome::Abort;
            }
        };
        let index = self.copies;
        self.copies += 1;
        let (tmp, sha) = match copy_to_temp(
            self.jobs,
            src,
            &dir,
            &picked.1,
            self.cancel,
            &self.hash,
            index,
        ) {
            Ok(v) => v,
            Err(e) => return self.map_err(e, src, &dir, s),
        };
        let fail = self
            .jobs
            .card_hooks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fail_before_rename;
        if fail == Some(index) {
            let _ = std::fs::remove_file(&tmp);
            s.failed += 1;
            s.push_error(src.to_path_buf(), INJECTED_TEXT.to_owned());
            return FileOutcome::Abort;
        }
        // Umbenennen ohne Ersetzen (CATALOGA-2): ist der Name inzwischen
        // belegt (zweiter Import, fremder Prozess, Gross/Klein-Zwilling),
        // naechsten Suffix waehlen; gleicher Inhalt dort = uebersprungen.
        card_sha = Some(sha);
        let mut tries = 0u32;
        let dst = loop {
            let dst = dir.join(&picked.1);
            // Obergrenze: ein Prozess, der jeden gewaehlten Namen sofort
            // belegt, darf den Kopierfaden nie endlos festhalten.
            tries += 1;
            if tries > MAX_RENAME_TRIES {
                let _ = std::fs::remove_file(&tmp);
                s.failed += 1;
                s.push_error(dst, NO_FREE_NAME_TEXT.to_owned());
                return FileOutcome::Failed;
            }
            let hook = self
                .jobs
                .card_hooks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .before_rename
                .clone();
            if let Some(h) = hook {
                h(&dst);
            }
            match rename_noreplace(&tmp, &dst) {
                Ok(true) => break dst,
                Ok(false) => {}
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    return self.map_err(target_err(&e), src, &dst, s);
                }
            }
            let listing = list_dir(&dir);
            let without_tmp: Vec<DirEntry> =
                listing.into_iter().filter(|e| e.path != tmp).collect();
            // Ab dem eben verlorenen Namen neu waehlen (nicht dahinter):
            // liegt dort jetzt derselbe Inhalt, ist die Datei uebersprungen
            // (A46), sonst geht es mit dem naechsten Suffix weiter.
            match self.pick_name(
                f,
                src,
                &without_tmp,
                &taken,
                picked.0,
                &hashes,
                &mut card_sha,
            ) {
                Ok(v) => picked = v,
                Err(PickErr::Skip) => {
                    let _ = std::fs::remove_file(&tmp);
                    return FileOutcome::Skipped;
                }
                Err(PickErr::Hash(e)) => {
                    let _ = std::fs::remove_file(&tmp);
                    return self.map_err(e, src, &dir, s);
                }
            }
        };
        let name = picked.1;
        fsync_dir(&dir);
        let hook = self
            .jobs
            .card_hooks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .after_rename
            .clone();
        if let Some(h) = hook {
            h(&dst);
        }
        // 4. Zeile (Importer-Upsert, A44).
        // Groesse und mtime der Kopie, nicht des (evtl. veralteten) Scans
        // (CATALOGA-12).
        let (size, mtime) =
            std::fs::metadata(&dst).map_or((f.size, f.mtime_ns), |m| (m.len(), mtime_ns(&m)));
        let row = NewRow {
            folder,
            name: name.clone(),
            size,
            mtime_ns: mtime,
            sort_time: f.time(),
        };
        let r = ask(self.jobs, |reply| CatalogCmd::CardRow {
            import: self.cs.start.import_id,
            row,
            source_name: f.name.clone(),
            captured_at: f.captured_at,
            sha,
            reply,
        });
        match r {
            Some(Ok((id, added))) => {
                if unchecked {
                    s.dup_unchecked += 1;
                }
                self.items.push(MetaItem {
                    id,
                    path: dst,
                    kind: self.cs.kind,
                });
                if added {
                    FileOutcome::Copied
                } else {
                    FileOutcome::Skipped
                }
            }
            Some(Err(msg)) => {
                s.failed += 1;
                s.push_error(dst, msg);
                FileOutcome::Abort
            }
            None => FileOutcome::Abort,
        }
    }

    /// Freien Namen ab Stufe `start` waehlen (`DSC_0001.NEF`, `-2`, …):
    /// belegt durch eine Datei im Ordner (gefaltet auf ci-Volumes) oder
    /// eine Katalogzeile. Gleich grosse Datei mit gleichem Inhalt =
    /// `Skip` (A46).
    #[allow(clippy::too_many_arguments)]
    fn pick_name(
        &self,
        f: &CardFile,
        src: &Path,
        listing: &[DirEntry],
        taken: &[String],
        start: u32,
        hashes: &HashMap<PathBuf, [u8; 32]>,
        card_sha: &mut Option<[u8; 32]>,
    ) -> Result<(u32, String), PickErr> {
        let ci = self.cs.case_insensitive;
        let mut n = start.max(1);
        loop {
            let cand = suffix_name(&f.name, n);
            match occupied(listing, &cand, ci) {
                None if !taken.iter().any(|t| names_equal(t, &cand, ci)) => return Ok((n, cand)),
                None => {}
                Some(e) if e.size == f.size => {
                    let theirs = match hashes.get(&e.path) {
                        Some(h) => Some(*h),
                        None => lumen_raw::hash::sha256_file(&e.path, &self.cx()).ok(),
                    };
                    if let Some(h) = theirs {
                        let mine = match *card_sha {
                            Some(m) => m,
                            None => {
                                let m = hash_card_file(self.jobs, src, self.cancel)
                                    .map_err(PickErr::Hash)?;
                                *card_sha = Some(m);
                                m
                            }
                        };
                        if h == mine {
                            return Err(PickErr::Skip);
                        }
                    }
                }
                Some(_) => {}
            }
            n += 1;
        }
    }

    fn cx(&self) -> TaskCx {
        TaskCx {
            cancel: Arc::clone(self.cancel),
            max_threads: Some(1),
        }
    }

    /// Fehlender Hash eines erreichbaren Kandidaten: rechnen (nur lesen) und
    /// als Fingerabdruck uebernehmen, wenn Groesse/mtime zur Zeile passen.
    fn hash_candidate(&self, c: &Candidate) -> Option<[u8; 32]> {
        let m = std::fs::metadata(&c.path).ok()?;
        let h = lumen_raw::hash::sha256_file(&c.path, &self.cx()).ok()?;
        let _ = self.jobs.writer.send(CatalogCmd::TakeFingerprint {
            id: c.id,
            size: m.len(),
            mtime_ns: mtime_ns(&m),
            sha: h,
        });
        Some(h)
    }
}

// ------------------------------------------------------------ SQL (Writer)

/// Katalog-Zeilen gleicher Groesse, deren `file_name` oder `source_name`
/// zum Kartennamen passt (gefaltet auf `case_insensitive`-Volumes). Zeilen
/// auf Karten-Volumes zaehlen nie: nach „Trotzdem verknüpfen“ (A23) zeigen
/// sie auf die Kartendatei selbst bzw. auf eine andere Karte und sind keine
/// gesicherte Kopie.
pub(crate) fn candidates(
    conn: &Connection,
    name: &str,
    size: u64,
    online: &dyn Fn(VolumeId) -> bool,
) -> rusqlite::Result<Vec<Candidate>> {
    let size = i64::try_from(size).unwrap_or(i64::MAX);
    let mut st = conn.prepare_cached(
        "SELECT i.id, i.file_name, i.source_name, i.content_sha256, i.missing, v.id,
           v.case_insensitive, v.last_mount_path, f.rel_path
         FROM images i JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
         WHERE i.size = ?1 AND v.is_card = 0",
    )?;
    let rows = st.query_map([size], |r| {
        let file_name: String = r.get(1)?;
        let source_name: Option<String> = r.get(2)?;
        let sha: Option<Vec<u8>> = r.get(3)?;
        let missing: bool = r.get(4)?;
        let volume = VolumeId(r.get(5)?);
        let ci: bool = r.get(6)?;
        let mount: String = r.get(7)?;
        let rel: String = r.get(8)?;
        Ok((
            ImageId(r.get(0)?),
            file_name,
            source_name,
            sha,
            missing,
            volume,
            ci,
            ordner_pfad(&mount, &rel),
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, file_name, source_name, sha, missing, volume, ci, dir) = row?;
        let passt = names_equal(&file_name, name, ci)
            || source_name
                .as_deref()
                .is_some_and(|s| names_equal(s, name, ci));
        if !passt {
            continue;
        }
        out.push(Candidate {
            id,
            path: dir.join(&file_name),
            sha: sha.and_then(|v| <[u8; 32]>::try_from(v.as_slice()).ok()),
            reachable: !missing && online(volume),
        });
    }
    Ok(out)
}

/// Dateinamen aller Zeilen im Ordner `rel` des Volumes (auch „fehlt“).
pub(crate) fn dir_names(
    conn: &Connection,
    volume: VolumeId,
    rel: &str,
) -> rusqlite::Result<Vec<String>> {
    let mut st = conn.prepare_cached(
        "SELECT i.file_name FROM images i JOIN folders f ON f.id = i.folder_id
         WHERE f.volume_id = ?1 AND f.rel_path = ?2",
    )?;
    let rows = st.query_map(params![volume.0, rel], |r| r.get(0))?;
    rows.collect()
}

/// Je Datei: gibt es eine Katalog-Zeile mit Name+Groesse (A46)?
pub(crate) fn presence(conn: &Connection, files: &[(String, u64)]) -> rusqlite::Result<Vec<bool>> {
    let mut out = Vec::with_capacity(files.len());
    for (name, size) in files {
        out.push(!candidates(conn, name, *size, &|_| true)?.is_empty());
    }
    Ok(out)
}

/// Zeile eines kopierten Bildes in einer Transaktion: Importer-Upsert
/// (`card = true`, A44), dazu Kartenname, Inhalts-Hash, Aufnahmedatum,
/// `meta_state='pending'`; zaehlt `imports.added`. Liefert ID und ob dieser
/// Import die Zeile gebracht hat.
pub(crate) fn card_row(
    conn: &Connection,
    import: ImportId,
    row: &NewRow,
    source_name: &str,
    captured_at: Option<i64>,
    sha: &[u8; 32],
    now: i64,
) -> rusqlite::Result<(ImageId, bool)> {
    let tx = conn.unchecked_transaction()?;
    let (id, imp) = import::upsert_from_importer(&tx, row, import, true, now)?;
    tx.prepare_cached(
        "UPDATE images SET source_name = ?2, content_sha256 = ?3, hash_state = 'done',
           captured_at = ?4, sort_time = coalesce(?4, sort_time), meta_state = 'pending',
           missing = 0
         WHERE id = ?1",
    )?
    .execute(params![id.0, source_name, &sha[..], captured_at])?;
    let added = imp == Some(import.0);
    if added {
        tx.prepare_cached("UPDATE imports SET added = added + 1 WHERE id = ?1")?
            .execute([import.0])?;
    }
    tx.commit()?;
    Ok((id, added))
}

/// `case_insensitive` und Art eines Volumes.
pub(crate) fn volume_flags(
    conn: &Connection,
    id: VolumeId,
) -> rusqlite::Result<Option<(bool, VolumeKind)>> {
    conn.prepare_cached("SELECT case_insensitive, kind FROM volumes WHERE id = ?1")?
        .query_row([id.0], |r| {
            let kind: String = r.get(1)?;
            Ok((
                r.get(0)?,
                VolumeKind::from_sql(&kind).unwrap_or(VolumeKind::Network),
            ))
        })
        .optional()
}

/// Ordner aller Nicht-Karten-Volumes (fuer das Temp-Aufraeumen beim Start).
pub(crate) fn tmp_dirs(conn: &Connection) -> rusqlite::Result<Vec<(VolumeId, PathBuf)>> {
    let mut st = conn.prepare_cached(
        "SELECT v.id, v.last_mount_path, f.rel_path FROM folders f
         JOIN volumes v ON v.id = f.volume_id WHERE v.is_card = 0",
    )?;
    let rows = st.query_map([], |r| {
        let mount: String = r.get(1)?;
        let rel: String = r.get(2)?;
        Ok((VolumeId(r.get(0)?), ordner_pfad(&mount, &rel)))
    })?;
    rows.collect()
}

/// Loescht `.lumen-tmp-*`-Dateien, die aelter als `TMP_MAX_AGE` sind, direkt
/// in diesen Ordnern (nicht rekursiv: Unterordner sind eigene
/// Katalog-Ordner). Liefert die Zahl der geloeschten Dateien.
pub(crate) fn clean_tmp(dirs: &[PathBuf], now: SystemTime) -> usize {
    let mut n = 0;
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for e in rd.flatten() {
            let is_tmp = e
                .file_name()
                .to_str()
                .is_some_and(|s| s.starts_with(TMP_PREFIX));
            if !is_tmp {
                continue;
            }
            let Ok(m) = e.metadata() else {
                continue;
            };
            let alt = m
                .modified()
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|d| d > TMP_MAX_AGE);
            if m.is_file() && alt && std::fs::remove_file(e.path()).is_ok() {
                n += 1;
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_formen() {
        assert!(is_suffix_form("DSC_0001-2.NEF", "DSC_0001.NEF", false));
        assert!(is_suffix_form("dsc_0001-3.nef", "DSC_0001.NEF", true));
        assert!(!is_suffix_form("dsc_0001-3.nef", "DSC_0001.NEF", false));
        assert!(!is_suffix_form("DSC_0001-1.NEF", "DSC_0001.NEF", false));
        assert!(!is_suffix_form("DSC_0001-02.NEF", "DSC_0001.NEF", false));
        assert!(!is_suffix_form("DSC_0001.NEF", "DSC_0001.NEF", false));
        assert!(!is_suffix_form("DSC_0001-2.JPG", "DSC_0001.NEF", false));
        assert!(is_suffix_form("ohne-2", "ohne", false));
    }

    #[test]
    fn datum_und_ordner() {
        assert_eq!(date_of(0), (1970, 1, 1));
        assert_eq!(date_of(-1), (1969, 12, 31));
        assert_eq!(
            target_dir(Path::new("/r"), None, 0),
            PathBuf::from("/r/1970/1970-01-01")
        );
    }
}
