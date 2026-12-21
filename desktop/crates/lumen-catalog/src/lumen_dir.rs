//! Pruefung eines gewaehlten Lumen-Ordners (N11, Spec „Prüfung eines
//! gewählten Ordners“): gilt fuer das Onboarding, „Anderen Ordner wählen …“
//! auf der Seite „nicht erreichbar“ und das Verschieben.
//!
//! Reihenfolge in `check_target`: innerhalb des aktuellen Lumen-Ordners →
//! Speicherkarte (A47) → Netzlaufwerk → Inhalt (leer, neu, Katalog) →
//! Schreibprobe. Die Pruefung legt nichts an: ein fehlendes Ziel bleibt
//! fehlend, die Probedatei entsteht im naechsten vorhandenen Vorfahren und
//! wird sofort wieder geloescht. Laeuft nicht auf dem UI-Thread (liest
//! Verzeichnisse, `fsync`).
//!
//! Verschieben (Spec „Verschieben“, Schritte 5–9): `plan_move` listet die
//! Teile des Lumen-Ordners, `copy_and_verify` kopiert sie in den
//! Temp-Unterordner `<Ziel>/.lumen-move-tmp` (Temp-Name, `fsync`, `rename`,
//! Ordner-`fsync`), prueft jede Kopie per SHA-256 gegen die beim Lesen der
//! Quelle gebildete Summe und danach `PRAGMA integrity_check` auf der Kopie.
//! Erst `finish_move` holt die Teile an den Endnamen; `discard_move` raeumt
//! eine abgebrochene Kopie weg. Die Quelle wird nur gelesen.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};

use crate::card::{on_card, resolve_lenient};
use crate::db::{CatalogPaths, CatalogProbe, probe_catalog};
use crate::own_writes::same_key;
use crate::volumes::{VolumeInfo, VolumeKind, resolve_path};

/// Anfang des Namens der Probedatei (danach 16 Hex-Ziffern). Eine
/// liegengebliebene Probedatei zaehlt beim Leer-Test nicht.
pub const PROBE_PREFIX: &str = ".lumen-probe-";

/// Dateiname des Katalogs im Lumen-Ordner.
const CATALOG_FILE: &str = "catalog.sqlite";

/// Was im Ziel vorgefunden wurde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// Ordner gibt es nicht (wird beim Oeffnen angelegt).
    New,
    /// Leerer Ordner.
    Empty,
    /// Ordner mit einem Lumen-Katalog (nur mit `allow_catalog`).
    ExistingCatalog,
}

/// Ziel ist geeignet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetOk {
    pub kind: TargetKind,
    /// Liegt auf einem Wechseldatentraeger (Hinweis „Lumen braucht diese
    /// Platte bei jedem Start.“).
    pub removable: bool,
}

/// Ziel abgelehnt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetRefusal {
    /// Fremde Dateien im Ordner (oder ein Lumen-Katalog ohne
    /// `allow_catalog`, oder das Ziel ist eine Datei).
    NotEmpty,
    /// Liegt auf einer erkannten Speicherkarte (A47).
    Card,
    /// Liegt auf einem Netzlaufwerk.
    Network,
    /// Schreibprobe gescheitert; Grund vom Betriebssystem.
    NotWritable(String),
    /// Liegt im aktuellen Lumen-Ordner (oder ist er).
    InsideCurrent,
    /// `catalog.sqlite`, die nicht von Lumen ist.
    ForeignCatalog,
    /// Lumen-Katalog einer neueren Version.
    NewerCatalog,
    /// Liegt in einem Fotoordner des Katalogs (oder ist einer): Import und
    /// Watcher saehen sonst die eigenen Dateien (Final-Review storage-1).
    InsidePhotoRoot,
}

/// Dateien des Konfigordners, die im Ziel nicht als fremd zaehlen, wenn das
/// Ziel der Konfigordner ist (Windows: Konfig- und Plattform-Datenordner
/// sind `%LOCALAPPDATA%\Lumen`, Final-Review storage-4). Dazu
/// liegengebliebene Temp-Dateien `.settings.toml.<pid>.<n>.tmp`.
pub const CONFIG_FILES: [&str; 2] = ["settings.toml", "settings.toml.bak"];

fn is_config_file(name: &str) -> bool {
    CONFIG_FILES.contains(&name) || (name.starts_with(".settings.toml.") && name.ends_with(".tmp"))
}

