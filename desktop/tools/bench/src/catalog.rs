//! `lumen-bench catalog` (Spec N6 „Leistung“, Plan Task 21): Katalog-Gates
//! G1–G10 auf den Bench-Daten von `scripts/catalog-corpus.sh`.
//!
//! Aufruf: `lumen-bench catalog --gate testbox|reference [--quick]
//! [--runs N] [--out catalog-bench.json] [--allow-software]`
//!
//! Daten unter `LUMEN_BENCH_DATA` (Standard `~/work/lumen-bench-data`):
//! `src/` (12 Korpus-Dateien), `tree/2024|2025/JJJJ-MM-TT/` (10 000
//! Hardlinks, die ersten 5 000 = `tree/2024`), `quick/2024/…` (1 000),
//! `card/DCIM/100NIKON/` (80 Kopien, 2 GB). Das Bench legt daraus an:
//! `cat5k/`, `cat10k/` (Katalog + warmer `thumbs.sqlite` aus einem echten
//! Import, wiederverwendet solange `GEN_VERSION` und Schema gleich,
//! `katalog_marke`), `run/` (je Lauf
//! neu, danach geloescht) und `target/` (Kamera-Import, danach geleert).
//!
//! Gemessen:
//! - G1/G1b/G1c/G2/G2b/G3/G3b/G10 in der echten App: Release-Binary `lumen`
//!   neben `lumen-bench` je Phase als Kindprozess mit `LUMEN_DIAG=library`
//!   (fensterlos, `diag_headless.rs`), Werte aus dessen `lumen-diag.json`.
//! - G4: Referenz-Import `tree/` (10 000 Dateien) in einen frischen Katalog,
//!   Aufruf bis Phase 2 beginnt (alle Platzhalter geschrieben), dann Abbruch.
//! - G5: Referenz-Import `tree/2024` (5 000; `--quick`: `quick/2024`, 1 000)
//!   bis `JobDone` (alle eingebetteten 400er geschrieben).
//! - Reihenfolge je Lauf: `SCHRITTE` (G7/G8 zuerst, vor der Importlast von
//!   G4/G5; Manuel 2026-12-07, G8 = A).
//! - G6: Kamera-Import `card/` (per Kartenwurzel wie `LUMEN_CARD_ROOTS`)
//!   nach `target/`, Bytes / (Aufruf `card_import` bis `JobDone`), und
//!   als Anteil an der Vergleichskopie desselben Laufs (dieselben Dateien
//!   je Datei seriell mit SHA-256 auf eigenem Thread, `fsync`, Warten auf
//!   den Hash, `rename` + Verzeichnis-`fsync` wie Lumen, nach `target/`,
//!   direkt davor und direkt danach, Mittel beider; Manuel 2026-12-07/08,
//!   G6 = A, dritte Runde).
//! - G7/G8: synthetischer Katalog (10 000 Zeilen, fester Seed, A67), 4
//!   Sortierungen × 6 Filter × 10 Abfragen bzw. 20 × Bewertung von 500
//!   Bildern, je Aufruf bis Ergebnis-Ereignis.
//! - G9/G9e/G9b: auf dem Proxy der Z6III-Datei, waehrend `ThumbRenderer`
//!   (gleiches Geraet, Interaktions-Pause aus) eine Warteschlange von 50
//!   Auftraegen abarbeitet, die 120 s lang voll bleibt (jeder fertige oder
//!   abgelehnte Auftrag wird ersetzt; gerendert/abgelehnt getrennt gezaehlt,
//!   Review Task 21): G9 = Frame-Set von `core_p95` (GPU-Zeitstempel), G9e = `FRAME_EDIT`
//!   (GPU-Zeitstempel), G9b = Wandzeit Submit bis fertig der
//!   `FRAME_EDIT`-Serie (Manuel 2026-12-07, G9 = C).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lumen_catalog::db::MIGRATIONS;
use lumen_catalog::query::{LibraryQuery, Source};
use lumen_catalog::thumbs::GEN_VERSION;
use lumen_catalog::volumes::SystemVolumes;
use lumen_catalog::{
    CardImportPlan, CardScanResult, Catalog, CatalogEvent, CatalogPaths, FolderId, ImageId, JobId,
};
use lumen_core::library::filter::{ColorLabelFilter, FlagFilter, ImageSort, LibraryFilter};
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::util::natural::natural_key;
use lumen_gpu::sched::SystemSchedClock;
use lumen_gpu::{
    DevelopParams, Developer, Gpu, GpuScheduler, GpuTimer, SourceTexture, ThumbJob, ThumbOutput,
    ThumbRenderer, frame_sets, output_size,
};
use lumen_raw::{DecoderRegistry, Rgb16Image};
use serde_json::{Value, json};

use crate::gate::{
    CatalogLimits, CatalogResult, GateProfile, GateReport, IMPORT_THUMBS_FULL, IMPORT_THUMBS_QUICK,
    catalog_entries, check_catalog,
};
use crate::measure::{self, percentile, round2};

pub const USAGE: &str = "Aufruf: lumen-bench catalog --gate reference|testbox [--quick] [--runs N] [--out catalog-bench.json] [--allow-software]";

/// Bench-Daten (`catalog-corpus.sh` liest dieselbe Variable).
pub const ENV_BENCH_DATA: &str = "LUMEN_BENCH_DATA";
/// Nur diese Schritte messen (Namen aus `SCHRITTE`; leer = alle).
pub const ENV_STEPS: &str = "LUMEN_BENCH_CATALOG_STEPS";
/// Messschritte je Lauf in dieser Reihenfolge. G7/G8 zuerst: nach der
/// Importlast von G4/G5 (~1 GB Schreiben) haengt die testbox-SSD die
/// Katalog-Commits auf (G8 167/271 ms statt 15-20 ms; Manuel 2026-12-07,
/// G8 = A). G6 nach G7/G8 (Ruling (Task 21) 5).
const SCHRITTE: [&str; 6] = ["g78", "g4", "g5", "g6", "g9", "app"];
/// Fehlertext eines abgewaehlten Schritts.
const AUS: &str = "Schritt abgewaehlt (LUMEN_BENCH_CATALOG_STEPS)";
/// Datei fuer G9 (dieselbe wie das bestehende Gate) und der Kamera-Import.
const G9_FILE: &str = "Nikon_Z6III_lossless.NEF";
/// Laenge der Warteschlange des Hintergrund-Renderers waehrend G9.
const G9_JOBS: usize = 50;
/// Diagnose-Frames ohne Hintergrund (je Satz) und Aufwaerm-Frames.
const G9_ALONE_FRAMES: usize = 300;
const G9_WARMUP: usize = 5;
/// Frame-Takt unter Last (60 Hz).
const G9_FRAME: Duration = Duration::from_micros(16_667);
/// Dauer jeder Serie unter Last (Review Task 21: Warteschlange die ganze
/// Serie voll, statt bis 50 Auftraege fertig sind; frueher endeten die
/// Serien nach 121-123 s).
const G9_LOAD: Duration = Duration::from_secs(120);
/// Abfragen je Kombination (G7) und Stapel (G8).
const QUERY_REPS: usize = 10;
const META_REPS: usize = 20;
const META_BATCH: usize = 500;
const SYNTH_IMAGES: usize = 10_000;
/// Zeitlimits je Warten.
const EVENT_TIMEOUT: Duration = Duration::from_secs(60);
const IMPORT_TIMEOUT: Duration = Duration::from_secs(1_800);
const HASH_TIMEOUT: Duration = Duration::from_secs(3_600);
const CHILD_TIMEOUT: Duration = Duration::from_secs(900);

/// Argumente von `lumen-bench catalog`.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogArgs {
    pub gate: GateProfile,
    pub quick: bool,
    pub runs: usize,
    pub out: String,
    pub allow_software: bool,
}

pub fn parse_catalog_args(args: impl Iterator<Item = String>) -> Result<CatalogArgs, String> {
    let mut gate = None;
    let mut a = CatalogArgs {
        gate: GateProfile::Testbox,
        quick: false,
        runs: 1,
        out: "catalog-bench.json".to_string(),
        allow_software: false,
    };
    let mut it = args;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--gate" => {
                let p = it
                    .next()
                    .ok_or("--gate braucht ein Profil (reference, testbox)")?;
                gate = Some(GateProfile::parse(&p)?);
            }
            "--quick" => a.quick = true,
            "--allow-software" => a.allow_software = true,
            "--runs" => {
                a.runs = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("--runs braucht eine Zahl > 0")?;
            }
            "--out" => a.out = it.next().ok_or("--out braucht einen Pfad")?,
            s => return Err(format!("unbekanntes Argument {s}")),
        }
    }
    a.gate = gate.ok_or("catalog braucht --gate reference|testbox")?;
    Ok(a)
}

/// `LUMEN_BENCH_DATA`, sonst `~/work/lumen-bench-data`.
pub fn bench_data_dir() -> Result<PathBuf, String> {
    if let Some(v) = std::env::var_os(ENV_BENCH_DATA).filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(v));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or("weder LUMEN_BENCH_DATA noch HOME gesetzt")?;
    Ok(PathBuf::from(home).join("work").join("lumen-bench-data"))
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1_000.0
}

fn p95(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| percentile(v, 95.0))
}

// ------------------------------------------------------------ Katalog-Helfer

/// Katalog-Handle mit Weckkanal: wartet auf Ereignisse statt zu pollen.
struct Kat {
    cat: Option<Catalog>,
    wake: Receiver<()>,
    rest: Vec<CatalogEvent>,
}

