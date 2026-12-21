//! N11 Task 8: Werkzeuge zum Schaerfe-Check.
//!
//! `lumen-bench sharpness-calib ORDNER [--labels DATEI] [--out DATEI]`
//! misst jede unterstuetzte Datei des Ordners (nicht rekursiv, sortiert) mit
//! `lumen_gpu::sharpness::judge_file` und fegt die Urteilsregel ueber die
//! Schwelle (`HEAT_LO..=HEAT_HI` in 0,5er-Schritten plus `HEAT_HI`, Preflight
//! F11) und `min_blocks` 1..=32. Mit `--labels` (TSV
//! `dateiname<TAB>scharf|unscharf`) zaehlt es je Kombination `richtig`,
//! `falsch_scharf`, `falsch_unscharf`. Exit 0, auch bei Decode-Fehlern
//! (zaehlen als `error`).
//!
//! `lumen-bench sharp-batch DATEI [--runs n] [--out DATEI]` misst `judge_file`
//! n-mal auf einer Datei und berichtet Zeit je Bild und Spitzenspeicher
//! (Spec „Neues Gate nur als Bericht“, Ziel < 850 MB). Exit != 0 nur, wenn
//! keine Messung zustande kam.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use lumen_core::formats::SUPPORTED_EXT;
use lumen_core::library::sharpness::{SHARPNESS_VERDICT_VERSION, SharpnessVerdict};
use lumen_core::sched::CpuBudget;
use lumen_gpu::sharpness::{
    SHARP_MIN_BLOCKS, VerdictStats, judge_file, judge_file_heat, verdict_from_stats,
    verdict_stats_at,
};
use lumen_gpu::{HEAT_HI, HEAT_LO};
use lumen_raw::{DecoderRegistry, TaskCx};
use serde_json::{Value, json};

use crate::measure::percentile;

pub const CALIB_USAGE: &str =
    "Aufruf: lumen-bench sharpness-calib ORDNER [--labels DATEI] [--out DATEI]";
pub const BATCH_USAGE: &str = "Aufruf: lumen-bench sharp-batch DATEI [--runs n] [--out DATEI]";

/// Groesstes `min_blocks` der Kalibrierung.
const MIN_BLOCKS_MAX: u32 = 32;
/// Schrittweite der Schwelle.
const SCHWELLE_SCHRITT: f32 = 0.5;
/// Ziel Spitzenspeicher (MB) wie die Lupe; nur Bericht.
const ZIEL_VMHWM_MB: f64 = 850.0;

#[derive(Debug, PartialEq)]
pub struct CalibArgs {
    pub dir: PathBuf,
    pub labels: Option<PathBuf>,
    pub out: PathBuf,
}

#[derive(Debug, PartialEq)]
pub struct BatchArgs {
    pub file: PathBuf,
    pub runs: usize,
    pub out: PathBuf,
}

pub fn parse_calib_args(mut it: impl Iterator<Item = String>) -> Result<CalibArgs, String> {
    let (mut dir, mut labels, mut out) = (None, None, None);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--labels" => labels = Some(PathBuf::from(it.next().ok_or("--labels ohne Datei")?)),
            "--out" => out = Some(PathBuf::from(it.next().ok_or("--out ohne Datei")?)),
            s if s.starts_with("--") => return Err(format!("unbekannte Option {s}")),
            _ if dir.is_none() => dir = Some(PathBuf::from(a)),
            _ => return Err(format!("zweiter Ordner {a}")),
        }
    }
    Ok(CalibArgs {
        dir: dir.ok_or("ORDNER fehlt")?,
        labels,
        out: out.unwrap_or_else(|| PathBuf::from("sharpness-calib.json")),
    })
}