/// Prueft `target` (siehe Modulkommentar). `current` = aktueller
/// Lumen-Ordner (Verschieben), `card_roots` = Wurzeln, unter denen Lumen nie
/// schreibt (`card::guard_roots`), `allow_catalog` = ein vorhandener
/// Lumen-Katalog darf uebernommen werden (Onboarding, Wiederherstellen).
pub fn check_target(
    target: &Path,
    current: Option<&Path>,
    vols: &[VolumeInfo],
    card_roots: &[PathBuf],
    allow_catalog: bool,
) -> Result<TargetOk, TargetRefusal> {
    check_target_with_config(target, current, vols, card_roots, allow_catalog, None)
}

/// Wie `check_target`; ist `target` der Konfigordner `config_dir`, zaehlen
/// `CONFIG_FILES` nicht als fremde Dateien.
pub fn check_target_with_config(
    target: &Path,
    current: Option<&Path>,
    vols: &[VolumeInfo],
    card_roots: &[PathBuf],
    allow_catalog: bool,
    config_dir: Option<&Path>,
) -> Result<TargetOk, TargetRefusal> {
    let resolved = resolve_lenient(target);
    if let Some(cur) = current {
        let cur = same_key(&resolve_lenient(cur));
        if same_key(&resolved).starts_with(&cur) {
            return Err(TargetRefusal::InsideCurrent);
        }
    }
    if on_card(target, card_roots) {
        return Err(TargetRefusal::Card);
    }
    // Volume des Ziels bzw. des naechsten vorhandenen Vorfahren
    // (`resolve_lenient` loest den vorhandenen Teil kanonisch auf).
    let kind = resolve_path(&resolved, vols).map(|(v, _)| v.kind);
    if kind == Some(VolumeKind::Network) {
        return Err(TargetRefusal::Network);
    }
    let removable = kind == Some(VolumeKind::Removable);
    let ist_konfig =
        config_dir.is_some_and(|c| same_key(&resolve_lenient(c)) == same_key(&resolved));
    let kind = content(target, allow_catalog, ist_konfig)?;
    let probe_dir = match kind {
        TargetKind::New => existing_ancestor(target)
            .ok_or_else(|| TargetRefusal::NotWritable(format!("{}", target.display())))?,
        TargetKind::Empty | TargetKind::ExistingCatalog => target.to_path_buf(),
    };
    write_probe(&probe_dir).map_err(|e| TargetRefusal::NotWritable(e.to_string()))?;
    Ok(TargetOk { kind, removable })
}

/// `path` liegt in `root` oder ist `root` (kanonisch, soweit vorhanden;
/// Windows ohne Gross-/Kleinschreibung ueber `same_key`).
pub fn is_inside(path: &Path, root: &Path) -> bool {
    same_key(&resolve_lenient(path)).starts_with(same_key(&resolve_lenient(root)))
}

/// Ziel fuer „Lumen-Ordner verschieben …“: wie `check_target_with_config`
/// mit dem aktuellen Datenordner als `current`, ohne vorhandenen Katalog,
/// und zusaetzlich abgelehnt im aktuellen Cache-Ordner (Linux-Standard
/// `~/.cache/lumen` liegt ausserhalb des Datenordners; „Alte Daten löschen“
/// raeumt ihn spaeter ab, Review Task 5) sowie in einer Fotowurzel des
/// offenen Katalogs (`photo_roots`, Final-Review storage-1).
pub fn check_move_target(
    target: &Path,
    current: &CatalogPaths,
    vols: &[VolumeInfo],
    card_roots: &[PathBuf],
    config_dir: Option<&Path>,
    photo_roots: &[PathBuf],
) -> Result<TargetOk, TargetRefusal> {
    if is_inside(target, &current.cache_dir) {
        return Err(TargetRefusal::InsideCurrent);
    }
    if is_inside(target, &current.data_dir) {
        return Err(TargetRefusal::InsideCurrent);
    }
    if photo_roots.iter().any(|r| is_inside(target, r)) {
        return Err(TargetRefusal::InsidePhotoRoot);
    }
    check_target_with_config(
        target,
        Some(&current.data_dir),
        vols,
        card_roots,
        false,
        config_dir,
    )
}

