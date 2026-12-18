//! Schreib-/Lese-Thread, asynchrones Oeffnen, Ereignisse, Fehlerpfade (Plan N6
//! Task 4, Builder-Ruling 10).

mod common;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::{TempDir, bilder, direkt, oeffnen, stand, still, warte, zaehl_notify};
use lumen_catalog::db::{CatalogLock, CatalogPaths, latest_backup};
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::query::{LibraryQuery, Source};
use lumen_catalog::{Catalog, DISK_FULL_TEXT, FolderId, ImageId, OpenError};
use lumen_core::library::filter::{ImageSort, LibraryFilter};
use lumen_core::library::meta::ImageMetaPatch;
use rusqlite::Connection;

fn alle() -> LibraryQuery {
    LibraryQuery {
        source: Source::All,
        filter: LibraryFilter {
            sort: ImageSort::CreatedAsc,
            ..LibraryFilter::default()
        },
        sticky: Vec::new(),
    }
}

fn sterne(n: u8) -> ImageMetaPatch {
    ImageMetaPatch {
        rating: Some(n),
        ..ImageMetaPatch::default()
    }
}

fn meta_done(cat: &Catalog, rest: &mut Vec<CatalogEvent>, req: u64) -> Result<(), String> {
    warte(cat, rest, |e| match e {
        CatalogEvent::MetaDone { req: r, result } if *r == req => Some(result.clone()),
        _ => None,
    })
}

fn meta(paths: &CatalogPaths, key: &str) -> Option<String> {
    let c = Connection::open(paths.catalog()).unwrap();
    c.query_row(
        "SELECT value FROM catalog_meta NOT INDEXED WHERE key = ?1",
        [key],
        |r| r.get(0),
    )
    .ok()
}

#[test]
fn oeffnen_asynchron() {
    let t = TempDir::new("async");
    let paths = t.paths();
    let start = Instant::now();
    let cat = Catalog::open(paths.clone(), still());
    // open kehrt sofort zurueck (Arbeit auf lumen-catalog-w).
    assert!(start.elapsed() < Duration::from_millis(200));
    let mut rest = Vec::new();
    let info = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Opened(info) => Some(info.clone()),
        CatalogEvent::OpenFailed(err) => panic!("OpenFailed: {err:?}"),
        _ => None,
    });
    assert!(info.created);
    assert_eq!(info.catalog_uuid.len(), 32);
    assert!(info.catalog_uuid.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(
        meta(&paths, "catalog_uuid").as_deref(),
        Some(info.catalog_uuid.as_str())
    );
    // Ordnerbaum kommt nach dem Oeffnen (leer).
    let folders = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Folders(f) => Some(f.clone()),
        _ => None,
    });
    assert!(folders.is_empty());

    // Zweite Instanz: gesperrt, ebenfalls als Ereignis.
    let zweite = Catalog::open(paths.clone(), still());
    let err = warte(&zweite, &mut Vec::new(), |e| match e {
        CatalogEvent::OpenFailed(err) => Some(err.clone()),
        CatalogEvent::Opened(_) => panic!("zweite Instanz geoeffnet"),
        _ => None,
    });
    assert_eq!(err, OpenError::Locked);
    zweite.shutdown();
    cat.shutdown();
}

#[test]
fn neueste_generation_gewinnt() {
    let t = TempDir::new("gen");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let conn = direkt(&paths);
    let ids = bilder(&conn, 10);
    conn.execute("UPDATE images SET rating = 3 WHERE id <= ?1", [ids[3].0])
        .unwrap();

    let mut ab3 = alle();
    ab3.filter.min_rating = 3;
    cat.query(alle(), 1);
    cat.query(ab3, 2);
    let mut ergebnisse = Vec::new();
    let mut rest = Vec::new();
    while ergebnisse.len() < 2 {
        let r = warte(&cat, &mut rest, |e| match e {
            CatalogEvent::QueryDone(r) => Some(r.clone()),
            CatalogEvent::QueryFailed { msg, .. } => panic!("QueryFailed: {msg}"),
            _ => None,
        });
        ergebnisse.push(r);
    }
    assert_eq!(ergebnisse[0].generation, 1);
    assert_eq!(ergebnisse[0].ids, ids);
    // App-seitig gilt das zuletzt eingetroffene Ergebnis mit der hoechsten gen.
    let letzte = ergebnisse.iter().max_by_key(|r| r.generation).unwrap();
    assert_eq!(letzte.generation, 2);
    assert_eq!(letzte.ids, ids[..4].to_vec());
    assert_eq!((letzte.filtered_total, letzte.source_total), (4, 10));

    // Zeilen tragen ihre Generation.
    cat.fetch_rows(vec![ids[2], ids[0]], 2);
    let (g, rows) = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Rows { generation, rows } => Some((*generation, rows.clone())),
        _ => None,
    });
    assert_eq!(g, 2);
    assert_eq!(
        rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![ids[2], ids[0]]
    );
    assert!(rows[0].path.ends_with("2026/DSC_00002.NEF"));
    cat.shutdown();
}

