//! Begleitdatei `.lumen` ↔ Katalog (Plan N6 Task 9, Spec „Begleitdatei
//! `.lumen` und Katalog“): Import-Tabelle (Phase 2), Fingerabdruck nach dem
//! Hash, Ausweichordner, Waisen (A19), externe Aenderung, Karten (A47),
//! eigene Schreibvorgaenge (A61), `pending_writes` und Neuversuch.
//!
//! Beispieldatei aus `lumen-sidecar/tests/common` (Spec-Beispiel).

#[path = "../../lumen-sidecar/tests/common/mod.rs"]
mod beispiel;
mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::own_writes::{OWN_WRITE_TTL_MS, OwnWrites};
use lumen_catalog::pending::ReconcileReason;
use lumen_catalog::sidecar_sync::{
    HashVerdict, ImportSidecar, Winner, after_hash, classify, external_change, index_fallback,
};
use lumen_catalog::{Catalog, CatalogPaths, EditVersion, ImageId, VolumeInfo, VolumeKind};
use lumen_core::edit_state::ImageEditState;
use lumen_sidecar::{Fingerprint, SidecarFile, SidecarStore, beside_path};
use sha2::{Digest, Sha256};

// ------------------------------------------------------------ Helfer

fn sha(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Begleitdatei fuer `photo` (Groesse und Fingerabdruck des Fotos), Stand mit
/// Belichtung `exposure`, `savedAt` = `saved_at`.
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

fn zustand(paths: &CatalogPaths, name: &str) -> String {
    direkt(paths)
        .query_row(
            "SELECT sidecar_state FROM images WHERE file_name = ?1",
            [name],
            |r| r.get(0),
        )
        .unwrap()
}

/// Bearbeitung eines Bildes: Stand, Revision, provisional.
fn bearbeitung(paths: &CatalogPaths, name: &str) -> Option<(ImageEditState, i64, bool)> {
    use rusqlite::OptionalExtension;
    direkt(paths)
        .query_row(
            "SELECT e.state_json, e.revision, e.provisional FROM edits e
             JOIN images i ON i.id = e.image_id WHERE i.file_name = ?1",
            [name],
            |r| {
                let json: String = r.get(0)?;
                Ok((
                    serde_json::from_str(&json).unwrap(),
                    r.get(1)?,
                    r.get::<_, i64>(2)? != 0,
                ))
            },
        )
        .optional()
        .unwrap()
}

/// Signaturspalten der Bearbeitung.
fn signatur(paths: &CatalogPaths, name: &str) -> (Option<String>, Option<i64>, Option<Vec<u8>>) {
    direkt(paths)
        .query_row(
            "SELECT e.sidecar_saved_at, e.sidecar_len, e.sidecar_sha256 FROM edits e
             JOIN images i ON i.id = e.image_id WHERE i.file_name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

fn pending_zahl(paths: &CatalogPaths) -> i64 {
    wert(
        paths,
        "SELECT count(*) FROM pending_writes WHERE kind = 'sidecar'",
    )
}

fn import(cat: &Catalog, rest: &mut Vec<CatalogEvent>, root: &Path) {
    let job = cat.import_folder(root.to_path_buf());
    let (_, s) = job_ende(cat, rest, job);
    assert!(!s.cancelled, "{s:?}");
}

/// Wartet auf ein `PendingWrites`-Ereignis.
fn pending_ereignis(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
) -> Vec<(ImageId, PathBuf, ImageEditState, EditVersion)> {
    warte(cat, rest, |e| match e {
        CatalogEvent::PendingWrites { sidecar } => Some(sidecar.clone()),
        _ => None,
    })
}

/// Sammelt `dauer` lang Ereignisse und zaehlt `PendingWrites`.
fn pending_ereignisse_in(cat: &Catalog, rest: &mut Vec<CatalogEvent>, dauer: Duration) -> usize {
    let ende = Instant::now() + dauer;
    while Instant::now() < ende {
        rest.extend(cat.poll());
        std::thread::sleep(Duration::from_millis(5));
    }
    let n = rest
        .iter()
        .filter(|e| matches!(e, CatalogEvent::PendingWrites { .. }))
        .count();
    rest.retain(|e| !matches!(e, CatalogEvent::PendingWrites { .. }));
    n
}

/// Wechseldatentraeger unter `<temp>/usb` (dort hasht der Hash-Job nicht
/// automatisch, `provisional` bleibt stehen).
fn usb(t: &TempDir) -> VolumeInfo {
    std::fs::create_dir_all(t.0.join("usb")).unwrap();
    volume("uuid:usb:/", &t.0.join("usb"), VolumeKind::Removable)
}

/// Inventar eines Ordners (rekursiv): Name, Groesse, mtime, SHA-256.
fn inventar(dir: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime, [u8; 32])> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                stack.push(p);
            } else {
                out.push((
                    p.clone(),
                    m.len(),
                    m.modified().unwrap(),
                    sha(&std::fs::read(&p).unwrap()),
                ));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

// ------------------------------------------------- Import-Tabelle (Phase 2)

#[test]
fn ohne_datei() {
    let t = TempDir::new("sc-ohne");
    let root = t.0.join("fotos");
    datei(&root.join("a.jpg"), &jpeg());
    assert_eq!(
        classify(&lumen_sidecar::load(&root.join("a.jpg"), None), 1),
        ImportSidecar::None
    );
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    assert_eq!(bearbeitung(&t.paths(), "a.jpg"), None);
    assert_eq!(zustand(&t.paths(), "a.jpg"), "none");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn ok_groesse_gleich_provisional() {
    let t = TempDir::new("sc-ok");
    let root = t.0.join("usb").join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let f = begleit(&foto, 0.42, "2026-11-30T14:03:12.345Z");
    let bytes = schreib_begleit(&foto, &f);
    let geladen = lumen_sidecar::load(&foto, None);
    match classify(&geladen, jpeg().len() as u64) {
        ImportSidecar::Take {
            state,
            sig,
            saved_at,
            fingerprint,
        } => {
            assert_eq!(state, f.edit_state);
            assert_eq!(fingerprint, sha(&jpeg()));
            assert_eq!(sig.len, bytes.len() as u64);
            assert_eq!(sig.sha256, sha(&bytes));
            assert_eq!(saved_at, f.saved_at);
        }
        other => panic!("{other:?}"),
    }
    let (cat, _fake, mut rest) = katalog(&t, vec![usb(&t)]);
    import(&cat, &mut rest, &root);
    let (state, revision, provisional) = bearbeitung(&t.paths(), "a.jpg").expect("uebernommen");
    assert_eq!(state, f.edit_state);
    assert_eq!(revision, 1);
    assert!(provisional, "Fingerabdruck noch nicht geprueft");
    let (saved, len, s) = signatur(&t.paths(), "a.jpg");
    assert_eq!(saved.as_deref(), Some(f.saved_at.as_str()));
    assert_eq!(len, Some(bytes.len() as i64));
    assert_eq!(s.as_deref(), Some(&sha(&bytes)[..]));
    assert_eq!(zustand(&t.paths(), "a.jpg"), "ok");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn groesse_verschieden_mismatch() {
    let t = TempDir::new("sc-groesse");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let mut f = begleit(&foto, 0.42, "2026-11-30T14:03:12.345Z");
    f.image.size += 1;
    schreib_begleit(&foto, &f);
    assert_eq!(
        classify(&lumen_sidecar::load(&foto, None), jpeg().len() as u64),
        ImportSidecar::Mismatch
    );
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    assert_eq!(bearbeitung(&t.paths(), "a.jpg"), None);
    assert_eq!(zustand(&t.paths(), "a.jpg"), "mismatch");
    cat.shutdown();
}

#[test]
fn neuere_version_nie_angefasst() {
    let t = TempDir::new("sc-neuer");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let mut v = beispiel::beispiel_json();
    v["lumenSidecar"] = serde_json::json!(2);
    v["editState"]["kuenftig"] = serde_json::json!(true);
    let bytes = beispiel::bytes(&v);
    std::fs::write(beside_path(&foto), &bytes).unwrap();
    assert_eq!(
        classify(&lumen_sidecar::load(&foto, None), 1),
        ImportSidecar::Newer
    );
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    assert_eq!(bearbeitung(&t.paths(), "a.jpg"), None);
    assert_eq!(zustand(&t.paths(), "a.jpg"), "newer");
    // Auch ein gescheiterter Schreibversuch erzeugt keinen Neuversuch.
    let id = id_von(&t.paths(), "a.jpg");
    cat.upsert_edit(id, &stand(0.3), jetzt_ms(), None, 1);
    cat.sidecar_failed(id);
    cat.__writer_barrier();
    assert_eq!(pending_zahl(&t.paths()), 0);
    cat.__check_sidecars(vec![id]);
    cat.__writer_barrier();
    assert_eq!(std::fs::read(beside_path(&foto)).unwrap(), bytes);
    assert_eq!(zustand(&t.paths(), "a.jpg"), "newer");
    cat.shutdown();
    assert_eq!(std::fs::read(beside_path(&foto)).unwrap(), bytes);
}

#[test]
fn defekt_corrupt() {
    let t = TempDir::new("sc-defekt");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    std::fs::write(beside_path(&foto), b"{ kaputt").unwrap();
    assert_eq!(
        classify(&lumen_sidecar::load(&foto, None), 1),
        ImportSidecar::Corrupt
    );
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    assert_eq!(bearbeitung(&t.paths(), "a.jpg"), None);
    assert_eq!(zustand(&t.paths(), "a.jpg"), "corrupt");
    assert_eq!(std::fs::read(beside_path(&foto)).unwrap(), b"{ kaputt");
    cat.shutdown();
}

/// Nicht lesbar: an Stelle der Datei liegt ein Ordner (keine regulaere
/// Datei, `lumen-sidecar` meldet `Unreadable`; geht ohne Rechte-Tricks auf
/// allen Plattformen und auch als root).
#[test]
fn unlesbar() {
    let t = TempDir::new("sc-unlesbar");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    std::fs::create_dir_all(beside_path(&foto)).unwrap();
    assert_eq!(
        classify(&lumen_sidecar::load(&foto, None), 1),
        ImportSidecar::Unreadable
    );
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    assert_eq!(bearbeitung(&t.paths(), "a.jpg"), None);
    assert_eq!(zustand(&t.paths(), "a.jpg"), "unreadable");
    cat.shutdown();
}

// ------------------------------------------------------- nach dem Hash

#[test]
fn fingerabdruck_bestaetigt() {
    assert_eq!(after_hash(Some([7; 32]), [7; 32]), HashVerdict::Confirm);
    assert_eq!(after_hash(Some([7; 32]), [8; 32]), HashVerdict::Drop);
    assert_eq!(after_hash(None, [8; 32]), HashVerdict::Confirm);
    let t = TempDir::new("sc-fp-ok");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let f = begleit(&foto, 0.42, "2026-11-30T14:03:12.345Z");
    schreib_begleit(&foto, &f);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    warte_db(&cat, &mut rest, || {
        bearbeitung(&t.paths(), "a.jpg").is_some_and(|(_, _, p)| !p)
    });
    let (state, revision, _) = bearbeitung(&t.paths(), "a.jpg").unwrap();
    assert_eq!(state, f.edit_state);
    assert_eq!(revision, 1);
    assert_eq!(zustand(&t.paths(), "a.jpg"), "ok");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn fingerabdruck_falsch_entfernt() {
    let t = TempDir::new("sc-fp-falsch");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let mut f = begleit(&foto, 0.42, "2026-11-30T14:03:12.345Z");
    f.image.fingerprint = Fingerprint([0xab; 32]);
    let bytes = schreib_begleit(&foto, &f);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    warte_db(&cat, &mut rest, || {
        zustand(&t.paths(), "a.jpg") == "mismatch"
    });
    assert_eq!(bearbeitung(&t.paths(), "a.jpg"), None);
    assert_eq!(
        wert::<String>(&t.paths(), "SELECT hash_state FROM images"),
        "done"
    );
    assert_eq!(std::fs::read(beside_path(&foto)).unwrap(), bytes);
    ohne_fehler(&rest);
    cat.shutdown();
}

// ------------------------------------------------- Ausweichordner, Waisen

#[test]
fn ausweichordner_neuerer_gewinnt() {
    let t = TempDir::new("sc-ausweich");
    let root = t.0.join("fotos");
    let a = root.join("a.jpg");
    let b = root.join("b.jpg");
    datei(&a, &jpeg());
    datei(&b, &jpeg());
    let data = t.paths().data_dir;
    lumen_sidecar::ensure_fallback_dir(&data).unwrap();
    // a: Ausweichdatei neuer -> sie gilt.
    schreib_begleit(&a, &begleit(&a, 0.1, "2026-11-30T10:00:00.000Z"));
    let mut fa = begleit(&a, 0.9, "2026-11-30T11:00:00.000Z");
    let ka = kanonisch(&a);
    fa.image.path = Some(ka.to_string_lossy().into_owned());
    let pa = lumen_sidecar::fallback_path(&ka, &data);
    std::fs::write(&pa, lumen_sidecar::to_bytes(&fa)).unwrap();
    // b: Gleichstand -> neben dem Foto.
    let neben = begleit(&b, 0.2, "2026-11-30T10:00:00.000Z");
    schreib_begleit(&b, &neben);
    let mut fb = begleit(&b, 0.8, "2026-11-30T10:00:00.000Z");
    let kb = kanonisch(&b);
    fb.image.path = Some(kb.to_string_lossy().into_owned());
    std::fs::write(
        lumen_sidecar::fallback_path(&kb, &data),
        lumen_sidecar::to_bytes(&fb),
    )
    .unwrap();
    // Fremde Datei im Ausweichordner (kein JSON): nicht im Index.
    std::fs::write(data.join("sidecars").join("fremd.lumen"), b"x").unwrap();

    let index = index_fallback(&data);
    assert_eq!(index.len(), 2, "{index:?}");
    assert_eq!(index.get(&ka), Some(&pa));

    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let (sa, _, _) = bearbeitung(&t.paths(), "a.jpg").unwrap();
    assert_eq!(sa.adjustments.exposure, 0.9);
    let (sb, _, _) = bearbeitung(&t.paths(), "b.jpg").unwrap();
    assert_eq!(sb, neben.edit_state);
    cat.shutdown();
}

#[test]
fn waise_per_fingerabdruck() {
    let t = TempDir::new("sc-waise");
    let root = t.0.join("fotos");
    let neu = root.join("neu.jpg");
    datei(&neu, &jpeg());
    // Foto wurde umbenannt: `alt.jpg.lumen` ohne `alt.jpg`.
    let mut f = begleit(&neu, 0.66, "2026-11-30T14:03:12.345Z");
    f.image.file_name = "alt.jpg".to_owned();
    let waise = root.join("alt.jpg.lumen");
    let bytes = lumen_sidecar::to_bytes(&f);
    std::fs::write(&waise, &bytes).unwrap();
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    warte_db(&cat, &mut rest, || {
        bearbeitung(&t.paths(), "neu.jpg").is_some()
    });
    let (state, _, provisional) = bearbeitung(&t.paths(), "neu.jpg").unwrap();
    assert_eq!(state, f.edit_state);
    assert!(!provisional, "per Inhalts-Hash zugeordnet");
    assert_eq!(std::fs::read(&waise).unwrap(), bytes, "Waise unberuehrt");
    ohne_fehler(&rest);
    cat.shutdown();
}

// ------------------------------------------------------ externe Aenderung

#[test]
fn externe_aenderung_datei_gewinnt() {
    assert_eq!(
        external_change("2026-11-30T10:00:00.001Z", 1_796_032_800_000),
        Winner::File
    );
    assert_eq!(
        external_change("2026-11-30T10:00:00.000Z", 1_796_032_800_000),
        Winner::Catalog
    );
    assert_eq!(external_change("kein Datum", 0), Winner::Catalog);
    let t = TempDir::new("sc-ext-datei");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    schreib_begleit(&foto, &begleit(&foto, 0.1, "2026-01-01T00:00:00.000Z"));
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    warte_db(&cat, &mut rest, || {
        bearbeitung(&t.paths(), "a.jpg").is_some_and(|(_, _, p)| !p)
    });
    let id = id_von(&t.paths(), "a.jpg");
    // Fremdes Programm schreibt eine neuere Datei.
    let neu = begleit(&foto, 0.5, "2099-01-01T00:00:00.000Z");
    let bytes = schreib_begleit(&foto, &neu);
    rest.clear();
    cat.__check_sidecars(vec![id]);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::ImagesChanged(ids) if ids.contains(&id) => Some(()),
        _ => None,
    });
    let (state, revision, _) = bearbeitung(&t.paths(), "a.jpg").unwrap();
    assert_eq!(state, neu.edit_state);
    assert_eq!(revision, 2);
    assert_eq!(
        signatur(&t.paths(), "a.jpg").2.as_deref(),
        Some(&sha(&bytes)[..])
    );
    assert_eq!(pending_zahl(&t.paths()), 0);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn externe_aenderung_katalog_gewinnt() {
    let t = TempDir::new("sc-ext-katalog");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    schreib_begleit(&foto, &begleit(&foto, 0.1, "2026-01-01T00:00:00.000Z"));
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    warte_db(&cat, &mut rest, || {
        bearbeitung(&t.paths(), "a.jpg").is_some()
    });
    let id = id_von(&t.paths(), "a.jpg");
    cat.upsert_edit(id, &stand(0.9), jetzt_ms(), Some(1), 7);
    // Aeltere fremde Datei: der Katalog gewinnt und schreibt sie neu.
    let alt = begleit(&foto, 0.2, "2020-01-01T00:00:00.000Z");
    let bytes = schreib_begleit(&foto, &alt);
    cat.__check_sidecars(vec![id]);
    cat.__writer_barrier();
    warte_db(&cat, &mut rest, || pending_zahl(&t.paths()) == 1);
    let (state, _, _) = bearbeitung(&t.paths(), "a.jpg").unwrap();
    assert_eq!(state, stand(0.9));
    assert_eq!(std::fs::read(beside_path(&foto)).unwrap(), bytes);
    rest.clear();
    cat.reconcile(ReconcileReason::Focus);
    let p = pending_ereignis(&cat, &mut rest);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].0, id);
    assert_eq!(p[0].1, kanonisch(&foto));
    assert_eq!(p[0].2, stand(0.9));
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn datei_geloescht_kein_konflikt() {
    let t = TempDir::new("sc-geloescht");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let f = begleit(&foto, 0.1, "2026-01-01T00:00:00.000Z");
    schreib_begleit(&foto, &f);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    warte_db(&cat, &mut rest, || {
        bearbeitung(&t.paths(), "a.jpg").is_some()
    });
    let id = id_von(&t.paths(), "a.jpg");
    std::fs::remove_file(beside_path(&foto)).unwrap();
    cat.__check_sidecars(vec![id]);
    cat.__writer_barrier();
    warte_db(&cat, &mut rest, || zustand(&t.paths(), "a.jpg") == "none");
    let (state, _, _) = bearbeitung(&t.paths(), "a.jpg").unwrap();
    assert_eq!(state, f.edit_state);
    assert_eq!(pending_zahl(&t.paths()), 0);
    assert!(!beside_path(&foto).exists(), "nicht sofort neu geschrieben");
    cat.reconcile(ReconcileReason::Focus);
    assert_eq!(
        pending_ereignisse_in(&cat, &mut rest, Duration::from_millis(300)),
        0
    );
    cat.shutdown();
}

// ------------------------------------------------------------ Karten, A47

#[test]
fn karten_volume_keine_pending_writes() {
    let t = TempDir::new("sc-karte");
    let karte = t.0.join("karte");
    let foto = karte.join("DCIM").join("100NIKON").join("a.jpg");
    datei(&foto, &jpeg());
    let mut kv = volume("uuid:karte:/", &karte, VolumeKind::Removable);
    kv.is_card = true;
    let feste = volume("uuid:test:/", &t.0, VolumeKind::Fixed);
    let (cat, fake, mut rest) = katalog(&t, vec![kv]);
    import(&cat, &mut rest, &karte);
    let id = id_von(&t.paths(), "a.jpg");
    // Online: gescheitertes Schreiben merkt nichts vor.
    cat.upsert_edit(id, &stand(0.4), jetzt_ms(), None, 1);
    cat.sidecar_failed(id);
    cat.__writer_barrier();
    assert_eq!(pending_zahl(&t.paths()), 0);
    // Offline: Bearbeitung erzeugt keinen Eintrag.
    fake.set(vec![feste.clone()]);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(v) if v.iter().any(|s| s.is_card && !s.online) => Some(()),
        _ => None,
    });
    cat.upsert_edit(id, &stand(0.5), jetzt_ms(), Some(1), 2);
    cat.__writer_barrier();
    assert_eq!(pending_zahl(&t.paths()), 0);
    ohne_fehler(&rest);
    cat.shutdown();
}

// --------------------------------------- Schreiben scheitert, Neuversuch

/// Simuliert die App: Ordner schreibgeschuetzt, kein Ausweichordner →
/// Schreiben scheitert → `sidecar_failed` → Eintrag; nach dem Freigeben
/// liefert der Neuversuch das Bild, `sidecar_written` raeumt auf.
#[cfg(unix)]
#[test]
fn schreibgeschuetzter_ordner_pending() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("SKIP schreibgeschuetzter_ordner_pending (root)");
        return;
    }
    let t = TempDir::new("sc-rw");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "a.jpg");
    cat.upsert_edit(id, &stand(0.3), jetzt_ms(), None, 1);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut store = SidecarStore::new(None);
    let mut file = begleit(&foto, 0.3, "2026-12-01T00:00:00.000Z");
    file.edit_state = stand(0.3);
    let r = store.write(&foto, &file, None);
    assert!(r.is_err(), "{r:?}");
    cat.sidecar_failed(id);
    cat.__writer_barrier();
    assert_eq!(pending_zahl(&t.paths()), 1);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
    rest.clear();
    cat.reconcile(ReconcileReason::Focus);
    let p = pending_ereignis(&cat, &mut rest);
    assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), vec![id]);
    // Der Store merkt sich den schreibgeschuetzten Ordner fuer seine
    // Lebenszeit (N3); die App schreibt den Neuversuch mit frischem Stand.
    drop(store);
    let mut store = SidecarStore::new(None);
    let w = store.write(&p[0].1, &file, None).unwrap();
    cat.sidecar_written(id, p[0].3, w.disk, file.saved_at.clone());
    cat.__writer_barrier();
    assert_eq!(pending_zahl(&t.paths()), 0);
    let (saved, len, s) = signatur(&t.paths(), "a.jpg");
    assert_eq!(saved.as_deref(), Some(file.saved_at.as_str()));
    assert_eq!(len, Some(w.disk.len as i64));
    assert_eq!(s.as_deref(), Some(&w.disk.sha256[..]));
    ohne_fehler(&rest);
    cat.shutdown();
}

