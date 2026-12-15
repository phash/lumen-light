//! Kamera-Import (Plan N6 Task 17, Spec „Kamera-Import“, A26, A44, A46, A47,
//! A58, A59, A63, A70): Karten-Scan, Zielordner nach Aufnahmedatum, gestufte
//! Duplikatpruefung, atomare Kopie mit Hash im selben Durchgang, Abbrueche.
//! Die Karte kommt ueber die `LUMEN_CARD_ROOTS`-Liste
//! (`Catalog::__with_card_roots`, gleicher Pfad wie die Umgebungsvariable,
//! ohne prozessweite Variable in parallelen Tests).

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::*;
use lumen_catalog::card_import::{
    CardImportPlan, CardScanResult, free_bytes, names_equal, suffix_name, target_dir,
};
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::volumes::FakeVolumes;
use lumen_catalog::{CardId, Catalog, ImageId, JobKind, JobSummary, ThumbCache, VolumeKind};
use lumen_core::library::meta::ImageMetaPatch;
use sha2::{Digest, Sha256};

// ------------------------------------------------------------ Helfer

/// Minimales EXIF-JPEG: `DateTimeOriginal = datum`, `salz` als COM-Segment
/// (gleich lange Salze ergeben gleich grosse Dateien mit anderem Inhalt).
fn exif_jpeg(datum: Option<&str>, salz: &[u8]) -> Vec<u8> {
    let basis = jpeg();
    let mut out = vec![0xFF, 0xD8];
    if let Some(datum) = datum {
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        t.extend(1u16.to_le_bytes());
        t.extend(0x8769u16.to_le_bytes());
        t.extend(4u16.to_le_bytes());
        t.extend(1u32.to_le_bytes());
        t.extend(26u32.to_le_bytes());
        t.extend(0u32.to_le_bytes());
        t.extend(1u16.to_le_bytes());
        t.extend(0x9003u16.to_le_bytes());
        t.extend(2u16.to_le_bytes());
        t.extend(20u32.to_le_bytes());
        t.extend(44u32.to_le_bytes());
        t.extend(0u32.to_le_bytes());
        let mut d = datum.as_bytes().to_vec();
        d.resize(19, b' ');
        d.push(0);
        t.extend(d);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(t);
        out.extend([0xFF, 0xE1]);
        out.extend(u16::try_from(app1.len() + 2).unwrap().to_be_bytes());
        out.extend(app1);
    }
    out.extend([0xFF, 0xFE]);
    out.extend(u16::try_from(salz.len() + 2).unwrap().to_be_bytes());
    out.extend(salz);
    out.extend(&basis[2..]);
    out
}

/// mtime einer Datei setzen (Sekunden seit 1970).
fn setze_mtime(p: &Path, secs: u64) {
    let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

fn sha(p: &Path) -> [u8; 32] {
    Sha256::digest(std::fs::read(p).unwrap()).into()
}

/// Name → (Groesse, mtime ns, SHA-256) aller Dateien unter `dir`.
fn inventar(dir: &Path) -> BTreeMap<String, (u64, i64, [u8; 32])> {
    let mut out = BTreeMap::new();
    let mut stapel = vec![dir.to_path_buf()];
    while let Some(d) = stapel.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                stapel.push(p);
            } else {
                let rel = p
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let mtime = m
                    .modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos() as i64;
                out.insert(rel, (m.len(), mtime, sha(&p)));
            }
        }
    }
    out
}

/// Nur die Dateinamen unter `dir` (relativ).
fn dateien(dir: &Path) -> Vec<String> {
    inventar(dir).into_keys().collect()
}

/// Temp-Ordner mit Karte `karte/DCIM/100NIKON/` und Ziel `fotos`.
struct Aufbau {
    t: TempDir,
    karte: PathBuf,
    dcim: PathBuf,
    ziel: PathBuf,
}

fn aufbau(name: &str) -> Aufbau {
    let t = TempDir::new(name);
    let karte = kanonisch(&t.0).join("karte");
    let dcim = karte.join("DCIM/100NIKON");
    std::fs::create_dir_all(&dcim).unwrap();
    let ziel = kanonisch(&t.0).join("fotos");
    Aufbau {
        t,
        karte,
        dcim,
        ziel,
    }
}

/// Katalog mit Testquelle (festes Volume am Temp-Ordner plus `extra`) und
/// der Karte aus der Pfadliste; wartet auf `Opened`, `Volumes` und
/// `CardDetected`.
fn katalog_karte(
    a: &Aufbau,
    extra: Vec<lumen_catalog::VolumeInfo>,
) -> (Catalog, FakeVolumes, Vec<CatalogEvent>, CardId) {
    let mut vols = vec![volume("uuid:test:/", &a.t.0, VolumeKind::Fixed)];
    vols.extend(extra);
    let fake = FakeVolumes::new(vols);
    let cat = Catalog::__with_card_roots(
        a.t.paths(),
        still(),
        Box::new(fake.clone()),
        vec![a.karte.clone()],
    );
    let mut rest = Vec::new();
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Opened(_) => Some(()),
        CatalogEvent::OpenFailed(err) => panic!("OpenFailed: {err:?}"),
        _ => None,
    });
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(_) => Some(()),
        _ => None,
    });
    let card = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::CardDetected(c) => Some(c.id.clone()),
        _ => None,
    });
    (cat, fake, rest, card)
}

fn scan(cat: &Catalog, rest: &mut Vec<CatalogEvent>, card: &CardId, ziel: &Path) -> CardScanResult {
    let job = cat.card_scan(card.clone(), ziel.to_path_buf());
    let r = warte(cat, rest, |e| match e {
        CatalogEvent::CardScan { job: j, result } if *j == job => Some((**result).clone()),
        _ => None,
    });
    let (kind, _) = job_ende(cat, rest, job);
    assert_eq!(kind, JobKind::CardScan);
    r
}

/// Alle Gruppen importieren (Dialog „Alle“), wartet auf `JobDone`.
fn importiere(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    card: &CardId,
    ziel: &Path,
) -> JobSummary {
    let s = scan(cat, rest, card, ziel);
    let job = cat.card_import(CardImportPlan {
        card: card.clone(),
        target_root: ziel.to_path_buf(),
        dates: s.groups.iter().map(|g| g.date).collect(),
    });
    let (kind, summary) = job_ende(cat, rest, job);
    assert_eq!(kind, JobKind::CardImport);
    summary
}

/// Tagesordner des Datums (Kamerazeit) unter `ziel`.
fn tag(ziel: &Path, y: i32, m: u8, d: u8) -> PathBuf {
    ziel.join(format!("{y:04}"))
        .join(format!("{y:04}-{m:02}-{d:02}"))
}