/// Inhalt des Ziels einordnen; `is_config` = Ziel ist der Konfigordner
/// (`CONFIG_FILES` zaehlen nicht).
fn content(
    target: &Path,
    allow_catalog: bool,
    is_config: bool,
) -> Result<TargetKind, TargetRefusal> {
    let meta = match std::fs::metadata(target) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(TargetKind::New),
        Err(e) => return Err(TargetRefusal::NotWritable(e.to_string())),
    };
    if !meta.is_dir() {
        return Err(TargetRefusal::NotEmpty);
    }
    let mut catalog = false;
    let mut other = false;
    let entries =
        std::fs::read_dir(target).map_err(|e| TargetRefusal::NotWritable(e.to_string()))?;
    for e in entries {
        let e = e.map_err(|e| TargetRefusal::NotWritable(e.to_string()))?;
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(PROBE_PREFIX) || (is_config && is_config_file(&name)) {
            continue;
        }
        if name == CATALOG_FILE {
            catalog = true;
        } else {
            other = true;
        }
    }
    if catalog {
        return match probe_catalog(&target.join(CATALOG_FILE)) {
            CatalogProbe::Lumen { .. } if allow_catalog => Ok(TargetKind::ExistingCatalog),
            CatalogProbe::Lumen { .. } | CatalogProbe::Missing => Err(TargetRefusal::NotEmpty),
            CatalogProbe::Newer { .. } => Err(TargetRefusal::NewerCatalog),
            CatalogProbe::Foreign => Err(TargetRefusal::ForeignCatalog),
        };
    }
    if other {
        return Err(TargetRefusal::NotEmpty);
    }
    Ok(TargetKind::Empty)
}

/// Naechster vorhandene Vorfahr (Ordner) eines nicht vorhandenen Pfades.
fn existing_ancestor(target: &Path) -> Option<PathBuf> {
    let mut p = target.parent();
    while let Some(d) = p {
        let d = if d.as_os_str().is_empty() {
            Path::new(".")
        } else {
            d
        };
        if d.is_dir() {
            return Some(d.to_path_buf());
        }
        p = d.parent();
    }
    None
}

/// Probedatei anlegen, schreiben, `fsync`, loeschen.
fn write_probe(dir: &Path) -> std::io::Result<()> {
    static N: AtomicU64 = AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, Ordering::Relaxed));
    h.write_u32(std::process::id());
    let path = dir.join(format!("{PROBE_PREFIX}{:016x}", h.finish()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    // Ab hier gehoert die Datei uns: auch im Fehlerfall wieder weg.
    let r = f.write_all(b"lumen").and_then(|()| f.sync_all());
    drop(f);
    let weg = std::fs::remove_file(&path);
    r.and(weg)
}

// ----- Verschieben (N11 Task 5) -----

/// Temp-Unterordner der Kopie im Ziel.
pub const MOVE_TMP: &str = ".lumen-move-tmp";
/// Endung der Datei, solange sie geschrieben wird.
const COPY_TMP_EXT: &str = ".lumen-tmp";
/// Teile im Datenordner (neben `catalog.sqlite`).
const BACKUP_DIR: &str = "backups";
const SIDECAR_DIR: &str = "sidecars";
const THUMBS_DB: &str = "thumbs.sqlite";
const THUMBS_DIR: &str = "thumbs";
const LOCK_FILE: &str = "catalog.lock";
/// Nebendateien einer SQLite-Datei, die mitkommen, wenn es sie gibt.
const SQLITE_SIDES: [&str; 2] = ["-wal", "-shm"];
/// Lese-/Schreibblock beim Kopieren und Pruefen.
const CHUNK: usize = 1 << 20;

/// Eine zu kopierende Datei: Quelle, Pfad relativ zum Ziel, Groesse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveFile {
    pub from: PathBuf,
    pub rel: PathBuf,
    pub len: u64,
}

/// Was `copy_and_verify` kopiert (`plan_move`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovePlan {
    /// Neuer Lumen-Ordner.
    pub target: PathBuf,
    pub files: Vec<MoveFile>,
    pub total_bytes: u64,
    /// Das Ziel gab es beim Planen nicht (`discard_move` entfernt es wieder).
    pub target_created: bool,
    /// Oberster beim Planen fehlender Ordner (das Ziel oder ein Vorfahr):
    /// `discard_move` entfernt ihn, solange er leer ist.
    pub created_root: Option<PathBuf>,
}

/// Fortschritt fuer den Dialog (Bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveProgress {
    Copying { done: u64, total: u64 },
    Verifying { done: u64, total: u64 },
}