impl Kat {
    fn open(paths: CatalogPaths, card_roots: Option<Vec<PathBuf>>) -> Result<Kat, String> {
        let (tx, wake) = channel();
        let tx = std::sync::Mutex::new(tx);
        let notify: lumen_catalog::Notify = Arc::new(move || {
            let _ = tx.lock().map(|t| t.send(()));
        });
        let cat = match card_roots {
            Some(r) => Catalog::__with_card_roots(paths, notify, Box::new(SystemVolumes::new()), r),
            None => Catalog::open(paths, notify),
        };
        let mut k = Kat {
            cat: Some(cat),
            wake,
            rest: Vec::new(),
        };
        k.wait(EVENT_TIMEOUT, |e| match e {
            CatalogEvent::Opened(_) => Some(Ok(())),
            CatalogEvent::OpenFailed(err) => Some(Err(format!("Katalog: {err:?}"))),
            _ => None,
        })??;
        Ok(k)
    }

    fn cat(&self) -> &Catalog {
        self.cat.as_ref().expect("Katalog offen")
    }

    /// Wartet auf das erste passende Ereignis (auch aus dem Rueckstand).
    fn wait<T>(
        &mut self,
        timeout: Duration,
        mut f: impl FnMut(&CatalogEvent) -> Option<T>,
    ) -> Result<T, String> {
        if let Some(i) = self.rest.iter().position(|e| f(e).is_some()) {
            let e = self.rest.remove(i);
            return f(&e).ok_or_else(|| "Ereignis verschwand".to_string());
        }
        let bis = Instant::now() + timeout;
        loop {
            let mut gefunden = None;
            for e in self.cat().poll() {
                if gefunden.is_none()
                    && let Some(t) = f(&e)
                {
                    gefunden = Some(t);
                    continue;
                }
                if self.rest.len() < 10_000 {
                    self.rest.push(e);
                }
            }
            if let Some(t) = gefunden {
                return Ok(t);
            }
            let jetzt = Instant::now();
            if jetzt >= bis {
                return Err(format!("Ereignis kam nicht in {timeout:?}"));
            }
            let _ = self
                .wake
                .recv_timeout((bis - jetzt).min(Duration::from_millis(50)));
        }
    }

    /// Wartet auf `JobDone` dieses Jobs.
    fn job_done(
        &mut self,
        job: JobId,
        timeout: Duration,
    ) -> Result<lumen_catalog::JobSummary, String> {
        self.wait(timeout, |e| match e {
            CatalogEvent::JobDone {
                job: j, summary, ..
            } if *j == job => Some(summary.clone()),
            _ => None,
        })
    }

    fn close(mut self) {
        if let Some(c) = self.cat.take() {
            c.shutdown();
        }
    }
}

fn paths_in(dir: &Path) -> CatalogPaths {
    CatalogPaths {
        data_dir: dir.join("data"),
        cache_dir: dir.join("cache"),
    }
}

