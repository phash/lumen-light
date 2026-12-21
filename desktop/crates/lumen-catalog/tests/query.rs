//! SQL-Abfragen der Bibliothek gegen die Referenz in `lumen_core::library::query`
//! (Plan N6 Task 3, Spec „Abfrage-Semantik (SQL, gleich der Web-API)“).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use lumen_catalog::db::{CatalogPaths, open_db};
use lumen_catalog::query::{LibraryQuery, Source, fetch_rows, query_result, run_query};
use lumen_catalog::schema::{HashState, MetaState, SidecarState, flag_sql, label_sql};
use lumen_catalog::{FolderId, ImageId, ImportId, VolumeId};
use lumen_core::library::filter::{
    COLOR_LABEL_FILTER_ORDER, ColorLabelFilter, FlagFilter, ImageSort, LibraryFilter,
};
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMeta};
use lumen_core::library::query::{QueryRow, compare, matches};
use lumen_core::library::sharpness::{
    SHARPNESS_VERDICT_VERSION, SharpnessFilter, SharpnessRecord, SharpnessVerdict, sharpness_state,
};
use lumen_core::util::natural::natural_key;
use rusqlite::{Connection, params};

/// 2026-12-06 12:00:00 UTC.
const T0: i64 = 1_796_558_400_000;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "lumen-catalog-q-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn open(&self) -> Connection {
        let paths = CatalogPaths {
            data_dir: self.0.join("data"),
            cache_dir: self.0.join("cache"),
        };
        open_db(&paths, T0).unwrap().0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---------------------------------------------------------------------------
// Writer-freie Testhelfer: schreiben direkt per SQL (der Writer kommt in Task 4).

fn volume(conn: &Connection, mount: &str) -> VolumeId {
    conn.execute(
        "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
         VALUES ('fixed', ?1, ?2, ?3)",
        params![format!("path:{mount}"), mount, T0],
    )
    .unwrap();
    VolumeId(conn.last_insert_rowid())
}

fn folder(conn: &Connection, v: VolumeId, rel: &str) -> FolderId {
    conn.execute(
        "INSERT INTO folders (volume_id, rel_path) VALUES (?1, ?2)",
        params![v.0, rel],
    )
    .unwrap();
    FolderId(conn.last_insert_rowid())
}

fn import(conn: &Connection, added: i64) -> ImportId {
    conn.execute(
        "INSERT INTO imports (kind, source, started_at, added) VALUES ('reference', 'x', ?1, ?2)",
        params![T0, added],
    )
    .unwrap();
    ImportId(conn.last_insert_rowid())
}

#[derive(Clone, Debug)]
struct TestRow {
    folder: FolderId,
    name: String,
    sort_time: i64,
    meta: ImageMeta,
    missing: bool,
    import: Option<ImportId>,
    size: u64,
    mtime_ns: i64,
    content_sha256: Option<[u8; 32]>,
    /// N11: gespeichertes Schaerfe-Urteil (`sharp_*`).
    sharp: Option<SharpnessRecord>,
}

impl TestRow {
    fn new(folder: FolderId, name: &str) -> Self {
        Self {
            folder,
            name: name.to_owned(),
            sort_time: 0,
            meta: ImageMeta::default(),
            missing: false,
            import: None,
            size: 1000,
            mtime_ns: 0,
            content_sha256: None,
            sharp: None,
        }
    }
}

