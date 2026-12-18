//! Lokale Presets im Katalog (N7 Task 10, Spec „Datenmodell“, „Default-
//! Presets anlegen (C3)“, Manuel O1 = c).
//!
//! Synchrone Kernfunktionen auf einer Verbindung bzw. Transaktion (Builder-
//! Ruling 9); `Catalog` ruft `create`/`replace_body`/`delete` auf dem Writer
//! `lumen-catalog-w`, `list` auf `lumen-catalog-read` und `seed_defaults` im
//! Startablauf nach der Migration.
//!
//! - Name getrimmt, exakt eindeutig (BINARY, `UNIQUE`); „Portrait“ und
//!   „portrait“ sind zwei Presets.
//! - `list` sortiert in Rust mit `natural_cmp`, Gleichstand nach `id`.
//! - Body = `PresetBody` als JSON (`body_version` 1). Lesen: nicht lesbar
//!   bzw. `validate_body` gescheitert → `Damaged` (Rohtext), `body_version`
//!   groesser als bekannt oder unbekanntes Feld/unbekannte Variante →
//!   `Newer` (Rohtext); nie still verworfen.
//! - Loeschen eines Default-Presets schreibt einen Tombstone; Ueberschreiben
//!   behaelt `builtin_key`; `seed_defaults` legt nur Defaults mit
//!   `version_added > presets.defaults_version` an, die weder in `presets`
//!   noch im Tombstone stehen.

use std::cmp::Ordering;

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};

use lumen_core::presets::{DefaultPresets, PresetBody, validate_body, validate_preset_name};
use lumen_core::util::natural::natural_cmp;

use crate::DISK_FULL_TEXT;
use crate::db::{read_meta, write_meta};

/// Bekanntes Format des Bodys (`presets.body_version`).
pub const BODY_VERSION: i64 = 1;
/// `catalog_meta`-Schluessel der hoechsten angelegten Default-Version.
pub const DEFAULTS_VERSION_KEY: &str = "presets.defaults_version";

const NAME_TAKEN_TEXT: &str = "Ein Preset mit diesem Namen existiert bereits.";
const NOT_FOUND_TEXT: &str = "Preset nicht gefunden.";
const BUSY_TEXT: &str = "Katalog ist gerade nicht beschreibbar – bitte erneut versuchen.";

/// Kennung eines Presets (`presets.id`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PresetId(pub i64);

/// Herkunft (`presets.origin`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PresetOrigin {
    Own,
    Default,
    Yaml,
    Marketplace,
}

impl PresetOrigin {
    /// Spaltenwert.
    pub fn sql(self) -> &'static str {
        match self {
            PresetOrigin::Own => "own",
            PresetOrigin::Default => "default",
            PresetOrigin::Yaml => "yaml",
            PresetOrigin::Marketplace => "marketplace",
        }
    }

    fn from_sql(s: &str) -> Option<PresetOrigin> {
        match s {
            "own" => Some(PresetOrigin::Own),
            "default" => Some(PresetOrigin::Default),
            "yaml" => Some(PresetOrigin::Yaml),
            "marketplace" => Some(PresetOrigin::Marketplace),
            _ => None,
        }
    }
}

/// Gelesener Body.
// Form `Ok(PresetBody)` laut Brief (Task 10); Liste <= 500 Presets, die
// Groesse spielt keine Rolle.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum PresetBodyState {
    Ok(PresetBody),
    /// Nicht lesbar oder ungueltig: nur Loeschen und Export der Rohdaten.
    Damaged(String),
    /// Aus einer neueren Lumen-Version (gleiche Einschraenkung).
    Newer(String),
}

/// Eine Zeile aus `presets`.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetRow {
    pub id: PresetId,
    pub name: String,
    pub origin: PresetOrigin,
    pub builtin_key: Option<String>,
    pub body: PresetBodyState,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Fehler der Preset-Befehle (Ruling Preflight C-K16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetDbError {
    NameTaken,
    NotFound,
    /// `SQLITE_BUSY`/`SQLITE_LOCKED`.
    Busy,
    /// Sonstiger Fehler; Inhalt = Ursache (bei `SQLITE_FULL` genau
    /// `DISK_FULL_TEXT`).
    Db(String),
}

impl std::fmt::Display for PresetDbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text())
    }
}

impl std::error::Error for PresetDbError {}