/// Warum das Verschieben nicht weitergeht.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    #[error("abgebrochen")]
    Cancelled,
    #[error("zu wenig Platz: {need} Bytes noetig, {free} frei")]
    NoSpace { need: u64, free: u64 },
    #[error("{0}")]
    Io(String),
    #[error("Pruefsumme stimmt nicht: {}", rel.display())]
    Checksum { rel: PathBuf },
    #[error("integrity_check: {0}")]
    Integrity(String),
}

impl From<io::Error> for MoveError {
    fn from(e: io::Error) -> Self {
        MoveError::Io(e.to_string())
    }
}

/// Testhaken: Abbruch nach `n` kopierten Dateien, ein Byte der Kopie von
/// `flip_byte` (relativ) nach dem Kopieren kippen.
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct MoveHooks {
    pub cancel_after_files: Option<usize>,
    pub flip_byte: Option<PathBuf>,
}

/// Teile des Lumen-Ordners `src` (absolute Quelle, relativer Zielpfad):
/// `catalog.sqlite` (+ `-wal`/`-shm`), `backups/**`, `sidecars/**`,
/// Cache `thumbs.sqlite` (+ Nebendateien) und `thumbs/**` unter `cache/`.
/// Nicht: `catalog.lock`, `.corrupt-*`, `restore-tmp`.
///
/// `follow_root_links`: ein Teilordner, der selbst ein symbolischer Link ist,
/// wird beim Kopieren verfolgt (sein Inhalt kommt mit), beim Groesse-Zaehlen
/// und Loeschen der alten Daten nie (dort liegen womoeglich fremde Dateien,
/// Final-Review cross-3).
fn parts(src: &CatalogPaths, follow_root_links: bool) -> io::Result<Vec<MoveFile>> {
    let mut out = Vec::new();
    let rel_cache = Path::new(lumen_sidecar::app_dirs::CACHE_SUBDIR);
    sqlite_part(&src.data_dir, CATALOG_FILE, Path::new(""), &mut out)?;
    for d in [BACKUP_DIR, SIDECAR_DIR] {
        tree_part(
            &src.data_dir.join(d),
            Path::new(d),
            follow_root_links,
            &mut out,
        )?;
    }
    sqlite_part(&src.cache_dir, THUMBS_DB, rel_cache, &mut out)?;
    tree_part(
        &src.cache_dir.join(THUMBS_DIR),
        &rel_cache.join(THUMBS_DIR),
        follow_root_links,
        &mut out,
    )?;
    Ok(out)
}

/// Ist `p` selbst ein symbolischer Link (bzw. unter Windows eine Junction)?
fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const REPARSE_POINT: u32 = 0x400;
            m.file_type().is_symlink() || m.file_attributes() & REPARSE_POINT != 0
        }
        #[cfg(not(windows))]
        {
            m.file_type().is_symlink()
        }
    })
}

/// SQLite-Datei `name` samt vorhandener `-wal`/`-shm`.
fn sqlite_part(dir: &Path, name: &str, rel_dir: &Path, out: &mut Vec<MoveFile>) -> io::Result<()> {
    for side in std::iter::once("").chain(SQLITE_SIDES) {
        let n = format!("{name}{side}");
        file_part(&dir.join(&n), rel_dir.join(&n), out)?;
    }
    Ok(())
}

/// Eine Datei, wenn es sie (als Datei) gibt.
fn file_part(from: &Path, rel: PathBuf, out: &mut Vec<MoveFile>) -> io::Result<()> {
    match std::fs::symlink_metadata(from) {
        Ok(m) if m.is_file() => {
            out.push(MoveFile {
                from: from.to_path_buf(),
                rel,
                len: m.len(),
            });
            Ok(())
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Alle Dateien unter `dir` (ohne Links darin zu folgen), sortiert. Ist
/// `dir` selbst ein Link, nur mit `follow_root_link`.
fn tree_part(
    dir: &Path,
    rel: &Path,
    follow_root_link: bool,
    out: &mut Vec<MoveFile>,
) -> io::Result<()> {
    if !dir.is_dir() || (!follow_root_link && is_link(dir)) {
        return Ok(());
    }
    for e in walkdir::WalkDir::new(dir)
        .follow_root_links(follow_root_link)
        .sort_by_file_name()
    {
        let e = e.map_err(io::Error::other)?;
        if !e.file_type().is_file() {
            continue;
        }
        let sub = e.path().strip_prefix(dir).map_err(io::Error::other)?;
        out.push(MoveFile {
            from: e.path().to_path_buf(),
            rel: rel.join(sub),
            len: e.metadata().map_err(io::Error::other)?.len(),
        });
    }
    Ok(())
}

/// Plan fuer das Verschieben von `src` nach `target`; ohne
/// `catalog.sqlite` ein Fehler (`NotFound`).
pub fn plan_move(src: &CatalogPaths, target: &Path) -> io::Result<MovePlan> {
    let files = parts(src, true)?;
    if !files.iter().any(|f| f.rel == Path::new(CATALOG_FILE)) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{}", src.data_dir.join(CATALOG_FILE).display()),
        ));
    }
    let created_root = missing_root(target);
    Ok(MovePlan {
        target: target.to_path_buf(),
        total_bytes: files.iter().map(|f| f.len).sum(),
        files,
        target_created: created_root.is_some(),
        created_root,
    })
}

