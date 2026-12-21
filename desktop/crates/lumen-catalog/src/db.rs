//! Katalog-Datei: Ablage, Sperre, Oeffnen, Migrationen, Sicherung (Spec N6
//! „Datenmodell“ und „Start, Katalog öffnen, Migration“, A3/A4/A66).
//!
//! Regeln:
//! - `user_version` groesser als bekannt: nie oeffnen, nie migrieren; die
//!   Datei wird vorher am 100-Byte-Kopf geprueft und bleibt unberuehrt.
//! - Fremde `application_id` (≠ 0) oder `application_id = 0` mit Tabellen:
//!   keine Lumen-Datei. Neu angelegt wird nur, wenn die Datei fehlt oder
//!   `sqlite_schema` leer ist.
//! - Vor der ersten Migrationsstufe `VACUUM INTO backups/`, jede Stufe in
//!   eigener Transaktion (`execute_batch` + `PRAGMA user_version = n`).
//! - `PRAGMA quick_check` nur nach unsauberem Ende (`clean_shutdown = 0`).
//! - Beim sauberen Schliessen hoechstens einmal je 24 h eine Sicherung
//!   (Plan-Ruling 11), die letzten `BACKUPS_KEPT` bleiben. Die Rotation
//!   loescht nie die eben geschriebene Sicherung und raeumt Sicherungen mit
//!   Zeitstempel nach `now_ms` (Uhr zurueckgestellt) zuerst ab.
//!
//! Zeitstempel in Dateinamen (`JJJJMMTT-hhmmss`) sind UTC.
//! `catalog_meta` wird immer `NOT INDEXED` gelesen und geschrieben: so bleibt
//! `clean_shutdown` auch lesbar, wenn eine Indexseite beschaedigt ist.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, params};

use crate::OpenError;

/// Schema-Version, die dieser Stand kennt (`PRAGMA user_version`).
pub const KNOWN_VERSION: u32 = 4;
/// `PRAGMA application_id` = „LUMN“.
pub const APPLICATION_ID: i32 = 0x4C55_4D4E;
/// Migrationen `(Zielversion, SQL)`, aufsteigend und lueckenlos ab 1.
pub const MIGRATIONS: &[(u32, &str)] = &[
    (1, include_str!("../migrations/001_init.sql")),
    // N7: Presets, Tombstones, Batch-Rueckgaengig.
    (2, include_str!("../migrations/002_presets.sql")),
    // N9: Herkunft heruntergeladener/veroeffentlichter Presets.
    (3, include_str!("../migrations/003_marketplace.sql")),
    // N11: Urteil des Schaerfe-Checks je Bild.
    (4, include_str!("../migrations/004_sharpness.sql")),
];
/// So viele Sicherungen bleiben in `backups/`.
pub const BACKUPS_KEPT: usize = 3;
/// `catalog_meta.created_by`.
pub const WRITER: &str = concat!("Lumen ", env!("CARGO_PKG_VERSION"));

const CATALOG_FILE: &str = "catalog.sqlite";
const LOCK_FILE: &str = "catalog.lock";
const BACKUP_DIR: &str = "backups";
const BACKUP_PREFIX: &str = "catalog-v";
const BACKUP_EXT: &str = ".sqlite";
const THUMBS_DB: &str = "thumbs.sqlite";
const THUMBS_DIR: &str = "thumbs";
const CORRUPT_INFIX: &str = ".corrupt-";
const RESTORE_TMP: &str = "catalog.sqlite.restore-tmp";
const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";
const BUSY_TIMEOUT: Duration = Duration::from_millis(5000);
const MS_PER_DAY: i64 = 86_400_000;

/// Wie der Katalog geoeffnet wird (N11, Spec „Lumen-Ordner“).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenMode {
    /// Fehlt `catalog.sqlite`, wird er angelegt (samt Ordner).
    CreateIfMissing,
    /// Fehlt `catalog.sqlite`, meldet das Oeffnen `OpenError::Missing`,
    /// ohne irgendetwas anzulegen (kein Ordner, keine Sperre, kein Cache).
    MustExist,
}

