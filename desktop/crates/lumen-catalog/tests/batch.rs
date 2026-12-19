//! Batch-Apply und Rueckgaengig der letzten Anwendung (Plan N7 Task 11,
//! Spec „Batch-Apply“, „lumen-catalog im Detail“, Rulings 8, 10, 16, 18, 19).
//!
//! Kernfunktionen (`lumen_catalog::batch`) direkt auf einer Transaktion,
//! Ablauf ueber den Writer mit `Catalog`. Contract gegen den frueheren Server-Weg
//! ueber die eingefrorenen Vektoren `fixtures/batch_vectors.json` (erzeugt von
//! `backend/tests/test_batch_vectors.py`; Endpoint und Test sind seit N9 entfernt).

#[path = "../../lumen-sidecar/tests/common/mod.rs"]
mod beispiel;
mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::*;
use lumen_catalog::batch::{
    __apply_batch_with, BatchDbError, BatchOutcome, BatchUndoInfo, UndoError, UndoOutcome,
    apply_batch, batch_undo_status, undo_batch,
};
use lumen_catalog::edit_hash::edit_hash;
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::presets::{self, PresetId, PresetOrigin};
use lumen_catalog::{Catalog, CatalogPaths, EditVersion, ImageId, edits};
use lumen_core::edit_state::ImageEditState;
use lumen_core::presets::PresetBody;
use lumen_core::profile_groups::{GroupKey, GroupSet, default_enabled_groups};
use lumen_sidecar::{DiskState, Fingerprint, SidecarFile, beside_path};
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::Value;
use sha2::{Digest, Sha256};

// ------------------------------------------------------------ Helfer

const VEKTOREN: &str = include_str!("fixtures/batch_vectors.json");

/// Katalog-Datei (Schema 002) ohne Threads, mit `n` Bildern `DSC_<i>.NEF`
/// (Format NULL = nicht RAW).
fn db(t: &TempDir, n: usize) -> (Connection, Vec<ImageId>) {
    let paths = t.paths();
    let (conn, _) = lumen_catalog::db::open_db(&paths, 0).unwrap();
    let ids = bilder(&conn, n);
    (conn, ids)
}

fn preset_body(json: Value) -> PresetBody {
    serde_json::from_value(json).unwrap()
}

/// Preset mit Belichtung/Kontrast (ohne PV).
fn look() -> PresetBody {
    preset_body(serde_json::json!({
        "adjustments": { "exposure": 0.5, "contrast": 0.2 }
    }))
}

fn preset(conn: &Connection, name: &str, body: &PresetBody) -> PresetId {
    presets::create(conn, name, body, PresetOrigin::Own, 1).unwrap()
}

fn tx(conn: &mut Connection) -> rusqlite::Transaction<'_> {
    conn.transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap()
}

/// Batch in eigener Transaktion (Commit nur bei Erfolg).
fn anwenden(
    conn: &mut Connection,
    ids: &[ImageId],
    p: PresetId,
    groups: &GroupSet,
    now: i64,
) -> Result<BatchOutcome, BatchDbError> {
    let t = tx(conn);
    let r = apply_batch(&t, ids, p, groups, now);
    if r.is_ok() {
        t.commit().unwrap();
    }
    r
}

fn rueckgaengig(conn: &mut Connection, now: i64) -> Result<UndoOutcome, UndoError> {
    let t = tx(conn);
    let r = undo_batch(&t, now);
    if r.is_ok() {
        t.commit().unwrap();
    }
    r
}

fn status(conn: &mut Connection) -> Option<BatchUndoInfo> {
    let t = tx(conn);
    let r = batch_undo_status(&t).unwrap();
    t.commit().unwrap();
    r
}

/// (Stand, Revision, edit_hash, provisional) der Zeile.
fn zeile(conn: &Connection, id: ImageId) -> Option<(ImageEditState, i64, Vec<u8>, i64)> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT state_json, revision, edit_hash, provisional FROM edits WHERE image_id = ?1",
        [id.0],
        |r| {
            let j: String = r.get(0)?;
            Ok((
                serde_json::from_str(&j).unwrap(),
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
            ))
        },
    )
    .optional()
    .unwrap()
}

/// Version (Revision + `edit_hash`) der Zeile, wie sie die App beim
/// Schreiben meldet.
fn version(paths: &CatalogPaths, id: ImageId) -> EditVersion {
    edits::version(&direkt(paths), id).unwrap().unwrap()
}

