//! Katalog-Datei: Schema 001, Oeffnen, Sperre, Migrationen, Sicherung
//! (Spec N6 „Start, Katalog öffnen, Migration“, Plan Task 2).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use lumen_catalog::db::{
    APPLICATION_ID, BACKUPS_KEPT, CatalogLock, CatalogPaths, KNOWN_VERSION, MIGRATIONS, close,
    latest_backup, mark_clean, open_db, open_db_with, open_reader, quarantine_and_recreate,
    restore_backup,
};
use lumen_catalog::{OpenError, OpenMode};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

/// 2026-12-06 12:00:00 UTC.
const T0: i64 = 1_796_558_400_000;
const STUNDE: i64 = 3_600_000;

/// Temp-Ordner je Test, wird beim Drop geloescht.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "lumen-catalog-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn paths(&self) -> CatalogPaths {
        CatalogPaths {
            data_dir: self.0.join("data"),
            cache_dir: self.0.join("cache"),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sha(p: &Path) -> [u8; 32] {
    Sha256::digest(std::fs::read(p).unwrap()).into()
}

fn neu(paths: &CatalogPaths) -> Connection {
    let (conn, info) = open_db(paths, T0).unwrap();
    assert!(info.created);
    conn
}

/// Katalog nur mit Stufe 1 (N6-Stand): Ausgangspunkt der Migrationsregel-
/// Tests mit den Test-Stufen `liste(n)` (N7: die echte Stufe 2 ist Teil von
/// `MIGRATIONS`, `tests/migrations.rs`).
fn neu_v1(paths: &CatalogPaths) -> Connection {
    let (conn, info) = open_db_with(paths, T0, &liste(1)).unwrap();
    assert!(info.created);
    conn
}

fn user_version(conn: &Connection) -> u32 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

fn meta(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM catalog_meta NOT INDEXED WHERE key = ?1",
        [key],
        |r| r.get(0),
    )
    .ok()
}

fn sicherungen(paths: &CatalogPaths) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = match std::fs::read_dir(paths.backups()) {
        Ok(rd) => rd.map(|e| e.unwrap().path()).collect(),
        Err(_) => Vec::new(),
    };
    v.sort();
    v
}

/// Leere SQLite-Datei mit gueltigem Kopf, ohne Tabellen.
fn leere_sqlite(p: &Path, app_id: i32, user_version: u32, sql: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let c = Connection::open(p).unwrap();
    c.pragma_update(None, "application_id", app_id).unwrap();
    c.pragma_update(None, "user_version", user_version).unwrap();
    c.execute_batch(sql).unwrap();
    c.execute_batch("VACUUM").unwrap();
}

fn mit_bild(conn: &Connection, name: &str) -> i64 {
    conn.execute_batch(
        "INSERT OR IGNORE INTO volumes (id, kind, identity, last_mount_path, last_seen_at)
           VALUES (1, 'fixed', 'path:/', '/', 0);
         INSERT OR IGNORE INTO folders (id, volume_id, rel_path) VALUES (1, 1, '');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time, imported_at)
         VALUES (1, ?1, ?2, 1, 0, 0, 0)",
        rusqlite::params![name, name.as_bytes()],
    )
    .unwrap();
    conn.last_insert_rowid()
}

const MIG_2: &str = "CREATE TABLE test_v2 (x INTEGER NOT NULL);";
const MIG_3: &str = "ALTER TABLE test_v2 ADD COLUMN y TEXT;";
const MIG_4: &str = "CREATE TABLE test_v4 (x);";
const MIG_5: &str = "CREATE TABLE test_v5 (x);";

fn liste(n: usize) -> Vec<(u32, &'static str)> {
    let alle = [
        (1, MIGRATIONS[0].1),
        (2, MIG_2),
        (3, MIG_3),
        (4, MIG_4),
        (5, MIG_5),
    ];
    alle[..n].to_vec()
}