/// Fuegt die Zeilen in Reihenfolge ein und liefert ihre Ids.
fn insert_test_rows(conn: &Connection, rows: &[TestRow]) -> Vec<ImageId> {
    let tx = conn.unchecked_transaction().unwrap();
    let mut ids = Vec::with_capacity(rows.len());
    {
        let mut st = tx
            .prepare(
                "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
                   rating, color_label, flag, missing, imported_at, import_id, content_sha256,
                   sharp_verdict, sharp_version, sharp_size, sharp_mtime_ns, sharp_sha256, sharp_at)
                 VALUES (?1, ?2, ?3, ?11, ?12, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?13,
                   ?14, ?15, ?16, ?17, ?18, ?19)",
            )
            .unwrap();
        for r in rows {
            st.execute(params![
                r.folder.0,
                r.name,
                natural_key(&r.name),
                r.sort_time,
                r.meta.rating,
                label_sql(r.meta.color_label),
                flag_sql(r.meta.flag),
                r.missing,
                T0,
                r.import.map(|i| i.0),
                i64::try_from(r.size).unwrap(),
                r.mtime_ns,
                r.content_sha256.map(|h| h.to_vec()),
                r.sharp.map(|x| x.verdict.wire_name()),
                r.sharp.map(|x| x.version),
                r.sharp.map(|x| i64::try_from(x.size).unwrap()),
                r.sharp.map(|x| x.mtime_ns),
                r.sharp.and_then(|x| x.sha256).map(|h| h.to_vec()),
                r.sharp.map(|_| T0),
            ])
            .unwrap();
            ids.push(ImageId(tx.last_insert_rowid()));
        }
    }
    tx.commit().unwrap();
    ids
}

fn q(source: Source, filter: LibraryFilter) -> LibraryQuery {
    LibraryQuery {
        source,
        filter,
        sticky: Vec::new(),
    }
}

fn ids(conn: &Connection, query: &LibraryQuery) -> Vec<i64> {
    run_query(conn, query, &[])
        .unwrap()
        .0
        .into_iter()
        .map(|i| i.0)
        .collect()
}

fn alle() -> LibraryFilter {
    LibraryFilter::default()
}

fn ordner(id: FolderId, recursive: bool) -> Source {
    Source::Folder { id, recursive }
}

// ---------------------------------------------------------------------------

/// xorshift64*, fester Seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

struct Ordner {
    id: FolderId,
    volume: VolumeId,
    rel: &'static str,
}

/// Referenz der Quelle (Spec: Teilbaum per Bereichsvergleich, binaer).
fn in_quelle(src: &Source, r: &TestRow, folders: &[Ordner], last_import: Option<ImportId>) -> bool {
    match src {
        Source::All => true,
        Source::LastImport => last_import.is_some() && r.import == last_import,
        Source::Missing => r.missing,
        Source::Folder { id, recursive } => {
            let f = folders.iter().find(|f| f.id == r.folder).unwrap();
            let q = folders.iter().find(|f| f.id == *id).unwrap();
            if !recursive {
                return f.id == q.id;
            }
            f.volume == q.volume
                && (q.rel.is_empty() || f.rel == q.rel || f.rel.starts_with(&format!("{}/", q.rel)))
        }
    }
}