/// Oberster fehlender Ordner auf dem Weg zu `target` (`None` = es gibt
/// `target`).
fn missing_root(target: &Path) -> Option<PathBuf> {
    let mut root = None;
    let mut p = Some(target);
    while let Some(d) = p {
        if d.as_os_str().is_empty() || std::fs::symlink_metadata(d).is_ok() {
            break;
        }
        root = Some(d.to_path_buf());
        p = d.parent();
    }
    root
}

/// Platzbedarf im Ziel: Groesse + 10 %.
pub fn space_needed(total: u64) -> u64 {
    total.saturating_add(total / 10)
}

/// Reicht der freie Platz? Nicht bestimmbar (`None`) gilt als genug; ein
/// volles Ziel faellt dann beim Kopieren auf.
pub fn check_space(need: u64, free: Option<u64>) -> Result<(), MoveError> {
    match free {
        Some(free) if free < need => Err(MoveError::NoSpace { need, free }),
        _ => Ok(()),
    }
}

/// Kopieren und pruefen (siehe Modulkommentar). Bei Fehler oder Abbruch
/// bleibt die Teilkopie liegen: `discard_move` raeumt sie weg.
pub fn copy_and_verify(
    plan: &MovePlan,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(MoveProgress),
) -> Result<(), MoveError> {
    __copy_and_verify_with(plan, cancel, progress, &MoveHooks::default())
}

/// `copy_and_verify` mit Testhaken.
#[doc(hidden)]
pub fn __copy_and_verify_with(
    plan: &MovePlan,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(MoveProgress),
    hooks: &MoveHooks,
) -> Result<(), MoveError> {
    let abgebrochen = || cancel.load(Ordering::SeqCst);
    if abgebrochen() {
        return Err(MoveError::Cancelled);
    }
    let tmp = plan.target.join(MOVE_TMP);
    std::fs::create_dir_all(&tmp)?;
    let total = plan.total_bytes;
    let mut done = 0u64;
    let mut sums = Vec::with_capacity(plan.files.len());
    for (i, f) in plan.files.iter().enumerate() {
        if abgebrochen() || hooks.cancel_after_files == Some(i) {
            return Err(MoveError::Cancelled);
        }
        let dest = tmp.join(&f.rel);
        sums.push(copy_one(&f.from, &dest, cancel, &mut |n| {
            done += n;
            progress(MoveProgress::Copying { done, total });
        })?);
        if hooks.flip_byte.as_deref() == Some(f.rel.as_path()) {
            flip_first_byte(&dest)?;
        }
    }
    progress(MoveProgress::Copying { done, total });
    let mut done = 0u64;
    for (f, sum) in plan.files.iter().zip(&sums) {
        if abgebrochen() {
            return Err(MoveError::Cancelled);
        }
        let kopie = hash_file(&tmp.join(&f.rel), cancel, &mut |n| {
            done += n;
            progress(MoveProgress::Verifying { done, total });
        })?;
        if kopie != *sum {
            return Err(MoveError::Checksum { rel: f.rel.clone() });
        }
    }
    progress(MoveProgress::Verifying { done, total });
    integrity_check(&tmp.join(CATALOG_FILE))
}