#[cfg(windows)]
#[test]
fn schreibgeschuetzter_ordner_pending() {
    eprintln!("SKIP schreibgeschuetzter_ordner_pending (Windows)");
}

/// Windows: `C:\…` und `\\?\C:\…` (canonicalize) sind dieselbe Anmeldung,
/// Gross/Klein zaehlt nicht (Task 22, Windows-VM).
#[cfg(windows)]
#[test]
fn eigenes_schreiben_verbatim_pfad() {
    let own = OwnWrites::new();
    own.announce(PathBuf::from(r"C:\Fotos\a.jpg.lumen"), 10, [1; 32], 1_000);
    assert!(own.is_own(Path::new(r"\\?\C:\Fotos\a.jpg.lumen"), 10, [1; 32], 1_500));
    assert!(own.is_own(Path::new(r"c:\fotos\A.JPG.lumen"), 10, [1; 32], 1_500));
    own.announce(PathBuf::from(r"\\?\UNC\nas\f\b.xmp"), 5, [2; 32], 1_000);
    assert!(own.is_own(Path::new(r"\\nas\f\b.xmp"), 5, [2; 32], 1_500));
    assert!(!own.is_own(Path::new(r"C:\Fotos\b.jpg.lumen"), 10, [1; 32], 1_500));
}