#[test]
fn leser_waehrend_schreiben() {
    let t = TempDir::new("wal");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let conn = direkt(&paths);
    bilder(&conn, 100);

    let hold = cat.__hold_write(10_000);
    let start = Instant::now();
    cat.query(alle(), 5);
    let r = warte(&cat, &mut Vec::new(), |e| match e {
        CatalogEvent::QueryDone(r) => Some(r.clone()),
        CatalogEvent::QueryFailed { msg, .. } => panic!("QueryFailed: {msg}"),
        _ => None,
    });
    let dauer = start.elapsed();
    assert_eq!(r.generation, 5);
    assert_eq!(
        (r.source_total, r.filtered_total, r.ids.len()),
        (100, 100, 100)
    );
    // Nur Sicherheitsnetz (WAL: Leser wartet nie auf den Schreiber).
    assert!(dauer < Duration::from_millis(50), "{dauer:?}");
    drop(hold);

    cat.query(alle(), 6);
    let r = warte(&cat, &mut Vec::new(), |e| match e {
        CatalogEvent::QueryDone(r) => Some(r.clone()),
        _ => None,
    });
    assert_eq!((r.generation, r.source_total), (6, 100));
    cat.shutdown();
}

#[test]
fn platte_voll_fehlertext() {
    let t = TempDir::new("voll");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let conn = direkt(&paths);
    let ids = bilder(&conn, 1);
    let mut ev = Vec::new();
    cat.__inject_sqlite_full();
    cat.set_meta(ids.clone(), sterne(3), 1);
    assert_eq!(meta_done(&cat, &mut ev, 1), Err(DISK_FULL_TEXT.to_owned()));
    assert_eq!(DISK_FULL_TEXT, "Kein Platz auf dem Datenträger.");
    let r: u8 = conn
        .query_row("SELECT rating FROM images", [], |r| r.get(0))
        .unwrap();
    assert_eq!(r, 0);
    // Einmaliger Fehler: das naechste Schreiben gelingt.
    cat.set_meta(ids, sterne(3), 2);
    assert_eq!(meta_done(&cat, &mut ev, 2), Ok(()));
    cat.shutdown();
}

#[test]
fn notify_bei_jedem_ereignis() {
    let t = TempDir::new("notify");
    let paths = t.paths();
    let (notify, zaehler) = zaehl_notify();
    let cat = Catalog::open(paths.clone(), notify);
    let mut alle_ereignisse = Vec::new();
    warte(&cat, &mut alle_ereignisse, |e| match e {
        CatalogEvent::Opened(_) => Some(()),
        _ => None,
    });
    let conn = direkt(&paths);
    let ids = bilder(&conn, 3);
    cat.query(alle(), 1);
    cat.fetch_rows(ids.clone(), 1);
    cat.set_meta(ids.clone(), sterne(1), 2);
    cat.upsert_edit(ids[0], &stand(0.1), 1, None, 3);
    cat.load_edit(ids[0], 4);
    warte(&cat, &mut alle_ereignisse, |e| match e {
        CatalogEvent::Edit { req: 4, .. } => Some(()),
        _ => None,
    });
    std::thread::sleep(Duration::from_millis(200));
    alle_ereignisse.extend(cat.poll());
    // Opened + Edit (oben herausgenommen) plus der Rest.
    let n = alle_ereignisse.len() + 2;
    // Folders, QueryDone, Rows, MetaDone, ImagesChanged, EditStored,
    // ImagesChanged sind mindestens dabei.
    assert!(n >= 9, "{alle_ereignisse:?}");
    assert_eq!(zaehler.load(Ordering::SeqCst), n);
    cat.shutdown();
}

#[test]
fn shutdown_setzt_clean() {
    let t = TempDir::new("clean");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let conn = direkt(&paths);
    let ids = bilder(&conn, 2);
    drop(conn);
    assert_eq!(meta(&paths, "clean_shutdown").as_deref(), Some("0"));
    // Ohne auf MetaDone zu warten: shutdown arbeitet die Warteschlange ab.
    cat.set_meta(ids, sterne(5), 1);
    cat.shutdown();
    assert_eq!(meta(&paths, "clean_shutdown").as_deref(), Some("1"));
    let c = direkt(&paths);
    let n: i64 = c
        .query_row("SELECT count(*) FROM images WHERE rating = 5", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 2);
    // Sperre frei, taegliche Sicherung geschrieben.
    let _lock = CatalogLock::acquire(&paths.lock()).unwrap();
    assert!(latest_backup(&paths).is_some());
}

