//! Watcher (Spec „Watcher und Abgleich“, O4 = a, A29, A44, A61, A72):
//! Thread `lumen-watch` mit `notify-debouncer-full` (Entprellung 750 ms).
//!
//! - Ueberwacht werden die Katalog-Wurzeln auf eingehaengten `fixed`-Volumes
//!   (nie Karten, Wechseldatentraeger, Netz), rekursiv. Die Liste kommt vom
//!   Writer (`WatchMsg::Roots`) nach jeder Aenderung von Volumes oder
//!   Wurzeln.
//! - Ereignisse werden nie direkt zu Zeilenaenderungen: Bilddateien und
//!   Ordner werden zu Abgleichsauftraegen je Ordner (`lumen-reconcile`,
//!   gebuendelt je Entprell-Durchgang; ein Ordner-Ereignis auf einem
//!   bestehenden Verzeichnis gleicht dessen ganzen Baum ab). Ausnahme Umbenennen/Verschieben mit
//!   altem und neuem Pfad: der Writer haengt die Zeile bzw. den Teilbaum um
//!   (ID, Meta, Edit bleiben); passt das nicht, gleichen beide Ordner ab.
//! - `.lumen`/`.xmp`: zuerst `OwnWrites::is_own` (Lumens eigenes Schreiben,
//!   kein Abgleich, A61), sonst `.lumen` → Begleitdatei-Abgleich des Bildes
//!   (`SidecarTask::Check`), `.xmp` → XMP-Abgleich der Bilder dieses
//!   Basis- bzw. Dateinamens (`SidecarTask::CheckXmp`, Task 19).
//!   `.lumen-tmp-*` wird ignoriert, ebenso alles in Export-Unterordnern
//!   (`walk::is_export_dir`, N8).
//! - Ueberlauf/Rescan-Ereignis → Abgleich des ganzen Wurzelbaums.
//! - `ENOSPC` (inotify-Grenze, `ErrorKind::MaxFilesWatch`) beim Hinzufuegen
//!   → `CatalogEvent::WatchLimit` (einmal je Sitzung); betroffene Wurzeln
//!   gelten als ungesund und fallen auf den Fokus-Abgleich zurueck.
//! - Unter Windows baut der Debouncer beim Hinzufuegen einen Datei-ID-Cache
//!   ueber den Baum (`RecommendedCache`); die Dauer steht in
//!   `Catalog::__watch_start_ms` (Selbsttest, A72).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use notify::event::{CreateKind, ModifyKind, RemoveKind, RenameMode};
use notify::{EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, DebouncedEvent, Debouncer, RecommendedCache};
use sha2::{Digest, Sha256};

use crate::events::CatalogEvent;
use crate::ids::FolderId;
use crate::import::ask;
use crate::jobs::Jobs;
use crate::reconcile::ReconcileReq;
use crate::sidecar_sync::SidecarTask;
use crate::walk::{Candidate, in_export_dir, in_own_dir, is_candidate};
use crate::writer::{CatalogCmd, now_ms};

/// Entprellung (Spec: 750 ms).
pub const DEBOUNCE: Duration = Duration::from_millis(750);
/// So oft schaut der Thread nach der Stop-Marke.
const SLICE: Duration = Duration::from_millis(50);
/// Groesste Begleit-/XMP-Datei, die der Watcher fuer den Eigen-Vergleich
/// liest.
const SIDE_MAX: u64 = 16 * 1024 * 1024;

/// Eine zu ueberwachende Wurzel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WatchRoot {
    pub folder: FolderId,
    pub path: PathBuf,
}

/// Nachrichten an `lumen-watch`.
pub(crate) enum WatchMsg {
    /// Soll-Liste der Wurzeln (Writer).
    Roots(Vec<WatchRoot>),
    /// Testhaken: Watcher an/aus.
    Enabled(bool),
    /// Testhaken: Rescan-Ereignis fuer die Wurzel dieses Pfades.
    Inject(PathBuf),
    /// Ergebnis des Debouncers.
    Events(DebounceEventResult),
}

/// Zaehler (Testhaken `Catalog::__watch_stats`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WatchStats {
    /// Abgleichsauftraege an `lumen-reconcile` aus Watcher-Ereignissen.
    pub reconcile_requests: u64,
    /// `.lumen`/`.xmp`-Ereignisse, die ein angemeldetes eigenes Schreiben
    /// waren (A61).
    pub own_hits: u64,
    /// Begleitdatei-Abgleiche aus Watcher-Ereignissen.
    pub sidecar_checks: u64,
    /// XMP-Abgleiche aus Watcher-Ereignissen (Task 19).
    pub xmp_checks: u64,
}

type Deb = Debouncer<RecommendedWatcher, RecommendedCache>;

