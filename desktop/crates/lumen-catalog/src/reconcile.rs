//! Abgleich Verzeichnis ↔ Katalog (Spec „Watcher und Abgleich“, A24, A28,
//! A29, A44, A58).
//!
//! - Reine Teile: `diff` (Verzeichnisliste gegen Katalog-Zeilen eines
//!   Ordners), `move_candidates` (Verschiebe-Erkennung ohne
//!   Umbenennungs-Ereignis) und `focus_due` (Fokus-Abgleich hoechstens alle
//!   60 s).
//! - Thread `lumen-reconcile` (`run`): nimmt Auftraege (einzelne Ordner vom
//!   Watcher, ganze Baeume bei Start/Volume da/Fokus/Neu einlesen/Ueberlauf),
//!   buendelt alles, was waehrenddessen ankommt, liest die Verzeichnisse
//!   (nie auf dem Writer), fragt den Writer nach den bekannten Zeilen, wendet
//!   die Aenderungen ueber den Writer an, hasht Verschiebe-Kandidaten und
//!   fuegt die uebrigen neuen Dateien als Watcher-Zeilen ein
//!   (`insert_from_watcher`, `DO NOTHING`, A44).
//! - SQL-Teile (`dir_rows`, `apply`, `insert_new`, `missing_with_hash`,
//!   `relink`, `rename_image`, `rename_folder`) laufen auf dem Writer.
//!
//! Regeln: „fehlt“ nur auf eingehaengten Volumes und nur fuer Ordner, die
//! gelesen werden konnten (offline ist nie „fehlt“); Dateien, die noch da
//! sind, aber aus der Liste fallen (Windows-Attribut versteckt), werden nicht
//! als fehlend markiert. Inhaltsaenderung (A28) setzt Hash und Metadaten
//! zurueck, Bewertung, Label, Markierung und Bearbeitung bleiben.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use lumen_core::util::natural::natural_key;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::events::CatalogEvent;
use crate::hash_job::{self, HashItem, HashOutcome};
use crate::ids::{FolderId, ImageId, VolumeId};
use crate::import::{self, NewRow, ask, sort_time_from_mtime};
use crate::jobs::{Jobs, under};
use crate::sidecar_sync::SidecarTask;
use crate::walk::{Candidate, in_own_dir, is_candidate, is_export_dir, mtime_ns};
use crate::writer::CatalogCmd;

/// Fokus-Abgleich hoechstens so oft (A29).
pub const FOCUS_MIN_MS: i64 = 60_000;

/// Ein Eintrag eines Verzeichnisses (nur Bilddateien und Unterordner).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListingEntry {
    pub name: String,
    pub size: u64,
    pub mtime_ns: i64,
    pub is_dir: bool,
}

/// Eine Katalog-Zeile des Ordners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownRow {
    pub id: ImageId,
    pub name: String,
    pub size: u64,
    pub mtime_ns: i64,
    pub missing: bool,
    pub content_sha256: Option<[u8; 32]>,
}

/// Eine Aenderung aus `diff`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Bilddatei ohne Zeile.
    New(ListingEntry),
    /// Zeile ohne Datei (war nicht fehlend).
    Missing(ImageId),
    /// Fehlende Zeile, Datei wieder da (gleicher Pfad).
    Returned(ImageId),
    /// Groesse oder mtime anders (A28: Inhalt neu lesen).
    Modified(ImageId),
    /// Nur Gross/Klein anders auf einem Volume ohne Gross/Klein (A58).
    RenamedCase { id: ImageId, new_name: String },
    /// Unterordner (nicht versteckt). Ob er schon im Katalog steht, weiss
    /// `diff` nicht: der Writer legt nur fehlende Ordner an, nur die neuen
    /// werden durchlaufen.
    NewDir(String),
}