/// Ablage des Katalogs (A4): `data_dir` = `app_dirs::data_dir()`,
/// `cache_dir` = `app_dirs::cache_dir()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl CatalogPaths {
    /// `data_dir/catalog.sqlite`.
    pub fn catalog(&self) -> PathBuf {
        self.data_dir.join(CATALOG_FILE)
    }

    /// `data_dir/catalog.lock`.
    pub fn lock(&self) -> PathBuf {
        self.data_dir.join(LOCK_FILE)
    }

    /// `data_dir/backups`.
    pub fn backups(&self) -> PathBuf {
        self.data_dir.join(BACKUP_DIR)
    }

    /// `cache_dir/thumbs.sqlite`.
    pub fn thumbs_db(&self) -> PathBuf {
        self.cache_dir.join(THUMBS_DB)
    }

    /// `cache_dir/thumbs` (1600er-Dateien `ab/cd/<id>-<sig>-1600.jpg`).
    pub fn thumbs_dir(&self) -> PathBuf {
        self.cache_dir.join(THUMBS_DIR)
    }
}

/// Exklusive Sperre auf `catalog.lock` (`File::try_lock`, A7). Wird mit dem
/// Wert freigegeben.
#[derive(Debug)]
pub struct CatalogLock {
    _file: File,
}

impl CatalogLock {
    /// Legt die Sperrdatei bei Bedarf an. Gehoert sie schon einer anderen
    /// Instanz (auch im selben Prozess): `OpenError::Locked`.
    pub fn acquire(path: &Path) -> Result<CatalogLock, OpenError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(CatalogLock { _file: file }),
            Err(TryLockError::WouldBlock) => Err(OpenError::Locked),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

/// Ergebnis von `open_db`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenInfo {
    pub catalog_uuid: String,
    /// Datei neu angelegt (fehlte oder `sqlite_schema` war leer).
    pub created: bool,
    /// Version vor der Migration, falls migriert wurde.
    pub migrated_from: Option<u32>,
    /// Sicherung vor der Migration.
    pub backup: Option<PathBuf>,
    /// Letzter Lauf endete ohne `close` (`clean_shutdown = 0`).
    pub was_unclean: bool,
}

/// Oeffnet (oder legt an) `paths.catalog()` mit `MIGRATIONS`. Danach gilt der
/// Lauf als offen (`clean_shutdown = 0`) bis `close`. Die Sperre haelt der
/// Aufrufer (`CatalogLock`).
pub fn open_db(paths: &CatalogPaths, now_ms: i64) -> Result<(Connection, OpenInfo), OpenError> {
    open_db_with(paths, now_ms, MIGRATIONS)
}

/// `open_db` mit eigener Migrationsliste (Tests der Migrationsregeln).
#[doc(hidden)]
pub fn open_db_with(
    paths: &CatalogPaths,
    now_ms: i64,
    migrations: &[(u32, &str)],
) -> Result<(Connection, OpenInfo), OpenError> {
    match open_inner(paths, now_ms, migrations) {
        Err(OpenError::Corrupt { backup: None }) => Err(OpenError::Corrupt {
            backup: latest_backup(paths),
        }),
        other => other,
    }
}

/// Was im 100-Byte-Kopf steht, bevor SQLite die Datei anfasst.
enum Header {
    Missing,
    Empty,
    NotSqlite,
    Sqlite {
        user_version: u32,
        application_id: i32,
    },
}

/// Was in einer `catalog.sqlite` steht, ohne sie zu oeffnen (N11, Ordner-
/// pruefung): nur der 100-Byte-Kopf, verglichen mit `KNOWN_VERSION`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogProbe {
    /// Datei gibt es nicht.
    Missing,
    /// Lumen-Katalog, gleich alt oder aelter (wird beim Oeffnen migriert).
    Lumen { user_version: u32 },
    /// Lumen-Katalog einer neueren Version.
    Newer { found: u32 },
    /// Keine Lumen-Datei (andere `application_id`, kein SQLite, leer oder
    /// nicht lesbar).
    Foreign,
}