pub fn parse_batch_args(mut it: impl Iterator<Item = String>) -> Result<BatchArgs, String> {
    let (mut file, mut runs, mut out) = (None, 5usize, None);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--runs" => {
                runs = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("--runs braucht eine Zahl > 0")?;
            }
            "--out" => out = Some(PathBuf::from(it.next().ok_or("--out ohne Datei")?)),
            s if s.starts_with("--") => return Err(format!("unbekannte Option {s}")),
            _ if file.is_none() => file = Some(PathBuf::from(a)),
            _ => return Err(format!("zweite Datei {a}")),
        }
    }
    Ok(BatchArgs {
        file: file.ok_or("DATEI fehlt")?,
        runs,
        out: out.unwrap_or_else(|| PathBuf::from("sharp-batch-bench.json")),
    })
}

/// Markierte Menge: Dateiname -> `true` = scharf. Zeilen `name<TAB>urteil`,
/// `#`-Zeilen und Leerzeilen werden uebersprungen; Fehler nennen die Zeile.
pub fn parse_labels(text: &str) -> Result<BTreeMap<String, bool>, String> {
    let mut out = BTreeMap::new();
    for (i, zeile) in text.lines().enumerate() {
        let n = i + 1;
        let z = zeile.trim_end_matches('\r');
        if z.trim().is_empty() || z.trim_start().starts_with('#') {
            continue;
        }
        let (name, urteil) = z
            .split_once('\t')
            .ok_or_else(|| format!("Zeile {n}: kein Tabulator"))?;
        let name = name.trim();
        if name.is_empty() {
            return Err(format!("Zeile {n}: Dateiname fehlt"));
        }
        let scharf = match urteil.trim() {
            "scharf" => true,
            "unscharf" => false,
            u => return Err(format!("Zeile {n}: unbekanntes Urteil \"{u}\"")),
        };
        if out.insert(name.to_owned(), scharf).is_some() {
            return Err(format!("Zeile {n}: {name} doppelt"));
        }
    }
    Ok(out)
}

/// Schwellen `HEAT_LO, HEAT_LO + 0,5, …` unter `HEAT_HI`, dann `HEAT_HI`.
pub fn schwellen() -> Vec<f32> {
    let mut v = Vec::new();
    let mut s = HEAT_LO;
    while s < HEAT_HI - 1e-3 {
        v.push(s);
        s += SCHWELLE_SCHRITT;
    }
    v.push(HEAT_HI);
    v
}

/// Mess-Threads wie der Hintergrund-Pool der App ohne Interaktion
/// (`available_parallelism` als physisch, wie `export.rs`).
fn background_workers() -> usize {
    let n = std::thread::available_parallelism().map_or(1, usize::from);
    CpuBudget::new(n, n).background_workers()
}

fn task_cx(threads: usize) -> TaskCx {
    TaskCx {
        max_threads: Some(threads as u32),
        ..TaskCx::default()
    }
}

fn status_mb(feld: &str) -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let z = s.lines().find(|l| l.starts_with(feld))?;
    let kb: f64 = z.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024.0)
}

fn vmhwm_mb() -> Option<f64> {
    status_mb("VmHWM:")
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn unterstuetzt(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SUPPORTED_EXT.contains(&e.to_ascii_lowercase().as_str()))
}

fn dateien(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut v: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && unterstuetzt(p))
        .collect();
    v.sort();
    Ok(v)
}

fn stats_json(s: &VerdictStats) -> Value {
    json!({
        "structured": s.structured,
        "sharp_blocks": s.sharp_blocks,
        "largest_cluster": s.largest_cluster,
    })
}

/// Eine gemessene Datei: Kennzahlen je Schwelle (Index wie `schwellen()`).
struct Gemessen {
    name: String,
    je_schwelle: Vec<VerdictStats>,
}

/// Zaehlung einer Kombination Schwelle x min_blocks gegen die markierte Menge.
#[derive(Default, Clone, Copy)]
struct Zaehlung {
    richtig: u32,
    falsch_scharf: u32,
    falsch_unscharf: u32,
    unbeurteilt: u32,
}