impl PresetDbError {
    /// Text fuer die App.
    pub fn text(&self) -> &'static str {
        match self {
            PresetDbError::NameTaken => NAME_TAKEN_TEXT,
            PresetDbError::NotFound => NOT_FOUND_TEXT,
            PresetDbError::Db(s) if s == DISK_FULL_TEXT => DISK_FULL_TEXT,
            PresetDbError::Busy | PresetDbError::Db(_) => BUSY_TEXT,
        }
    }
}

impl From<rusqlite::Error> for PresetDbError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => PresetDbError::Busy,
            Some(ErrorCode::DiskFull) => PresetDbError::Db(DISK_FULL_TEXT.to_owned()),
            _ => PresetDbError::Db(e.to_string()),
        }
    }
}

/// Body-Text einordnen.
fn body_state(text: String, body_version: i64) -> PresetBodyState {
    if body_version > BODY_VERSION {
        return PresetBodyState::Newer(text);
    }
    match serde_json::from_str::<PresetBody>(&text) {
        Ok(b) if validate_body(&b).is_ok() => PresetBodyState::Ok(b),
        Ok(_) => PresetBodyState::Damaged(text),
        Err(e) => {
            // serde meldet `deny_unknown_fields` bzw. einen unbekannten
            // Masken-Typ so; beides = kuenftiges Format (wie N4 bei `.lumen`).
            let m = e.to_string();
            if m.starts_with("unknown field") || m.starts_with("unknown variant") {
                PresetBodyState::Newer(text)
            } else {
                PresetBodyState::Damaged(text)
            }
        }
    }
}

type RawRow = (i64, String, String, i64, String, Option<String>, i64, i64);

fn row_from(r: RawRow) -> rusqlite::Result<PresetRow> {
    let (id, name, body, body_version, origin, builtin_key, created_at, updated_at) = r;
    let origin = PresetOrigin::from_sql(&origin).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            4,
            rusqlite::types::Type::Text,
            format!("unbekannte Herkunft {origin}").into(),
        )
    })?;
    Ok(PresetRow {
        id: PresetId(id),
        name,
        origin,
        builtin_key,
        body: body_state(body, body_version),
        created_at,
        updated_at,
    })
}

const SELECT: &str = "SELECT id, name, body, body_version, origin, builtin_key, created_at,
                        updated_at FROM presets";

fn read_raw(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
    ))
}

/// Alle Presets, sortiert nach `natural_cmp`, Gleichstand nach `id`.
pub fn list(conn: &Connection) -> rusqlite::Result<Vec<PresetRow>> {
    let mut st = conn.prepare_cached(SELECT)?;
    let mut v = st
        .query_map([], read_raw)?
        .map(|r| r.and_then(row_from))
        .collect::<rusqlite::Result<Vec<_>>>()?;
    v.sort_by(order);
    Ok(v)
}

/// Eine Zeile (nach Schreiben fuer die Antwort).
pub fn get(conn: &Connection, id: PresetId) -> rusqlite::Result<Option<PresetRow>> {
    conn.prepare_cached(&format!("{SELECT} WHERE id = ?1"))?
        .query_row([id.0], read_raw)
        .optional()?
        .map(row_from)
        .transpose()
}

fn body_json(body: &PresetBody) -> Result<String, PresetDbError> {
    validate_body(body).map_err(|e| PresetDbError::Db(e.to_string()))?;
    serde_json::to_string(body).map_err(|e| PresetDbError::Db(e.to_string()))
}

fn name_taken(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM presets WHERE name = ?1")?
        .query_row([name], |_| Ok(()))
        .optional()?
        .is_some())
}

fn insert(
    conn: &Connection,
    name: &str,
    json: &str,
    origin: PresetOrigin,
    builtin_key: Option<&str>,
    now: i64,
) -> Result<PresetId, PresetDbError> {
    let r = conn
        .prepare_cached(
            "INSERT INTO presets (name, body, body_version, origin, builtin_key, created_at,
               updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        )?
        .execute(params![
            name,
            json,
            BODY_VERSION,
            origin.sql(),
            builtin_key,
            now
        ]);
    match r {
        Ok(_) => Ok(PresetId(conn.last_insert_rowid())),
        // Zwischen Pruefung und Einfuegen kann niemand schreiben (Writer),
        // aber der Name ist die einzige frei waehlbare UNIQUE-Spalte.
        Err(e) if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {
            Err(PresetDbError::NameTaken)
        }
        Err(e) => Err(e.into()),
    }
}