#[test]
fn eigenes_schreiben_kein_abgleich() {
    let own = OwnWrites::new();
    let p = PathBuf::from("/x/a.jpg.lumen");
    own.announce(p.clone(), 10, [1; 32], 1_000);
    assert!(own.is_own(&p, 10, [1; 32], 1_000 + OWN_WRITE_TTL_MS));
    assert!(!own.is_own(&p, 10, [2; 32], 1_500), "anderer Inhalt");
    assert!(!own.is_own(&p, 11, [1; 32], 1_500), "andere Laenge");
    assert!(!own.is_own(Path::new("/x/b.jpg.lumen"), 10, [1; 32], 1_500));
    assert!(
        !own.is_own(&p, 10, [1; 32], 1_001 + OWN_WRITE_TTL_MS),
        "verfallen"
    );

    // Im Katalog: angekuendigtes eigenes Schreiben loest keinen Abgleich aus.
    let t = TempDir::new("sc-eigen");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "a.jpg");
    cat.upsert_edit(id, &stand(0.7), jetzt_ms(), None, 1);
    cat.__writer_barrier();
    let mut file = begleit(&foto, 0.7, "2020-01-01T00:00:00.000Z");
    file.edit_state = stand(0.7);
    let bytes = lumen_sidecar::to_bytes(&file);
    cat.own_writes().announce(
        beside_path(&foto),
        bytes.len() as u64,
        sha(&bytes),
        jetzt_ms(),
    );
    std::fs::write(beside_path(&foto), &bytes).unwrap();
    cat.__check_sidecars(vec![id]);
    cat.__writer_barrier();
    std::thread::sleep(Duration::from_millis(100));
    cat.__writer_barrier();
    assert_eq!(pending_zahl(&t.paths()), 0, "kein Abgleich");
    assert_eq!(zustand(&t.paths(), "a.jpg"), "none");
    assert_eq!(signatur(&t.paths(), "a.jpg").2, None);
    // Ohne Ankuendigung waere es eine Fremdaenderung (Katalog neuer).
    std::fs::write(
        beside_path(&foto),
        lumen_sidecar::to_bytes(&{
            let mut g = file.clone();
            g.writer = "Fremd 1.0".to_owned();
            g
        }),
    )
    .unwrap();
    cat.__check_sidecars(vec![id]);
    warte_db(&cat, &mut rest, || pending_zahl(&t.paths()) == 1);
    cat.shutdown();
}