/// Verzeichnisliste gegen die Zeilen des Ordners. Bilddateien nach
/// `walk::is_candidate` (versteckte und `.lumen-tmp-*` fallen weg); auf
/// Volumes ohne Gross/Klein (`case_insensitive`) gilt `dsc.nef` = `DSC.NEF`.
/// Reihenfolge: je Zeile (in Eingabereihenfolge) Missing/Returned/
/// RenamedCase/Modified, dann New, dann NewDir (je in Listenreihenfolge).
pub fn diff(listing: &[ListingEntry], known: &[KnownRow], case_insensitive: bool) -> Vec<Change> {
    let fold = |s: &str| {
        if case_insensitive {
            s.to_lowercase()
        } else {
            s.to_owned()
        }
    };
    let files: Vec<&ListingEntry> = listing
        .iter()
        .filter(|e| !e.is_dir && is_candidate(&e.name, false) == Candidate::Image)
        .collect();
    let exact: HashMap<&str, &ListingEntry> = files.iter().map(|e| (e.name.as_str(), *e)).collect();
    let folded: HashMap<String, &ListingEntry> = if case_insensitive {
        files.iter().map(|e| (fold(&e.name), *e)).collect()
    } else {
        HashMap::new()
    };
    let known_names: HashSet<&str> = known.iter().map(|k| k.name.as_str()).collect();
    let mut used: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    for k in known {
        let hit = match exact.get(k.name.as_str()) {
            Some(e) => Some((*e, false)),
            None if case_insensitive => folded
                .get(&fold(&k.name))
                .filter(|e| {
                    !used.contains(e.name.as_str()) && !known_names.contains(e.name.as_str())
                })
                .map(|e| (*e, true)),
            None => None,
        };
        match hit {
            Some((e, renamed)) => {
                used.insert(e.name.as_str());
                if k.missing {
                    out.push(Change::Returned(k.id));
                }
                if renamed {
                    out.push(Change::RenamedCase {
                        id: k.id,
                        new_name: e.name.clone(),
                    });
                }
                if e.size != k.size || e.mtime_ns != k.mtime_ns {
                    out.push(Change::Modified(k.id));
                }
            }
            None => {
                if !k.missing {
                    out.push(Change::Missing(k.id));
                }
            }
        }
    }
    for e in &files {
        if !used.contains(e.name.as_str()) && !known_names.contains(e.name.as_str()) {
            out.push(Change::New((*e).clone()));
        }
    }
    for e in listing {
        if e.is_dir && !e.name.starts_with('.') && !is_export_dir(&e.name) {
            out.push(Change::NewDir(e.name.clone()));
        }
    }
    out
}

/// Verschiebe-Erkennung ohne Ereignis (A24): je neuer Datei die fehlenden
/// Bilder mit bekanntem Hash und gleicher Groesse (nur Dateien mit
/// mindestens einem Kandidaten). Der Aufrufer hasht die Datei und haengt das
/// Bild mit gleichem Hash um.
pub fn move_candidates(
    new: &[(PathBuf, u64)],
    missing_with_hash: &[(ImageId, u64, [u8; 32])],
) -> Vec<(PathBuf, Vec<ImageId>)> {
    let mut by_size: HashMap<u64, Vec<ImageId>> = HashMap::new();
    for (id, size, _) in missing_with_hash {
        by_size.entry(*size).or_default().push(*id);
    }
    new.iter()
        .filter_map(|(p, size)| by_size.get(size).map(|ids| (p.clone(), ids.clone())))
        .collect()
}

/// Fokus-Abgleich faellig? `None` oder mindestens `FOCUS_MIN_MS` Abstand
/// (in beide Richtungen: eine zurueckgestellte Uhr sperrt ihn nicht).
pub fn focus_due(last_ms: Option<i64>, now_ms: i64) -> bool {
    last_ms.is_none_or(|l| now_ms.saturating_sub(l).saturating_abs() >= FOCUS_MIN_MS)
}

// ------------------------------------------------------- Verzeichnis lesen

/// Inhalt eines Verzeichnisses: Bilddateien und sichtbare Unterordner, dazu
/// alle vorhandenen Namen (auch versteckte, Links, andere Dateien).
#[derive(Clone, Debug, Default)]
pub(crate) struct DirListing {
    pub entries: Vec<ListingEntry>,
    pub present: HashSet<String>,
}

#[cfg(windows)]
fn hidden_attr(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    m.file_attributes() & (HIDDEN | SYSTEM) != 0
}

#[cfg(not(windows))]
fn hidden_attr(_m: &std::fs::Metadata) -> bool {
    false
}

