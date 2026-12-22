//! Referenz-Import in drei Phasen (Spec N6 „Referenz-Import“, „Datenfluss“):
//!
//! 1. Durchlaufen (`walk`), Ordner- und Bildzeilen in Buendeln zu 256 an den
//!    Writer (`meta_state='pending'`, `sort_time` = mtime in Ortszeit, A8),
//!    danach „fehlt“ fuer verschwundene Dateien auf eingehaengtem Volume.
//! 2. Metadaten im Pool (`Jobs::worker` → `process_item`): `RawSource`
//!    (lokal mmap, Wechseldatentraeger/Netz `open_read`, A43), Format per
//!    Magic Bytes, `read_meta` (eingebaute Schluessel → Spalten),
//!    `MetadataRegistry::read_plugins` (nur fremde Leser, `x.`-Schluessel →
//!    `plugin_meta`), Begleitdatei `.lumen` (`sidecar_sync::read_for_import`,
//!    Ausweichordner-Index einmal je Import), eingebettetes Vorschaubild 400
//!    (`thumb_from_src`, Task 10: RAW-Vorschau bzw. das Bild selbst, Signatur
//!    aus `stat`), XMP (Task 19: `<base>.xmp`, wenn das Bild ihr Eigentuemer
//!    ist, sonst `<name>.xmp`, A45; Ordnerinhalt einmal je Ordner und Import);
//!    Ergebnisse je 256 bzw. 50 ms an den Writer. Nach Phase 2 gehen die
//!    gefundenen `.lumen` an `lumen-sidecar` (Waisen, A19).
//!
//! Dazu die Pool-Auftraege fuer Vorschaubilder (`process_thumb`: 1600er bei
//! Bedarf, Neu-Erzeugen) und der Steuer-Thread von `rebuild_thumbs`.
//! 3. Hash (`hash_job.rs`, eigener Dauer-Job).
//!
//! Der Steuer-Thread eines Jobs spricht nur ueber `CatalogCmd` mit dem
//! Writer; die SQL-Funktionen fuer den Writer stehen unten (`pub(crate)`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use lumen_core::util::natural::natural_key;
use lumen_raw::meta_registry::{MetaValue, MetadataRegistry};
use lumen_raw::{
    DecoderRegistry, RawError, RawFormat, RawSource, SourceFormat, TaskCx, detect_format,
    read_meta, refine_format, thumb_rgba8,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::events::CatalogEvent;
use crate::ids::{FolderId, ImageId, ImportId, JobId, VolumeId};
use crate::jobs::{JobKind, JobProgress, JobSummary, Jobs, MetaItem, ThumbTask, under};
use crate::own_writes::OwnWrites;
use crate::query::ordner_pfad;
use crate::sidecar_sync::{self, ImportSidecar, SidecarTask};
use crate::thumbs::{THUMB_EDGE, ThumbResult, ThumbScope, encode_thumb, src_sig_stat};
use crate::volumes::VolumeKind;
use crate::walk::{WalkEvent, walk};
use crate::writer::CatalogCmd;
use crate::xmp::{self, XmpRead};

/// Zeilen je Buendel (Phase 1 und 2).
pub(crate) const BUNDLE: usize = 256;
/// Spaetestens so oft schreibt Phase 2 ihr Buendel.
const BUNDLE_MS: Duration = Duration::from_millis(50);
/// Fortschritt hoechstens so oft.
const PROGRESS_MS: Duration = Duration::from_millis(100);
/// So lange wartet ein Import beim Start auf die erste Volume-Liste.
const VOLUMES_WAIT: Duration = Duration::from_secs(5);
/// Plugin-Metadaten: Wert hoechstens 4 KiB, hoechstens 64 Schluessel je Bild.
const PLUGIN_VALUE_MAX: usize = 4096;
const PLUGIN_KEYS_MAX: usize = 64;

/// Was ein Import einliest.
#[derive(Clone, Debug)]
pub(crate) enum Target {
    Path(PathBuf),
    Folder(FolderId),
}

// ------------------------------------------------------------ Phase 2

/// Gemeinsame Werkzeuge der Pool-Threads.
pub(crate) struct Phase2Ctx {
    /// Austauschbar fuer Tests (`Catalog::__set_decoders`).
    decoders: Mutex<Arc<DecoderRegistry>>,
    meta: MetadataRegistry,
    /// Datenordner (Ausweichordner der Begleitdateien).
    data_dir: PathBuf,
    /// Index des Ausweichordners (`sidecar_sync::index_fallback`), neu je
    /// Import bzw. Fortsetzen.
    fallback: Mutex<Arc<HashMap<PathBuf, PathBuf>>>,
    /// Ordnerinhalte fuer den XMP-Eigentuemer (A45), neu je Import bzw.
    /// Fortsetzen; `None` = nicht lesbar.
    dirs: Mutex<HashMap<PathBuf, Option<Arc<Vec<String>>>>>,
    /// Angemeldete eigene Schreibvorgaenge (Bearbeitung waehrend des Imports).
    own: Arc<OwnWrites>,
}

impl Phase2Ctx {
    pub(crate) fn new(data_dir: PathBuf, own: Arc<OwnWrites>) -> Self {
        Self {
            decoders: Mutex::new(Arc::new(DecoderRegistry::with_builtin())),
            meta: MetadataRegistry::with_builtin(),
            data_dir,
            fallback: Mutex::new(Arc::new(HashMap::new())),
            dirs: Mutex::new(HashMap::new()),
            own,
        }
    }

    fn decoders(&self) -> Arc<DecoderRegistry> {
        Arc::clone(&self.decoders.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Testhaken: andere Decoder fuer alle folgenden Phase-2- und
    /// Vorschaubild-Auftraege.
    pub(crate) fn set_decoders(&self, reg: DecoderRegistry) {
        *self.decoders.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(reg);
    }

    /// Ausweichordner neu indizieren (einmal je Import).
    pub(crate) fn refresh_fallback(&self) {
        let index = Arc::new(sidecar_sync::index_fallback(&self.data_dir));
        *self.fallback.lock().unwrap_or_else(PoisonError::into_inner) = index;
        self.dirs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// XMP-Datei des Fotos lesen (A45); `None` = keine.
    fn read_xmp(&self, photo: &Path) -> Option<XmpRead> {
        let mut names = |dir: &Path| {
            if let Some(l) = self
                .dirs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(dir)
            {
                return l.clone();
            }
            let l = xmp::dir_names(dir).ok().map(Arc::new);
            self.dirs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(dir.to_path_buf(), l.clone());
            l
        };
        let path = xmp::locate(photo, &mut names)?;
        xmp::read_file(&path).map(|(r, _)| r)
    }

    /// `len` = Groesse des Fotos (`None`: nicht lesbar, keine Begleitdatei).
    /// Zweiter Wert: eigenes Schreiben (`sidecar_sync::apply_import`).
    fn read_sidecar(&self, photo: &Path, len: Option<u64>) -> (ImportSidecar, bool) {
        let index = self
            .fallback
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match len {
            Some(len) => {
                sidecar_sync::read_for_import(photo, len, &self.data_dir, &index, &self.own)
            }
            None => (ImportSidecar::None, false),
        }
    }
}

/// Metadaten eines Bildes fuer `images`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MetaRow {
    pub id: ImageId,
    pub format: String,
    pub compression: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: Option<u8>,
    pub captured_at: Option<i64>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub focal_len: Option<f32>,
    pub iso: Option<u32>,
    pub f_number: Option<f32>,
    pub exposure_time: Option<String>,
    /// `x.`-Schluessel aus der `MetadataRegistry` (Wert als Text).
    pub plugin: Vec<(String, String)>,
    /// Gelesene Begleitdatei (Task 9).
    pub sidecar: ImportSidecar,
    /// Die Begleitdatei hat Lumen eben selbst geschrieben.
    pub sidecar_own: bool,
    /// Eingebettetes Vorschaubild 400 (Task 10).
    pub thumb: Option<ThumbResult>,
    /// Gelesene XMP-Datei (Task 19).
    pub xmp: Option<XmpRead>,
}

impl MetaRow {
    /// Nur Format, alle Metadaten leer (`unknown`).
    fn leer(id: ImageId, format: &str) -> Self {
        Self {
            id,
            format: format.to_owned(),
            compression: None,
            width: None,
            height: None,
            orientation: None,
            captured_at: None,
            make: None,
            model: None,
            lens: None,
            focal_len: None,
            iso: None,
            f_number: None,
            exposure_time: None,
            plugin: Vec::new(),
            sidecar: ImportSidecar::None,
            sidecar_own: false,
            thumb: None,
            xmp: None,
        }
    }
}

/// Ergebnis eines Bildes aus Phase 2.
#[derive(Clone, Debug)]
pub(crate) enum MetaOutcome {
    Done(Box<MetaRow>),
    /// Nicht lesbar: `meta_state='failed'`, Eintrag in `errors`.
    Failed {
        id: ImageId,
        path: PathBuf,
        format: Option<String>,
        msg: String,
    },
    /// Nicht angefasst (Datei weg, unter Windows gesperrt, Abbruch); bleibt
    /// `pending`, der naechste Abgleich versucht erneut.
    Skipped,
}

/// Formatspalte: `raw:nef` … | `jpeg` | `png` | `tiff`.
pub(crate) fn format_sql(f: SourceFormat) -> String {
    match f {
        SourceFormat::Raw(r) => {
            let n = match r {
                RawFormat::Cr2 => "cr2",
                RawFormat::Cr3 => "cr3",
                RawFormat::Nef => "nef",
                RawFormat::Arw => "arw",
                RawFormat::Dng => "dng",
                RawFormat::Raf => "raf",
                RawFormat::Rw2 => "rw2",
                RawFormat::Orf => "orf",
                RawFormat::Nrw => "nrw",
                RawFormat::Pef => "pef",
                RawFormat::Srw => "srw",
            };
            format!("raw:{n}")
        }
        SourceFormat::Jpeg => "jpeg".to_owned(),
        SourceFormat::Png => "png".to_owned(),
        SourceFormat::Tiff => "tiff".to_owned(),
    }
}

/// Datei weg oder (Windows) von einem anderen Programm gesperrt: ueberspringen.
fn skip_io(e: &std::io::Error) -> bool {
    if e.kind() == std::io::ErrorKind::NotFound {
        return true;
    }
    // ERROR_SHARING_VIOLATION
    cfg!(windows) && e.raw_os_error() == Some(32)
}

fn text(s: String) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// Phase 2 fuer ein Bild (auf einem Pool-Thread, ein OpenMP-Thread).
pub(crate) fn process_item(
    ctx: &Phase2Ctx,
    item: &MetaItem,
    cancel: &Arc<AtomicBool>,
) -> MetaOutcome {
    let cx = TaskCx {
        cancel: Arc::clone(cancel),
        max_threads: Some(1),
    };
    let decoders = ctx.decoders();
    // Groesse/mtime beim Lesen: Signatur des Vorschaubilds (der Writer
    // verwirft es, wenn die Zeile inzwischen anders aussieht) und Laenge fuer
    // die Begleitdatei.
    let stat = std::fs::metadata(&item.path).ok();
    let len = stat.as_ref().map(std::fs::Metadata::len);
    let sig = stat
        .as_ref()
        .map(|m| src_sig_stat(m.len(), crate::walk::mtime_ns(m)));
    let opened = match item.kind {
        VolumeKind::Fixed => RawSource::open(&item.path),
        VolumeKind::Removable | VolumeKind::Network => RawSource::open_read(&item.path),
    };
    let src = match opened {
        Ok(s) => s,
        Err(RawError::Io(e)) if skip_io(&e) => return MetaOutcome::Skipped,
        Err(e) => {
            return MetaOutcome::Failed {
                id: item.id,
                path: item.path.clone(),
                format: None,
                msg: e.to_string(),
            };
        }
    };
    let Some(format) = detect_format(src.head(), &src.ext()) else {
        let mut row = MetaRow::leer(item.id, "unknown");
        (row.sidecar, row.sidecar_own) = ctx.read_sidecar(&item.path, len);
        row.xmp = ctx.read_xmp(&item.path);
        return MetaOutcome::Done(Box::new(row));
    };
    let refined = refine_format(format, &src);
    let raw = matches!(refined, SourceFormat::Raw(_));
    let format = format_sql(refined);
    let m = match read_meta(&src, &decoders, &cx) {
        Ok(m) => m,
        Err(RawError::Cancelled) => return MetaOutcome::Skipped,
        Err(RawError::Io(e)) if skip_io(&e) => return MetaOutcome::Skipped,
        Err(e) => {
            return MetaOutcome::Failed {
                id: item.id,
                path: item.path.clone(),
                format: Some(format),
                msg: e.to_string(),
            };
        }
    };
    let mut plugin = Vec::new();
    // Eingebaute Werte kommen schon aus `read_meta`; nur fremde Leser (heute
    // keine) laufen noch, kein zweites Oeffnen durch LibRaw/EXIF.
    for (k, v) in ctx.meta.read_plugins(&src, &cx) {
        if plugin.len() >= PLUGIN_KEYS_MAX {
            break;
        }
        let v = match v {
            MetaValue::Text(t) => t,
            MetaValue::Int(i) | MetaValue::Time(i) => i.to_string(),
            MetaValue::Real(r) => r.to_string(),
        };
        if v.len() <= PLUGIN_VALUE_MAX {
            plugin.push((k.0, v));
        }
    }
    let thumb =
        sig.and_then(|sig| thumb_from_src(&decoders, item.id, &src, raw, sig, THUMB_EDGE, &cx));
    let (sidecar, sidecar_own) = ctx.read_sidecar(&item.path, len);
    let xmp = ctx.read_xmp(&item.path);
    MetaOutcome::Done(Box::new(MetaRow {
        id: item.id,
        format,
        compression: m.compression.map(|c| c.wire_name().to_owned()),
        width: m.width,
        height: m.height,
        orientation: Some(m.exif_orientation),
        captured_at: m.captured_at,
        make: text(m.make),
        model: text(m.model),
        lens: m.lens.and_then(text),
        focal_len: m.focal_len,
        iso: m.iso,
        f_number: m.f_number,
        exposure_time: m.exposure_time,
        plugin,
        sidecar,
        sidecar_own,
        thumb,
        xmp,
    }))
}

/// Eingebettetes Vorschaubild mit langer Kante hoechstens `edge`: RAW =
/// kleinste eingebettete Vorschau mit langer Kante >= `edge` (sonst die
/// groesste, nie hochskaliert), JPEG/PNG/TIFF = das Bild selbst; beides mit
/// Orientierung, Box-Verkleinerung, JPEG q85. Ein RAW ohne bzw. mit
/// Vorschau unter 400 bekommt einen `decoded`-Auftrag (bei 1600 speichert
/// der Writer dann nichts, Review Task 10). `None` = nichts zu speichern
/// und nichts zu beauftragen.
pub(crate) fn thumb_from_src(
    decoders: &DecoderRegistry,
    id: ImageId,
    src: &RawSource,
    raw: bool,
    sig: [u8; 32],
    edge: u32,
    cx: &TaskCx,
) -> Option<ThumbResult> {
    let nur_auftrag = raw.then_some(ThumbResult {
        id,
        edge,
        src_sig: sig,
        image: None,
        want_decoded: true,
        force: false,
    });
    match thumb_rgba8(src, decoders, edge, cx) {
        Ok(Some(px)) => {
            let (w, h, jpeg) = encode_thumb(&px, edge);
            if jpeg.is_empty() {
                return nur_auftrag;
            }
            Some(ThumbResult {
                id,
                edge,
                src_sig: sig,
                image: Some((w, h, jpeg)),
                want_decoded: raw && px.w.max(px.h) < THUMB_EDGE,
                force: false,
            })
        }
        Err(RawError::Cancelled) => None,
        Ok(None) | Err(_) => nur_auftrag,
    }
}

/// Pool-Auftrag: eingebettetes Vorschaubild `task.edge` einer Datei
/// (Signatur aus `stat`, Lesemodus nach Volume-Art, A43).
pub(crate) fn process_thumb(
    ctx: &Phase2Ctx,
    task: &ThumbTask,
    cancel: &Arc<AtomicBool>,
) -> Option<ThumbResult> {
    let cx = TaskCx {
        cancel: Arc::clone(cancel),
        max_threads: Some(1),
    };
    let m = std::fs::metadata(&task.path).ok()?;
    let sig = src_sig_stat(m.len(), crate::walk::mtime_ns(&m));
    let src = match task.kind {
        VolumeKind::Fixed => RawSource::open(&task.path),
        VolumeKind::Removable | VolumeKind::Network => RawSource::open_read(&task.path),
    }
    .ok()?;
    let format = refine_format(detect_format(src.head(), &src.ext())?, &src);
    let raw = matches!(format, SourceFormat::Raw(_));
    let mut r = thumb_from_src(&ctx.decoders(), task.id, &src, raw, sig, task.edge, &cx)?;
    // Auftrag eines Neu-Erzeugen-Jobs: auch gueltige Eintraege ersetzen.
    r.force = task.job.is_some();
    Some(r)
}

/// „Vorschaubilder neu erzeugen“ (Steuer-Thread): Ziele vom Writer (Bilder
/// mit Bearbeitung beauftragt er selbst als `Developed`), eingebettete
/// 400er im Pool, Fortschritt als `JobKind::Thumbs`.
pub(crate) fn run_rebuild(
    jobs: &Arc<Jobs>,
    job: JobId,
    cancel: &Arc<AtomicBool>,
    scope: ThumbScope,
) {
    crate::prio::lower_current_thread();
    let items = ask(jobs, |reply| CatalogCmd::ThumbTargets { scope, reply }).unwrap_or_default();
    let total = items.len() as u64;
    let mut progress = Progress {
        jobs,
        job,
        kind: JobKind::Thumbs,
        label: "Vorschaubilder neu erzeugen".to_owned(),
        last: None,
    };
    progress.emit(2, 0, total, 0, true);
    let (tx, rx) = channel();
    for it in items {
        jobs.enqueue_thumb(
            ThumbTask {
                id: it.id,
                path: it.path,
                kind: it.kind,
                edge: THUMB_EDGE,
                job: Some((job, Arc::clone(cancel), tx.clone())),
            },
            false,
        );
    }
    drop(tx);
    let mut done = 0u64;
    while done < total && !cancel.load(Ordering::SeqCst) {
        match rx.recv_timeout(BUNDLE_MS) {
            Ok(()) => {
                done += 1;
                progress.emit(2, done, total, 0, done == total);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let summary = JobSummary {
        cancelled: cancel.load(Ordering::SeqCst),
        ..JobSummary::default()
    };
    if summary.cancelled {
        jobs.cancel(job);
    }
    // Alle Ergebnisse vor dem Ende-Ereignis geschrieben.
    let _ = ask(jobs, CatalogCmd::Barrier);
    jobs.finish(job);
    jobs.sink.send(CatalogEvent::JobDone {
        job,
        kind: JobKind::Thumbs,
        summary,
    });
}

// ------------------------------------------------------- Steuer-Thread

/// Antwort des Writers auf `BeginImport`.
#[derive(Clone, Debug)]
pub(crate) struct ImportStart {
    pub import_id: ImportId,
    pub volume: VolumeId,
    pub root_rel: String,
    pub root_folder: FolderId,
    /// Ordner lag schon im Katalog: Neu-Einlesen.
    pub rescan: bool,
}

#[derive(Debug)]
pub(crate) enum BeginError {
    /// Noch keine Volume-Liste: spaeter erneut versuchen.
    NoVolumes,
    Text(String),
}

/// Eine Bildzeile aus Phase 1.
#[derive(Clone, Debug)]
pub(crate) struct NewRow {
    pub folder: FolderId,
    pub name: String,
    pub size: u64,
    pub mtime_ns: i64,
    pub sort_time: i64,
}

/// Antwort auf `ImportRows`.
#[derive(Clone, Debug, Default)]
pub(crate) struct RowsOut {
    pub ids: Vec<ImageId>,
    pub added: u64,
    pub skipped: u64,
}

/// `sort_time` aus mtime: Ortszeit in Sekunden (A8), sonst UTC.
pub(crate) fn sort_time_from_mtime(mtime_ns: i64) -> i64 {
    let secs = mtime_ns.div_euclid(1_000_000_000);
    lumen_raw::local_wall_clock(secs).unwrap_or(secs)
}

/// Fortschritt eines Jobs, gedrosselt.
pub(crate) struct Progress<'a> {
    pub(crate) jobs: &'a Jobs,
    pub(crate) job: JobId,
    pub(crate) kind: JobKind,
    pub(crate) label: String,
    pub(crate) last: Option<Instant>,
}

impl Progress<'_> {
    pub(crate) fn emit(&mut self, phase: u8, done: u64, total: u64, failed: u64, force: bool) {
        if !force && self.last.is_some_and(|t| t.elapsed() < PROGRESS_MS) {
            return;
        }
        self.last = Some(Instant::now());
        self.jobs.sink.send(CatalogEvent::Job(JobProgress {
            job: self.job,
            kind: self.kind,
            label: self.label.clone(),
            phase,
            done,
            total,
            failed,
            cancellable: true,
        }));
    }
}

/// Auftrag an den Writer mit Antwort; `None` = Writer beendet.
pub(crate) fn ask<T>(
    jobs: &Jobs,
    make: impl FnOnce(std::sync::mpsc::SyncSender<T>) -> CatalogCmd,
) -> Option<T> {
    let (tx, rx) = sync_channel(1);
    jobs.writer.send(make(tx)).ok()?;
    rx.recv().ok()
}

fn ordner_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Ein Import- bzw. Neu-Einlesen-Job (Steuer-Thread).
pub(crate) fn run_import(
    jobs: &Arc<Jobs>,
    job: JobId,
    cancel: &Arc<AtomicBool>,
    target: Target,
    kind: JobKind,
) {
    crate::prio::lower_current_thread();
    let mut summary = JobSummary::default();
    let mut kind = kind;
    let fehler = |summary: &mut JobSummary, path: PathBuf, msg: String| {
        summary.failed += 1;
        summary.push_error(path, msg);
    };
    let started = (|| {
        let root = match target {
            Target::Path(p) => p,
            Target::Folder(id) => match ask(jobs, |reply| CatalogCmd::FolderPath { id, reply }) {
                None => return None,
                Some(None) => {
                    fehler(
                        &mut summary,
                        PathBuf::new(),
                        "Der Ordner ist nicht mehr im Katalog.".to_owned(),
                    );
                    return None;
                }
                Some(Some((p, false))) => {
                    fehler(
                        &mut summary,
                        p,
                        "Das Laufwerk ist nicht verbunden.".to_owned(),
                    );
                    return None;
                }
                Some(Some((p, true))) => p,
            },
        };
        let canonical = match std::fs::canonicalize(&root) {
            Ok(p) if p.is_dir() => p,
            Ok(p) => {
                fehler(&mut summary, p, "Das ist kein Ordner.".to_owned());
                return None;
            }
            Err(e) => {
                fehler(&mut summary, root, format!("Ordner nicht lesbar: {e}"));
                return None;
            }
        };
        let end = Instant::now() + VOLUMES_WAIT;
        loop {
            if cancel.load(Ordering::SeqCst) {
                summary.cancelled = true;
                return None;
            }
            let root = canonical.clone();
            match ask(jobs, |reply| CatalogCmd::BeginImport { root, job, reply })? {
                Ok(start) => return Some((canonical, start)),
                Err(BeginError::NoVolumes) if Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(BeginError::NoVolumes) => {
                    fehler(
                        &mut summary,
                        canonical,
                        "Das Laufwerk wurde nicht erkannt.".to_owned(),
                    );
                    return None;
                }
                Err(BeginError::Text(msg)) => {
                    fehler(&mut summary, canonical, msg);
                    return None;
                }
            }
        }
    })();
    let Some((root, start)) = started else {
        jobs.finish(job);
        jobs.sink.send(CatalogEvent::JobDone { job, kind, summary });
        return;
    };
    if start.rescan {
        kind = JobKind::Rescan;
    }
    summary.import_id = Some(start.import_id);
    let name = ordner_name(&root);
    let label = if kind == JobKind::Rescan {
        format!("Neu einlesen „{name}“")
    } else {
        format!("Import „{name}“")
    };
    let mut progress = Progress {
        jobs,
        job,
        kind,
        label,
        last: None,
    };
    let guard = jobs.importing();
    let walked = phase1(jobs, cancel, &root, &start, &mut summary, &mut progress);
    if let Some((seen, unwalked, sidecars)) = walked {
        let _ = ask(jobs, |reply| CatalogCmd::FinishWalk {
            volume: start.volume,
            root_rel: start.root_rel.clone(),
            seen,
            unwalked,
            cancel: Arc::clone(cancel),
            reply,
        });
        let scope = Some((start.volume, start.root_rel.clone()));
        let items = ask(jobs, |reply| CatalogCmd::PendingMeta { scope, reply }).unwrap_or_default();
        jobs.phase2.refresh_fallback();
        phase2(jobs, job, cancel, items, &mut summary, &mut progress);
        if !sidecars.is_empty() && !cancel.load(Ordering::SeqCst) {
            jobs.sidecar(SidecarTask::Orphans(sidecars));
        }
    }
    if cancel.load(Ordering::SeqCst) {
        summary.cancelled = true;
    }
    drop(guard);
    let s = summary.clone();
    let _ = ask(jobs, |reply| CatalogCmd::FinishImport {
        import: start.import_id,
        summary: s,
        reply,
    });
    jobs.finish(job);
    jobs.hooks.import_done(start.import_id, summary.added);
    jobs.sink.send(CatalogEvent::JobDone { job, kind, summary });
    jobs.wake_hash();
}

/// Phase 1. `None` = abgebrochen (Abbruch, Platte voll, Writer weg); sonst
/// gesehene Bild-IDs, Ordner, die nicht gelesen werden konnten, und die
/// gefundenen Begleitdateien.
#[allow(clippy::type_complexity)]
fn phase1(
    jobs: &Jobs,
    cancel: &Arc<AtomicBool>,
    root: &Path,
    start: &ImportStart,
    summary: &mut JobSummary,
    progress: &mut Progress<'_>,
) -> Option<(Vec<ImageId>, Vec<String>, Vec<PathBuf>)> {
    let mut sidecars = Vec::new();
    let mut folders: HashMap<String, FolderId> = HashMap::new();
    folders.insert(start.root_rel.clone(), start.root_folder);
    let mut rows: Vec<NewRow> = Vec::with_capacity(BUNDLE);
    let mut paths: Vec<PathBuf> = Vec::with_capacity(BUNDLE);
    let mut seen = Vec::new();
    let mut unwalked = Vec::new();
    let mut found = 0u64;
    let mut aborted = false;
    progress.emit(1, 0, 0, 0, true);

    // Buendel schreiben; `false` = abbrechen.
    let flush = |rows: &mut Vec<NewRow>,
                 paths: &mut Vec<PathBuf>,
                 summary: &mut JobSummary,
                 seen: &mut Vec<ImageId>|
     -> bool {
        if jobs.hooks.has_import() && !rows.is_empty() {
            let mut keep = paths.clone();
            jobs.hooks.filter_import(&mut keep);
            let keep: HashSet<PathBuf> = keep.into_iter().collect();
            let mut i = 0;
            rows.retain(|_| {
                i += 1;
                keep.contains(&paths[i - 1])
            });
        }
        paths.clear();
        if rows.is_empty() {
            return true;
        }
        let batch = std::mem::take(rows);
        let reply = ask(jobs, |reply| CatalogCmd::ImportRows {
            import: start.import_id,
            rows: batch,
            cancel: Arc::clone(cancel),
            reply,
        });
        match reply {
            Some(Ok(out)) => {
                summary.added += out.added;
                summary.skipped += out.skipped;
                seen.extend(out.ids);
                jobs.wait_hold1(cancel);
                !cancel.load(Ordering::SeqCst)
            }
            Some(Err(msg)) => {
                if !cancel.load(Ordering::SeqCst) {
                    summary.push_error(root.to_path_buf(), msg);
                }
                false
            }
            None => false,
        }
    };

    walk(
        root,
        &start.root_rel,
        &jobs.own_dirs,
        cancel,
        |ev| match ev {
            WalkEvent::Dir { rel, parent_rel } => {
                let Some(&parent) = folders.get(parent_rel) else {
                    return true;
                };
                let reply = ask(jobs, |reply| CatalogCmd::EnsureFolder {
                    volume: start.volume,
                    rel: rel.to_owned(),
                    parent,
                    cancel: Arc::clone(cancel),
                    reply,
                });
                match reply {
                    Some(Ok(id)) => {
                        folders.insert(rel.to_owned(), id);
                        true
                    }
                    Some(Err(msg)) => {
                        if !cancel.load(Ordering::SeqCst) {
                            summary.push_error(root.to_path_buf(), msg);
                        }
                        aborted = true;
                        false
                    }
                    None => {
                        aborted = true;
                        false
                    }
                }
            }
            WalkEvent::File {
                dir_rel,
                name,
                path,
                size,
                mtime_ns,
            } => {
                let Some(&folder) = folders.get(dir_rel) else {
                    return true;
                };
                rows.push(NewRow {
                    folder,
                    name: name.to_owned(),
                    size,
                    mtime_ns,
                    sort_time: sort_time_from_mtime(mtime_ns),
                });
                paths.push(path.to_path_buf());
                found += 1;
                progress.emit(1, found, 0, summary.failed, false);
                if rows.len() >= BUNDLE && !flush(&mut rows, &mut paths, summary, &mut seen) {
                    aborted = true;
                    return false;
                }
                true
            }
            WalkEvent::Sidecar { path } => {
                sidecars.push(path.to_path_buf());
                true
            }
            WalkEvent::NonUtf8 => {
                summary.unsupported_names += 1;
                true
            }
            WalkEvent::Skipped { rel } => {
                unwalked.push(rel);
                true
            }
            WalkEvent::Error { path, dir_rel, msg } => {
                summary.failed += 1;
                summary.push_error(path, msg);
                if let Some(r) = dir_rel {
                    unwalked.push(r);
                }
                true
            }
        },
    );
    if !aborted
        && !cancel.load(Ordering::SeqCst)
        && !flush(&mut rows, &mut paths, summary, &mut seen)
    {
        aborted = true;
    }
    if aborted || cancel.load(Ordering::SeqCst) {
        summary.cancelled = true;
        return None;
    }
    progress.emit(1, found, found, summary.failed, true);
    Some((seen, unwalked, sidecars))
}

/// Phase 2: Bilder in den Pool, Ergebnisse gebuendelt an den Writer.
pub(crate) fn phase2(
    jobs: &Jobs,
    job: JobId,
    cancel: &Arc<AtomicBool>,
    items: Vec<MetaItem>,
    summary: &mut JobSummary,
    progress: &mut Progress<'_>,
) {
    let (tx, rx) = channel();
    let total = jobs.enqueue(job, cancel, items, &tx);
    drop(tx);
    let mut done = 0u64;
    let mut failed = 0u64;
    let mut buffer: Vec<MetaOutcome> = Vec::new();
    let mut first: Option<Instant> = None;
    progress.emit(2, 0, total, 0, true);
    let flush = |buffer: &mut Vec<MetaOutcome>, first: &mut Option<Instant>| {
        if !buffer.is_empty() {
            jobs.note_bundle(buffer.len());
            let _ = jobs
                .writer
                .send(CatalogCmd::StoreMeta(std::mem::take(buffer)));
        }
        *first = None;
    };
    while done < total && !cancel.load(Ordering::SeqCst) {
        // Sichtbares Bild (Vorrang) sofort schreiben, nicht im 50-ms-Buendel
        // (Manuel 2026-12-09, 1A: erster Bildschirm nach dem Start). Die
        // Marke kommt mit dem Ergebnis (`Phase2Result`).
        let mut sofort = false;
        match rx.recv_timeout(BUNDLE_MS) {
            Ok(crate::jobs::Phase2Result { outcome, vorrang }) => {
                done += 1;
                sofort = vorrang;
                match &outcome {
                    MetaOutcome::Done(_) => buffer.push(outcome),
                    MetaOutcome::Failed { path, msg, .. } => {
                        failed += 1;
                        summary.failed += 1;
                        summary.push_error(path.clone(), msg.clone());
                        buffer.push(outcome);
                    }
                    MetaOutcome::Skipped => summary.skipped += 1,
                }
                first.get_or_insert_with(Instant::now);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if sofort || buffer.len() >= BUNDLE || first.is_some_and(|t| t.elapsed() >= BUNDLE_MS) {
            flush(&mut buffer, &mut first);
        }
        progress.emit(2, done, total, failed, done == total);
    }
    flush(&mut buffer, &mut first);
    if cancel.load(Ordering::SeqCst) {
        jobs.cancel(job);
    }
}

/// Phase 2 (und danach Phase 3) fuer alle `pending`-Zeilen eingehaengter
/// Volumes: nach dem Oeffnen und wenn ein Volume eingehaengt wird. Ohne
/// Arbeit kein Job und kein Ereignis.
pub(crate) fn run_resume(jobs: &Arc<Jobs>) {
    crate::prio::lower_current_thread();
    let Some(items) = ask(jobs, |reply| CatalogCmd::PendingMeta { scope: None, reply }) else {
        return;
    };
    if items.is_empty() {
        return;
    }
    let (job, cancel) = jobs.register();
    let guard = jobs.importing();
    let mut summary = JobSummary::default();
    jobs.phase2.refresh_fallback();
    // Kein Import (kein `import_id`, keine Ende-Ansage, kein ImportDone):
    // `Reconcile`, wie die Abgleiche, die es ausloesen (Start, Volume da).
    let mut progress = Progress {
        jobs,
        job,
        kind: JobKind::Reconcile,
        label: "Metadaten lesen".to_owned(),
        last: None,
    };
    phase2(jobs, job, &cancel, items, &mut summary, &mut progress);
    summary.cancelled = cancel.load(Ordering::SeqCst);
    drop(guard);
    // Reihenfolge: alle Buendel vor dem Ende-Ereignis geschrieben.
    let _ = ask(jobs, CatalogCmd::Barrier);
    jobs.finish(job);
    jobs.sink.send(CatalogEvent::JobDone {
        job,
        kind: JobKind::Reconcile,
        summary,
    });
}

// ------------------------------------------------------- SQL (Writer)

/// Teilbaum-Bedingung fuer `folders` (Platzhalter `?v`, `?r`).
pub(crate) const SUBTREE: &str = "volume_id = ?1 AND (?2 = '' OR rel_path = ?2
     OR (length(rel_path) > length(?2) AND substr(rel_path, 1, length(?2) + 1) = ?2 || '/'))";

/// Wurzel-Ordner (`is_root = 1`) desselben Volumes, die `rel` enthalten.
pub(crate) fn covering_root(
    conn: &Connection,
    volume: VolumeId,
    rel: &str,
) -> rusqlite::Result<Option<String>> {
    let mut st =
        conn.prepare_cached("SELECT rel_path FROM folders WHERE volume_id = ?1 AND is_root = 1")?;
    let roots = st.query_map([volume.0], |r| r.get::<_, String>(0))?;
    for r in roots {
        let r = r?;
        if under(rel, &r) {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

/// Ordnerzeile finden oder anlegen; `parent` wird gesetzt (Ordner wandert
/// unter eine neue Wurzel).
pub(crate) fn ensure_folder(
    conn: &Connection,
    volume: VolumeId,
    rel: &str,
    parent: Option<FolderId>,
) -> rusqlite::Result<FolderId> {
    let id = conn
        .prepare_cached(
            "INSERT INTO folders (volume_id, rel_path, parent_id) VALUES (?1, ?2, ?3)
             ON CONFLICT (volume_id, rel_path) DO UPDATE SET parent_id = excluded.parent_id
             RETURNING id",
        )?
        .query_row(params![volume.0, rel, parent.map(|p| p.0)], |r| r.get(0))?;
    Ok(FolderId(id))
}

/// Beginn eines Imports in einer Transaktion: Neu-Einlesen, wenn eine Wurzel
/// den Ordner enthaelt (Kette bis dorthin anlegen), sonst neue Wurzel (alte
/// Wurzeln darunter werden Unterordner, `is_root = 0`); dazu eine Zeile in
/// `imports`.
pub(crate) fn begin_import(
    conn: &Connection,
    volume: VolumeId,
    rel: &str,
    source: &str,
    import_kind: &str,
    now: i64,
) -> rusqlite::Result<ImportStart> {
    let tx = conn.unchecked_transaction()?;
    let (root_folder, rescan) = match covering_root(&tx, volume, rel)? {
        Some(top) => {
            let mut id = ensure_existing(&tx, volume, &top)?;
            let mut cur = top.clone();
            let rest = if top.is_empty() {
                rel
            } else {
                rel.get(top.len() + 1..).unwrap_or("")
            };
            for teil in rest.split('/').filter(|t| !t.is_empty()) {
                if !cur.is_empty() {
                    cur.push('/');
                }
                cur.push_str(teil);
                id = match find_folder(&tx, volume, &cur)? {
                    Some(f) => f,
                    None => ensure_folder(&tx, volume, &cur, Some(id))?,
                };
            }
            (id, true)
        }
        None => {
            let demoted: Vec<String> = tx
                .prepare_cached(&format!(
                    "UPDATE folders SET is_root = 0 WHERE is_root = 1 AND rel_path <> ?2 AND {SUBTREE}
                     RETURNING rel_path"
                ))?
                .query_map(params![volume.0, rel], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let id: i64 = tx
                .prepare_cached(
                    "INSERT INTO folders (volume_id, rel_path, parent_id, is_root) VALUES (?1, ?2, NULL, 1)
                     ON CONFLICT (volume_id, rel_path) DO UPDATE SET is_root = 1, parent_id = NULL
                     RETURNING id",
                )?
                .query_row(params![volume.0, rel], |r| r.get(0))?;
            let root = FolderId(id);
            // Alte Wurzeln sofort einhaengen (Kette von der neuen Wurzel bis
            // dorthin), nicht erst, wenn der Durchlauf sie erreicht: Abbruch,
            // geloeschte, unlesbare oder versteckte Ordner liessen sie sonst
            // ohne Eltern und ohne Wurzel-Marke aus dem Baum fallen.
            for old in demoted {
                link_chain(&tx, volume, rel, root, &old)?;
            }
            (root, false)
        }
    };
    tx.prepare_cached("INSERT INTO imports (kind, source, started_at) VALUES (?3, ?1, ?2)")?
        .execute(params![source, now, import_kind])?;
    let import_id = ImportId(tx.last_insert_rowid());
    tx.commit()?;
    Ok(ImportStart {
        import_id,
        volume,
        root_rel: rel.to_owned(),
        root_folder,
        rescan,
    })
}

/// Haengt den Ordner `target` (unter `top`, `top` hat `top_id`) samt fehlender
/// Zwischenordner unter `top`; vorhandene Zwischenordner bekommen ihren
/// Elternordner gesetzt.
pub(crate) fn link_chain(
    conn: &Connection,
    volume: VolumeId,
    top: &str,
    top_id: FolderId,
    target: &str,
) -> rusqlite::Result<FolderId> {
    let rest = if top.is_empty() {
        target
    } else {
        target.get(top.len() + 1..).unwrap_or("")
    };
    let mut id = top_id;
    let mut cur = top.to_owned();
    for teil in rest.split('/').filter(|t| !t.is_empty()) {
        if !cur.is_empty() {
            cur.push('/');
        }
        cur.push_str(teil);
        id = ensure_folder(conn, volume, &cur, Some(id))?;
    }
    Ok(id)
}

pub(crate) fn find_folder(
    conn: &Connection,
    volume: VolumeId,
    rel: &str,
) -> rusqlite::Result<Option<FolderId>> {
    conn.prepare_cached("SELECT id FROM folders WHERE volume_id = ?1 AND rel_path = ?2")?
        .query_row(params![volume.0, rel], |r| r.get(0))
        .optional()
        .map(|o| o.map(FolderId))
}

fn ensure_existing(conn: &Connection, volume: VolumeId, rel: &str) -> rusqlite::Result<FolderId> {
    match find_folder(conn, volume, rel)? {
        Some(f) => Ok(f),
        None => ensure_folder(conn, volume, rel, None),
    }
}

/// A44, Importer-Seite: `ON CONFLICT DO UPDATE`. `import_id` nur, wenn bisher
/// NULL (beim Kamera-Import, `card`, immer); geaenderte Groesse/mtime setzen
/// Metadaten und Hash zurueck (A28), Bearbeitung bleibt. Liefert ID und das
/// `import_id` danach.
pub(crate) fn upsert_from_importer(
    conn: &Connection,
    row: &NewRow,
    import: ImportId,
    card: bool,
    now: i64,
) -> rusqlite::Result<(ImageId, Option<i64>)> {
    let size = i64::try_from(row.size).unwrap_or(i64::MAX);
    conn.prepare_cached(
        "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
           imported_at, import_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (folder_id, file_name) DO UPDATE SET
           import_id = CASE WHEN ?9 THEN excluded.import_id
                            ELSE coalesce(images.import_id, excluded.import_id) END,
           meta_state = CASE WHEN images.size <> excluded.size OR images.mtime_ns <> excluded.mtime_ns
                             THEN 'pending' ELSE images.meta_state END,
           hash_state = CASE WHEN images.size <> excluded.size OR images.mtime_ns <> excluded.mtime_ns
                             THEN 'pending' ELSE images.hash_state END,
           content_sha256 = CASE WHEN images.size <> excluded.size OR images.mtime_ns <> excluded.mtime_ns
                                 THEN NULL ELSE images.content_sha256 END,
           sort_time = CASE WHEN images.size <> excluded.size OR images.mtime_ns <> excluded.mtime_ns
                            THEN excluded.sort_time ELSE images.sort_time END,
           size = excluded.size,
           mtime_ns = excluded.mtime_ns
         RETURNING id, import_id",
    )?
    .query_row(
        params![
            row.folder.0,
            row.name,
            natural_key(&row.name),
            size,
            row.mtime_ns,
            row.sort_time,
            now,
            import.0,
            card
        ],
        |r| Ok((ImageId(r.get(0)?), r.get(1)?)),
    )
}

/// A44, Watcher-Seite: `ON CONFLICT DO NOTHING`, ohne `import_id`. Liefert
/// die ID der (neuen oder schon vorhandenen) Zeile.
pub(crate) fn insert_from_watcher(
    conn: &Connection,
    row: &NewRow,
    now: i64,
) -> rusqlite::Result<ImageId> {
    let size = i64::try_from(row.size).unwrap_or(i64::MAX);
    conn.prepare_cached(
        "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time, imported_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (folder_id, file_name) DO NOTHING",
    )?
    .execute(params![
        row.folder.0,
        row.name,
        natural_key(&row.name),
        size,
        row.mtime_ns,
        row.sort_time,
        now
    ])?;
    conn.prepare_cached("SELECT id FROM images WHERE folder_id = ?1 AND file_name = ?2")?
        .query_row(params![row.folder.0, row.name], |r| Ok(ImageId(r.get(0)?)))
}

/// Ein Buendel aus Phase 1 in einer Transaktion; zaehlt `imports.added` mit.
pub(crate) fn import_rows(
    conn: &Connection,
    import: ImportId,
    rows: &[NewRow],
    now: i64,
) -> rusqlite::Result<RowsOut> {
    let tx = conn.unchecked_transaction()?;
    let mut out = RowsOut {
        ids: Vec::with_capacity(rows.len()),
        ..RowsOut::default()
    };
    for row in rows {
        let (id, imp) = upsert_from_importer(&tx, row, import, false, now)?;
        if imp == Some(import.0) {
            out.added += 1;
        } else {
            out.skipped += 1;
        }
        out.ids.push(id);
    }
    if out.added > 0 {
        tx.prepare_cached("UPDATE imports SET added = added + ?2 WHERE id = ?1")?
            .execute(params![
                import.0,
                i64::try_from(out.added).unwrap_or(i64::MAX)
            ])?;
    }
    tx.commit()?;
    Ok(out)
}

/// Ende von Phase 1 (eingehaengtes Volume): Bilder im Teilbaum, die der
/// Durchlauf nicht sah, `missing = 1` (nicht in Ordnern, die nicht gelesen
/// werden konnten oder die der Durchlauf absichtlich nicht betritt:
/// versteckt, symbolischer Link); gesehene `missing = 0`. Liefert die
/// geaenderten IDs.
pub(crate) fn finish_walk(
    conn: &Connection,
    volume: VolumeId,
    root_rel: &str,
    seen: &[ImageId],
    unwalked: &[String],
) -> rusqlite::Result<Vec<ImageId>> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS import_seen (id INTEGER PRIMARY KEY); DELETE FROM import_seen;",
    )?;
    {
        let mut st = tx.prepare_cached("INSERT OR IGNORE INTO import_seen (id) VALUES (?1)")?;
        for id in seen {
            st.execute([id.0])?;
        }
    }
    let folders: Vec<(i64, String)> = {
        let mut st =
            tx.prepare_cached(&format!("SELECT id, rel_path FROM folders WHERE {SUBTREE}"))?;
        st.query_map(params![volume.0, root_rel], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    let mut changed = Vec::new();
    for (folder, rel) in folders {
        if unwalked.iter().any(|u| under(&rel, u)) {
            continue;
        }
        let mut st = tx.prepare_cached(
            "UPDATE images SET missing = 1 WHERE folder_id = ?1 AND missing = 0
               AND id NOT IN (SELECT id FROM import_seen) RETURNING id",
        )?;
        for id in st.query_map([folder], |r| r.get(0))? {
            changed.push(ImageId(id?));
        }
    }
    {
        let mut st = tx.prepare_cached(
            "UPDATE images SET missing = 0 WHERE missing = 1
               AND id IN (SELECT id FROM import_seen) RETURNING id",
        )?;
        for id in st.query_map([], |r| r.get(0))? {
            changed.push(ImageId(id?));
        }
    }
    tx.execute_batch("DELETE FROM import_seen;")?;
    tx.commit()?;
    Ok(changed)
}

/// `pending`-Bilder fuer Phase 2 (ohne `missing`), Teilbaum oder alle.
/// `online` filtert Volumes (`None` = alle).
pub(crate) fn pending_meta(
    conn: &Connection,
    scope: Option<&(VolumeId, String)>,
    online: &dyn Fn(VolumeId) -> bool,
) -> rusqlite::Result<Vec<MetaItem>> {
    let sql = format!(
        "SELECT i.id, v.last_mount_path, f.rel_path, i.file_name, v.kind, v.id
         FROM images i JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
         WHERE i.meta_state = 'pending' AND i.missing = 0 {}
         ORDER BY i.id",
        if scope.is_some() {
            "AND f.id IN (SELECT id FROM folders WHERE volume_id = ?1 AND (?2 = '' OR rel_path = ?2
               OR (length(rel_path) > length(?2) AND substr(rel_path, 1, length(?2) + 1) = ?2 || '/')))"
        } else {
            ""
        }
    );
    let mut st = conn.prepare_cached(&sql)?;
    let map = |r: &rusqlite::Row<'_>| {
        let mount: String = r.get(1)?;
        let rel: String = r.get(2)?;
        let name: String = r.get(3)?;
        let kind: String = r.get(4)?;
        let mut path = ordner_pfad(&mount, &rel);
        path.push(name);
        Ok((
            MetaItem {
                id: ImageId(r.get(0)?),
                path,
                kind: VolumeKind::from_sql(&kind).unwrap_or(VolumeKind::Network),
            },
            VolumeId(r.get(5)?),
        ))
    };
    let rows: Vec<(MetaItem, VolumeId)> = match scope {
        Some((v, r)) => st
            .query_map(params![v.0, r], map)?
            .collect::<rusqlite::Result<_>>()?,
        None => st.query_map([], map)?.collect::<rusqlite::Result<_>>()?,
    };
    Ok(rows
        .into_iter()
        .filter(|(_, v)| online(*v))
        .map(|(i, _)| i)
        .collect())
}

/// Ergebnisse aus Phase 2 in einer Transaktion; liefert die geaenderten IDs.
/// Fehlt eine Zeile (Ordner entfernt), wird das Ergebnis verworfen. Bilder,
/// deren Begleitdatei zum Loeschen vorgemerkt ist, kommen nach `locked`
/// (`sidecar_sync::apply`).
pub(crate) fn store_meta(
    conn: &Connection,
    outcomes: &[MetaOutcome],
    now: i64,
    locked: &mut Vec<ImageId>,
) -> rusqlite::Result<Vec<ImageId>> {
    let tx = conn.unchecked_transaction()?;
    let mut changed = Vec::new();
    for o in outcomes {
        match o {
            MetaOutcome::Done(m) => {
                let n = tx
                    .prepare_cached(
                        "UPDATE images SET format = ?2, compression = ?3, width = ?4, height = ?5,
                           orientation = ?6, captured_at = ?7, sort_time = coalesce(?7, sort_time),
                           make = ?8, model = ?9, lens = ?10, focal_len = ?11, iso = ?12,
                           f_number = ?13, exposure_time = ?14, meta_state = 'done'
                         WHERE id = ?1",
                    )?
                    .execute(params![
                        m.id.0,
                        m.format,
                        m.compression,
                        m.width,
                        m.height,
                        m.orientation,
                        m.captured_at,
                        m.make,
                        m.model,
                        m.lens,
                        m.focal_len.map(f64::from),
                        m.iso,
                        m.f_number.map(f64::from),
                        m.exposure_time
                    ])?;
                if n == 0 {
                    continue;
                }
                if !m.plugin.is_empty() {
                    tx.prepare_cached(
                        "DELETE FROM plugin_meta WHERE image_id = ?1 AND plugin_id = ''",
                    )?
                    .execute([m.id.0])?;
                    let mut st = tx.prepare_cached(
                        "INSERT OR REPLACE INTO plugin_meta (image_id, plugin_id, key, value)
                         VALUES (?1, '', ?2, ?3)",
                    )?;
                    for (k, v) in &m.plugin {
                        st.execute(params![m.id.0, k, v])?;
                    }
                }
                sidecar_sync::apply_import(&tx, m.id, &m.sidecar, m.sidecar_own, now, locked)?;
                // XMP beim Import: nur Felder mit Katalog-Standardwert; schon
                // von Lumen geaenderte Bilder: letzte Aenderung gewinnt.
                if let Some(x) = &m.xmp {
                    xmp::apply_import(&tx, m.id, x)?;
                }
                changed.push(m.id);
            }
            MetaOutcome::Failed { id, format, .. } => {
                let n = tx
                    .prepare_cached(
                        "UPDATE images SET meta_state = 'failed', format = coalesce(?2, format)
                         WHERE id = ?1",
                    )?
                    .execute(params![id.0, format])?;
                if n > 0 {
                    changed.push(*id);
                }
            }
            MetaOutcome::Skipped => {}
        }
    }
    tx.commit()?;
    Ok(changed)
}

/// Ende eines Imports: Zaehler und Zeitpunkt.
pub(crate) fn finish_import(
    conn: &Connection,
    import: ImportId,
    s: &JobSummary,
    now: i64,
) -> rusqlite::Result<()> {
    let n = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
    conn.prepare_cached(
        "UPDATE imports SET finished_at = ?2, skipped = ?3, failed = ?4, cancelled = ?5 WHERE id = ?1",
    )?
    .execute(params![import.0, now, n(s.skipped), n(s.failed), s.cancelled])?;
    Ok(())
}

/// Volume und `rel_path` eines Ordners.
pub(crate) fn folder_place(
    conn: &Connection,
    id: FolderId,
) -> rusqlite::Result<Option<(VolumeId, String)>> {
    conn.prepare_cached("SELECT volume_id, rel_path FROM folders WHERE id = ?1")?
        .query_row([id.0], |r| Ok((VolumeId(r.get(0)?), r.get(1)?)))
        .optional()
}

/// Absoluter Pfad eines Ordners (letzter Einhaengepunkt) und sein Volume.
pub(crate) fn folder_path(
    conn: &Connection,
    id: FolderId,
) -> rusqlite::Result<Option<(PathBuf, VolumeId)>> {
    conn.prepare_cached(
        "SELECT v.last_mount_path, f.rel_path, v.id FROM folders f JOIN volumes v ON v.id = f.volume_id
         WHERE f.id = ?1",
    )?
    .query_row([id.0], |r| {
        let mount: String = r.get(0)?;
        let rel: String = r.get(1)?;
        Ok((ordner_pfad(&mount, &rel), VolumeId(r.get(2)?)))
    })
    .optional()
}

/// Ordner samt Teilbaum aus dem Katalog nehmen (Dateien bleiben, O2 = a);
/// liefert die entfernten Bild-IDs.
pub(crate) fn remove_folder(
    conn: &Connection,
    volume: VolumeId,
    rel: &str,
) -> rusqlite::Result<Vec<ImageId>> {
    let tx = conn.unchecked_transaction()?;
    let mut removed = Vec::new();
    {
        let mut st = tx.prepare_cached(&format!(
            "DELETE FROM images WHERE folder_id IN (SELECT id FROM folders WHERE {SUBTREE}) RETURNING id"
        ))?;
        for id in st.query_map(params![volume.0, rel], |r| r.get(0))? {
            removed.push(ImageId(id?));
        }
    }
    tx.prepare_cached(&format!("DELETE FROM folders WHERE {SUBTREE}"))?
        .execute(params![volume.0, rel])?;
    tx.commit()?;
    removed.sort();
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jede RAW-Endung aus `SUPPORTED_EXT` landet als `raw:<endung>` in der
    /// Formatspalte (NRW/PEF/SRW kamen in Review-Runde 1 dazu).
    #[test]
    fn formatspalte_kennt_alle_raw_endungen() {
        use RawFormat::*;
        for (f, n) in [
            (Cr2, "cr2"),
            (Cr3, "cr3"),
            (Nef, "nef"),
            (Nrw, "nrw"),
            (Arw, "arw"),
            (Dng, "dng"),
            (Raf, "raf"),
            (Rw2, "rw2"),
            (Orf, "orf"),
            (Pef, "pef"),
            (Srw, "srw"),
        ] {
            assert_eq!(format_sql(SourceFormat::Raw(f)), format!("raw:{n}"));
        }
    }
}