#[test]
fn laufzeit_korrupt_meldet() {
    let t = TempDir::new("korrupt");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let conn = direkt(&paths);
    let ids = bilder(&conn, 1);
    cat.__inject_sqlite_corrupt();
    cat.set_meta(ids.clone(), sterne(3), 1);
    let mut ev = Vec::new();
    warte(&cat, &mut ev, |e| {
        matches!(e, CatalogEvent::Corrupt).then_some(())
    });
    assert!(meta_done(&cat, &mut ev, 1).is_err());
    // Danach kein Schreibversuch mehr.
    cat.set_meta(ids.clone(), sterne(4), 2);
    assert!(meta_done(&cat, &mut ev, 2).is_err());
    cat.upsert_edit(ids[0], &stand(0.3), 1, None, 3);
    cat.load_edit(ids[0], 4);
    warte(&cat, &mut ev, |e| match e {
        CatalogEvent::Edit { req: 4, .. } => Some(()),
        _ => None,
    });
    // N7 Task 10: der Fehler kommt als Antwort mit req und id.
    assert!(
        ev.iter()
            .any(|e| matches!(e, CatalogEvent::EditFailed { req: 3, id, .. } if *id == ids[0])),
        "{ev:?}"
    );
    assert!(
        !ev.iter()
            .any(|e| matches!(e, CatalogEvent::EditStored { .. }))
    );
    cat.shutdown();
    let (rating, edits): (u8, i64) = conn
        .query_row(
            "SELECT rating, (SELECT count(*) FROM edits) FROM images",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((rating, edits), (0, 0));
    // Kein „sauber beendet“ und keine Sicherung eines beschaedigten Katalogs.
    assert_eq!(meta(&paths, "clean_shutdown").as_deref(), Some("0"));
    assert_eq!(latest_backup(&paths), None);
}

/// Seite `page` (1-basiert) bis auf das erste Byte mit 0xFF ueberschreiben.
fn seite_zerstoeren(p: &std::path::Path, page: usize) {
    let mut bytes = std::fs::read(p).unwrap();
    let page_size = u32::from(u16::from_be_bytes([bytes[16], bytes[17]])) as usize;
    let page_size = if page_size == 1 { 65_536 } else { page_size };
    let start = page_size * (page - 1);
    assert!(bytes.len() >= start + page_size);
    for b in &mut bytes[start..start + page_size] {
        *b = 0xFF;
    }
    std::fs::write(p, bytes).unwrap();
}

#[test]
fn wiederherstellen_nach_corrupt() {
    let t = TempDir::new("restore");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let uuid = meta(&paths, "catalog_uuid").unwrap();
    cat.shutdown();
    let backup = latest_backup(&paths).expect("Sicherung beim Schliessen");
    let root: i64 = Connection::open(paths.catalog())
        .unwrap()
        .query_row(
            "SELECT rootpage FROM sqlite_schema WHERE name = 'catalog_meta'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    seite_zerstoeren(&paths.catalog(), root as usize);

    let cat = Catalog::open(paths.clone(), still());
    let mut rest = Vec::new();
    let err = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::OpenFailed(err) => Some(err.clone()),
        CatalogEvent::Opened(_) => panic!("beschaedigter Katalog geoeffnet"),
        _ => None,
    });
    assert_eq!(
        err,
        OpenError::Corrupt {
            backup: Some(backup.clone())
        }
    );
    // Abfragen vor dem Wiederherstellen scheitern sauber.
    cat.query(alle(), 1);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::QueryFailed { generation: 1, .. } => Some(()),
        _ => None,
    });

    cat.restore_backup(backup);
    let info = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Opened(info) => Some(info.clone()),
        CatalogEvent::OpenFailed(err) => panic!("OpenFailed: {err:?}"),
        _ => None,
    });
    assert_eq!(info.catalog_uuid, uuid);
    cat.query(alle(), 2);
    let r = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::QueryDone(r) => Some(r.clone()),
        CatalogEvent::QueryFailed { msg, .. } => panic!("QueryFailed: {msg}"),
        _ => None,
    });
    assert_eq!(r.generation, 2);
    cat.shutdown();
    let quarantaene = std::fs::read_dir(&paths.data_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
        .count();
    assert!(quarantaene >= 1);
}

