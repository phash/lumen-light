//! N11 Schaerfe-Urteil im Katalog (Plan N11 Task 9, Spec „Schärfe prüfen“):
//! Migration 004, `set_sharpness` (Writer), `sharpness_candidates` (Leser),
//! Gueltigkeit (Version, Hash bzw. Groesse + mtime) und Filter „Schärfe“.

mod common;

use std::path::PathBuf;

use common::{TempDir, bilder, direkt, jetzt_ms, oeffnen, warte};
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::query::{LibraryQuery, Source};
use lumen_catalog::{Catalog, ImageId, SharpCandidate};
use lumen_core::library::filter::LibraryFilter;
use lumen_core::library::sharpness::{
    SHARPNESS_VERDICT_VERSION, SharpnessFilter, SharpnessRecord, SharpnessState, SharpnessVerdict,
};
use rusqlite::Connection;

/// Urteil passend zu `common::bilder` (Groesse 1000, mtime 0, ohne Hash).
fn urteil(verdict: SharpnessVerdict) -> SharpnessRecord {
    SharpnessRecord {
        verdict,
        version: SHARPNESS_VERDICT_VERSION,
        size: 1000,
        mtime_ns: 0,
        sha256: None,
    }
}

fn setzen(cat: &Catalog, ev: &mut Vec<CatalogEvent>, id: ImageId, rec: SharpnessRecord) {
    cat.set_sharpness(id, rec);
    warte(cat, ev, |e| match e {
        CatalogEvent::ImagesChanged(ids) if ids == &vec![id] => Some(()),
        CatalogEvent::Error(m) => panic!("Error: {m}"),
        _ => None,
    });
}

fn zustand(cat: &Catalog, ev: &mut Vec<CatalogEvent>, id: ImageId, g: u64) -> SharpnessState {
    cat.fetch_rows(vec![id], g);
    warte(cat, ev, |e| match e {
        CatalogEvent::Rows { generation, rows } if *generation == g => {
            Some(rows.first().expect("Zeile").sharpness)
        }
        CatalogEvent::QueryFailed { generation, msg } if *generation == g => {
            panic!("QueryFailed: {msg}")
        }
        _ => None,
    })
}

fn abfrage(cat: &Catalog, ev: &mut Vec<CatalogEvent>, sf: SharpnessFilter, g: u64) -> Vec<ImageId> {
    cat.query(
        LibraryQuery {
            source: Source::All,
            filter: LibraryFilter {
                sharpness: sf,
                ..LibraryFilter::default()
            },
            sticky: Vec::new(),
        },
        g,
    );
    let mut ids = warte(cat, ev, |e| match e {
        CatalogEvent::QueryDone(r) if r.generation == g => Some(r.ids.clone()),
        CatalogEvent::QueryFailed { generation, msg } if *generation == g => {
            panic!("QueryFailed: {msg}")
        }
        _ => None,
    });
    ids.sort();
    ids
}

type Spalten = (
    Option<String>,
    Option<u32>,
    Option<i64>,
    Option<i64>,
    Option<Vec<u8>>,
    Option<i64>,
);

fn spalten(conn: &Connection, id: ImageId) -> Spalten {
    conn.query_row(
        "SELECT sharp_verdict, sharp_version, sharp_size, sharp_mtime_ns, sharp_sha256, sharp_at
         FROM images WHERE id = ?1",
        [id.0],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        },
    )
    .unwrap()
}