fn zahl(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Edit mit Revision `rev` direkt anlegen.
fn edit_mit_revision(conn: &Connection, id: ImageId, state: &ImageEditState, rev: i64, prov: i64) {
    conn.execute(
        "INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at, provisional)
         VALUES (?1, ?2, ?3, ?4, 0, ?5)",
        params![
            id.0,
            serde_json::to_string(state).unwrap(),
            &edit_hash(state)[..],
            rev,
            prov
        ],
    )
    .unwrap();
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn begleit(photo: &Path, exposure: f64, saved_at: &str) -> SidecarFile {
    let inhalt = std::fs::read(photo).unwrap();
    let mut f = beispiel::beispiel();
    f.image.file_name = photo.file_name().unwrap().to_string_lossy().into_owned();
    f.image.size = inhalt.len() as u64;
    f.image.fingerprint = Fingerprint(sha(&inhalt));
    f.saved_at = saved_at.to_owned();
    f.edit_state.adjustments.exposure = exposure;
    f
}

fn schreib_begleit(photo: &Path, f: &SidecarFile) -> Vec<u8> {
    let bytes = lumen_sidecar::to_bytes(f);
    std::fs::write(beside_path(photo), &bytes).unwrap();
    bytes
}

fn id_von(paths: &CatalogPaths, name: &str) -> ImageId {
    ImageId(
        direkt(paths)
            .query_row("SELECT id FROM images WHERE file_name = ?1", [name], |r| {
                r.get(0)
            })
            .unwrap(),
    )
}

fn import(cat: &Catalog, rest: &mut Vec<CatalogEvent>, root: &Path) {
    let job = cat.import_folder(root.to_path_buf());
    let (_, s) = job_ende(cat, rest, job);
    assert!(!s.cancelled, "{s:?}");
}

/// Katalog mit Ordner `fotos` (Dateien `names`, echte JPEGs) importiert.
fn katalog_mit(t: &TempDir, names: &[&str]) -> (Catalog, Vec<CatalogEvent>, Vec<ImageId>) {
    let root = t.0.join("fotos");
    for n in names {
        datei(&root.join(n), &jpeg());
    }
    let (cat, _fake, mut rest) = katalog(t, Vec::new());
    import(&cat, &mut rest, &root);
    let ids = names.iter().map(|n| id_von(&t.paths(), n)).collect();
    (cat, rest, ids)
}

/// Preset ueber eine zweite Verbindung anlegen.
fn preset_direkt(paths: &CatalogPaths, name: &str, body: &PresetBody) -> PresetId {
    preset(&direkt(paths), name, body)
}

fn batch_async(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    ids: Vec<ImageId>,
    p: PresetId,
    req: u64,
) -> BatchOutcome {
    cat.apply_batch(ids, p, default_enabled_groups(), req);
    warte(cat, rest, |e| match e {
        CatalogEvent::BatchApplied { req: r, outcome } if *r == req => Some(outcome.clone()),
        CatalogEvent::BatchFailed { req: r, err } if *r == req => panic!("BatchFailed: {err:?}"),
        _ => None,
    })
}

fn status_async(cat: &Catalog, rest: &mut Vec<CatalogEvent>, req: u64) -> Option<BatchUndoInfo> {
    cat.batch_undo_status(req);
    warte(cat, rest, |e| match e {
        CatalogEvent::BatchUndoStatus { req: r, info } if *r == req => Some(info.clone()),
        _ => None,
    })
}

fn undo_async(cat: &Catalog, rest: &mut Vec<CatalogEvent>, req: u64) -> Result<usize, UndoError> {
    cat.undo_batch(req);
    warte(cat, rest, |e| match e {
        CatalogEvent::BatchUndone { req: r, n } if *r == req => Some(Ok(*n)),
        CatalogEvent::BatchUndoFailed { req: r, err } if *r == req => Some(Err(err.clone())),
        _ => None,
    })
}

fn platte(n: u8) -> DiskState {
    DiskState {
        len: 100 + u64::from(n),
        mtime: None,
        sha256: [n; 32],
    }
}

fn undo_zeilen(paths: &CatalogPaths) -> (i64, i64) {
    (
        wert(paths, "SELECT count(*) FROM batch_undo"),
        wert(paths, "SELECT count(*) FROM batch_undo_items"),
    )
}

// ------------------------------------------------------------ Contract

/// Eingefrorene Server-Vektoren (frueher `test_batch_vectors.py`, genau 12 Faelle):
/// `apply_batch` liefert fuer JPEG und RAW ohne Profiltreffer denselben Stand wie
/// der seit N9 entfernte Endpoint `POST /presets/{id}/apply`. Ohne Basis laufen zwei Bilder in einem Aufruf.
#[test]
fn contract_wie_server() {
    let daten: Value = serde_json::from_str(VEKTOREN).unwrap();
    let faelle = daten["cases"].as_array().unwrap();
    assert_eq!(faelle.len(), 12, "genau 12 Vektoren");
    let t = TempDir::new("batch-contract");
    let (mut conn, ids) = db(&t, 2 * faelle.len());
    let mut geprueft = 0;
    for (n, fall) in faelle.iter().enumerate() {
        let name = fall["name"].as_str().unwrap();
        let body = preset_body(fall["preset"].clone());
        let p = preset(&conn, &format!("Vektor {n}"), &body);
        let groups: GroupSet = fall["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| GroupKey::from_wire(g.as_str().unwrap()).unwrap())
            .collect();
        let (jpg, raw) = (ids[2 * n], ids[2 * n + 1]);
        conn.execute("UPDATE images SET format = 'jpeg' WHERE id = ?1", [jpg.0])
            .unwrap();
        conn.execute(
            "UPDATE images SET format = 'raw:nef', make = 'Lumen', model = 'Testkamera',
               focal_len = 35 WHERE id = ?1",
            [raw.0],
        )
        .unwrap();
        if !fall["base"].is_null() {
            let base: ImageEditState = serde_json::from_value(fall["base"].clone()).unwrap();
            for id in [jpg, raw] {
                edits::replace_unchecked(&conn, id, &base, 5).unwrap();
            }
        }
        let erwartet: ImageEditState = serde_json::from_value(fall["expected"].clone()).unwrap();
        let out = anwenden(&mut conn, &[jpg, raw], p, &groups, 10)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(out.applied, 2, "{name}");
        for id in [jpg, raw] {
            let (state, ..) = zeile(&conn, id).unwrap();
            assert_eq!(state, erwartet, "{name} (Bild {})", id.0);
        }
        geprueft += 1;
    }
    assert_eq!(geprueft, 12);
}

// ------------------------------------------------------------ apply_batch

/// Geloeschtes, beschaedigtes und Preset aus neuerer Version →
/// `PresetUnavailable`, nichts geschrieben.
#[test]
fn preset_weg_oder_beschaedigt() {
    let t = TempDir::new("batch-preset-weg");
    let (mut conn, ids) = db(&t, 2);
    let weg = preset(&conn, "Weg", &look());
    presets::delete(&conn, weg, 2).unwrap();
    let kaputt = preset(&conn, "Kaputt", &look());
    conn.execute(
        "UPDATE presets SET body = '{nicht json' WHERE id = ?1",
        [kaputt.0],
    )
    .unwrap();
    let neuer = preset(&conn, "Neuer", &look());
    conn.execute(
        "UPDATE presets SET body_version = 2 WHERE id = ?1",
        [neuer.0],
    )
    .unwrap();
    for p in [weg, kaputt, neuer] {
        let e = anwenden(&mut conn, &ids, p, &default_enabled_groups(), 5).unwrap_err();
        assert_eq!(e, BatchDbError::PresetUnavailable);
        assert_eq!(
            e.text(),
            "Das Preset gibt es nicht mehr oder es ist beschädigt."
        );
    }
    assert_eq!(zahl(&conn, "SELECT count(*) FROM edits"), 0);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM pending_writes"), 0);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo"), 0);
    let gut = preset(&conn, "Gut", &look());
    let e = anwenden(&mut conn, &ids, gut, &GroupSet::new(), 5).unwrap_err();
    assert_eq!(e, BatchDbError::NoGroups);
}

/// RAW mit Profiltreffer ohne Edit: Basis traegt die Objektivprofil-
/// Automatik (Abweichung vom Server, Spec-Autor 8); Gruppe `lens` aus →
/// Profil bleibt. JPEG derselben Kamera bekommt keins.
#[test]
fn raw_mit_profil_objektivautomatik() {
    let t = TempDir::new("batch-raw-profil");
    let (mut conn, ids) = db(&t, 2);
    conn.execute(
        "UPDATE images SET format = 'raw:nef', make = 'Nikon', model = 'NIKON D7100',
           focal_len = 18 WHERE id = ?1",
        [ids[0].0],
    )
    .unwrap();
    conn.execute(
        "UPDATE images SET format = 'jpeg', make = 'Nikon', model = 'NIKON D7100',
           focal_len = 18 WHERE id = ?1",
        [ids[1].0],
    )
    .unwrap();
    let p = preset(&conn, "Look", &look());
    anwenden(&mut conn, &ids, p, &default_enabled_groups(), 5).unwrap();
    let (raw, ..) = zeile(&conn, ids[0]).unwrap();
    let (auto, profil) =
        lumen_core::lens_profile::auto_lens(Some("Nikon"), Some("NIKON D7100"), Some(18.0))
            .unwrap();
    assert_eq!(raw.lens_profile_id.as_deref(), Some(profil));
    assert_eq!(raw.lens_correction, Some(auto));
    assert!(!raw.manual_lens_override);
    assert_eq!(raw.adjustments.exposure, 0.5);
    let (jpg, ..) = zeile(&conn, ids[1]).unwrap();
    assert_eq!(jpg.lens_profile_id, None);
    assert_eq!(jpg.lens_correction, None);
}

/// Bild 500 von 1000 ergibt einen ungueltigen Stand → nichts geschrieben,
/// keine `pending_writes`, kein Rueckgaengig-Datensatz; Text mit Dateiname.
#[test]
fn alles_oder_nichts_bei_500_von_1000() {
    let t = TempDir::new("batch-500");
    let (mut conn, ids) = db(&t, 1000);
    let mut kaputt = stand(0.1);
    kaputt.straighten_angle = 5.0;
    edit_mit_revision(&conn, ids[499], &kaputt, 3, 0);
    let p = preset(&conn, "Look", &look());
    let e = anwenden(&mut conn, &ids, p, &default_enabled_groups(), 5).unwrap_err();
    match &e {
        BatchDbError::Invalid { id, file_name, .. } => {
            assert_eq!(*id, ids[499]);
            assert_eq!(file_name, "DSC_00499.NEF");
        }
        other => panic!("{other:?}"),
    }
    assert!(
        e.text()
            .starts_with("Preset-Daten ungültig für Bild DSC_00499.NEF: "),
        "{}",
        e.text()
    );
    assert_eq!(zahl(&conn, "SELECT count(*) FROM edits"), 1);
    assert_eq!(zeile(&conn, ids[499]).unwrap().1, 3);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM pending_writes"), 0);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo"), 0);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo_items"), 0);
}

/// Neue Zeile Revision 1, vorhandene + 1; `edit_hash` = A13; `provisional`
/// 0; `updated_at` = jetzt; Doppelte zaehlen einmal.
#[test]
fn revision_und_hash() {
    let t = TempDir::new("batch-rev");
    let (mut conn, ids) = db(&t, 2);
    edit_mit_revision(&conn, ids[1], &stand(0.3), 3, 1);
    let p = preset(&conn, "Look", &look());
    let out = anwenden(
        &mut conn,
        &[ids[0], ids[1], ids[0]],
        p,
        &default_enabled_groups(),
        777,
    )
    .unwrap();
    assert_eq!(out.applied, 2);
    assert_eq!(out.revisions, vec![(ids[0], 1), (ids[1], 4)]);
    for (id, rev) in [(ids[0], 1), (ids[1], 4)] {
        let (state, r, hash, prov) = zeile(&conn, id).unwrap();
        assert_eq!(r, rev);
        assert_eq!(hash, edit_hash(&state).to_vec());
        assert_eq!(prov, 0);
    }
    let at: i64 = conn
        .query_row(
            "SELECT updated_at FROM edits WHERE image_id = ?1",
            [ids[0].0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(at, 777);
}

/// Revision zwischen Laden und Schreiben erhoeht bzw. Zeile inzwischen
/// angelegt → `Conflict`, nichts geschrieben.
#[test]
fn konflikt_bei_paralleler_aenderung() {
    let t = TempDir::new("batch-konflikt");
    let (mut conn, ids) = db(&t, 2);
    edit_mit_revision(&conn, ids[0], &stand(0.3), 2, 0);
    let p = preset(&conn, "Look", &look());
    for haken in [
        "UPDATE edits SET revision = revision + 1 WHERE image_id = ?1",
        "INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at)
           SELECT ?1 + 1, state_json, edit_hash, 1, 0 FROM edits WHERE image_id = ?1",
    ] {
        let t = tx(&mut conn);
        let e = __apply_batch_with(&t, &ids, p, &default_enabled_groups(), 5, &|c| {
            c.execute(haken, [ids[0].0]).unwrap();
        })
        .unwrap_err();
        assert_eq!(e, BatchDbError::Conflict);
        assert_eq!(
            e.text(),
            "Ein Zielbild wurde während des Anwendens geändert oder gelöscht."
        );
        drop(t);
        assert_eq!(zeile(&conn, ids[0]).unwrap().1, 2);
        assert_eq!(zeile(&conn, ids[1]), None);
        assert_eq!(zahl(&conn, "SELECT count(*) FROM pending_writes"), 0);
    }
    // Bild nicht (mehr) im Katalog.
    let e = anwenden(
        &mut conn,
        &[ids[0], ImageId(9_999)],
        p,
        &default_enabled_groups(),
        5,
    )
    .unwrap_err();
    assert_eq!(e, BatchDbError::Conflict);
}

/// `pending_writes('sidecar')` entstehen in der Batch-Transaktion: nach dem
/// COMMIT ohne Abarbeiter sind sie da, der naechste Katalog-Start meldet sie
/// mit Pfad, Stand und Revision (die App schreibt dann die Begleitdateien).
#[test]
fn pending_writes_in_transaktion() {
    let t = TempDir::new("batch-pending");
    let (cat, _rest, ids) = katalog_mit(&t, &["a.jpg", "b.jpg"]);
    cat.shutdown();
    let paths = t.paths();
    let mut conn = direkt(&paths);
    let p = preset(&conn, "Look", &look());
    let out = anwenden(&mut conn, &ids, p, &default_enabled_groups(), 5).unwrap();
    assert_eq!(
        zahl(
            &conn,
            "SELECT count(*) FROM pending_writes WHERE kind = 'sidecar'"
        ),
        2
    );
    drop(conn);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let mut gemeldet = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PendingWrites { sidecar } => Some(sidecar.clone()),
        _ => None,
    });
    gemeldet.sort_by_key(|(id, ..)| *id);
    let mut revs = out.revisions.clone();
    revs.sort();
    assert_eq!(gemeldet.len(), 2);
    for ((id, pfad, state, rev), (oid, orev)) in gemeldet.iter().zip(&revs) {
        assert_eq!((id, rev.revision), (oid, *orev));
        assert_eq!(rev.edit_hash, edit_hash(state));
        assert_eq!(state.adjustments.exposure, 0.5);
        assert!(pfad.ends_with("fotos/a.jpg") || pfad.ends_with("fotos/b.jpg"));
    }
    ohne_fehler(&rest);
    cat.shutdown();
}