pub fn run_calib(a: &CalibArgs, host: Value) -> ExitCode {
    let labels = match &a.labels {
        None => None,
        Some(p) => match std::fs::read_to_string(p)
            .map_err(|e| format!("{}: {e}", p.display()))
            .and_then(|t| parse_labels(&t))
        {
            Ok(l) => Some(l),
            Err(e) => {
                eprintln!("[sharpness-calib] Markierungen: {e}");
                return ExitCode::from(2);
            }
        },
    };
    let files = match dateien(&a.dir) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("[sharpness-calib] {e}");
            return ExitCode::from(2);
        }
    };
    let threads = background_workers();
    let cx = task_cx(threads);
    let registry = DecoderRegistry::with_builtin();
    let sw = schwellen();
    let mut gemessen: Vec<Gemessen> = Vec::new();
    let mut files_json = Vec::new();
    let mut ms = Vec::new();
    let mut fehler = 0u32;
    eprintln!(
        "[sharpness-calib] {} Dateien, {threads} Mess-Threads, Schwellen {sw:?}",
        files.len()
    );
    for p in &files {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let t = Instant::now();
        match judge_file_heat(&registry, p, &cx, threads) {
            Ok(jh) => {
                let (j, heat, grid) = (jh.judged, jh.heat, jh.heat_grid);
                let total = t.elapsed().as_secs_f64() * 1000.0;
                ms.push(total);
                let je: Vec<VerdictStats> = sw
                    .iter()
                    .map(|s| verdict_stats_at(&heat, grid, *s))
                    .collect();
                let clusters: Vec<u32> = je.iter().map(|s| s.largest_cluster).collect();
                println!(
                    "{name}: {} grid {}x{} structured {} largest_cluster je Schwelle {clusters:?} ({total:.0} ms)",
                    j.verdict.wire_name(),
                    grid[0],
                    grid[1],
                    j.stats.structured
                );
                files_json.push(json!({
                    "file": name,
                    "verdict": j.verdict.wire_name(),
                    "stats": stats_json(&j.stats),
                    "heat_grid": grid,
                    "per_threshold": sw.iter().zip(&je).map(|(s, st)| {
                        let mut v = stats_json(st);
                        v["threshold"] = json!(s);
                        v
                    }).collect::<Vec<_>>(),
                    "label": labels.as_ref().and_then(|l| l.get(&name)).map(|s| if *s { "scharf" } else { "unscharf" }),
                    "decode_ms": round2(j.decode_ms),
                    "noise_ms": round2(j.noise_ms),
                    "measure_ms": round2(j.measure_ms),
                    "total_ms": round2(total),
                }));
                gemessen.push(Gemessen {
                    name,
                    je_schwelle: je,
                });
            }
            Err(e) => {
                fehler += 1;
                println!("{name}: error {e}");
                files_json.push(json!({ "file": name, "error": e.to_string() }));
            }
        }
    }
    // Ohne Markierung: wie viele Dateien je Kombination scharf/unscharf.
    let mut verteilung = Vec::new();
    let mut auswertung = Vec::new();
    let mut empfehlung = Vec::new();
    for (si, s) in sw.iter().enumerate() {
        let mut kleinstes_ohne_falsch_scharf = None;
        for mb in 1..=MIN_BLOCKS_MAX {
            let (mut scharf, mut unscharf, mut unbekannt) = (0u32, 0u32, 0u32);
            let mut z = Zaehlung::default();
            for g in &gemessen {
                let v = verdict_from_stats(&g.je_schwelle[si], mb);
                match v {
                    SharpnessVerdict::Sharp => scharf += 1,
                    SharpnessVerdict::Unsharp => unscharf += 1,
                    SharpnessVerdict::Unknown => unbekannt += 1,
                }
                if let Some(soll) = labels.as_ref().and_then(|l| l.get(&g.name)) {
                    match (v, *soll) {
                        (SharpnessVerdict::Unknown, _) => z.unbeurteilt += 1,
                        (SharpnessVerdict::Sharp, true) | (SharpnessVerdict::Unsharp, false) => {
                            z.richtig += 1;
                        }
                        (SharpnessVerdict::Sharp, false) => z.falsch_scharf += 1,
                        (SharpnessVerdict::Unsharp, true) => z.falsch_unscharf += 1,
                    }
                }
            }
            verteilung.push(json!({
                "threshold": s, "min_blocks": mb,
                "sharp": scharf, "unsharp": unscharf, "unknown": unbekannt,
            }));
            if labels.is_some() {
                if z.falsch_scharf == 0 && kleinstes_ohne_falsch_scharf.is_none() {
                    kleinstes_ohne_falsch_scharf = Some(mb);
                }
                auswertung.push(json!({
                    "threshold": s, "min_blocks": mb,
                    "richtig": z.richtig, "falsch_scharf": z.falsch_scharf,
                    "falsch_unscharf": z.falsch_unscharf, "unbeurteilt": z.unbeurteilt,
                }));
            }
        }
        if labels.is_some() {
            empfehlung.push(json!({
                "threshold": s,
                "kleinstes_min_blocks_ohne_falsch_scharf": kleinstes_ohne_falsch_scharf,
            }));
            println!(
                "Schwelle {s}: kleinstes min_blocks ohne falsch_scharf = {kleinstes_ohne_falsch_scharf:?}"
            );
        }
    }
    let fehlende: Vec<&String> = labels
        .as_ref()
        .map(|l| {
            l.keys()
                .filter(|k| !gemessen.iter().any(|g| &g.name == *k))
                .collect()
        })
        .unwrap_or_default();
    let p50 = percentile(&ms, 50.0);
    let p95 = percentile(&ms, 95.0);
    let hwm = vmhwm_mb();
    println!(
        "BERICHT sharpness_calib dateien={} error={fehler} ms_per_image_p50={p50:.0} p95={p95:.0} vmhwm_mb={}",
        files.len(),
        hwm.map_or_else(|| "?".to_owned(), |v| format!("{v:.0}"))
    );
    let out = json!({
        "host": host,
        "verdict_version": SHARPNESS_VERDICT_VERSION,
        "sharp_min_blocks": SHARP_MIN_BLOCKS,
        "heat_hi": HEAT_HI,
        "measure_threads": threads,
        "thresholds": sw,
        "files": files_json,
        "error": fehler,
        "distribution": verteilung,
        "labels": a.labels.as_ref().map(|p| p.display().to_string()),
        "labels_missing": fehlende,
        "evaluation": auswertung,
        "recommendation": empfehlung,
        "ms_per_image_p50": round2(p50),
        "ms_per_image_p95": round2(p95),
        "vmhwm_mb": hwm.map(round2),
    });
    schreibe(&a.out, &out)
}

