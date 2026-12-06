//! Meta-Stapel ueber den Schreib-Thread (Plan N6 Task 4, Spec „Meta ändern
//! (optimistisch)“).

mod common;

use common::{TempDir, bilder, direkt, jetzt_ms, oeffnen, warte};
use lumen_catalog::ImageId;
use lumen_catalog::events::CatalogEvent;
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMetaPatch};
use rusqlite::Connection;

fn meta_done(
    cat: &lumen_catalog::Catalog,
    rest: &mut Vec<CatalogEvent>,
    req: u64,
) -> Result<(), String> {
    warte(cat, rest, |e| match e {
        CatalogEvent::MetaDone { req: r, result } if *r == req => Some(result.clone()),
        _ => None,
    })
}

fn zeile(conn: &Connection, id: ImageId) -> (u8, Option<String>, String, Option<i64>) {
    conn.query_row(
        "SELECT rating, color_label, flag, meta_changed_at FROM images WHERE id = ?1",
        [id.0],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .unwrap()
}

#[test]
fn patch_dreiwertig() {
    let t = TempDir::new("dreiwertig");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 2);

    let rot = ImageMetaPatch {
        color_label: Some(Some(ColorLabel::Red)),
        ..ImageMetaPatch::default()
    };
    cat.set_meta(ids.clone(), rot, 1);
    assert_eq!(meta_done(&cat, &mut ev, 1), Ok(()));
    assert_eq!(zeile(&conn, ids[0]).1.as_deref(), Some("red"));

    // Label weggelassen: bleibt, nur die Sterne aendern sich.
    let sterne = ImageMetaPatch {
        rating: Some(4),
        ..ImageMetaPatch::default()
    };
    cat.set_meta(vec![ids[0]], sterne, 2);
    assert_eq!(meta_done(&cat, &mut ev, 2), Ok(()));
    let z = zeile(&conn, ids[0]);
    assert_eq!(
        (z.0, z.1.as_deref(), z.2.as_str()),
        (4, Some("red"), "none")
    );

    // Some(None) loescht das Label.
    let weg = ImageMetaPatch {
        color_label: Some(None),
        flag: Some(ImageFlag::Pick),
        ..ImageMetaPatch::default()
    };
    cat.set_meta(vec![ids[0]], weg, 3);
    assert_eq!(meta_done(&cat, &mut ev, 3), Ok(()));
    let z = zeile(&conn, ids[0]);
    assert_eq!((z.0, z.1, z.2.as_str()), (4, None, "pick"));
    // Das zweite Bild hat nur das Rot.
    let z = zeile(&conn, ids[1]);
    assert_eq!(
        (z.0, z.1.as_deref(), z.2.as_str()),
        (0, Some("red"), "none")
    );
    cat.shutdown();
}

#[test]
fn stapel_alles_oder_nichts() {
    let t = TempDir::new("stapel");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 500);
    conn.execute("DELETE FROM images WHERE id = ?1", [ids[321].0])
        .unwrap();

    let patch = ImageMetaPatch {
        rating: Some(5),
        color_label: Some(Some(ColorLabel::Blue)),
        flag: Some(ImageFlag::Reject),
    };
    cat.set_meta(ids.clone(), patch, 7);
    assert!(meta_done(&cat, &mut ev, 7).is_err());
    let geaendert: i64 = conn
        .query_row(
            "SELECT count(*) FROM images WHERE rating <> 0 OR color_label IS NOT NULL
               OR flag <> 'none' OR meta_changed_at IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(geaendert, 0);

    // Ohne die geloeschte ID: alle 499 in einem Rutsch, ein ImagesChanged.
    let rest: Vec<ImageId> = ids.iter().copied().filter(|i| *i != ids[321]).collect();
    cat.set_meta(rest.clone(), patch, 8);
    let mut andere = Vec::new();
    let r = warte(&cat, &mut andere, |e| match e {
        CatalogEvent::MetaDone { req: 8, result } => Some(result.clone()),
        _ => None,
    });
    assert_eq!(r, Ok(()));
    let geaendert: i64 = conn
        .query_row(
            "SELECT count(*) FROM images WHERE rating = 5 AND color_label = 'blue'
               AND flag = 'reject'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(geaendert, 499);
    let changed: Vec<ImageId> = andere
        .iter()
        .chain(cat.poll().iter())
        .filter_map(|e| match e {
            CatalogEvent::ImagesChanged(v) => Some(v.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(changed, rest);
    cat.shutdown();
}

#[test]
fn meta_changed_at_gesetzt() {
    let t = TempDir::new("changed-at");
    let paths = t.paths();
    let cat = oeffnen(&paths);
    let mut ev = Vec::new();
    let conn = direkt(&paths);
    let ids = bilder(&conn, 3);
    assert_eq!(zeile(&conn, ids[0]).3, None);

    let vorher = jetzt_ms();
    let patch = ImageMetaPatch {
        rating: Some(2),
        ..ImageMetaPatch::default()
    };
    cat.set_meta(vec![ids[0], ids[2]], patch, 1);
    assert_eq!(meta_done(&cat, &mut ev, 1), Ok(()));
    let nachher = jetzt_ms();
    for id in [ids[0], ids[2]] {
        let at = zeile(&conn, id).3.expect("meta_changed_at gesetzt");
        assert!(
            (vorher..=nachher).contains(&at),
            "{vorher} <= {at} <= {nachher}"
        );
    }
    assert_eq!(zeile(&conn, ids[1]).3, None);
    cat.shutdown();
}