// ------------------------------------------------------------ Rueckgaengig

#[test]
fn undo_datensatz_ersetzt_alten() {
    let t = TempDir::new("batch-undo-ersetzt");
    let (mut conn, ids) = db(&t, 3);
    let a = preset(&conn, "Erster", &look());
    let b = preset(&conn, "Zweiter", &look());
    anwenden(&mut conn, &ids[..2], a, &default_enabled_groups(), 5).unwrap();
    assert_eq!(
        status(&mut conn),
        Some(BatchUndoInfo {
            preset_name: "Erster".into(),
            image_count: 2
        })
    );
    anwenden(&mut conn, &ids[2..], b, &default_enabled_groups(), 6).unwrap();
    assert_eq!(
        status(&mut conn),
        Some(BatchUndoInfo {
            preset_name: "Zweiter".into(),
            image_count: 1
        })
    );
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo_items"), 1);
}

/// Vorheriger Stand (Stand, Hash, provisional) zurueck mit Revision + 1 und
/// neuem `pending_writes`; Bild ohne vorherigen Stand: Zeile und offenes
/// `pending_writes` weg. Datensatz danach weg; Meta bleibt.
#[test]
fn undo_stellt_staende_und_kein_edit_her() {
    let t = TempDir::new("batch-undo");
    let (mut conn, ids) = db(&t, 2);
    let alt = stand(0.3);
    edit_mit_revision(&conn, ids[0], &alt, 2, 1);
    conn.execute("UPDATE images SET rating = 4 WHERE id = ?1", [ids[0].0])
        .unwrap();
    let p = preset(&conn, "Look", &look());
    anwenden(&mut conn, &ids, p, &default_enabled_groups(), 5).unwrap();
    conn.execute("DELETE FROM pending_writes", []).unwrap();
    let out = rueckgaengig(&mut conn, 9).unwrap();
    assert_eq!(out.restored, vec![ids[0]]);
    assert_eq!(out.cleared, vec![ids[1]]);
    assert!(out.sidecars_to_delete.is_empty());
    let (state, rev, hash, prov) = zeile(&conn, ids[0]).unwrap();
    assert_eq!((state, rev, prov), (alt.clone(), 4, 1));
    assert_eq!(hash, edit_hash(&alt).to_vec());
    assert_eq!(zeile(&conn, ids[1]), None);
    assert_eq!(
        zahl(
            &conn,
            &format!(
                "SELECT count(*) FROM pending_writes WHERE image_id = {}",
                ids[0].0
            )
        ),
        1
    );
    assert_eq!(
        zahl(
            &conn,
            &format!(
                "SELECT count(*) FROM pending_writes WHERE image_id = {}",
                ids[1].0
            )
        ),
        0
    );
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo"), 0);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo_items"), 0);
    assert_eq!(
        zahl(
            &conn,
            &format!("SELECT rating FROM images WHERE id = {}", ids[0].0)
        ),
        4
    );
    // Kein Wiederherstellen.
    assert_eq!(rueckgaengig(&mut conn, 10).unwrap_err(), UndoError::Stale);
}

/// Editor speichert ein Bild des Batch (Revision + 1) → ungueltig, Status
/// loescht den Datensatz; Rueckgaengig aendert nichts.
#[test]
fn undo_ungueltig_nach_editor_aenderung() {
    let t = TempDir::new("batch-undo-editor");
    let (mut conn, ids) = db(&t, 2);
    let p = preset(&conn, "Look", &look());
    let out = anwenden(&mut conn, &ids, p, &default_enabled_groups(), 5).unwrap();
    let r = edits::upsert(&conn, ids[1], &stand(0.9), 6, Some(out.revisions[1].1))
        .unwrap()
        .unwrap();
    assert_eq!(r, 2);
    let e = rueckgaengig(&mut conn, 7).unwrap_err();
    assert_eq!(e, UndoError::Stale);
    assert_eq!(
        e.text(),
        "Rückgängig nicht mehr möglich – mindestens ein Bild wurde inzwischen geändert."
    );
    assert_eq!(zeile(&conn, ids[1]).unwrap().0, stand(0.9));
    assert_eq!(zeile(&conn, ids[0]).unwrap().1, 1);
    assert_eq!(status(&mut conn), None);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo"), 0);
}

/// Ein weiterer Batch auf eines der Bilder ersetzt den Datensatz: der erste
/// Batch ist nicht mehr rueckgaengig zu machen, Rueckgaengig nimmt nur den
/// zweiten zurueck.
#[test]
fn undo_ungueltig_nach_weiterem_batch() {
    let t = TempDir::new("batch-undo-zweiter");
    let (mut conn, ids) = db(&t, 2);
    let a = preset(&conn, "Erster", &look());
    let b = preset(
        &conn,
        "Zweiter",
        &preset_body(serde_json::json!({ "adjustments": { "exposure": -1.0 } })),
    );
    anwenden(&mut conn, &ids, a, &default_enabled_groups(), 5).unwrap();
    anwenden(&mut conn, &ids[1..], b, &default_enabled_groups(), 6).unwrap();
    let out = rueckgaengig(&mut conn, 7).unwrap();
    assert_eq!(out.restored, vec![ids[1]]);
    assert!(out.cleared.is_empty());
    assert_eq!(zeile(&conn, ids[1]).unwrap().0.adjustments.exposure, 0.5);
    assert_eq!(zeile(&conn, ids[0]).unwrap().0.adjustments.exposure, 0.5);
    assert_eq!(rueckgaengig(&mut conn, 8).unwrap_err(), UndoError::Stale);
}

/// Ein Bild von 3 aus dem Katalog entfernt: Kaskade, Anzahl 2 ≠ 3 →
/// Status `None`, Datensatz geloescht.
#[test]
fn undo_ungueltig_nach_entfernen() {
    let t = TempDir::new("batch-undo-entfernt");
    let (mut conn, ids) = db(&t, 3);
    let p = preset(&conn, "Look", &look());
    anwenden(&mut conn, &ids, p, &default_enabled_groups(), 5).unwrap();
    conn.execute("DELETE FROM images WHERE id = ?1", [ids[2].0])
        .unwrap();
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo_items"), 2);
    assert_eq!(rueckgaengig(&mut conn, 6).unwrap_err(), UndoError::Stale);
    assert_eq!(status(&mut conn), None);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo"), 0);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo_items"), 0);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM edits"), 2);
}

/// Edit-Zeile eines Bildes fehlt (Fingerabdruck-Pruefung hat sie entfernt)
/// → ungueltig.
#[test]
fn undo_ungueltig_nach_fingerabdruck_entfernt() {
    let t = TempDir::new("batch-undo-fp");
    let (mut conn, ids) = db(&t, 2);
    let p = preset(&conn, "Look", &look());
    anwenden(&mut conn, &ids, p, &default_enabled_groups(), 5).unwrap();
    conn.execute("DELETE FROM edits WHERE image_id = ?1", [ids[0].0])
        .unwrap();
    assert_eq!(rueckgaengig(&mut conn, 6).unwrap_err(), UndoError::Stale);
    assert_eq!(zeile(&conn, ids[1]).unwrap().1, 1);
    assert_eq!(status(&mut conn), None);
    assert_eq!(zahl(&conn, "SELECT count(*) FROM batch_undo"), 0);
}