/// Zeilen (file_name, source_name, import_id, hash_state, content_sha256).
#[allow(clippy::type_complexity)]
fn zeilen(
    paths: &lumen_catalog::CatalogPaths,
) -> Vec<(String, Option<String>, Option<i64>, String, Option<Vec<u8>>)> {
    let c = direkt(paths);
    let mut st = c
        .prepare(
            "SELECT file_name, source_name, import_id, hash_state, content_sha256 FROM images
             ORDER BY file_name",
        )
        .unwrap();
    st.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// `.lumen-tmp-*` unter `dir`.
fn temps(dir: &Path) -> Vec<String> {
    dateien(dir)
        .into_iter()
        .filter(|n| n.rsplit('/').next().unwrap().starts_with(".lumen-tmp-"))
        .collect()
}

/// Haken, der den Kopier-Thread anhaelt, bis der Test ihn freigibt.
struct Halt {
    an: Receiver<PathBuf>,
    los: SyncSender<()>,
}

#[allow(clippy::type_complexity)]
fn halt() -> (Halt, Arc<dyn Fn(&Path) + Send + Sync>) {
    let (an_tx, an) = sync_channel::<PathBuf>(1);
    let (los, los_rx) = sync_channel::<()>(1);
    let los_rx = Mutex::new(los_rx);
    let f = move |p: &Path| {
        let _ = an_tx.send(p.to_path_buf());
        let _ = los_rx.lock().unwrap().recv_timeout(WARTEN);
    };
    (Halt { an, los }, Arc::new(f))
}

fn korpus(name: &str, ziel: &Path) -> Option<PathBuf> {
    match lumen_raw::testutil::fixture(name) {
        Some(src) => {
            std::fs::create_dir_all(ziel).unwrap();
            let p = ziel.join(name);
            std::fs::copy(src, &p).unwrap();
            Some(p)
        }
        None => {
            assert!(!lumen_raw::testutil::require_fixtures(), "{name} fehlt");
            None
        }
    }
}

/// Lokale Wanduhr eines Unix-Zeitpunkts (wie der Katalog, A8).
fn ortszeit(secs: i64) -> i64 {
    lumen_raw::local_wall_clock(secs).unwrap_or(secs)
}

/// (Jahr, Monat, Tag) naiver Sekunden.
fn datum(secs: i64) -> (i32, u8, u8) {
    let p = target_dir(Path::new("/"), Some(secs), 0);
    let tag = p.file_name().unwrap().to_str().unwrap().to_owned();
    (
        tag[0..4].parse().unwrap(),
        tag[5..7].parse().unwrap(),
        tag[8..10].parse().unwrap(),
    )
}

// ------------------------------------------------------------ Reine Funktionen

#[test]
fn reine_funktionen() {
    // 2026-12-04 10:00:00 als naive Sekunden.
    let s = 1_796_378_400;
    assert_eq!(
        target_dir(Path::new("/f"), Some(s), 0),
        PathBuf::from("/f/2026/2026-12-04")
    );
    assert_eq!(
        target_dir(Path::new("/f"), None, s),
        PathBuf::from("/f/2026/2026-12-04")
    );
    assert_eq!(suffix_name("DSC_0001.NEF", 1), "DSC_0001.NEF");
    assert_eq!(suffix_name("DSC_0001.NEF", 2), "DSC_0001-2.NEF");
    assert_eq!(suffix_name("DSC_0001.NEF", 3), "DSC_0001-3.NEF");
    assert_eq!(suffix_name("ohne", 2), "ohne-2");
    assert!(names_equal("DSC_0001.NEF", "dsc_0001.nef", true));
    assert!(!names_equal("DSC_0001.NEF", "dsc_0001.nef", false));
    assert!(names_equal("DSC_0001.NEF", "DSC_0001.NEF", false));
}

// ------------------------------------------------------------ Zielordner

#[test]
fn zielordner_nach_exif_und_mtime() {
    let a = aufbau("ziel-exif");
    let mit = a.dcim.join("A.JPG");
    datei(&mit, &exif_jpeg(Some("2026:12:04 10:00:00"), b"a"));
    let ohne = a.dcim.join("B.JPG");
    datei(&ohne, &exif_jpeg(None, b"b"));
    // 2025-06-07 12:00 UTC; erwartet wird die Ortszeit (A8).
    setze_mtime(&ohne, 1_749_297_600);
    datei(&a.dcim.join("M0001.MOV"), b"film");
    let raw = korpus("Olympus_E-M5.ORF", &a.dcim);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.other_files, 1);
    assert_eq!(s.card.id, card);
    let n_bilder = 2 + usize::from(raw.is_some());
    assert_eq!(
        s.groups.iter().map(|g| g.files.len()).sum::<usize>(),
        n_bilder
    );
    // Absteigend nach Datum.
    let daten: Vec<_> = s.groups.iter().map(|g| g.date).collect();
    let mut sortiert = daten.clone();
    sortiert.sort_by(|x, y| y.cmp(x));
    assert_eq!(daten, sortiert);
    let mtime_tag = datum(ortszeit(1_749_297_600));
    let g = s.groups.iter().find(|g| g.date == mtime_tag).unwrap();
    assert_eq!(g.from_mtime, 1, "Datum aus Dateizeit");
    let g = s.groups.iter().find(|g| g.date == (2026, 12, 4)).unwrap();
    assert_eq!(g.from_mtime, 0);
    assert!(s.groups.iter().all(|g| !g.likely_present));
    // Gleiches Dateisystem; andere Tests schreiben parallel.
    let frei = free_bytes(&a.ziel).unwrap();
    assert!(s.free_at_target.unwrap().abs_diff(frei) < 1 << 30);

    let job = cat.card_import(CardImportPlan {
        card: card.clone(),
        target_root: a.ziel.clone(),
        dates: daten,
    });
    let (_, sum) = job_ende(&cat, &mut rest, job);
    assert_eq!(sum.added, n_bilder as u64, "{sum:?}");
    assert!(tag(&a.ziel, 2026, 12, 4).join("A.JPG").is_file());
    let (y, m, d) = mtime_tag;
    assert!(tag(&a.ziel, y, m, d).join("B.JPG").is_file());
    let mut geprueft = 0;
    if let Some(raw) = raw {
        let kopf = lumen_raw::read_head_path(&raw).unwrap();
        let soll = target_dir(&a.ziel, kopf.captured_at, 0);
        assert!(kopf.captured_at.is_some());
        assert!(soll.join("Olympus_E-M5.ORF").is_file(), "{soll:?}");
        geprueft += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(geprueft, 1);
    }
    // mtime der Kopie = mtime der Quelle.
    let q = std::fs::metadata(&ohne).unwrap().modified().unwrap();
    let k = std::fs::metadata(tag(&a.ziel, y, m, d).join("B.JPG"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(q, k);
    ohne_fehler(&rest);
}

#[test]
fn kamera_import_ungueltiges_datum_mtime_ordner() {
    let a = aufbau("ziel-null");
    let p = a.dcim.join("NULL.JPG");
    datei(&p, &exif_jpeg(Some("0000:00:00 00:00:00"), b"n"));
    setze_mtime(&p, 1_749_297_600);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.groups.len(), 1);
    assert_eq!(s.groups[0].from_mtime, 1);
    assert_eq!(s.groups[0].files[0].captured_at, None);
    let sum = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(sum.added, 1);
    let (y, m, d) = datum(ortszeit(1_749_297_600));
    assert!(tag(&a.ziel, y, m, d).join("NULL.JPG").is_file());
    assert!(!a.ziel.join("0000").exists());
    assert!(dateien(&a.ziel).iter().all(|n| !n.contains("0000-00-00")));
}

// ------------------------------------------------------------ Duplikate

#[test]
fn zweiter_lauf_alles_uebersprungen_ohne_schreiben() {
    let a = aufbau("zweiter-lauf");
    for (i, n) in ["DSC_0001.JPG", "DSC_0002.JPG", "DSC_0003.JPG"]
        .iter()
        .enumerate()
    {
        datei(
            &a.dcim.join(n),
            &exif_jpeg(Some("2026:12:04 10:00:00"), &[b'0' + i as u8]),
        );
    }
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let erst = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(erst.added, 3);
    let vorher = inventar(&a.ziel);
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    assert!(s.groups.iter().all(|g| g.likely_present), "{s:?}");
    let job = cat.card_import(CardImportPlan {
        card: card.clone(),
        target_root: a.ziel.clone(),
        dates: s.groups.iter().map(|g| g.date).collect(),
    });
    let (_, zweit) = job_ende(&cat, &mut rest, job);
    assert_eq!(zweit.added, 0);
    assert_eq!(zweit.skipped, 3);
    assert_eq!(inventar(&a.ziel), vorher);
    assert_eq!(zeilen(&a.t.paths()).len(), 3);
    ohne_fehler(&rest);
}

#[test]
fn kein_minus_3_nach_minus_2() {
    let a = aufbau("minus-2");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"KARTE"),
    );
    // Gleicher Name, gleiche Groesse, anderer Inhalt im Zielordner.
    let fremd = tag(&a.ziel, 2026, 12, 4).join("DSC_0001.JPG");
    datei(&fremd, &exif_jpeg(Some("2026:12:04 10:00:00"), b"FREMD"));
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s1 = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s1.added, 1);
    assert!(tag(&a.ziel, 2026, 12, 4).join("DSC_0001-2.JPG").is_file());
    for lauf in 2..=3 {
        let s = importiere(&cat, &mut rest, &card, &a.ziel);
        assert_eq!((s.added, s.skipped), (0, 1), "Lauf {lauf}: {s:?}");
    }
    assert!(!tag(&a.ziel, 2026, 12, 4).join("DSC_0001-3.JPG").exists());
    assert_eq!(
        dateien(&a.ziel),
        [
            "2026/2026-12-04/DSC_0001-2.JPG",
            "2026/2026-12-04/DSC_0001.JPG"
        ]
    );
}

