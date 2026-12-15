//! Lokale Presets im Katalog (Plan N7 Task 10, Spec „Datenmodell“,
//! „Default-Presets anlegen (C3)“, Manuel O1 = c): Kernfunktionen in
//! `presets` auf einer direkten Verbindung, Seeding beim Oeffnen und die
//! asynchronen `Catalog`-Befehle.

mod common;

use std::time::{Duration, Instant};

use common::{TempDir, direkt, oeffnen, warte};
use lumen_catalog::db::{CatalogPaths, open_db};
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::presets::{
    self, PresetBodyState, PresetDbError, PresetId, PresetOrigin, PresetRow,
};
use lumen_core::presets::{DefaultPresets, PresetBody, default_presets};
use rusqlite::Connection;

/// 2026-12-06 12:00:00 UTC.
const T0: i64 = 1_796_558_400_000;

const BUSY_TEXT: &str = "Katalog ist gerade nicht beschreibbar – bitte erneut versuchen.";

fn neu(paths: &CatalogPaths) -> Connection {
    open_db(paths, T0).unwrap().0
}

fn body(exposure: f64) -> PresetBody {
    let mut b = default_presets().presets[0].body.clone();
    b.adjustments.exposure = exposure;
    b
}

fn seed(conn: &Connection, d: &DefaultPresets, now: i64) -> u32 {
    let tx = conn.unchecked_transaction().unwrap();
    let n = presets::seed_defaults(&tx, d, now).unwrap();
    tx.commit().unwrap();
    n
}

fn anlegen(conn: &Connection, name: &str, b: &PresetBody) -> Result<PresetId, PresetDbError> {
    let tx = conn.unchecked_transaction().unwrap();
    let r = presets::create(&tx, name, b, PresetOrigin::Own, T0);
    if r.is_ok() {
        tx.commit().unwrap();
    }
    r
}

fn liste(conn: &Connection) -> Vec<PresetRow> {
    presets::list(conn).unwrap()
}

fn mit_key<'a>(l: &'a [PresetRow], key: &str) -> &'a PresetRow {
    l.iter()
        .find(|p| p.builtin_key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("kein Preset {key}"))
}

fn meta(conn: &Connection, key: &str) -> Option<String> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT value FROM catalog_meta NOT INDEXED WHERE key = ?1",
        [key],
        |r| r.get(0),
    )
    .optional()
    .unwrap()
}

/// Test-JSON `version: 2`: die Version-1-Datei plus ein neues Default.
fn defaults_v2() -> DefaultPresets {
    let mut v: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../backend/schemas/default-presets.json"
    ))
    .unwrap();
    v["version"] = serde_json::json!(2);
    v["presets"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "key": "nebel",
            "name": "Nebel",
            "versionAdded": 2,
            "adjustments": { "contrast": -0.12, "saturation": -0.08 }
        }));
    DefaultPresets::from_json(&v.to_string()).unwrap()
}

/// Rohzeile direkt per SQL (beschaedigt bzw. aus neuerer Version).
fn rohzeile(conn: &Connection, name: &str, body: &str, body_version: i64) -> i64 {
    conn.execute(
        "INSERT INTO presets (name, body, body_version, origin, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'own', 1, 1)",
        rusqlite::params![name, body, body_version],
    )
    .unwrap();
    conn.last_insert_rowid()
}

// ------------------------------------------------------------ Seeding

#[test]
fn seed_neu_20() {
    let t = TempDir::new("p-seed-neu");
    let paths = t.paths();
    // Neuer Katalog: der Startablauf legt alle 20 an (vor der ersten
    // Preset-Abfrage).
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    cat.list_presets(4);
    let l = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetsListed { req: 4, presets } => Some(presets.clone()),
        CatalogEvent::PresetFailed { err, .. } => panic!("{err:?}"),
        _ => None,
    });
    cat.shutdown();
    let d = default_presets();
    assert_eq!(l.len(), 20);
    assert_eq!(d.presets.len(), 20);
    for p in &d.presets {
        let row = mit_key(&l, &p.key);
        assert_eq!(row.name, p.name);
        assert_eq!(row.origin, PresetOrigin::Default);
        assert_eq!(row.body, PresetBodyState::Ok(p.body.clone()));
    }
    assert!(l.iter().any(|p| p.name == "Architektur-Detail"));
    let conn = direkt(&paths);
    assert_eq!(
        meta(&conn, "presets.defaults_version").as_deref(),
        Some("1")
    );
}