/// Bewertung/Label/Markierung zaehlen nicht (Spec-Autor): Datensatz bleibt
/// gueltig, Rueckgaengig laesst die Meta stehen.
#[test]
fn undo_gueltig_nach_meta_aenderung() {
    let t = TempDir::new("batch-undo-meta");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg", "b.jpg"]);
    let p = preset_direkt(&t.paths(), "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    cat.set_meta(
        ids.clone(),
        lumen_core::library::meta::ImageMetaPatch {
            rating: Some(5),
            ..Default::default()
        },
        2,
    );
    cat.__writer_barrier();
    assert_eq!(
        status_async(&cat, &mut rest, 3),
        Some(BatchUndoInfo {
            preset_name: "Look".into(),
            image_count: 2
        })
    );
    assert_eq!(undo_async(&cat, &mut rest, 4), Ok(2));
    let c = direkt(&t.paths());
    assert_eq!(zahl(&c, "SELECT count(*) FROM edits"), 0);
    assert_eq!(zahl(&c, "SELECT min(rating) FROM images"), 5);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Externe `.lumen` gewinnt („Datei gewinnt“, Revision + 1) → ungueltig.
#[test]
fn undo_ungueltig_nach_fremder_lumen() {
    let t = TempDir::new("batch-undo-fremd");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg", "b.jpg"]);
    let p = preset_direkt(&t.paths(), "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    let foto = t.0.join("fotos").join("a.jpg");
    let fremd = begleit(&foto, 0.8, "2099-01-01T00:00:00.000Z");
    schreib_begleit(&foto, &fremd);
    cat.__check_sidecars(vec![ids[0]]);
    let c = direkt(&t.paths());
    assert_eq!(zeile(&c, ids[0]).unwrap().1, 2);
    assert_eq!(status_async(&cat, &mut rest, 2), None);
    assert_eq!(undo_zeilen(&t.paths()), (0, 0));
    assert_eq!(undo_async(&cat, &mut rest, 3), Err(UndoError::Stale));
    assert_eq!(zeile(&c, ids[0]).unwrap().0, fremd.edit_state);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Ruling 19: Batch auf Bild ohne Edit (`new_revision` 1); fremde `.lumen`
/// „Datei gewinnt“ vorlaeufig (Revision 2, `provisional` 1); Fingerabdruck
/// passt nicht → `Drop` (Zeile weg); neue `.lumen` uebernommen → neue Zeile
/// mit Revision 3 (setzt hinter der geloeschten fort, Nachlauf app-data 1). Ohne Status dazwischen: Rueckgaengig = `Stale`,
/// uebernommener Stand bleibt; danach Status `None`, Datensatz geloescht.
#[test]
fn undo_ungueltig_nach_drop_und_neuer_uebernahme() {
    let t = TempDir::new("batch-undo-drop");
    let root = t.0.join("usb").join("fotos");
    let a = root.join("a.jpg");
    let b = root.join("b.jpg");
    datei(&a, &jpeg());
    datei(&b, &png());
    std::fs::create_dir_all(t.0.join("usb")).unwrap();
    let usb = volume(
        "uuid:usb:/",
        &t.0.join("usb"),
        lumen_catalog::VolumeKind::Removable,
    );
    let (cat, _fake, mut rest) = katalog(&t, vec![usb]);
    import(&cat, &mut rest, &root);
    let paths = t.paths();
    let ia = id_von(&paths, "a.jpg");
    let ib = id_von(&paths, "b.jpg");
    let p = preset_direkt(&paths, "Look", &look());
    let out = batch_async(&cat, &mut rest, vec![ia, ib], p, 1);
    assert_eq!(out.revisions, vec![(ia, 1), (ib, 1)]);
    let c = direkt(&paths);
    // Fremde Datei mit falschem Fingerabdruck, neuer → gewinnt vorlaeufig
    // (Inhalts-Hash noch unbekannt).
    c.execute(
        "UPDATE images SET content_sha256 = NULL, hash_state = 'pending' WHERE id = ?1",
        [ia.0],
    )
    .unwrap();
    let mut falsch = begleit(&a, 0.42, "2099-01-01T00:00:00.000Z");
    falsch.image.fingerprint = Fingerprint([0xab; 32]);
    schreib_begleit(&a, &falsch);
    cat.__check_sidecars(vec![ia]);
    warte_db(&cat, &mut rest, || {
        zeile(&c, ia).is_some_and(|(_, rev, _, prov)| rev == 2 && prov == 1)
    });
    let (size, mtime): (i64, i64) = c
        .query_row(
            "SELECT size, mtime_ns FROM images WHERE id = ?1",
            [ia.0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    cat.take_fingerprint(ia, size as u64, mtime, sha(&jpeg()));
    warte_db(&cat, &mut rest, || zeile(&c, ia).is_none());
    let richtig = begleit(&a, 0.6, "2099-02-01T00:00:00.000Z");
    schreib_begleit(&a, &richtig);
    cat.__check_sidecars(vec![ia]);
    warte_db(&cat, &mut rest, || zeile(&c, ia).is_some());
    let (state, rev, ..) = zeile(&c, ia).unwrap();
    assert_eq!(rev, 3, "neue Zeile setzt die Revision fort");
    assert_eq!(state, richtig.edit_state);
    assert_eq!(undo_async(&cat, &mut rest, 2), Err(UndoError::Stale));
    let (state2, rev2, ..) = zeile(&c, ia).unwrap();
    assert_eq!((state2, rev2), (richtig.edit_state.clone(), 3));
    assert_eq!(zeile(&c, ib).unwrap().1, 1);
    assert_eq!(status_async(&cat, &mut rest, 3), None);
    assert_eq!(undo_zeilen(&paths), (0, 0));
    cat.shutdown();
}

/// Rueckgaengig meldet nur die vom Batch geschriebenen Begleitdateien
/// (`new_sidecar_sha256` gesetzt) zum Loeschen, mit Foto-Pfad und SHA-256;
/// die App loescht nur bei gleicher SHA-256 (App-Test).
#[test]
fn undo_loescht_nur_eigene_lumen() {
    let t = TempDir::new("batch-undo-lumen");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg", "b.jpg"]);
    let p = preset_direkt(&t.paths(), "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    cat.sidecar_written(
        ids[0],
        version(&t.paths(), ids[0]),
        platte(7),
        "2026-12-15T10:00:00.000Z".into(),
    );
    cat.__writer_barrier();
    let paths = t.paths();
    let gemerkt: Vec<u8> = direkt(&paths)
        .query_row(
            "SELECT new_sidecar_sha256 FROM batch_undo_items WHERE image_id = ?1",
            [ids[0].0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(gemerkt, vec![7u8; 32]);
    // Synchron: Ergebnis listet nur A.
    cat.shutdown();
    let mut conn = direkt(&paths);
    let undo = rueckgaengig(&mut conn, 9).unwrap();
    assert_eq!(undo.sidecars_to_delete, vec![(ids[0], [7u8; 32])]);
    let mut erwartet = ids.clone();
    erwartet.sort();
    assert_eq!(undo.cleared, erwartet);
    drop(conn);
    // Die synchrone Loeschung ist vorgemerkt: der Start meldet sie (Fix-Runde
    // 1, Absturz-Fall); die App erledigt sie.
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let start = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { id, sha256, .. } => Some((*id, *sha256)),
        _ => None,
    });
    assert_eq!(start, (ids[0], [7u8; 32]));
    cat.sidecar_delete_done(ids[0], [7u8; 32]);
    // Ueber den Writer: `SidecarObsolete` mit Pfad je Datei.
    batch_async(&cat, &mut rest, ids.clone(), p, 2);
    cat.sidecar_written(
        ids[1],
        version(&t.paths(), ids[1]),
        platte(8),
        "2026-12-15T11:00:00.000Z".into(),
    );
    assert_eq!(undo_async(&cat, &mut rest, 3), Ok(2));
    let weg = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete {
            id, sha256, photo, ..
        } => Some((*id, *sha256, photo.clone())),
        _ => None,
    });
    assert_eq!(weg.0, ids[1]);
    assert_eq!(weg.1, [8u8; 32]);
    assert!(weg.2.ends_with("fotos/b.jpg"), "{:?}", weg.2);
    cat.__writer_barrier();
    rest.extend(cat.poll());
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, CatalogEvent::SidecarObsolete { .. })),
        "nur eine Datei: {rest:?}"
    );
    cat.shutdown();
}