/// Liest ein Verzeichnis (ohne Links zu folgen; Namen ausserhalb von UTF-8
/// fallen weg wie im Import). Unterordner in `own` (eigener Lumen-Ordner,
/// `walk::own_keys`) zaehlen wie der Export-Unterordner nur als vorhanden.
pub(crate) fn list_dir(dir: &Path, own: &[PathBuf]) -> std::io::Result<DirListing> {
    let mut out = DirListing::default();
    for e in std::fs::read_dir(dir)? {
        let Ok(e) = e else {
            continue;
        };
        let Some(name) = e.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        out.present.insert(name.clone());
        let Ok(ft) = e.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let Ok(m) = e.metadata() else {
            continue;
        };
        let hidden = hidden_attr(&m);
        if ft.is_dir() {
            // Export-Unterordner (N8 I1) nie betreten; er bleibt in
            // `present`, faellt also nicht als „verschwunden“ auf.
            if !hidden
                && !name.starts_with('.')
                && !is_export_dir(&name)
                && !in_own_dir(&e.path(), own)
            {
                out.entries.push(ListingEntry {
                    name,
                    size: 0,
                    mtime_ns: 0,
                    is_dir: true,
                });
            }
        } else if ft.is_file() && is_candidate(&name, hidden) == Candidate::Image {
            out.entries.push(ListingEntry {
                name,
                size: m.len(),
                mtime_ns: mtime_ns(&m),
                is_dir: false,
            });
        }
    }
    out.entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

// ------------------------------------------------------- Thread lumen-reconcile

/// Auftrag an `lumen-reconcile`.
#[derive(Clone, Debug)]
pub(crate) enum ReconcileReq {
    /// Ganze Baeume (Start, Volume da, Fokus, Neu einlesen, Ueberlauf).
    Trees(Vec<PathBuf>),
    /// Ein Entprell-Durchgang des Watchers in einem Abgleich: `dirs` nur
    /// der Ordner selbst plus neu angelegte Unterordner, `trees` ganz.
    Watch {
        dirs: Vec<PathBuf>,
        trees: Vec<PathBuf>,
    },
}

/// Bekannter Stand eines Ordners (Antwort des Writers auf `DirKnown`).
#[derive(Clone, Debug)]
pub(crate) struct DirInfo {
    pub folder: FolderId,
    pub volume: VolumeId,
    pub rel: String,
    /// Absoluter Pfad des Ordners (letzter Einhaengepunkt).
    pub path: PathBuf,
    /// Einhaengepunkt des Volumes (Pruefung `Jobs::mount_intact`).
    pub mount: PathBuf,
    pub online: bool,
    pub case_insensitive: bool,
    pub rows: Vec<KnownRow>,
    /// `rel_path` der direkten Unterordner im Katalog.
    pub children: Vec<String>,
}

/// Aenderungen eines Ordners fuer den Writer (ohne neue Dateien).
#[derive(Clone, Debug, Default)]
pub(crate) struct Apply {
    pub folder: Option<FolderId>,
    pub volume: Option<VolumeId>,
    pub rel: String,
    pub missing: Vec<ImageId>,
    pub returned: Vec<ImageId>,
    pub modified: Vec<(ImageId, u64, i64)>,
    pub renamed: Vec<(ImageId, String)>,
    /// Namen der Unterordner im Verzeichnis.
    pub dirs: Vec<String>,
    /// `rel_path` verschwundener Unterordner (Teilbaum „fehlt“).
    pub vanished: Vec<String>,
    /// Geraetenummer des Einhaengepunkts vor dem Lesen des Ordners
    /// (`Jobs::mount_record`); der Writer prueft damit ohne Dateizugriff,
    /// ob inzwischen ausgehaengt wurde (CATB-2, R2-CATALOGB-1/2).
    pub mount_dev: Option<u64>,
}

/// Eine neue Datei (noch ohne Zeile).
#[derive(Clone, Debug)]
struct NewFile {
    folder: FolderId,
    path: PathBuf,
    entry: ListingEntry,
}

/// So oft schaut der Thread nach der Stop-Marke.
const SLICE: Duration = Duration::from_millis(50);
/// Neue Zeilen je Writer-Auftrag.
const INSERT_BUNDLE: usize = 256;

pub(crate) fn run(jobs: &Arc<Jobs>, rx: &Receiver<ReconcileReq>) {
    crate::prio::lower_current_thread();
    loop {
        if jobs.stopped() {
            return;
        }
        match rx.recv_timeout(SLICE) {
            Ok(first) => {
                let mut dirs = BTreeSet::new();
                let mut trees = BTreeSet::new();
                let mut add = |r: ReconcileReq| match r {
                    ReconcileReq::Trees(t) => trees.extend(t),
                    ReconcileReq::Watch { dirs: d, trees: t } => {
                        dirs.extend(d);
                        trees.extend(t);
                    }
                };
                add(first);
                while let Ok(r) = rx.try_recv() {
                    add(r);
                }
                batch(jobs, dirs, trees);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Ein Durchgang: alle Ordner lesen und abgleichen, Verschiebungen
/// erkennen, neue Dateien einfuegen, Phase 2/Hash anstossen.
fn batch(jobs: &Arc<Jobs>, dirs: BTreeSet<PathBuf>, trees: BTreeSet<PathBuf>) {
    let mut queue: VecDeque<(PathBuf, bool)> = VecDeque::new();
    for t in &trees {
        queue.push_back((t.clone(), true));
    }
    for d in dirs {
        if !trees.iter().any(|t| d.starts_with(t)) {
            queue.push_back((d, false));
        }
    }
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let mut news: Vec<NewFile> = Vec::new();
    let mut changed = false;
    while let Some((dir, recursive)) = queue.pop_front() {
        if jobs.stopped() {
            return;
        }
        if !visited.insert(dir.clone()) {
            continue;
        }
        let Some(Some(info)) = ask(jobs, |reply| CatalogCmd::DirKnown {
            path: dir.clone(),
            reply,
        }) else {
            continue;
        };
        // Unbekannter Ordner: der naechste bekannte Vorfahr wird gelesen
        // (er findet den neuen Ordner als Unterordner) — nur er selbst,
        // durchlaufen werden dann die neu angelegten Unterordner, nicht der
        // ganze Baum des Vorfahren.
        let recursive = if info.path == dir {
            recursive
        } else {
            // Der Ordner selbst wird nach dem Anlegen als neuer Unterordner
            // noch einmal eingereiht und muss dann gelesen werden.
            visited.remove(&dir);
            if !visited.insert(info.path.clone()) {
                continue;
            }
            false
        };
        // Leerer Einhaengepunkt eines eben ausgehaengten Volumes: wie
        // offline, nichts als „fehlt“ werten (CATB-2). Die Geraetenummer
        // von jetzt geht mit dem Apply an den Writer.
        let mount_dev = jobs.mount_record(&info.mount);
        if !info.online || !jobs.mount_intact(&info.mount, mount_dev) {
            continue;
        }
        let Ok(listing) = list_dir(&info.path, &jobs.own_dirs) else {
            // Nicht lesbar: nichts als „fehlt“ markieren.
            continue;
        };
        let hook = jobs
            .after_reconcile_list
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(h) = hook {
            h(&info.path);
        }
        // XMP-Abgleich (Task 19) fuer bekannte Bilder mit einer XMP-Datei im
        // Ordner; `xmp::check` liest nur geaenderte Dateien.
        let xmp_ids = xmp_candidates(&info, &listing);
        if !xmp_ids.is_empty() {
            jobs.sidecar(SidecarTask::CheckXmp {
                ids: xmp_ids,
                done: None,
            });
        }
        let (mut apply, new) = plan_dir(&info, &listing);
        apply.mount_dev = mount_dev;
        let has_changes = !apply.missing.is_empty()
            || !apply.returned.is_empty()
            || !apply.modified.is_empty()
            || !apply.renamed.is_empty()
            || !apply.vanished.is_empty();
        let sub_dirs: Vec<String> = apply.dirs.clone();
        let created = if has_changes || !sub_dirs.is_empty() {
            ask(jobs, |reply| CatalogCmd::ReconcileApply {
                apply: Box::new(apply),
                reply,
            })
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        changed |= has_changes;
        news.extend(new);
        if recursive {
            for name in &sub_dirs {
                queue.push_back((info.path.join(name), true));
            }
        } else {
            for p in created {
                queue.push_back((p, true));
            }
        }
    }
    let moved = detect_moves(jobs, &mut news);
    changed |= moved > 0;
    let mut inserted = false;
    for chunk in news.chunks(INSERT_BUNDLE) {
        let rows: Vec<NewRow> = chunk
            .iter()
            .map(|n| NewRow {
                folder: n.folder,
                name: n.entry.name.clone(),
                size: n.entry.size,
                mtime_ns: n.entry.mtime_ns,
                sort_time: sort_time_from_mtime(n.entry.mtime_ns),
            })
            .collect();
        if ask(jobs, |reply| CatalogCmd::ReconcileInsert { rows, reply }).unwrap_or(0) > 0 {
            inserted = true;
        }
    }
    if changed || inserted {
        jobs.spawn_resume();
        jobs.wake_hash();
    }
    if moved > 0 {
        jobs.sink.send(CatalogEvent::Moved { count: moved });
    }
}

/// Bekannte, nicht fehlende Bilder, zu denen `<base>.xmp` oder `<name>.xmp`
/// im Ordner liegt.
fn xmp_candidates(info: &DirInfo, listing: &DirListing) -> Vec<ImageId> {
    // Stamm jeder XMP-Datei im Ordner, Endung ohne Gross/Klein (CATB-3).
    let stems: HashSet<&str> = listing
        .present
        .iter()
        .filter_map(|n| n.rsplit_once('.'))
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("xmp"))
        .map(|(s, _)| s)
        .collect();
    if stems.is_empty() {
        return Vec::new();
    }
    info.rows
        .iter()
        .filter(|r| !r.missing)
        .filter(|r| {
            stems.contains(r.name.as_str())
                || crate::xmp::base_name(&r.name).is_some_and(|b| stems.contains(b))
        })
        .map(|r| r.id)
        .collect()
}

/// `diff` eines Ordners in Writer-Auftrag und neue Dateien zerlegen.
fn plan_dir(info: &DirInfo, listing: &DirListing) -> (Apply, Vec<NewFile>) {
    let fold = |s: &str| {
        if info.case_insensitive {
            s.to_lowercase()
        } else {
            s.to_owned()
        }
    };
    let present: HashSet<String> = listing.present.iter().map(|n| fold(n)).collect();
    let by_id: HashMap<ImageId, &KnownRow> = info.rows.iter().map(|r| (r.id, r)).collect();
    let by_name: HashMap<&str, &ListingEntry> = listing
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e))
        .collect();
    let mut apply = Apply {
        folder: Some(info.folder),
        volume: Some(info.volume),
        rel: info.rel.clone(),
        ..Apply::default()
    };
    let mut renamed_to: HashMap<ImageId, String> = HashMap::new();
    let mut new = Vec::new();
    for c in diff(&listing.entries, &info.rows, info.case_insensitive) {
        match c {
            Change::New(entry) => new.push(NewFile {
                folder: info.folder,
                path: info.path.join(&entry.name),
                entry,
            }),
            Change::Missing(id) => {
                // Noch da, nur aus der Liste gefallen (versteckt): bleibt.
                if by_id
                    .get(&id)
                    .is_some_and(|r| !present.contains(&fold(&r.name)))
                {
                    apply.missing.push(id);
                }
            }
            Change::Returned(id) => apply.returned.push(id),
            Change::RenamedCase { id, new_name } => {
                renamed_to.insert(id, new_name.clone());
                apply.renamed.push((id, new_name));
            }
            Change::Modified(id) => {
                let name = renamed_to
                    .get(&id)
                    .cloned()
                    .or_else(|| by_id.get(&id).map(|r| r.name.clone()));
                if let Some(e) = name.as_deref().and_then(|n| by_name.get(n)) {
                    apply.modified.push((id, e.size, e.mtime_ns));
                }
            }
            Change::NewDir(name) => apply.dirs.push(name),
        }
    }
    for child in &info.children {
        let last = child.rsplit('/').next().unwrap_or(child);
        if !present.contains(&fold(last)) {
            apply.vanished.push(child.clone());
        }
    }
    (apply, new)
}

/// Neue Dateien mit der Groesse eines fehlenden Bildes mit bekanntem Hash
/// hashen; gleicher Hash → Bild umhaengen, neue Datei faellt weg. Liefert
/// die Zahl der umgehaengten Bilder.
fn detect_moves(jobs: &Arc<Jobs>, news: &mut Vec<NewFile>) -> u64 {
    if news.is_empty() {
        return 0;
    }
    let sizes: Vec<u64> = news
        .iter()
        .map(|n| n.entry.size)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let Some(missing) = ask(jobs, |reply| CatalogCmd::MissingWithHash { sizes, reply }) else {
        return 0;
    };
    if missing.is_empty() {
        return 0;
    }
    let hashes: HashMap<ImageId, [u8; 32]> = missing.iter().map(|(id, _, h)| (*id, *h)).collect();
    let pairs: Vec<(PathBuf, u64)> = news
        .iter()
        .map(|n| (n.path.clone(), n.entry.size))
        .collect();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut taken: HashSet<ImageId> = HashSet::new();
    let mut gone: HashSet<PathBuf> = HashSet::new();
    let mut moved = 0;
    for (path, ids) in move_candidates(&pairs, &missing) {
        if jobs.stopped() {
            break;
        }
        let Some(n) = news.iter().find(|n| n.path == path) else {
            continue;
        };
        let item = HashItem {
            id: ids[0],
            path: path.clone(),
            size: n.entry.size,
            mtime_ns: n.entry.mtime_ns,
        };
        let HashOutcome::Done(sha) = hash_job::hash_one(&item, &cancel, None) else {
            continue;
        };
        let Some(id) = ids
            .iter()
            .copied()
            .find(|id| !taken.contains(id) && hashes.get(id) == Some(&sha))
        else {
            continue;
        };
        let ok = ask(jobs, |reply| CatalogCmd::Relink {
            id,
            folder: n.folder,
            name: n.entry.name.clone(),
            size: n.entry.size,
            mtime_ns: n.entry.mtime_ns,
            reply,
        })
        .unwrap_or(false);
        if ok {
            taken.insert(id);
            gone.insert(path);
            moved += 1;
            // Begleitdatei am neuen Ort gegen den Katalog pruefen.
            jobs.sidecar(SidecarTask::Check {
                ids: vec![id],
                done: None,
            });
        }
    }
    news.retain(|n| !gone.contains(&n.path));
    moved
}

// ------------------------------------------------------- SQL (Writer)

/// Bekannte Zeilen und direkte Unterordner eines Ordners.
pub(crate) fn dir_rows(
    conn: &Connection,
    folder: FolderId,
) -> rusqlite::Result<(Vec<KnownRow>, Vec<String>)> {
    let rows = conn
        .prepare_cached(
            "SELECT id, file_name, size, mtime_ns, missing, content_sha256 FROM images
             WHERE folder_id = ?1 ORDER BY id",
        )?
        .query_map([folder.0], |r| {
            let size: i64 = r.get(2)?;
            let sha: Option<Vec<u8>> = r.get(5)?;
            Ok(KnownRow {
                id: ImageId(r.get(0)?),
                name: r.get(1)?,
                size: u64::try_from(size).unwrap_or(0),
                mtime_ns: r.get(3)?,
                missing: r.get(4)?,
                content_sha256: sha.and_then(|s| <[u8; 32]>::try_from(s.as_slice()).ok()),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let children = conn
        .prepare_cached("SELECT rel_path FROM folders WHERE parent_id = ?1 ORDER BY rel_path")?
        .query_map([folder.0], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((rows, children))
}

/// `rel` eines Unterordners `name` von `parent_rel`.
pub(crate) fn child_rel(parent_rel: &str, name: &str) -> String {
    if parent_rel.is_empty() {
        name.to_owned()
    } else {
        format!("{parent_rel}/{name}")
    }
}

/// Elternordner-`rel` (`''` fuer die Volume-Wurzel bzw. ohne Eltern).
pub(crate) fn parent_rel(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(p, _)| p)
}

/// Aenderungen eines Ordners in einer Transaktion. `online` = Volume
/// eingehaengt (sonst kein „fehlt“). Liefert geaenderte Bilder und die
/// `rel` neu angelegter Unterordner.
pub(crate) fn apply(
    conn: &Connection,
    a: &Apply,
    online: bool,
) -> rusqlite::Result<(Vec<ImageId>, Vec<String>)> {
    let (Some(folder), Some(volume)) = (a.folder, a.volume) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let tx = conn.unchecked_transaction()?;
    let mut changed = Vec::new();
    if online {
        let mut st = tx.prepare_cached(
            "UPDATE images SET missing = 1 WHERE id = ?1 AND folder_id = ?2 AND missing = 0",
        )?;
        for id in &a.missing {
            if st.execute(params![id.0, folder.0])? > 0 {
                changed.push(*id);
            }
        }
        let mut st = tx.prepare_cached(&format!(
            "UPDATE images SET missing = 1 WHERE missing = 0 AND folder_id IN
               (SELECT id FROM folders WHERE {}) RETURNING id",
            import::SUBTREE
        ))?;
        for rel in &a.vanished {
            for id in st.query_map(params![volume.0, rel], |r| r.get(0))? {
                changed.push(ImageId(id?));
            }
        }
    }
    {
        let mut st = tx.prepare_cached(
            "UPDATE images SET missing = 0 WHERE id = ?1 AND folder_id = ?2 AND missing = 1",
        )?;
        for id in &a.returned {
            if st.execute(params![id.0, folder.0])? > 0 {
                changed.push(*id);
            }
        }
    }
    {
        let mut st = tx.prepare_cached(
            "UPDATE images SET file_name = ?2, name_key = ?3 WHERE id = ?1 AND folder_id = ?4
               AND NOT EXISTS (SELECT 1 FROM images WHERE folder_id = ?4 AND file_name = ?2)",
        )?;
        for (id, name) in &a.renamed {
            if st.execute(params![id.0, name, natural_key(name), folder.0])? > 0 {
                changed.push(*id);
            }
        }
    }
    {
        // A28: Inhalt neu lesen; Bewertung, Label, Markierung, Bearbeitung
        // bleiben. Neue Signatur (Groesse ‖ mtime) macht das 400er veraltet.
        let mut st = tx.prepare_cached(
            "UPDATE images SET size = ?2, mtime_ns = ?3, meta_state = 'pending',
               hash_state = 'pending', content_sha256 = NULL, sort_time = ?4
             WHERE id = ?1 AND folder_id = ?5 AND (size <> ?2 OR mtime_ns <> ?3)",
        )?;
        for (id, size, mtime) in &a.modified {
            let size = i64::try_from(*size).unwrap_or(i64::MAX);
            if st.execute(params![
                id.0,
                size,
                mtime,
                sort_time_from_mtime(*mtime),
                folder.0
            ])? > 0
            {
                changed.push(*id);
            }
        }
    }
    let mut created = Vec::new();
    for name in &a.dirs {
        let rel = child_rel(&a.rel, name);
        if import::find_folder(&tx, volume, &rel)?.is_none() {
            import::ensure_folder(&tx, volume, &rel, Some(folder))?;
            created.push(rel);
        }
    }
    tx.commit()?;
    changed.sort();
    changed.dedup();
    Ok((changed, created))
}

/// Neue Dateien als Watcher-Zeilen (`DO NOTHING`, A44). Liefert die Zahl
/// tatsaechlich neuer Zeilen.
pub(crate) fn insert_new(conn: &Connection, rows: &[NewRow], now: i64) -> rusqlite::Result<u64> {
    let tx = conn.unchecked_transaction()?;
    let mut n = 0;
    for row in rows {
        let before = tx.total_changes();
        import::insert_from_watcher(&tx, row, now)?;
        if tx.total_changes() > before {
            n += 1;
        }
    }
    tx.commit()?;
    Ok(n)
}

/// Fehlende Bilder mit bekanntem Hash und einer dieser Groessen (nicht auf
/// Karten-Volumes: eine Kartenzeile ist keine dauerhafte Kopie).
pub(crate) fn missing_with_hash(
    conn: &Connection,
    sizes: &[u64],
) -> rusqlite::Result<Vec<(ImageId, u64, [u8; 32])>> {
    let mut out = Vec::new();
    for chunk in sizes.chunks(500) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT i.id, i.size, i.content_sha256 FROM images i
             JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
             WHERE i.missing = 1 AND i.content_sha256 IS NOT NULL AND v.is_card = 0
               AND i.size IN ({marks}) ORDER BY i.id"
        );
        let vals: Vec<i64> = chunk
            .iter()
            .map(|s| i64::try_from(*s).unwrap_or(i64::MAX))
            .collect();
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(vals), |r| {
            let size: i64 = r.get(1)?;
            let sha: Vec<u8> = r.get(2)?;
            Ok((ImageId(r.get(0)?), u64::try_from(size).unwrap_or(0), sha))
        })?;
        for row in rows {
            let (id, size, sha) = row?;
            if let Ok(h) = <[u8; 32]>::try_from(sha.as_slice()) {
                out.push((id, size, h));
            }
        }
    }
    Ok(out)
}

/// Fehlendes Bild auf den neuen Pfad umhaengen (ID, Meta, Edit bleiben).
/// `false`, wenn es nicht mehr fehlt oder der Zielname belegt ist.
pub(crate) fn relink(
    conn: &Connection,
    id: ImageId,
    folder: FolderId,
    name: &str,
    size: u64,
    mtime_ns: i64,
) -> rusqlite::Result<bool> {
    let size = i64::try_from(size).unwrap_or(i64::MAX);
    Ok(conn
        .prepare_cached(
            "UPDATE images SET folder_id = ?2, file_name = ?3, name_key = ?4, size = ?5,
               mtime_ns = ?6, missing = 0
             WHERE id = ?1 AND missing = 1
               AND NOT EXISTS (SELECT 1 FROM images WHERE folder_id = ?2 AND file_name = ?3)",
        )?
        .execute(params![
            id.0,
            folder.0,
            name,
            natural_key(name),
            size,
            mtime_ns
        ])?
        > 0)
}

/// Ordner `target_rel` unter seiner Wurzel finden oder samt Kette anlegen;
/// `None`, wenn keine Wurzel ihn enthaelt.
fn folder_under_root(
    conn: &Connection,
    volume: VolumeId,
    target_rel: &str,
) -> rusqlite::Result<Option<FolderId>> {
    if let Some(f) = import::find_folder(conn, volume, target_rel)? {
        return Ok(Some(f));
    }
    let Some(root) = import::covering_root(conn, volume, target_rel)? else {
        return Ok(None);
    };
    let Some(root_id) = import::find_folder(conn, volume, &root)? else {
        return Ok(None);
    };
    Ok(Some(import::link_chain(
        conn, volume, &root, root_id, target_rel,
    )?))
}

/// Umbenennen/Verschieben einer Datei innerhalb eines Volumes (Watcher mit
/// altem und neuem Pfad): Zeile umhaengen. `None` = nicht zustaendig
/// (unbekannt, Ziel ausserhalb der Wurzeln, Zielname belegt); dann gleicht
/// der Abgleich beide Ordner ab.
pub(crate) fn rename_image(
    conn: &Connection,
    volume: VolumeId,
    from_dir: &str,
    from_name: &str,
    to_dir: &str,
    to_name: &str,
) -> rusqlite::Result<Option<ImageId>> {
    if is_candidate(to_name, false) != Candidate::Image {
        return Ok(None);
    }
    let Some(from_folder) = import::find_folder(conn, volume, from_dir)? else {
        return Ok(None);
    };
    let id: Option<i64> = conn
        .prepare_cached("SELECT id FROM images WHERE folder_id = ?1 AND file_name = ?2")?
        .query_row(params![from_folder.0, from_name], |r| r.get(0))
        .optional()?;
    let Some(id) = id else {
        return Ok(None);
    };
    let tx = conn.unchecked_transaction()?;
    let Some(to_folder) = folder_under_root(&tx, volume, to_dir)? else {
        return Ok(None);
    };
    let n = tx
        .prepare_cached(
            "UPDATE images SET folder_id = ?2, file_name = ?3, name_key = ?4, missing = 0
             WHERE id = ?1
               AND NOT EXISTS (SELECT 1 FROM images WHERE folder_id = ?2 AND file_name = ?3)",
        )?
        .execute(params![id, to_folder.0, to_name, natural_key(to_name)])?;
    if n == 0 {
        return Ok(None);
    }
    tx.commit()?;
    Ok(Some(ImageId(id)))
}

/// Ordner-Umbenennung (Watcher mit altem und neuem Pfad): `rel_path` des
/// Teilbaums ersetzen, Elternordner neu setzen. `None` = nicht zustaendig
/// (unbekannt, Wurzel, Ziel belegt oder ausserhalb der Wurzeln). Liefert die
/// Bilder des Teilbaums.
pub(crate) fn rename_folder(
    conn: &Connection,
    volume: VolumeId,
    from_rel: &str,
    to_rel: &str,
) -> rusqlite::Result<Option<Vec<ImageId>>> {
    if from_rel.is_empty() || under(to_rel, from_rel) {
        return Ok(None);
    }
    let row: Option<(i64, bool)> = conn
        .prepare_cached("SELECT id, is_root FROM folders WHERE volume_id = ?1 AND rel_path = ?2")?
        .query_row(params![volume.0, from_rel], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((id, is_root)) = row else {
        return Ok(None);
    };
    if is_root || import::find_folder(conn, volume, to_rel)?.is_some() {
        return Ok(None);
    }
    let tx = conn.unchecked_transaction()?;
    let Some(parent) = folder_under_root(&tx, volume, parent_rel(to_rel))? else {
        return Ok(None);
    };
    if import::covering_root(&tx, volume, to_rel)?.is_none() {
        return Ok(None);
    }
    tx.prepare_cached(
        "UPDATE folders SET rel_path = ?3 || substr(rel_path, length(?2) + 1)
         WHERE volume_id = ?1 AND (rel_path = ?2
           OR (length(rel_path) > length(?2) AND substr(rel_path, 1, length(?2) + 1) = ?2 || '/'))",
    )?
    .execute(params![volume.0, from_rel, to_rel])?;
    tx.prepare_cached("UPDATE folders SET parent_id = ?2 WHERE id = ?1")?
        .execute(params![id, parent.0])?;
    let ids: Vec<ImageId> = tx
        .prepare_cached(&format!(
            "SELECT id FROM images WHERE folder_id IN (SELECT id FROM folders WHERE {})
             ORDER BY id",
            import::SUBTREE
        ))?
        .query_map(params![volume.0, to_rel], |r| Ok(ImageId(r.get(0)?)))?
        .collect::<rusqlite::Result<_>>()?;
    tx.commit()?;
    Ok(Some(ids))
}

/// Bild zu einem Foto-Pfad (Volume, Ordner-`rel`, Name).
pub(crate) fn image_at(
    conn: &Connection,
    volume: VolumeId,
    dir_rel: &str,
    name: &str,
) -> rusqlite::Result<Option<ImageId>> {
    conn.prepare_cached(
        "SELECT i.id FROM images i JOIN folders f ON f.id = i.folder_id
         WHERE f.volume_id = ?1 AND f.rel_path = ?2 AND i.file_name = ?3",
    )?
    .query_row(params![volume.0, dir_rel, name], |r| Ok(ImageId(r.get(0)?)))
    .optional()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CATB-12: `apply` mit `online = false` setzt nie „fehlt“, weder fuer
    /// Bilder des Ordners noch fuer verschwundene Unterordner; mit `true`
    /// schon (Gegenprobe).
    #[test]
    fn apply_offline_setzt_kein_missing() {
        let d = std::env::temp_dir().join(format!("lumen-reconcile-u-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let paths = crate::db::CatalogPaths {
            data_dir: d.join("data"),
            cache_dir: d.join("cache"),
        };
        let (conn, _) = crate::db::open_db(&paths, 0).unwrap();
        conn.execute_batch(
            "INSERT INTO volumes (id, kind, identity, last_mount_path, last_seen_at)
               VALUES (1, 'fixed', 'path:/', '/', 0);
             INSERT INTO folders (id, volume_id, rel_path, is_root) VALUES (1, 1, 'f', 1);
             INSERT INTO folders (id, volume_id, rel_path) VALUES (2, 1, 'f/u');
             INSERT INTO images (id, folder_id, file_name, name_key, size, mtime_ns, sort_time,
               imported_at) VALUES (1, 1, 'A.JPG', x'41', 1, 0, 0, 0),
               (2, 2, 'B.JPG', x'42', 1, 0, 0, 0);",
        )
        .unwrap();
        let a = Apply {
            folder: Some(FolderId(1)),
            volume: Some(VolumeId(1)),
            rel: "f".to_owned(),
            missing: vec![ImageId(1)],
            vanished: vec!["f/u".to_owned()],
            ..Apply::default()
        };
        let fehlt = |c: &Connection| -> i64 {
            c.query_row("SELECT count(*) FROM images WHERE missing = 1", [], |r| {
                r.get(0)
            })
            .unwrap()
        };
        apply(&conn, &a, false).unwrap();
        assert_eq!(fehlt(&conn), 0);
        apply(&conn, &a, true).unwrap();
        assert_eq!(fehlt(&conn), 2);
        drop(conn);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn eltern_und_kind() {
        assert_eq!(child_rel("", "a"), "a");
        assert_eq!(child_rel("a", "b"), "a/b");
        assert_eq!(parent_rel("a/b/c"), "a/b");
        assert_eq!(parent_rel("a"), "");
    }

    /// Final-Review storage-1: der eigene Lumen-Ordner ist kein neuer
    /// Unterordner, bleibt aber vorhanden.
    #[test]
    fn verzeichnis_lesen_ohne_lumen_ordner() {
        let d = std::env::temp_dir().join(format!("lumen-rec-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Lumen/cache")).unwrap();
        std::fs::create_dir_all(d.join("2026")).unwrap();
        let d = std::fs::canonicalize(&d).unwrap();
        let own = crate::walk::own_keys(&[&d.join("Lumen")]);
        let l = list_dir(&d, &own).unwrap();
        let names: Vec<&str> = l.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["2026"]);
        assert!(l.present.contains("Lumen"));
        let l = list_dir(&d, &[]).unwrap();
        assert_eq!(l.entries.len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn verzeichnis_lesen_ohne_versteckte() {
        let d = std::env::temp_dir().join(format!("lumen-rec-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::create_dir_all(d.join(".versteckt")).unwrap();
        std::fs::write(d.join("A.NEF"), b"x").unwrap();
        std::fs::write(d.join("A.NEF.lumen"), b"x").unwrap();
        std::fs::write(d.join(".lumen-tmp-1-A.NEF"), b"x").unwrap();
        let l = list_dir(&d, &[]).unwrap();
        let names: Vec<(&str, bool)> = l
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e.is_dir))
            .collect();
        assert_eq!(names, vec![("A.NEF", false), ("sub", true)]);
        assert!(l.present.contains(".versteckt"));
        assert!(l.present.contains("A.NEF.lumen"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
