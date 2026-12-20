//! Presets aus dem Marketplace im Katalog (Plan N9 Task 11, Spec N9
//! „Katalog“, „Herunterladen“ M7.4): Migration 003, Herkunft
//! heruntergeladener Presets, `remote_id` eigener veroeffentlichter Presets.

mod common;

use common::{TempDir, direkt, oeffnen, warte};
use lumen_catalog::db::{MIGRATIONS, open_db_with};
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::presets::{
    AddOutcome, MarketplacePreset, OwnRemote, PresetBodyState, PresetId, PresetOrigin, PresetRow,
    RemoteInfo,
};
use lumen_catalog::{Catalog, DISK_FULL_TEXT, PresetDbError};
use lumen_core::presets::{PresetBody, default_presets};
use rusqlite::Connection;

/// 2026-12-06 12:00:00 UTC.
const T0: i64 = 1_796_558_400_000;
/// 2026-12-01 10:30:00 UTC (`publishedAt` der Fixture).
const PUBLISHED: i64 = 1_796_121_000_000;

fn user_version(conn: &Connection) -> u32 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

/// Body der Download-Fixture (Wire-Format, Spec „Wire-Format“).
fn fixture_body() -> serde_json::Value {
    let v: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../schemas/fixtures/marketplace/download.json"
    ))
    .unwrap();
    v["body"].clone()
}

fn eigen(remote_id: &str, account: Option<&str>) -> OwnRemote {
    OwnRemote {
        remote_id: remote_id.to_owned(),
        published_at_ms: PUBLISHED,
        account: account.map(str::to_owned),
    }
}

fn dl(remote_id: &str, name: &str) -> MarketplacePreset {
    MarketplacePreset {
        remote_id: remote_id.to_owned(),
        name: name.to_owned(),
        genre: Some("nature".to_owned()),
        description: Some("Kraeftige Details".to_owned()),
        author: Some("Manuel".to_owned()),
        published_at_ms: Some(PUBLISHED),
        schema_version: 1,
        body: fixture_body(),
    }
}

fn body(exposure: f64) -> PresetBody {
    let mut b = default_presets().presets[0].body.clone();
    b.adjustments.exposure = exposure;
    b
}

fn hinzu(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    d: MarketplacePreset,
    req: u64,
) -> AddOutcome {
    assert!(cat.add_marketplace_preset(d, req));
    warte(cat, rest, |e| match e {
        CatalogEvent::MarketplacePresetAdded { req: r, result } if *r == req => {
            Some(result.clone().unwrap_or_else(|e| panic!("{e}")))
        }
        _ => None,
    })
}

fn liste(cat: &Catalog, rest: &mut Vec<CatalogEvent>, req: u64) -> Vec<PresetRow> {
    cat.list_presets(req);
    warte(cat, rest, |e| match e {
        CatalogEvent::PresetsListed { req: r, presets } if *r == req => Some(presets.clone()),
        _ => None,
    })
}

fn zeile(l: &[PresetRow], id: PresetId) -> &PresetRow {
    l.iter().find(|p| p.id == id).expect("Preset fehlt")
}

fn added(o: &AddOutcome) -> (PresetId, String) {
    match o {
        AddOutcome::Added { id, name } => (*id, name.clone()),
        other => panic!("erwartet Added, bekommen {other:?}"),
    }
}