#[test]
fn gleicher_name_andere_groesse_neu() {
    let a = aufbau("andere-groesse");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"k"),
    );
    let fremd = tag(&a.ziel, 2026, 12, 4).join("DSC_0001.JPG");
    datei(
        &fremd,
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"viel laenger"),
    );
    let vorher = sha(&fremd);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 1);
    assert_eq!(sha(&fremd), vorher, "vorhandene Datei unberuehrt");
    let neu = tag(&a.ziel, 2026, 12, 4).join("DSC_0001-2.JPG");
    assert_eq!(sha(&neu), sha(&a.dcim.join("DSC_0001.JPG")));
}

#[test]
fn gleicher_name_gleiche_groesse_anderer_inhalt_minus_2() {
    let a = aufbau("anderer-inhalt");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"AAAA"),
    );
    let fremd = tag(&a.ziel, 2026, 12, 4).join("DSC_0001.JPG");
    datei(&fremd, &exif_jpeg(Some("2026:12:04 10:00:00"), b"BBBB"));
    let vorher = sha(&fremd);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 1);
    assert_eq!(sha(&fremd), vorher);
    let z = zeilen(&a.t.paths());
    assert_eq!(z.len(), 1);
    assert_eq!(z[0].0, "DSC_0001-2.JPG");
    assert_eq!(z[0].1.as_deref(), Some("DSC_0001.JPG"), "source_name");
}

/// Windows (NTFS im Temp-Ordner) kennt keine Gross/Klein-Zwillinge: die
/// zweite Datei ueberschreibt schon auf der „Karte“ die erste (Task 22). Das
/// Verhalten auf einem case-insensitiven Ziel prueft der Linux-Lauf
/// (`ci = true`).
#[cfg(windows)]
#[test]
fn kamera_import_gross_klein_zwillinge() {
    eprintln!("SKIP kamera_import_gross_klein_zwillinge (Windows)");
}

#[cfg(unix)]
#[test]
fn kamera_import_gross_klein_zwillinge() {
    for ci in [false, true] {
        let a = aufbau(if ci { "zwilling-ci" } else { "zwilling-cs" });
        datei(
            &a.dcim.join("DSC_0001.JPG"),
            &exif_jpeg(Some("2026:12:04 10:00:00"), b"gross"),
        );
        datei(
            &a.dcim.join("dsc_0001.jpg"),
            &exif_jpeg(Some("2026:12:04 10:00:00"), b"klein"),
        );
        std::fs::create_dir_all(&a.ziel).unwrap();
        let mut v = volume("uuid:ziel:/", &a.ziel, VolumeKind::Fixed);
        v.case_insensitive = ci;
        let (cat, _f, mut rest, card) = katalog_karte(&a, vec![v]);
        let s = importiere(&cat, &mut rest, &card, &a.ziel);
        assert_eq!(s.added, 2, "ci={ci}: {s:?}");
        let tagdir = tag(&a.ziel, 2026, 12, 4);
        let soll: Vec<String> = if ci {
            vec!["DSC_0001.JPG".into(), "dsc_0001-2.jpg".into()]
        } else {
            vec!["DSC_0001.JPG".into(), "dsc_0001.jpg".into()]
        };
        let ist: Vec<String> = dateien(&tagdir);
        assert_eq!(ist, soll, "ci={ci}");
        assert_eq!(
            sha(&tagdir.join(&soll[1])),
            sha(&a.dcim.join("dsc_0001.jpg"))
        );
        ohne_fehler(&rest);
    }
}

#[test]
fn kandidat_offline_ohne_hash_kopiert_und_gezaehlt() {
    let a = aufbau("offline-kandidat");
    let bytes = exif_jpeg(Some("2026:12:04 10:00:00"), b"x");
    datei(&a.dcim.join("DSC_0001.JPG"), &bytes);
    let usb = kanonisch(&a.t.0).join("usb");
    datei(&usb.join("alt/DSC_0001.JPG"), &bytes);
    let usb_vol = volume("uuid:usb:/", &usb, VolumeKind::Removable);
    let (cat, fake, mut rest, card) = katalog_karte(&a, vec![usb_vol]);
    let job = cat.import_folder(usb.join("alt"));
    job_ende(&cat, &mut rest, job);
    // USB abziehen: der Kandidat ist offline und hat keinen Hash (A24).
    fake.set(vec![volume("uuid:test:/", &a.t.0, VolumeKind::Fixed)]);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(v) if v.iter().any(|s| !s.online) => Some(()),
        _ => None,
    });
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 1, "{s:?}");
    assert_eq!(s.dup_unchecked, 1);
    assert!(tag(&a.ziel, 2026, 12, 4).join("DSC_0001.JPG").is_file());
}