/// JPEG-Decoder, der Phase 2 vor dem Lesen der Metadaten (und damit vor dem
/// Lesen der Begleitdatei) anhaelt, bis das Tor offen ist.
struct Tor(std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);

impl lumen_raw::Decoder for Tor {
    fn id(&self) -> &str {
        "tor"
    }
    fn probe(&self, head: &[u8], ext: &str) -> lumen_raw::Claim {
        lumen_raw::ImageDecoder.probe(head, ext)
    }
    fn embedded_preview(
        &self,
        src: &lumen_raw::RawSource,
        min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, lumen_raw::RawError> {
        lumen_raw::ImageDecoder.embedded_preview(src, min_long_edge)
    }
    fn read_meta(
        &self,
        src: &lumen_raw::RawSource,
        cx: &lumen_raw::TaskCx,
    ) -> Result<lumen_raw::RawMeta, lumen_raw::RawError> {
        let (offen, signal) = &*self.0;
        let g = offen.lock().unwrap();
        drop(signal.wait_timeout_while(g, WARTEN, |o| !*o).unwrap());
        lumen_raw::ImageDecoder.read_meta(src, cx)
    }
    fn decode(
        &self,
        src: &lumen_raw::RawSource,
        mode: lumen_raw::DecodeMode,
        cx: &lumen_raw::TaskCx,
        out: &mut dyn lumen_raw::ImageSink,
    ) -> Result<lumen_raw::RawMeta, lumen_raw::RawError> {
        lumen_raw::ImageDecoder.decode(src, mode, cx, out)
    }
}

/// Bearbeitung waehrend des Imports: Phase 2 liest die eben von Lumen selbst
/// geschriebene Begleitdatei. Kein Abgleich, kein Neuversuch (sonst schriebe
/// die App dieselbe Datei noch einmal).
#[test]
fn eigenes_schreiben_waehrend_phase_2() {
    let t = TempDir::new("sc-eigen-p2");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let tor = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let mut reg = lumen_raw::DecoderRegistry::empty();
    reg.register(std::sync::Arc::new(Tor(tor.clone())), 0);
    cat.__set_decoders(reg);
    let job = cat.import_folder(root.clone());
    warte_db(&cat, &mut rest, || {
        wert::<i64>(&t.paths(), "SELECT count(*) FROM images") == 1
    });
    let id = id_von(&t.paths(), "a.jpg");
    cat.upsert_edit(id, &stand(0.7), jetzt_ms(), None, 1);
    cat.__writer_barrier();
    let file = begleit(&foto, 0.7, "2020-01-01T00:00:00.000Z");
    let bytes = lumen_sidecar::to_bytes(&file);
    cat.own_writes().announce(
        beside_path(&foto),
        bytes.len() as u64,
        sha(&bytes),
        jetzt_ms(),
    );
    std::fs::write(beside_path(&foto), &bytes).unwrap();
    // Der Import ist sicher noch nicht an der Begleitdatei vorbei.
    assert_eq!(
        wert::<i64>(
            &t.paths(),
            "SELECT count(*) FROM images WHERE meta_state = 'done'"
        ),
        0
    );
    *tor.0.lock().unwrap() = true;
    tor.1.notify_all();
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.failed, 0, "{s:?}");
    assert_eq!(
        wert::<i64>(
            &t.paths(),
            "SELECT count(*) FROM images WHERE meta_state = 'done'"
        ),
        1
    );
    assert_eq!(pending_zahl(&t.paths()), 0, "kein Abgleich");
    assert_eq!(zustand(&t.paths(), "a.jpg"), "none");
    assert_eq!(signatur(&t.paths(), "a.jpg").2, None);
    let (state, revision, _) = bearbeitung(&t.paths(), "a.jpg").unwrap();
    assert_eq!((state, revision), (stand(0.7), 1));
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Gegenstueck: Bild gleich nach dem Schreiben entfernt und neu importiert.
/// Der Katalog hat keine Bearbeitung mehr, die eigene Datei bringt sie zurueck.
#[test]
fn eigenes_schreiben_neu_importiert_wird_uebernommen() {
    let t = TempDir::new("sc-eigen-neu");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "a.jpg");
    cat.upsert_edit(id, &stand(0.7), jetzt_ms(), None, 1);
    cat.remove_images(vec![id], 2);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::MetaDone { req: 2, .. } => Some(()),
        _ => None,
    });
    assert_eq!(wert::<i64>(&t.paths(), "SELECT count(*) FROM images"), 0);
    let file = begleit(&foto, 0.7, "2026-12-01T00:00:00.000Z");
    let bytes = lumen_sidecar::to_bytes(&file);
    cat.own_writes().announce(
        beside_path(&foto),
        bytes.len() as u64,
        sha(&bytes),
        jetzt_ms(),
    );
    std::fs::write(beside_path(&foto), &bytes).unwrap();
    import(&cat, &mut rest, &root);
    let (state, _, _) = bearbeitung(&t.paths(), "a.jpg").expect("Bearbeitung uebernommen");
    assert_eq!(state, file.edit_state);
    assert_eq!(zustand(&t.paths(), "a.jpg"), "ok");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn pending_neuversuch_start() {
    let t = TempDir::new("sc-start");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    {
        let (cat, _fake, mut rest) = katalog(&t, Vec::new());
        import(&cat, &mut rest, &root);
        let id = id_von(&t.paths(), "a.jpg");
        cat.upsert_edit(id, &stand(0.25), jetzt_ms(), None, 1);
        cat.sidecar_failed(id);
        cat.__writer_barrier();
        assert_eq!(pending_zahl(&t.paths()), 1);
        cat.shutdown();
    }
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let p = pending_ereignis(&cat, &mut rest);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].0, id_von(&t.paths(), "a.jpg"));
    assert_eq!(p[0].1, kanonisch(&foto));
    assert_eq!(p[0].2, stand(0.25));
    cat.shutdown();
}

