//! `insert` (Schaetzung G4) und `query` (G7, G8) gegen den Schema-Entwurf
//! `001_init.sql` aus der Spec.

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};

use crate::{Res, Rng, bench_data, corpus_dir, max, mean, natural_key_stub, quantile, summary};

const SCHEMA: &str = include_str!("schema.sql");
const ZEILEN: usize = 10_000;
const ORDNER: usize = 50;
const BUENDEL: usize = 256;
/// Endungen, die der Spike als Bilder zaehlt (wie `SUPPORTED_EXT`).
const EXT: &[&str] = &[
    "nef", "nrw", "cr2", "cr3", "arw", "raf", "dng", "orf", "rw2", "pef", "jpg", "jpeg", "png",
    "tif", "tiff",
];

/// Oeffnet eine neue Katalogdatei mit den Spec-Pragmas und dem Schema.
pub fn open_fresh(path: &Path) -> Res<Connection> {
    for suffix in ["", "-wal", "-shm"] {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
    let conn = Connection::open(path)?;
    let mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    assert_eq!(mode, "wal");
    conn.execute_batch(
        "PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;
         PRAGMA temp_store=MEMORY; PRAGMA cache_size=-16000; PRAGMA application_id=1280659790;",
    )?;
    conn.execute_batch(SCHEMA)?;
    Ok(conn)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn library_root() -> PathBuf {
    bench_data().join("library")
}

/// Legt die Bench-Daten an, falls sie fehlen: Korpus-Kopie nach `src/`
/// (lokale SSD) und 10 000 Hardlinks in 50 `JJJJ/JJJJ-MM-TT/`-Ordnern.
pub fn ensure_bench_data() -> Res<Vec<PathBuf>> {
    let root = bench_data();
    let src = root.join("src");
    std::fs::create_dir_all(&src)?;
    let mut quellen: Vec<PathBuf> = std::fs::read_dir(&src)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    if quellen.is_empty() {
        let mut kandidaten: Vec<PathBuf> = std::fs::read_dir(corpus_dir())?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_file())
            .collect();
        // Der Korpus auf testbox hat 11 RAWs; das JPEG aus test-samples ist
        // die zwoelfte Datei (Format JPEG).
        let jpeg = PathBuf::from("../tests-fixtures/test-samples/gradient.jpg");
        if jpeg.is_file() {
            kandidaten.push(jpeg);
        }
        kandidaten.sort();
        for k in kandidaten.iter().take(12) {
            let ziel = src.join(k.file_name().ok_or("Dateiname")?);
            std::fs::copy(k, &ziel)?;
            println!("[n6-spike] Bench-Quelle kopiert: {}", ziel.display());
            quellen.push(ziel);
        }
    }
    quellen.sort();
    let lib = library_root();
    let vorhanden = walkdir::WalkDir::new(&lib)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .count();
    if vorhanden != ZEILEN {
        let _ = std::fs::remove_dir_all(&lib);
        for n in 0..ZEILEN {
            let i = n / (ZEILEN / ORDNER);
            let jahr = 2024 + i / 25;
            let monat = 1 + (i % 25) / 3;
            let tag = 1 + (i % 3) * 9;
            let dir = lib.join(format!("{jahr}/{jahr}-{monat:02}-{tag:02}"));
            std::fs::create_dir_all(&dir)?;
            let q = &quellen[n % quellen.len()];
            let ext = q
                .extension()
                .map(|e| e.to_string_lossy().to_uppercase())
                .unwrap_or_default();
            std::fs::hard_link(q, dir.join(format!("DSC_{:05}.{ext}", n + 1)))?;
        }
        println!("[n6-spike] {ZEILEN} Hardlinks in {ORDNER} Ordnern angelegt");
    }
    Ok(quellen)
}

struct Fund {
    folder: String,
    name: String,
    size: u64,
    mtime_ns: i64,
}

/// walkdir + stat ueber den Hardlink-Baum (Phase 1 des Referenz-Imports).
fn walk(root: &Path) -> Res<Vec<Fund>> {
    let mut out = Vec::with_capacity(ZEILEN);
    for e in walkdir::WalkDir::new(root) {
        let e = e?;
        if !e.file_type().is_file() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if !EXT.contains(&ext.as_str()) {
            continue;
        }
        let md = e.metadata()?;
        let mtime_ns = md
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);
        let folder = e
            .path()
            .parent()
            .and_then(|p| p.strip_prefix(root).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        out.push(Fund {
            folder,
            name,
            size: md.len(),
            mtime_ns,
        });
    }
    Ok(out)
}

pub fn run_insert(runs: usize) -> Res<()> {
    ensure_bench_data()?;
    let root = library_root();
    let db = PathBuf::from("/tmp/n6-spike-insert.sqlite");
    let mut walk_ms = Vec::new();
    let mut insert_ms = Vec::new();
    let mut rows_s = Vec::new();
    let mut summe = Vec::new();
    for lauf in 1..=runs {
        let t = Instant::now();
        let funde = walk(&root)?;
        let w = t.elapsed().as_secs_f64() * 1e3;
        assert_eq!(funde.len(), ZEILEN, "Hardlink-Baum unvollstaendig");

        let mut conn = open_fresh(&db)?;
        let jetzt = now_ms();
        conn.execute(
            "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
             VALUES ('fixed', 'path:/', '/', ?1)",
            params![jetzt],
        )?;
        conn.execute(
            "INSERT INTO imports (kind, source, started_at) VALUES ('reference', ?1, ?2)",
            params![root.to_string_lossy(), jetzt],
        )?;
        // Ordner wie Phase 1: einmal je Ordner, Ids merken.
        let mut ordner_ids = std::collections::HashMap::new();
        let t = Instant::now();
        {
            let tx = conn.transaction()?;
            for f in &funde {
                if !ordner_ids.contains_key(&f.folder) {
                    tx.execute(
                        "INSERT INTO folders (volume_id, rel_path, is_root) VALUES (1, ?1, 0)",
                        params![f.folder],
                    )?;
                    ordner_ids.insert(f.folder.clone(), tx.last_insert_rowid());
                }
            }
            tx.commit()?;
        }
        for chunk in funde.chunks(BUENDEL) {
            let tx = conn.transaction()?;
            {
                let mut st = tx.prepare_cached(
                    "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, format,
                     sort_time, imported_at, import_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)",
                )?;
                for f in chunk {
                    let ext = f.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                    st.execute(params![
                        ordner_ids[&f.folder],
                        f.name,
                        natural_key_stub(&f.name),
                        f.size as i64,
                        f.mtime_ns,
                        format!("raw:{ext}"),
                        f.mtime_ns / 1_000_000_000,
                        jetzt,
                    ])?;
                }
            }
            tx.commit()?;
        }
        let i = t.elapsed().as_secs_f64() * 1e3;
        let n: i64 = conn.query_row("SELECT count(*) FROM images", [], |r| r.get(0))?;
        assert_eq!(n as usize, ZEILEN);
        drop(conn);
        let rs = ZEILEN as f64 / (i / 1e3);
        println!(
            "[n6-spike] insert Lauf {lauf}: walk+stat {w:.1} ms, insert {i:.1} ms ({rs:.0} Zeilen/s), Summe {:.1} ms",
            w + i
        );
        walk_ms.push(w);
        insert_ms.push(i);
        rows_s.push(rs);
        summe.push(w + i);
    }
    summary("walk_stat_10k_ms", "ms", &walk_ms, false);
    summary("insert_10k_ms", "ms", &insert_ms, false);
    summary("insert_rows_per_s", "Zeilen/s", &rows_s, true);
    summary("g4_schaetzung_ms (walk+insert)", "ms", &summe, false);
    Ok(())
}