#[test]
fn undo_ueberlebt_neustart() {
    let t = TempDir::new("batch-undo-neustart");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let p = preset_direkt(&t.paths(), "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    cat.shutdown();
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    assert_eq!(
        status_async(&cat, &mut rest, 1),
        Some(BatchUndoInfo {
            preset_name: "Look".into(),
            image_count: 1
        })
    );
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    assert_eq!(zahl(&direkt(&t.paths()), "SELECT count(*) FROM edits"), 0);
    cat.shutdown();
}

// ------------------------------------------------------------ Ruling 10

/// Ruling 10b: passt die Revision zum Datensatz, merkt `sidecar_written`
/// die SHA-256 der Datei; die Signatur der Bearbeitung wird gestempelt. Eine
/// veraltete Meldung (andere Revision) stempelt nichts, meldet
/// `SidecarObsolete` und legt einen Neuversuch an.
#[test]
fn new_sidecar_sha256_nach_schreiben() {
    let t = TempDir::new("batch-sidecar-sha");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let p = preset_direkt(&t.paths(), "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    let v = version(&t.paths(), ids[0]);
    cat.sidecar_written(ids[0], v, platte(3), "2026-12-15T10:00:00.000Z".into());
    cat.__writer_barrier();
    let paths = t.paths();
    let c = direkt(&paths);
    let (neu, sig): (Vec<u8>, Vec<u8>) = c
        .query_row(
            "SELECT u.new_sidecar_sha256, e.sidecar_sha256 FROM batch_undo_items u
             JOIN edits e ON e.image_id = u.image_id WHERE u.image_id = ?1",
            [ids[0].0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((neu, sig), (vec![3u8; 32], vec![3u8; 32]));
    assert_eq!(
        zahl(
            &c,
            "SELECT count(*) FROM pending_writes WHERE kind = 'sidecar'"
        ),
        0
    );
    // Veraltete Meldung (Revision davor).
    rest.clear();
    cat.sidecar_written(
        ids[0],
        EditVersion {
            revision: v.revision - 1,
            ..v
        },
        platte(4),
        "2026-12-15T09:00:00.000Z".into(),
    );
    let weg = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { id, sha256, .. } => Some((*id, *sha256)),
        _ => None,
    });
    assert_eq!(weg, (ids[0], [4u8; 32]));
    cat.__writer_barrier();
    let (neu, sig): (Vec<u8>, Vec<u8>) = c
        .query_row(
            "SELECT u.new_sidecar_sha256, e.sidecar_sha256 FROM batch_undo_items u
             JOIN edits e ON e.image_id = u.image_id WHERE u.image_id = ?1",
            [ids[0].0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((neu, sig), (vec![3u8; 32], vec![3u8; 32]));
    assert_eq!(
        zahl(
            &c,
            "SELECT count(*) FROM pending_writes WHERE kind = 'sidecar'"
        ),
        1
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Batch, `PendingWrites` mit Revision r ausgegeben, dann Rueckgaengig, dann
/// `sidecar_written(id, r, …)` → `SidecarObsolete { id, sha256 }`, keine neue
/// `edits`-Zeile, kein Neuversuch.
#[test]
fn undo_waehrend_sidecar_schreiben() {
    let t = TempDir::new("batch-undo-schreiben");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let p = preset_direkt(&t.paths(), "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    let auftrag = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PendingWrites { sidecar } => Some(sidecar.clone()),
        _ => None,
    });
    let (id, pfad, _, r): (ImageId, PathBuf, ImageEditState, EditVersion) = auftrag[0].clone();
    assert_eq!(id, ids[0]);
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    cat.sidecar_written(id, r, platte(5), "2026-12-15T10:00:00.000Z".into());
    let weg = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete {
            id, sha256, photo, ..
        } => Some((*id, *sha256, photo.clone())),
        _ => None,
    });
    assert_eq!(weg, (id, [5u8; 32], pfad));
    cat.__writer_barrier();
    let c = direkt(&t.paths());
    assert_eq!(zeile(&c, id), None);
    assert_eq!(zahl(&c, "SELECT count(*) FROM batch_undo_items"), 0);
    assert_eq!(zahl(&c, "SELECT count(*) FROM pending_writes"), 0);
    // Fix-Runde 2: auch hier dauerhaft vorgemerkt (Absturz vor dem Loeschen).
    let gemerkt: Vec<u8> = c
        .query_row(
            "SELECT sha256 FROM pending_deletes WHERE image_id = ?1",
            [id.0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(gemerkt, vec![5u8; 32]);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Ablauf ueber den Writer: Fehler kommen als `BatchFailed` mit dem
/// Batch-Fehler, nichts geschrieben; Erfolg meldet `ImagesChanged`.
#[test]
fn batch_ueber_writer_meldet() {
    let t = TempDir::new("batch-writer");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg", "b.jpg"]);
    cat.apply_batch(ids.clone(), PresetId(9_999), default_enabled_groups(), 1);
    let e = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::BatchFailed { req: 1, err } => Some(err.clone()),
        _ => None,
    });
    assert_eq!(e, BatchDbError::PresetUnavailable);
    let p = preset_direkt(&t.paths(), "Look", &look());
    rest.clear();
    batch_async(&cat, &mut rest, ids.clone(), p, 2);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::ImagesChanged(i) if *i == ids => Some(()),
        _ => None,
    });
    ohne_fehler(&rest);
    cat.shutdown();
}

// ------------------------------------------------------------ Fix-Runde 1

/// Review Important 1: Rueckgaengig merkt das Loeschen der vom Batch
/// geschriebenen `.lumen` dauerhaft (`pending_deletes`, dieselbe
/// Transaktion). Absturz vor dem Loeschen: der naechste Start meldet sie
/// erneut; bis zur Erledigung uebernimmt der Abgleich die Datei nicht
/// (der Katalog-Stand „kein Edit“ bleibt). Erst `sidecar_delete_done` gibt
/// sie frei.
#[test]
fn undo_loeschung_ueberlebt_absturz_und_sperrt_uebernahme() {
    let t = TempDir::new("batch-undo-absturz");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let p = preset_direkt(&t.paths(), "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    let foto = t.0.join("fotos").join("a.jpg");
    // Die App hat die Batch-Datei geschrieben und gestempelt.
    let mut datei = begleit(&foto, 0.5, "2026-12-15T10:00:00.000Z");
    let (state, ..) = zeile(&direkt(&t.paths()), ids[0]).unwrap();
    datei.edit_state = state;
    let bytes = schreib_begleit(&foto, &datei);
    let sig = DiskState {
        len: bytes.len() as u64,
        mtime: None,
        sha256: sha(&bytes),
    };
    cat.sidecar_written(
        ids[0],
        version(&t.paths(), ids[0]),
        sig,
        datei.saved_at.clone(),
    );
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    let erste = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { id, sha256, .. } => Some((*id, *sha256)),
        _ => None,
    });
    assert_eq!(erste, (ids[0], sha(&bytes)));
    // Absturz: die App hat nicht geloescht.
    cat.shutdown();
    let paths = t.paths();
    assert_eq!(
        wert::<i64>(&paths, "SELECT count(*) FROM pending_deletes"),
        1
    );
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let nach_start = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete {
            id,
            sha256,
            photo,
            on_card,
        } => Some((*id, *sha256, photo.clone(), *on_card)),
        _ => None,
    });
    assert_eq!(nach_start.0, ids[0]);
    assert_eq!(nach_start.1, sha(&bytes));
    assert!(nach_start.2.ends_with("fotos/a.jpg"));
    assert!(!nach_start.3);
    // Abgleich: die Datei liegt noch, wird aber nicht uebernommen.
    cat.__check_sidecars(ids.clone());
    let c = direkt(&paths);
    assert_eq!(zeile(&c, ids[0]), None, "Batch-Datei nicht zurueckgeholt");
    // Eine andere SHA-256 gibt nichts frei.
    cat.sidecar_delete_done(ids[0], [1; 32]);
    cat.__writer_barrier();
    assert_eq!(
        wert::<i64>(&paths, "SELECT count(*) FROM pending_deletes"),
        1
    );
    // Erledigt (die App hat geloescht bzw. die Datei passt nicht mehr).
    cat.sidecar_delete_done(ids[0], sha(&bytes));
    cat.__writer_barrier();
    assert_eq!(
        wert::<i64>(&paths, "SELECT count(*) FROM pending_deletes"),
        0
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Review Minor (A47): ein Bild auf einer Karte meldet die veraltete Datei
/// mit `on_card = true` (die App loescht dann nur die eigene
/// Ausweichdatei, nie neben dem Foto).
#[test]
fn undo_auf_karte_meldet_karte() {
    let t = TempDir::new("batch-undo-karte");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let p = preset_direkt(&t.paths(), "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    cat.sidecar_written(
        ids[0],
        version(&t.paths(), ids[0]),
        platte(6),
        "2026-12-15T10:00:00.000Z".into(),
    );
    cat.__writer_barrier();
    direkt(&t.paths())
        .execute("UPDATE volumes SET is_card = 1", [])
        .unwrap();
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    let karte = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { on_card, .. } => Some(*on_card),
        _ => None,
    });
    assert!(karte);
    cat.shutdown();
}

// ------------------------------------------------------------ N7 Task 14

/// Uebertrag Task 11 (5): Rueckgaengig waehrend des Schreibens, danach ist
/// das Bild entfernt. `sidecar_written` findet weder Stand noch Bild: nichts
/// vormerken (der Fremdschluessel auf `images` fehlt), kein `Error`, kein
/// `SidecarObsolete` (es gibt keinen Ort mehr).
#[test]
fn sidecar_written_nach_entfernen_still() {
    let t = TempDir::new("batch-entfernt-schreiben");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let p = preset_direkt(&t.paths(), "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    let auftrag = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PendingWrites { sidecar } => Some(sidecar.clone()),
        _ => None,
    });
    let (id, _, _, r): (ImageId, PathBuf, ImageEditState, EditVersion) = auftrag[0].clone();
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    cat.remove_images(vec![id], 3);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::ImagesRemoved(i) if *i == vec![id] => Some(()),
        _ => None,
    });
    rest.clear();
    cat.sidecar_written(id, r, platte(6), "2026-12-15T10:00:00.000Z".into());
    cat.__writer_barrier();
    // Ereignisse nach der Schranke einsammeln.
    std::thread::sleep(std::time::Duration::from_millis(20));
    rest.extend(cat.poll());
    ohne_fehler(&rest);
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, CatalogEvent::SidecarObsolete { .. })),
        "{rest:?}"
    );
    let c = direkt(&t.paths());
    assert_eq!(
        zahl(&c, "SELECT count(*) FROM pending_deletes"),
        0,
        "nichts vorgemerkt"
    );
    cat.shutdown();
}