/// Kopf von `path` lesen und einordnen (siehe `CatalogProbe`).
pub fn probe_catalog(path: &Path) -> CatalogProbe {
    match read_header(path) {
        Ok(Header::Missing) => CatalogProbe::Missing,
        Ok(Header::Sqlite {
            user_version,
            application_id,
        }) if application_id == APPLICATION_ID => {
            if user_version > KNOWN_VERSION {
                CatalogProbe::Newer {
                    found: user_version,
                }
            } else {
                CatalogProbe::Lumen { user_version }
            }
        }
        Ok(Header::Empty | Header::NotSqlite | Header::Sqlite { .. }) | Err(_) => {
            CatalogProbe::Foreign
        }
    }
}

fn read_header(path: &Path) -> Result<Header, OpenError> {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Header::Missing),
        Err(e) => return Err(e.into()),
    };
    let mut buf = [0u8; 100];
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    if n == 0 {
        return Ok(Header::Empty);
    }
    if n < buf.len() || &buf[..16] != SQLITE_MAGIC {
        return Ok(Header::NotSqlite);
    }
    Ok(Header::Sqlite {
        user_version: u32::from_be_bytes([buf[60], buf[61], buf[62], buf[63]]),
        application_id: i32::from_be_bytes([buf[68], buf[69], buf[70], buf[71]]),
    })
}

fn open_inner(
    paths: &CatalogPaths,
    now_ms: i64,
    migrations: &[(u32, &str)],
) -> Result<(Connection, OpenInfo), OpenError> {
    let known = migrations.last().map_or(0, |m| m.0);
    std::fs::create_dir_all(&paths.data_dir)?;
    let path = paths.catalog();

    // Erst der Kopf: neuere oder fremde Dateien oeffnet SQLite gar nicht
    // (kein -wal, keine -shm, Datei bytegleich).
    match read_header(&path)? {
        Header::Missing => set_aside_stale_sidecars(paths, now_ms)?,
        Header::Empty => {}
        Header::NotSqlite => return Err(OpenError::Foreign),
        Header::Sqlite {
            user_version,
            application_id,
        } => check_ids(user_version, application_id, known)?,
    }

    let conn = Connection::open(&path)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    // Massgeblich ist der Stand inklusive WAL; bis hierher nur gelesen.
    let user_version = pragma_u32(&conn, "user_version")?;
    let application_id: i32 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
    check_ids(user_version, application_id, known)?;
    let tables: i64 = conn.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;

    if tables == 0 {
        return create(conn, now_ms, migrations, known);
    }
    if application_id != APPLICATION_ID {
        return Err(OpenError::Foreign);
    }

    let was_unclean = read_meta(&conn, "clean_shutdown")?.as_deref() != Some("1");
    if was_unclean && !quick_check_ok(&conn)? {
        return Err(OpenError::Corrupt { backup: None });
    }
    set_pragmas(&conn)?;

    let mut migrated_from = None;
    let mut backup = None;
    if user_version < known {
        let b = backup_into(&conn, paths, user_version, now_ms)?;
        rotate_backups(paths, &b, now_ms);
        for &(step, sql) in migrations.iter().filter(|m| m.0 > user_version) {
            run_step(&conn, step, sql).map_err(|e| OpenError::Migration {
                step,
                backup: b.clone(),
                cause: e.to_string(),
            })?;
        }
        migrated_from = Some(user_version);
        backup = Some(b);
    }

    let catalog_uuid =
        read_meta(&conn, "catalog_uuid")?.ok_or(OpenError::Corrupt { backup: None })?;
    write_meta(&conn, "clean_shutdown", "0")?;
    Ok((
        conn,
        OpenInfo {
            catalog_uuid,
            created: false,
            migrated_from,
            backup,
            was_unclean,
        },
    ))
}

fn check_ids(user_version: u32, application_id: i32, known: u32) -> Result<(), OpenError> {
    if user_version > known {
        return Err(OpenError::Newer {
            found: user_version,
            known,
        });
    }
    if application_id != 0 && application_id != APPLICATION_ID {
        return Err(OpenError::Foreign);
    }
    Ok(())
}