/// Synthetischer Katalog wie A67: 10 000 Zeilen, fester Seed.
fn fill_synthetic(conn: &mut Connection) -> Res<()> {
    let mut rng = Rng::new(0x4C55_4D4E);
    let jetzt = now_ms();
    conn.execute(
        "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
         VALUES ('fixed', 'path:/', '/', ?1)",
        params![jetzt],
    )?;
    {
        let tx = conn.transaction()?;
        for i in 0..ORDNER {
            let jahr = 2023 + i / 17;
            tx.execute(
                "INSERT INTO folders (volume_id, rel_path) VALUES (1, ?1)",
                params![format!("{jahr}/{jahr}-{:02}-{:02}", 1 + i % 12, 1 + i % 28)],
            )?;
        }
        tx.commit()?;
    }
    let start = 1_672_531_200i64; // 2023-01-01
    let drei_jahre = 3 * 365 * 86_400i64;
    let mut nr = 1u32;
    let tx = conn.transaction()?;
    {
        let mut st = tx.prepare_cached(
            "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, format,
             captured_at, sort_time, rating, color_label, flag, imported_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'raw:nef', ?6, ?6, ?7, ?8, ?9, ?10)",
        )?;
        for _ in 0..ZEILEN {
            nr += 1 + rng.below(3) as u32; // Luecken
            let praefix = if rng.below(5) == 0 { "dsc_" } else { "DSC_" };
            let ext = if rng.below(4) == 0 { "JPG" } else { "NEF" };
            let name = format!("{praefix}{nr:04}.{ext}");
            let t = start + rng.below(drei_jahre as u64) as i64;
            let r = rng.unit();
            let rating = if r < 0.60 {
                0
            } else if r < 0.70 {
                1
            } else if r < 0.80 {
                2
            } else if r < 0.90 {
                3
            } else if r < 0.97 {
                4
            } else {
                5
            };
            let f = rng.unit();
            let flag = if f < 0.05 {
                "reject"
            } else if f < 0.15 {
                "pick"
            } else {
                "none"
            };
            let label: Option<&str> = if rng.unit() < 0.8 {
                None
            } else {
                Some(["red", "yellow", "green", "blue", "purple"][rng.below(5) as usize])
            };
            st.execute(params![
                1 + rng.below(ORDNER as u64) as i64,
                name,
                natural_key_stub(&name),
                20_000_000 + rng.below(20_000_000) as i64,
                t * 1_000_000_000,
                t,
                rating,
                label,
                flag,
                jetzt,
            ])?;
        }
    }
    tx.commit()?;
    Ok(())
}