/// Neues Preset; der Name wird getrimmt und muss exakt frei sein. Name und
/// Body werden wie beim Server geprueft (die App prueft vorher selbst; hier
/// nur Abwehr, Fehler als `Db`).
pub fn create(
    tx: &Connection,
    name: &str,
    body: &PresetBody,
    origin: PresetOrigin,
    now: i64,
) -> Result<PresetId, PresetDbError> {
    let name = validate_preset_name(name).map_err(|e| PresetDbError::Db(e.to_string()))?;
    let json = body_json(body)?;
    if name_taken(tx, &name)? {
        return Err(PresetDbError::NameTaken);
    }
    insert(tx, &name, &json, origin, None, now)
}

/// Body ersetzen (Name, Herkunft, `builtin_key` bleiben).
pub fn replace_body(
    tx: &Connection,
    id: PresetId,
    body: &PresetBody,
    now: i64,
) -> Result<(), PresetDbError> {
    let json = body_json(body)?;
    let n = tx
        .prepare_cached(
            "UPDATE presets SET body = ?2, body_version = ?3, updated_at = ?4 WHERE id = ?1",
        )?
        .execute(params![id.0, json, BODY_VERSION, now])?;
    if n == 0 {
        return Err(PresetDbError::NotFound);
    }
    Ok(())
}

/// Loeschen; ein Default-Preset hinterlaesst einen Tombstone (nie wieder
/// angelegt, O1 = c).
pub fn delete(tx: &Connection, id: PresetId, now: i64) -> Result<(), PresetDbError> {
    let key: Option<Option<String>> = tx
        .prepare_cached("DELETE FROM presets WHERE id = ?1 RETURNING builtin_key")?
        .query_row([id.0], |r| r.get(0))
        .optional()?;
    match key {
        None => Err(PresetDbError::NotFound),
        Some(None) => Ok(()),
        Some(Some(k)) => {
            tx.prepare_cached(
                "INSERT INTO preset_builtin_tombstones (builtin_key, deleted_at) VALUES (?1, ?2)
                 ON CONFLICT (builtin_key) DO UPDATE SET deleted_at = excluded.deleted_at",
            )?
            .execute(params![k, now])?;
            Ok(())
        }
    }
}

/// Erster freier Name: `name`, sonst „<name> (Lumen)“, „<name> (Lumen 2)“ …
fn free_default_name(conn: &Connection, name: &str) -> rusqlite::Result<String> {
    if !name_taken(conn, name)? {
        return Ok(name.to_owned());
    }
    let mut kandidat = format!("{name} (Lumen)");
    let mut n = 2u32;
    while name_taken(conn, &kandidat)? {
        kandidat = format!("{name} (Lumen {n})");
        n += 1;
    }
    Ok(kandidat)
}

fn key_known(conn: &Connection, key: &str) -> rusqlite::Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT 1 FROM presets WHERE builtin_key = ?1
             UNION ALL SELECT 1 FROM preset_builtin_tombstones WHERE builtin_key = ?1",
        )?
        .query_row([key], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Default-Presets nachtragen (O1 = c), in der Transaktion des Aufrufers:
/// nur `version_added > presets.defaults_version`, nur Schluessel, die
/// weder in `presets` noch im Tombstone stehen; danach `defaults_version`
/// = `d.version`. Liefert die Zahl der angelegten Presets.
pub fn seed_defaults(tx: &Connection, d: &DefaultPresets, now: i64) -> rusqlite::Result<u32> {
    let have: u32 = read_meta(tx, DEFAULTS_VERSION_KEY)?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if have >= d.version {
        return Ok(0);
    }
    let mut n = 0;
    for p in d.presets.iter().filter(|p| p.version_added > have) {
        if key_known(tx, &p.key)? {
            continue;
        }
        let name = free_default_name(tx, &p.name)?;
        let json = serde_json::to_string(&p.body)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        tx.prepare_cached(
            "INSERT INTO presets (name, body, body_version, origin, builtin_key, created_at,
               updated_at) VALUES (?1, ?2, ?3, 'default', ?4, ?5, ?5)",
        )?
        .execute(params![name, json, BODY_VERSION, p.key, now])?;
        n += 1;
    }
    write_meta(tx, DEFAULTS_VERSION_KEY, &d.version.to_string())?;
    Ok(n)
}

/// Sortierordnung von `list` (fuer Tests und die App).
pub fn order(a: &PresetRow, b: &PresetRow) -> Ordering {
    natural_cmp(&a.name, &b.name).then_with(|| a.id.0.cmp(&b.id.0))
}