#[test]
fn pending_sidecar_nach_volume_online() {
    let t = TempDir::new("sc-online");
    let root = t.0.join("usb").join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let u = usb(&t);
    let feste = volume("uuid:test:/", &t.0, VolumeKind::Fixed);
    let (cat, fake, mut rest) = katalog(&t, vec![u.clone()]);
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "a.jpg");
    fake.set(vec![feste.clone()]);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(v) if v.iter().any(|s| !s.online) => Some(()),
        _ => None,
    });
    cat.upsert_edit(id, &stand(0.35), jetzt_ms(), None, 1);
    cat.__writer_barrier();
    assert_eq!(pending_zahl(&t.paths()), 1);
    assert_eq!(
        pending_ereignisse_in(&cat, &mut rest, Duration::from_millis(200)),
        0,
        "offline: kein Neuversuch"
    );
    fake.set(vec![feste, u]);
    let p = pending_ereignis(&cat, &mut rest);
    assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), vec![id]);
    assert_eq!(p[0].1, kanonisch(&foto));
    assert_eq!(
        pending_ereignisse_in(&cat, &mut rest, Duration::from_millis(300)),
        0,
        "genau ein Ereignis"
    );
    let mut store = SidecarStore::new(Some(t.paths().data_dir));
    let mut file = begleit(&foto, 0.35, "2026-12-01T00:00:00.000Z");
    file.edit_state = p[0].2.clone();
    let w = store.write(&p[0].1, &file, None).unwrap();
    cat.sidecar_written(id, p[0].3, w.disk, file.saved_at.clone());
    cat.__writer_barrier();
    assert_eq!(pending_zahl(&t.paths()), 0);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn reconcile_fokus_ruft_neuversuch() {
    let t = TempDir::new("sc-fokus");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "a.jpg");
    cat.upsert_edit(id, &stand(0.15), jetzt_ms(), None, 1);
    cat.sidecar_failed(id);
    cat.__writer_barrier();
    assert_eq!(
        pending_ereignisse_in(&cat, &mut rest, Duration::from_millis(100)),
        0
    );
    cat.reconcile(ReconcileReason::Focus);
    let p = pending_ereignis(&cat, &mut rest);
    assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), vec![id]);
    // Neu einlesen des Ordners ruft den Neuversuch fuer seinen Teilbaum.
    let ordner: i64 = wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1");
    cat.reconcile(ReconcileReason::Rescan(lumen_catalog::FolderId(ordner)));
    let p = pending_ereignis(&cat, &mut rest);
    assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), vec![id]);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn inventar_fremder_dateien_unveraendert() {
    let t = TempDir::new("sc-inventar");
    let root = t.0.join("fotos");
    let a = root.join("a.jpg");
    let b = root.join("sub").join("b.png");
    datei(&a, &jpeg());
    datei(&b, &png());
    schreib_begleit(&a, &begleit(&a, 0.3, "2026-01-01T00:00:00.000Z"));
    std::fs::write(beside_path(&b), b"kaputt").unwrap();
    datei(&root.join("notizen.txt"), b"hallo");
    datei(&root.join("a.xmp"), b"<x:xmpmeta/>");
    datei(&root.join("c.NEF"), b"keine echten RAW-Bytes");
    let mut w = begleit(&a, 0.6, "2026-01-01T00:00:00.000Z");
    w.image.file_name = "weg.jpg".to_owned();
    std::fs::write(root.join("weg.jpg.lumen"), lumen_sidecar::to_bytes(&w)).unwrap();
    let vorher = inventar(&root);

    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    warte_db(&cat, &mut rest, || {
        wert::<i64>(
            &t.paths(),
            "SELECT count(*) FROM images WHERE hash_state = 'pending'",
        ) == 0
    });
    let ids: Vec<ImageId> = ids_nach_name(&t.paths())
        .into_iter()
        .map(|(_, i)| ImageId(i))
        .collect();
    for id in &ids {
        cat.upsert_edit(*id, &stand(0.5), jetzt_ms(), None, 1);
        cat.sidecar_failed(*id);
    }
    cat.__check_sidecars(ids.clone());
    cat.reconcile(ReconcileReason::Focus);
    cat.__writer_barrier();
    let _ = pending_ereignisse_in(&cat, &mut rest, Duration::from_millis(200));
    cat.shutdown();
    assert_eq!(inventar(&root), vorher);
}