/// Datei nach `dest` kopieren (Temp-Name, `fsync`, `rename`, Ordner-
/// `fsync`); liefert die SHA-256 der gelesenen Quelle.
fn copy_one(
    from: &Path,
    dest: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<[u8; 32], MoveError> {
    let dir = dest.parent().unwrap_or(dest);
    std::fs::create_dir_all(dir)?;
    let mut name = dest.as_os_str().to_owned();
    name.push(COPY_TMP_EXT);
    let tmp = PathBuf::from(name);
    let r = (|| {
        let mut src = std::fs::File::open(from)?;
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; CHUNK];
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(MoveError::Cancelled);
            }
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            h.update(&buf[..n]);
            progress(n as u64);
        }
        out.sync_all()?;
        drop(out);
        std::fs::rename(&tmp, dest)?;
        sync_dir(dir)?;
        Ok(h.finalize().into())
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// SHA-256 einer Datei, blockweise mit Abbruch.
fn hash_file(
    p: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<[u8; 32], MoveError> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(MoveError::Cancelled);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        progress(n as u64);
    }
    Ok(h.finalize().into())
}

/// Testhaken `flip_byte`.
fn flip_first_byte(p: &Path) -> io::Result<()> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(p)?;
    let mut b = [0u8; 1];
    if f.read(&mut b)? == 1 {
        f.seek(SeekFrom::Start(0))?;
        f.write_all(&[b[0] ^ 0xFF])?;
        f.sync_all()?;
    }
    Ok(())
}

/// `PRAGMA integrity_check` auf der Kopie, unveraenderlich geoeffnet
/// (`immutable=1`: legt keine `-wal`/`-shm` an, schreibt nichts).
fn integrity_check(db: &Path) -> Result<(), MoveError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(sqlite_uri(db), flags)
        .map_err(|e| MoveError::Integrity(e.to_string()))?;
    let rows: Vec<String> = conn
        .prepare("PRAGMA integrity_check")
        .and_then(|mut s| {
            s.query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(|e| MoveError::Integrity(e.to_string()))?;
    if rows.len() == 1 && rows[0] == "ok" {
        Ok(())
    } else {
        Err(MoveError::Integrity(rows.join("; ")))
    }
}

/// `file:`-URI mit `immutable=1` (Prozent-Kodierung der URI-Sonderzeichen,
/// Windows-Pfade mit `/`).
fn sqlite_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    let mut out = String::from("file:");
    if !s.starts_with('/') {
        out.push('/');
    }
    for ch in s.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '?' => out.push_str("%3f"),
            '#' => out.push_str("%23"),
            c => out.push(c),
        }
    }
    out.push_str("?immutable=1");
    out
}

/// Erster Bestandteil eines relativen Pfades (oberster Eintrag im Ziel).
fn top_name(rel: &Path) -> Option<&std::ffi::OsStr> {
    match rel.components().next() {
        Some(Component::Normal(n)) => Some(n),
        _ => None,
    }
}

/// Kopie an den Endnamen holen: oberste Eintraege aus dem Temp-Unterordner
/// ins Ziel (`rename`), Temp-Unterordner weg, Ziel-`fsync`. Ein schon
/// vorhandener Eintrag im Ziel bricht ab (nichts wird ueberschrieben); bei
/// jedem Fehler wandern die schon geholten Eintraege zurueck in den
/// Temp-Unterordner, `discard_move` raeumt danach alles weg.
pub fn finish_move(plan: &MovePlan) -> io::Result<()> {
    let tmp = plan.target.join(MOVE_TMP);
    let mut namen: Vec<&std::ffi::OsStr> =
        plan.files.iter().filter_map(|f| top_name(&f.rel)).collect();
    namen.sort();
    namen.dedup();
    let mut geholt: Vec<&std::ffi::OsStr> = Vec::new();
    let r = (|| {
        for n in &namen {
            let ziel = plan.target.join(n);
            if std::fs::symlink_metadata(&ziel).is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{}", ziel.display()),
                ));
            }
            std::fs::rename(tmp.join(n), &ziel)?;
            geholt.push(n);
        }
        std::fs::remove_dir(&tmp)?;
        sync_dir(&plan.target)
    })();
    if r.is_err() {
        for n in geholt.iter().rev() {
            if let Err(e) = std::fs::rename(plan.target.join(n), tmp.join(n)) {
                eprintln!("lumen-catalog: Zuruecknehmen gescheitert: {e}");
            }
        }
    }
    r
}