// ------------------------------------------------------------ Abschluss-Review R2 catalog

/// (Groesse, mtime) eines Bildes fuer `take_fingerprint`.
fn groesse_mtime(c: &Connection, id: ImageId) -> (u64, i64) {
    c.query_row(
        "SELECT size, mtime_ns FROM images WHERE id = ?1",
        [id.0],
        |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)),
    )
    .unwrap()
}

fn bild_text(c: &Connection, id: ImageId, spalte: &str) -> String {
    c.query_row(
        &format!("SELECT {spalte} FROM images WHERE id = ?1"),
        [id.0],
        |r| r.get(0),
    )
    .unwrap()
}

/// Review R2 catalog 1 (ABA der Revision): Batch 1 legt Revision 1 an, seine
/// Datei ist unterwegs; Rueckgaengig loescht die Zeile, Batch 2 legt eine neue
/// Zeile an (seit Nachlauf app-data 1 mit Revision 2, der Hash-Vergleich
/// bleibt als zweite Sicherung). Die spaete Meldung der Datei von Batch 1 stempelt den
/// neuen Stand nicht: `SidecarObsolete`, Neuversuch bleibt, keine Signatur,
/// kein `new_sidecar_sha256`.
#[test]
fn spaete_meldung_nach_undo_und_neuem_batch_stempelt_nicht() {
    let t = TempDir::new("batch-aba");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let paths = t.paths();
    let p1 = preset_direkt(&paths, "Look", &look());
    let p2 = preset_direkt(
        &paths,
        "Hell",
        &preset_body(serde_json::json!({ "adjustments": { "exposure": 1.25 } })),
    );
    batch_async(&cat, &mut rest, ids.clone(), p1, 1);
    let auftrag = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PendingWrites { sidecar } => Some(sidecar.clone()),
        _ => None,
    });
    let (id, _, _, alt) = auftrag[0].clone();
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    let out = batch_async(&cat, &mut rest, ids.clone(), p2, 3);
    assert_eq!(out.revisions, vec![(id, 2)], "Revision setzt fort");
    cat.__writer_barrier();
    rest.clear();
    cat.sidecar_written(id, alt, platte(5), "2026-12-15T10:00:00.000Z".into());
    let weg = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { id, sha256, .. } => Some((*id, *sha256)),
        _ => None,
    });
    assert_eq!(weg, (id, [5u8; 32]));
    cat.__writer_barrier();
    let c = direkt(&paths);
    let (sig, neu): (Option<Vec<u8>>, Option<Vec<u8>>) = c
        .query_row(
            "SELECT e.sidecar_sha256, u.new_sidecar_sha256 FROM edits e
             JOIN batch_undo_items u ON u.image_id = e.image_id WHERE e.image_id = ?1",
            [id.0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((sig, neu), (None, None), "nichts gestempelt");
    assert_eq!(
        zahl(
            &c,
            "SELECT count(*) FROM pending_writes WHERE kind = 'sidecar'"
        ),
        1,
        "Neuversuch des neuen Stands bleibt"
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Abschluss-Review Nachlauf app-data 1 (ABA der Revision, genauer
/// Fehlerfall): Bild ohne Edit, Batch A legt Revision 1 an, der Editor laedt
/// sie (ruhende Sitzung mit Revision 1, Stand A); Rueckgaengig loescht die
/// Zeile, Batch B legt eine neue an. Sie hat eine hoehere Revision als die
/// Sitzung (der Editor laedt neu statt „nichts Neues“), und ein Speichern mit
/// der alten Revision 1 ist ein Konflikt statt Batch B still zu
/// ueberschreiben.
#[test]
fn batch_nach_rueckgaengig_hat_hoehere_revision() {
    let t = TempDir::new("batch-aba-sitzung");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let paths = t.paths();
    let id = ids[0];
    let pa = preset_direkt(&paths, "Look", &look());
    let pb = preset_direkt(
        &paths,
        "Hell",
        &preset_body(serde_json::json!({ "adjustments": { "exposure": 1.25 } })),
    );
    let laden = |cat: &Catalog, rest: &mut Vec<CatalogEvent>, req: u64| {
        cat.load_edit(id, req);
        warte(cat, rest, |e| match e {
            CatalogEvent::Edit {
                req: r,
                state,
                revision,
                ..
            } if *r == req => Some((state.as_deref().cloned(), *revision)),
            _ => None,
        })
    };
    assert_eq!(
        batch_async(&cat, &mut rest, ids.clone(), pa, 1).revisions,
        vec![(id, 1)]
    );
    let (a, sitzung) = laden(&cat, &mut rest, 2);
    assert_eq!(sitzung, 1);
    assert_eq!(undo_async(&cat, &mut rest, 3), Ok(1));
    assert_eq!(laden(&cat, &mut rest, 4), (None, 0));
    let out = batch_async(&cat, &mut rest, ids.clone(), pb, 5);
    let (b, rev) = laden(&cat, &mut rest, 6);
    assert_eq!(out.revisions, vec![(id, rev)]);
    assert!(rev > sitzung, "Revision {rev} nicht hoeher als {sitzung}");
    assert_ne!(a, b);
    assert_eq!(b.as_ref().unwrap().adjustments.exposure, 1.25);
    // Die Sitzung speichert mit ihrer alten Revision: Konflikt, B bleibt.
    let mut eigen = a.clone().unwrap();
    eigen.adjustments.contrast = 0.7;
    cat.upsert_edit(id, &eigen, 7, Some(sitzung), 7);
    let k = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::EditConflict {
            req: 7,
            current_revision,
            ..
        } => Some(*current_revision),
        CatalogEvent::EditStored { req: 7, .. } => panic!("Batch B ueberschrieben"),
        _ => None,
    });
    assert_eq!(k, rev);
    assert_eq!(laden(&cat, &mut rest, 8), (b, rev));
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Bild `a.jpg` mit Inhalts-Hash „ausstehend“ und vorlaeufig uebernommener
/// `.lumen` (Fingerabdruck `fp`, `None` = der richtige). Liefert Katalog,
/// Ereignisse, Bild, Foto-Pfad, die Bytes der Datei und die Hash-Sperre.
/// Der Hash-Job wartet vor dem Hashen, bis die Sperre frei ist (`ende`):
/// sonst urteilte ein Hash-Job (auch ein neu angestossener) vor dem Test
/// (Rennen, Abschluss-Review Nachlauf catalog).
fn vorlaeufig(
    t: &TempDir,
    fp: Option<[u8; 32]>,
) -> (
    Catalog,
    Vec<CatalogEvent>,
    ImageId,
    PathBuf,
    Vec<u8>,
    Arc<AtomicBool>,
) {
    let root = t.0.join("fotos");
    let a = root.join("a.jpg");
    datei(&a, &jpeg());
    let (cat, _fake, mut rest) = katalog(t, Vec::new());
    let frei = Arc::new(AtomicBool::new(false));
    let f2 = Arc::clone(&frei);
    cat.__on_hash(Some(Box::new(move |_| {
        let bis = Instant::now() + WARTEN;
        while !f2.load(Ordering::SeqCst) && Instant::now() < bis {
            std::thread::sleep(Duration::from_millis(2));
        }
    })));
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "a.jpg");
    let c = direkt(&t.paths());
    assert_eq!(bild_text(&c, id, "hash_state"), "pending");
    let mut f = begleit(&a, 0.42, "2099-01-01T00:00:00.000Z");
    if let Some(fp) = fp {
        f.image.fingerprint = Fingerprint(fp);
    }
    let bytes = schreib_begleit(&a, &f);
    cat.__check_sidecars(vec![id]);
    warte_db(&cat, &mut rest, || {
        zeile(&c, id).is_some_and(|(s, _, _, prov)| prov == 1 && s == f.edit_state)
    });
    (cat, rest, id, a, bytes, frei)
}

/// Hash-Sperre loesen, Katalog beenden.
fn ende(cat: Catalog, frei: &AtomicBool) {
    frei.store(true, Ordering::SeqCst);
    cat.shutdown();
}

/// Inhalts-Hash des Bildes fertig (wie der Hash-Job).
fn hash_fertig(cat: &Catalog, rest: &mut Vec<CatalogEvent>, c: &Connection, id: ImageId) {
    let (size, mtime) = groesse_mtime(c, id);
    cat.take_fingerprint(id, size, mtime, sha(&jpeg()));
    warte_db(cat, rest, || bild_text(c, id, "hash_state") == "done");
    cat.__writer_barrier();
}

/// Review R2 catalog 2: fremder vorlaeufiger Stand → Batch (`provisional`
/// 0) → Hash fertig, Fingerabdruck passt nicht → Rueckgaengig verwirft den
/// Stand (`mismatch`) statt ihn vorlaeufig zurueckzuholen; kein Neuversuch,
/// die fremde Datei bleibt unberuehrt.
#[test]
fn undo_verwirft_fremden_vorlaeufigen_stand_nach_hash() {
    let t = TempDir::new("batch-undo-prov-drop");
    let (cat, mut rest, id, a, bytes, frei) = vorlaeufig(&t, Some([0xab; 32]));
    let paths = t.paths();
    let c = direkt(&paths);
    let p = preset_direkt(&paths, "Look", &look());
    batch_async(&cat, &mut rest, vec![id], p, 1);
    assert_eq!(zeile(&c, id).unwrap().3, 0);
    hash_fertig(&cat, &mut rest, &c, id);
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    cat.__writer_barrier();
    assert_eq!(zeile(&c, id), None, "fremder Stand verworfen");
    assert_eq!(bild_text(&c, id, "sidecar_state"), "mismatch");
    assert_eq!(zahl(&c, "SELECT count(*) FROM pending_writes"), 0);
    assert_eq!(std::fs::read(beside_path(&a)).unwrap(), bytes);
    ohne_fehler(&rest);
    ende(cat, &frei);
}

/// Gegenstueck: Fingerabdruck passt → Rueckgaengig holt den Stand
/// bestaetigt zurueck (`provisional` 0).
#[test]
fn undo_bestaetigt_eigenen_vorlaeufigen_stand_nach_hash() {
    let t = TempDir::new("batch-undo-prov-ok");
    let (cat, mut rest, id, _, _, frei) = vorlaeufig(&t, None);
    let paths = t.paths();
    let c = direkt(&paths);
    let vorher = zeile(&c, id).unwrap().0;
    let p = preset_direkt(&paths, "Look", &look());
    batch_async(&cat, &mut rest, vec![id], p, 1);
    hash_fertig(&cat, &mut rest, &c, id);
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    let (state, _, _, prov) = zeile(&c, id).unwrap();
    assert_eq!((state, prov), (vorher, 0));
    assert_eq!(bild_text(&c, id, "sidecar_state"), "ok");
    ohne_fehler(&rest);
    ende(cat, &frei);
}

/// Rueckgaengig vor dem Hash: der fremde Stand kommt vorlaeufig zurueck, die
/// App schreibt ihn (Signatur gestempelt). Der Hash danach verwirft ihn
/// trotzdem (gemerkter Fingerabdruck, nicht die neu geschriebene Datei) und
/// merkt Lumens eigene Datei zum Loeschen vor.
#[test]
fn hash_nach_undo_verwirft_fremden_stand() {
    let t = TempDir::new("batch-undo-prov-spaet");
    let (cat, mut rest, id, _, _, frei) = vorlaeufig(&t, Some([0xab; 32]));
    let paths = t.paths();
    let c = direkt(&paths);
    let p = preset_direkt(&paths, "Look", &look());
    batch_async(&cat, &mut rest, vec![id], p, 1);
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    assert_eq!(zeile(&c, id).unwrap().3, 1);
    cat.sidecar_written(
        id,
        version(&paths, id),
        platte(9),
        "2026-12-15T10:00:00.000Z".into(),
    );
    cat.__writer_barrier();
    rest.clear();
    hash_fertig(&cat, &mut rest, &c, id);
    let weg = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { id, sha256, .. } => Some((*id, *sha256)),
        _ => None,
    });
    assert_eq!(weg, (id, [9u8; 32]));
    assert_eq!(zeile(&c, id), None);
    assert_eq!(bild_text(&c, id, "sidecar_state"), "mismatch");
    assert_eq!(zahl(&c, "SELECT count(*) FROM pending_writes"), 0);
    ohne_fehler(&rest);
    ende(cat, &frei);
}

