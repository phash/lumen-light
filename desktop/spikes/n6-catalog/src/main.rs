//! Spike N6 Task 1 (Wegwerf): misst die Schaetzungen hinter den Gates G2, G3,
//! G4, G5, G7, G8 der N6-Spec, bevor der Katalog gebaut wird.
//!
//! Modi (je 5 Laeufe, `--runs` aendert das):
//!   insert  10 000 Zeilen in Buendeln zu 256 (WAL, NORMAL) + walkdir/stat
//!           ueber den Hardlink-Baum der Bench-Daten (Schaetzung G4)
//!   query   10 000 synthetische Zeilen, 4 Sortierungen x 6 Filter (G7),
//!           Stapel-UPDATE 500 IDs (G8)
//!   thumbs  eingebettete Vorschau -> RGBA8 -> Box 400 -> JPEG q85 je Format
//!           (Schaetzung G5, G3 ohne UI-Latenz)
//!   grid    fensterloser egui-Treiber (Ruling 16), show_rows mit 10 000 IDs,
//!           Scrollen 3 000 px/s (Schaetzung G2)
//!
//! Bench-Daten: `$LUMEN_BENCH_DATA` (Standard `~/work/lumen-bench-data`),
//! Quelle `$LUMEN_CORPUS_DIR` (Standard `../tests-fixtures/raw-samples`).

mod grid;
mod insert;
mod thumbs;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(mode) = args.first().cloned() else {
        eprintln!("Aufruf: n6-catalog <insert|query|thumbs|grid> [--runs N]");
        std::process::exit(2);
    };
    let mut runs = 5usize;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--runs" => {
                runs = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .expect("--runs N");
                i += 2;
            }
            other => {
                eprintln!("unbekanntes Argument: {other}");
                std::process::exit(2);
            }
        }
    }
    let ok = match mode.as_str() {
        "insert" => insert::run_insert(runs),
        "query" => insert::run_query(runs),
        "thumbs" => thumbs::run(runs),
        "grid" => grid::run(runs),
        other => {
            eprintln!("unbekannter Modus: {other}");
            std::process::exit(2);
        }
    };
    if let Err(e) = ok {
        eprintln!("[n6-spike] FEHLER: {e}");
        std::process::exit(1);
    }
}

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Wurzel der Bench-Daten.
pub fn bench_data() -> PathBuf {
    if let Some(p) = std::env::var_os("LUMEN_BENCH_DATA") {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("HOME").expect("HOME");
    PathBuf::from(home).join("work/lumen-bench-data")
}

/// Korpus-Quelle (RAWs, auf testbox Symlink auf /srv/tbdata).
pub fn corpus_dir() -> PathBuf {
    std::env::var_os("LUMEN_CORPUS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../tests-fixtures/raw-samples"))
}

/// p-Quantil (nearest rank) einer Messreihe in ms.
pub fn quantile(werte: &[f64], q: f64) -> f64 {
    let mut v = werte.to_vec();
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        return f64::NAN;
    }
    let rang = ((q * v.len() as f64).ceil() as usize).clamp(1, v.len());
    v[rang - 1]
}

pub fn mean(werte: &[f64]) -> f64 {
    werte.iter().sum::<f64>() / werte.len() as f64
}

pub fn max(werte: &[f64]) -> f64 {
    werte.iter().copied().fold(f64::NEG_INFINITY, f64::max)
}

/// Zusammenfassung ueber Laeufe: schlechtester und Mittel.
pub fn summary(name: &str, unit: &str, per_run: &[f64], higher_is_better: bool) {
    let worst = if higher_is_better {
        per_run.iter().copied().fold(f64::INFINITY, f64::min)
    } else {
        max(per_run)
    };
    let roh: Vec<String> = per_run.iter().map(|w| format!("{w:.2}")).collect();
    println!(
        "[n6-spike] {name}: schlechtester {worst:.2} {unit}, Mittel {:.2} {unit} ({})",
        mean(per_run),
        roh.join(" ")
    );
}

/// Einfacher deterministischer Zufall (xorshift64*), fester Seed.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Gleichverteilt in 0..n.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
    /// Gleichverteilt in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Stellvertreter fuer `natural_key` (Task 3): Kleinbuchstaben, Ziffernfolgen
/// ohne fuehrende Nullen mit vorangestellter Laenge. Nur fuer die Messung
/// (gleiche Groessenordnung an Bytes), nicht reihenfolgegenau.
pub fn natural_key_stub(name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len() + 4);
    let mut digits = String::new();
    let flush = |digits: &mut String, out: &mut Vec<u8>| {
        if !digits.is_empty() {
            let t = digits.trim_start_matches('0');
            let t = if t.is_empty() { "0" } else { t };
            out.push(0x01);
            out.push(t.len() as u8);
            out.extend_from_slice(t.as_bytes());
            digits.clear();
        }
    };
    for c in name.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            flush(&mut digits, &mut out);
            for l in c.to_lowercase() {
                let mut b = [0u8; 4];
                out.extend_from_slice(l.encode_utf8(&mut b).as_bytes());
            }
        }
    }
    flush(&mut digits, &mut out);
    out
}