/// Neue Datei: Pragmas, dann alle Stufen samt `catalog_meta` in einer
/// Transaktion (entweder ein vollstaendiger Katalog oder keiner).
fn create(
    mut conn: Connection,
    now_ms: i64,
    migrations: &[(u32, &str)],
    known: u32,
) -> Result<(Connection, OpenInfo), OpenError> {
    set_pragmas(&conn)?;
    let tx = conn.transaction()?;
    tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    for &(_, sql) in migrations {
        tx.execute_batch(sql)?;
    }
    tx.pragma_update(None, "user_version", known)?;
    let catalog_uuid: String =
        tx.query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0))?;
    tx.execute(
        "INSERT INTO catalog_meta (key, value) VALUES
           ('catalog_uuid', ?1), ('created_at', ?2), ('created_by', ?3), ('clean_shutdown', '0')",
        params![catalog_uuid, now_ms.to_string(), WRITER],
    )?;
    tx.commit()?;
    Ok((
        conn,
        OpenInfo {
            catalog_uuid,
            created: true,
            migrated_from: None,
            backup: None,
            was_unclean: false,
        },
    ))
}

fn run_step(conn: &Connection, step: u32, sql: &str) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(sql)?;
    tx.pragma_update(None, "user_version", step)?;
    tx.commit()
}

fn quick_check_ok(conn: &Connection) -> Result<bool, OpenError> {
    match conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0)) {
        Ok(s) => Ok(s == "ok"),
        Err(e) => match OpenError::from(e) {
            OpenError::Sqlite(_) | OpenError::Corrupt { .. } | OpenError::Foreign => Ok(false),
            other => Err(other),
        },
    }
}

fn pragma_u32(conn: &Connection, name: &str) -> rusqlite::Result<u32> {
    conn.pragma_query_value(None, name, |r| r.get(0))
}

fn set_pragmas(conn: &Connection) -> rusqlite::Result<()> {
    let _mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    common_pragmas(conn)
}

fn common_pragmas(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "cache_size", -16000)
}

pub(crate) fn read_meta(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    let mut stmt =
        conn.prepare_cached("SELECT value FROM catalog_meta NOT INDEXED WHERE key = ?1")?;
    let mut rows = stmt.query([key])?;
    match rows.next()? {
        Some(r) => r.get(0).map(Some),
        None => Ok(None),
    }
}