// ------------------------------------------------------------ Abschluss-Review Nachlauf catalog

/// Nachlauf catalog 1: Bild mit Stand (Revision 5), Batch (6), Rueckgaengig
/// (7), erst danach meldet die App die Batch-Datei (`savedAt` nach dem
/// Rueckgaengig). Die veraltete Datei wird dauerhaft zum Loeschen
/// vorgemerkt; nach einem Absturz vor dem Loeschen uebernimmt der Abgleich
/// sie nicht, der wiederhergestellte Stand bleibt.
#[test]
fn veraltete_datei_bei_vorhandenem_stand_bleibt_nach_absturz_gesperrt() {
    let t = TempDir::new("batch-veraltet-stand");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let paths = t.paths();
    let id = ids[0];
    let foto = t.0.join("fotos").join("a.jpg");
    let mut vorher = beispiel::beispiel().edit_state;
    vorher.adjustments.exposure = 0.1;
    edit_mit_revision(&direkt(&paths), id, &vorher, 5, 0);
    let p = preset_direkt(&paths, "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    let alt = version(&paths, id);
    assert_eq!(alt.revision, 6);
    let mut datei = begleit(&foto, 0.0, "2099-01-01T00:00:00.000Z");
    datei.edit_state = zeile(&direkt(&paths), id).unwrap().0;
    let bytes = schreib_begleit(&foto, &datei);
    let sig = DiskState {
        len: bytes.len() as u64,
        mtime: None,
        sha256: sha(&bytes),
    };
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    cat.sidecar_written(id, alt, sig, datei.saved_at.clone());
    let weg = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { id, sha256, .. } => Some((*id, *sha256)),
        _ => None,
    });
    assert_eq!(weg, (id, sha(&bytes)));
    cat.__writer_barrier();
    assert_eq!(
        wert::<i64>(&paths, "SELECT count(*) FROM pending_deletes"),
        1,
        "veraltete Datei dauerhaft vorgemerkt"
    );
    // Absturz: die App hat nicht geloescht.
    cat.shutdown();
    let (cat, _fake, rest) = katalog(&t, Vec::new());
    cat.__check_sidecars(vec![id]);
    let (state, rev, _, _) = zeile(&direkt(&paths), id).unwrap();
    assert_eq!(state, vorher, "wiederhergestellter Stand bleibt");
    assert_eq!(rev, 7);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Nachlauf catalog 2 (Ablauf des Befunds, behoben mit R2 catalog 2):
