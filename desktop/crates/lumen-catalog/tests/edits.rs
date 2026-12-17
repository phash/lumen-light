//! Bearbeitungen im Katalog: Revision, Edit-Hash, Laden (Plan N6 Task 4,
//! A13, A71).

mod common;

use common::{TempDir, bilder, direkt, oeffnen, stand, warte};
use lumen_catalog::edit_hash::edit_hash;
use lumen_catalog::events::{CatalogEvent, StoredSidecar};
use lumen_catalog::{Catalog, ImageId};
use lumen_core::edit_state::ImageEditState;
use sha2::{Digest, Sha256};

/// (revision, edit_hash) aus `EditStored`.
fn gespeichert(cat: &Catalog, rest: &mut Vec<CatalogEvent>, req: u64) -> (i64, [u8; 32]) {
    warte(cat, rest, |e| match e {
        CatalogEvent::EditStored {
            req: r,
            revision,
            edit_hash,
            ..
        } if *r == req => Some((*revision, *edit_hash)),
        CatalogEvent::Error(msg) => panic!("Fehler: {msg}"),
        _ => None,
    })
}

fn geladen(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    req: u64,
) -> (ImageId, Option<ImageEditState>, i64) {
    warte(cat, rest, |e| match e {
        CatalogEvent::Edit {
            req: r,
            id,
            state,
            revision,
            ..
        } if *r == req => Some((*id, state.as_deref().cloned(), *revision)),
        _ => None,
    })
}

/// Gemerkte Begleitdatei-Signatur aus `Edit`.
fn geladen_signatur(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    req: u64,
) -> Option<StoredSidecar> {
    warte(cat, rest, |e| match e {
        CatalogEvent::Edit {
            req: r, sidecar, ..
        } if *r == req => Some(sidecar.clone()),
        _ => None,
    })
}

#[test]
fn erste_zeile_revision_1() {
    let t = TempDir::new("rev1");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 1);
    cat.upsert_edit(ids[0], &stand(0.5), 1_000, None, 1);
    let (rev, hash) = gespeichert(&cat, &mut ev, 1);
    assert_eq!(rev, 1);
    let (db_rev, db_hash, at, prov): (i64, Vec<u8>, i64, i64) = conn
        .query_row(
            "SELECT revision, edit_hash, updated_at, provisional FROM edits WHERE image_id = ?1",
            [ids[0].0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (db_rev, db_hash.as_slice(), at, prov),
        (1, &hash[..], 1_000, 0)
    );
    cat.shutdown();
}