fn frisch(dir: &Path) -> Result<(), String> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Offene Hashes zaehlen (eigene Verbindung, WAL).
fn offene_hashes(paths: &CatalogPaths) -> Result<i64, String> {
    let c = rusqlite::Connection::open(paths.catalog()).map_err(|e| e.to_string())?;
    c.busy_timeout(Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    c.query_row(
        "SELECT count(*) FROM images WHERE hash_state = 'pending'",
        [],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

/// Marke der warmen Kataloge: Vorschaubild-Generation und Fingerabdruck
/// aller Migrationen. Eine vor der Auslieferung geaenderte Migration (N7:
/// `002_presets.sql` im Abschluss-Review) hebt `user_version` nicht an; ein
/// alter Katalog bliebe sonst mit veraltetem Schema stehen (ci.sh
/// 2026-12-17: „no such table: removed_pending_deletes“ in jeder
/// App-Phase). FNV-1a 64, stabil ueber Rust-Versionen (anders als
/// `DefaultHasher`).
fn katalog_marke(gen_version: u32, migrations: &[(u32, &str)]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (version, sql) in migrations {
        for b in version.to_le_bytes().iter().chain(sql.as_bytes()) {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{gen_version} schema {h:016x}")
}

/// Katalog mit warmem Cache aus einem echten Import von `roots` (G1, G1b,
/// G2, G3b); wiederverwendet, solange `gen_version` = `katalog_marke`
/// (Vorschaubild-Generation und Schema). Wartet auch die Hashes ab, damit
/// der Start keinen Hash-Job mehr hat.
fn ensure_catalog(dir: &Path, roots: &[PathBuf]) -> Result<Value, String> {
    let marke = dir.join("gen_version");
    let soll = katalog_marke(GEN_VERSION, MIGRATIONS);
    if std::fs::read_to_string(&marke).is_ok_and(|v| v.trim() == soll)
        && paths_in(dir).catalog().exists()
    {
        return Ok(json!({ "dir": dir, "reused": true }));
    }
    eprintln!("[catalog] lege {} an (einmalig)", dir.display());
    frisch(dir)?;
    let paths = paths_in(dir);
    let t = Instant::now();
    let mut k = Kat::open(paths.clone(), None)?;
    for root in roots {
        let job = k.cat().import_folder(root.clone());
        let s = k.job_done(job, IMPORT_TIMEOUT)?;
        if s.failed > 0 || s.cancelled {
            return Err(format!("Import {}: {s:?}", root.display()));
        }
    }
    let import_s = t.elapsed().as_secs_f64();
    let bis = Instant::now() + HASH_TIMEOUT;
    loop {
        let offen = offene_hashes(&paths)?;
        if offen == 0 {
            break;
        }
        if Instant::now() >= bis {
            return Err(format!("{offen} Hashes nach {HASH_TIMEOUT:?} offen"));
        }
        let _ = k.wait(Duration::from_secs(2), |_| None::<()>);
        k.rest.clear();
    }
    k.close();
    std::fs::write(&marke, &soll).map_err(|e| e.to_string())?;
    Ok(
        json!({ "dir": dir, "reused": false, "import_s": round2(import_s), "with_hashes_s": round2(t.elapsed().as_secs_f64()) }),
    )
}

// ------------------------------------------------------------ G4, G5, G6

/// G4: Referenz-Import von `tree` (10 000) bis Phase 2 beginnt.
fn measure_g4(run: &Path, tree: &Path) -> Result<(f64, Value), String> {
    let dir = run.join("g4");
    frisch(&dir)?;
    let mut k = Kat::open(paths_in(&dir), None)?;
    let t = Instant::now();
    let job = k.cat().import_folder(tree.to_path_buf());
    let (ms_bis, total) = k.wait(IMPORT_TIMEOUT, |e| match e {
        CatalogEvent::Job(p) if p.job == job && p.phase >= 2 => Some((ms(t), p.total)),
        CatalogEvent::JobDone { job: j, .. } if *j == job => Some((ms(t), 0)),
        _ => None,
    })?;
    k.cat().cancel(job);
    let _ = k.job_done(job, IMPORT_TIMEOUT);
    k.close();
    Ok((
        ms_bis,
        json!({ "files": total, "import_placeholders_ms": round2(ms_bis) }),
    ))
}

/// G5: Referenz-Import von `root` bis `JobDone` (alle eingebetteten 400er).
fn measure_g5(run: &Path, root: &Path) -> Result<(f64, Value), String> {
    let dir = run.join("g5");
    frisch(&dir)?;
    let mut k = Kat::open(paths_in(&dir), None)?;
    let t = Instant::now();
    let job = k.cat().import_folder(root.to_path_buf());
    let s = k.job_done(job, IMPORT_TIMEOUT)?;
    let secs = t.elapsed().as_secs_f64();
    k.close();
    if s.cancelled || s.added == 0 {
        return Err(format!("Import {}: {s:?}", root.display()));
    }
    Ok((
        secs,
        json!({ "added": s.added, "failed": s.failed, "import_thumbs_s": round2(secs) }),
    ))
}

/// Alle Daten auf die Platte (`sync`), vor jeder G6-Zeitmessung, damit
/// keine Messung den Rueckschreib-Puffer einer anderen bezahlt.
fn sync_alles() -> Result<(), String> {
    let s = Command::new("sync")
        .status()
        .map_err(|e| format!("sync: {e}"))?;
    if !s.success() {
        return Err(format!("sync: {s}"));
    }
    Ok(())
}

/// Puffer der Vergleichskopie (wie `COPY_BUF` der Kamera-Kopie).
const VERGLEICH_BUF: usize = 4 << 20;

/// Dateien unter `dir` rekursiv, nach Pfad sortiert.
fn dateien_rekursiv(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|e| {
            e.map(|e| e.path())
                .map_err(|e| format!("{}: {e}", dir.display()))
        })
        .collect::<Result<_, _>>()?;
    v.sort();
    for p in v {
        if p.is_dir() {
            dateien_rekursiv(&p, out)?;
        } else {
            out.push(p);
        }
    }
    Ok(())
}

/// Ergebnis von `kopiere_dauerhaft`.
struct Vergleich {
    /// Kopierte Bytes.
    bytes: u64,
    /// SHA-256 je Datei in Pfadreihenfolge.
    sha256: Vec<[u8; 32]>,
}

/// Nachricht an den Hash-Thread der Vergleichskopie (wie `HashMsg` der
/// Kamera-Kopie).
enum VergleichHash {
    Data(std::sync::Arc<Vec<u8>>),
    /// Datei fertig: Hash zurueck, danach neu.
    Finish(std::sync::mpsc::SyncSender<[u8; 32]>),
}

/// Liest bis `buf` voll oder Dateiende (wie `card_import::read_full`).
fn lies_voll(r: &mut impl std::io::Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Vergleichskopie mit derselben Arbeit je Datei wie die Kamera-Kopie
/// (A26, `card_import::copy_to_temp`): je Datei seriell lesen (Puffer
/// `VERGLEICH_BUF`) + schreiben in eine Zwischendatei, jeder Puffer geht
/// zugleich an einen eigenen Hash-Thread (`lumen_raw::hash::StreamHasher`,
/// Kanal 4 wie `lumen-card-hash`), `fsync`, auf den Hash der Datei warten,
/// `rename` auf den Endnamen, Verzeichnis-`fsync`, erst dann die naechste
/// Datei (Manuel 2026-12-08, G6 = A, dritte Runde). Alle Dateien unter `src`
/// landen flach in `ziel`.
fn kopiere_dauerhaft(src: &Path, ziel: &Path) -> Result<Vergleich, String> {
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::mpsc::sync_channel;
    std::fs::create_dir_all(ziel).map_err(|e| format!("{}: {e}", ziel.display()))?;
    let mut dateien = Vec::new();
    dateien_rekursiv(src, &mut dateien)?;
    let (tx, rx) = sync_channel::<VergleichHash>(4);
    let hasher = std::thread::Builder::new()
        .name("bench-vergleich-hash".to_owned())
        .spawn(move || {
            let mut h = lumen_raw::hash::StreamHasher::new();
            while let Ok(m) = rx.recv() {
                match m {
                    VergleichHash::Data(b) => h.update(&b),
                    VergleichHash::Finish(antwort) => {
                        let fertig = std::mem::take(&mut h);
                        let _ = antwort.send(fertig.finish());
                    }
                }
            }
        })
        .map_err(|e| format!("Hash-Thread: {e}"))?;
    let tot = || "Hash-Thread beendet".to_owned();
    let mut summe = 0u64;
    let mut hashes = Vec::with_capacity(dateien.len());
    for q in dateien {
        let name = q
            .file_name()
            .ok_or_else(|| format!("{}: kein Dateiname", q.display()))?
            .to_string_lossy()
            .into_owned();
        let tmp = ziel.join(format!(".vergleich-{name}"));
        let fehler = |e: std::io::Error| format!("{}: {e}", q.display());
        let mut f = std::fs::File::open(&q).map_err(fehler)?;
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        loop {
            let mut buf = vec![0u8; VERGLEICH_BUF];
            let n = lies_voll(&mut f, &mut buf).map_err(fehler)?;
            if n == 0 {
                break;
            }
            buf.truncate(n);
            let buf = Arc::new(buf);
            tx.send(VergleichHash::Data(Arc::clone(&buf)))
                .map_err(|_| tot())?;
            out.write_all(&buf)
                .map_err(|e| format!("{}: {e}", tmp.display()))?;
            summe += n as u64;
        }
        out.sync_all()
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        drop(out);
        drop(f);
        let (atx, arx) = sync_channel(1);
        tx.send(VergleichHash::Finish(atx)).map_err(|_| tot())?;
        hashes.push(arx.recv().map_err(|_| tot())?);
        std::fs::rename(&tmp, ziel.join(&name)).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::File::open(ziel)
            .and_then(|d| d.sync_all())
            .map_err(|e| format!("{}: {e}", ziel.display()))?;
    }
    drop(tx);
    hasher.join().map_err(|_| tot())?;
    Ok(Vergleich {
        bytes: summe,
        sha256: hashes,
    })
}

/// Vergleichskopie fuer G6 (Manuel 2026-12-07/08, G6 = A, zweite und dritte
/// Runde): `card/DCIM` je Datei dauerhaft und mit SHA-256 nach `<target>/vergleich`
/// (`kopiere_dauerhaft`), MB/s ueber dieselben Bytes wie der Kamera-Import;
/// danach geleert.
fn vergleichskopie(card: &Path, target: &Path, bytes: u64, files: usize) -> Result<f64, String> {
    frisch(target)?;
    sync_alles()?;
    let t = Instant::now();
    let v = kopiere_dauerhaft(&card.join("DCIM"), &target.join("vergleich"))?;
    let secs = t.elapsed().as_secs_f64();
    frisch(target)?;
    if v.bytes != bytes || v.sha256.len() != files {
        return Err(format!(
            "Vergleichskopie: {} Bytes / {} Hashes, Kamera-Import {bytes} Bytes / {files} Dateien",
            v.bytes,
            v.sha256.len()
        ));
    }
    Ok(bytes as f64 / 1e6 / secs)
}

/// G6 relativ: Lumen in Prozent des Mittels der Vergleichskopien davor und
/// danach.
fn anteil_an_vergleich(lumen: f64, davor: f64, danach: f64) -> f64 {
    100.0 * lumen / ((davor + danach) / 2.0)
}

/// G6: Kamera-Import der ganzen Karte nach `target`, eingerahmt von zwei
/// Vergleichskopien. Rueckgabe (MB/s Lumen, Prozent der Vergleichskopie,
/// MB/s Vergleichskopie = Mittel davor/danach, Details).
fn measure_g6(run: &Path, card: &Path, target: &Path) -> Result<(f64, f64, f64, Value), String> {
    let dir = run.join("g6");
    frisch(&dir)?;
    frisch(target)?;
    let mut k = Kat::open(paths_in(&dir), Some(vec![card.to_path_buf()]))?;
    let info = k.wait(EVENT_TIMEOUT, |e| match e {
        CatalogEvent::CardDetected(c) => Some(c.clone()),
        _ => None,
    })?;
    let scan = k.cat().card_scan(info.id.clone(), target.to_path_buf());
    let res: CardScanResult = k.wait(EVENT_TIMEOUT, |e| match e {
        CatalogEvent::CardScan { job, result } if *job == scan => Some((**result).clone()),
        _ => None,
    })?;
    let dates = res.groups.iter().map(|g| g.date).collect();
    let bytes: u64 = res.groups.iter().map(|g| g.bytes).sum();
    let files: usize = res.groups.iter().map(|g| g.files.len()).sum();
    let davor = vergleichskopie(card, target, bytes, files)?;
    sync_alles()?;
    let t = Instant::now();
    let job = k.cat().card_import(CardImportPlan {
        card: info.id,
        target_root: target.to_path_buf(),
        dates,
    });
    let s = k.job_done(job, IMPORT_TIMEOUT)?;
    let secs = t.elapsed().as_secs_f64();
    k.close();
    frisch(target)?;
    if s.cancelled || s.failed > 0 || s.added as usize != files {
        return Err(format!("Kamera-Import: {s:?}"));
    }
    let mb_s = bytes as f64 / 1e6 / secs;
    let danach = vergleichskopie(card, target, bytes, files)?;
    let pct = anteil_an_vergleich(mb_s, davor, danach);
    Ok((
        mb_s,
        pct,
        (davor + danach) / 2.0,
        json!({
            "files": files,
            "bytes": bytes,
            "seconds": round2(secs),
            "card_copy_mb_s": round2(mb_s),
            "baseline_before_mb_s": round2(davor),
            "baseline_after_mb_s": round2(danach),
            "card_copy_pct_of_baseline": round2(pct),
        }),
    ))
}

// ------------------------------------------------------------ G7, G8

/// xorshift64*, fester Seed (wie der Spike).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Synthetischer Katalog (A67): 50 Ordner unter `2024`/`2025`/`2026`,
/// `captured_at` ueber 3 Jahre, Bewertung 60 % 0 / 10 / 10 / 10 / 7 / 3 %,
/// Markierung 5 % abgelehnt / 10 % gewaehlt, 20 % Farblabel, Namen
/// `DSC_`/`dsc_` mit Luecken. Gefuellt direkt per SQL (der Writer hat keinen
/// Masseneinfueg-Auftrag), dann ueber den Katalog geoeffnet.
fn fill_synthetic(paths: &CatalogPaths) -> Result<FolderId, String> {
    let e = |e: rusqlite::Error| e.to_string();
    let mut c = rusqlite::Connection::open(paths.catalog()).map_err(e)?;
    c.busy_timeout(Duration::from_secs(5)).map_err(e)?;
    let tx = c.transaction().map_err(e)?;
    tx.execute(
        "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
         VALUES ('fixed', 'path:/lumen-bench-synthetisch', '/lumen-bench-synthetisch', 0)",
        [],
    )
    .map_err(e)?;
    let v = tx.last_insert_rowid();
    let mut jahr_ordner = Vec::new();
    for jahr in ["2024", "2025", "2026"] {
        tx.execute(
            "INSERT INTO folders (volume_id, rel_path, is_root) VALUES (?1, ?2, 1)",
            rusqlite::params![v, jahr],
        )
        .map_err(e)?;
        jahr_ordner.push(tx.last_insert_rowid());
    }
    let mut ordner = Vec::new();
    for i in 0..50 {
        let j = i % 3;
        let rel = format!("{}/{}-{i:02}", 2024 + j, 2024 + j);
        tx.execute(
            "INSERT INTO folders (volume_id, rel_path, parent_id) VALUES (?1, ?2, ?3)",
            rusqlite::params![v, rel, jahr_ordner[i % 3]],
        )
        .map_err(e)?;
        ordner.push(tx.last_insert_rowid());
    }
    let mut rng = Rng(0x4C55_4D4E);
    let start = 1_704_067_200i64; // 2024-01-01
    let drei_jahre = 3 * 365 * 86_400;
    {
        let mut st = tx
            .prepare(
                "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, captured_at,
                   sort_time, meta_state, hash_state, rating, color_label, flag, imported_at)
                 VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5, 'done', 'done', ?6, ?7, ?8, 0)",
            )
            .map_err(e)?;
        let mut nr = 0u64;
        for i in 0..SYNTH_IMAGES {
            nr += 1 + rng.below(3);
            let name = if rng.below(4) == 0 {
                format!("dsc_{nr:04}.nef")
            } else {
                format!("DSC_{nr:04}.NEF")
            };
            let t = start + rng.below(drei_jahre) as i64;
            let rating = match rng.below(100) {
                0..60 => 0,
                60..70 => 1,
                70..80 => 2,
                80..90 => 3,
                90..97 => 4,
                _ => 5,
            };
            let label = match rng.below(100) {
                0..4 => Some("red"),
                4..8 => Some("yellow"),
                8..12 => Some("green"),
                12..16 => Some("blue"),
                16..20 => Some("purple"),
                _ => None,
            };
            let flag = match rng.below(100) {
                0..5 => "reject",
                5..15 => "pick",
                _ => "none",
            };
            st.execute(rusqlite::params![
                ordner[i % ordner.len()],
                name,
                natural_key(&name),
                20_000_000 + rng.below(10_000_000) as i64,
                t,
                rating,
                label,
                flag
            ])
            .map_err(e)?;
        }
    }
    tx.commit().map_err(e)?;
    Ok(FolderId(jahr_ordner[0]))
}

/// `Dirty` + `Writeback` aus `/proc/meminfo` in kB (Diagnose G8: noch nicht
/// zurueckgeschriebene Seiten bremsen die Commits; nur Linux).
fn dirty_writeback_kb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let wert = |k: &str| {
        text.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
    };
    Some(wert("Dirty:")? + wert("Writeback:")?)
}

/// Die 6 Filterkombinationen von G7 (wie der Spike).
fn g7_filters(jahr_2024: FolderId) -> Vec<(&'static str, Source, LibraryFilter)> {
    let f = |min_rating, color_labels: Vec<ColorLabelFilter>, flag| LibraryFilter {
        min_rating,
        color_labels,
        flag,
        sort: ImageSort::default(),
        sharpness: Default::default(),
    };
    vec![
        ("alle", Source::All, f(0, vec![], FlagFilter::All)),
        ("ab3", Source::All, f(3, vec![], FlagFilter::All)),
        (
            "rot_ohne",
            Source::All,
            f(
                0,
                vec![ColorLabelFilter::Red, ColorLabelFilter::None],
                FlagFilter::All,
            ),
        ),
        ("pick", Source::All, f(0, vec![], FlagFilter::Pick)),
        ("ab1_ohne_flag", Source::All, f(1, vec![], FlagFilter::None)),
        (
            "ordner_2024_ab1_3farben",
            Source::Folder {
                id: jahr_2024,
                recursive: true,
            },
            f(
                1,
                vec![
                    ColorLabelFilter::Red,
                    ColorLabelFilter::Green,
                    ColorLabelFilter::Blue,
                ],
                FlagFilter::All,
            ),
        ),
    ]
}

/// G7 und G8 auf dem synthetischen Katalog.
fn measure_g7_g8(run: &Path) -> Result<(f64, f64, Value), String> {
    let dir = run.join("synth");
    frisch(&dir)?;
    let paths = paths_in(&dir);
    Kat::open(paths.clone(), None)?.close();
    let jahr_2024 = fill_synthetic(&paths)?;
    let dirty_before = dirty_writeback_kb();
    let mut k = Kat::open(paths, None)?;
    let mut generation = 1u64;
    let mut zeiten = Vec::new();
    let mut je_kombi = serde_json::Map::new();
    for sort in ImageSort::ALL {
        for (name, source, filter) in g7_filters(jahr_2024) {
            let mut kombi = Vec::new();
            for _ in 0..QUERY_REPS {
                generation += 1;
                let q = LibraryQuery {
                    source,
                    filter: LibraryFilter {
                        sort,
                        ..filter.clone()
                    },
                    sticky: Vec::new(),
                };
                let t = Instant::now();
                k.cat().query(q, generation);
                let g = generation;
                let n = k.wait(EVENT_TIMEOUT, |e| match e {
                    CatalogEvent::QueryDone(r) if r.generation == g => Some(Ok(r.ids.len())),
                    CatalogEvent::QueryFailed { generation, msg } if *generation == g => {
                        Some(Err(msg.clone()))
                    }
                    _ => None,
                })??;
                kombi.push(ms(t));
                if n == 0 {
                    return Err(format!("Abfrage {sort:?}/{name} ohne Treffer"));
                }
            }
            je_kombi.insert(
                format!("{sort:?}/{name}"),
                json!(round2(measure::median(&kombi))),
            );
            zeiten.extend(kombi);
        }
    }
    let ids: Vec<ImageId> = (1..=META_BATCH as i64).map(ImageId).collect();
    let mut meta = Vec::new();
    for i in 0..META_REPS {
        let req = 1_000 + i as u64;
        let patch = ImageMetaPatch {
            rating: Some((i % 5) as u8 + 1),
            ..ImageMetaPatch::default()
        };
        let t = Instant::now();
        k.cat().set_meta(ids.clone(), patch, req);
        k.wait(EVENT_TIMEOUT, |e| match e {
            CatalogEvent::MetaDone { req: r, result } if *r == req => Some(result.clone()),
            _ => None,
        })?
        .map_err(|e| format!("Stapel-Bewertung: {e}"))?;
        meta.push(ms(t));
    }
    k.close();
    let q95 = p95(&zeiten).ok_or("keine Abfrage gemessen")?;
    let m95 = p95(&meta).ok_or("keine Stapel-Bewertung gemessen")?;
    Ok((
        q95,
        m95,
        json!({
            "queries": zeiten.len(),
            "query_p95_ms": round2(q95),
            "query_max_ms": round2(zeiten.iter().copied().fold(0.0, f64::max)),
            "median_per_combination_ms": je_kombi,
            "meta_batches": meta.len(),
            "meta_batch_ms_p95": round2(m95),
            "meta_batch_max_ms": round2(meta.iter().copied().fold(0.0, f64::max)),
            "meta_batches_ms": meta.iter().map(|v| round2(*v)).collect::<Vec<_>>(),
            "dirty_writeback_kb_before": dirty_before,
        }),
    ))
}

// ------------------------------------------------------------ G9

/// Serie unter Last: Ergebnis von `unter_last`.
struct LastSerie {
    kern: Vec<f64>,
    wand: Vec<f64>,
    last: Nachschub,
    sekunden: f64,
}

/// Hintergrund-Last fuer G9: haelt die Warteschlange des
/// `ThumbRenderer` voll. Jeder fertige Auftrag (gerendert oder abgelehnt,
/// z. B. `ERR_TOO_EXPENSIVE`) wird durch einen neuen mit neuer ID und der
/// naechsten Datei ersetzt; gerenderte (`ok`, je Zielkante) und abgelehnte
/// (je Text) zaehlen getrennt (Review Task 21).
struct Nachschub {
    files: Vec<PathBuf>,
    bg: DevelopParams,
    naechste: usize,
    ok: usize,
    fehlertexte: std::collections::BTreeMap<String, usize>,
    kanten: std::collections::BTreeMap<u32, usize>,
}

impl Nachschub {
    fn new(files: Vec<PathBuf>, bg: DevelopParams) -> Nachschub {
        Nachschub {
            files,
            bg,
            naechste: 0,
            ok: 0,
            fehlertexte: Default::default(),
            kanten: Default::default(),
        }
    }

    /// Naechster Auftrag (IDs ab 1, Dateien reihum).
    fn job(&mut self) -> ThumbJob {
        let i = self.naechste;
        self.naechste += 1;
        ThumbJob {
            image_id: i as i64 + 1,
            path: self.files[i % self.files.len()].clone(),
            no_mmap: false,
            src_sig: [i as u8; 32],
            params: Some(self.bg.clone()),
            edit_hash: Some([1; 32]),
        }
    }

    /// Fertigen Auftrag zaehlen; liefert den Ersatz.
    fn fertig(&mut self, o: &ThumbOutput) -> ThumbJob {
        match &o.error {
            Some(e) => *self.fehlertexte.entry(e.clone()).or_insert(0) += 1,
            None => {
                self.ok += 1;
                *self
                    .kanten
                    .entry(
                        o.reduced_edge
                            .unwrap_or(lumen_gpu::thumb::THUMB_RENDER_EDGE),
                    )
                    .or_insert(0) += 1;
            }
        }
        self.job()
    }

    fn fehler(&self) -> usize {
        self.fehlertexte.values().sum()
    }
}

/// Bench-Ziel in Groesse `size` (wie `measure::time_frames`).
fn ziel_textur(gpu: &Gpu, size: [u32; 2]) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench-g9"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

/// Belichtungszug wie `Jitter::Exposure` im bestehenden Bench.
fn zug(p0: &DevelopParams, i: usize) -> DevelopParams {
    let mut p = p0.clone();
    p.adjustments.exposure = p0.adjustments.exposure + ((i % 21) as f64 - 10.0) / 100.0;
    p
}

/// Gemeinsamer Aufbau fuer G9: Proxy-Textur, Entwickler, Zeitmesser.
struct G9Buehne<'a> {
    gpu: &'a Gpu,
    dev: Developer,
    src: SourceTexture,
    view: wgpu::TextureView,
    _ziel: wgpu::Texture,
    size: [u32; 2],
}

impl G9Buehne<'_> {
    /// `n` Frames von `p0` ohne Hintergrund, ohne bzw. mit 60-Hz-Takt:
    /// (Kern-p95, Wand-p95).
    fn allein(
        &self,
        p0: &DevelopParams,
        n: usize,
        takt: bool,
    ) -> Result<(Option<f64>, f64), String> {
        let mut timer = GpuTimer::new(self.gpu);
        let mut kern = Vec::new();
        let mut wand = Vec::new();
        for i in 0..G9_WARMUP + n {
            let t = Instant::now();
            self.frame(&zug(p0, i), timer.as_mut())?;
            let w = ms(t);
            if takt && let Some(rest) = G9_FRAME.checked_sub(t.elapsed()) {
                std::thread::sleep(rest);
            }
            if let Some(tm) = timer.as_mut() {
                tm.poll_results();
                let neu = tm.drain_recorded();
                if i >= G9_WARMUP {
                    kern.extend(neu);
                }
            }
            if i >= G9_WARMUP {
                wand.push(w);
            }
        }
        Ok((p95(&kern), p95(&wand).unwrap_or(0.0)))
    }

    /// Frames von `p0` fuer `G9_LOAD`, waehrend der Hintergrund-Renderer
    /// eine Warteschlange von `G9_JOBS` Auftraegen (Frame-Set `bg`)
    /// abarbeitet, die `Nachschub` die ganze Serie voll haelt; ohne Takt
    /// (Frames direkt hintereinander wie `core_p95`/`edit_p95`) oder mit
    /// 60-Hz-Takt; `interactive_p95` wie in der App aus den letzten 120
    /// Frames, alle 30 Frames gesetzt. Kein gerenderter Auftrag in der Serie
    /// = Messfehler (keine Last auf der GPU).
    fn unter_last(
        &self,
        registry: &Arc<DecoderRegistry>,
        files: &[PathBuf],
        p0: &DevelopParams,
        bg: &DevelopParams,
        takt: bool,
    ) -> Result<LastSerie, String> {
        let sched = GpuScheduler::new(Arc::new(SystemSchedClock::new()));
        sched.set_pause_enabled(false);
        let renderer = ThumbRenderer::spawn(
            self.gpu.share(),
            Arc::clone(&sched),
            Arc::clone(registry),
            Arc::new(|| {}),
        );
        let mut timer = GpuTimer::new(self.gpu);
        for i in 0..G9_WARMUP {
            self.frame(&zug(p0, i), timer.as_mut())?;
        }
        if let Some(t) = timer.as_mut() {
            t.poll_results();
            t.drain_recorded();
        }
        let mut last = Nachschub::new(files.to_vec(), bg.clone());
        for _ in 0..G9_JOBS {
            renderer.enqueue(last.job());
        }
        let mut l = LastSerie {
            kern: Vec::new(),
            wand: Vec::new(),
            last,
            sekunden: 0.0,
        };
        let mut fenster = std::collections::VecDeque::new();
        let t0 = Instant::now();
        let mut i = 0usize;
        while t0.elapsed() < G9_LOAD {
            let t = Instant::now();
            self.frame(&zug(p0, i), timer.as_mut())?;
            l.wand.push(ms(t));
            // Takt 60 Hz wie ein Reglerzug in der App: zwischen den Frames
            // ist die GPU frei, der Hintergrund bekommt sein Budget dort.
            if takt && let Some(rest) = G9_FRAME.checked_sub(t.elapsed()) {
                std::thread::sleep(rest);
            }
            if let Some(tm) = timer.as_mut() {
                tm.poll_results();
                for v in tm.drain_recorded() {
                    l.kern.push(v);
                    fenster.push_back(v);
                    if fenster.len() > 120 {
                        fenster.pop_front();
                    }
                }
            }
            i += 1;
            if i.is_multiple_of(30) {
                let f: Vec<f64> = fenster.iter().copied().collect();
                sched.set_interactive_p95(lumen_gpu::p95_nearest_rank(&f).unwrap_or(0.0));
            }
            while let Some(o) = renderer.try_recv() {
                renderer.enqueue(l.last.fertig(&o));
            }
        }
        l.sekunden = t0.elapsed().as_secs_f64();
        drop(renderer);
        if l.last.ok == 0 {
            return Err(format!(
                "Hintergrund-Renderer: kein Auftrag gerendert in {:.0} s ({} abgelehnt: {:?})",
                l.sekunden,
                l.last.fehler(),
                l.last.fehlertexte
            ));
        }
        Ok(l)
    }

    fn frame(&self, p: &DevelopParams, timer: Option<&mut GpuTimer>) -> Result<(), String> {
        render_frame(
            self.gpu, &self.dev, &self.src, p, &self.view, self.size, timer,
        )
    }
}