#[test]
fn migration_2_nach_3_mit_sicherung() {
    // Stufe 2 -> 3 fuer sich (spaetere Stufen, N11: 004, prueft
    // `tests/migrations.rs`).
    assert_eq!(MIGRATIONS[2].0, 3);

    let t = TempDir::new("mig3");
    let paths = t.paths();
    let (conn, info) = open_db_with(&paths, T0, &MIGRATIONS[..2]).unwrap();
    assert!(info.created);
    assert_eq!(user_version(&conn), 2);
    conn.execute_batch(
        "INSERT INTO presets (name, body, origin, created_at, updated_at)
           VALUES ('Eigen', '{\"adjustments\":{}}', 'own', 5, 6);",
    )
    .unwrap();
    drop(conn);

    let (conn, info) = open_db_with(&paths, T0 + 1_000, &MIGRATIONS[..3]).unwrap();
    assert_eq!(info.migrated_from, Some(2));
    let b = info.backup.clone().unwrap();
    assert_eq!(b, paths.backups().join("catalog-v2-20261206-120001.sqlite"));
    assert!(b.exists());
    assert_eq!(user_version(&conn), 3);
    // Bestand unveraendert, neue Spalten NULL.
    let alt: (
        String,
        String,
        i64,
        Option<String>,
        Option<i64>,
        Option<i64>,
    ) = conn
        .query_row(
            "SELECT name, origin, updated_at, author, remote_published_at, downloaded_at
             FROM presets",
            [],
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
        .unwrap();
    assert_eq!(alt, ("Eigen".into(), "own".into(), 6, None, None, None));
    // R15: Konto-Merkmal eigener veroeffentlichter Presets, ebenfalls NULL.
    let konto: Option<String> = conn
        .query_row("SELECT remote_account FROM presets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(konto, None);
    // Unique nur fuer origin = 'marketplace'.
    conn.execute_batch(
        "INSERT INTO presets (name, body, origin, remote_id, created_at, updated_at)
           VALUES ('m1', '{}', 'marketplace', 'r1', 0, 0);
         INSERT INTO presets (name, body, origin, remote_id, created_at, updated_at)
           VALUES ('o1', '{}', 'own', 'r1', 0, 0);",
    )
    .unwrap();
    assert!(
        conn.execute(
            "INSERT INTO presets (name, body, origin, remote_id, created_at, updated_at)
             VALUES ('m2', '{}', 'marketplace', 'r1', 0, 0)",
            [],
        )
        .is_err()
    );
    let idx: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_schema
             WHERE type = 'index' AND name = 'presets_remote_marketplace'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(idx, 1);
    drop(conn);
    let alt = Connection::open(&b).unwrap();
    assert_eq!(user_version(&alt), 2, "Sicherung bleibt v2");

    // Zweites Oeffnen: nichts mehr zu tun.
    let (_c, info) = open_db_with(&paths, T0 + 2_000, &MIGRATIONS[..3]).unwrap();
    assert_eq!(info.migrated_from, None);
    assert_eq!(info.backup, None);
}

#[test]
fn marketplace_neu_angelegt_mit_herkunft() {
    let t = TempDir::new("mp-neu");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    let vorher = common::jetzt_ms();
    let (id, name) = added(&hinzu(
        &cat,
        &mut rest,
        dl("3f2b8c1e-5a47-4d0e-9b6a-7c1d2e4f8a90", "  Macro Frisch "),
        1,
    ));
    assert_eq!(name, "Macro Frisch");
    let l = liste(&cat, &mut rest, 2);
    let p = zeile(&l, id);
    assert_eq!(p.name, "Macro Frisch");
    assert_eq!(p.origin, PresetOrigin::Marketplace);
    assert!(matches!(p.body, PresetBodyState::Ok(_)), "{:?}", p.body);
    let r = p.remote.clone().expect("Herkunft fehlt");
    let geladen = r.downloaded_at_ms.unwrap();
    assert!(geladen >= vorher && geladen <= common::jetzt_ms() + 1);
    assert_eq!(
        r,
        RemoteInfo {
            id: "3f2b8c1e-5a47-4d0e-9b6a-7c1d2e4f8a90".into(),
            genre: Some("nature".into()),
            description: Some("Kraeftige Details".into()),
            author: Some("Manuel".into()),
            published_at_ms: Some(PUBLISHED),
            downloaded_at_ms: Some(geladen),
            account: None,
        }
    );
    // Eigene Presets ohne Herkunft.
    assert!(cat.create_preset("Mein Look".into(), body(0.1), PresetOrigin::Own, 3));
    let eigen = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetCreated { req: 3, preset } => Some(preset.clone()),
        _ => None,
    });
    assert_eq!(eigen.remote, None);
}

#[test]
fn gleiche_remote_id_zweimal_already_present() {
    let t = TempDir::new("mp-zweimal");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    let (id, _) = added(&hinzu(&cat, &mut rest, dl("r-1", "Look"), 1));
    // Anderer Name, gleiche Server-ID: kein zweites Preset.
    let o = hinzu(&cat, &mut rest, dl("r-1", "Look umbenannt"), 2);
    assert_eq!(o, AddOutcome::AlreadyPresent { id });
    let l = liste(&cat, &mut rest, 3);
    assert_eq!(
        l.iter()
            .filter(|p| p.origin == PresetOrigin::Marketplace)
            .count(),
        1
    );
}