#[test]
fn revision_zaehlt_hoch() {
    let t = TempDir::new("rev-hoch");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 2);
    // provisional = 1 (wie aus einer .lumen) wird beim Speichern 0.
    for (i, e) in [0.1, 0.2, 0.3].into_iter().enumerate() {
        cat.upsert_edit(
            ids[0],
            &stand(e),
            1_000 + i as i64,
            (i > 0).then_some(i as i64),
            i as u64,
        );
        assert_eq!(gespeichert(&cat, &mut ev, i as u64).0, i as i64 + 1);
        conn.execute("UPDATE edits SET provisional = 1", [])
            .unwrap();
    }
    cat.upsert_edit(ids[0], &stand(0.4), 2_000, Some(3), 9);
    assert_eq!(gespeichert(&cat, &mut ev, 9).0, 4);
    let (at, prov): (i64, i64) = conn
        .query_row(
            "SELECT updated_at, provisional FROM edits WHERE image_id = ?1",
            [ids[0].0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((at, prov), (2_000, 0));
    // Das andere Bild faengt bei 1 an.
    cat.upsert_edit(ids[1], &stand(0.4), 2_000, None, 10);
    assert_eq!(gespeichert(&cat, &mut ev, 10).0, 1);
    cat.shutdown();
}

#[test]
fn edit_hash_stabil() {
    let a = stand(0.25);
    let b = stand(0.25);
    assert_eq!(edit_hash(&a), edit_hash(&b));
    assert_eq!(edit_hash(&a), edit_hash(&a.clone()));
    // Definition A13: SHA-256 ueber das kompakte JSON des normalisierten
    // Stands, Feldreihenfolge der Structs.
    let json = serde_json::to_vec(&a.clone().normalized()).unwrap();
    assert!(
        json.starts_with(b"{\"adjustments\":{"),
        "{}",
        String::from_utf8_lossy(&json)
    );
    assert!(!json.windows(2).any(|w| w == b": " || w == b", "));
    let erwartet: [u8; 32] = Sha256::digest(&json).into();
    assert_eq!(edit_hash(&a), erwartet);
    // Normalisierung: fehlender Crop = Standard-Crop.
    let mut c = stand(0.25);
    c.crop = a.clone().normalized().crop;
    assert_eq!(edit_hash(&a), edit_hash(&c));
}

#[test]
fn edit_hash_aendert_sich() {
    let a = stand(0.25);
    let b = stand(0.26);
    assert_ne!(edit_hash(&a), edit_hash(&b));
    let mut c = stand(0.25);
    c.manual_lens_override = true;
    assert_ne!(edit_hash(&a), edit_hash(&c));
}

#[test]
fn keine_zeile_beim_oeffnen() {
    let t = TempDir::new("keine-zeile");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 3);
    cat.load_edit(ids[1], 1);
    let (_, state, rev) = geladen(&cat, &mut ev, 1);
    assert_eq!((state, rev), (None, 0));
    cat.shutdown();
    let conn = direkt(&paths);
    let n: i64 = conn
        .query_row("SELECT count(*) FROM edits", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn bearbeitung_laden() {
    let t = TempDir::new("laden");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 1);
    cat.load_edit(ids[0], 1);
    assert_eq!(geladen(&cat, &mut ev, 1), (ids[0], None, 0));

    let s = stand(-0.7);
    // Direkt hintereinander: das Laden sieht das Speichern (gleicher Kanal).
    cat.upsert_edit(ids[0], &s, 5, None, 2);
    cat.load_edit(ids[0], 3);
    let (id, state, rev) = geladen(&cat, &mut ev, 3);
    assert_eq!((id, state, rev), (ids[0], Some(s), 1));
    cat.shutdown();
}

/// Review Task 16: `Edit` traegt die gemerkte Signatur der Begleitdatei
/// (`edits.sidecar_*`), damit der Editor beim Oeffnen Fremdaenderungen
/// erkennt (Spec „Oeffnen im Editor … mit obiger Signaturpruefung“).
#[test]
fn bearbeitung_laden_mit_signatur() {
    let t = TempDir::new("laden-sig");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 1);
    cat.upsert_edit(ids[0], &stand(0.4), 5, None, 1);
    cat.load_edit(ids[0], 2);
    assert_eq!(
        geladen_signatur(&cat, &mut ev, 2),
        None,
        "noch nie geschrieben"
    );
    // Vielfaches von 100 ns: `SystemTime` unter Windows hat 100-ns-Schritte
    // (Task 22, sonst kommt 1_500_000_100 zurueck).
    let mtime = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(1_500_000_300);
    let sig = lumen_sidecar::DiskState {
        len: 42,
        mtime: Some(mtime),
        sha256: [7; 32],
    };
    let v = lumen_catalog::EditVersion::of(1, &stand(0.4));
    cat.sidecar_written(ids[0], v, sig, "2026-12-06T10:00:00.000Z".to_owned());
    cat.load_edit(ids[0], 3);
    assert_eq!(
        geladen_signatur(&cat, &mut ev, 3),
        Some(StoredSidecar {
            saved_at: Some("2026-12-06T10:00:00.000Z".to_owned()),
            len: 42,
            mtime_ns: Some(1_500_000_300),
            sha256: [7; 32],
        })
    );
    cat.shutdown();
}