pub fn run_batch(a: &BatchArgs, host: Value) -> ExitCode {
    let threads = background_workers();
    let cx = task_cx(threads);
    let registry = DecoderRegistry::with_builtin();
    let mut ms = Vec::new();
    let mut runs_json = Vec::new();
    let mut verdict = None;
    for i in 0..a.runs {
        let t = Instant::now();
        match judge_file(&registry, &a.file, &cx, threads) {
            Ok(j) => {
                let total = t.elapsed().as_secs_f64() * 1000.0;
                eprintln!(
                    "[sharp-batch] Lauf {}: {total:.0} ms ({})",
                    i + 1,
                    j.verdict.wire_name()
                );
                ms.push(total);
                verdict = Some(j.verdict);
                runs_json.push(json!({
                    "total_ms": round2(total),
                    "decode_ms": round2(j.decode_ms),
                    "noise_ms": round2(j.noise_ms),
                    "measure_ms": round2(j.measure_ms),
                    "verdict": j.verdict.wire_name(),
                    "stats": stats_json(&j.stats),
                }));
            }
            Err(e) => {
                eprintln!("[sharp-batch] FEHLER {}: {e}", a.file.display());
                return ExitCode::FAILURE;
            }
        }
    }
    let p50 = percentile(&ms, 50.0);
    let p95 = percentile(&ms, 95.0);
    let hwm = vmhwm_mb();
    println!(
        "BERICHT sharp_batch_ms_p50={p50:.0} p95={p95:.0} vmhwm_mb={} (Ziel < {ZIEL_VMHWM_MB:.0})",
        hwm.map_or_else(|| "?".to_owned(), |v| format!("{v:.0}"))
    );
    let out = json!({
        "host": host,
        "file": a.file.display().to_string(),
        "measure_threads": threads,
        "runs": runs_json,
        "verdict": verdict.map(SharpnessVerdict::wire_name),
        "sharp_batch_ms_p50": round2(p50),
        "sharp_batch_ms_p95": round2(p95),
        "vmhwm_mb": hwm.map(round2),
        "vmhwm_target_mb": ZIEL_VMHWM_MB,
    });
    schreibe(&a.out, &out)
}