const SORTS: &[(&str, &str)] = &[
    ("CreatedDesc", "sort_time DESC, id"),
    ("CreatedAsc", "sort_time ASC, id"),
    ("RatingDesc", "rating DESC, sort_time DESC, id"),
    ("NameAsc", "name_key ASC, id"),
];

const FILTERS: &[(&str, &str)] = &[
    ("alle", "1"),
    ("ab3", "rating >= 3"),
    (
        "rot+ohne",
        "(color_label IN ('red') OR color_label IS NULL)",
    ),
    ("pick", "flag = 'pick'"),
    ("ab1+none", "rating >= 1 AND flag = 'none'"),
    (
        "ordner2024+ab1+farben",
        "folder_id IN (SELECT id FROM folders WHERE volume_id = 1 AND (rel_path = '2024' OR \
         (rel_path >= '2024' || '/' AND rel_path < '2024' || '0'))) AND rating >= 1 AND \
         color_label IN ('red','green','blue')",
    ),
];

pub fn run_query(runs: usize) -> Res<()> {
    let db = PathBuf::from("/tmp/n6-spike-query.sqlite");
    let iters = 10;
    let mut p95_runs = Vec::new();
    let mut max_runs = Vec::new();
    let mut batch_p95_runs = Vec::new();
    let mut batch_max_runs = Vec::new();
    for lauf in 1..=runs {
        let mut conn = open_fresh(&db)?;
        let t = Instant::now();
        fill_synthetic(&mut conn)?;
        let fill = t.elapsed().as_secs_f64() * 1e3;
        let mut alle = Vec::new();
        let mut zeilen = Vec::new();
        for (sname, order) in SORTS {
            for (fname, wh) in FILTERS {
                let sql = format!("SELECT id FROM images WHERE {wh} ORDER BY {order}");
                let mut st = conn.prepare(&sql)?;
                let mut count = conn.prepare("SELECT count(*) FROM images")?;
                let mut ms = Vec::new();
                let mut n = 0;
                for _ in 0..iters {
                    let t = Instant::now();
                    let ids: Vec<i64> =
                        st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
                    let total: i64 = count.query_row([], |r| r.get(0))?;
                    ms.push(t.elapsed().as_secs_f64() * 1e3);
                    n = ids.len();
                    assert_eq!(total as usize, ZEILEN);
                }
                zeilen.push(format!(
                    "{sname}/{fname}: {n} Treffer, median {:.2} ms, max {:.2} ms",
                    quantile(&ms, 0.5),
                    max(&ms)
                ));
                alle.extend(ms);
            }
        }
        if lauf == 1 {
            for z in &zeilen {
                println!("[n6-spike] query Lauf 1 {z}");
            }
        }
        // G8: Stapel-Bewertung 500 IDs in einer Transaktion.
        let ids: Vec<i64> = {
            let mut st = conn.prepare("SELECT id FROM images ORDER BY id LIMIT 500 OFFSET 4000")?;
            st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        let mut batch = Vec::new();
        for k in 0..20 {
            let t = Instant::now();
            let tx = conn.transaction()?;
            {
                let mut st = tx.prepare_cached(
                    "UPDATE images SET rating = ?1, meta_changed_at = ?2 WHERE id = ?3",
                )?;
                for id in &ids {
                    st.execute(params![(k % 5) + 1, now_ms(), id])?;
                }
            }
            tx.commit()?;
            batch.push(t.elapsed().as_secs_f64() * 1e3);
        }
        let p95 = quantile(&alle, 0.95);
        println!(
            "[n6-spike] query Lauf {lauf}: Fuellen {fill:.0} ms, {} Abfragen p95 {p95:.2} ms, max {:.2} ms, Mittel {:.2} ms; Stapel 500 p95 {:.2} ms, max {:.2} ms",
            alle.len(),
            max(&alle),
            mean(&alle),
            quantile(&batch, 0.95),
            max(&batch)
        );
        p95_runs.push(p95);
        max_runs.push(max(&alle));
        batch_p95_runs.push(quantile(&batch, 0.95));
        batch_max_runs.push(max(&batch));
    }
    summary("query_p95_ms (G7)", "ms", &p95_runs, false);
    summary("query_max_ms", "ms", &max_runs, false);
    summary("meta_batch_500_p95_ms (G8)", "ms", &batch_p95_runs, false);
    summary("meta_batch_500_max_ms", "ms", &batch_max_runs, false);
    Ok(())
}
