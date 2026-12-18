//! `lumen-bench catalog-batch --gate testbox|reference` (N7 Task 16,
//! Rulings 12/13, Spec „Leistung“ `batch_apply_1000_ms`).
//!
//! Je Wiederholung ein frischer synthetischer Katalog (Schema wie die App,
//! `lumen_catalog::db::open_db`) unter `LUMEN_BENCH_DATA/catalog-batch-<pid>`
//! (lokale SSD; tmpfs/ramfs laut mountinfo = FEHLER, der Ordner wird auch
//! nach einem Fehler geloescht) mit 1 000 Bildern ohne Bearbeitung und den
//! Default-Presets (`seed_defaults`). Gemessen wird die Transaktion des
//! Writers: `BEGIN IMMEDIATE` + `lumen_catalog::batch::apply_batch` (alle
//! 1 000 Bilder, erstes Default-Preset, Gruppen Default) + `COMMIT`,
//! inklusive der `pending_writes`-Zeilen, ohne Dateischreiben und ohne
//! Vorschaubilder. Eine Aufwaerm-Wiederholung, dann `--runs` gemessene; Wert
//! = Median. Ergebnis `catalog-batch-bench.json`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use lumen_catalog::batch::apply_batch;
use lumen_catalog::presets::{self, PresetOrigin};
use lumen_catalog::{CatalogPaths, ImageId};
use lumen_core::presets::default_presets;
use lumen_core::profile_groups::default_enabled_groups;
use lumen_core::util::natural::natural_key;
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Value, json};

use crate::catalog::bench_data_dir;
use crate::gate::{GateProfile, GateReport};
use crate::measure::{median, round2};

pub const USAGE: &str = "Aufruf: lumen-bench catalog-batch --gate reference|testbox [--runs N] [--out catalog-batch-bench.json]";

/// Bilder im synthetischen Katalog.
pub const IMAGES: usize = 1_000;

#[derive(Debug, Clone, PartialEq)]
pub struct BatchArgs {
    pub gate: GateProfile,
    pub runs: usize,
    pub out: String,
}

/// Grenze `batch_apply_1000_ms` je Profil (Spec-Vorschlag, Ruling 12: nach
/// der Messung in Task 16 nach Regel 11 festgelegt).
pub fn limit_ms(p: GateProfile) -> f64 {
    match p {
        GateProfile::Testbox => 1_500.0,
        GateProfile::Reference => 600.0,
    }
}

pub fn parse_args(args: impl Iterator<Item = String>) -> Result<BatchArgs, String> {
    let mut gate = None;
    let mut a = BatchArgs {
        gate: GateProfile::Testbox,
        runs: 5,
        out: "catalog-batch-bench.json".to_string(),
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
    a.gate = gate.ok_or("catalog-batch braucht --gate reference|testbox")?;
    Ok(a)
}

/// Gate: Median strikt unter der Grenze; fehlende Messung ist ein Fehler.
pub fn check(value: Result<f64, &str>, p: GateProfile) -> GateReport {
    let mut r = GateReport::default();
    let grenze = limit_ms(p);
    match value {
        Ok(ms) if ms < grenze => {}
        Ok(ms) => r.failures.push(format!(
            "FEHLER batch_apply_1000_ms {ms:.2} ms ≥ Grenze {grenze:.1} ms"
        )),
        Err(e) => r
            .failures
            .push(format!("FEHLER batch_apply_1000_ms fehlt ({e})")),
    }
    r
}

/// Synthetischer Katalog mit `n` Bildern und Default-Presets; Rueckgabe
/// Verbindung, Bild-IDs und das erste Default-Preset.
fn katalog(dir: &Path, n: usize) -> Result<(Connection, Vec<ImageId>, presets::PresetId), String> {
    let e = |x: rusqlite::Error| x.to_string();
    let paths = CatalogPaths {
        data_dir: dir.join("data"),
        cache_dir: dir.join("cache"),
    };
    let (conn, _) = lumen_catalog::db::open_db(&paths, 0).map_err(|x| format!("{x:?}"))?;
    let tx = conn.unchecked_transaction().map_err(e)?;
    tx.execute(
        "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
         VALUES ('fixed', 'path:/lumen-bench-batch', '/lumen-bench-batch', 0)",
        [],
    )
    .map_err(e)?;
    let v = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO folders (volume_id, rel_path, is_root) VALUES (?1, '2026', 1)",
        [v],
    )
    .map_err(e)?;
    let f = tx.last_insert_rowid();
    let mut ids = Vec::with_capacity(n);
    {
        let mut st = tx
            .prepare(
                "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
                   imported_at, format) VALUES (?1, ?2, ?3, 30000000, 0, ?4, 0, 'raw:nef')",
            )
            .map_err(e)?;
        for i in 0..n {
            let name = format!("DSC_{i:05}.NEF");
            st.execute(rusqlite::params![f, name, natural_key(&name), i as i64])
                .map_err(e)?;
            ids.push(ImageId(tx.last_insert_rowid()));
        }
    }
    presets::seed_defaults(&tx, default_presets(), 1).map_err(e)?;
    tx.commit().map_err(e)?;
    let preset = presets::list(&conn)
        .map_err(e)?
        .into_iter()
        .find(|p| p.origin == PresetOrigin::Default)
        .ok_or("kein Default-Preset")?
        .id;
    Ok((conn, ids, preset))
}