/// Lupe (N7 Task 4, Ruling Preflight C-B1): `read_edit` laeuft auf
/// `lumen-catalog-read` und liefert die Zeile samt Revision, Hash und
/// `provisional` bzw. `None` ohne Zeile; der Kern `edits::load` liest
/// dasselbe direkt.
#[test]
fn read_edit_liefert_zeile_oder_none() {
    use lumen_catalog::edits::{self, EditRow};
    let t = TempDir::new("read-edit");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 2);
    cat.upsert_edit(ids[0], &stand(0.5), 1_000, None, 1);
    cat.upsert_edit(ids[0], &stand(0.75), 1_001, Some(1), 2);
    let (rev, hash) = gespeichert(&cat, &mut ev, 2);
    assert_eq!(rev, 2);
    conn.execute("UPDATE edits SET provisional = 1", [])
        .unwrap();

    let lesen = |rest: &mut Vec<CatalogEvent>, req: u64| -> (ImageId, Option<EditRow>) {
        warte(&cat, rest, |e| match e {
            CatalogEvent::EditRead { req: r, id, row } if *r == req => {
                Some((*id, row.as_deref().cloned()))
            }
            _ => None,
        })
    };
    cat.read_edit(ids[0], 7);
    let (id, row) = lesen(&mut ev, 7);
    assert_eq!(id, ids[0]);
    let erwartet = EditRow {
        state: stand(0.75),
        revision: 2,
        edit_hash: hash,
        provisional: true,
    };
    assert_eq!(row.as_ref(), Some(&erwartet));

    cat.read_edit(ids[1], 8);
    assert_eq!(lesen(&mut ev, 8), (ids[1], None));

    // Kern direkt auf der Verbindung.
    assert_eq!(edits::load(&conn, ids[0]).unwrap(), Some(erwartet));
    assert_eq!(edits::load(&conn, ids[1]).unwrap(), None);
    assert_eq!(edits::load(&conn, ImageId(9_999)).unwrap(), None);
    cat.shutdown();
}

// ------------------------------------------- Edit-Revisionen (N7 Task 10)

/// (state, revision, edit_hash, updated_at, provisional) der Zeile.
fn zeile(
    conn: &rusqlite::Connection,
    id: ImageId,
) -> Option<(ImageEditState, i64, Vec<u8>, i64, i64)> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT state_json, revision, edit_hash, updated_at, provisional FROM edits
         WHERE image_id = ?1",
        [id.0],
        |r| {
            let json: String = r.get(0)?;
            Ok((
                serde_json::from_str(&json).unwrap(),
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
            ))
        },
    )
    .optional()
    .unwrap()
}

fn katalog_mit_bildern(name: &str, n: usize) -> (TempDir, rusqlite::Connection, Vec<ImageId>) {
    let t = TempDir::new(name);
    let paths = t.paths();
    let (conn, _) = lumen_catalog::db::open_db(&paths, 1).unwrap();
    let ids = bilder(&conn, n);
    (t, conn, ids)
}

fn upsert(
    conn: &rusqlite::Connection,
    id: ImageId,
    s: &ImageEditState,
    at: i64,
    expected: Option<i64>,
) -> Result<i64, EditConflict> {
    let tx = conn.unchecked_transaction().unwrap();
    let r = edits::upsert(&tx, id, s, at, expected).unwrap();
    tx.commit().unwrap();
    r
}

use lumen_catalog::edits::{self, EditConflict};

#[test]
fn upsert_revision_passt() {
    let (_t, conn, ids) = katalog_mit_bildern("up-passt", 1);
    assert_eq!(upsert(&conn, ids[0], &stand(0.1), 10, None), Ok(1));
    conn.execute("UPDATE edits SET provisional = 1", [])
        .unwrap();
    assert_eq!(upsert(&conn, ids[0], &stand(0.2), 20, Some(1)), Ok(2));
    let (s, rev, hash, at, prov) = zeile(&conn, ids[0]).unwrap();
    assert_eq!((s, rev, at, prov), (stand(0.2), 2, 20, 0));
    assert_eq!(hash, edit_hash(&stand(0.2)).to_vec());
    assert_eq!(upsert(&conn, ids[0], &stand(0.3), 30, Some(2)), Ok(3));
}