/// Volume-Quelle, deren erster `scan` erst nach `oeffne_tor` antwortet: so
/// bleibt der Writer nach `Opened` ohne Volume-Stand.
#[derive(Clone)]
struct TorVolumes {
    fake: lumen_catalog::volumes::FakeVolumes,
    tor: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

impl TorVolumes {
    fn new(fake: lumen_catalog::volumes::FakeVolumes) -> Self {
        Self {
            fake,
            tor: Default::default(),
        }
    }

    fn oeffne_tor(&self) {
        let (m, cv) = &*self.tor;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }
}

impl lumen_catalog::VolumeSource for TorVolumes {
    fn scan(&mut self) -> Vec<VolumeInfo> {
        let (m, cv) = &*self.tor;
        let offen = m.lock().unwrap();
        drop(cv.wait_while(offen, |o| !*o).unwrap());
        self.fake.scan()
    }

    fn wait_change(&mut self, timeout: Duration) -> bool {
        self.fake.wait_change(timeout)
    }
}

/// Wartet auf `Opened`.
fn warte_opened(cat: &Catalog, rest: &mut Vec<CatalogEvent>) {
    warte(cat, rest, |e| match e {
        CatalogEvent::Opened(_) => Some(()),
        CatalogEvent::OpenFailed(err) => panic!("OpenFailed: {err:?}"),
        _ => None,
    });
}

#[test]
fn reconcile_vor_erstem_volume_stand_kein_neuversuch() {
    let t = TempDir::new("sc-vor-stand");
    let root = t.0.join("usb").join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let u = usb(&t);
    let feste = volume("uuid:test:/", &t.0, VolumeKind::Fixed);
    let (cat, fake, mut rest) = katalog(&t, vec![u.clone()]);
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "a.jpg");
    fake.set(vec![feste.clone()]);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(v) if v.iter().any(|s| !s.online) => Some(()),
        _ => None,
    });
    cat.upsert_edit(id, &stand(0.45), jetzt_ms(), None, 1);
    cat.__writer_barrier();
    assert_eq!(pending_zahl(&t.paths()), 1);
    cat.shutdown();

    // Neu oeffnen: USB-Platte weiter abgezogen, Volume-Stand kommt erst spaeter.
    let tor = TorVolumes::new(lumen_catalog::volumes::FakeVolumes::new(vec![feste]));
    let cat = Catalog::new_with_volumes(t.paths(), still(), Box::new(tor.clone()));
    let mut rest = Vec::new();
    warte_opened(&cat, &mut rest);
    cat.reconcile(ReconcileReason::Start);
    cat.reconcile(ReconcileReason::Focus);
    cat.reconcile(ReconcileReason::VolumeOnline(lumen_catalog::VolumeId(
        wert(
            &t.paths(),
            "SELECT id FROM volumes WHERE identity = 'uuid:usb:/'",
        ),
    )));
    cat.__writer_barrier();
    assert!(
        !rest.iter().any(|e| matches!(e, CatalogEvent::Volumes(_))),
        "Voraussetzung: noch kein Volume-Stand"
    );
    assert_eq!(
        pending_ereignisse_in(&cat, &mut rest, Duration::from_millis(200)),
        0,
        "ohne Volume-Stand gilt nichts als eingehaengt"
    );
    tor.oeffne_tor();
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(_) => Some(()),
        _ => None,
    });
    cat.reconcile(ReconcileReason::Focus);
    cat.__writer_barrier();
    assert_eq!(
        pending_ereignisse_in(&cat, &mut rest, Duration::from_millis(200)),
        0,
        "USB offline: Eintrag bleibt liegen"
    );
    assert_eq!(pending_zahl(&t.paths()), 1);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn reconcile_start_doppelt_nicht_den_automatischen_neuversuch() {
    let t = TempDir::new("sc-start-einmal");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "a.jpg");
    cat.upsert_edit(id, &stand(0.55), jetzt_ms(), None, 1);
    cat.sidecar_failed(id);
    cat.__writer_barrier();
    cat.shutdown();

    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    // Die App meldet Start direkt nach `Opened`/erstem Stand: der Katalog hat
    // den Start-Neuversuch schon selbst gemacht.
    cat.reconcile(ReconcileReason::Start);
    cat.__writer_barrier();
    assert_eq!(
        pending_ereignisse_in(&cat, &mut rest, Duration::from_millis(300)),
        1,
        "genau ein Start-Neuversuch"
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

// ------------------------------------------- Revisionen (N7 Task 10)

/// Jede Ersetzung durch eine Begleitdatei zaehlt die Revision hoch (Ruling
/// 19): nach zwei Editor-Speicherungen (Revision 3) gewinnt eine neuere
/// fremde Datei → Revision 4.
#[test]
fn externe_aenderung_datei_gewinnt_revision_plus_1() {
    let t = TempDir::new("sc-rev-ext");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    schreib_begleit(&foto, &begleit(&foto, 0.1, "2026-01-01T00:00:00.000Z"));
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    warte_db(&cat, &mut rest, || {
        bearbeitung(&t.paths(), "a.jpg").is_some_and(|(_, _, p)| !p)
    });
    let id = id_von(&t.paths(), "a.jpg");
    cat.upsert_edit(id, &stand(0.2), jetzt_ms(), Some(1), 1);
    cat.upsert_edit(id, &stand(0.3), jetzt_ms(), Some(2), 2);
    cat.__writer_barrier();
    assert_eq!(bearbeitung(&t.paths(), "a.jpg").unwrap().1, 3);
    let neu = begleit(&foto, 0.5, "2099-01-01T00:00:00.000Z");
    schreib_begleit(&foto, &neu);
    rest.clear();
    cat.__check_sidecars(vec![id]);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::ImagesChanged(ids) if ids.contains(&id) => Some(()),
        _ => None,
    });
    let (state, revision, provisional) = bearbeitung(&t.paths(), "a.jpg").unwrap();
    assert_eq!(state, neu.edit_state);
    assert_eq!(revision, 4);
    assert!(!provisional);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// `.lumen`-Uebernahme ohne Zeile = Revision 0 + 1; nach einem verworfenen