struct State {
    deb: Option<Deb>,
    desired: Vec<WatchRoot>,
    watched: HashMap<PathBuf, FolderId>,
    /// Hinzufuegen gescheitert (bleibt, solange die Wurzel gewuenscht ist).
    failed: HashSet<PathBuf>,
    /// Laufzeitfehler (z. B. Grenze beim Unterordner): Fokus-Abgleich.
    degraded: HashSet<PathBuf>,
    enabled: bool,
    limit_reported: bool,
}

pub(crate) fn run(jobs: &Arc<Jobs>, rx: &Receiver<WatchMsg>, tx: &Sender<WatchMsg>) {
    crate::prio::lower_current_thread();
    let mut st = State {
        deb: None,
        desired: Vec::new(),
        watched: HashMap::new(),
        failed: HashSet::new(),
        degraded: HashSet::new(),
        enabled: true,
        limit_reported: false,
    };
    loop {
        if jobs.stopped() {
            break;
        }
        match rx.recv_timeout(SLICE) {
            Ok(WatchMsg::Roots(r)) => {
                st.desired = r;
                apply_roots(jobs, &mut st, tx);
            }
            Ok(WatchMsg::Enabled(on)) => {
                st.enabled = on;
                if on {
                    st.failed.clear();
                }
                apply_roots(jobs, &mut st, tx);
            }
            Ok(WatchMsg::Inject(p)) => {
                let roots = roots_of(&st, std::slice::from_ref(&p));
                submit(jobs, BTreeSet::new(), roots);
            }
            Ok(WatchMsg::Events(Ok(events))) => {
                if st.enabled {
                    on_events(jobs, &st, events);
                }
            }
            Ok(WatchMsg::Events(Err(errors))) => on_errors(jobs, &mut st, &errors),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Some(d) = st.deb.take() {
        d.stop();
    }
}

/// `MaxFilesWatch` bzw. `ENOSPC` (inotify-Grenze).
fn is_limit(e: &notify::Error) -> bool {
    match &e.kind {
        notify::ErrorKind::MaxFilesWatch => true,
        notify::ErrorKind::Io(io) => io.raw_os_error() == Some(28) && cfg!(unix),
        _ => false,
    }
}

/// Ist-Liste an die Soll-Liste angleichen.
fn apply_roots(jobs: &Arc<Jobs>, st: &mut State, tx: &Sender<WatchMsg>) {
    let want: Vec<WatchRoot> = if st.enabled {
        st.desired.clone()
    } else {
        Vec::new()
    };
    let want_paths: HashSet<&PathBuf> = want.iter().map(|r| &r.path).collect();
    let gone: Vec<PathBuf> = st
        .watched
        .keys()
        .filter(|p| !want_paths.contains(p))
        .cloned()
        .collect();
    for p in gone {
        if let Some(d) = st.deb.as_mut() {
            let _ = d.unwatch(&p);
        }
        st.watched.remove(&p);
    }
    st.failed.retain(|p| want_paths.contains(p));
    st.degraded.retain(|p| want_paths.contains(p));
    let mut limit = false;
    let started = Instant::now();
    let mut added = false;
    for r in &want {
        if st.watched.contains_key(&r.path) || st.failed.contains(&r.path) {
            continue;
        }
        if st.deb.is_none() {
            let tx = tx.clone();
            match notify_debouncer_full::new_debouncer(
                DEBOUNCE,
                None,
                move |res: DebounceEventResult| {
                    let _ = tx.send(WatchMsg::Events(res));
                },
            ) {
                Ok(d) => st.deb = Some(d),
                Err(e) => {
                    limit |= is_limit(&e);
                    st.failed.insert(r.path.clone());
                    continue;
                }
            }
        }
        let Some(d) = st.deb.as_mut() else {
            continue;
        };
        let res = if jobs.watch_fail_limit() {
            Err(notify::Error::new(notify::ErrorKind::MaxFilesWatch))
        } else {
            d.watch(&r.path, RecursiveMode::Recursive)
        };
        added = true;
        match res {
            Ok(()) => {
                st.watched.insert(r.path.clone(), r.folder);
            }
            Err(e) => {
                // Teilweise angelegte Ueberwachungen wieder weg.
                let _ = d.unwatch(&r.path);
                limit |= is_limit(&e);
                st.failed.insert(r.path.clone());
            }
        }
    }
    if added {
        jobs.set_watch_start_ms(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX));
    }
    if limit {
        report_limit(jobs, st);
    }
    publish(jobs, st);
}

fn report_limit(jobs: &Jobs, st: &mut State) {
    if !st.limit_reported {
        st.limit_reported = true;
        jobs.sink.send(CatalogEvent::WatchLimit);
    }
}

/// Gesunde Wurzeln und ueberwachte Pfade an `Jobs` (Fokus-Abgleich,
/// Testhaken).
fn publish(jobs: &Jobs, st: &State) {
    let healthy: HashSet<FolderId> = st
        .watched
        .iter()
        .filter(|(p, _)| !st.degraded.contains(*p))
        .map(|(_, f)| *f)
        .collect();
    let mut paths: Vec<PathBuf> = st.watched.keys().cloned().collect();
    paths.sort();
    jobs.set_watch_state(healthy, paths);
}

/// Gewuenschte Wurzeln, die einen der Pfade enthalten (ohne Pfade: alle).
fn roots_of(st: &State, paths: &[PathBuf]) -> BTreeSet<PathBuf> {
    st.desired
        .iter()
        .map(|r| &r.path)
        .filter(|r| paths.is_empty() || paths.iter().any(|p| p.starts_with(r)))
        .cloned()
        .collect()
}

/// Ein Auftrag je Entprell-Durchgang: Ordner und Baeume landen im selben
/// Abgleichsdurchgang, damit die Verschiebe-Erkennung die gerade als
/// „fehlt“ markierten Bilder der Quelle sieht (Umbenennen auf eine
/// veraltete Ordnerzeile).
fn submit(jobs: &Jobs, dirs: BTreeSet<PathBuf>, trees: BTreeSet<PathBuf>) {
    if dirs.is_empty() && trees.is_empty() {
        return;
    }
    jobs.note_watch(|s| s.reconcile_requests += 1);
    jobs.reconcile(ReconcileReq::Watch {
        dirs: dirs.into_iter().collect(),
        trees: trees.into_iter().collect(),
    });
}

fn on_errors(jobs: &Arc<Jobs>, st: &mut State, errors: &[notify::Error]) {
    let mut limit = false;
    let mut paths = Vec::new();
    for e in errors {
        limit |= is_limit(e);
        paths.extend(e.paths.iter().cloned());
    }
    let roots = roots_of(st, &paths);
    if limit {
        st.degraded.extend(roots.iter().cloned());
        report_limit(jobs, st);
        publish(jobs, st);
    }
    // Ereignisse koennen verloren sein: Baum abgleichen.
    submit(jobs, BTreeSet::new(), roots);
}

/// Ordnerartiges Ereignis fuer einen Namen ohne Bildendung?
fn dir_like(kind: &EventKind, p: &Path) -> bool {
    match kind {
        EventKind::Create(CreateKind::Folder)
        | EventKind::Remove(RemoveKind::Folder | RemoveKind::Any)
        | EventKind::Modify(ModifyKind::Name(_))
        | EventKind::Any
        | EventKind::Other => true,
        EventKind::Create(_) => p.is_dir(),
        _ => false,
    }
}

fn on_events(jobs: &Arc<Jobs>, st: &State, events: Vec<DebouncedEvent>) {
    let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut trees: BTreeSet<PathBuf> = BTreeSet::new();
    for ev in events {
        if ev.need_rescan() {
            trees.extend(roots_of(st, &ev.paths));
            continue;
        }
        // Exporte neben dem Original (N8 I1) und der eigene Lumen-Ordner
        // (Final-Review storage-1): nie abgleichen.
        let paths: Vec<PathBuf> = ev
            .paths
            .iter()
            .filter(|p| !in_export(st, p) && !in_own_dir(p, &jobs.own_dirs))
            .cloned()
            .collect();
        if paths.is_empty() {
            continue;
        }
        if paths.len() != ev.paths.len() {
            for p in &paths {
                classify(jobs, &mut dirs, &mut trees, p, &ev.kind);
            }
            continue;
        }
        if let EventKind::Modify(ModifyKind::Name(RenameMode::Both)) = ev.kind
            && let [from, to] = ev.paths.as_slice()
        {
            if !skip_name(from) || !skip_name(to) {
                let done = ask(jobs, |reply| CatalogCmd::RenamePath {
                    from: from.clone(),
                    to: to.clone(),
                    reply,
                })
                .unwrap_or(false);
                if !done {
                    classify(jobs, &mut dirs, &mut trees, from, &ev.kind);
                    classify(jobs, &mut dirs, &mut trees, to, &ev.kind);
                }
            }
            continue;
        }
        for p in &ev.paths {
            classify(jobs, &mut dirs, &mut trees, p, &ev.kind);
        }
    }
    submit(jobs, dirs, trees);
}

/// Liegt `p` in einem Export-Unterordner einer gewuenschten Wurzel?
fn in_export(st: &State, p: &Path) -> bool {
    st.desired.iter().any(|r| in_export_dir(&r.path, p))
}

/// `.lumen-tmp-*` und versteckte Namen.
fn skip_name(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_none_or(|n| n.starts_with('.'))
}

/// Bilddatei → Elternordner abgleichen. Ordnerartiges Ereignis → Elternordner
/// abgleichen und, wenn der Pfad ein Verzeichnis ist, dessen ganzen Baum:
/// eine noch bestehende Ordnerzeile (Ordner zurueckverschoben, geloescht und
/// neu angelegt, Umbenennen auf einen veralteten Namen) wuerde sonst nie
/// gelesen, ihre Bilder blieben „fehlt“ (Review Task 18).
fn classify(
    jobs: &Jobs,
    dirs: &mut BTreeSet<PathBuf>,
    trees: &mut BTreeSet<PathBuf>,
    p: &Path,
    kind: &EventKind,
) {
    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    if name.starts_with('.') {
        // Versteckt, `.lumen-tmp-*` (Kamera-Import, A44).
        return;
    }
    let Some(parent) = p.parent() else {
        return;
    };
    match is_candidate(name, false) {
        Candidate::Image => {
            dirs.insert(parent.to_path_buf());
        }
        Candidate::Sidecar => on_sidecar(jobs, p),
        Candidate::Xmp => on_xmp(jobs, p),
        Candidate::Skip => {
            if dir_like(kind, p) {
                dirs.insert(parent.to_path_buf());
                if p.is_dir() {
                    trees.insert(p.to_path_buf());
                }
            }
        }
    }
}

/// Angemeldetes eigenes Schreiben (zaehlt den Treffer)? Fehlt die Datei,
/// `None`.
fn is_own(jobs: &Jobs, p: &Path) -> Option<bool> {
    // Sicher lesen: Symlink/FIFO haengt `lumen-watch` nie auf (CATB-5).
    let bytes = match lumen_sidecar::read_regular(p, SIDE_MAX)? {
        Ok((b, _)) => b,
        Err(_) => return Some(false),
    };
    let sha: [u8; 32] = Sha256::digest(&bytes).into();
    let own = jobs.own.is_own(p, bytes.len() as u64, sha, now_ms());
    if own {
        jobs.note_watch(|s| s.own_hits += 1);
    }
    Some(own)
}

/// `.lumen` erzeugt/geaendert: eigenes Schreiben → nichts; sonst Abgleich
/// des Bildes (bzw. Waise). Geloescht → nichts (Katalog behaelt die
/// Bearbeitung, N3-Regel).
fn on_sidecar(jobs: &Jobs, p: &Path) {
    match is_own(jobs, p) {
        None | Some(true) => {}
        Some(false) => {
            let Some(photo) = p
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".lumen"))
                .filter(|s| !s.is_empty())
                .map(|s| p.with_file_name(s))
            else {
                return;
            };
            match ask(jobs, |reply| CatalogCmd::ImageByPath { path: photo, reply }).flatten() {
                Some(id) => {
                    jobs.note_watch(|s| s.sidecar_checks += 1);
                    jobs.sidecar(SidecarTask::Check {
                        ids: vec![id],
                        done: None,
                    });
                }
                None => jobs.sidecar(SidecarTask::Orphans(vec![p.to_path_buf()])),
            }
        }
    }
}