/// Abschluss-Review R2 catalog 1: die App meldet `sidecar_written` mit
/// `EditVersion::of(revision, &geschriebener Stand)`; das muss genau die
/// Version sein, die der Katalog fuer diesen Stand speichert (sonst wuerde
/// nie gestempelt). `version` ohne Zeile = `None`.
#[test]
fn version_wie_app_sie_meldet() {
    let (_t, conn, ids) = katalog_mit_bildern("up-version", 1);
    assert_eq!(edits::version(&conn, ids[0]).unwrap(), None);
    let mut s = stand(0.1);
    s.adjustments.contrast = 0.1 + 0.2;
    assert_eq!(upsert(&conn, ids[0], &s, 10, None), Ok(1));
    assert_eq!(
        edits::version(&conn, ids[0]).unwrap(),
        Some(lumen_catalog::EditVersion::of(1, &s))
    );
}

#[test]
fn upsert_revision_veraltet_konflikt() {
    let (_t, conn, ids) = katalog_mit_bildern("up-alt", 1);
    upsert(&conn, ids[0], &stand(0.1), 10, None).unwrap();
    upsert(&conn, ids[0], &stand(0.2), 20, Some(1)).unwrap();
    let vorher = zeile(&conn, ids[0]);
    assert_eq!(
        upsert(&conn, ids[0], &stand(0.9), 30, Some(1)),
        Err(EditConflict {
            current_revision: 2
        })
    );
    assert_eq!(zeile(&conn, ids[0]), vorher, "nichts geschrieben");
    assert_eq!(
        upsert(&conn, ids[0], &stand(0.9), 30, Some(3)),
        Err(EditConflict {
            current_revision: 2
        })
    );
    assert_eq!(zeile(&conn, ids[0]), vorher);
}

#[test]
fn upsert_none_zeile_fehlt_insert_1() {
    let (_t, conn, ids) = katalog_mit_bildern("up-neu", 2);
    assert_eq!(upsert(&conn, ids[1], &stand(0.4), 40, None), Ok(1));
    let (s, rev, _, at, prov) = zeile(&conn, ids[1]).unwrap();
    assert_eq!((s, rev, at, prov), (stand(0.4), 1, 40, 0));
    assert_eq!(zeile(&conn, ids[0]), None);
    // Erwartete Revision ohne Zeile: Konflikt mit 0.
    assert_eq!(
        upsert(&conn, ids[0], &stand(0.4), 40, Some(1)),
        Err(EditConflict {
            current_revision: 0
        })
    );
    assert_eq!(zeile(&conn, ids[0]), None);
}

#[test]
fn upsert_none_zeile_existiert_konflikt() {
    let (_t, conn, ids) = katalog_mit_bildern("up-da", 1);
    upsert(&conn, ids[0], &stand(0.1), 10, None).unwrap();
    upsert(&conn, ids[0], &stand(0.2), 20, Some(1)).unwrap();
    let vorher = zeile(&conn, ids[0]);
    assert_eq!(
        upsert(&conn, ids[0], &stand(0.5), 50, None),
        Err(EditConflict {
            current_revision: 2
        })
    );
    assert_eq!(zeile(&conn, ids[0]), vorher);
}

#[test]
fn replace_unchecked_zaehlt_hoch() {
    let (_t, conn, ids) = katalog_mit_bildern("up-unchecked", 1);
    let tx = conn.unchecked_transaction().unwrap();
    assert_eq!(
        edits::replace_unchecked(&tx, ids[0], &stand(0.1), 10).unwrap(),
        1
    );
    tx.execute("UPDATE edits SET provisional = 1", []).unwrap();
    assert_eq!(
        edits::replace_unchecked(&tx, ids[0], &stand(0.2), 20).unwrap(),
        2
    );
    assert_eq!(
        edits::replace_unchecked(&tx, ids[0], &stand(0.3), 30).unwrap(),
        3
    );
    tx.commit().unwrap();
    let (s, rev, hash, at, prov) = zeile(&conn, ids[0]).unwrap();
    assert_eq!((s, rev, at, prov), (stand(0.3), 3, 30, 0));
    assert_eq!(hash, edit_hash(&stand(0.3)).to_vec());
}