/// fremder vorlaeufiger Stand, Batch, Batch-Datei gestempelt, Rueckgaengig
/// (Hash noch offen), Neuversuch gestempelt, dann Hash. Das Urteil kommt aus
/// dem gemerkten Fingerabdruck: verworfen (`mismatch`), Lumens eigene Datei
/// zum Loeschen vorgemerkt.
#[test]
fn gestempelte_batch_datei_bestaetigt_fremden_stand_nicht() {
    let t = TempDir::new("batch-prov-gestempelt");
    let (cat, mut rest, id, _, _, frei) = vorlaeufig(&t, Some([0xab; 32]));
    let paths = t.paths();
    let c = direkt(&paths);
    let p = preset_direkt(&paths, "Look", &look());
    batch_async(&cat, &mut rest, vec![id], p, 1);
    cat.sidecar_written(
        id,
        version(&paths, id),
        platte(8),
        "2026-12-15T10:00:00.000Z".into(),
    );
    cat.__writer_barrier();
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    assert_eq!(zeile(&c, id).unwrap().3, 1, "vorlaeufig zurueck");
    cat.sidecar_written(
        id,
        version(&paths, id),
        platte(9),
        "2026-12-15T10:00:01.000Z".into(),
    );
    cat.__writer_barrier();
    rest.clear();
    hash_fertig(&cat, &mut rest, &c, id);
    warte_db(&cat, &mut rest, || zeile(&c, id).is_none());
    assert_eq!(bild_text(&c, id, "sidecar_state"), "mismatch");
    assert_eq!(zahl(&c, "SELECT count(*) FROM pending_writes"), 0);
    let gemerkt: Vec<u8> = c
        .query_row(
            "SELECT sha256 FROM pending_deletes WHERE image_id = ?1",
            [id.0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(gemerkt, vec![9u8; 32]);
    ohne_fehler(&rest);
    ende(cat, &frei);
}

/// Nachlauf catalog 3: Rueckgaengig merkt die Batch-Datei zum Loeschen vor,
/// das Loeschen bleibt aus (Volume offline, schreibgeschuetzt). „Entfernen“
/// nimmt das Bild aus dem Katalog, die Vormerkung bleibt (nach Ort). Ein
/// neuer Import desselben Fotos uebernimmt die Datei nicht; die Vormerkung
/// gehoert dann dem neuen Bild.
#[test]
fn undo_sperre_ueberlebt_entfernen_und_neuen_import() {
    let t = TempDir::new("batch-undo-entfernen-import");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let paths = t.paths();
    let p = preset_direkt(&paths, "Look", &look());
    batch_async(&cat, &mut rest, ids.clone(), p, 1);
    let foto = t.0.join("fotos").join("a.jpg");
    let mut datei = begleit(&foto, 0.5, "2099-01-01T00:00:00.000Z");
    datei.edit_state = zeile(&direkt(&paths), ids[0]).unwrap().0;
    let bytes = schreib_begleit(&foto, &datei);
    let sig = DiskState {
        len: bytes.len() as u64,
        mtime: None,
        sha256: sha(&bytes),
    };
    cat.sidecar_written(ids[0], version(&paths, ids[0]), sig, datei.saved_at.clone());
    assert_eq!(undo_async(&cat, &mut rest, 2), Ok(1));
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { .. } => Some(()),
        _ => None,
    });
    cat.remove_images(ids.clone(), 3);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::ImagesRemoved(i) if *i == ids => Some(()),
        _ => None,
    });
    import(&cat, &mut rest, &t.0.join("fotos"));
    let neu = id_von(&paths, "a.jpg");
    assert_ne!(neu, ids[0]);
    cat.__check_sidecars(vec![neu]);
    let c = direkt(&paths);
    assert_eq!(zeile(&c, neu), None, "Batch-Datei nicht zurueckgeholt");
    let gemerkt: Vec<u8> = c
        .query_row(
            "SELECT sha256 FROM pending_deletes WHERE image_id = ?1",
            [neu.0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(gemerkt, sha(&bytes).to_vec());
    ohne_fehler(&rest);
    cat.shutdown();
}

// ------------------------------------------------------------ Abschluss-Review Nachlauf 2 catalog

/// Batch auf `a.jpg` (Ordner `fotos`), Batch-Datei geschrieben und
/// gestempelt, Rueckgaengig; die App loescht nicht (Volume offline,
/// schreibgeschuetzt). Liefert Bild, Bytes der Batch-Datei und die Version
/// des Batch-Stands.
fn undo_ohne_loeschen(
    t: &TempDir,
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    id: ImageId,
) -> (Vec<u8>, EditVersion) {
    let paths = t.paths();
    let p = preset_direkt(&paths, "Look", &look());
    batch_async(cat, rest, vec![id], p, 1);
    let foto = t.0.join("fotos").join("a.jpg");
    let mut datei = begleit(&foto, 0.5, "2099-01-01T00:00:00.000Z");
    datei.edit_state = zeile(&direkt(&paths), id).unwrap().0;
    let bytes = schreib_begleit(&foto, &datei);
    let sig = DiskState {
        len: bytes.len() as u64,
        mtime: None,
        sha256: sha(&bytes),
    };
    let batch = version(&paths, id);
    cat.sidecar_written(id, batch, sig, datei.saved_at.clone());
    assert_eq!(undo_async(cat, rest, 2), Ok(1));
    let weg = warte(cat, rest, |e| match e {
        CatalogEvent::SidecarObsolete { id, sha256, .. } => Some((*id, *sha256)),
        _ => None,
    });
    assert_eq!(weg, (id, sha(&bytes)));
    (bytes, batch)
}

fn vormerkungen(c: &Connection, id: ImageId) -> Vec<Vec<u8>> {
    c.prepare("SELECT sha256 FROM pending_deletes WHERE image_id = ?1 ORDER BY sha256")
        .unwrap()
        .query_map([id.0], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Nachlauf 2 catalog 3: eine spaete Meldung einer anderen ueberholten
/// Datei desselben Bildes (z. B. Ausweichordner) verdraengt die offene
/// Vormerkung der Batch-Datei nicht. Meldet die App die zweite als erledigt,
/// bleibt die Batch-Datei gesperrt.
#[test]
fn veraltete_meldung_verdraengt_aeltere_vormerkung_nicht() {
    let t = TempDir::new("batch-zwei-vormerkungen");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let paths = t.paths();
    let id = ids[0];
    let (bytes, batch) = undo_ohne_loeschen(&t, &cat, &mut rest, id);
    cat.sidecar_written(id, batch, platte(9), "2026-12-15T10:00:01.000Z".into());
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { sha256, .. } if *sha256 == [9; 32] => Some(()),
        _ => None,
    });
    cat.__writer_barrier();
    let c = direkt(&paths);
    let mut beide = vec![vec![9u8; 32], sha(&bytes).to_vec()];
    beide.sort();
    assert_eq!(vormerkungen(&c, id), beide, "beide Dateien vorgemerkt");
    cat.sidecar_delete_done(id, [9; 32]);
    cat.__writer_barrier();
    cat.__check_sidecars(vec![id]);
    assert_eq!(zeile(&c, id), None, "Batch-Datei nicht zurueckgeholt");
    assert_eq!(vormerkungen(&c, id), vec![sha(&bytes).to_vec()]);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Nachlauf 2 catalog 1: Vormerkungen entfernter Bilder verfallen beim
/// sauberen Schliessen nach `REMOVED_DELETE_TTL_MS` (ab dem Entfernen);
/// juengere bleiben.
#[test]
fn entfernte_vormerkung_verfaellt_beim_schliessen() {
    use lumen_catalog::pending::REMOVED_DELETE_TTL_MS;
    let t = TempDir::new("batch-entfernt-verfall");
    let (cat, _rest, _ids) = katalog_mit(&t, &["a.jpg"]);
    cat.shutdown();
    let paths = t.paths();
    let c = direkt(&paths);
    let vol: i64 = c
        .query_row("SELECT id FROM volumes ORDER BY id LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    let jetzt = jetzt_ms();
    c.execute(
        "INSERT INTO removed_pending_deletes
           (volume_id, rel_path, file_name, sha256, created_at, removed_at)
         VALUES (?1, 'alt', 'a.jpg', ?2, 0, ?3), (?1, 'jung', 'a.jpg', ?2, 0, ?4)",
        params![
            vol,
            &[1u8; 32][..],
            jetzt - REMOVED_DELETE_TTL_MS - 60_000,
            jetzt - 60_000
        ],
    )
    .unwrap();
    drop(c);
    let (cat, _fake, rest) = katalog(&t, Vec::new());
    ohne_fehler(&rest);
    cat.shutdown();
    let c = direkt(&paths);
    let rel: Vec<String> = c
        .prepare("SELECT rel_path FROM removed_pending_deletes ORDER BY rel_path")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rel, vec!["jung".to_owned()]);
}

/// Nachlauf 2 catalog 1 + 2: der Ordner wurde verschoben, waehrend Lumen
/// nicht lief (die Batch-Datei wandert mit). „Entfernen“ des alten Ordners,
/// Import am neuen Ort: die Vormerkung folgt der Datei (gleiche SHA-256),
/// die Datei wird nicht uebernommen, und das Loeschen geht sofort an die
/// App (nicht erst beim naechsten Start).
#[test]
fn undo_sperre_folgt_verschobenem_ordner() {
    let t = TempDir::new("batch-undo-verschoben");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let paths = t.paths();
    let (bytes, _) = undo_ohne_loeschen(&t, &cat, &mut rest, ids[0]);
    cat.shutdown();
    std::fs::rename(t.0.join("fotos"), t.0.join("neu")).unwrap();
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let wurzel: i64 = wert(&paths, "SELECT id FROM folders WHERE is_root = 1");
    let vor = jetzt_ms();
    cat.remove_folder(lumen_catalog::FolderId(wurzel), 3);
    let ok = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::MetaDone { req: 3, result } => Some(result.clone()),
        _ => None,
    });
    assert_eq!(ok, Ok(()));
    let nach = jetzt_ms();
    let removed_at: i64 = wert(&paths, "SELECT removed_at FROM removed_pending_deletes");
    assert!(
        (vor - 1_000..=nach + 1_000).contains(&removed_at),
        "{vor} <= {removed_at} <= {nach}"
    );
    rest.clear();
    import(&cat, &mut rest, &t.0.join("neu"));
    let neu = id_von(&paths, "a.jpg");
    assert_ne!(neu, ids[0]);
    let (photo, gemeldet) = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete {
            id, photo, sha256, ..
        } if *id == neu => Some((photo.clone(), *sha256)),
        _ => None,
    });
    assert!(photo.ends_with("neu/a.jpg"), "{photo:?}");
    assert_eq!(gemeldet, sha(&bytes));
    cat.__check_sidecars(vec![neu]);
    let c = direkt(&paths);
    assert_eq!(zeile(&c, neu), None, "Batch-Datei nicht zurueckgeholt");
    assert_eq!(vormerkungen(&c, neu), vec![sha(&bytes).to_vec()]);
    assert_eq!(zahl(&c, "SELECT count(*) FROM removed_pending_deletes"), 0);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Nachlauf 2 catalog 2: ein neu importiertes Bild uebernimmt die
/// Vormerkung an demselben Ort (Trigger); das Loeschen der Batch-Datei geht
/// sofort an die App, nicht erst beim naechsten Start.
#[test]
fn uebernommene_vormerkung_meldet_loeschen_sofort() {
    let t = TempDir::new("batch-uebernahme-sofort");
    let (cat, mut rest, ids) = katalog_mit(&t, &["a.jpg"]);
    let paths = t.paths();
    let (bytes, _) = undo_ohne_loeschen(&t, &cat, &mut rest, ids[0]);
    cat.remove_images(ids.clone(), 3);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::ImagesRemoved(i) if *i == ids => Some(()),
        _ => None,
    });
    rest.clear();
    import(&cat, &mut rest, &t.0.join("fotos"));
    let neu = id_von(&paths, "a.jpg");
    let gemeldet = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::SidecarObsolete { id, sha256, .. } if *id == neu => Some(*sha256),
        _ => None,
    });
    assert_eq!(gemeldet, sha(&bytes));
    ohne_fehler(&rest);
    cat.shutdown();
}