/// Loescht den Ordner beim Verlassen, auch nach Fehler oder Panik.
struct Wegraeumen<'a>(&'a Path);

impl Drop for Wegraeumen<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0);
    }
}

/// Fuehrt `f` auf `dir` aus und raeumt `dir` danach immer weg (sonst blieb
/// nach jedem roten Lauf ein `catalog-batch-<pid>` liegen, Abschluss-Review
/// R2 tooling).
fn im_ordner<T>(dir: &Path, f: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    let _weg = Wegraeumen(dir);
    f(dir)
}

/// RAM-Dateisysteme: das Gate maesse dort den Speicher statt der SSD.
const RAM_FS: &[&str] = &["tmpfs", "ramfs"];

/// Fehler, wenn `path` laut `mountinfo` (Linux `/proc/self/mountinfo`,
/// laengster passender Einhaengepunkt) auf einem RAM-Dateisystem liegt.
/// `None` (kein mountinfo, Windows/macOS) prueft nichts.
fn nicht_im_ram(path: &Path, mountinfo: Option<&str>) -> Result<(), String> {
    let Some(text) = mountinfo else {
        return Ok(());
    };
    let eintraege = lumen_catalog::volumes::parse_mountinfo(text);
    let mut best: Option<&lumen_catalog::volumes::MountEntry> = None;
    for e in &eintraege {
        if !path.starts_with(&e.mount_point) {
            continue;
        }
        let len = e.mount_point.components().count();
        if best.is_none_or(|b| len >= b.mount_point.components().count()) {
            best = Some(e);
        }
    }
    match best {
        Some(e) if RAM_FS.contains(&e.fs_type.as_str()) => Err(format!(
            "{} liegt auf {} ({}): misst RAM statt SSD, anderen LUMEN_BENCH_DATA waehlen",
            path.display(),
            e.fs_type,
            e.mount_point.display()
        )),
        _ => Ok(()),
    }
}

/// `mountinfo` des Prozesses (nur Linux).
fn mountinfo() -> Option<String> {
    if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/self/mountinfo").ok()
    } else {
        None
    }
}

/// Eine Wiederholung: frischer Katalog, Transaktion gemessen; Rueckgabe
/// (ms, angewandt, `pending_writes`-Zeilen).
fn einmal(dir: &Path) -> Result<(f64, usize, i64), String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let (mut conn, ids, preset) = katalog(dir, IMAGES)?;
    let groups = default_enabled_groups();
    let t = Instant::now();
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let out = apply_batch(&tx, &ids, preset, &groups, 2).map_err(|e| format!("{e:?}"))?;
    tx.commit().map_err(|e| e.to_string())?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let pending: i64 = conn
        .query_row("SELECT COUNT(*) FROM pending_writes", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
    Ok((ms, out.applied, pending))
}