/// Ueber den Writer: veraltete Revision → `EditConflict`, kein
/// `EditStored`, kein `ImagesChanged`.
#[test]
fn upsert_konflikt_ereignis() {
    let t = TempDir::new("up-ereignis");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 1);
    cat.upsert_edit(ids[0], &stand(0.1), 1, None, 1);
    assert_eq!(gespeichert(&cat, &mut ev, 1).0, 1);
    cat.upsert_edit(ids[0], &stand(0.2), 2, None, 2);
    let k = warte(&cat, &mut ev, |e| match e {
        CatalogEvent::EditConflict {
            req: 2,
            id,
            current_revision,
        } => Some((*id, *current_revision)),
        CatalogEvent::EditStored { req: 2, .. } => panic!("trotz Konflikt gespeichert"),
        _ => None,
    });
    assert_eq!(k, (ids[0], 1));
    cat.upsert_edit(ids[0], &stand(0.3), 3, Some(1), 3);
    assert_eq!(gespeichert(&cat, &mut ev, 3).0, 2);
    cat.shutdown();
    assert_eq!(zeile(&direkt(&paths), ids[0]).unwrap().0, stand(0.3));
}

/// Abschluss-Review Nachlauf app-data 1 (ABA der Revision): nach einer
/// geloeschten Zeile (Rueckgaengig auf „kein Edit“, verworfener vorlaeufiger
/// Stand) beginnt eine neue Zeile hinter der letzten Revision, nie wieder
/// bei Revision 1. Sonst hielte eine ruhende Editor-Sitzung mit Revision 1
/// den neuen Stand fuer ihren alten und ueberschriebe ihn mit
/// `expected = Some(1)`.
#[test]
fn neue_zeile_nach_loeschen_setzt_revision_fort() {
    let (_t, conn, ids) = katalog_mit_bildern("up-aba", 2);
    assert_eq!(upsert(&conn, ids[0], &stand(0.1), 10, None), Ok(1));
    assert_eq!(upsert(&conn, ids[0], &stand(0.2), 20, Some(1)), Ok(2));
    conn.execute("DELETE FROM edits WHERE image_id = ?1", [ids[0].0])
        .unwrap();
    assert_eq!(zeile(&conn, ids[0]), None);
    // Ohne Zeile gilt weiter 0 als erwartete Revision.
    assert_eq!(upsert(&conn, ids[0], &stand(0.3), 30, None), Ok(3));
    assert_eq!(
        upsert(&conn, ids[0], &stand(0.4), 40, Some(1)),
        Err(EditConflict {
            current_revision: 3
        }),
        "alte Revision der geloeschten Zeile passt nie"
    );
    // Auch `replace_unchecked` setzt fort.
    conn.execute("DELETE FROM edits WHERE image_id = ?1", [ids[0].0])
        .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    assert_eq!(
        edits::replace_unchecked(&tx, ids[0], &stand(0.5), 50).unwrap(),
        4
    );
    tx.commit().unwrap();
    assert_eq!(zeile(&conn, ids[0]).unwrap().1, 4);
    // Andere Bilder beginnen weiter bei 1.
    assert_eq!(upsert(&conn, ids[1], &stand(0.1), 10, None), Ok(1));
}

/// Nachlauf app-data 1: ein Katalog von einem frueheren Stand dieses
/// Branches (Schema 2 ohne `edit_revision_floor`) speichert weiter (neue
/// Zeile wie bisher bei 1) statt an der fehlenden Tabelle zu scheitern.
#[test]
fn alter_schema_2_stand_ohne_untergrenze_speichert() {
    let (_t, conn, ids) = katalog_mit_bildern("up-alt-schema", 1);
    conn.execute_batch("DROP TRIGGER edits_keep_revision; DROP TABLE edit_revision_floor;")
        .unwrap();
    assert_eq!(upsert(&conn, ids[0], &stand(0.1), 10, None), Ok(1));
    conn.execute("DELETE FROM edits WHERE image_id = ?1", [ids[0].0])
        .unwrap();
    assert_eq!(upsert(&conn, ids[0], &stand(0.2), 20, None), Ok(1));
    let tx = conn.unchecked_transaction().unwrap();
    assert_eq!(
        edits::replace_unchecked(&tx, ids[0], &stand(0.3), 30).unwrap(),
        2
    );
    tx.commit().unwrap();
}