#[test]
fn gleiche_remote_id_parallel_zwei_auftraege_ein_preset() {
    let t = TempDir::new("mp-parallel");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    // Beide Auftraege direkt hintereinander, bevor eine Antwort kommt.
    assert!(cat.add_marketplace_preset(dl("r-par", "Parallel"), 1));
    assert!(cat.add_marketplace_preset(dl("r-par", "Parallel"), 2));
    let mut ergebnisse = Vec::new();
    for req in [1u64, 2] {
        ergebnisse.push(warte(&cat, &mut rest, |e| match e {
            CatalogEvent::MarketplacePresetAdded { req: r, result } if *r == req => {
                Some(result.clone().unwrap())
            }
            _ => None,
        }));
    }
    let (id, name) = added(&ergebnisse[0]);
    assert_eq!(name, "Parallel");
    assert_eq!(ergebnisse[1], AddOutcome::AlreadyPresent { id });
    let n: i64 = direkt(&paths)
        .query_row(
            "SELECT count(*) FROM presets WHERE remote_id = 'r-par'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn name_belegt_wird_name_2_dann_3() {
    let t = TempDir::new("mp-name");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    assert!(cat.create_preset("Abend".into(), body(0.2), PresetOrigin::Own, 1));
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetCreated { req: 1, .. } => Some(()),
        _ => None,
    });
    let (_, n2) = added(&hinzu(&cat, &mut rest, dl("r-a", "Abend"), 2));
    assert_eq!(n2, "Abend (2)");
    let (_, n3) = added(&hinzu(&cat, &mut rest, dl("r-b", "Abend"), 3));
    assert_eq!(n3, "Abend (3)");
    // Erste freie Zahl: „(2)“ wieder frei → naechstes bekommt „(2)“.
    let l = liste(&cat, &mut rest, 4);
    let zwei = l.iter().find(|p| p.name == "Abend (2)").unwrap().id;
    assert!(cat.delete_preset(zwei, 5));
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetDeleted { req: 5, .. } => Some(()),
        _ => None,
    });
    let (_, n) = added(&hinzu(&cat, &mut rest, dl("r-c", "Abend"), 6));
    assert_eq!(n, "Abend (2)");
    // Langer Name: mit Zusatz hoechstens 80 Zeichen.
    let lang = "x".repeat(80);
    let (_, l1) = added(&hinzu(&cat, &mut rest, dl("r-l1", &lang), 7));
    assert_eq!(l1, lang);
    let (_, l2) = added(&hinzu(&cat, &mut rest, dl("r-l2", &lang), 8));
    assert_eq!(l2, format!("{} (2)", "x".repeat(76)));
    assert_eq!(l2.chars().count(), 80);
}

#[test]
fn schema_version_2_als_newer() {
    let t = TempDir::new("mp-newer");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    let mut d = dl("r-neu", "Zukunft");
    d.schema_version = 2;
    d.body["adjustments"]["zukunftsregler"] = serde_json::json!(0.5);
    let (id, _) = added(&hinzu(&cat, &mut rest, d, 1));
    let l = liste(&cat, &mut rest, 2);
    let p = zeile(&l, id);
    match &p.body {
        PresetBodyState::Newer(text) => {
            assert!(text.contains("zukunftsregler"), "nichts verworfen: {text}");
        }
        other => panic!("erwartet Newer, bekommen {other:?}"),
    }
    let v: i64 = direkt(&paths)
        .query_row(
            "SELECT body_version FROM presets WHERE id = ?1",
            [id.0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(v, 2);
}

#[test]
fn eigenes_preset_remote_id_setzen_und_loeschen() {
    let t = TempDir::new("mp-eigen");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    assert!(cat.create_preset("Veroeffentlicht".into(), body(0.3), PresetOrigin::Yaml, 1));
    let p = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetCreated { req: 1, preset } => Some(preset.clone()),
        _ => None,
    });
    assert!(cat.set_preset_remote(p.id, Some(eigen("srv-42", Some("konto-a"))), 2));
    let q = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetChanged { req: 2, preset } => Some(preset.clone()),
        CatalogEvent::PresetFailed { req: 2, err } => panic!("{err:?}"),
        _ => None,
    });
    assert_eq!(q.origin, PresetOrigin::Yaml, "Herkunft bleibt");
    assert_eq!(q.body, p.body);
    let r = q.remote.clone().unwrap();
    assert_eq!(r.id, "srv-42");
    assert_eq!(r.published_at_ms, Some(PUBLISHED), "Zeit vom Server");
    assert_eq!(q.updated_at, p.updated_at, "updated_at bleibt");
    assert_eq!((r.author, r.downloaded_at_ms), (None, None));
    // R15: Konto-Merkmal des Veroeffentlichers.
    assert_eq!(r.account.as_deref(), Some("konto-a"));

    assert!(cat.set_preset_remote(p.id, None, 3));
    let q = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetChanged { req: 3, preset } => Some(preset.clone()),
        _ => None,
    });
    assert_eq!(q.remote, None);
    let spalte: Option<String> = direkt(&paths)
        .query_row(
            "SELECT remote_account FROM presets WHERE id = ?1",
            [p.id.0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spalte, None, "Loeschen nimmt auch das Konto weg");

    // Ohne Konto-Merkmal (aeltere Fassung der App gibt es nicht, trotzdem erlaubt).
    assert!(cat.set_preset_remote(p.id, Some(eigen("srv-43", None)), 5));
    let q = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetChanged { req: 5, preset } => Some(preset.clone()),
        _ => None,
    });
    assert_eq!(q.remote.unwrap().account, None);

    // Fehlt das Preset: PresetFailed NotFound.
    assert!(cat.set_preset_remote(PresetId(9_999), Some(eigen("x", None)), 4));
    let err = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::PresetFailed { req: 4, err } => Some(err.clone()),
        _ => None,
    });
    assert_eq!(err, PresetDbError::NotFound);
}

