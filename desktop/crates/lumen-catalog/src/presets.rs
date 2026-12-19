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
//! - N9: `add_marketplace` (Server-ID je `origin = 'marketplace'` hoechstens
//!   einmal, Name „<name> (n)“ mit erster freier Zahl) und `set_remote`
//!   (eigene veroeffentlichte Fassung); Herkunft in `PresetRow::remote`.

use std::cmp::Ordering;

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};

use lumen_core::presets::{
    DefaultPresets, MAX_PRESET_NAME_CHARS, PresetBody, PresetError, validate_body,
    validate_preset_name,
};
use lumen_core::util::natural::natural_cmp;

use crate::DISK_FULL_TEXT;
use crate::db::{read_meta, write_meta};

/// Bekanntes Format des Bodys (`presets.body_version`).
pub const BODY_VERSION: i64 = 1;
/// `catalog_meta`-Schluessel der hoechsten angelegten Default-Version.
pub const DEFAULTS_VERSION_KEY: &str = "presets.defaults_version";

const NAME_TAKEN_TEXT: &str = "Ein Preset mit diesem Namen existiert bereits.";
const NOT_FOUND_TEXT: &str = "Preset nicht gefunden.";
const SCHEMA_INVALID_TEXT: &str = "Das Preset hat eine ungültige Schema-Version.";
const NAME_EMPTY_TEXT: &str = "Name darf nicht leer sein.";
const NAME_LONG_TEXT: &str = "Name ist zu lang (max. 80 Zeichen).";
const NAME_INVALID_TEXT: &str = "Name ist ungültig.";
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
    /// Herkunft auf dem Server (N9), `None` ohne `remote_id`.
    pub remote: Option<RemoteInfo>,
}

/// Fehler der Preset-Befehle (Ruling Preflight C-K16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetDbError {
    NameTaken,
    NotFound,
    /// `SQLITE_BUSY`/`SQLITE_LOCKED`.
    Busy,
    /// Eingabe abgelehnt (N9: Name bzw. Schema-Version eines Downloads);
    /// Inhalt = Text fuer die App.
    Invalid(&'static str),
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
            PresetDbError::Invalid(t) => t,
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

/// Herkunft auf dem Server (N9): heruntergeladenes Marketplace-Preset oder
/// eigene veroeffentlichte Fassung (`origin` `own`/`yaml`, nur `id` und
/// `published_at_ms`). `None` = keine `remote_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteInfo {
    /// Server-ID (`remote_id`, UUID-Text).
    pub id: String,
    pub genre: Option<String>,
    pub description: Option<String>,
    /// Anzeigename des Autors.
    pub author: Option<String>,
    /// Veroeffentlichung, ms UTC (`remote_published_at`).
    pub published_at_ms: Option<i64>,
    /// Anlage aus dem Marketplace, ms UTC (`downloaded_at`).
    pub downloaded_at_ms: Option<i64>,
    /// Nur eigene veroeffentlichte Fassung: Konto-Merkmal des Kontos, das
    /// veroeffentlicht hat (`remote_account`, Ruling R15). Der Abgleich mit
    /// der eigenen Server-Liste beruehrt nur Presets des angemeldeten Kontos.
    pub account: Option<String>,
}

/// Eigene veroeffentlichte Fassung (`set_remote`): Server-ID,
/// `publishedAt` des Servers (ms UTC) und Konto-Merkmal (`None` = unbekannt;
/// solche Presets laesst der Abgleich in Ruhe).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnRemote {
    pub remote_id: String,
    pub published_at_ms: i64,
    pub account: Option<String>,
}

/// Rohdaten einer Zeile vor dem Einordnen des Bodys.
struct RawRow {
    id: i64,
    name: String,
    body: String,
    body_version: i64,
    origin: String,
    builtin_key: Option<String>,
    created_at: i64,
    updated_at: i64,
    remote_id: Option<String>,
    genre: Option<String>,
    description: Option<String>,
    author: Option<String>,
    remote_published_at: Option<i64>,
    downloaded_at: Option<i64>,
    remote_account: Option<String>,
}

fn row_from(r: RawRow) -> rusqlite::Result<PresetRow> {
    let origin = PresetOrigin::from_sql(&r.origin).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            4,
            rusqlite::types::Type::Text,
            format!("unbekannte Herkunft {}", r.origin).into(),
        )
    })?;
    let remote = r.remote_id.map(|id| RemoteInfo {
        id,
        genre: r.genre,
        description: r.description,
        author: r.author,
        published_at_ms: r.remote_published_at,
        downloaded_at_ms: r.downloaded_at,
        account: r.remote_account,
    });
    Ok(PresetRow {
        id: PresetId(r.id),
        name: r.name,
        origin,
        builtin_key: r.builtin_key,
        body: body_state(r.body, r.body_version),
        created_at: r.created_at,
        updated_at: r.updated_at,
        remote,
    })
}

const SELECT: &str = "SELECT id, name, body, body_version, origin, builtin_key, created_at,
                        updated_at, remote_id, genre, description, author,
                        remote_published_at, downloaded_at, remote_account FROM presets";