#[test]
fn set_sharpness_speichert_und_meldet() {
    let t = TempDir::new("sharp-set");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 2);
    assert_eq!(spalten(&conn, ids[0]), (None, None, None, None, None, None));
    assert_eq!(zustand(&cat, &mut ev, ids[0], 1), SharpnessState::Unchecked);

    let vorher = jetzt_ms();
    let rec = SharpnessRecord {
        sha256: Some([7u8; 32]),
        ..urteil(SharpnessVerdict::Unsharp)
    };
    setzen(&cat, &mut ev, ids[0], rec);
    let (verdict, version, size, mtime, sha, at) = spalten(&conn, ids[0]);
    assert_eq!(verdict.as_deref(), Some("unsharp"));
    assert_eq!(version, Some(SHARPNESS_VERDICT_VERSION));
    assert_eq!((size, mtime), (Some(1000), Some(0)));
    assert_eq!(sha, Some(vec![7u8; 32]));
    let at = at.expect("sharp_at");
    assert!(
        at >= vorher && at <= jetzt_ms(),
        "sharp_at = jetzt (ms UTC)"
    );
    // Bild ohne Inhalts-Hash: Groesse + mtime gleich -> gueltig.
    assert_eq!(zustand(&cat, &mut ev, ids[0], 2), SharpnessState::Unsharp);
    // Das andere Bild bleibt unberuehrt.
    assert_eq!(spalten(&conn, ids[1]), (None, None, None, None, None, None));

    // Ueberschreiben mit neuem Urteil.
    setzen(&cat, &mut ev, ids[0], urteil(SharpnessVerdict::Sharp));
    assert_eq!(spalten(&conn, ids[0]).4, None);
    assert_eq!(zustand(&cat, &mut ev, ids[0], 3), SharpnessState::Sharp);
    cat.shutdown();
}

#[test]
fn datei_geaendert_urteil_ungueltig() {
    let t = TempDir::new("sharp-geaendert");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 1);
    setzen(&cat, &mut ev, ids[0], urteil(SharpnessVerdict::Sharp));
    assert_eq!(zustand(&cat, &mut ev, ids[0], 1), SharpnessState::Sharp);
    assert_eq!(abfrage(&cat, &mut ev, SharpnessFilter::Sharp, 2), ids);

    // mtime + 1 ohne Hash: Datei geaendert, Urteil gilt nicht mehr.
    conn.execute("UPDATE images SET mtime_ns = mtime_ns + 1", [])
        .unwrap();
    assert_eq!(zustand(&cat, &mut ev, ids[0], 3), SharpnessState::Unchecked);
    assert!(abfrage(&cat, &mut ev, SharpnessFilter::Sharp, 4).is_empty());
    assert_eq!(abfrage(&cat, &mut ev, SharpnessFilter::Unchecked, 5), ids);

    // Mit beiden Hashes zaehlt nur der Hash (Preflight F12): gleicher Hash
    // bei anderem mtime gueltig, anderer Hash bei gleichem mtime nicht.
    conn.execute("UPDATE images SET content_sha256 = zeroblob(32)", [])
        .unwrap();
    let mit_hash = SharpnessRecord {
        sha256: Some([0u8; 32]),
        mtime_ns: 999,
        ..urteil(SharpnessVerdict::Sharp)
    };
    setzen(&cat, &mut ev, ids[0], mit_hash);
    assert_eq!(zustand(&cat, &mut ev, ids[0], 6), SharpnessState::Sharp);
    assert_eq!(abfrage(&cat, &mut ev, SharpnessFilter::Sharp, 7), ids);
    let anderer_hash = SharpnessRecord {
        sha256: Some([1u8; 32]),
        mtime_ns: 1,
        ..urteil(SharpnessVerdict::Sharp)
    };
    setzen(&cat, &mut ev, ids[0], anderer_hash);
    assert_eq!(zustand(&cat, &mut ev, ids[0], 8), SharpnessState::Unchecked);
    assert_eq!(abfrage(&cat, &mut ev, SharpnessFilter::Unchecked, 9), ids);

    // Andere Messversion: veraltet.
    setzen(
        &cat,
        &mut ev,
        ids[0],
        SharpnessRecord {
            version: SHARPNESS_VERDICT_VERSION + 1,
            sha256: Some([0u8; 32]),
            ..urteil(SharpnessVerdict::Sharp)
        },
    );
    assert_eq!(
        zustand(&cat, &mut ev, ids[0], 10),
        SharpnessState::Unchecked
    );
    assert!(abfrage(&cat, &mut ev, SharpnessFilter::Sharp, 11).is_empty());
    cat.shutdown();
}