#[test]
fn sql_gleich_referenz() {
    let td = TempDir::new("referenz");
    let conn = td.open();
    let va = volume(&conn, "/mnt/a");
    let vb = volume(&conn, "/mnt/b");
    let rels_a = [
        "",
        "Fotos",
        "fotos",
        "Fotos2",
        "Fotos/a",
        "Fotos/a/b",
        "Fotos-x",
        "Fotos0",
    ];
    let rels_b = ["", "Fotos", "Fotos/a"];
    let mut folders = Vec::new();
    for rel in rels_a {
        folders.push(Ordner {
            id: folder(&conn, va, rel),
            volume: va,
            rel,
        });
    }
    for rel in rels_b {
        folders.push(Ordner {
            id: folder(&conn, vb, rel),
            volume: vb,
            rel,
        });
    }
    let imports = [import(&conn, 5), import(&conn, 3), import(&conn, 0)];
    let last_import = Some(imports[1]);

    let mut rng = Rng(0x4C55_4D4E_0000_0033);
    let mut used = HashSet::new();
    let mut rows = Vec::new();
    while rows.len() < 2_000 {
        let f = folders[rng.below(folders.len())].id;
        let n = rng.below(300);
        let name = match rng.below(3) {
            0 => format!("DSC_{n}.NEF"),
            1 => format!("dsc_{n:04}.nef"),
            _ => format!("Ärger {n}.jpg"),
        };
        if !used.insert((f, name.clone())) {
            continue;
        }
        let label = match rng.below(8) {
            i @ 0..=4 => Some(ColorLabel::ALL[i]),
            _ => None,
        };
        let flag = [
            ImageFlag::None,
            ImageFlag::None,
            ImageFlag::Pick,
            ImageFlag::Reject,
        ][rng.below(4)];
        let import = match rng.below(5) {
            i @ 0..=2 => Some(imports[i]),
            _ => None,
        };
        rows.push(TestRow {
            folder: f,
            name,
            // Wenige Werte: viele Gleichstaende fuer den id-Tiebreak.
            sort_time: rng.below(40) as i64 * 3_600,
            meta: ImageMeta {
                rating: rng.below(6) as u8,
                color_label: label,
                flag,
            },
            missing: rng.below(10) == 0,
            import,
            size: 1000 + rng.below(2) as u64,
            mtime_ns: rng.below(2) as i64,
            content_sha256: hash(&mut rng),
            sharp: schaerfe(&mut rng),
        });
    }
    let row_ids = insert_test_rows(&conn, &rows);

    for n in 0..500 {
        let source = match rng.below(5) {
            0 => Source::All,
            1 => Source::LastImport,
            2 => Source::Missing,
            _ => ordner(folders[rng.below(folders.len())].id, rng.below(2) == 0),
        };
        let filter = LibraryFilter {
            min_rating: if rng.below(2) == 0 {
                0
            } else {
                rng.below(6) as u8
            },
            color_labels: COLOR_LABEL_FILTER_ORDER
                .into_iter()
                .filter(|_| rng.below(4) == 0)
                .collect(),
            flag: FlagFilter::ALL[rng.below(4)],
            sort: ImageSort::ALL[rng.below(4)],
            sharpness: SharpnessFilter::ALL[rng.below(4)],
        };
        let query = q(source, filter.clone());

        let mut erwartet: Vec<QueryRow> = rows
            .iter()
            .zip(&row_ids)
            .filter(|(r, _)| in_quelle(&source, r, &folders, last_import))
            .map(|(r, id)| QueryRow {
                id: id.0,
                meta: r.meta,
                sort_time: r.sort_time,
                name_key: natural_key(&r.name),
                sharpness: sharpness_state(r.sharp.as_ref(), r.size, r.mtime_ns, r.content_sha256),
            })
            .collect();
        let source_total = erwartet.len();
        erwartet.retain(|r| matches(r, &filter));
        erwartet.sort_by(|a, b| compare(a, b, filter.sort));
        let erwartet: Vec<i64> = erwartet.iter().map(|r| r.id).collect();

        let (got, filtered, source_n) = run_query(&conn, &query, &[]).unwrap();
        let got: Vec<i64> = got.into_iter().map(|i| i.0).collect();
        assert_eq!(got, erwartet, "Anfrage {n}: {query:?}");
        assert_eq!(filtered, erwartet.len(), "Anfrage {n}: {query:?}");
        assert_eq!(source_n, source_total, "Anfrage {n}: {query:?}");
    }
    // Jeder Schaerfe-Filter kommt vor.
    for sf in SharpnessFilter::ALL {
        let filter = LibraryFilter {
            sharpness: sf,
            ..alle()
        };
        let mut erwartet: Vec<i64> = rows
            .iter()
            .zip(&row_ids)
            .filter(|(r, id)| {
                let row = QueryRow {
                    id: id.0,
                    meta: r.meta,
                    sort_time: r.sort_time,
                    name_key: natural_key(&r.name),
                    sharpness: sharpness_state(
                        r.sharp.as_ref(),
                        r.size,
                        r.mtime_ns,
                        r.content_sha256,
                    ),
                };
                matches(&row, &filter)
            })
            .map(|(_, id)| id.0)
            .collect();
        erwartet.sort();
        let mut got = ids(&conn, &q(Source::All, filter));
        got.sort();
        assert!(
            !erwartet.is_empty(),
            "{sf:?}: Testdaten decken den Zustand nicht ab"
        );
        assert_eq!(got, erwartet, "{sf:?}");
    }
    // Zeilen tragen denselben Zustand wie die Referenz.
    let online: HashSet<VolumeId> = [va, vb].into_iter().collect();
    let zeilen = fetch_rows(&conn, &row_ids, &online).unwrap();
    assert_eq!(zeilen.len(), rows.len());
    for (z, r) in zeilen.iter().zip(&rows) {
        assert_eq!(
            z.sharpness,
            sharpness_state(r.sharp.as_ref(), r.size, r.mtime_ns, r.content_sha256),
            "{}",
            z.file_name
        );
    }
}