fn read_raw(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawRow> {
    Ok(RawRow {
        id: r.get(0)?,
        name: r.get(1)?,
        body: r.get(2)?,
        body_version: r.get(3)?,
        origin: r.get(4)?,
        builtin_key: r.get(5)?,
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
        remote_id: r.get(8)?,
        genre: r.get(9)?,
        description: r.get(10)?,
        author: r.get(11)?,
        remote_published_at: r.get(12)?,
        downloaded_at: r.get(13)?,
        remote_account: r.get(14)?,
    })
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

/// Heruntergeladenes Marketplace-Preset (N9), aus dem Wire-Format der App
/// in einfache Werte umgesetzt (der Katalog kennt kein Netz).
#[derive(Clone, Debug, PartialEq)]
pub struct MarketplacePreset {
    /// Server-ID.
    pub remote_id: String,
    pub name: String,
    pub genre: Option<String>,
    pub description: Option<String>,
    /// Anzeigename des Autors.
    pub author: Option<String>,
    /// `publishedAt` als ms UTC.
    pub published_at_ms: Option<i64>,
    /// `schemaVersion` des Bodys; groesser als `BODY_VERSION` = `Newer`.
    pub schema_version: u32,
    /// Body unveraendert wie vom Server (nichts still verworfen).
    pub body: serde_json::Value,
}

/// Ergebnis von `add_marketplace`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddOutcome {
    /// Neu angelegt unter `name` (ggf. mit Zusatz „ (n)“).
    Added { id: PresetId, name: String },
    /// Dieselbe Server-ID gibt es schon (M7.4): nichts angelegt.
    AlreadyPresent { id: PresetId },
}

/// Erster freier Name: `name`, sonst „<name> (2)“, „<name> (3)“ … (M7.4);
/// der Stamm wird so gekuerzt, dass der Name hoechstens
/// `MAX_PRESET_NAME_CHARS` Zeichen hat.
fn free_marketplace_name(conn: &Connection, name: &str) -> rusqlite::Result<String> {
    if !name_taken(conn, name)? {
        return Ok(name.to_owned());
    }
    let mut n = 2u32;
    loop {
        let zusatz = format!(" ({n})");
        let platz = MAX_PRESET_NAME_CHARS.saturating_sub(zusatz.chars().count());
        let stamm: String = name.chars().take(platz).collect();
        let kandidat = format!("{}{zusatz}", stamm.trim_end());
        if !name_taken(conn, &kandidat)? {
            return Ok(kandidat);
        }
        n += 1;
    }
}

/// Marketplace-Preset anlegen (N9, M7.4), in der Transaktion des Aufrufers
/// (der Writer oeffnet sie mit `BEGIN IMMEDIATE`): gleiche Server-ID bei
/// `origin = 'marketplace'` = `AlreadyPresent` (vor jeder Pruefung), sonst
/// neu mit erstem freiem Namen. Der Body bleibt unveraendert, `body_version`
/// = `schema_version`; Lesen ordnet ihn als `Ok`/`Damaged`/`Newer` ein.
/// `schema_version` 0 bzw. ungueltiger Name = `Invalid`.
pub fn add_marketplace(
    tx: &Connection,
    dl: &MarketplacePreset,
    now: i64,
) -> Result<AddOutcome, PresetDbError> {
    let vorhanden: Option<i64> = tx
        .prepare_cached("SELECT id FROM presets WHERE origin = 'marketplace' AND remote_id = ?1")?
        .query_row([&dl.remote_id], |r| r.get(0))
        .optional()?;
    if let Some(id) = vorhanden {
        return Ok(AddOutcome::AlreadyPresent { id: PresetId(id) });
    }
    if dl.schema_version < 1 {
        return Err(PresetDbError::Invalid(SCHEMA_INVALID_TEXT));
    }
    let name = validate_preset_name(&dl.name).map_err(|e| {
        PresetDbError::Invalid(match e {
            PresetError::EmptyName => NAME_EMPTY_TEXT,
            PresetError::NameTooLong => NAME_LONG_TEXT,
            PresetError::Invalid(_) => NAME_INVALID_TEXT,
        })
    })?;
    let name = free_marketplace_name(tx, &name)?;
    tx.prepare_cached(
        "INSERT INTO presets (name, body, body_version, origin, remote_id, genre, description,
           author, remote_published_at, downloaded_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'marketplace', ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?9)",
    )?
    .execute(params![
        name,
        dl.body.to_string(),
        i64::from(dl.schema_version),
        dl.remote_id,
        dl.genre,
        dl.description,
        dl.author,
        dl.published_at_ms,
        now
    ])?;
    Ok(AddOutcome::Added {
        id: PresetId(tx.last_insert_rowid()),
        name,
    })
}

/// Server-ID eines eigenen Presets (`origin` `own`/`yaml`) mit dem
/// `publishedAt` des Servers (ms UTC) und dem Konto-Merkmal setzen
/// (veroeffentlicht) bzw. mit `None` loeschen (zurueckgezogen). Andere
/// Herkunft oder fehlendes Preset = `NotFound`.
pub fn set_remote(
    tx: &Connection,
    id: PresetId,
    remote: Option<&OwnRemote>,
) -> Result<(), PresetDbError> {
    let remote_id = remote.map(|r| r.remote_id.as_str());
    let published = remote.map(|r| r.published_at_ms);
    let account = remote.and_then(|r| r.account.as_deref());
    // updated_at bleibt absichtlich: Herkunft ist keine Aenderung des Presets.
    let n = tx
        .prepare_cached(
            "UPDATE presets SET remote_id = ?2, remote_published_at = ?3, remote_account = ?4
             WHERE id = ?1 AND origin IN ('own', 'yaml')",
        )?
        .execute(params![id.0, remote_id, published, account])?;
    if n == 0 {
        return Err(PresetDbError::NotFound);
    }
    Ok(())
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