#[test]
fn kandidaten_ohne_gueltige() {
    let t = TempDir::new("sharp-kandidaten");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 3);
    conn.execute(
        "UPDATE images SET missing = 1, content_sha256 = zeroblob(32) WHERE id = ?1",
        [ids[2].0],
    )
    .unwrap();
    setzen(&cat, &mut ev, ids[1], urteil(SharpnessVerdict::Unknown));

    // Reihenfolge wie angefragt; doppelte und unbekannte IDs fallen weg.
    cat.sharpness_candidates(vec![ids[2], ids[1], ids[0], ids[2], ImageId(9_999)], 7);
    let (items, valid) = warte(&cat, &mut ev, |e| match e {
        CatalogEvent::SharpnessCandidates {
            req: 7,
            items,
            valid,
        } => Some((items.clone(), *valid)),
        _ => None,
    });
    assert_eq!(items.len(), 2);
    assert_eq!(valid, 1);
    // `offline` folgt der Volume-Erkennung (wie `Rows`); `/fotos` ist kein
    // echter Einhaengepunkt, der Zeitpunkt der ersten Meldung ist offen.
    let offline: Vec<bool> = items.iter().map(|c| c.offline).collect();
    let pfad = |i: usize| PathBuf::from("/fotos/2026").join(format!("DSC_{i:05}.NEF"));
    assert_eq!(
        items,
        vec![
            SharpCandidate {
                id: ids[2],
                path: pfad(2),
                size: 1000,
                mtime_ns: 0,
                content_sha256: Some([0u8; 32]),
                offline: offline[0],
                missing: true,
            },
            SharpCandidate {
                id: ids[0],
                path: pfad(0),
                size: 1000,
                mtime_ns: 0,
                content_sha256: None,
                offline: offline[1],
                missing: false,
            },
        ]
    );

    // Mehr als ein Block (CHUNK = 500).
    let viele = bilder_weiter(&conn, 1_200);
    let mut alle = ids.clone();
    alle.extend(&viele);
    cat.sharpness_candidates(alle.clone(), 8);
    let (items, valid) = warte(&cat, &mut ev, |e| match e {
        CatalogEvent::SharpnessCandidates {
            req: 8,
            items,
            valid,
        } => Some((items.clone(), *valid)),
        _ => None,
    });
    assert_eq!(valid, 1);
    let erwartet: Vec<ImageId> = alle.iter().copied().filter(|i| *i != ids[1]).collect();
    assert_eq!(items.iter().map(|c| c.id).collect::<Vec<_>>(), erwartet);
    cat.shutdown();
}

/// Weitere Bilder im Ordner von `common::bilder` (Ordner 1).
fn bilder_weiter(conn: &Connection, n: usize) -> Vec<ImageId> {
    let tx = conn.unchecked_transaction().unwrap();
    let mut ids = Vec::with_capacity(n);
    {
        let mut st = tx
            .prepare(
                "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
                   imported_at) VALUES (1, ?1, ?2, 1000, 0, 0, 0)",
            )
            .unwrap();
        for i in 0..n {
            let name = format!("X_{i:05}.NEF");
            st.execute(rusqlite::params![name, name.as_bytes()])
                .unwrap();
            ids.push(ImageId(tx.last_insert_rowid()));
        }
    }
    tx.commit().unwrap();
    ids
}

type Meta = (
    u8,
    Option<String>,
    String,
    Option<i64>,
    Option<String>,
    Option<i64>,
    String,
    i64,
);