fn messen(base: &Path, runs: usize) -> Result<(f64, Value), String> {
    let dir = base.join(format!("catalog-batch-{}", std::process::id()));
    im_ordner(&dir, |dir| messen_in(dir, runs))
}

fn messen_in(dir: &Path, runs: usize) -> Result<(f64, Value), String> {
    let (warm, _, _) = einmal(dir)?;
    let mut werte = Vec::new();
    let mut laeufe = Vec::new();
    for i in 0..runs {
        let (ms, applied, pending) = einmal(dir)?;
        if applied != IMAGES || pending < IMAGES as i64 {
            return Err(format!(
                "Lauf {}: {applied} angewandt, {pending} pending_writes (Soll {IMAGES})",
                i + 1
            ));
        }
        eprintln!("[catalog-batch] Lauf {}: {ms:.1} ms", i + 1);
        werte.push(ms);
        laeufe.push(json!({ "ms": round2(ms), "applied": applied, "pending_writes": pending }));
    }
    let m = median(&werte);
    Ok((
        m,
        json!({
            "warmup_ms": round2(warm),
            "runs": laeufe,
            "median_ms": round2(m),
            "max_ms": round2(werte.iter().copied().fold(f64::MIN, f64::max)),
            "dir": dir.display().to_string(),
        }),
    ))
}