// ------------------------------------------------------------ Karte unberuehrt

#[test]
fn karte_inventar_vorher_gleich_nachher() {
    let a = aufbau("inventar");
    for i in 0..3u8 {
        datei(
            &a.dcim.join(format!("DSC_000{i}.JPG")),
            &exif_jpeg(Some("2026:12:04 10:00:00"), &[i]),
        );
    }
    datei(&a.dcim.join("M0001.MOV"), b"film");
    datei(&a.karte.join("DCIM/NIKON001.DSC"), b"x");
    let vorher = inventar(&a.karte);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 3);
    let _ = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(inventar(&a.karte), vorher);
}

#[cfg(unix)]
#[test]
fn karte_schreibgeschuetzt_laeuft() {
    // SAFETY: geteuid hat keine Vorbedingungen.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("SKIP karte_schreibgeschuetzt_laeuft (root)");
        return;
    }
    let a = aufbau("schreibgeschuetzt");
    for i in 0..2u8 {
        datei(
            &a.dcim.join(format!("DSC_000{i}.JPG")),
            &exif_jpeg(Some("2026:12:04 10:00:00"), &[i]),
        );
    }
    let modus = |frei: bool| {
        let st = std::process::Command::new("chmod")
            .args(["-R", if frei { "u+w" } else { "a-w" }])
            .arg(&a.karte)
            .status()
            .unwrap();
        assert!(st.success());
    };
    modus(false);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    modus(true);
    assert_eq!(s.added, 2, "{s:?}");
    assert!(s.errors.is_empty());
}

#[cfg(windows)]
#[test]
fn karte_schreibgeschuetzt_laeuft() {
    eprintln!("SKIP karte_schreibgeschuetzt_laeuft (Windows)");
}

#[test]
fn keine_lumen_oder_xmp_auf_karte() {
    let a = aufbau("karte-a47");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"a"),
    );
    let mut kv = volume("uuid:karte:/", &a.karte, VolumeKind::Removable);
    kv.is_card = true;
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![kv]);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 1);
    // Kartenordner zusaetzlich verknuepfen (A23) und das Kartenbild
    // bearbeiten/bewerten: der Katalog darf keinen Schreibauftrag fuer die
    // Karte erzeugen (A47).
    let job = cat.import_folder(a.karte.clone());
    job_ende(&cat, &mut rest, job);
    let id: i64 = wert(
        &a.t.paths(),
        "SELECT i.id FROM images i JOIN folders f ON f.id = i.folder_id
         JOIN volumes v ON v.id = f.volume_id WHERE v.is_card = 1",
    );
    let id = ImageId(id);
    cat.upsert_edit(id, &stand(0.5), jetzt_ms(), None, 1);
    cat.set_meta(
        vec![id],
        ImageMetaPatch {
            rating: Some(4),
            ..ImageMetaPatch::default()
        },
        2,
    );
    cat.sidecar_failed(id);
    cat.reconcile(lumen_catalog::ReconcileReason::Focus);
    cat.__writer_barrier();
    rest.extend(cat.poll());
    for e in &rest {
        if let CatalogEvent::PendingWrites { sidecar } = e {
            assert!(sidecar.iter().all(|(i, _, _)| *i != id), "{sidecar:?}");
        }
    }
    let n: i64 = wert(
        &a.t.paths(),
        &format!(
            "SELECT count(*) FROM pending_writes WHERE image_id = {}",
            id.0
        ),
    );
    assert_eq!(n, 0);
    let auf_karte: Vec<String> = dateien(&a.karte)
        .into_iter()
        .filter(|n| n.ends_with(".lumen") || n.ends_with(".xmp"))
        .collect();
    assert!(auf_karte.is_empty(), "{auf_karte:?}");
}

/// Kartenordner zuerst verknuepft (A23, „Trotzdem verknüpfen“): die
/// Kartenzeilen zeigen auf die Karte selbst und sind keine Duplikate.
#[test]
fn karte_vorher_verknuepft_kein_duplikat() {
    let a = aufbau("karte-verknuepft");
    for (i, n) in ["DSC_0001.JPG", "DSC_0002.JPG"].iter().enumerate() {
        datei(
            &a.dcim.join(n),
            &exif_jpeg(Some("2026:12:04 10:00:00"), &[b'0' + i as u8]),
        );
    }
    let mut kv = volume("uuid:karte:/", &a.karte, VolumeKind::Removable);
    kv.is_card = true;
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![kv]);
    let job = cat.import_folder(a.karte.clone());
    job_ende(&cat, &mut rest, job);
    let n: i64 = wert(
        &a.t.paths(),
        "SELECT count(*) FROM images i JOIN folders f ON f.id = i.folder_id
         JOIN volumes v ON v.id = f.volume_id WHERE v.is_card = 1",
    );
    assert_eq!(n, 2);
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    assert!(s.groups.iter().all(|g| !g.likely_present), "{s:?}");
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 2, "{s:?}");
    assert_eq!(s.skipped, 0, "{s:?}");
    assert_eq!(dateien(&tag(&a.ziel, 2026, 12, 4)).len(), 2);
}

// ------------------------------------------------------------ Abbrueche

#[test]
fn abbruch_vor_rename_keine_endnamen_keine_zeile() {
    let a = aufbau("vor-rename");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"a"),
    );
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    cat.__fail_before_rename(0);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 0);
    assert!(!s.errors.is_empty(), "{s:?}");
    assert!(dateien(&a.ziel).is_empty(), "{:?}", dateien(&a.ziel));
    assert!(zeilen(&a.t.paths()).is_empty());
}

