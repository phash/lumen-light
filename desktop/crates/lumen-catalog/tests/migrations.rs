//! Echte Migrationsstufen des Katalogs (Plan N7 Task 10): 001 (N6) → 002
//! (Presets, Tombstones, Batch-Rueckgaengig). Die Migrationsregeln selbst
//! (Sicherung, Rollback, Zwischenversionen) pruefen `tests/db.rs` mit
//! Test-Stufen.

mod common;

use common::TempDir;
use lumen_catalog::db::{CatalogPaths, KNOWN_VERSION, MIGRATIONS, open_db, open_db_with};
use rusqlite::Connection;

/// 2026-12-06 12:00:00 UTC.
const T0: i64 = 1_796_558_400_000;

fn user_version(conn: &Connection) -> u32 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

/// Katalog im Stand von N6 (nur Stufe 1).
fn katalog_v1(paths: &CatalogPaths) -> Connection {
    let (conn, info) = open_db_with(paths, T0, &MIGRATIONS[..1]).unwrap();
    assert!(info.created);
    assert_eq!(user_version(&conn), 1);
    conn
}

/// Inhalt aller N6-Tabellen als Text (Zeilen nach `rowid`).
fn n6_inhalt(conn: &Connection) -> Vec<String> {
    let mut out = Vec::new();
    for t in [
        "volumes",
        "folders",
        "imports",
        "images",
        "edits",
        "pending_writes",
        "plugin_meta",
    ] {
        let mut st = conn
            .prepare(&format!("SELECT * FROM {t} ORDER BY rowid"))
            .unwrap();
        let n = st.column_count();
        // N11-Spalten (Migration 004) gehoeren nicht zum N6-Inhalt; sie
        // prueft `migration_003_nach_004`.
        let n6: Vec<usize> = (0..n)
            .filter(|&i| !st.column_name(i).unwrap().starts_with("sharp_"))
            .collect();
        let zeilen: Vec<String> = st
            .query_map([], |r| {
                let mut z = Vec::with_capacity(n);
                for &i in &n6 {
                    let v: rusqlite::types::Value = r.get(i)?;
                    z.push(format!("{v:?}"));
                }
                Ok(format!("{t}: {}", z.join(" | ")))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        out.extend(zeilen);
    }
    out
}

fn tabellen(conn: &Connection) -> Vec<String> {
    conn.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

const NEU: [&str; 7] = [
    "batch_undo",
    "batch_undo_items",
    "edit_revision_floor",
    "preset_builtin_tombstones",
    "presets",
    "provisional_sidecars",
    "removed_pending_deletes",
];

fn pruefe_002(conn: &Connection) {
    let t = tabellen(conn);
    for n in NEU {
        assert!(t.iter().any(|x| x == n), "{n} fehlt: {t:?}");
    }
    // batch_undo hat hoechstens eine Zeile (id = 1).
    assert!(
        conn.execute(
            "INSERT INTO batch_undo (id, preset_name, image_count, created_at)
             VALUES (2, 'x', 1, 0)",
            [],
        )
        .is_err()
    );
    // prev_hash / new_sidecar_sha256 nur 32 Byte (wie edits.edit_hash).
    conn.execute_batch(
        "INSERT OR IGNORE INTO volumes (id, kind, identity, last_mount_path, last_seen_at)
           VALUES (900, 'fixed', 'path:/m', '/m', 0);
         INSERT OR IGNORE INTO folders (id, volume_id, rel_path) VALUES (900, 900, '');
         INSERT INTO images (id, folder_id, file_name, name_key, size, mtime_ns, sort_time,
           imported_at) VALUES (900, 900, 'm.jpg', x'00', 1, 0, 0, 0);",
    )
    .unwrap();
    assert!(
        conn.execute(
            "INSERT INTO batch_undo_items (image_id, prev_hash, new_revision) VALUES (900, x'01', 1)",
            [],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO batch_undo_items (image_id, new_revision, new_sidecar_sha256)
             VALUES (900, 1, x'0102')",
            [],
        )
        .is_err()
    );
    conn.execute(
        "INSERT INTO batch_undo_items (image_id, prev_hash, new_revision, new_sidecar_sha256)
         VALUES (900, zeroblob(32), 1, NULL)",
        [],
    )
    .unwrap();
    // Nachlauf app-data 1: eine geloeschte edits-Zeile hinterlaesst ihre
    // Revision (die naechste Zeile setzt dahinter fort).
    conn.execute_batch(
        "INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at)
           VALUES (900, '{}', zeroblob(32), 4, 0);
         DELETE FROM edits WHERE image_id = 900;
         INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at)
           VALUES (900, '{}', zeroblob(32), 2, 0);
         DELETE FROM edits WHERE image_id = 900;
         INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at)
           VALUES (900, '{}', zeroblob(32), 5, 0);",
    )
    .unwrap();
    let floor: i64 = conn
        .query_row(
            "SELECT revision FROM edit_revision_floor WHERE image_id = 900",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(floor, 4, "nie kleiner");
    // Nachlauf 2 catalog 3: je Bild eine Vormerkung je SHA-256.
    conn.execute_batch(
        "INSERT INTO pending_deletes (image_id, sha256, created_at) VALUES (900, zeroblob(32), 0);
         INSERT INTO pending_deletes (image_id, sha256, created_at)
           VALUES (900, x'0101010101010101010101010101010101010101010101010101010101010101', 0);",
    )
    .unwrap();
    assert!(
        conn.execute(
            "INSERT INTO pending_deletes (image_id, sha256, created_at) VALUES (900, zeroblob(32), 1)",
            [],
        )
        .is_err()
    );
    // Entfernen des Bildes kaskadiert (auch mit edits-Zeile: der Trigger
    // legt fuer ein entferntes Bild keine Untergrenze an).
    conn.execute("DELETE FROM images WHERE id = 900", [])
        .unwrap();
    // Die Vormerkungen bleiben nach Ort, beide, mit Entfernzeitpunkt
    // (Nachlauf catalog 3, Nachlauf 2 catalog 1).
    let (n, ohne_zeit): (i64, i64) = conn
        .query_row(
            "SELECT count(*), count(*) FILTER (WHERE removed_at < 1700000000000)
             FROM removed_pending_deletes WHERE volume_id = 900 AND file_name = 'm.jpg'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((n, ohne_zeit), (2, 0));
    for t in [
        "batch_undo_items",
        "edits",
        "edit_revision_floor",
        "pending_deletes",
    ] {
        let n: i64 = conn
            .query_row(
                &format!("SELECT count(*) FROM {t} WHERE image_id = 900"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0, "{t}");
    }
    // origin nur die vier Werte.
    assert!(
        conn.execute(
            "INSERT INTO presets (name, body, origin, created_at, updated_at)
             VALUES ('x', '{}', 'fremd', 0, 0)",
            [],
        )
        .is_err()
    );
}

#[test]
fn migration_001_nach_002_leer_und_befuellt() {
    assert_eq!(KNOWN_VERSION, 4);
    assert_eq!(MIGRATIONS.len(), 4);
    assert_eq!(MIGRATIONS[1].0, 2);

    // Leer.
    let t = TempDir::new("mig-leer");
    let paths = t.paths();
    drop(katalog_v1(&paths));
    let (conn, info) = open_db(&paths, T0 + 1_000).unwrap();
    assert_eq!(info.migrated_from, Some(1));
    let b = info.backup.clone().unwrap();
    assert_eq!(b, paths.backups().join("catalog-v1-20261206-120001.sqlite"));
    assert!(b.exists());
    assert_eq!(user_version(&conn), KNOWN_VERSION);
    pruefe_002(&conn);
    drop(conn);
    let alt = Connection::open(&b).unwrap();
    assert_eq!(user_version(&alt), 1, "Sicherung bleibt v1");
    assert!(!tabellen(&alt).iter().any(|x| x == "presets"));

    // Befuellt: N6-Daten bleiben unveraendert.
    let t = TempDir::new("mig-voll");
    let paths = t.paths();
    let conn = katalog_v1(&paths);
    conn.execute_batch(
        "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
           VALUES ('fixed', 'path:/fotos', '/fotos', 5);
         INSERT INTO folders (volume_id, rel_path, is_root) VALUES (1, '2026', 1);
         INSERT INTO imports (kind, source, started_at) VALUES ('reference', '/fotos', 7);
         INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
           imported_at, rating, color_label, flag, import_id, format)
           VALUES (1, 'a.NEF', x'0161', 10, 11, 12, 13, 4, 'red', 'pick', 1, 'raw:nef');
         INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
           imported_at) VALUES (1, 'b.jpg', x'0162', 20, 21, 22, 23);
         INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at, provisional)
           VALUES (1, '{\"adjustments\":{}}', zeroblob(32), 3, 99, 0);
         INSERT INTO pending_writes (image_id, kind, created_at) VALUES (2, 'xmp', 5);
         INSERT INTO plugin_meta (image_id, plugin_id, key, value) VALUES (1, 'p', 'k', 'v');",
    )
    .unwrap();
    let vorher = n6_inhalt(&conn);
    drop(conn);
    let (conn, info) = open_db(&paths, T0 + 2_000).unwrap();
    assert_eq!(info.migrated_from, Some(1));
    assert!(info.backup.unwrap().exists());
    assert_eq!(user_version(&conn), KNOWN_VERSION);
    assert_eq!(n6_inhalt(&conn), vorher);
    let presets: i64 = conn
        .query_row("SELECT count(*) FROM presets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        presets, 0,
        "Migration legt keine Presets an (Seeding im Start)"
    );
    pruefe_002(&conn);

    // Zweites Oeffnen: keine weitere Migration, keine neue Sicherung.
    drop(conn);
    let (_conn, info) = open_db(&paths, T0 + 3_000).unwrap();
    assert_eq!(info.migrated_from, None);
    assert_eq!(info.backup, None);
}

const SCHAERFE_SPALTEN: [&str; 6] = [
    "sharp_verdict",
    "sharp_version",
    "sharp_size",
    "sharp_mtime_ns",
    "sharp_sha256",
    "sharp_at",
];

fn spalten(conn: &Connection, tabelle: &str) -> Vec<String> {
    let mut st = conn
        .prepare(&format!("SELECT name FROM pragma_table_info('{tabelle}')"))
        .unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn migration_003_nach_004() {
    assert_eq!(KNOWN_VERSION, 4);
    assert_eq!(MIGRATIONS[3].0, 4);

    let t = TempDir::new("mig-004");
    let paths = t.paths();
    let (conn, info) = open_db_with(&paths, T0, &MIGRATIONS[..3]).unwrap();
    assert!(info.created);
    assert_eq!(user_version(&conn), 3);
    conn.execute_batch(
        "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
           VALUES ('fixed', 'path:/fotos', '/fotos', 5);
         INSERT INTO folders (volume_id, rel_path, is_root) VALUES (1, '2026', 1);
         INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
           imported_at, rating, color_label, flag, content_sha256)
           VALUES (1, 'a.NEF', x'0161', 10, 11, 12, 13, 4, 'red', 'pick', zeroblob(32));",
    )
    .unwrap();
    let vorher = n6_inhalt(&conn);
    drop(conn);

    let (conn, info) = open_db(&paths, T0 + 1_000).unwrap();
    assert_eq!(info.migrated_from, Some(3));
    let b = info.backup.clone().unwrap();
    assert_eq!(b, paths.backups().join("catalog-v3-20261206-120001.sqlite"));
    assert!(b.exists());
    assert_eq!(user_version(&conn), 4);
    let cols = spalten(&conn, "images");
    for c in SCHAERFE_SPALTEN {
        assert!(cols.iter().any(|x| x == c), "Spalte {c} fehlt: {cols:?}");
        let null: bool = conn
            .query_row(&format!("SELECT {c} IS NULL FROM images"), [], |r| r.get(0))
            .unwrap();
        assert!(null, "{c} nach der Migration NULL");
    }
    // Bisherige Spalten und Werte unveraendert.
    assert_eq!(n6_inhalt(&conn), vorher);

    // CHECKs der neuen Spalten.
    assert!(
        conn.execute("UPDATE images SET sharp_verdict = 'blurry'", [])
            .is_err()
    );
    assert!(
        conn.execute("UPDATE images SET sharp_sha256 = zeroblob(31)", [])
            .is_err()
    );
    for v in ["sharp", "unsharp", "unknown"] {
        conn.execute("UPDATE images SET sharp_verdict = ?1", [v])
            .unwrap();
    }
    conn.execute("UPDATE images SET sharp_sha256 = zeroblob(32)", [])
        .unwrap();
    drop(conn);

    // Sicherung bleibt v3 ohne die neuen Spalten.
    let alt = Connection::open(&b).unwrap();
    assert_eq!(user_version(&alt), 3, "Sicherung bleibt v3");
    assert!(!spalten(&alt, "images").iter().any(|x| x == "sharp_verdict"));
    drop(alt);

    // Zweites Oeffnen: keine weitere Migration, keine neue Sicherung.
    let (_conn, info) = open_db(&paths, T0 + 2_000).unwrap();
    assert_eq!(info.migrated_from, None);
    assert_eq!(info.backup, None);
}