fn serie_json(l: &LastSerie) -> Value {
    json!({
        "frames": l.wand.len(),
        "timed_frames": l.kern.len(),
        "core_p95": p95(&l.kern).map(round2),
        "core_max": l.kern.iter().copied().reduce(f64::max).map(round2),
        "wall_p95": p95(&l.wand).map(round2),
        "seconds": round2(l.sekunden),
        "jobs_done": l.last.ok + l.last.fehler(),
        "jobs_rendered": l.last.ok,
        "jobs_rejected": l.last.fehler(),
        "job_errors": l.last.fehlertexte,
        "job_edges": l.last.kanten,
    })
}

/// Ergebnis von G9: Kernzeiten beider Saetze unter Last und Wandzeit.
struct G9Werte {
    /// G9: Grundsatz von `core_p95` unter Last.
    bg_core_p95: Option<f64>,
    /// G9e: `FRAME_EDIT` unter Last.
    bg_edit_p95: Option<f64>,
    /// G9b: Wandzeit Render + Submit + Warten der `FRAME_EDIT`-Serie.
    bg_frame_latency_p95: f64,
    details: Value,
}

/// G9/G9e/G9b auf `proxy` (Belichtungszug), waehrend der Hintergrund-
/// Renderer `G9_LOAD` lang eine volle Warteschlange von `G9_JOBS` Auftraegen
/// abarbeitet (Dateien aus `src` ohne Nikon
/// HE/HE★, Hintergrund-Frame-Set `FRAME_EDIT` = eine typische Bearbeitung,
/// Pause aus, gleiches Geraet), Frames direkt hintereinander wie die
/// bestehenden `core_p95`/`edit_p95` (Manuel 2026-12-07, G9 = C): G9 = Grundsatz
/// von `core_p95` unter Last, G9e = `FRAME_EDIT` unter Last, G9b = Wandzeit
/// der `FRAME_EDIT`-Serie. Diagnose: beide Saetze ohne Hintergrund, ohne und
/// mit 60-Hz-Takt, und FRAME_EDIT unter Last mit 60-Hz-Takt.
fn measure_g9(
    gpu: &Gpu,
    registry: &Arc<DecoderRegistry>,
    files: &[PathBuf],
    proxy: &Rgb16Image,
) -> Result<G9Werte, String> {
    let base = DevelopParams::from_adjustments(&measure::frame_adjustments()?);
    let edit = frame_sets::frame_edit(base.clone());
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let src = SourceTexture::upload(gpu, proxy).map_err(|e| e.to_string())?;
    let size = output_size(proxy.width, proxy.height, &edit);
    if output_size(proxy.width, proxy.height, &base) != size {
        return Err("FRAME_EDIT und Grundsatz mit verschiedener Zielgroesse".to_string());
    }
    let ziel = ziel_textur(gpu, size);
    let view = ziel.create_view(&wgpu::TextureViewDescriptor::default());
    let b = G9Buehne {
        gpu,
        dev,
        src,
        view,
        _ziel: ziel,
        size,
    };
    let files: Vec<PathBuf> = files
        .iter()
        .filter(|f| {
            let n = f
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_uppercase());
            !n.is_some_and(|n| n.contains("_HE.") || n.contains("_HESTAR."))
        })
        .cloned()
        .collect();
    let (edit_allein, edit_allein_wand) = b.allein(&edit, G9_ALONE_FRAMES, false)?;
    let (base_allein, _) = b.allein(&base, G9_ALONE_FRAMES, false)?;
    let (edit_takt, edit_takt_wand) = b.allein(&edit, G9_ALONE_FRAMES, true)?;
    let (base_takt, _) = b.allein(&base, G9_ALONE_FRAMES, true)?;
    let edit_last = b.unter_last(registry, &files, &edit, &edit, false)?;
    let base_last = b.unter_last(registry, &files, &base, &edit, false)?;
    let diag_takt = b.unter_last(registry, &files, &edit, &edit, true)?;
    let lat = p95(&edit_last.wand).ok_or("keine Frames")?;
    let core = p95(&base_last.kern);
    let edit_kern = p95(&edit_last.kern);
    Ok(G9Werte {
        bg_core_p95: core,
        bg_edit_p95: edit_kern,
        bg_frame_latency_p95: lat,
        details: json!({
            "set": "G9 Grundsatz core_p95, G9e/G9b FRAME_EDIT (Belichtungszug); Hintergrund: FRAME_EDIT, ohne Nikon HE/HE*",
            "background_files": files.len(),
            "queue": G9_JOBS,
            "load_seconds": G9_LOAD.as_secs(),
            "bg_core_p95": core.map(round2),
            "bg_edit_p95": edit_kern.map(round2),
            "bg_frame_latency_p95": round2(lat),
            "edit_under_load": serie_json(&edit_last),
            "base_under_load": serie_json(&base_last),
            "edit_under_load_paced": serie_json(&diag_takt),
            "edit_alone_core_p95": edit_allein.map(round2),
            "edit_alone_wall_p95": round2(edit_allein_wand),
            "base_alone_core_p95": base_allein.map(round2),
            "edit_alone_paced_core_p95": edit_takt.map(round2),
            "edit_alone_paced_wall_p95": round2(edit_takt_wand),
            "base_alone_paced_core_p95": base_takt.map(round2),
            "alone_frames": G9_ALONE_FRAMES,
        }),
    })
}