/// `.xmp` erzeugt/geaendert: eigenes Schreiben → nichts; sonst XMP-Abgleich
/// der Bilder, denen die Datei gehoeren kann (`<name>.xmp` bzw. alle Bilder
/// des Basisnamens; welches Bild sie liest, entscheidet `xmp::locate`, A45).
/// Geloescht → nichts (der Katalog behaelt seine Werte).
fn on_xmp(jobs: &Jobs, p: &Path) {
    if is_own(jobs, p) != Some(false) {
        return;
    }
    let (Some(dir), Some(stem)) = (
        p.parent(),
        p.file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.rsplit_once('.'))
            .filter(|(s, ext)| !s.is_empty() && ext.eq_ignore_ascii_case("xmp"))
            .map(|(s, _)| s),
    ) else {
        return;
    };
    let mut photos: Vec<PathBuf> = Vec::new();
    if is_candidate(stem, false) == Candidate::Image {
        photos.push(dir.join(stem));
    }
    if let Ok(names) = crate::xmp::dir_names(dir) {
        for n in names {
            if crate::xmp::base_name(&n) == Some(stem)
                && is_candidate(&n, false) == Candidate::Image
                && !photos
                    .iter()
                    .any(|x| x.file_name().and_then(|f| f.to_str()) == Some(&n))
            {
                photos.push(dir.join(n));
            }
        }
    }
    let ids: Vec<_> = photos
        .into_iter()
        .filter_map(|photo| {
            ask(jobs, |reply| CatalogCmd::ImageByPath { path: photo, reply }).flatten()
        })
        .collect();
    if !ids.is_empty() {
        jobs.note_watch(|s| s.xmp_checks += 1);
        jobs.sidecar(SidecarTask::CheckXmp { ids, done: None });
    }
}