#[test]
fn neuer_katalog_schema_snapshot() {
    let t = TempDir::new("schema");
    let paths = t.paths();
    let conn = neu(&paths);
    let mut stmt = conn
        .prepare("SELECT type, name, sql FROM sqlite_schema ORDER BY name")
        .unwrap();
    let zeilen: Vec<String> = stmt
        .query_map([], |r| {
            Ok(format!(
                "{} {}\n{}\n",
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?
                    .unwrap_or_else(|| "NULL".into())
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    insta::assert_snapshot!(zeilen.join("\n"));

    assert_eq!(KNOWN_VERSION, 4);
    assert_eq!(user_version(&conn), 4);
    let app: i32 = conn
        .pragma_query_value(None, "application_id", |r| r.get(0))
        .unwrap();
    assert_eq!(app, 0x4C55_4D4E);
    assert_eq!(app, APPLICATION_ID);
    let uuid = meta(&conn, "catalog_uuid").unwrap();
    assert_eq!(uuid.len(), 32);
    assert!(
        uuid.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    assert_eq!(meta(&conn, "created_at").unwrap(), T0.to_string());
    assert!(meta(&conn, "created_by").unwrap().starts_with("Lumen "));
    assert_eq!(meta(&conn, "clean_shutdown").unwrap(), "0", "laeuft gerade");
}

#[test]
fn pragmas_gesetzt() {
    let t = TempDir::new("pragmas");
    let paths = t.paths();
    let conn = neu(&paths);
    let jm: String = conn
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(jm, "wal");
    let fk: i64 = conn
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .unwrap();
    assert_eq!(fk, 1);
    let sync: i64 = conn
        .pragma_query_value(None, "synchronous", |r| r.get(0))
        .unwrap();
    assert_eq!(sync, 1, "NORMAL");
    let bt: i64 = conn
        .pragma_query_value(None, "busy_timeout", |r| r.get(0))
        .unwrap();
    assert_eq!(bt, 5000);
    let cs: i64 = conn
        .pragma_query_value(None, "cache_size", |r| r.get(0))
        .unwrap();
    assert_eq!(cs, -16000);
    let ts: i64 = conn
        .pragma_query_value(None, "temp_store", |r| r.get(0))
        .unwrap();
    assert_eq!(ts, 2, "MEMORY");

    let leser = open_reader(&paths).unwrap();
    let qo: i64 = leser
        .pragma_query_value(None, "query_only", |r| r.get(0))
        .unwrap();
    assert_eq!(qo, 1);
    assert!(leser.execute_batch("DELETE FROM images").is_err());
    let fk: i64 = leser
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .unwrap();
    assert_eq!(fk, 1);
}

#[test]
fn neuere_version_nie_geoeffnet() {
    let t = TempDir::new("neuer");
    let paths = t.paths();
    leere_sqlite(
        &paths.catalog(),
        APPLICATION_ID,
        KNOWN_VERSION + 1,
        "CREATE TABLE catalog_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    );
    let vorher = sha(&paths.catalog());
    let err = open_db(&paths, T0).unwrap_err();
    assert_eq!(
        err,
        OpenError::Newer {
            found: KNOWN_VERSION + 1,
            known: KNOWN_VERSION
        }
    );
    assert_eq!(sha(&paths.catalog()), vorher);
    let wal = paths.data_dir.join("catalog.sqlite-wal");
    assert!(!wal.exists(), "keine -wal-Datei neu");
    assert!(sicherungen(&paths).is_empty());
}

#[test]
fn fremde_application_id() {
    let t = TempDir::new("fremd");
    let paths = t.paths();
    leere_sqlite(&paths.catalog(), 7, 0, "CREATE TABLE x (a);");
    let vorher = sha(&paths.catalog());
    assert_eq!(open_db(&paths, T0).unwrap_err(), OpenError::Foreign);
    assert_eq!(sha(&paths.catalog()), vorher);

    // application_id 0 und leeres Schema: wird angelegt.
    let t = TempDir::new("leer");
    let paths = t.paths();
    leere_sqlite(&paths.catalog(), 0, 0, "");
    let (conn, info) = open_db(&paths, T0).unwrap();
    assert!(info.created);
    assert_eq!(user_version(&conn), KNOWN_VERSION);

    // application_id 0 mit fremder Tabelle: fremd, unveraendert.
    let t = TempDir::new("fremd0");
    let paths = t.paths();
    leere_sqlite(&paths.catalog(), 0, 0, "CREATE TABLE x (a);");
    let vorher = sha(&paths.catalog());
    assert_eq!(open_db(&paths, T0).unwrap_err(), OpenError::Foreign);
    assert_eq!(sha(&paths.catalog()), vorher);
}

#[test]
fn zweite_instanz_gesperrt() {
    let t = TempDir::new("sperre");
    let paths = t.paths();
    let erste = CatalogLock::acquire(&paths.lock()).unwrap();
    assert!(matches!(
        CatalogLock::acquire(&paths.lock()),
        Err(OpenError::Locked)
    ));
    drop(erste);
    let _zweite = CatalogLock::acquire(&paths.lock()).unwrap();
}

#[test]
fn migration_mit_sicherung() {
    let t = TempDir::new("migration");
    let paths = t.paths();
    drop(neu_v1(&paths));

    let (conn, info) = open_db_with(&paths, T0 + 1_000, &liste(2)).unwrap();
    assert!(!info.created);
    assert_eq!(info.migrated_from, Some(1));
    let backup = info.backup.clone().unwrap();
    assert_eq!(
        backup,
        paths.backups().join("catalog-v1-20261206-120001.sqlite")
    );
    assert_eq!(user_version(&conn), 2);
    drop(conn);
    let alt = Connection::open(&backup).unwrap();
    assert_eq!(user_version(&alt), 1, "Sicherung oeffnet mit v1");
    drop(alt);

    for n in 3..=5 {
        let (_c, info) = open_db_with(&paths, T0 + n as i64 * 1_000, &liste(n)).unwrap();
        assert_eq!(info.migrated_from, Some(n as u32 - 1));
    }
    let s = sicherungen(&paths);
    assert_eq!(s.len(), BACKUPS_KEPT, "{s:?}");
    assert_eq!(
        s,
        vec![
            paths.backups().join("catalog-v2-20261206-120003.sqlite"),
            paths.backups().join("catalog-v3-20261206-120004.sqlite"),
            paths.backups().join("catalog-v4-20261206-120005.sqlite"),
        ]
    );
}

#[test]
fn migration_scheitert_rollback() {
    let t = TempDir::new("rollback");
    let paths = t.paths();
    drop(neu_v1(&paths));
    let kaputt = [
        (1, MIGRATIONS[0].1),
        (2, "CREATE TABLE halb (x); DAS IST KEIN SQL;"),
    ];
    match open_db_with(&paths, T0 + 1_000, &kaputt) {
        Err(OpenError::Migration { step, backup, .. }) => {
            assert_eq!(step, 2);
            assert!(backup.exists());
        }
        other => panic!("erwartet Migration-Fehler, bekommen {other:?}"),
    }
    let c = Connection::open(paths.catalog()).unwrap();
    assert_eq!(user_version(&c), 1);
    let halb: i64 = c
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name = 'halb'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(halb, 0, "Stufe zurueckgerollt");
}

#[test]
fn jede_zwischenversion_bis_zum_ende() {
    let t = TempDir::new("zwischen");
    let paths = t.paths();
    let conn = neu_v1(&paths);
    let a = mit_bild(&conn, "DSC_0001.NEF");
    let b = mit_bild(&conn, "DSC_0002.NEF");
    drop(conn);

    let (conn, info) = open_db_with(&paths, T0 + 1_000, &liste(3)).unwrap();
    assert_eq!(info.migrated_from, Some(1));
    assert_eq!(user_version(&conn), 3);
    conn.execute("INSERT INTO test_v2 (x, y) VALUES (1, 'v3')", [])
        .unwrap();
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM images ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(ids, vec![a, b]);
}

/// Byte-Offset `page_size * 2 + 100` (Seite 3) ueberschreiben.
fn seite_3_zerstoeren(p: &Path) {
    let mut bytes = std::fs::read(p).unwrap();
    let page_size = u32::from(u16::from_be_bytes([bytes[16], bytes[17]])) as usize;
    let page_size = if page_size == 1 { 65_536 } else { page_size };
    assert!(bytes.len() >= page_size * 4, "Testkatalog mit >= 4 Seiten");
    let start = page_size * 2 + 100;
    for b in &mut bytes[start..start + 200] {
        *b = 0xA5;
    }
    // Seitenkopf von Seite 3 ebenfalls ungueltig machen.
    bytes[page_size * 2] = 0x42;
    std::fs::write(p, bytes).unwrap();
}

#[test]
fn quick_check_nur_nach_unsauberem_ende() {
    // Unsauberes Ende ohne Schaden: nur Hinweis.
    let t = TempDir::new("unsauber");
    let paths = t.paths();
    drop(neu(&paths)); // ohne close: clean_shutdown bleibt 0
    let (conn, info) = open_db(&paths, T0).unwrap();
    assert!(info.was_unclean);
    mark_clean(&conn, true);
    drop(conn);
    let (conn, info) = open_db(&paths, T0).unwrap();
    assert!(!info.was_unclean);
    drop(conn);

    // Schaden nach unsauberem Ende, ohne Sicherung.
    seite_3_zerstoeren(&paths.catalog());
    assert_eq!(
        open_db(&paths, T0).unwrap_err(),
        OpenError::Corrupt { backup: None }
    );

    // Schaden nach unsauberem Ende, mit Sicherung.
    let t = TempDir::new("unsauber-sicherung");
    let paths = t.paths();
    close(neu(&paths), &paths, T0);
    let backup = latest_backup(&paths).unwrap();
    drop(open_db(&paths, T0 + STUNDE).unwrap().0); // Absturz
    seite_3_zerstoeren(&paths.catalog());
    assert_eq!(
        open_db(&paths, T0 + 2 * STUNDE).unwrap_err(),
        OpenError::Corrupt {
            backup: Some(backup)
        }
    );

    // Sauber beendet: kein quick_check, Oeffnen gelingt trotz Schaden.
    let t = TempDir::new("sauber");
    let paths = t.paths();
    let conn = neu(&paths);
    mark_clean(&conn, true);
    drop(conn);
    seite_3_zerstoeren(&paths.catalog());
    let (_conn, info) = open_db(&paths, T0).unwrap();
    assert!(!info.was_unclean);
}

#[test]
fn kopf_zerstoert_ist_fremd() {
    let t = TempDir::new("kopf");
    let paths = t.paths();
    close(neu(&paths), &paths, T0);
    let mut bytes = std::fs::read(paths.catalog()).unwrap();
    for b in &mut bytes[..100] {
        *b = 0x5A;
    }
    std::fs::write(paths.catalog(), bytes).unwrap();
    let vorher = sha(&paths.catalog());
    assert_eq!(open_db(&paths, T0).unwrap_err(), OpenError::Foreign);
    assert_eq!(sha(&paths.catalog()), vorher);
}

#[test]
fn sicherung_wiederherstellen() {
    let t = TempDir::new("restore");
    let paths = t.paths();
    let conn = neu(&paths);
    let a = mit_bild(&conn, "DSC_0001.NEF");
    let uuid = meta(&conn, "catalog_uuid").unwrap();
    close(conn, &paths, T0);
    let backup = latest_backup(&paths).unwrap();

    // Nach der Sicherung: weiteres Bild, dann Schaden.
    let (conn, _) = open_db(&paths, T0 + STUNDE).unwrap();
    mit_bild(&conn, "DSC_0002.NEF");
    drop(conn);
    seite_3_zerstoeren(&paths.catalog());
    assert!(matches!(
        open_db(&paths, T0 + 2 * STUNDE),
        Err(OpenError::Corrupt { backup: Some(_) })
    ));

    restore_backup(&paths, &backup, T0 + 3 * STUNDE).unwrap();
    let quarantaene = paths
        .data_dir
        .join("catalog.sqlite.corrupt-20261206-150000");
    assert!(quarantaene.exists());
    let (conn, info) = open_db(&paths, T0 + 3 * STUNDE).unwrap();
    assert!(!info.created);
    assert!(!info.was_unclean, "Sicherung gilt als sauber");
    assert_eq!(meta(&conn, "catalog_uuid").unwrap(), uuid);
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM images")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(ids, vec![a], "Stand der Sicherung");
}

#[test]
fn quarantaene_und_neu() {
    let t = TempDir::new("quarantaene");
    let paths = t.paths();
    let conn = neu(&paths);
    let alt = meta(&conn, "catalog_uuid").unwrap();
    drop(conn);
    quarantine_and_recreate(&paths, T0).unwrap();
    assert!(
        paths
            .data_dir
            .join("catalog.sqlite.corrupt-20261206-120000")
            .exists()
    );
    assert!(!paths.catalog().exists());
    let (conn, info) = open_db(&paths, T0).unwrap();
    assert!(info.created);
    assert_ne!(meta(&conn, "catalog_uuid").unwrap(), alt);
}

#[test]
fn taegliche_sicherung_beim_beenden() {
    let t = TempDir::new("taeglich");
    let paths = t.paths();
    close(neu(&paths), &paths, T0);
    assert_eq!(
        sicherungen(&paths),
        vec![paths.backups().join("catalog-v4-20261206-120000.sqlite")]
    );
    let sicherung = Connection::open(&sicherungen(&paths)[0]).unwrap();
    assert_eq!(meta(&sicherung, "clean_shutdown").unwrap(), "1");
    drop(sicherung);

    let (conn, info) = open_db(&paths, T0 + STUNDE).unwrap();
    assert!(!info.was_unclean);
    close(conn, &paths, T0 + STUNDE);
    assert_eq!(sicherungen(&paths).len(), 1, "1 h spaeter keine neue");

    for (i, h) in [25, 50, 75, 100].into_iter().enumerate() {
        let (conn, _) = open_db(&paths, T0 + h * STUNDE).unwrap();
        close(conn, &paths, T0 + h * STUNDE);
        assert_eq!(sicherungen(&paths).len(), (i + 2).min(BACKUPS_KEPT));
    }
    assert_eq!(
        latest_backup(&paths).unwrap(),
        paths.backups().join("catalog-v4-20261210-160000.sqlite")
    );
}

#[test]
fn autoincrement_ids_nie_wiederverwendet() {
    let t = TempDir::new("autoinc");
    let paths = t.paths();
    let conn = neu(&paths);
    let a = mit_bild(&conn, "DSC_0001.NEF");
    conn.execute("DELETE FROM images WHERE id = ?1", [a])
        .unwrap();
    let b = mit_bild(&conn, "DSC_0002.NEF");
    assert!(b > a, "{b} > {a}");
}

#[test]
fn pfade_der_ablage() {
    let p = CatalogPaths {
        data_dir: PathBuf::from("/d"),
        cache_dir: PathBuf::from("/c"),
    };
    assert_eq!(p.catalog(), PathBuf::from("/d/catalog.sqlite"));
    assert_eq!(p.lock(), PathBuf::from("/d/catalog.lock"));
    assert_eq!(p.backups(), PathBuf::from("/d/backups"));
    assert_eq!(p.thumbs_db(), PathBuf::from("/c/thumbs.sqlite"));
    assert_eq!(p.thumbs_dir(), PathBuf::from("/c/thumbs"));
}

/// Messung fuer Plan-Ruling 11 (Ziel < 300 ms bei 10 000 Bildern, nur
/// Ledger): `cargo test --release -p lumen-catalog --test db -- --ignored
/// --nocapture sicherung_10k_messen` auf testbox.
#[test]
#[ignore = "Messung, nur von Hand"]
fn sicherung_10k_messen() {
    let t = TempDir::new("messung");
    let paths = t.paths();
    let mut conn = neu(&paths);
    let state = format!(
        "{{\"adjustments\":{{\"exposure\":0.35{}}}}}",
        ",\"x\":0.1".repeat(150)
    );
    let tx = conn.transaction().unwrap();
    tx.execute_batch(
        "INSERT INTO volumes (id, kind, identity, last_mount_path, last_seen_at)
           VALUES (1, 'fixed', 'path:/', '/', 0);",
    )
    .unwrap();
    for f in 0..50 {
        tx.execute(
            "INSERT INTO folders (id, volume_id, rel_path) VALUES (?1, 1, ?2)",
            rusqlite::params![
                f + 1,
                format!("2026/2026-{:02}-{:02}", f / 28 + 1, f % 28 + 1)
            ],
        )
        .unwrap();
    }
    for i in 0..10_000i64 {
        let name = format!("DSC_{i:05}.NEF");
        tx.execute(
            "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
               imported_at, make, model, lens, focal_len, iso, f_number, exposure_time,
               content_sha256, hash_state, format, width, height, captured_at)
             VALUES (?1, ?2, ?3, 25000000, ?4, ?4, 0, 'NIKON CORPORATION', 'NIKON Z 6_3',
               'NIKKOR Z 24-120mm f/4 S', 50.0, 400, 4.0, '1/250', ?5, 'done', 'raw:nef',
               6048, 4032, ?4)",
            rusqlite::params![
                i % 50 + 1,
                name,
                name.as_bytes(),
                1_700_000_000 + i,
                Sha256::digest(name.as_bytes()).to_vec()
            ],
        )
        .unwrap();
        if i % 3 == 0 {
            tx.execute(
                "INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at)
                 VALUES (last_insert_rowid(), ?1, ?2, 1, 0)",
                rusqlite::params![state, Sha256::digest(state.as_bytes()).to_vec()],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    let wal = paths.data_dir.join("catalog.sqlite-wal");
    let size = std::fs::metadata(paths.catalog()).unwrap().len()
        + std::fs::metadata(&wal).map_or(0, |m| m.len());
    let start = std::time::Instant::now();
    close(conn, &paths, T0);
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    let backup = latest_backup(&paths).unwrap();
    println!(
        "MESSUNG close mit Sicherung: {ms:.1} ms, Katalog {size} B, Sicherung {} B",
        std::fs::metadata(&backup).unwrap().len()
    );
    let (conn, _) = open_db(&paths, T0 + STUNDE).unwrap();
    let start = std::time::Instant::now();
    close(conn, &paths, T0 + STUNDE);
    println!(
        "MESSUNG close ohne Sicherung: {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
}

/// Uhr hinter der juengsten Sicherung (zurueckgestellt, falsche RTC): die
/// eben geschriebene Sicherung darf die Rotation nie loeschen, weder bei der
/// Migration noch beim taeglichen Sichern; alte „Zukunfts“-Sicherungen
/// wandern zuerst hinaus, danach gilt wieder der 24-h-Takt.
#[test]
fn sicherung_bei_zurueckgestellter_uhr_bleibt() {
    let t = TempDir::new("uhr-zurueck");
    let paths = t.paths();
    let (conn, _) = open_db_with(&paths, T0 + 48 * STUNDE, &liste(1)).unwrap();
    close(conn, &paths, T0 + 48 * STUNDE);
    for h in [72, 96] {
        let (conn, _) = open_db_with(&paths, T0 + h * STUNDE, &liste(1)).unwrap();
        close(conn, &paths, T0 + h * STUNDE);
    }
    assert_eq!(sicherungen(&paths).len(), BACKUPS_KEPT);

    // Migration bei Uhr T0 (hinter allen drei Sicherungen).
    let (conn, info) = open_db_with(&paths, T0, &liste(2)).unwrap();
    let mig = info.backup.clone().unwrap();
    assert_eq!(
        mig,
        paths.backups().join("catalog-v1-20261206-120000.sqlite")
    );
    assert!(mig.exists(), "Migrationssicherung nach der Migration da");
    assert_eq!(sicherungen(&paths).len(), BACKUPS_KEPT);

    // Taegliche Sicherung bei derselben Uhr.
    close(conn, &paths, T0);
    let taeglich = paths.backups().join("catalog-v2-20261206-120000.sqlite");
    assert!(taeglich.exists(), "taegliche Sicherung nach close da");
    assert!(mig.exists(), "{:?}", sicherungen(&paths));
    assert_eq!(sicherungen(&paths).len(), BACKUPS_KEPT);

    // Die letzte Zukunfts-Sicherung faellt beim naechsten close heraus.
    let (conn, _) = open_db_with(&paths, T0 + STUNDE, &liste(2)).unwrap();
    close(conn, &paths, T0 + STUNDE);
    assert_eq!(
        sicherungen(&paths),
        vec![
            mig.clone(),
            paths.backups().join("catalog-v2-20261206-120000.sqlite"),
            paths.backups().join("catalog-v2-20261206-130000.sqlite"),
        ]
    );
    // Danach wieder der 24-h-Takt: keine Sicherung bei jedem close.
    let (conn, _) = open_db_with(&paths, T0 + 2 * STUNDE, &liste(2)).unwrap();
    close(conn, &paths, T0 + 2 * STUNDE);
    assert_eq!(sicherungen(&paths).len(), BACKUPS_KEPT);
    assert_eq!(
        latest_backup(&paths).unwrap(),
        paths.backups().join("catalog-v2-20261206-130000.sqlite")
    );
}

/// Seite `page` (1-basiert) im Seitenkopf ungueltig machen.
fn seite_zerstoeren(p: &Path, page: usize) {
    let mut bytes = std::fs::read(p).unwrap();
    let page_size = u32::from(u16::from_be_bytes([bytes[16], bytes[17]])) as usize;
    let page_size = if page_size == 1 { 65_536 } else { page_size };
    let start = page_size * (page - 1);
    assert!(bytes.len() >= start + page_size);
    for b in &mut bytes[start..start + 64] {
        *b = 0x42;
    }
    std::fs::write(p, bytes).unwrap();
}

/// Sauber beendeter Katalog (kein `quick_check`), dessen `catalog_meta`-Seite
/// beschaedigt ist: SQLite meldet SQLITE_CORRUPT → `Corrupt` mit Sicherung,
/// nicht der allgemeine `Sqlite`-Fehler.
#[test]
fn beschaedigte_meta_seite_ist_corrupt() {
    let t = TempDir::new("meta-seite");
    let paths = t.paths();
    close(neu(&paths), &paths, T0);
    let backup = latest_backup(&paths).unwrap();
    let root: i64 = {
        let c = Connection::open(paths.catalog()).unwrap();
        c.query_row(
            "SELECT rootpage FROM sqlite_schema WHERE name = 'catalog_meta'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(root > 1);
    seite_zerstoeren(&paths.catalog(), root as usize);
    assert_eq!(
        open_db(&paths, T0 + STUNDE).unwrap_err(),
        OpenError::Corrupt {
            backup: Some(backup)
        }
    );
}

/// `restore_backup` ist atomar: scheitert das Kopieren oder die Sicherung
/// taugt nicht, bleibt der alte Katalog unter seinem Namen, nichts wird
/// beiseitegelegt und keine Zwischendatei bleibt liegen.
#[test]
fn wiederherstellen_atomar() {
    let t = TempDir::new("restore-atomar");
    let paths = t.paths();
    close(neu(&paths), &paths, T0);
    let vorher = sha(&paths.catalog());
    let garbage = t.0.join("kaputt.sqlite");
    std::fs::write(&garbage, vec![0x5Au8; 8192]).unwrap();
    for quelle in [t.0.join("fehlt.sqlite"), garbage] {
        assert!(restore_backup(&paths, &quelle, T0 + STUNDE).is_err());
        assert_eq!(sha(&paths.catalog()), vorher, "{quelle:?}");
        let rest: Vec<String> = std::fs::read_dir(&paths.data_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains("corrupt") || n.contains("restore"))
            .collect();
        assert!(rest.is_empty(), "{rest:?}");
    }
    // Gueltige Sicherung: geht weiterhin, ohne Zwischendatei.
    let backup = latest_backup(&paths).unwrap();
    restore_backup(&paths, &backup, T0 + STUNDE).unwrap();
    assert!(!paths.data_dir.join("catalog.sqlite.restore-tmp").exists());
    let (_conn, info) = open_db(&paths, T0 + STUNDE).unwrap();
    assert!(!info.was_unclean);
}

/// CATALOGA-5: scheitert das letzte Umbenennen, liegt der alte Katalog
/// wieder bytegleich an seinem Platz (nichts beiseitegelegt, keine
/// Zwischendatei), `open_db` legt keinen neuen an.
#[test]
fn wiederherstellen_rename_scheitert_kein_neuer_katalog() {
    let t = TempDir::new("restore-rename");
    let paths = t.paths();
    close(neu(&paths), &paths, T0);
    let backup = latest_backup(&paths).unwrap();
    let (conn, _) = open_db(&paths, T0 + STUNDE).unwrap();
    mit_bild(&conn, "DSC_0002.NEF");
    close(conn, &paths, T0 + STUNDE);
    let vorher = sha(&paths.catalog());
    assert!(
        lumen_catalog::db::__restore_backup_fail_final(&paths, &backup, T0 + 2 * STUNDE).is_err()
    );
    assert_eq!(sha(&paths.catalog()), vorher);
    let rest: Vec<String> = std::fs::read_dir(&paths.data_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("corrupt") || n.contains("restore"))
        .collect();
    assert!(rest.is_empty(), "{rest:?}");
    let (_conn, info) = open_db(&paths, T0 + 2 * STUNDE).unwrap();
    assert!(!info.created);
}

/// CATALOGA-9: nach dem Einsetzen einer Sicherung vergibt der Katalog keine
/// Id erneut, die nach der Sicherung schon vergeben war.
#[test]
fn wiederherstellen_ids_nicht_wiederverwendet() {
    let t = TempDir::new("restore-ids");
    let paths = t.paths();
    let conn = neu(&paths);
    assert_eq!(mit_bild(&conn, "DSC_0001.NEF"), 1);
    close(conn, &paths, T0);
    let backup = latest_backup(&paths).unwrap();
    let (conn, _) = open_db(&paths, T0 + STUNDE).unwrap();
    assert_eq!(mit_bild(&conn, "DSC_0002.NEF"), 2);
    assert_eq!(mit_bild(&conn, "DSC_0003.NEF"), 3);
    drop(conn);
    restore_backup(&paths, &backup, T0 + 2 * STUNDE).unwrap();
    let (conn, _) = open_db(&paths, T0 + 2 * STUNDE).unwrap();
    let neu_id = mit_bild(&conn, "DSC_0004.NEF");
    assert!(neu_id > 3, "{neu_id}");
}

/// CATALOGA-9: ist der alte Katalog unlesbar, werden die Zaehler grosszuegig
/// erhoeht.
#[test]
fn wiederherstellen_unlesbar_ids_erhoeht() {
    let t = TempDir::new("restore-ids-kaputt");
    let paths = t.paths();
    let conn = neu(&paths);
    mit_bild(&conn, "DSC_0001.NEF");
    close(conn, &paths, T0);
    let backup = latest_backup(&paths).unwrap();
    std::fs::write(paths.catalog(), vec![0x5Au8; 8192]).unwrap();
    restore_backup(&paths, &backup, T0 + STUNDE).unwrap();
    let (conn, _) = open_db(&paths, T0 + STUNDE).unwrap();
    assert!(mit_bild(&conn, "DSC_0002.NEF") > 1_000);
}

/// CATALOGA-10: eine liegengebliebene `-wal` ohne Hauptdatei fliesst nie in
/// einen neu angelegten Katalog ein.
#[test]
fn neuer_katalog_ignoriert_alte_wal() {
    let t = TempDir::new("alte-wal");
    let paths = t.paths();
    let conn = neu(&paths);
    conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    for i in 0..20 {
        mit_bild(&conn, &format!("DSC_{i:04}.NEF"));
    }
    // WAL mit Daten sichern, dann Verbindung schliessen (Checkpoint) und
    // den Stand vor dem Schliessen wiederherstellen.
    let wal = paths.data_dir.join("catalog.sqlite-wal");
    let wal_bytes = std::fs::read(&wal).unwrap();
    assert!(!wal_bytes.is_empty());
    drop(conn);
    std::fs::remove_file(paths.catalog()).unwrap();
    let _ = std::fs::remove_file(paths.data_dir.join("catalog.sqlite-shm"));
    std::fs::write(&wal, &wal_bytes).unwrap();
    let (conn, info) = open_db(&paths, T0 + STUNDE).unwrap();
    assert!(info.created);
    let n: i64 = conn
        .query_row("SELECT count(*) FROM images", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
    let ok: String = conn
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ok, "ok");
}

// --- N11: Oeffnen ohne Anlegen (`OpenMode::MustExist`) -----------------------

/// Wartet auf `Opened` bzw. `OpenFailed` eines `Catalog`.
fn oeffnen_ergebnis(cat: &lumen_catalog::Catalog) -> Result<(), OpenError> {
    let ende = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        for ev in cat.poll() {
            match ev {
                lumen_catalog::CatalogEvent::Opened(_) => return Ok(()),
                lumen_catalog::CatalogEvent::OpenFailed(e) => return Err(e),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < ende, "kein Oeffnen-Ergebnis");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn still() -> lumen_catalog::Notify {
    std::sync::Arc::new(|| {})
}

#[test]
fn must_exist_fehlender_ordner_legt_nichts_an() {
    let t = TempDir::new("must-fehlt");
    let paths = t.paths();
    let cat = lumen_catalog::Catalog::open_with_mode(paths.clone(), OpenMode::MustExist, still());
    let err = oeffnen_ergebnis(&cat).unwrap_err();
    assert_eq!(
        err,
        OpenError::Missing {
            dir: paths.data_dir.clone()
        }
    );
    assert_eq!(
        err.to_string(),
        format!(
            "Lumen-Ordner nicht erreichbar: {}",
            paths.data_dir.display()
        )
    );
    cat.shutdown();
    assert!(!paths.data_dir.exists(), "data_dir angelegt");
    assert!(!paths.cache_dir.exists(), "cache_dir angelegt");
}

#[test]
fn must_exist_leerer_ordner_bleibt_leer() {
    let t = TempDir::new("must-leer");
    let paths = t.paths();
    std::fs::create_dir_all(&paths.data_dir).unwrap();
    let cat = lumen_catalog::Catalog::open_with_mode(paths.clone(), OpenMode::MustExist, still());
    let err = oeffnen_ergebnis(&cat).unwrap_err();
    assert!(matches!(err, OpenError::Missing { .. }), "{err:?}");
    cat.shutdown();
    assert!(!paths.lock().exists(), "catalog.lock angelegt");
    let inhalt: Vec<_> = std::fs::read_dir(&paths.data_dir).unwrap().collect();
    assert!(inhalt.is_empty(), "data_dir nicht leer: {inhalt:?}");
    assert!(!paths.cache_dir.exists(), "cache_dir angelegt");
}

#[test]
fn must_exist_oeffnet_vorhandenen() {
    let t = TempDir::new("must-da");
    let paths = t.paths();
    let erst =
        lumen_catalog::Catalog::open_with_mode(paths.clone(), OpenMode::CreateIfMissing, still());
    oeffnen_ergebnis(&erst).unwrap();
    erst.shutdown();
    let cat = lumen_catalog::Catalog::open_with_mode(paths.clone(), OpenMode::MustExist, still());
    oeffnen_ergebnis(&cat).unwrap();
    cat.shutdown();
}