/// R2-CATALOGA-9: scheitert das Wiederherstellen beim letzten Umbenennen
/// (und liegt danach keine Hauptdatei mehr da), oeffnet der Writer nicht
/// neu, sonst entstuende still ein leerer Katalog: `OpenFailed(Corrupt)`
/// mit Sicherung, kein `Opened`, keine neue `catalog.sqlite`, die
/// beschaedigte Datei liegt bytegleich in der Quarantaene.
#[test]
fn restore_scheitert_meldet_open_failed() {
    let t = TempDir::new("restore-scheitert");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    cat.shutdown();
    let backup = latest_backup(&paths).expect("Sicherung beim Schliessen");
    let root: i64 = Connection::open(paths.catalog())
        .unwrap()
        .query_row(
            "SELECT rootpage FROM sqlite_schema WHERE name = 'catalog_meta'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    seite_zerstoeren(&paths.catalog(), root as usize);
    let vorher = std::fs::read(paths.catalog()).unwrap();

    let cat = Catalog::open(paths.clone(), still());
    let mut rest = Vec::new();
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::OpenFailed(_) => Some(()),
        CatalogEvent::Opened(_) => panic!("beschaedigter Katalog geoeffnet"),
        _ => None,
    });
    cat.__fail_restore_final();
    cat.restore_backup(backup);
    let err = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::OpenFailed(err) => Some(err.clone()),
        CatalogEvent::Opened(info) => panic!("neu geoeffnet: {info:?}"),
        _ => None,
    });
    assert!(
        matches!(&err, OpenError::Corrupt { backup: Some(_) }),
        "{err:?}"
    );
    // Kein spaetes `Opened`.
    let ende = Instant::now() + Duration::from_millis(500);
    while Instant::now() < ende {
        for e in cat.poll() {
            assert!(!matches!(e, CatalogEvent::Opened(_)), "spaetes Opened");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    cat.shutdown();
    assert!(!paths.catalog().exists(), "still neuer Katalog angelegt");
    let quarantaene: Vec<Vec<u8>> = std::fs::read_dir(&paths.data_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("catalog.sqlite.corrupt-") && !n.ends_with("-wal") && !n.ends_with("-shm")
        })
        .map(|e| std::fs::read(e.path()).unwrap())
        .collect();
    assert!(quarantaene.contains(&vorher), "Quarantaene fehlt");
}

#[test]
fn bilder_entfernen_und_ordnerbaum() {
    let t = TempDir::new("entfernen");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let conn = direkt(&paths);
    let ids = bilder(&conn, 3);
    conn.execute_batch(
        "INSERT INTO folders (volume_id, rel_path, parent_id) VALUES (1, '2026/a', 1);
         INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time, imported_at)
           VALUES (2, 'x.jpg', x'00', 1, 0, 0, 0), (2, 'y.jpg', x'01', 1, 0, 0, 0);",
    )
    .unwrap();
    let mut ev = Vec::new();
    // Unbekannte ID und Doppelte stoeren nicht.
    cat.remove_images(vec![ids[1], ImageId(9_999), ids[1]], 4);
    assert_eq!(meta_done(&cat, &mut ev, 4), Ok(()));
    // Der Baum nach dem Entfernen ist der erste hinter `ImagesRemoved`; ein
    // frueherer (nach der Volume-Abfrage) kann noch in `ev` liegen.
    let mut weg = None;
    let mut baum = None;
    let ende = Instant::now() + common::WARTEN;
    let mut neu = std::mem::take(&mut ev);
    while baum.is_none() {
        for e in neu.drain(..) {
            match e {
                CatalogEvent::ImagesRemoved(v) if weg.is_none() => weg = Some(v),
                CatalogEvent::Folders(f) if weg.is_some() && baum.is_none() && !f.is_empty() => {
                    baum = Some(f);
                }
                _ => {}
            }
        }
        assert!(Instant::now() < ende, "Baum kam nicht");
        std::thread::sleep(Duration::from_millis(2));
        neu = cat.poll();
    }
    assert_eq!(weg, Some(vec![ids[1]]));
    let baum = baum.unwrap();
    let zaehler: Vec<(&str, &str, usize, Option<FolderId>)> = baum
        .iter()
        .map(|f| {
            (
                f.rel_path.as_str(),
                f.name.as_str(),
                f.count_recursive,
                f.parent,
            )
        })
        .collect();
    assert_eq!(
        zaehler,
        vec![
            ("2026", "2026", 4, None),
            ("2026/a", "a", 2, Some(FolderId(1)))
        ]
    );
    assert_eq!(baum[1].abs_path, std::path::Path::new("/fotos/2026/a"));
    assert!(baum[0].is_root && !baum[1].is_root);
    let n: i64 = conn
        .query_row("SELECT count(*) FROM images", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 4);
    cat.shutdown();
}