/// Inhalts-Hash: oft keiner, sonst einer von zwei Werten.
fn hash(rng: &mut Rng) -> Option<[u8; 32]> {
    match rng.below(3) {
        0 => None,
        i => Some([i as u8; 32]),
    }
}

/// Zufaelliges Urteil, auch veraltete Version, andere Groesse/mtime und
/// anderer Hash (Gueltigkeit laut Spec und Preflight F12).
fn schaerfe(rng: &mut Rng) -> Option<SharpnessRecord> {
    if rng.below(4) == 0 {
        return None;
    }
    Some(SharpnessRecord {
        verdict: [
            SharpnessVerdict::Sharp,
            SharpnessVerdict::Unsharp,
            SharpnessVerdict::Unknown,
        ][rng.below(3)],
        version: if rng.below(6) == 0 {
            SHARPNESS_VERDICT_VERSION + 1
        } else {
            SHARPNESS_VERDICT_VERSION
        },
        size: 1000 + rng.below(2) as u64,
        mtime_ns: rng.below(2) as i64,
        sha256: hash(rng),
    })
}

#[test]
fn ordner_teilbaum() {
    let td = TempDir::new("teilbaum");
    let conn = td.open();
    let va = volume(&conn, "/mnt/a");
    let vb = volume(&conn, "/mnt/b");
    let wurzel = folder(&conn, va, "");
    let fotos = folder(&conn, va, "Fotos");
    let klein = folder(&conn, va, "fotos");
    let fotos2 = folder(&conn, va, "Fotos2");
    let fotos_a = folder(&conn, va, "Fotos/a");
    let fotos_ab = folder(&conn, va, "Fotos/a/b");
    let strich = folder(&conn, va, "Fotos-x");
    let fremd = folder(&conn, vb, "Fotos");
    let rows: Vec<TestRow> = [
        wurzel, fotos, klein, fotos2, fotos_a, fotos_ab, strich, fremd,
    ]
    .iter()
    .map(|f| TestRow::new(*f, "DSC_1.NEF"))
    .collect();
    let i: Vec<i64> = insert_test_rows(&conn, &rows).iter().map(|x| x.0).collect();
    let sortiert = |mut v: Vec<i64>| {
        v.sort();
        v
    };

    // Teilbaum: Fotos, Fotos/a, Fotos/a/b; nicht fotos, Fotos2, Fotos-x, anderes Volume.
    assert_eq!(
        sortiert(ids(&conn, &q(ordner(fotos, true), alle()))),
        [i[1], i[4], i[5]]
    );
    // Nicht rekursiv: nur direkte Bilder.
    assert_eq!(ids(&conn, &q(ordner(fotos, false), alle())), [i[1]]);
    assert_eq!(
        sortiert(ids(&conn, &q(ordner(fotos_a, true), alle()))),
        [i[4], i[5]]
    );
    assert_eq!(ids(&conn, &q(ordner(klein, true), alle())), [i[2]]);
    assert_eq!(ids(&conn, &q(ordner(fotos2, true), alle())), [i[3]]);
    // Volume-Wurzel: alle Ordner dieses Volumes, nicht die des anderen.
    assert_eq!(
        sortiert(ids(&conn, &q(ordner(wurzel, true), alle()))),
        i[..7].to_vec()
    );
    assert_eq!(ids(&conn, &q(ordner(wurzel, false), alle())), [i[0]]);
    assert_eq!(ids(&conn, &q(ordner(fremd, true), alle())), [i[7]]);
    // Unbekannter Ordner: leer.
    assert!(ids(&conn, &q(ordner(FolderId(9_999), true), alle())).is_empty());
}