fn render_frame(
    gpu: &Gpu,
    dev: &Developer,
    src: &SourceTexture,
    p: &DevelopParams,
    view: &wgpu::TextureView,
    size: [u32; 2],
    timer: Option<&mut GpuTimer>,
) -> Result<(), String> {
    match timer {
        Some(timer) => dev.render_timed(gpu, src, p, view, size, timer),
        None => dev.render(gpu, src, p, view, size),
    }
    .map_err(|e| e.to_string())?;
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ------------------------------------------------------------ App-Phasen

/// Release-Binary `lumen` neben `lumen-bench`.
fn lumen_binary() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let p = exe.with_file_name(format!("lumen{}", std::env::consts::EXE_SUFFIX));
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!(
            "{} fehlt (vorher cargo build --release -p lumen)",
            p.display()
        ))
    }
}

/// Eine Phase von `LUMEN_DIAG=library` als Kindprozess; Ergebnis aus
/// dessen `lumen-diag.json`.
fn app_phase(run: &Path, phase: &str, cat_dir: &Path) -> Result<Value, String> {
    let lumen = lumen_binary()?;
    let arbeit = run.join(format!("diag-{phase}"));
    frisch(&arbeit)?;
    let spawn_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let mut child = Command::new(&lumen)
        .current_dir(&arbeit)
        .env("LUMEN_DIAG", "library")
        .env("LUMEN_DIAG_PHASE", phase)
        .env("LUMEN_DIAG_SPAWN_MS", spawn_ms.to_string())
        .env("LUMEN_DATA_DIR", cat_dir.join("data"))
        .env("LUMEN_CACHE_DIR", cat_dir.join("cache"))
        .env("LUMEN_CONFIG_DIR", arbeit.join("config"))
        .spawn()
        .map_err(|e| format!("{}: {e}", lumen.display()))?;
    let bis = Instant::now() + CHILD_TIMEOUT;
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if Instant::now() >= bis {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("lumen {phase}: nach {CHILD_TIMEOUT:?} abgebrochen"));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if !status.success() {
        return Err(format!("lumen {phase}: {status}"));
    }
    let text = std::fs::read_to_string(arbeit.join("lumen-diag.json"))
        .map_err(|e| format!("lumen {phase}: lumen-diag.json: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("lumen {phase}: {e}"))
}

/// Fehlertext der Raster-Phase zu G3b (`g3b_error`: 0 Messwerte trotz
/// Spruengen, Kacheln nach einem Sprung ohne Textur; Manuel 2026-12-10, B).
fn g3b_fehler(v: &Value) -> Option<String> {
    v.get("g3b_error")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// Fehlertext der kalten Phase zu G3 (`g3_error`: Kacheln bis zum
/// Bildschirm-Timeout ohne Vorschaubild; Review r1 EB-3): FEHLER, kein Gruen.
fn g3_fehler(v: &Value) -> Option<String> {
    v.get("g3_error").and_then(Value::as_str).map(str::to_owned)
}

/// Kalter Katalog fuer G3: Kopie von `cat10k` mit leerem Cache und allen
/// Bildern in `meta_state='pending'` (Zustand nach Phase 1 eines Imports);
/// beim Start setzt der Katalog Phase 2 fort, sichtbare Bilder zuerst.
fn prepare_cold(run: &Path, cat10k: &Path) -> Result<PathBuf, String> {
    let dir = run.join("cold");
    frisch(&dir)?;
    let ziel = paths_in(&dir);
    std::fs::create_dir_all(&ziel.data_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&ziel.cache_dir).map_err(|e| e.to_string())?;
    let e = |e: rusqlite::Error| e.to_string();
    let quelle = rusqlite::Connection::open(paths_in(cat10k).catalog()).map_err(e)?;
    quelle
        .execute(
            "VACUUM INTO ?1",
            [ziel.catalog().to_string_lossy().into_owned()],
        )
        .map_err(e)?;
    drop(quelle);
    let c = rusqlite::Connection::open(ziel.catalog()).map_err(e)?;
    c.execute("UPDATE images SET meta_state = 'pending'", [])
        .map_err(e)?;
    Ok(dir)
}

fn feld(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}

// ------------------------------------------------------------ Lauf

/// Ein vollstaendiger Lauf (alle Gates einmal).
struct Lauf {
    result: CatalogResult,
    details: Value,
    fehler: Vec<String>,
}

fn ein_lauf(
    data: &Path,
    quick: bool,
    gpu: &Gpu,
    registry: &Arc<DecoderRegistry>,
    proxy: Option<&Rgb16Image>,
) -> Lauf {
    let run = data.join("run");
    let mut fehler = Vec::new();
    let mut d = serde_json::Map::new();
    let adapter = gpu.adapter_summary();
    let software = adapter.software || adapter.device_type == wgpu::DeviceType::Cpu;
    let mut r = CatalogResult {
        catalog_open_ms: None,
        catalog_open_10k_ms: None,
        app_start_ms: None,
        grid_frame_p95_ms: None,
        grid_frame_max_ms: None,
        thumb_visible_p95_ms: None,
        thumb_cached_p95_ms: None,
        import_placeholders_ms: None,
        import_thumbs_s: None,
        card_copy_mb_s: None,
        card_copy_pct_of_baseline: None,
        card_copy_baseline_mb_s: None,
        query_p95_ms: None,
        meta_batch_ms: None,
        bg_core_p95: None,
        bg_edit_p95: None,
        bg_frame_latency_p95: None,
        rss_mb: None,
        rss_empty_mb: None,
        timestamps: gpu
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY),
        adapter,
    };
    let mut notiere = |name: &str, e: String| notiere_in(&mut fehler, name, e);
    // Entwickler-Hilfe: nur einzelne Schritte (z. B. `g78,g6`); die Gates der
    // uebrigen fehlen dann (Exit 1).
    let schritte = std::env::var(ENV_STEPS)
        .ok()
        .filter(|v| !v.trim().is_empty());
    let an = |s: &str| {
        schritte
            .as_ref()
            .is_none_or(|v| v.split(',').any(|t| t.trim() == s))
    };
    if let Err(e) = frisch(&run) {
        notiere("run", e);
    }
    let tree = data.join("tree");
    let cat5k = data.join("cat5k");
    let cat10k = data.join("cat10k");
    for schritt in SCHRITTE {
        if !an(schritt) {
            // Abgewaehlt: die Gates dieses Schritts fehlen (Exit 1).
            notiere(schritt, AUS.into());
            continue;
        }
        match schritt {
            "g78" => {
                eprintln!("[catalog] G7/G8 synthetischer Katalog");
                match measure_g7_g8(&run) {
                    Ok((q, m, j)) => {
                        r.query_p95_ms = Some(q);
                        r.meta_batch_ms = Some(m);
                        d.insert("g7_g8".into(), j);
                    }
                    Err(e) => notiere("G7/G8", e),
                }
            }
            "g4" => {
                eprintln!("[catalog] G4 Import 10 000 Platzhalter");
                match measure_g4(&run, &tree) {
                    Ok((v, j)) => {
                        r.import_placeholders_ms = Some(v);
                        d.insert("g4".into(), j);
                    }
                    Err(e) => notiere("G4", e),
                }
            }
            "g5" => {
                let (g5_root, n5) = if quick {
                    (data.join("quick").join("2024"), IMPORT_THUMBS_QUICK)
                } else {
                    (tree.join("2024"), IMPORT_THUMBS_FULL)
                };
                eprintln!("[catalog] G5 Import {n5} bis alle 400er");
                match measure_g5(&run, &g5_root) {
                    Ok((v, j)) => {
                        r.import_thumbs_s = Some(v);
                        d.insert("g5".into(), j);
                    }
                    Err(e) => notiere("G5", e),
                }
            }
            "g6" => {
                eprintln!("[catalog] G6 Kamera-Import");
                match measure_g6(&run, &data.join("card"), &data.join("target")) {
                    Ok((v, pct, basis, j)) => {
                        r.card_copy_mb_s = Some(v);
                        r.card_copy_pct_of_baseline = Some(pct);
                        r.card_copy_baseline_mb_s = Some(basis);
                        d.insert("g6".into(), j);
                    }
                    Err(e) => notiere("G6", e),
                }
            }
            "g9" if software => {
                d.insert("g9".into(), json!({ "skipped": "Software-Adapter" }));
            }
            "g9" => {
                eprintln!(
                    "[catalog] G9/G9e core_p95-Satz und FRAME_EDIT bei laufendem Hintergrund-Renderer"
                );
                match (proxy, src_files(data)) {
                    (Some(p), Ok(files)) => match measure_g9(gpu, registry, &files, p) {
                        Ok(w) => {
                            r.bg_core_p95 = w.bg_core_p95;
                            r.bg_edit_p95 = w.bg_edit_p95;
                            r.bg_frame_latency_p95 = Some(w.bg_frame_latency_p95);
                            d.insert("g9".into(), w.details);
                        }
                        Err(e) => notiere("G9", e),
                    },
                    (None, _) => notiere("G9", format!("kein Proxy aus {G9_FILE}")),
                    (_, Err(e)) => notiere("G9", e),
                }
            }
            "app" => {
                // Warme Kataloge erst hier: ein (einmaliger) Neuaufbau ist
                // Importlast und laeuft damit nach G7/G8.
                let warm = ensure_catalog(&cat5k, &[tree.join("2024")]).and_then(|a| {
                    ensure_catalog(&cat10k, &[tree.join("2024"), tree.join("2025")]).map(|b| (a, b))
                });
                match warm {
                    Ok((a, b)) => {
                        d.insert("cat5k".into(), a);
                        d.insert("cat10k".into(), b);
                    }
                    Err(e) => notiere("Kataloge", e),
                }
                app_phasen(&run, &cat5k, &cat10k, &mut r, &mut d, &mut notiere);
            }
            andere => unreachable!("unbekannter Schritt {andere}"),
        }
    }
    if let Err(e) = std::fs::remove_dir_all(&run) {
        eprintln!("[catalog] {}: {e}", run.display());
    }
    Lauf {
        result: r,
        details: Value::Object(d),
        fehler,
    }
}

/// App-Phasen als Kindprozesse (G1, G1b, G1c, G2, G2b, G3, G3b, G10).
fn app_phasen(
    run: &Path,
    cat5k: &Path,
    cat10k: &Path,
    r: &mut CatalogResult,
    d: &mut serde_json::Map<String, Value>,
    notiere: &mut dyn FnMut(&str, String),
) {
    let mut phase = |name: &str, dir: &Path, notiere: &mut dyn FnMut(&str, String)| {
        eprintln!("[catalog] App-Phase {name}");
        match app_phase(run, name, dir) {
            Ok(v) => {
                d.insert(format!("app_{name}"), v.clone());
                Some(v)
            }
            Err(e) => {
                notiere(name, e);
                None
            }
        }
    };
    if let Some(v) = phase("open5k", cat5k, notiere) {
        r.catalog_open_ms = feld(&v, "catalog_open_ms");
        r.app_start_ms = feld(&v, "app_start_ms");
    }
    if let Some(v) = phase("open10k", cat10k, notiere) {
        r.catalog_open_10k_ms = feld(&v, "catalog_open_ms");
    }
    if let Some(v) = phase("grid", cat10k, notiere) {
        r.grid_frame_p95_ms = feld(&v, "grid_frame_p95_ms");
        r.grid_frame_max_ms = feld(&v, "grid_frame_max_ms");
        r.thumb_cached_p95_ms = feld(&v, "thumb_cached_p95_ms");
        r.rss_mb = feld(&v, "rss_mb");
        if let Some(e) = g3b_fehler(&v) {
            notiere("G3b", e);
        }
    }
    match prepare_cold(run, cat10k) {
        Ok(dir) => {
            if let Some(v) = phase("cold", &dir, notiere) {
                r.thumb_visible_p95_ms = feld(&v, "thumb_visible_p95_ms");
                if let Some(e) = g3_fehler(&v) {
                    notiere("G3", e);
                }
            }
        }
        Err(e) => notiere("cold", e),
    }
    let leer = run.join("empty");
    if let Some(v) = phase("empty", &leer, notiere) {
        r.rss_empty_mb = feld(&v, "rss_mb");
    }
}

fn notiere_in(fehler: &mut Vec<String>, name: &str, e: String) {
    eprintln!("[catalog] FEHLER {name}: {e}");
    fehler.push(format!("{name}: {e}"));
}

/// Korpus-Dateien aus `src/` (sortiert).
fn src_files(data: &Path) -> Result<Vec<PathBuf>, String> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(data.join("src"))
        .map_err(|e| format!("{}: {e}", data.join("src").display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    v.sort();
    if v.is_empty() {
        return Err("src/ ist leer".to_string());
    }
    Ok(v)
}

/// Schlechtester Wert je Gate ueber die Laeufe (G6: kleinster).
fn worst(a: Option<f64>, b: Option<f64>, hoeher_besser: bool) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if hoeher_besser { x.min(y) } else { x.max(y) }),
        // Fehlt ein Wert in einem Lauf, fehlt er im Ergebnis (Fehler).
        _ => None,
    }
}