/// Abgebrochene Kopie wegraeumen (beste Muehe): den Temp-Unterordner und,
/// wenn sie beim Planen fehlten und jetzt leer sind, das Ziel samt
/// angelegter Vorfahren. Fremdes wird nie geloescht.
pub fn discard_move(plan: &MovePlan) {
    let tmp = plan.target.join(MOVE_TMP);
    match std::fs::remove_dir_all(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => eprintln!("lumen-catalog: Teilkopie nicht entfernt: {e}"),
    }
    let Some(root) = &plan.created_root else {
        return;
    };
    let mut p = Some(plan.target.as_path());
    while let Some(d) = p {
        if std::fs::remove_dir(d).is_err() || d == root {
            break;
        }
        p = d.parent();
    }
}

/// Bytes der verschobenen Teile am alten Ort (wie `plan_move`, dazu
/// `catalog.lock`); fehlt alles, 0.
pub fn moved_parts_size(old: &CatalogPaths) -> u64 {
    moved_parts_size_except(old, &[])
}

/// Wie `moved_parts_size`, ohne alles unter `live` (aktuelle Wurzeln).
pub fn moved_parts_size_except(old: &CatalogPaths, live: &[&Path]) -> u64 {
    old_parts(old, live).iter().map(|f| f.len).sum()
}

/// Teile am alten Ort fuer Groesse und Loeschen; nie etwas unter einer
/// aktuellen Wurzel (`live`), auch wenn sie unter einem alten Ordner liegt.
fn old_parts(old: &CatalogPaths, live: &[&Path]) -> Vec<MoveFile> {
    let mut v = parts(old, false).unwrap_or_default();
    let _ = file_part(
        &old.data_dir.join(LOCK_FILE),
        PathBuf::from(LOCK_FILE),
        &mut v,
    );
    let live = live_keys(live);
    v.retain(|f| !under_any(&f.from, &live));
    v
}

fn live_keys(live: &[&Path]) -> Vec<PathBuf> {
    live.iter().map(|p| same_key(&resolve_lenient(p))).collect()
}

fn under_any(p: &Path, keys: &[PathBuf]) -> bool {
    let k = same_key(&resolve_lenient(p));
    keys.iter().any(|r| k.starts_with(r))
}

/// Genau die verschobenen Teile am alten Ort loeschen (nie
/// `settings.toml`, nie fremde Dateien), danach leere Ordner `backups/`,
/// `sidecars/`, `thumbs/` (und leere Unterordner) sowie einen leeren
/// Cache-Ordner. Liefert die geloeschten Bytes; der erste Fehler wird
/// gemeldet, nachdem alles versucht wurde.
pub fn delete_moved_parts(old: &CatalogPaths) -> io::Result<u64> {
    delete_moved_parts_except(old, &[])
}

/// Wie `delete_moved_parts`, ohne irgendetwas unter `live` (aktuelle
/// Wurzeln) anzufassen: weder Dateien noch leere Ordner.
pub fn delete_moved_parts_except(old: &CatalogPaths, live: &[&Path]) -> io::Result<u64> {
    let mut bytes = 0u64;
    let mut first: Option<io::Error> = None;
    let keys = live_keys(live);
    for f in old_parts(old, live) {
        match std::fs::remove_file(&f.from) {
            Ok(()) => bytes += f.len,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                first.get_or_insert(e);
            }
        }
    }
    for d in [
        old.data_dir.join(BACKUP_DIR),
        old.data_dir.join(SIDECAR_DIR),
        old.cache_dir.join(THUMBS_DIR),
    ] {
        remove_empty_dirs(&d, &keys);
    }
    if !under_any(&old.cache_dir, &keys) {
        let _ = std::fs::remove_dir(&old.cache_dir);
    }
    match first {
        Some(e) => Err(e),
        None => Ok(bytes),
    }
}

/// Leere Ordner unter `dir` (und `dir` selbst) entfernen, innen zuerst. Ist
/// `dir` ein Link, bleibt alles (Final-Review cross-3).
fn remove_empty_dirs(dir: &Path, live: &[PathBuf]) {
    if !dir.is_dir() || is_link(dir) {
        return;
    }
    for e in walkdir::WalkDir::new(dir)
        .follow_root_links(false)
        .contents_first(true)
        .into_iter()
        .flatten()
    {
        if e.file_type().is_dir() && !under_any(e.path(), live) {
            let _ = std::fs::remove_dir(e.path());
        }
    }
}

/// Umbenennungen im Ordner dauerhaft machen (nur Unix; Windows kann
/// Ordner nicht syncen).
#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}