pub(crate) fn write_meta(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    let n = conn.execute(
        "UPDATE catalog_meta NOT INDEXED SET value = ?2 WHERE key = ?1",
        params![key, value],
    )?;
    if n == 0 {
        conn.execute(
            "INSERT INTO catalog_meta (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
    }
    Ok(())
}

/// Zweite Verbindung fuer den Lese-Thread: gleiche Pragmas (ohne
/// `journal_mode`, der in der Datei steht), `query_only`. Legt nichts an.
pub fn open_reader(paths: &CatalogPaths) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(
        paths.catalog(),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    common_pragmas(&conn)?;
    conn.pragma_update(None, "query_only", "ON")?;
    Ok(conn)
}

/// `catalog_meta.clean_shutdown` setzen. Fehler werden nur gemeldet: ein
/// verlorenes `1` fuehrt beim naechsten Start lediglich zu `quick_check`.
pub fn mark_clean(conn: &Connection, clean: bool) {
    if let Err(e) = write_meta(conn, "clean_shutdown", if clean { "1" } else { "0" }) {
        eprintln!("lumen-catalog: clean_shutdown nicht gesetzt: {e}");
    }
}

/// Sauber schliessen: verfallene Vormerkungen entfernter Bilder verwerfen
/// (Abschluss-Review Nachlauf 2 catalog 1), `PRAGMA optimize`,
/// `clean_shutdown = 1`, taegliche Sicherung (juengste Sicherung aelter als
/// 24 h oder keine), Rotation.
pub fn close(conn: Connection, paths: &CatalogPaths, now_ms: i64) {
    if let Err(e) = crate::pending::expire_removed_deletes(&conn, now_ms) {
        eprintln!("lumen-catalog: Verfall entfernter Vormerkungen gescheitert: {e}");
    }
    if let Err(e) = conn.execute_batch("PRAGMA optimize") {
        eprintln!("lumen-catalog: PRAGMA optimize gescheitert: {e}");
    }
    mark_clean(&conn, true);
    if daily_backup_due(paths, now_ms) {
        let version = pragma_u32(&conn, "user_version").unwrap_or(KNOWN_VERSION);
        match backup_into(&conn, paths, version, now_ms) {
            Ok(b) => rotate_backups(paths, &b, now_ms),
            Err(e) => eprintln!("lumen-catalog: Sicherung gescheitert: {e}"),
        }
    }
    if let Err((_, e)) = conn.close() {
        eprintln!("lumen-catalog: Schliessen gescheitert: {e}");
    }
}

fn daily_backup_due(paths: &CatalogPaths, now_ms: i64) -> bool {
    match list_backups(paths).last() {
        None => true,
        // Auch bei zurueckgestellter Uhr (Sicherung > 24 h „in der Zukunft“).
        Some(b) => (now_ms - b.key.0).abs() >= MS_PER_DAY,
    }
}

/// Juengste Sicherung in `backups/` (nach Zeitstempel im Namen).
pub fn latest_backup(paths: &CatalogPaths) -> Option<PathBuf> {
    list_backups(paths).pop().map(|b| b.path)
}

/// `backup` atomar an die Stelle von `catalog.sqlite` setzen: erst nach
/// `catalog.sqlite.restore-tmp` kopieren, dort `clean_shutdown = 1` (ohne
/// WAL, alles in der Datei), `sync_all`; dann den beschaedigten Katalog samt
/// `-wal`/`-shm` nach `catalog.sqlite.corrupt-<JJJJMMTT-hhmmss>` umbenennen,
/// die Zwischendatei auf `catalog.sqlite` umbenennen und den Ordner syncen.
/// Scheitert etwas vor dem Umbenennen, bleibt der alte Katalog unberuehrt
/// und die Zwischendatei wird entfernt. Die Sperre haelt der Aufrufer.
pub fn restore_backup(paths: &CatalogPaths, backup: &Path, now_ms: i64) -> Result<(), OpenError> {
    restore_inner(paths, backup, now_ms, Fault::None)
}

/// Testhaken: wie `restore_backup`, das letzte `rename` scheitert.
#[doc(hidden)]
pub fn __restore_backup_fail_final(
    paths: &CatalogPaths,
    backup: &Path,
    now_ms: i64,
) -> Result<(), OpenError> {
    restore_inner(paths, backup, now_ms, Fault::Final)
}

/// Testhaken: wie `__restore_backup_fail_final`, auch das Zurueckholen des
/// alten Katalogs scheitert (danach liegt keine `catalog.sqlite` mehr da;
/// ein Neu-Oeffnen legte still einen leeren Katalog an, CATALOGA-5).
#[doc(hidden)]
pub fn __restore_backup_fail_final_no_rollback(
    paths: &CatalogPaths,
    backup: &Path,
    now_ms: i64,
) -> Result<(), OpenError> {
    restore_inner(paths, backup, now_ms, Fault::FinalNoRollback)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    Final,
    FinalNoRollback,
}

fn restore_inner(
    paths: &CatalogPaths,
    backup: &Path,
    now_ms: i64,
    fault: Fault,
) -> Result<(), OpenError> {
    let tmp = paths.data_dir.join(RESTORE_TMP);
    remove_restore_tmp(&tmp);
    // Id-Stand des beschaedigten Katalogs (soweit lesbar): Ids, die nach der
    // Sicherung vergeben wurden, duerfen nie wieder vergeben werden
    // (`folder:<id>`, Ereignisse, Vorschaubild-Cache; CATALOGA-9).
    let old_seq = read_sequences(&paths.catalog());
    let prepared = prepare_restore(backup, &tmp, old_seq.as_ref());
    if prepared.is_err() {
        remove_restore_tmp(&tmp);
        return prepared;
    }
    let moved = match quarantine(paths, now_ms) {
        Ok(m) => m,
        Err(e) => {
            remove_restore_tmp(&tmp);
            return Err(e);
        }
    };
    let placed = if fault != Fault::None {
        Err(std::io::Error::other("Testhaken: Umbenennen gescheitert"))
    } else {
        std::fs::rename(&tmp, paths.catalog())
    };
    if let Err(e) = placed {
        // Alten Katalog zurueckholen: nie still einen leeren anlegen
        // lassen (CATALOGA-5).
        if fault != Fault::FinalNoRollback {
            rollback(&moved);
        }
        remove_restore_tmp(&tmp);
        return Err(e.into());
    }
    sync_dir(&paths.data_dir)
}

/// Zuschlag je Tabelle, wenn der Id-Stand des beschaedigten Katalogs nicht
/// lesbar ist.
const SEQ_MARGIN: i64 = 1_000_000;

/// `sqlite_sequence` einer Katalog-Datei (nur lesen); `None` = nicht lesbar.
fn read_sequences(path: &Path) -> Option<Vec<(String, i64)>> {
    if !path.exists() {
        return None;
    }
    let conn =
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let mut st = conn.prepare("SELECT name, seq FROM sqlite_sequence").ok()?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .ok()?;
    rows.collect::<Result<Vec<_>, _>>().ok()
}

fn prepare_restore(
    backup: &Path,
    tmp: &Path,
    old_seq: Option<&Vec<(String, i64)>>,
) -> Result<(), OpenError> {
    std::fs::copy(backup, tmp)?;
    let conn = Connection::open(tmp)?;
    let _mode: String =
        conn.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get(0))?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    write_meta(&conn, "clean_shutdown", "1")?;
    raise_sequences(&conn, old_seq)?;
    conn.close().map_err(|(_, e)| OpenError::from(e))?;
    // Windows: `FlushFileBuffers` braucht Schreibrecht, mit `File::open`
    // (nur Lesen) scheitert `sync_all` mit Zugriff verweigert (Task 22).
    OpenOptions::new().write(true).open(tmp)?.sync_all()?;
    Ok(())
}