#[test]
fn bekannte_remote_id_mit_ungueltigem_namen_already_present() {
    let t = TempDir::new("mp-name-ungueltig");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    let (id, _) = added(&hinzu(&cat, &mut rest, dl("r-u", "Gut"), 1));
    assert_eq!(
        hinzu(&cat, &mut rest, dl("r-u", "   "), 2),
        AddOutcome::AlreadyPresent { id }
    );
    // Neue Server-ID mit leerem Namen: Fehler mit Pruefungstext.
    assert!(cat.add_marketplace_preset(dl("r-v", "   "), 3));
    let err = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::MarketplacePresetAdded { req: 3, result } => Some(result.clone()),
        _ => None,
    });
    assert_eq!(err, Err("Name darf nicht leer sein.".to_owned()));
}

#[test]
fn schema_version_0_abgelehnt() {
    let t = TempDir::new("mp-schema0");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    let mut d = dl("r-0", "Null");
    d.schema_version = 0;
    assert!(cat.add_marketplace_preset(d, 1));
    let r = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::MarketplacePresetAdded { req: 1, result } => Some(result.clone()),
        _ => None,
    });
    assert_eq!(
        r,
        Err("Das Preset hat eine ungültige Schema-Version.".to_owned())
    );
    let n: i64 = direkt(&paths)
        .query_row(
            "SELECT count(*) FROM presets WHERE origin = 'marketplace'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn remote_id_nur_fuer_eigene_presets() {
    let t = TempDir::new("mp-remote-fremd");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    let (mp, _) = added(&hinzu(&cat, &mut rest, dl("r-m", "Markt"), 1));
    let l = liste(&cat, &mut rest, 2);
    let standard = l
        .iter()
        .find(|p| p.origin == PresetOrigin::Default)
        .expect("Default-Preset fehlt")
        .id;
    for (req, id) in [(3u64, mp), (4, standard)] {
        assert!(cat.set_preset_remote(id, Some(eigen("s", None)), req));
        let err = warte(&cat, &mut rest, |e| match e {
            CatalogEvent::PresetFailed { req: r, err } if *r == req => Some(err.clone()),
            CatalogEvent::PresetChanged { req: r, .. } if *r == req => {
                panic!("fremdes Preset geaendert")
            }
            _ => None,
        });
        assert_eq!(err, PresetDbError::NotFound);
    }
    let l = liste(&cat, &mut rest, 5);
    assert_eq!(zeile(&l, mp).remote.as_ref().unwrap().id, "r-m");
    assert_eq!(zeile(&l, standard).remote, None);
}

#[test]
fn marketplace_anlage_fehler_als_err() {
    let t = TempDir::new("mp-fehler");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut rest = Vec::new();
    cat.__inject_sqlite_full();
    assert!(cat.add_marketplace_preset(dl("r-f", "Voll"), 1));
    let r = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::MarketplacePresetAdded { req: 1, result } => Some(result.clone()),
        _ => None,
    });
    assert_eq!(r, Err(DISK_FULL_TEXT.to_owned()));
    // Danach geht es wieder.
    let (_, name) = added(&hinzu(&cat, &mut rest, dl("r-f", "Voll"), 2));
    assert_eq!(name, "Voll");
}