/// Vergleichskopie (MB/s) des Laufs mit dem kleineren G6-Anteil, damit der
/// Bericht Anteil und Vergleichswert aus demselben Lauf nennt.
fn g6_vergleich(
    a_pct: Option<f64>,
    a_basis: Option<f64>,
    b_pct: Option<f64>,
    b_basis: Option<f64>,
) -> Option<f64> {
    match (a_pct, b_pct) {
        (Some(x), Some(y)) if x <= y => a_basis,
        (Some(_), Some(_)) => b_basis,
        _ => None,
    }
}

fn merge(a: CatalogResult, b: &CatalogResult) -> CatalogResult {
    CatalogResult {
        catalog_open_ms: worst(a.catalog_open_ms, b.catalog_open_ms, false),
        catalog_open_10k_ms: worst(a.catalog_open_10k_ms, b.catalog_open_10k_ms, false),
        app_start_ms: worst(a.app_start_ms, b.app_start_ms, false),
        grid_frame_p95_ms: worst(a.grid_frame_p95_ms, b.grid_frame_p95_ms, false),
        grid_frame_max_ms: worst(a.grid_frame_max_ms, b.grid_frame_max_ms, false),
        thumb_visible_p95_ms: worst(a.thumb_visible_p95_ms, b.thumb_visible_p95_ms, false),
        thumb_cached_p95_ms: worst(a.thumb_cached_p95_ms, b.thumb_cached_p95_ms, false),
        import_placeholders_ms: worst(a.import_placeholders_ms, b.import_placeholders_ms, false),
        import_thumbs_s: worst(a.import_thumbs_s, b.import_thumbs_s, false),
        card_copy_mb_s: worst(a.card_copy_mb_s, b.card_copy_mb_s, true),
        card_copy_pct_of_baseline: worst(
            a.card_copy_pct_of_baseline,
            b.card_copy_pct_of_baseline,
            true,
        ),
        card_copy_baseline_mb_s: g6_vergleich(
            a.card_copy_pct_of_baseline,
            a.card_copy_baseline_mb_s,
            b.card_copy_pct_of_baseline,
            b.card_copy_baseline_mb_s,
        ),
        query_p95_ms: worst(a.query_p95_ms, b.query_p95_ms, false),
        meta_batch_ms: worst(a.meta_batch_ms, b.meta_batch_ms, false),
        bg_core_p95: worst(a.bg_core_p95, b.bg_core_p95, false),
        bg_edit_p95: worst(a.bg_edit_p95, b.bg_edit_p95, false),
        bg_frame_latency_p95: worst(a.bg_frame_latency_p95, b.bg_frame_latency_p95, false),
        rss_mb: worst(a.rss_mb, b.rss_mb, false),
        // Basis: die kleinste leere App (Zuwachs dadurch nie geschoent).
        rss_empty_mb: worst(a.rss_empty_mb, b.rss_empty_mb, true),
        timestamps: a.timestamps && b.timestamps,
        adapter: a.adapter,
    }
}