/// Id-Zaehler der Sicherung mindestens auf den Stand des alten Katalogs
/// heben; ohne lesbaren Stand um `SEQ_MARGIN`.
fn raise_sequences(conn: &Connection, old: Option<&Vec<(String, i64)>>) -> Result<(), OpenError> {
    let has_seq: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE name = 'sqlite_sequence'",
        [],
        |r| r.get(0),
    )?;
    if has_seq == 0 {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    match old {
        Some(old) => {
            for (name, seq) in old {
                let n = tx.execute(
                    "UPDATE sqlite_sequence SET seq = max(seq, ?2) WHERE name = ?1",
                    params![name, seq],
                )?;
                if n == 0 {
                    tx.execute(
                        "INSERT INTO sqlite_sequence (name, seq) VALUES (?1, ?2)",
                        params![name, seq],
                    )?;
                }
            }
        }
        None => {
            tx.execute(
                "UPDATE sqlite_sequence SET seq = seq + ?1",
                params![SEQ_MARGIN],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Zwischendatei samt Journal-Resten entfernen (fehlt sie: nichts zu tun).
fn remove_restore_tmp(tmp: &Path) {
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let mut name = tmp.as_os_str().to_owned();
        name.push(suffix);
        match std::fs::remove_file(PathBuf::from(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => eprintln!("lumen-catalog: Zwischendatei nicht entfernt: {e}"),
        }
    }
}

/// Umbenennungen im Ordner dauerhaft machen (nur Unix; Windows kann Ordner
/// nicht syncen, `MoveFileEx` ist dort ohnehin durchgeschrieben).
#[cfg(unix)]
fn sync_dir(dir: &Path) -> Result<(), OpenError> {
    File::open(dir)?.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> Result<(), OpenError> {
    Ok(())
}

/// Beschaedigten Katalog wie bei `restore_backup` beiseitelegen; das naechste
/// `open_db` legt einen neuen an.
pub fn quarantine_and_recreate(paths: &CatalogPaths, now_ms: i64) -> Result<(), OpenError> {
    quarantine(paths, now_ms).map(|_| ())
}

/// Katalog samt `-wal`/`-shm` nach `catalog.sqlite.corrupt-<stamp>`
/// verschieben: erst die Nebendateien, dann die Hauptdatei (bleibt eine
/// Nebendatei liegen, sieht `open` sie nie neben einem neuen Katalog,
/// CATALOGA-10). Scheitert ein Schritt, werden die schon verschobenen
/// Dateien zurueckbenannt. Liefert die Verschiebungen (von, nach).
fn quarantine(paths: &CatalogPaths, now_ms: i64) -> Result<Vec<(PathBuf, PathBuf)>, OpenError> {
    let base = format!("{CATALOG_FILE}{CORRUPT_INFIX}{}", stamp(now_ms));
    let target = free_name(&paths.data_dir, &base, "");
    let mut moved = Vec::new();
    for suffix in ["-wal", "-shm", ""] {
        let from = paths.data_dir.join(format!("{CATALOG_FILE}{suffix}"));
        let to = paths.data_dir.join(format!("{target}{suffix}"));
        match std::fs::rename(&from, &to) {
            Ok(()) => moved.push((from, to)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                rollback(&moved);
                return Err(e.into());
            }
        }
    }
    Ok(moved)
}

/// Verschiebungen rueckwaerts zuruecknehmen (beste Muehe).
fn rollback(moved: &[(PathBuf, PathBuf)]) {
    for (from, to) in moved.iter().rev() {
        if let Err(e) = std::fs::rename(to, from) {
            eprintln!("lumen-catalog: Zuruecknehmen gescheitert: {e}");
        }
    }
}

/// Liegengebliebene `-wal`/`-shm` ohne Hauptdatei beiseitelegen, bevor ein
/// neuer Katalog entsteht: SQLite wuerde sonst Seiten des alten Katalogs
/// in die neue Datei uebernehmen (CATALOGA-10).
fn set_aside_stale_sidecars(paths: &CatalogPaths, now_ms: i64) -> Result<(), OpenError> {
    let base = format!("{CATALOG_FILE}{CORRUPT_INFIX}{}", stamp(now_ms));
    for suffix in ["-wal", "-shm", "-journal"] {
        let from = paths.data_dir.join(format!("{CATALOG_FILE}{suffix}"));
        if std::fs::symlink_metadata(&from).is_err() {
            continue;
        }
        let target = free_name(&paths.data_dir, &base, suffix);
        std::fs::rename(&from, paths.data_dir.join(target))?;
    }
    Ok(())
}

/// `base + ext`, bei Belegung `base-2 + ext`, `base-3 + ext` …
fn free_name(dir: &Path, base: &str, ext: &str) -> String {
    let mut name = format!("{base}{ext}");
    let mut n = 2;
    while std::fs::symlink_metadata(dir.join(&name)).is_ok() {
        name = format!("{base}-{n}{ext}");
        n += 1;
    }
    name
}

/// `VACUUM INTO backups/catalog-v{version}-{stamp}.sqlite`.
fn backup_into(
    conn: &Connection,
    paths: &CatalogPaths,
    version: u32,
    now_ms: i64,
) -> Result<PathBuf, OpenError> {
    let dir = paths.backups();
    std::fs::create_dir_all(&dir)?;
    let base = format!("{BACKUP_PREFIX}{version}-{}", stamp(now_ms));
    let target = dir.join(free_name(&dir, &base, BACKUP_EXT));
    let text = target
        .to_str()
        .ok_or_else(|| OpenError::Io(format!("Pfad nicht UTF-8: {}", target.display())))?;
    conn.execute("VACUUM INTO ?1", [text])?;
    Ok(target)
}

/// `BACKUPS_KEPT` Sicherungen behalten. `keep` (eben geschrieben, juengster
/// Inhalt) wird nie geloescht; danach gehen Sicherungen mit Zeitstempel nach
/// `now_ms` (Uhr zurueckgestellt, inhaltlich aelter als `keep`) zuerst,
/// sonst die aeltesten nach Namens-Zeitstempel.
fn rotate_backups(paths: &CatalogPaths, keep: &Path, now_ms: i64) {
    let mut all = list_backups(paths);
    let excess = all.len().saturating_sub(BACKUPS_KEPT);
    all.retain(|b| b.path != keep);
    all.sort_by_key(|b| (b.key.0 <= now_ms, b.key));
    for b in all.iter().take(excess) {
        if let Err(e) = std::fs::remove_file(&b.path) {
            eprintln!(
                "lumen-catalog: alte Sicherung {} nicht geloescht: {e}",
                b.path.display()
            );
        }
    }
}

struct Backup {
    path: PathBuf,
    /// (Zeitstempel ms UTC, laufende Nummer bei gleicher Sekunde).
    key: (i64, u32),
}

/// Sicherungen nach Alter aufsteigend; fremde Dateien zaehlen nicht.
fn list_backups(paths: &CatalogPaths) -> Vec<Backup> {
    let Ok(rd) = std::fs::read_dir(paths.backups()) else {
        return Vec::new();
    };
    let mut v: Vec<Backup> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name();
            let key = backup_key(name.to_str()?)?;
            Some(Backup {
                path: e.path(),
                key,
            })
        })
        .collect();
    v.sort_by_key(|b| b.key);
    v
}

/// `catalog-v<n>-JJJJMMTT-hhmmss[-k].sqlite` → (ms, k).
fn backup_key(name: &str) -> Option<(i64, u32)> {
    let rest = name.strip_prefix(BACKUP_PREFIX)?.strip_suffix(BACKUP_EXT)?;
    let (version, rest) = rest.split_once('-')?;
    if version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (ts, seq) = match rest.get(15..) {
        Some("") => (rest, 1),
        Some(tail) => (rest.get(..15)?, tail.strip_prefix('-')?.parse().ok()?),
        None => return None,
    };
    Some((parse_stamp(ts)?, seq))
}

/// `JJJJMMTT-hhmmss` in UTC.
fn stamp(ms: i64) -> String {
    let days = ms.div_euclid(MS_PER_DAY);
    let secs = ms.rem_euclid(MS_PER_DAY) / 1000;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

fn parse_stamp(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 15 || b[8] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = &b[r];
        part.iter().all(u8::is_ascii_digit).then(|| {
            part.iter()
                .fold(0i64, |acc, d| acc * 10 + i64::from(d - b'0'))
        })
    };
    let (y, mo, d) = (num(0..4)?, num(4..6)?, num(6..8)?);
    let (h, mi, sec) = (num(9..11)?, num(11..13)?, num(13..15)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    Some((days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec) * 1000)
}

/// Tage seit 1970-01-01 (Howard Hinnant, proleptisch gregorianisch; wie
/// `lumen-sidecar::time`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        m,
        d,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeitstempel_hin_und_zurueck() {
        // 2026-12-06 12:00:00 UTC
        let t = 1_796_558_400_000;
        assert_eq!(stamp(t), "20261206-120000");
        assert_eq!(parse_stamp("20261206-120000"), Some(t));
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(951_782_400_000), "20000229-000000");
        for z in [-800_000, -1, 0, 1, 11_016, 20_000, 2_000_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
    }

    #[test]
    fn sicherungsname_schluessel() {
        let t = 1_796_558_400_000;
        assert_eq!(
            backup_key("catalog-v1-20261206-120000.sqlite"),
            Some((t, 1))
        );
        assert_eq!(
            backup_key("catalog-v12-20261206-120000-3.sqlite"),
            Some((t, 3))
        );
        assert_eq!(backup_key("catalog-v-20261206-120000.sqlite"), None);
        assert_eq!(backup_key("catalog-v1-20261206-1200.sqlite"), None);
        assert_eq!(backup_key("catalog-v1-20261206-120000x.sqlite"), None);
        assert_eq!(backup_key("notiz.txt"), None);
    }
}