pub fn run(a: &BatchArgs, host: Value) -> ExitCode {
    let base: Result<PathBuf, String> = bench_data_dir();
    let r = base.and_then(|b| {
        std::fs::create_dir_all(&b).map_err(|e| format!("{}: {e}", b.display()))?;
        let b = b
            .canonicalize()
            .map_err(|e| format!("{}: {e}", b.display()))?;
        nicht_im_ram(&b, mountinfo().as_deref())?;
        messen(&b, a.runs)
    });
    let report = check(r.as_ref().map(|(m, _)| *m).map_err(String::as_str), a.gate);
    for z in &report.failures {
        eprintln!("[catalog-batch {}] {z}", a.gate);
    }
    let (wert, mess) = match &r {
        Ok((m, j)) => (Some(round2(*m)), j.clone()),
        Err(e) => (None, json!({ "error": e })),
    };
    eprintln!(
        "[catalog-batch {}] batch_apply_1000_ms {wert:?} (Grenze {} ms) {}",
        a.gate,
        limit_ms(a.gate),
        if report.failures.is_empty() {
            "BESTANDEN"
        } else {
            "ROT"
        }
    );
    let out = json!({
        "host": host,
        "profile": a.gate.name(),
        "images": IMAGES,
        "batch_apply_1000_ms": wert,
        "limit_ms": limit_ms(a.gate),
        "passed": report.failures.is_empty(),
        "failures": report.failures,
        "measure": mess,
        "method": "frischer synthetischer Katalog je Wiederholung (open_db, 1000 Bilder raw:nef ohne Bearbeitung, seed_defaults), BEGIN IMMEDIATE + apply_batch(1000, erstes Default-Preset, default_enabled_groups) + COMMIT inkl. pending_writes, ohne Dateischreiben; 1 Aufwaermlauf, Median ueber --runs",
    });
    let text = serde_json::to_string_pretty(&out).unwrap_or_default() + "\n";
    if let Err(e) = std::fs::write(&a.out, text) {
        eprintln!("[catalog-batch] {}: {e}", a.out);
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

    #[test]
    fn argumente_und_grenzen() {
        let a = parse_args(["--gate", "reference"].map(String::from).into_iter()).unwrap();
        assert_eq!(a.gate, GateProfile::Reference);
        assert_eq!(a.runs, 5);
        assert_eq!(a.out, "catalog-batch-bench.json");
        assert!(parse_args(std::iter::empty()).is_err());
        assert!(parse_args(["--gate", "x"].map(String::from).into_iter()).is_err());
        assert_eq!(limit_ms(GateProfile::Testbox), 1_500.0);
        assert_eq!(limit_ms(GateProfile::Reference), 600.0);
        assert!(check(Ok(1_499.0), GateProfile::Testbox).failures.is_empty());
        assert_eq!(check(Ok(1_500.0), GateProfile::Testbox).failures.len(), 1);
        assert_eq!(check(Ok(600.0), GateProfile::Reference).failures.len(), 1);
        let r = check(Err("kaputt"), GateProfile::Testbox);
        assert_eq!(
            r.failures,
            vec!["FEHLER batch_apply_1000_ms fehlt (kaputt)"]
        );
    }

    /// Abschluss-Review R2 tooling: der Bench-Ordner verschwindet auch,
    /// wenn die Messung mit Fehler endet (sonst bleibt je rotem tb-ci-Lauf
    /// ein `catalog-batch-<pid>` auf der geteilten Platte).
    #[test]
    fn ordner_weg_auch_bei_fehler() {
        let dir =
            std::env::temp_dir().join(format!("lumen-bench-batch-weg-{}", std::process::id()));
        let r: Result<(), String> = im_ordner(&dir, |d| {
            std::fs::create_dir_all(d.join("data")).unwrap();
            std::fs::write(d.join("data").join("catalog.sqlite"), b"x").unwrap();
            Err("kaputt".into())
        });
        assert_eq!(r, Err("kaputt".to_string()));
        assert!(!dir.exists(), "{}", dir.display());
        let ok = im_ordner(&dir, |d| {
            std::fs::create_dir_all(d).unwrap();
            Ok(7)
        });
        assert_eq!(ok, Ok(7));
        assert!(!dir.exists(), "{}", dir.display());
    }

    /// Abschluss-Review R2 tooling: liegt `LUMEN_BENCH_DATA` auf tmpfs
    /// (laengster passender Einhaengepunkt laut mountinfo), misst das Gate
    /// den RAM statt der SSD -> FEHLER.
    #[test]
    fn tmpfs_wird_abgelehnt() {
        let mi = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
30 22 0:27 / /tmp rw,nosuid shared:5 - tmpfs tmpfs rw
31 22 259:3 / /home rw,relatime shared:6 - btrfs /dev/nvme0n1p3 rw
32 31 0:40 / /home/u/ram rw shared:7 - ramfs none rw
";
        let e = nicht_im_ram(Path::new("/tmp/lumen-bench-data"), Some(mi)).unwrap_err();
        assert!(e.contains("tmpfs"), "{e}");
        assert!(nicht_im_ram(Path::new("/home/u/ram/x"), Some(mi)).is_err());
        assert!(nicht_im_ram(Path::new("/home/u/work/lumen-bench-data"), Some(mi)).is_ok());
        assert!(nicht_im_ram(Path::new("/srv/tmpx"), Some(mi)).is_ok());
        // Ohne mountinfo (Windows, macOS) keine Pruefung.
        assert!(nicht_im_ram(Path::new("/tmp/x"), None).is_ok());
    }

    /// Kleiner Katalog: alle Bilder angewandt, je Bild eine `pending_writes`-Zeile.
    #[test]
    fn kleiner_katalog_wird_angewandt() {
        let dir = std::env::temp_dir().join(format!("lumen-bench-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut conn, ids, preset) = katalog(&dir, 10).unwrap();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        let out = apply_batch(&tx, &ids, preset, &default_enabled_groups(), 2).unwrap();
        tx.commit().unwrap();
        assert_eq!(out.applied, 10);
        let pending: i64 = conn
            .query_row("SELECT COUNT(*) FROM pending_writes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(pending, 10);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