fn schreibe(p: &Path, v: &Value) -> ExitCode {
    let text = serde_json::to_string_pretty(v).unwrap_or_default();
    if let Err(e) = std::fs::write(p, text) {
        eprintln!("Schreiben nach {} fehlgeschlagen: {e}", p.display());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> impl Iterator<Item = String> {
        v.iter()
            .map(|s| (*s).to_owned())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn labels_parsen() {
        let text = "# Markierte Menge\n\nA.NEF\tscharf\r\nB.NEF\tunscharf\n  \n# Ende\n";
        let l = parse_labels(text).expect("gueltig");
        assert_eq!(l.len(), 2);
        assert_eq!(l.get("A.NEF"), Some(&true));
        assert_eq!(l.get("B.NEF"), Some(&false));

        let e = parse_labels("# Kopf\nA.NEF\tscharf\nB.NEF\tverwackelt\n").unwrap_err();
        assert!(e.contains("Zeile 3"), "{e}");
        assert!(e.contains("verwackelt"), "{e}");

        let e = parse_labels("A.NEF scharf\n").unwrap_err();
        assert!(e.contains("Zeile 1"), "{e}");
        let e = parse_labels("A.NEF\tscharf\nA.NEF\tunscharf\n").unwrap_err();
        assert!(e.contains("Zeile 2"), "{e}");
    }

    #[test]
    fn schwellen_von_lo_bis_hi() {
        let s = schwellen();
        assert_eq!(s.first().copied(), Some(HEAT_LO));
        assert_eq!(s.last().copied(), Some(HEAT_HI));
        assert!(s.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn calib_argumente() {
        let a = parse_calib_args(args(&["/x", "--labels", "l.tsv"])).expect("ok");
        assert_eq!(a.dir, PathBuf::from("/x"));
        assert_eq!(a.labels, Some(PathBuf::from("l.tsv")));
        assert_eq!(a.out, PathBuf::from("sharpness-calib.json"));
        assert!(parse_calib_args(args(&[])).is_err());
        assert!(parse_calib_args(args(&["/x", "--bogus"])).is_err());
    }

    #[test]
    fn batch_argumente() {
        let a = parse_batch_args(args(&["z.NEF"])).expect("ok");
        assert_eq!(a.runs, 5);
        assert_eq!(a.out, PathBuf::from("sharp-batch-bench.json"));
        let a = parse_batch_args(args(&["--runs", "3", "z.NEF", "--out", "o.json"])).expect("ok");
        assert_eq!(a.runs, 3);
        assert_eq!(a.out, PathBuf::from("o.json"));
        assert!(parse_batch_args(args(&["z.NEF", "--runs", "0"])).is_err());
    }

    #[test]
    fn dateiendungen() {
        assert!(unterstuetzt(Path::new("a/B.NEF")));
        assert!(unterstuetzt(Path::new("a/b.jpeg")));
        assert!(!unterstuetzt(Path::new("a/b.xmp")));
        assert!(!unterstuetzt(Path::new("a/b")));
    }
}
