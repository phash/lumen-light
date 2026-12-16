//! `lumen-bench catalog-batch --gate testbox|reference` (N7 Task 16,
//! Rulings 12/13, Spec „Leistung“ `batch_apply_1000_ms`).
//!
//! Je Wiederholung ein frischer synthetischer Katalog (Schema wie die App,
//! `lumen_catalog::db::open_db`) unter `LUMEN_BENCH_DATA/catalog-batch-<pid>`
//! (lokale SSD, nie tmpfs) mit 1 000 Bildern ohne Bearbeitung und den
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
    let (warm, _, _) = einmal(&dir)?;
    let mut werte = Vec::new();
    let mut laeufe = Vec::new();
    for i in 0..runs {
        let (ms, applied, pending) = einmal(&dir)?;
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