#[test]
fn seed_idempotent() {
    let t = TempDir::new("p-seed-idem");
    let conn = neu(&t.paths());
    assert_eq!(seed(&conn, default_presets(), T0), 20);
    let vorher = liste(&conn);
    assert_eq!(seed(&conn, default_presets(), T0 + 1), 0);
    // Auch mit zurueckgesetzter Version: nichts doppelt.
    conn.execute(
        "UPDATE catalog_meta SET value = '0' WHERE key = 'presets.defaults_version'",
        [],
    )
    .unwrap();
    assert_eq!(seed(&conn, default_presets(), T0 + 2), 0);
    assert_eq!(liste(&conn), vorher);
}

#[test]
fn tombstone_verhindert_wiederbelebung() {
    let t = TempDir::new("p-tomb");
    let conn = neu(&t.paths());
    seed(&conn, default_presets(), T0);
    let id = mit_key(&liste(&conn), "portrait").id;
    let tx = conn.unchecked_transaction().unwrap();
    presets::delete(&tx, id, T0 + 5).unwrap();
    tx.commit().unwrap();
    let (key, at): (String, i64) = conn
        .query_row(
            "SELECT builtin_key, deleted_at FROM preset_builtin_tombstones",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((key.as_str(), at), ("portrait", T0 + 5));
    conn.execute(
        "UPDATE catalog_meta SET value = '0' WHERE key = 'presets.defaults_version'",
        [],
    )
    .unwrap();
    assert_eq!(seed(&conn, default_presets(), T0 + 6), 0);
    assert_eq!(seed(&conn, &defaults_v2(), T0 + 7), 1, "nur das neue");
    let l = liste(&conn);
    assert!(
        l.iter()
            .all(|p| p.builtin_key.as_deref() != Some("portrait"))
    );
    assert_eq!(l.len(), 20);
}

#[test]
fn geaendertes_default_bleibt_bei_version_2() {
    let t = TempDir::new("p-v2");
    let conn = neu(&t.paths());
    seed(&conn, default_presets(), T0);
    let id = mit_key(&liste(&conn), "portrait").id;
    let eigen = body(0.77);
    let tx = conn.unchecked_transaction().unwrap();
    presets::replace_body(&tx, id, &eigen, T0 + 10).unwrap();
    tx.commit().unwrap();

    let v2 = defaults_v2();
    assert_eq!(seed(&conn, &v2, T0 + 20), 1);
    let l = liste(&conn);
    assert_eq!(l.len(), 21);
    let p = mit_key(&l, "portrait");
    assert_eq!(p.body, PresetBodyState::Ok(eigen), "nie ueberschrieben");
    assert_eq!(p.updated_at, T0 + 10);
    let n = mit_key(&l, "nebel");
    assert_eq!(n.name, "Nebel");
    assert_eq!(n.created_at, T0 + 20);
    assert_eq!(
        meta(&conn, "presets.defaults_version").as_deref(),
        Some("2")
    );
    // Version 2 erneut: nichts mehr.
    assert_eq!(seed(&conn, &v2, T0 + 30), 0);
}

#[test]
fn namenskonflikt_lumen_dann_lumen_2() {
    let t = TempDir::new("p-konflikt");
    let conn = neu(&t.paths());
    anlegen(&conn, "Portrait", &body(0.1)).unwrap();
    anlegen(&conn, "Portrait (Lumen)", &body(0.2)).unwrap();
    anlegen(&conn, "Neutral", &body(0.3)).unwrap();
    assert_eq!(seed(&conn, default_presets(), T0), 20);
    let l = liste(&conn);
    assert_eq!(l.len(), 23);
    assert_eq!(mit_key(&l, "portrait").name, "Portrait (Lumen 2)");
    assert_eq!(mit_key(&l, "neutral").name, "Neutral (Lumen)");
    assert_eq!(mit_key(&l, "punchy").name, "Punchy");
}

#[test]
fn defaults_version_in_catalog_meta() {
    let t = TempDir::new("p-meta");
    let conn = neu(&t.paths());
    assert_eq!(meta(&conn, "presets.defaults_version"), None);
    seed(&conn, default_presets(), T0);
    assert_eq!(
        meta(&conn, "presets.defaults_version").as_deref(),
        Some("1")
    );
}

#[test]
fn seed_unter_500ms() {
    let t = TempDir::new("p-seed-zeit");
    let conn = neu(&t.paths());
    let start = Instant::now();
    let n = seed(&conn, default_presets(), T0);
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    eprintln!("MESSUNG seed_defaults 20 Presets: {ms:.2} ms (Spec-Ziel 50 ms)");
    assert_eq!(n, 20);
    assert!(ms < 500.0, "seed_defaults {ms:.2} ms >= 500 ms");
}

// ------------------------------------------------------------ CRUD

#[test]
fn name_exakt_eindeutig() {
    let t = TempDir::new("p-name");
    let conn = neu(&t.paths());
    let a = anlegen(&conn, "Portrait", &body(0.1)).unwrap();
    let b = anlegen(&conn, "portrait", &body(0.2)).unwrap();
    assert_ne!(a, b);
    assert_eq!(
        anlegen(&conn, "  Portrait \t", &body(0.3)),
        Err(PresetDbError::NameTaken)
    );
    let c = anlegen(&conn, "  Herbst  ", &body(0.4)).unwrap();
    let l = liste(&conn);
    let herbst = l.iter().find(|p| p.id == c).unwrap();
    assert_eq!(herbst.name, "Herbst", "getrimmt gespeichert");
    assert_eq!(herbst.origin, PresetOrigin::Own);
    assert_eq!(herbst.builtin_key, None);
    assert_eq!(
        PresetDbError::NameTaken.text(),
        "Ein Preset mit diesem Namen existiert bereits."
    );
}

#[test]
fn sortierung_natural_dann_id() {
    let t = TempDir::new("p-sort");
    let conn = neu(&t.paths());
    for n in ["Preset 10", "preset 2", "Preset 2", "Alpha", "Preset 02"] {
        anlegen(&conn, n, &body(0.0)).unwrap();
    }
    let namen: Vec<String> = liste(&conn).into_iter().map(|p| p.name).collect();
    // natural_cmp: Gross/Klein gefaltet, Zahlen numerisch, Gleichstand nach
    // Bytes; gleiche Namen gibt es nicht (UNIQUE), `id` entscheidet nur bei
    // gleicher natural_cmp-Ordnung.
    assert_eq!(
        namen,
        vec!["Alpha", "Preset 02", "Preset 2", "preset 2", "Preset 10"]
    );
}

#[test]
fn beschaedigte_zeile_damaged() {
    let t = TempDir::new("p-kaputt");
    let conn = neu(&t.paths());
    let a = rohzeile(&conn, "Kaputt", "{kein json", 1);
    // Parst, besteht aber `validate_body` nicht (Belichtung ausserhalb).
    let b = rohzeile(&conn, "Zu hell", r#"{"adjustments":{"exposure":99}}"#, 1);
    let l = liste(&conn);
    let ka = l.iter().find(|p| p.id.0 == a).unwrap();
    assert_eq!(ka.body, PresetBodyState::Damaged("{kein json".to_owned()));
    let zu = l.iter().find(|p| p.id.0 == b).unwrap();
    assert_eq!(
        zu.body,
        PresetBodyState::Damaged(r#"{"adjustments":{"exposure":99}}"#.to_owned())
    );
}

#[test]
fn body_version_2_newer() {
    let t = TempDir::new("p-v2-body");
    let conn = neu(&t.paths());
    let roh = r#"{"adjustments":{},"layers":[1]}"#;
    let a = rohzeile(&conn, "Neu", roh, 2);
    let l = liste(&conn);
    assert_eq!(
        l.iter().find(|p| p.id.0 == a).unwrap().body,
        PresetBodyState::Newer(roh.to_owned())
    );
}

#[test]
fn unbekanntes_feld_newer() {
    let t = TempDir::new("p-feld");
    let conn = neu(&t.paths());
    let roh = r#"{"adjustments":{"exposure":0.5},"plugins":{"x":1}}"#;
    let a = rohzeile(&conn, "Mit Plugin", roh, 1);
    let l = liste(&conn);
    assert_eq!(
        l.iter().find(|p| p.id.0 == a).unwrap().body,
        PresetBodyState::Newer(roh.to_owned())
    );
}

/// N7 Task 10 (Fix 3): IDs werden nie wiederverwendet (AUTOINCREMENT wie
/// N6 A66), sonst traefe eine veraltete `PresetId` ein neues Preset.
#[test]
fn preset_id_nie_wiederverwendet() {
    let t = TempDir::new("p-id-neu");
    let conn = neu(&t.paths());
    let a = anlegen(&conn, "A", &body(0.1)).unwrap();
    let b = anlegen(&conn, "B", &body(0.2)).unwrap();
    let max = liste(&conn).iter().map(|p| p.id.0).max().unwrap();
    assert_eq!(b.0, max, "B ist das juengste Preset");
    let tx = conn.unchecked_transaction().unwrap();
    presets::delete(&tx, b, T0).unwrap();
    tx.commit().unwrap();
    let c = anlegen(&conn, "C", &body(0.3)).unwrap();
    assert!(c.0 > max, "neue ID {} > bisherige {max}", c.0);
    assert!(c.0 > a.0);
}

#[test]
fn ueberschreiben_behaelt_builtin_key() {
    let t = TempDir::new("p-ueber");
    let conn = neu(&t.paths());
    seed(&conn, default_presets(), T0);
    let vorher = mit_key(&liste(&conn), "landscape").clone();
    let tx = conn.unchecked_transaction().unwrap();
    presets::replace_body(&tx, vorher.id, &body(1.25), T0 + 99).unwrap();
    tx.commit().unwrap();
    let nachher = mit_key(&liste(&conn), "landscape").clone();
    assert_eq!(nachher.id, vorher.id);
    assert_eq!(nachher.name, vorher.name);
    assert_eq!(nachher.origin, PresetOrigin::Default);
    assert_eq!(nachher.created_at, vorher.created_at);
    assert_eq!(nachher.updated_at, T0 + 99);
    assert_eq!(nachher.body, PresetBodyState::Ok(body(1.25)));
    let tx = conn.unchecked_transaction().unwrap();
    assert_eq!(
        presets::replace_body(&tx, PresetId(9_999), &body(0.0), T0),
        Err(PresetDbError::NotFound)
    );
    assert_eq!(
        presets::delete(&tx, PresetId(9_999), T0),
        Err(PresetDbError::NotFound)
    );
    assert_eq!(PresetDbError::NotFound.text(), "Preset nicht gefunden.");
}

#[test]
fn preset_busy_text() {
    let t = TempDir::new("p-busy");
    let paths = t.paths();
    let conn = neu(&paths);
    conn.busy_timeout(Duration::from_millis(50)).unwrap();
    let andere = direkt(&paths);
    andere.execute_batch("BEGIN IMMEDIATE").unwrap();
    let err = anlegen(&conn, "Gesperrt", &body(0.0)).unwrap_err();
    assert_eq!(err, PresetDbError::Busy);
    assert_eq!(err.text(), BUSY_TEXT);
    assert_eq!(PresetDbError::Db("x".into()).text(), BUSY_TEXT);
    assert_eq!(
        PresetDbError::Db(lumen_catalog::DISK_FULL_TEXT.into()).text(),
        "Kein Platz auf dem Datenträger."
    );
    andere.execute_batch("ROLLBACK").unwrap();
    anlegen(&conn, "Gesperrt", &body(0.0)).unwrap();
}

/// Die asynchronen Befehle: Anlegen, Ersetzen, Loeschen, Fehler.
#[test]
fn preset_ereignisse_ueber_katalog() {
    let t = TempDir::new("p-async");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    // `true` = vom Writer angenommen (N7 Task 13: `false` nur ohne Writer).
    assert!(cat.create_preset(" Mein Look ".into(), body(0.3), PresetOrigin::Yaml, 1));
    let p = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetCreated { req: 1, preset } => Some(preset.clone()),
        CatalogEvent::PresetFailed { err, .. } => panic!("{err:?}"),
        _ => None,
    });
    assert_eq!(p.name, "Mein Look");
    assert_eq!(p.origin, PresetOrigin::Yaml);
    assert_eq!(p.body, PresetBodyState::Ok(body(0.3)));

    cat.create_preset("Mein Look".into(), body(0.4), PresetOrigin::Own, 2);
    let err = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetFailed { req: 2, err } => Some(err.clone()),
        _ => None,
    });
    assert_eq!(err, PresetDbError::NameTaken);

    assert!(cat.replace_preset_body(p.id, body(0.6), 3));
    let q = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetChanged { req: 3, preset } => Some(preset.clone()),
        _ => None,
    });
    assert_eq!(
        (q.id, q.body.clone()),
        (p.id, PresetBodyState::Ok(body(0.6)))
    );

    assert!(cat.delete_preset(p.id, 4));
    let id = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetDeleted { req: 4, id } => Some(*id),
        _ => None,
    });
    assert_eq!(id, p.id);
    cat.delete_preset(p.id, 5);
    let err = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetFailed { req: 5, err } => Some(err.clone()),
        _ => None,
    });
    assert_eq!(err, PresetDbError::NotFound);
    cat.shutdown();
}