/// vorlaeufigen Stand (Fingerabdruck falsch, Revision 1) setzt die neue Zeile
/// dahinter fort (Abschluss-Review Nachlauf app-data 1: keine Wiederholung).
#[test]
fn uebernahme_revision_plus_1() {
    let t = TempDir::new("sc-rev-neu");
    let root = t.0.join("fotos");
    let foto = root.join("a.jpg");
    datei(&foto, &jpeg());
    let mut falsch = begleit(&foto, 0.42, "2026-11-30T14:03:12.345Z");
    falsch.image.fingerprint = Fingerprint([0xab; 32]);
    schreib_begleit(&foto, &falsch);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    warte_db(&cat, &mut rest, || {
        zustand(&t.paths(), "a.jpg") == "mismatch"
    });
    assert_eq!(bearbeitung(&t.paths(), "a.jpg"), None);
    let id = id_von(&t.paths(), "a.jpg");
    let richtig = begleit(&foto, 0.6, "2026-12-01T10:00:00.000Z");
    schreib_begleit(&foto, &richtig);
    cat.__check_sidecars(vec![id]);
    warte_db(&cat, &mut rest, || {
        bearbeitung(&t.paths(), "a.jpg").is_some()
    });
    let (state, revision, provisional) = bearbeitung(&t.paths(), "a.jpg").unwrap();
    assert_eq!(state, richtig.edit_state);
    assert_eq!(revision, 2);
    assert!(!provisional);
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Ruling 19: `HashVerdict::Drop` loescht die vorlaeufige Zeile und in
/// derselben Transaktion die `batch_undo_items`-Zeilen dieses Bildes; die
/// des anderen Bildes und der Datensatz bleiben (die Anzahlpruefung macht
/// ihn danach ungueltig, Task 11).
#[test]
fn drop_loescht_batch_undo_items() {
    let t = TempDir::new("sc-drop-undo");
    let root = t.0.join("usb").join("fotos");
    let a = root.join("a.jpg");
    let b = root.join("b.jpg");
    datei(&a, &jpeg());
    datei(&b, &png());
    let mut f = begleit(&a, 0.42, "2026-11-30T14:03:12.345Z");
    f.image.fingerprint = Fingerprint([0xab; 32]);
    schreib_begleit(&a, &f);
    let (cat, _fake, mut rest) = katalog(&t, vec![usb(&t)]);
    import(&cat, &mut rest, &root);
    let (_, _, provisional) = bearbeitung(&t.paths(), "a.jpg").expect("vorlaeufig");
    assert!(provisional);
    let ia = id_von(&t.paths(), "a.jpg");
    let ib = id_von(&t.paths(), "b.jpg");
    cat.upsert_edit(ib, &stand(0.3), jetzt_ms(), None, 1);
    cat.__writer_barrier();
    let c = direkt(&t.paths());
    c.execute_batch(&format!(
        "INSERT INTO batch_undo (id, preset_name, image_count, created_at)
           VALUES (1, 'Portrait', 2, 0);
         INSERT INTO batch_undo_items (image_id, prev_state, new_revision) VALUES ({}, NULL, 1);
         INSERT INTO batch_undo_items (image_id, prev_state, new_revision) VALUES ({}, NULL, 1);",
        ia.0, ib.0
    ))
    .unwrap();
    let (size, mtime): (i64, i64) = c
        .query_row(
            "SELECT size, mtime_ns FROM images WHERE id = ?1",
            [ia.0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    cat.take_fingerprint(ia, size as u64, mtime, sha(&jpeg()));
    warte_db(&cat, &mut rest, || {
        zustand(&t.paths(), "a.jpg") == "mismatch"
    });
    cat.__writer_barrier();
    assert_eq!(bearbeitung(&t.paths(), "a.jpg"), None, "Zeile von A weg");
    let items: Vec<i64> = c
        .prepare("SELECT image_id FROM batch_undo_items ORDER BY image_id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(items, vec![ib.0], "nur die Zeile von B bleibt");
    let n: i64 = c
        .query_row("SELECT count(*) FROM batch_undo", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
    assert!(bearbeitung(&t.paths(), "b.jpg").is_some());
    ohne_fehler(&rest);
    cat.shutdown();
}