#[test]
fn letzter_import() {
    let td = TempDir::new("import");
    let conn = td.open();
    let v = volume(&conn, "/mnt/a");
    let f = folder(&conn, v, "");
    // Noch kein Import mit added > 0: leer.
    let leer = import(&conn, 0);
    let mut r0 = TestRow::new(f, "a.jpg");
    r0.import = Some(leer);
    let a = insert_test_rows(&conn, &[r0])[0];
    assert!(ids(&conn, &q(Source::LastImport, alle())).is_empty());

    let i1 = import(&conn, 2);
    let i2 = import(&conn, 1);
    let i3 = import(&conn, 0); // zaehlt nicht
    let mut rows = Vec::new();
    for (n, imp) in [(1, i1), (2, i1), (3, i2), (4, i3)] {
        let mut r = TestRow::new(f, &format!("DSC_{n}.NEF"));
        r.import = Some(imp);
        rows.push(r);
    }
    rows.push(TestRow::new(f, "ohne.jpg"));
    let x = insert_test_rows(&conn, &rows);
    assert_ne!(a, x[2]);
    assert_eq!(ids(&conn, &q(Source::LastImport, alle())), [x[2].0]);
}

#[test]
fn fehlende_und_offline_in_jeder_quelle() {
    let td = TempDir::new("fehlend");
    let conn = td.open();
    let va = volume(&conn, "/mnt/a");
    let vb = volume(&conn, "/mnt/b"); // offline
    let fa = folder(&conn, va, "Fotos");
    let fb = folder(&conn, vb, "");
    let imp = import(&conn, 3);
    let mut weg = TestRow::new(fa, "weg.NEF");
    weg.missing = true;
    weg.import = Some(imp);
    let mut da = TestRow::new(fa, "da.NEF");
    da.import = Some(imp);
    let mut off = TestRow::new(fb, "off.NEF");
    off.import = Some(imp);
    let x: Vec<i64> = insert_test_rows(&conn, &[weg, da, off])
        .iter()
        .map(|i| i.0)
        .collect();
    let mut f = alle();
    f.sort = ImageSort::CreatedAsc;
    assert_eq!(ids(&conn, &q(Source::All, f.clone())), x);
    assert_eq!(ids(&conn, &q(Source::LastImport, f.clone())), x);
    assert_eq!(ids(&conn, &q(ordner(fa, true), f.clone())), [x[0], x[1]]);
    assert_eq!(ids(&conn, &q(ordner(fb, true), f.clone())), [x[2]]);
    assert_eq!(ids(&conn, &q(Source::Missing, f)), [x[0]]);

    let online: HashSet<VolumeId> = [va].into();
    let rows = fetch_rows(&conn, &[ImageId(x[0]), ImageId(x[2])], &online).unwrap();
    assert!(rows[0].missing && !rows[0].offline);
    assert!(!rows[1].missing && rows[1].offline);
}