fn report_lines(profile: GateProfile, r: &GateReport) {
    for l in r
        .failures
        .iter()
        .chain(&r.warnings)
        .chain(&r.skips)
        .chain(&r.reports)
    {
        eprintln!("[gate catalog {profile}] {l}");
    }
    if r.failures.is_empty() {
        eprintln!("[gate catalog {profile}] bestanden");
    }
}

fn gates_json(r: &CatalogResult, l: &CatalogLimits) -> Value {
    let mut m = serde_json::Map::new();
    for e in catalog_entries(r, l) {
        m.insert(
            e.name.to_string(),
            json!({
                "value": e.value.map(round2),
                "limit": e.limit,
                "hard": e.hard,
                "at_least": e.at_least,
                "report_only": e.report_only,
                "ok": e.ok,
                "skipped": e.skipped,
            }),
        );
    }
    Value::Object(m)
}

/// `lumen-bench catalog`: messen, pruefen, `catalog-bench.json` schreiben.
pub fn run_catalog(args: &CatalogArgs, host: Value) -> ExitCode {
    let profile = args.gate;
    let limits = CatalogLimits {
        allow_software: args.allow_software,
        ..profile.catalog_limits(args.quick)
    };
    let data = match bench_data_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("[gate catalog {profile}] FEHLER {e}");
            return ExitCode::FAILURE;
        }
    };
    for teil in ["src", "tree/2024", "tree/2025", "quick/2024", "card/DCIM"] {
        if !data.join(teil).is_dir() {
            eprintln!(
                "[gate catalog {profile}] FEHLER {} fehlt (vorher scripts/catalog-corpus.sh)",
                data.join(teil).display()
            );
            return ExitCode::FAILURE;
        }
    }
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("[gate catalog {profile}] FEHLER kein GPU-Gerät: {e}");
            return ExitCode::FAILURE;
        }
    };
    let i = &gpu.adapter_info;
    eprintln!(
        "[gate catalog {profile}] Adapter {} ({:?}, {:?}), Daten {}",
        i.name,
        i.backend,
        i.device_type,
        data.display()
    );
    let registry = Arc::new(DecoderRegistry::with_builtin());
    let g9_file = data.join("src").join(G9_FILE);
    let proxy = measure::measure_file(&g9_file.to_string_lossy(), 1, Some(&gpu), &registry).proxy;
    let mut gesamt: Option<CatalogResult> = None;
    let mut laeufe = Vec::new();
    let mut fehler = Vec::new();
    for n in 1..=args.runs {
        eprintln!("[gate catalog {profile}] Lauf {n}/{}", args.runs);
        let l = ein_lauf(&data, args.quick, &gpu, &registry, proxy.as_ref());
        fehler.extend(l.fehler.iter().map(|f| format!("Lauf {n}: {f}")));
        laeufe.push(json!({
            "gates": gates_json(&l.result, &limits),
            "details": l.details,
            "errors": l.fehler,
        }));
        gesamt = Some(match gesamt {
            None => l.result,
            Some(g) => merge(g, &l.result),
        });
    }
    let Some(r) = gesamt else {
        return ExitCode::FAILURE;
    };
    let report = check_catalog(&r, &limits);
    report_lines(profile, &report);
    for f in &fehler {
        eprintln!("[gate catalog {profile}] Messfehler {f}");
    }
    let out = json!({
        "host": host,
        "adapter": measure::adapter_json(&gpu),
        "profile": profile.name(),
        "quick": args.quick,
        "runs": args.runs,
        "bench_data": data,
        "gates": gates_json(&r, &limits),
        "rss_mb": r.rss_mb.map(round2),
        "rss_empty_mb": r.rss_empty_mb.map(round2),
        // G6 absolut und Vergleichskopie auch auf testbox (dort G6 nur
        // Bericht, Manuel 2026-12-08, Runde 4 = A).
        "card_copy_mb_s": r.card_copy_mb_s.map(round2),
        "card_copy_baseline_mb_s": r.card_copy_baseline_mb_s.map(round2),
        "passed": report.failures.is_empty(),
        "failures": report.failures,
        "warnings": report.warnings,
        "skips": report.skips,
        "reports": report.reports,
        "measurement_errors": fehler,
        "per_run": laeufe,
    });
    let text = serde_json::to_string_pretty(&out).unwrap_or_default();
    if let Err(e) = std::fs::write(&args.out, text) {
        eprintln!("Schreiben nach {} fehlgeschlagen: {e}", args.out);
        return ExitCode::FAILURE;
    }
    if report.failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3b (Manuel 2026-12-10, B): meldet die Raster-Phase trotz Spruengen
    /// keinen Messwert (`g3b_error`), liefert `g3b_fehler` den Text, den
    /// `app_phasen` unter G3b notiert (kein Gruen); ohne Feld oder mit
    /// `null` nichts.
    #[test]
    fn g3b_fehler_der_raster_phase_notiert() {
        let v = json!({ "thumb_cached_p95_ms": null, "g3b_error": "G3b: 0 Messwerte trotz 12 Spruengen" });
        assert_eq!(
            g3b_fehler(&v).as_deref(),
            Some("G3b: 0 Messwerte trotz 12 Spruengen")
        );
        assert_eq!(g3b_fehler(&json!({ "g3b_error": null })), None);
        assert_eq!(g3b_fehler(&json!({ "thumb_cached_p95_ms": 18.0 })), None);
    }

    /// EB-3: haengende Kacheln der kalten Phase (`g3_error`) werden unter G3
    /// notiert (FEHLER), ohne Feld nichts.
    #[test]
    fn g3_fehler_der_kalten_phase_notiert() {
        let v = json!({ "thumb_visible_p95_ms": 300.0, "g3_error": "G3: 2 Kacheln" });
        assert_eq!(g3_fehler(&v).as_deref(), Some("G3: 2 Kacheln"));
        assert_eq!(g3_fehler(&json!({ "g3_error": null })), None);
        assert_eq!(g3_fehler(&json!({ "thumb_visible_p95_ms": 1.0 })), None);
    }

    /// Warme Kataloge werden neu angelegt, wenn sich eine Migration aendert,
    /// auch ohne neue Schema-Version (ci.sh 2026-12-17).
    #[test]
    fn katalog_marke_folgt_dem_schema() {
        let a = katalog_marke(1, &[(1, "CREATE TABLE a (x);"), (2, "CREATE TABLE b (y);")]);
        assert_eq!(
            a,
            katalog_marke(1, &[(1, "CREATE TABLE a (x);"), (2, "CREATE TABLE b (y);")])
        );
        assert_ne!(
            a,
            katalog_marke(1, &[(1, "CREATE TABLE a (x);"), (2, "CREATE TABLE b (z);")])
        );
        assert_ne!(
            a,
            katalog_marke(2, &[(1, "CREATE TABLE a (x);"), (2, "CREATE TABLE b (y);")])
        );
        assert_ne!(a, katalog_marke(1, &[(1, "CREATE TABLE a (x);")]));
        assert!(
            katalog_marke(GEN_VERSION, MIGRATIONS).starts_with(&format!("{GEN_VERSION} schema "))
        );
        // Alte Marke (nur `GEN_VERSION`) gilt nicht mehr.
        assert_ne!(
            katalog_marke(GEN_VERSION, MIGRATIONS),
            GEN_VERSION.to_string()
        );
    }

    #[test]
    fn catalog_argumente() {
        let a = parse_catalog_args(
            ["--gate", "testbox", "--quick", "--runs", "2"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(a.gate, GateProfile::Testbox);
        assert!(a.quick && !a.allow_software);
        assert_eq!((a.runs, a.out.as_str()), (2, "catalog-bench.json"));
        assert!(parse_catalog_args(["--quick"].into_iter().map(String::from)).is_err());
        assert!(
            parse_catalog_args(["--gate", "testbox", "x"].into_iter().map(String::from)).is_err()
        );
    }

    #[test]
    fn g6_anteil_am_mittel_der_vergleichskopien() {
        // Lumen 180 MB/s, Vergleichskopie davor 275, danach 125 -> Mittel 200.
        assert_eq!(anteil_an_vergleich(180.0, 275.0, 125.0), 90.0);
        assert!(anteil_an_vergleich(179.0, 275.0, 125.0) < 90.0);
    }

    #[test]
    fn g8_vor_den_importen() {
        // Manuel 2026-12-07 (G8 = A): G7/G8 vor der Importlast von G4/G5.
        let pos = |s: &str| SCHRITTE.iter().position(|t| *t == s).unwrap();
        assert_eq!(SCHRITTE.len(), 6);
        assert!(pos("g78") < pos("g4"));
        assert!(pos("g78") < pos("g5"));
        assert!(pos("g4") < pos("g5"));
        for s in ["g6", "g9", "app"] {
            assert!(pos(s) > pos("g5"), "{s}");
        }
    }

    #[test]
    fn g6_vergleichskopie_je_datei_dauerhaft() {
        // Manuel 2026-12-07 (G6 = A): Vergleichskopie je Datei seriell,
        // schreiben + fsync + rename + Verzeichnis-fsync wie Lumen.
        let wurzel = std::env::temp_dir().join(format!(
            "lumen-bench-g6-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let quelle = wurzel.join("card").join("DCIM").join("100NIKON");
        std::fs::create_dir_all(&quelle).unwrap();
        let a: Vec<u8> = (0..5_000_000u32).map(|i| (i % 251) as u8).collect();
        let b = vec![7u8; 1234];
        std::fs::write(quelle.join("DSC_0001.NEF"), &a).unwrap();
        std::fs::write(quelle.join("DSC_0002.NEF"), &b).unwrap();
        std::fs::write(quelle.join("leer.JPG"), b"").unwrap();
        let ziel = wurzel.join("ziel");
        let n = kopiere_dauerhaft(&wurzel.join("card").join("DCIM"), &ziel)
            .unwrap()
            .bytes;
        assert_eq!(n, (a.len() + b.len()) as u64);
        assert_eq!(std::fs::read(ziel.join("DSC_0001.NEF")).unwrap(), a);
        assert_eq!(std::fs::read(ziel.join("DSC_0002.NEF")).unwrap(), b);
        assert_eq!(std::fs::read(ziel.join("leer.JPG")).unwrap(), b"");
        // Keine Zwischendateien uebrig.
        let mut namen: Vec<String> = std::fs::read_dir(&ziel)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        namen.sort();
        assert_eq!(namen, ["DSC_0001.NEF", "DSC_0002.NEF", "leer.JPG"]);
        // Die Messung leert das Ziel wieder.
        let target = wurzel.join("target");
        let mb_s = vergleichskopie(&wurzel.join("card"), &target, n, 3).unwrap();
        assert!(mb_s > 0.0 && mb_s.is_finite());
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
        std::fs::remove_dir_all(&wurzel).unwrap();
    }

    #[test]
    fn g6_vergleichskopie_hasht_wie_lumen() {
        // Manuel 2026-12-08 (G6 = A, dritte Runde): die Vergleichskopie
        // rechnet denselben SHA-256 wie die Kamera-Kopie (eigener Thread,
        // je Datei auf den Hash warten), Ergebnis je Datei in Pfadreihenfolge.
        let wurzel = std::env::temp_dir().join(format!(
            "lumen-bench-g6h-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let quelle = wurzel.join("card").join("DCIM").join("100NIKON");
        std::fs::create_dir_all(&quelle).unwrap();
        // Groesser als zwei Puffer, damit der Hash ueber mehrere Stuecke laeuft.
        let a: Vec<u8> = (0..9_000_000u32).map(|i| (i % 253) as u8).collect();
        let b = vec![3u8; 777];
        std::fs::write(quelle.join("DSC_0001.NEF"), &a).unwrap();
        std::fs::write(quelle.join("DSC_0002.NEF"), &b).unwrap();
        std::fs::write(quelle.join("leer.JPG"), b"").unwrap();
        let v = kopiere_dauerhaft(&wurzel.join("card").join("DCIM"), &wurzel.join("ziel")).unwrap();
        let ganz = |d: &[u8]| {
            let mut h = lumen_raw::hash::StreamHasher::new();
            h.update(d);
            h.finish()
        };
        assert_eq!(v.sha256.len(), 3);
        assert_eq!(v.sha256[0], ganz(&a));
        assert_eq!(v.sha256[1], ganz(&b));
        // SHA-256 der leeren Eingabe, unabhaengig von StreamHasher.
        let leer: String = v.sha256[2].iter().map(|x| format!("{x:02x}")).collect();
        assert_eq!(
            leer,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        std::fs::remove_dir_all(&wurzel).unwrap();
    }

    #[test]
    fn schlechtester_lauf_je_gate() {
        assert_eq!(worst(Some(3.0), Some(5.0), false), Some(5.0));
        assert_eq!(worst(Some(300.0), Some(250.0), true), Some(250.0));
        assert_eq!(worst(Some(3.0), None, false), None);
    }

    /// Review Task 21: die Warteschlange des Hintergrund-Renderers bleibt
    /// die ganze Serie voll; jeder fertige Auftrag (gerendert oder
    /// abgelehnt) wird durch einen neuen ersetzt, gerenderte und
    /// abgelehnte zaehlen getrennt.
    #[test]
    fn g9_warteschlange_bleibt_voll() {
        let files = vec![PathBuf::from("a.NEF"), PathBuf::from("b.ARW")];
        let bg =
            DevelopParams::from_adjustments(&lumen_core::adjustments::Adjustments::new_image());
        let mut n = Nachschub::new(files, bg.clone());
        let start: Vec<ThumbJob> = (0..3).map(|_| n.job()).collect();
        assert_eq!(
            start.iter().map(|j| j.image_id).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(start[2].path, PathBuf::from("a.NEF"));
        assert_eq!(start[0].params, Some(bg));
        let ausgang = |id: i64, error: Option<&str>, edge: Option<u32>| ThumbOutput {
            image_id: id,
            src_sig: [0; 32],
            edit_hash: None,
            rgba1600: None,
            rgba400: (0, 0, Vec::new()),
            reduced_edge: edge,
            error: error.map(str::to_owned),
        };
        let neu = n.fertig(&ausgang(1, Some(lumen_gpu::thumb::ERR_TOO_EXPENSIVE), None));
        assert_eq!(
            (neu.image_id, neu.path.clone()),
            (4, PathBuf::from("b.ARW"))
        );
        let neu = n.fertig(&ausgang(2, None, None));
        assert_eq!(neu.image_id, 5);
        n.fertig(&ausgang(3, None, Some(1024)));
        assert_eq!(n.ok, 2);
        assert_eq!(n.fehler(), 1);
        assert_eq!(
            n.kanten.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(),
            vec![(1024, 1), (1600, 1)]
        );
        assert_eq!(
            n.fehlertexte.get(lumen_gpu::thumb::ERR_TOO_EXPENSIVE),
            Some(&1)
        );
    }

    #[test]
    fn g6_vergleich_aus_dem_schlechtesten_lauf() {
        // Der G6-Bericht nennt Lumen, Vergleichskopie und Verhaeltnis; die
        // Vergleichskopie stammt aus dem Lauf mit dem kleinsten Verhaeltnis
        // (zusammen mit dessen Anteil konsistent), fehlt ein Anteil -> fehlt.
        assert_eq!(
            g6_vergleich(Some(96.0), Some(124.0), Some(69.0), Some(175.0)),
            Some(175.0)
        );
        assert_eq!(
            g6_vergleich(Some(69.0), Some(175.0), Some(96.0), Some(124.0)),
            Some(175.0)
        );
        assert_eq!(
            g6_vergleich(None, Some(175.0), Some(96.0), Some(124.0)),
            None
        );
    }
}
