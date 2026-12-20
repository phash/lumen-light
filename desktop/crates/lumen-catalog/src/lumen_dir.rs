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

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::card::{on_card, resolve_lenient};
use crate::db::{CatalogProbe, probe_catalog};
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
    let kind = content(target, allow_catalog)?;
    let probe_dir = match kind {
        TargetKind::New => existing_ancestor(target)
            .ok_or_else(|| TargetRefusal::NotWritable(format!("{}", target.display())))?,
        TargetKind::Empty | TargetKind::ExistingCatalog => target.to_path_buf(),
    };
    write_probe(&probe_dir).map_err(|e| TargetRefusal::NotWritable(e.to_string()))?;
    Ok(TargetOk { kind, removable })
}

/// Inhalt des Ziels einordnen.
fn content(target: &Path, allow_catalog: bool) -> Result<TargetKind, TargetRefusal> {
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
        if name.starts_with(PROBE_PREFIX) {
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