#[test]
fn fetch_rows_reihenfolge_und_offline() {
    let td = TempDir::new("fetch");
    let conn = td.open();
    let va = volume(&conn, "/mnt/a");
    let vb = volume(&conn, "/mnt/b");
    let wurzel = folder(&conn, va, "");
    let tief = folder(&conn, va, "Fotos/2026");
    let fb = folder(&conn, vb, "x");
    let imp = import(&conn, 1);
    let mut voll = TestRow::new(tief, "DSC_0001.NEF");
    voll.sort_time = 1_700_000_000;
    voll.meta = ImageMeta {
        rating: 4,
        color_label: Some(ColorLabel::Green),
        flag: ImageFlag::Pick,
    };
    voll.import = Some(imp);
    let x = insert_test_rows(
        &conn,
        &[
            voll,
            TestRow::new(wurzel, "a.jpg"),
            TestRow::new(fb, "b.tif"),
        ],
    );
    // EXIF-Spalten, Zustaende und Bearbeitung der ersten Zeile.
    conn.execute(
        "UPDATE images SET format = 'raw:nef', compression = 'lossless', width = 6048,
           height = 4024, captured_at = 1700000000, make = 'NIKON CORPORATION',
           model = 'NIKON Z 6_3', lens = '24-70', focal_len = 35.0, iso = 400,
           f_number = 2.8, exposure_time = '1/250', meta_state = 'done',
           hash_state = 'failed', sidecar_state = 'newer', mtime_ns = 123, size = 4567
         WHERE id = ?1",
        [x[0].0],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO edits (image_id, state_json, edit_hash, revision, updated_at)
         VALUES (?1, '{}', ?2, 1, ?3)",
        params![x[0].0, [7u8; 32], T0],
    )
    .unwrap();

    let online: HashSet<VolumeId> = [va].into();
    let rows = fetch_rows(&conn, &[x[2], x[0], x[1]], &online).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        [x[2], x[0], x[1]]
    );
    let b = &rows[0];
    assert_eq!(b.volume_id, vb);
    assert_eq!(b.folder_id, fb);
    assert!(b.offline, "Volume b ist nicht online");
    assert_eq!(b.path, Path::new("/mnt/b").join("x").join("b.tif"));
    assert_eq!(b.meta_state, MetaState::Pending);
    assert_eq!(b.hash_state, HashState::Pending);
    assert_eq!(b.sidecar_state, SidecarState::None);
    assert_eq!(b.edit_hash, None);
    assert_eq!(b.captured_at, None);

    let r = &rows[1];
    assert_eq!(r.volume_id, va);
    assert!(!r.offline);
    assert_eq!(
        r.path,
        Path::new("/mnt/a")
            .join("Fotos")
            .join("2026")
            .join("DSC_0001.NEF")
    );
    assert_eq!(r.file_name, "DSC_0001.NEF");
    assert_eq!(r.size, 4567);
    assert_eq!(r.mtime_ns, 123);
    assert_eq!(r.format.as_deref(), Some("raw:nef"));
    assert_eq!(r.compression.as_deref(), Some("lossless"));
    assert_eq!((r.width, r.height), (Some(6048), Some(4024)));
    assert_eq!(r.captured_at, Some(1_700_000_000));
    assert_eq!(r.sort_time, 1_700_000_000);
    assert_eq!(r.make.as_deref(), Some("NIKON CORPORATION"));
    assert_eq!(r.model.as_deref(), Some("NIKON Z 6_3"));
    assert_eq!(r.lens.as_deref(), Some("24-70"));
    assert_eq!(r.focal_len, Some(35.0));
    assert_eq!(r.iso, Some(400));
    assert_eq!(r.f_number, Some(2.8));
    assert_eq!(r.exposure_time.as_deref(), Some("1/250"));
    assert_eq!(
        r.meta,
        ImageMeta {
            rating: 4,
            color_label: Some(ColorLabel::Green),
            flag: ImageFlag::Pick
        }
    );
    assert!(!r.missing);
    assert_eq!(r.meta_state, MetaState::Done);
    assert_eq!(r.hash_state, HashState::Failed);
    assert_eq!(r.sidecar_state, SidecarState::Newer);
    assert_eq!(r.edit_hash, Some([7u8; 32]));
    assert_eq!(r.imported_at, T0);

    assert_eq!(rows[2].path, Path::new("/mnt/a").join("a.jpg"));

    // Mehr als 500 Ids (mehrere Statements), Reihenfolge = Eingabe, Unbekannte fallen weg.
    let viele: Vec<TestRow> = (0..1_234)
        .map(|n| TestRow::new(wurzel, &format!("v{n}.jpg")))
        .collect();
    let mut v = insert_test_rows(&conn, &viele);
    v.reverse();
    v.insert(600, ImageId(999_999));
    let got = fetch_rows(&conn, &v, &online).unwrap();
    v.remove(600);
    assert_eq!(got.iter().map(|r| r.id).collect::<Vec<_>>(), v);
}