fn meta(conn: &Connection, id: ImageId) -> Meta {
    conn.query_row(
        "SELECT rating, color_label, flag, meta_changed_at, xmp_name, xmp_mtime_ns,
           sidecar_state, (SELECT count(*) FROM pending_writes)
         FROM images WHERE id = ?1",
        [id.0],
        |r| {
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
        },
    )
    .unwrap()
}

#[test]
fn meta_unberuehrt() {
    let t = TempDir::new("sharp-meta");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 1);
    conn.execute(
        "UPDATE images SET rating = 3, color_label = 'green', flag = 'reject',
           meta_changed_at = 42, xmp_name = 'DSC_00000.xmp', xmp_mtime_ns = 77",
        [],
    )
    .unwrap();
    let vorher = meta(&conn, ids[0]);
    setzen(&cat, &mut ev, ids[0], urteil(SharpnessVerdict::Unsharp));
    assert_eq!(meta(&conn, ids[0]), vorher);
    // Kein MetaDone und kein XMP-Auftrag fuer ein Urteil.
    assert!(
        !ev.iter()
            .any(|e| matches!(e, CatalogEvent::MetaDone { .. })),
        "{ev:?}"
    );
    cat.shutdown();
}

#[test]
fn unknown_nicht_unter_unscharf() {
    let t = TempDir::new("sharp-unknown");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 4);
    setzen(&cat, &mut ev, ids[0], urteil(SharpnessVerdict::Sharp));
    setzen(&cat, &mut ev, ids[1], urteil(SharpnessVerdict::Unsharp));
    setzen(&cat, &mut ev, ids[2], urteil(SharpnessVerdict::Unknown));
    assert_eq!(zustand(&cat, &mut ev, ids[2], 1), SharpnessState::Unknown);

    assert_eq!(
        abfrage(&cat, &mut ev, SharpnessFilter::Unsharp, 2),
        vec![ids[1]]
    );
    assert_eq!(
        abfrage(&cat, &mut ev, SharpnessFilter::Sharp, 3),
        vec![ids[0]]
    );
    // Nicht beurteilbar ist gemessen, also nicht „ungeprueft“.
    assert_eq!(
        abfrage(&cat, &mut ev, SharpnessFilter::Unchecked, 4),
        vec![ids[3]]
    );
    assert_eq!(abfrage(&cat, &mut ev, SharpnessFilter::All, 5), ids);
    cat.shutdown();
}

/// SQL und `sharpness_state` sind sich auch bei fehlender Groesse/mtime im
/// Urteil einig (Review Task 9): gleiche Hashes, aber `sharp_size` bzw.
/// `sharp_mtime_ns` NULL = ungeprueft, nicht gueltig.
#[test]
fn urteil_ohne_groesse_ungueltig() {
    let t = TempDir::new("sharp-ohne-groesse");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 2);
    conn.execute("UPDATE images SET content_sha256 = zeroblob(32)", [])
        .unwrap();
    let rec = SharpnessRecord {
        sha256: Some([0u8; 32]),
        ..urteil(SharpnessVerdict::Sharp)
    };
    setzen(&cat, &mut ev, ids[0], rec);
    setzen(&cat, &mut ev, ids[1], rec);
    assert_eq!(abfrage(&cat, &mut ev, SharpnessFilter::Sharp, 1), ids);
    conn.execute(
        "UPDATE images SET sharp_size = NULL WHERE id = ?1",
        [ids[0].0],
    )
    .unwrap();
    conn.execute(
        "UPDATE images SET sharp_mtime_ns = NULL WHERE id = ?1",
        [ids[1].0],
    )
    .unwrap();
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(
            zustand(&cat, &mut ev, *id, 2 + i as u64),
            SharpnessState::Unchecked
        );
    }
    assert!(abfrage(&cat, &mut ev, SharpnessFilter::Sharp, 4).is_empty());
    assert_eq!(abfrage(&cat, &mut ev, SharpnessFilter::Unchecked, 5), ids);
    cat.shutdown();
}