#[test]
fn platte_voll() {
    let Some(voll) = std::env::var_os("LUMEN_TEST_FULL_FS") else {
        eprintln!("SKIP platte_voll (LUMEN_TEST_FULL_FS nicht gesetzt)");
        return;
    };
    let voll = kanonisch(Path::new(&voll));
    let a = aufbau("platte-voll");
    // 80 MiB passen nicht auf das 64-MiB-Dateisystem.
    let gross = a.dcim.join("GROSS.JPG");
    let mut b = exif_jpeg(Some("2026:12:04 10:00:00"), b"g");
    b.resize(80 << 20, 0);
    datei(&gross, &b);
    let ziel = voll.join(format!("ziel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ziel);
    std::fs::create_dir_all(&ziel).unwrap();
    let vv = volume("uuid:voll:/", &voll, VolumeKind::Fixed);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![vv]);
    let s = importiere(&cat, &mut rest, &card, &ziel);
    let liste = dateien(&ziel);
    let _ = std::fs::remove_dir_all(&ziel);
    assert_eq!(s.added, 0, "{s:?}");
    assert!(
        s.errors
            .iter()
            .any(|(_, m)| m.contains(lumen_catalog::DISK_FULL_TEXT)),
        "{s:?}"
    );
    assert!(liste.is_empty(), "{liste:?}");
    assert!(zeilen(&a.t.paths()).is_empty());
}

#[test]
fn karte_gezogen() {
    let a = aufbau("gezogen");
    for i in 0..3u8 {
        datei(
            &a.dcim.join(format!("DSC_000{i}.JPG")),
            &exif_jpeg(Some("2026:12:04 10:00:00"), &[i]),
        );
    }
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let dcim = a.dcim.clone();
    cat.__on_card_copy(Some(Arc::new(move |i: usize, _p: &Path| {
        if i == 1 {
            std::fs::rename(&dcim, dcim.with_file_name("100NIKOX")).unwrap();
        }
    })));
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert!(s.card_removed, "{s:?}");
    assert_eq!(s.added, 1);
    assert!(temps(&a.ziel).is_empty());
    assert_eq!(zeilen(&a.t.paths()).len(), 1);
}

#[test]
fn nutzer_abbruch_temp_weg() {
    let a = aufbau("abbruch");
    for i in 0..3u8 {
        datei(
            &a.dcim.join(format!("DSC_000{i}.JPG")),
            &exif_jpeg(Some("2026:12:04 10:00:00"), &[i]),
        );
    }
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let (h, f) = halt();
    cat.__on_card_copy(Some(Arc::new(move |i: usize, p: &Path| {
        if i == 1 {
            f(p);
        }
    })));
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    let job = cat.card_import(CardImportPlan {
        card: card.clone(),
        target_root: a.ziel.clone(),
        dates: s.groups.iter().map(|g| g.date).collect(),
    });
    h.an.recv_timeout(WARTEN).unwrap();
    cat.cancel(job);
    h.los.send(()).unwrap();
    let (_, sum) = job_ende(&cat, &mut rest, job);
    assert!(sum.cancelled);
    assert_eq!(sum.added, 1);
    assert!(temps(&a.ziel).is_empty(), "{:?}", temps(&a.ziel));
    assert_eq!(dateien(&a.ziel), ["2026/2026-12-04/DSC_0000.JPG"]);
    assert_eq!(zeilen(&a.t.paths()).len(), 1);
}

// ------------------------------------------------------------ Hash und Zeile

#[test]
fn hash_im_kopierdurchgang() {
    let a = aufbau("hash-kopie");
    let p = a.dcim.join("DSC_0001.JPG");
    datei(&p, &exif_jpeg(Some("2026:12:04 10:00:00"), b"h"));
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 1);
    let kopie = tag(&a.ziel, 2026, 12, 4).join("DSC_0001.JPG");
    let z = zeilen(&a.t.paths());
    assert_eq!(z[0].3, "done");
    assert_eq!(z[0].4.as_deref(), Some(&sha(&kopie)[..]));
    let st = cat.__card_read_stats();
    let len = std::fs::metadata(&p).unwrap().len();
    assert_eq!(st.bytes.get(&p).copied(), Some(len), "{st:?}");
    assert_eq!(st.opens_by.get(&p).copied(), Some(1), "{st:?}");
}

#[test]
fn watcher_zeile_wird_ueberschrieben() {
    let a = aufbau("watcher-a44");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"w"),
    );
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let (h, f) = halt();
    cat.__after_card_rename(Some(f));
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    let job = cat.card_import(CardImportPlan {
        card: card.clone(),
        target_root: a.ziel.clone(),
        dates: s.groups.iter().map(|g| g.date).collect(),
    });
    let endname = h.an.recv_timeout(WARTEN).unwrap();
    let watcher_id = cat.__insert_from_watcher(endname).expect("Watcher-Zeile");
    h.los.send(()).unwrap();
    let (_, sum) = job_ende(&cat, &mut rest, job);
    assert_eq!(sum.added, 1);
    let z = zeilen(&a.t.paths());
    assert_eq!(z.len(), 1, "{z:?}");
    assert_eq!(z[0].2, sum.import_id.map(|i| i.0));
    assert_eq!(z[0].1.as_deref(), Some("DSC_0001.JPG"));
    assert_eq!(z[0].3, "done");
    let id: i64 = wert(&a.t.paths(), "SELECT id FROM images");
    assert_eq!(id, watcher_id.0);
}

#[test]
fn kamera_import_metadaten_nachgezogen() {
    let a = aufbau("metadaten");
    let Some(raw) = korpus("Canon_EOS_R.CR3", &a.dcim) else {
        eprintln!("SKIP kamera_import_metadaten_nachgezogen (Korpus)");
        return;
    };
    let kopf = lumen_raw::read_head_path(&raw).unwrap();
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    cat.__hold_phase2(true);
    let job = cat.card_import(CardImportPlan {
        card: card.clone(),
        target_root: a.ziel.clone(),
        dates: s.groups.iter().map(|g| g.date).collect(),
    });
    let paths = a.t.paths();
    warte_db(&cat, &mut rest, || {
        direkt(&paths)
            .query_row("SELECT meta_state FROM images", [], |r| {
                r.get::<_, String>(0)
            })
            .is_ok_and(|m| m == "pending")
    });
    cat.__hold_phase2(false);
    let (_, sum) = job_ende(&cat, &mut rest, job);
    assert_eq!(sum.added, 1);
    let kopie = target_dir(&a.ziel, kopf.captured_at, 0).join("Canon_EOS_R.CR3");
    let src = lumen_raw::RawSource::open(&kopie).unwrap();
    let cx = lumen_raw::TaskCx::default();
    let m = lumen_raw::read_meta(&src, &lumen_raw::DecoderRegistry::with_builtin(), &cx).unwrap();
    let c = direkt(&paths);
    let (state, make, model, iso): (String, Option<String>, Option<String>, Option<u32>) = c
        .query_row("SELECT meta_state, make, model, iso FROM images", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!(state, "done");
    assert_eq!(make.as_deref(), Some(m.make.trim()));
    assert_eq!(model.as_deref(), Some(m.model.trim()));
    assert_eq!(iso, m.iso);
}

#[cfg(target_os = "linux")]
#[test]
fn kamera_import_kopf_ohne_atime() {
    let a = aufbau("noatime");
    for i in 0..2u8 {
        datei(
            &a.dcim.join(format!("DSC_000{i}.JPG")),
            &exif_jpeg(Some("2026:12:04 10:00:00"), &[i]),
        );
    }
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 2);
    let st = cat.__card_read_stats();
    assert_eq!(st.opens, 2, "{st:?}");
    // Eigene Dateien: O_NOATIME erlaubt; sonst zaehlt der EPERM-Rueckfall.
    assert_eq!(st.noatime + st.eperm_fallback, st.opens, "{st:?}");
    assert_eq!(st.noatime, 2, "{st:?}");
}

#[cfg(windows)]
#[test]
fn kamera_import_kopf_ohne_atime() {
    eprintln!("SKIP kamera_import_kopf_ohne_atime (Windows)");
}