#[test]
fn zaehler() {
    let td = TempDir::new("zaehler");
    let conn = td.open();
    let v = volume(&conn, "/mnt/a");
    let fa = folder(&conn, v, "a");
    let fb = folder(&conn, v, "b");
    let alt = import(&conn, 2);
    let neu = import(&conn, 4);
    let mut rows = Vec::new();
    // Letzter Import: 3 in a (Bewertung 0, 2, 4), 1 in b (Bewertung 0).
    for (n, (f, rating)) in [(fa, 0), (fa, 2), (fa, 4), (fb, 0)].into_iter().enumerate() {
        let mut r = TestRow::new(f, &format!("neu{n}.NEF"));
        r.import = Some(neu);
        r.meta.rating = rating;
        rows.push(r);
    }
    // Aelterer Import und ohne Import in a.
    for (n, imp) in [Some(alt), None].into_iter().enumerate() {
        let mut r = TestRow::new(fa, &format!("alt{n}.NEF"));
        r.import = imp;
        rows.push(r);
    }
    insert_test_rows(&conn, &rows);

    let mut f = alle();
    let r = query_result(&conn, &q(Source::All, f.clone()), &[], 7).unwrap();
    assert_eq!(r.generation, 7);
    assert_eq!(
        (
            r.ids.len(),
            r.filtered_total,
            r.source_total,
            r.hidden_last_import
        ),
        (6, 6, 6, 0)
    );
    f.min_rating = 3;
    let r = query_result(&conn, &q(Source::All, f.clone()), &[], 8).unwrap();
    assert_eq!(
        (
            r.ids.len(),
            r.filtered_total,
            r.source_total,
            r.hidden_last_import
        ),
        (1, 1, 6, 3)
    );
    let r = query_result(&conn, &q(ordner(fa, false), f.clone()), &[], 9).unwrap();
    assert_eq!(
        (r.filtered_total, r.source_total, r.hidden_last_import),
        (1, 5, 2)
    );
    let r = query_result(&conn, &q(Source::LastImport, f.clone()), &[], 10).unwrap();
    assert_eq!(
        (r.filtered_total, r.source_total, r.hidden_last_import),
        (1, 4, 3)
    );
    // Label-Filter: NULL-Label wird mitgezaehlt (nicht durch NULL-Logik verloren).
    f.min_rating = 0;
    f.color_labels = vec![ColorLabelFilter::Red];
    let r = query_result(&conn, &q(Source::All, f), &[], 11).unwrap();
    assert_eq!(
        (r.filtered_total, r.source_total, r.hidden_last_import),
        (0, 6, 4)
    );
}

#[test]
fn sticky_ueber_run_query() {
    let td = TempDir::new("sticky");
    let conn = td.open();
    let v = volume(&conn, "/mnt/a");
    let f = folder(&conn, v, "");
    let rows: Vec<TestRow> = (0..4)
        .map(|n| {
            let mut r = TestRow::new(f, &format!("DSC_{n}.NEF"));
            r.sort_time = n;
            r.meta.rating = 3;
            r
        })
        .collect();
    let x = insert_test_rows(&conn, &rows);
    let mut filter = alle();
    filter.sort = ImageSort::CreatedAsc;
    filter.min_rating = 3;
    let previous = run_query(&conn, &q(Source::All, filter.clone()), &[])
        .unwrap()
        .0;
    assert_eq!(previous, x);
    // Bild 2 wird auf 1 Stern gesetzt, passt nicht mehr, ist aber sticky.
    conn.execute("UPDATE images SET rating = 1 WHERE id = ?1", [x[1].0])
        .unwrap();
    let mut query = q(Source::All, filter);
    query.sticky = vec![x[1]];
    let (got, filtered, _) = run_query(&conn, &query, &previous).unwrap();
    assert_eq!(got, x);
    assert_eq!(filtered, 3, "Gesamtzahl ohne Sticky");
    // Aus dem Katalog entfernt: Sticky faellt weg.
    conn.execute("DELETE FROM images WHERE id = ?1", [x[1].0])
        .unwrap();
    let (got, _, _) = run_query(&conn, &query, &previous).unwrap();
    assert_eq!(got, [x[0], x[2], x[3]]);
}

#[test]
fn zustaende_hin_und_zurueck() {
    for s in [MetaState::Pending, MetaState::Done, MetaState::Failed] {
        assert_eq!(MetaState::from_sql(s.as_sql()), Some(s));
    }
    for s in [HashState::Pending, HashState::Done, HashState::Failed] {
        assert_eq!(HashState::from_sql(s.as_sql()), Some(s));
    }
    for s in [
        SidecarState::None,
        SidecarState::Ok,
        SidecarState::Newer,
        SidecarState::Corrupt,
        SidecarState::Unreadable,
        SidecarState::Mismatch,
    ] {
        assert_eq!(SidecarState::from_sql(s.as_sql()), Some(s));
    }
    assert_eq!(MetaState::from_sql("x"), None);
    assert_eq!(label_sql(None), None);
    assert_eq!(label_sql(Some(ColorLabel::Purple)), Some("purple"));
    assert_eq!(flag_sql(ImageFlag::Reject), "reject");
}