#[test]
fn free_bytes_existierender_vorfahr() {
    let t = TempDir::new("frei");
    let tief = t.0.join("gibt/es/nicht");
    let frei = free_bytes(&tief).expect("Vorfahr");
    assert!(frei > 0);
    let basis = free_bytes(&t.0).unwrap();
    // Gleiches Dateisystem; andere Tests schreiben parallel.
    assert!(frei.abs_diff(basis) < 1 << 30, "{frei} {basis}");
    let (cat, _f, mut rest) = katalog(&t, vec![]);
    cat.free_space(tief.clone(), 7);
    let (pfad, bytes) = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::FreeSpace {
            req: 7,
            path,
            bytes,
        } => Some((path.clone(), *bytes)),
        _ => None,
    });
    assert_eq!(pfad, tief);
    assert!(bytes.is_some_and(|b| b > 0));
}

#[test]
fn kamera_import_hash_als_thumb_signatur() {
    let a = aufbau("thumb-sig");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"t"),
    );
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 1);
    let paths = a.t.paths();
    let (id, hash): (i64, Vec<u8>) = direkt(&paths)
        .query_row("SELECT id, content_sha256 FROM images", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    let reader = ThumbCache::open_reader(&cat.thumbs_path()).unwrap();
    let e = reader.get(ImageId(id), 400).expect("400er");
    assert_eq!(&e.src_sig[..], &hash[..]);
    assert_eq!(cat.__rekey_count(), 0, "kein Umschluesseln (A70)");
}

#[test]
fn temp_aelter_1h_beim_start_geloescht() {
    let a = aufbau("temp-start");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"a"),
    );
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 1);
    cat.shutdown();
    let alt = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        - 2 * 3600;
    let tagdir = tag(&a.ziel, 2026, 12, 4);
    let alt_tag = tagdir.join(".lumen-tmp-0123456789abcdef-A.JPG");
    let alt_wurzel = a.ziel.join(".lumen-tmp-0123456789abcdef-B.JPG");
    let jung = tagdir.join(".lumen-tmp-fedcba9876543210-C.JPG");
    let fremd = kanonisch(&a.t.0).join("fremd/.lumen-tmp-0123456789abcdef-D.JPG");
    for p in [&alt_tag, &alt_wurzel, &jung, &fremd] {
        datei(p, b"halb");
    }
    for p in [&alt_tag, &alt_wurzel, &fremd] {
        setze_mtime(p, alt);
    }
    let (cat, _f, mut rest, _card) = katalog_karte(&a, vec![]);
    warte_db(&cat, &mut rest, || {
        !alt_tag.exists() && !alt_wurzel.exists()
    });
    // Einen Moment spaeter: die anderen bleiben.
    std::thread::sleep(Duration::from_millis(200));
    assert!(jung.exists(), "juenger als 1 h");
    assert!(fremd.exists(), "nicht unter Katalog-Ordnern");
}

// ------------------------------------------------------------ Nie auf die Karte (CATALOGA-1)

/// `set_photo_root` → Ergebnis von `MetaDone { req }`.
fn photo_root(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    root: &Path,
    req: u64,
) -> Result<(), String> {
    cat.set_photo_root(root.to_path_buf(), req);
    warte(cat, rest, |e| match e {
        CatalogEvent::MetaDone { req: r, result } if *r == req => Some(result.clone()),
        _ => None,
    })
}

#[test]
fn ziel_auf_karte_abgelehnt() {
    let a = aufbau("ziel-karte");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"a"),
    );
    let vorher = inventar(&a.karte);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let ziel = a.karte.join("Fotos");
    let s = importiere(&cat, &mut rest, &card, &ziel);
    assert_eq!(s.added, 0, "{s:?}");
    assert!(s.target_on_card, "{s:?}");
    assert!(
        s.errors
            .iter()
            .any(|(_, m)| m == lumen_catalog::TARGET_ON_CARD_TEXT),
        "{s:?}"
    );
    assert!(!ziel.exists());
    assert_eq!(inventar(&a.karte), vorher);
    assert!(zeilen(&a.t.paths()).is_empty());
    assert!(cat.target_on_card(&ziel));
    assert!(!cat.target_on_card(&a.ziel));
}

#[test]
fn photo_root_auf_karte_abgelehnt() {
    let a = aufbau("wurzel-karte");
    let (cat, _f, mut rest, _card) = katalog_karte(&a, vec![]);
    let ziel = a.karte.join("Fotos");
    let r = photo_root(&cat, &mut rest, &ziel, 41);
    assert_eq!(r, Err(lumen_catalog::TARGET_ON_CARD_TEXT.to_owned()));
    assert!(!ziel.exists());
    // Ueber `..` aus einem noch fehlenden Ordner heraus auf die Karte.
    let umweg = a
        .ziel
        .join("neu")
        .join("..")
        .join("..")
        .join("karte")
        .join("X");
    let r = photo_root(&cat, &mut rest, &umweg, 42);
    assert_eq!(r, Err(lumen_catalog::TARGET_ON_CARD_TEXT.to_owned()));
    assert!(!a.karte.join("X").exists());
    assert!(!a.ziel.exists());
    // Gegenprobe: normales Ziel wird angelegt.
    assert_eq!(photo_root(&cat, &mut rest, &a.ziel, 43), Ok(()));
    assert!(a.ziel.is_dir());
}

#[test]
fn ziel_auf_karten_volume_abgelehnt() {
    let a = aufbau("ziel-kartenvolume");
    datei(
        &a.dcim.join("DSC_0001.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"a"),
    );
    // Zweite Karte, die nicht in der Pfadliste steht: nur das Volume traegt
    // `is_card` (Wechseldatentraeger mit `DCIM/`).
    let zweite = kanonisch(&a.t.0).join("sd2");
    std::fs::create_dir_all(zweite.join("DCIM")).unwrap();
    let mut v = volume("uuid:sd2:/", &zweite, VolumeKind::Removable);
    v.is_card = true;
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![v]);
    let ziel = zweite.join("Fotos");
    let s = importiere(&cat, &mut rest, &card, &ziel);
    assert_eq!(s.added, 0, "{s:?}");
    assert!(s.target_on_card, "{s:?}");
    assert!(!ziel.exists());
    assert_eq!(
        photo_root(&cat, &mut rest, &ziel, 7),
        Err(lumen_catalog::TARGET_ON_CARD_TEXT.to_owned())
    );
    assert!(!ziel.exists());
}

#[cfg(unix)]
#[test]
fn ziel_ueber_link_auf_karte_abgelehnt() {
    let a = aufbau("ziel-link-karte");
    let (cat, _f, mut rest, _card) = katalog_karte(&a, vec![]);
    let link = kanonisch(&a.t.0).join("link");
    std::os::unix::fs::symlink(&a.karte, &link).unwrap();
    let ziel = link.join("Fotos");
    assert_eq!(
        photo_root(&cat, &mut rest, &ziel, 9),
        Err(lumen_catalog::TARGET_ON_CARD_TEXT.to_owned())
    );
    assert!(!a.karte.join("Fotos").exists());
}

// ------------------------------------------------------------ Umbenennen, Abbruch, Groesse (CATALOGA-2/6/7/12/13)

/// Waechter gegen Endlosschleifen: bricht den Testprozess ab, wenn der
/// Test nicht binnen `frist` fertig ist (Abbruch statt Haengen).
struct Waechter(Option<std::sync::mpsc::Sender<()>>);

impl Waechter {
    fn neu(name: &'static str, frist: Duration) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(frist) {
                eprintln!("{name}: Frist {frist:?} ueberschritten (Endlosschleife?)");
                std::process::abort();
            }
        });
        Self(Some(tx))
    }
}

impl Drop for Waechter {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

#[test]
fn rename_ersetzt_nie_vorhandene_datei() {
    let _w = Waechter::neu(
        "rename_ersetzt_nie_vorhandene_datei",
        Duration::from_secs(120),
    );
    let a = aufbau("rename-noreplace");
    let p = a.dcim.join("DSC_0001.JPG");
    datei(&p, &exif_jpeg(Some("2026:12:04 10:00:00"), b"k"));
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let fremd = b"fremder Inhalt, nie ueberschreiben".to_vec();
    let fremd2 = fremd.clone();
    let einmal = Arc::new(std::sync::atomic::AtomicBool::new(false));
    cat.__before_card_rename(Some(Arc::new(move |dst: &Path| {
        if !einmal.swap(true, std::sync::atomic::Ordering::SeqCst) {
            std::fs::write(dst, &fremd2).unwrap();
        }
    })));
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    let ordner = tag(&a.ziel, 2026, 12, 4);
    assert_eq!(std::fs::read(ordner.join("DSC_0001.JPG")).unwrap(), fremd);
    assert_eq!(s.added, 1, "{s:?}");
    assert_eq!(s.failed, 0, "{s:?}");
    let kopie = ordner.join("DSC_0001-2.JPG");
    assert_eq!(sha(&kopie), sha(&p));
    assert!(temps(&a.ziel).is_empty(), "{:?}", temps(&a.ziel));
    let z = zeilen(&a.t.paths());
    assert_eq!(z.len(), 1, "{z:?}");
    assert_eq!(z[0].0, "DSC_0001-2.JPG");
    assert_eq!(z[0].4.as_deref(), Some(&sha(&kopie)[..]));
}

#[test]
fn zielname_inzwischen_vergeben_gleicher_inhalt_uebersprungen() {
    let _w = Waechter::neu(
        "zielname_inzwischen_vergeben_gleicher_inhalt_uebersprungen",
        Duration::from_secs(120),
    );
    let a = aufbau("rename-gleich");
    let p = a.dcim.join("DSC_0001.JPG");
    datei(&p, &exif_jpeg(Some("2026:12:04 10:00:00"), b"g"));
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let quelle = p.clone();
    cat.__before_card_rename(Some(Arc::new(move |dst: &Path| {
        if !dst.exists() {
            std::fs::copy(&quelle, dst).unwrap();
        }
    })));
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 0, "{s:?}");
    assert_eq!(s.skipped, 1, "{s:?}");
    assert_eq!(dateien(&a.ziel), ["2026/2026-12-04/DSC_0001.JPG"]);
}

/// Jeder gewaehlte Name wird direkt vor dem Umbenennen fremd belegt: der
/// Import gibt nach einer festen Zahl Versuche auf (Fehler, keine
/// Temp-Datei), statt endlos zu suchen.
#[test]
fn rename_versuche_begrenzt() {
    let _w = Waechter::neu("rename_versuche_begrenzt", Duration::from_secs(120));
    let a = aufbau("rename-grenze");
    let p = a.dcim.join("DSC_0001.JPG");
    datei(&p, &exif_jpeg(Some("2026:12:04 10:00:00"), b"b"));
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    cat.__before_card_rename(Some(Arc::new(move |dst: &Path| {
        if !dst.exists() {
            std::fs::write(dst, b"fremd").unwrap();
        }
    })));
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 0, "{s:?}");
    assert_eq!(s.failed, 1, "{s:?}");
    assert!(temps(&a.ziel).is_empty(), "{:?}", temps(&a.ziel));
    assert!(zeilen(&a.t.paths()).is_empty());
}

/// CATALOGA-7: belegt etwas den Namen, das die Ordnerliste nicht zeigt
/// (gleichnamiger Ordner, Gross/Klein-Zwilling in einem casefold-Ordner),
/// geht es mit dem naechsten Suffix weiter statt 32-mal denselben Namen zu
/// versuchen.
#[test]
fn belegt_ohne_sichtbaren_namen_naechster_suffix() {
    let _w = Waechter::neu(
        "belegt_ohne_sichtbaren_namen_naechster_suffix",
        Duration::from_secs(120),
    );
    let a = aufbau("rename-unsichtbar");
    let p = a.dcim.join("DSC_0001.JPG");
    datei(&p, &exif_jpeg(Some("2026:12:04 10:00:00"), b"u"));
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let einmal = Arc::new(std::sync::atomic::AtomicBool::new(false));
    cat.__before_card_rename(Some(Arc::new(move |dst: &Path| {
        if !einmal.swap(true, std::sync::atomic::Ordering::SeqCst) {
            std::fs::create_dir(dst).unwrap();
        }
    })));
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.failed, 0, "{s:?}");
    assert_eq!(s.added, 1, "{s:?}");
    let ordner = tag(&a.ziel, 2026, 12, 4);
    assert!(ordner.join("DSC_0001.JPG").is_dir());
    assert_eq!(sha(&ordner.join("DSC_0001-2.JPG")), sha(&p));
    assert!(temps(&a.ziel).is_empty(), "{:?}", temps(&a.ziel));
}

/// CATALOGA-2: Ziel auf einem Dateisystem ohne harte Links (vfat/exFAT):
/// eine fremde Datei unter dem Endnamen wird nie ersetzt, die Kopie landet
/// unter `-2`. Laeuft nur mit `LUMEN_TEST_VFAT` = beschreibbarer Ordner auf
/// einem vfat-Mount (sonst gezaehlter SKIP).
#[test]
fn ziel_ohne_harte_links_ersetzt_nie() {
    let Some(vfat) = std::env::var_os("LUMEN_TEST_VFAT").map(PathBuf::from) else {
        eprintln!("SKIP ziel_ohne_harte_links_ersetzt_nie (LUMEN_TEST_VFAT fehlt)");
        return;
    };
    let _w = Waechter::neu(
        "ziel_ohne_harte_links_ersetzt_nie",
        Duration::from_secs(120),
    );
    let mut a = aufbau("rename-vfat");
    let ziel = kanonisch(&vfat).join(format!("lumen-vfat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ziel);
    std::fs::create_dir_all(&ziel).unwrap();
    // Wirklich ohne harte Links (sonst prueft der Test nichts).
    std::fs::write(ziel.join("probe"), b"p").unwrap();
    assert!(std::fs::hard_link(ziel.join("probe"), ziel.join("probe2")).is_err());
    std::fs::remove_file(ziel.join("probe")).unwrap();
    a.ziel = ziel.clone();
    let p = a.dcim.join("DSC_0001.JPG");
    datei(&p, &exif_jpeg(Some("2026:12:04 10:00:00"), b"v"));
    let extra = volume("uuid:vfat:/", &ziel, VolumeKind::Removable);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![extra]);
    let fremd = b"fremder Inhalt auf vfat".to_vec();
    let fremd2 = fremd.clone();
    let einmal = Arc::new(std::sync::atomic::AtomicBool::new(false));
    cat.__before_card_rename(Some(Arc::new(move |dst: &Path| {
        if !einmal.swap(true, std::sync::atomic::Ordering::SeqCst) {
            std::fs::write(dst, &fremd2).unwrap();
        }
    })));
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    let ordner = tag(&a.ziel, 2026, 12, 4);
    assert_eq!(std::fs::read(ordner.join("DSC_0001.JPG")).unwrap(), fremd);
    assert_eq!(s.failed, 0, "{s:?}");
    assert_eq!(s.added, 1, "{s:?}");
    assert_eq!(sha(&ordner.join("DSC_0001-2.JPG")), sha(&p));
    assert!(temps(&a.ziel).is_empty(), "{:?}", temps(&a.ziel));
    cat.shutdown();
    let _ = std::fs::remove_dir_all(&ziel);
}

#[test]
fn abbruch_mitten_in_kopie() {
    let a = aufbau("abbruch-mitte");
    let mut b = exif_jpeg(Some("2026:12:04 10:00:00"), b"m");
    b.resize(9 << 20, 7);
    datei(&a.dcim.join("GROSS.JPG"), &b);
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let (h, f) = halt();
    let einmal = Arc::new(std::sync::atomic::AtomicBool::new(false));
    cat.__after_card_buffer(Some(Arc::new(move |p: &Path, _n: u64| {
        if !einmal.swap(true, std::sync::atomic::Ordering::SeqCst) {
            f(p);
        }
    })));
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    let job = cat.card_import(CardImportPlan {
        card: card.clone(),
        target_root: a.ziel.clone(),
        dates: s.groups.iter().map(|g| g.date).collect(),
    });
    h.an.recv_timeout(WARTEN).unwrap();
    // Die Temp-Datei ist angelegt und teilweise geschrieben.
    assert_eq!(temps(&a.ziel).len(), 1, "{:?}", dateien(&a.ziel));
    cat.cancel(job);
    h.los.send(()).unwrap();
    let (_, sum) = job_ende(&cat, &mut rest, job);
    assert!(sum.cancelled);
    assert_eq!(sum.added, 0);
    assert!(dateien(&a.ziel).is_empty(), "{:?}", dateien(&a.ziel));
    assert!(zeilen(&a.t.paths()).is_empty());
}

#[test]
fn platte_voll_injiziert() {
    let a = aufbau("platte-voll-inj");
    for i in 0..2u8 {
        datei(
            &a.dcim.join(format!("DSC_000{i}.JPG")),
            &exif_jpeg(Some("2026:12:04 10:00:00"), &[i]),
        );
    }
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    cat.__fail_card_write_full(0);
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 0, "{s:?}");
    assert!(
        s.errors
            .iter()
            .any(|(_, m)| m == lumen_catalog::DISK_FULL_TEXT),
        "{s:?}"
    );
    // Abbruch nach der ersten Datei: keine Temp-Datei, keine Kopie, keine Zeile.
    assert!(dateien(&a.ziel).is_empty(), "{:?}", dateien(&a.ziel));
    assert!(zeilen(&a.t.paths()).is_empty());
}

#[test]
fn kamera_import_fehlende_zeile_gleicher_name_neue_zeile() {
    let a = aufbau("fehlende-zeile");
    let p = a.dcim.join("DSC_0001.JPG");
    datei(&p, &exif_jpeg(Some("2026:12:04 10:00:00"), b"a"));
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    assert_eq!(importiere(&cat, &mut rest, &card, &a.ziel).added, 1);
    let alt = ImageId(wert::<i64>(&a.t.paths(), "SELECT id FROM images"));
    cat.set_meta(
        vec![alt],
        ImageMetaPatch {
            rating: Some(5),
            ..ImageMetaPatch::default()
        },
        3,
    );
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::MetaDone { req: 3, result } => {
            result.clone().unwrap();
            Some(())
        }
        _ => None,
    });
    // Kopie ausserhalb von Lumen geloescht, neue Karte gleichen Namens.
    let ordner = tag(&a.ziel, 2026, 12, 4);
    std::fs::remove_file(ordner.join("DSC_0001.JPG")).unwrap();
    datei(&p, &exif_jpeg(Some("2026:12:04 10:00:00"), b"b"));
    let s = importiere(&cat, &mut rest, &card, &a.ziel);
    assert_eq!(s.added, 1, "{s:?}");
    let c = direkt(&a.t.paths());
    let neu: (String, i64) = c
        .query_row(
            "SELECT file_name, rating FROM images WHERE id <> ?1",
            [alt.0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(neu, ("DSC_0001-2.JPG".to_owned(), 0));
    let alt_rating: i64 = c
        .query_row("SELECT rating FROM images WHERE id = ?1", [alt.0], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(alt_rating, 5);
    assert_eq!(sha(&ordner.join("DSC_0001-2.JPG")), sha(&p));
}

#[test]
fn zeilengroesse_aus_kopie() {
    let a = aufbau("groesse-kopie");
    let p = a.dcim.join("DSC_0001.JPG");
    datei(&p, &exif_jpeg(Some("2026:12:04 10:00:00"), b"s"));
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    // Kartendatei nach dem Scan verlaengert (gleiche Identitaet).
    let mut b = std::fs::read(&p).unwrap();
    b.extend_from_slice(&[0u8; 1000]);
    std::fs::write(&p, &b).unwrap();
    let job = cat.card_import(CardImportPlan {
        card: card.clone(),
        target_root: a.ziel.clone(),
        dates: s.groups.iter().map(|g| g.date).collect(),
    });
    let (_, sum) = job_ende(&cat, &mut rest, job);
    assert_eq!(sum.added, 1, "{sum:?}");
    let kopie = tag(&a.ziel, 2026, 12, 4).join("DSC_0001.JPG");
    let groesse: i64 = wert(&a.t.paths(), "SELECT size FROM images");
    assert_eq!(groesse as u64, std::fs::metadata(&kopie).unwrap().len());
}

#[cfg(unix)]
#[test]
fn dcim_link_keine_karte() {
    let t = TempDir::new("dcim-link");
    let basis = kanonisch(&t.0);
    let fremd = basis.join("home/100NIKON");
    std::fs::create_dir_all(&fremd).unwrap();
    datei(
        &fremd.join("PRIVAT.JPG"),
        &exif_jpeg(Some("2026:12:04 10:00:00"), b"p"),
    );
    let karte = basis.join("karte");
    std::fs::create_dir_all(&karte).unwrap();
    std::os::unix::fs::symlink(basis.join("home"), karte.join("DCIM")).unwrap();
    assert!(!lumen_catalog::card::is_card_root(&karte));
    let a = Aufbau {
        karte,
        dcim: fremd,
        ziel: basis.join("fotos"),
        t,
    };
    let (cat, _f, mut rest, card) = katalog_karte(&a, vec![]);
    let s = scan(&cat, &mut rest, &card, &a.ziel);
    assert!(s.groups.is_empty(), "{s:?}");
    assert_eq!(s.total_bytes, 0);
}
