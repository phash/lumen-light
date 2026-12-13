//! XMP ↔ Katalog (Plan N6 Task 19, Spec „XMP (Bewertung und Label)“, O1 = b,
//! A45, A47, A61, A62, A74): echter Katalog auf Temp-Ordnern. Schreiben
//! entprellt 2 s nach der letzten Meta-Aenderung, nur `<base>.xmp`, nur fuer
//! den Eigentuemer, nie auf Karten; Lesen beim Import (nur Standardwerte) und
//! beim Abgleich („letzte Aenderung gewinnt“, 2 s Toleranz).

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use common::*;
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::xmp::{LabelLang, XMP_DEBOUNCE_MS, read_xmp};
use lumen_catalog::{Catalog, CatalogPaths, FolderId, ImageId, VolumeKind};
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMetaPatch};
use sha2::{Digest, Sha256};

const DARKTABLE: &[u8] = include_bytes!("fixtures/xmp/darktable.NEF.xmp");
const MINUS_EINS: &[u8] = include_bytes!("fixtures/xmp/minus_eins.xmp");

// ------------------------------------------------------------ Helfer

fn import(cat: &Catalog, rest: &mut Vec<CatalogEvent>, root: &Path) {
    let job = cat.import_folder(root.to_path_buf());
    let (_, s) = job_ende(cat, rest, job);
    assert!(!s.cancelled, "{s:?}");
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

/// `(rating, color_label, flag)` eines Bildes.
fn meta(paths: &CatalogPaths, name: &str) -> (i64, Option<String>, String) {
    direkt(paths)
        .query_row(
            "SELECT rating, color_label, flag FROM images WHERE file_name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

fn xmp_pending(paths: &CatalogPaths) -> i64 {
    wert(
        paths,
        "SELECT count(*) FROM pending_writes WHERE kind = 'xmp'",
    )
}

/// Meta-Patch setzen und auf `MetaDone` warten.
fn setze(cat: &Catalog, rest: &mut Vec<CatalogEvent>, id: ImageId, patch: ImageMetaPatch) {
    static REQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1000);
    let req = REQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    cat.set_meta(vec![id], patch, req);
    let r = warte(cat, rest, |e| match e {
        CatalogEvent::MetaDone { req: q, result } if *q == req => Some(result.clone()),
        _ => None,
    });
    assert_eq!(r, Ok(()));
}

fn sterne(n: u8) -> ImageMetaPatch {
    ImageMetaPatch {
        rating: Some(n),
        ..ImageMetaPatch::default()
    }
}

fn sterne_label(n: u8, l: ColorLabel) -> ImageMetaPatch {
    ImageMetaPatch {
        rating: Some(n),
        color_label: Some(Some(l)),
        ..ImageMetaPatch::default()
    }
}

/// Wartet (pollend), bis die Datei existiert.
fn warte_datei(cat: &Catalog, rest: &mut Vec<CatalogEvent>, p: &Path) {
    warte_db(cat, rest, || p.is_file());
}

/// Sammelt `dauer` lang Ereignisse.
fn ruhe(cat: &Catalog, rest: &mut Vec<CatalogEvent>, dauer: Duration) {
    let ende = Instant::now() + dauer;
    while Instant::now() < ende {
        rest.extend(cat.poll());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Laenger als die Entprellung (2 s) plus Spielraum fuer den Pool.
fn nach_entprellung() -> Duration {
    Duration::from_millis(u64::try_from(XMP_DEBOUNCE_MS).unwrap() + 1_500)
}

fn setze_mtime(p: &Path, t: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(p)
        .unwrap()
        .set_modified(t)
        .unwrap();
}

fn ms_zu_zeit(ms: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_millis(u64::try_from(ms).unwrap())
}

fn meta_changed_at(paths: &CatalogPaths, name: &str) -> i64 {
    direkt(paths)
        .query_row(
            "SELECT meta_changed_at FROM images WHERE file_name = ?1",
            [name],
            |r| r.get(0),
        )
        .unwrap()
}

fn xmp_mit(rating: i8, label: &str) -> Vec<u8> {
    format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n <rdf:RDF \
         xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description \
         rdf:about=\"\"\n    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n   \
         xmp:Rating=\"{rating}\"\n   xmp:Label=\"{label}\"/>\n </rdf:RDF>\n</x:xmpmeta>\n"
    )
    .into_bytes()
}

fn sha(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}

/// Ordner mit Fotos (JPEG-Inhalt, Name entscheidet ueber RAW/Nicht-RAW).
fn fotos(root: &Path, namen: &[&str]) -> Vec<PathBuf> {
    namen
        .iter()
        .map(|n| {
            let p = root.join(n);
            datei(&p, &jpeg());
            p
        })
        .collect()
}

// ------------------------------------------------------------ Tests

#[test]
fn standard_an_erzeugt_base_xmp() {
    let t = TempDir::new("xmp-standard");
    let root = t.0.join("fotos");
    let f = fotos(&root, &["DSC_0001.NEF"]);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "DSC_0001.NEF");
    let ziel = root.join("DSC_0001.xmp");
    // Einstellung nie gesetzt → an. Zwei Aenderungen in der Entprellzeit
    // ergeben ein Schreiben mit dem letzten Stand.
    let start = Instant::now();
    setze(&cat, &mut rest, id, sterne(1));
    std::thread::sleep(Duration::from_millis(800));
    let zweite = Instant::now();
    setze(&cat, &mut rest, id, sterne_label(4, ColorLabel::Red));
    assert!(!ziel.exists(), "nicht vor 2 s");
    assert_eq!(xmp_pending(&t.paths()), 1);
    warte_datei(&cat, &mut rest, &ziel);
    assert!(
        zweite.elapsed() >= Duration::from_millis(1_900),
        "entprellt ab der letzten Aenderung: {:?}",
        zweite.elapsed()
    );
    assert!(start.elapsed() >= Duration::from_millis(2_700));
    let m = read_xmp(&std::fs::read(&ziel).unwrap()).unwrap();
    assert_eq!(m.rating, Some(4));
    let l = m.label.unwrap();
    assert_eq!((l.color, l.lang), (Some(ColorLabel::Red), LabelLang::De));
    assert!(
        String::from_utf8(std::fs::read(&ziel).unwrap())
            .unwrap()
            .contains("xmp:Label=\"Rot\"")
    );
    warte_db(&cat, &mut rest, || xmp_pending(&t.paths()) == 0);
    let name: Option<String> = wert(
        &t.paths(),
        "SELECT xmp_name FROM images WHERE file_name = 'DSC_0001.NEF'",
    );
    assert_eq!(name.as_deref(), Some("DSC_0001.xmp"));
    assert_eq!(cat.__xmp_stats().written, 1);
    // Foto selbst unveraendert (nie eingebettet).
    assert_eq!(std::fs::read(&f[0]).unwrap(), jpeg());
    // Sprache „en“ fuer neue Labels.
    cat.set_xmp_label_lang(LabelLang::En);
    let raw2 = fotos(&root, &["DSC_0002.NEF"]);
    cat.rescan_folder(FolderId(wert(
        &t.paths(),
        "SELECT id FROM folders WHERE is_root = 1",
    )));
    warte_db(&cat, &mut rest, || {
        direkt(&t.paths())
            .query_row(
                "SELECT count(*) FROM images WHERE file_name = 'DSC_0002.NEF'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
            == 1
    });
    let id2 = id_von(&t.paths(), "DSC_0002.NEF");
    setze(&cat, &mut rest, id2, sterne_label(2, ColorLabel::Green));
    let ziel2 = root.join("DSC_0002.xmp");
    warte_datei(&cat, &mut rest, &ziel2);
    assert!(
        String::from_utf8(std::fs::read(&ziel2).unwrap())
            .unwrap()
            .contains("xmp:Label=\"Green\"")
    );
    assert!(raw2[0].is_file());
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn nie_name_xmp() {
    let t = TempDir::new("xmp-darktable");
    let root = t.0.join("fotos");
    fotos(&root, &["DSC_0001.NEF", "DSC_0001.JPG"]);
    let dt = root.join("DSC_0001.NEF.xmp");
    datei(&dt, DARKTABLE);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    // darktable-Datei gelesen (kein <base>.xmp vorhanden).
    assert_eq!(meta(&t.paths(), "DSC_0001.NEF").0, 1);
    let raw = id_von(&t.paths(), "DSC_0001.NEF");
    let jpg = id_von(&t.paths(), "DSC_0001.JPG");
    setze(&cat, &mut rest, raw, sterne(5));
    setze(&cat, &mut rest, jpg, sterne(2));
    let base = root.join("DSC_0001.xmp");
    warte_datei(&cat, &mut rest, &base);
    warte_db(&cat, &mut rest, || xmp_pending(&t.paths()) == 0);
    assert_eq!(
        std::fs::read(&dt).unwrap(),
        DARKTABLE,
        "darktable bytegleich"
    );
    assert_eq!(
        read_xmp(&std::fs::read(&base).unwrap()).unwrap().rating,
        Some(5)
    );
    assert!(!root.join("DSC_0001.JPG.xmp").exists());
    assert_eq!(cat.__xmp_stats().not_owner, 1, "JPEG schreibt nicht");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn ausschalten_verwirft_auftraege() {
    let t = TempDir::new("xmp-aus");
    let root = t.0.join("fotos");
    fotos(&root, &["DSC_0001.NEF"]);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "DSC_0001.NEF");
    setze(&cat, &mut rest, id, sterne(3));
    assert_eq!(xmp_pending(&t.paths()), 1);
    cat.set_xmp_write(false);
    cat.__writer_barrier();
    assert_eq!(xmp_pending(&t.paths()), 0, "offene Auftraege verworfen");
    setze(&cat, &mut rest, id, sterne(4));
    assert_eq!(xmp_pending(&t.paths()), 0, "aus: kein neuer Auftrag");
    ruhe(&cat, &mut rest, nach_entprellung());
    assert!(!root.join("DSC_0001.xmp").exists());
    assert_eq!(cat.__xmp_stats().written, 0);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn einschalten_nicht_rueckwirkend() {
    let t = TempDir::new("xmp-ein");
    let root = t.0.join("fotos");
    fotos(&root, &["A.NEF", "B.NEF"]);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.set_xmp_write(false);
    import(&cat, &mut rest, &root);
    let a = id_von(&t.paths(), "A.NEF");
    let b = id_von(&t.paths(), "B.NEF");
    setze(&cat, &mut rest, a, sterne(2));
    setze(&cat, &mut rest, b, sterne(3));
    cat.set_xmp_write(true);
    ruhe(&cat, &mut rest, nach_entprellung());
    assert!(!root.join("A.xmp").exists() && !root.join("B.xmp").exists());
    assert_eq!(xmp_pending(&t.paths()), 0);
    // Erst die naechste Aenderung eines Bildes schreibt dessen Datei.
    setze(&cat, &mut rest, a, sterne(5));
    warte_datei(&cat, &mut rest, &root.join("A.xmp"));
    ruhe(&cat, &mut rest, Duration::from_millis(500));
    assert!(!root.join("B.xmp").exists());
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn import_nur_standardwerte_uebernommen() {
    let t = TempDir::new("xmp-import");
    let root = t.0.join("fotos");
    let f = fotos(&root, &["A.NEF", "B.NEF", "C.NEF", "D.NEF"]);
    datei(&root.join("B.xmp"), MINUS_EINS);
    datei(&root.join("C.xmp"), &xmp_mit(4, "Blau"));
    datei(&root.join("D.xmp"), MINUS_EINS);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__watch_enabled(false);
    cat.set_xmp_write(false);
    import(&cat, &mut rest, &root);
    // Frischer Import: alle Felder Standard → XMP gilt.
    assert_eq!(meta(&t.paths(), "B.NEF"), (0, None, "reject".to_owned()));
    assert_eq!(
        meta(&t.paths(), "C.NEF"),
        (4, Some("blue".to_owned()), "none".to_owned())
    );
    let xn: Option<String> = wert(
        &t.paths(),
        "SELECT xmp_name FROM images WHERE file_name = 'C.NEF'",
    );
    assert_eq!(xn.as_deref(), Some("C.xmp"));
    // A und D hat Lumen geaendert (A: 2 Sterne, Label entfernt; D: nicht
    // mehr abgelehnt). Danach tauchen XMP-Dateien auf, die Fotos aendern
    // sich (A28) → Phase 2 liest neu. Das ist kein Import mehr: es gilt
    // „letzte Aenderung gewinnt“ (xmp_newer), nicht die Standardwert-Regel.
    let a = id_von(&t.paths(), "A.NEF");
    let d = id_von(&t.paths(), "D.NEF");
    setze(&cat, &mut rest, a, sterne_label(2, ColorLabel::Green));
    setze(
        &cat,
        &mut rest,
        a,
        ImageMetaPatch {
            color_label: Some(None),
            ..ImageMetaPatch::default()
        },
    );
    setze(
        &cat,
        &mut rest,
        d,
        ImageMetaPatch {
            flag: Some(ImageFlag::None),
            ..ImageMetaPatch::default()
        },
    );
    assert_eq!(meta(&t.paths(), "D.NEF"), (0, None, "none".to_owned()));
    // A: alte XMP (1 h vor der Lumen-Aenderung) → Katalog bleibt.
    let ax = root.join("A.xmp");
    datei(&ax, &xmp_mit(5, "Rot"));
    setze_mtime(&ax, SystemTime::now() - Duration::from_secs(3_600));
    // D: alte XMP mit −1 → bleibt nicht abgelehnt.
    let dx = root.join("D.xmp");
    datei(&dx, MINUS_EINS);
    setze_mtime(&dx, SystemTime::now() - Duration::from_secs(3_600));
    // C: neuere XMP (10 s nach der Lumen-Aenderung) → gilt.
    let c = id_von(&t.paths(), "C.NEF");
    setze(&cat, &mut rest, c, sterne(1));
    let mc_c = meta_changed_at(&t.paths(), "C.NEF");
    let cx = root.join("C.xmp");
    std::fs::write(&cx, xmp_mit(3, "Gelb")).unwrap();
    setze_mtime(&cx, ms_zu_zeit(mc_c + 10_000));
    for i in [0usize, 2, 3] {
        let mut neu = jpeg();
        neu.extend_from_slice(&[u8::try_from(i).unwrap() + 1; 16]);
        std::fs::write(&f[i], &neu).unwrap();
    }
    let folder = FolderId(wert(&t.paths(), "SELECT id FROM folders WHERE is_root = 1"));
    let job = cat.rescan_folder(folder);
    job_ende(&cat, &mut rest, job);
    // Neu gelesen = neue Groesse, Phase 2 fertig, XMP gemerkt.
    let neu_len = i64::try_from(jpeg().len() + 16).unwrap();
    let fertig = |n: &str, x: &str| {
        let (size, st, xn): (i64, String, Option<String>) = direkt(&t.paths())
            .query_row(
                "SELECT size, meta_state, xmp_name FROM images WHERE file_name = ?1",
                [n],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        size == neu_len && st != "pending" && xn.as_deref() == Some(x)
    };
    warte_db(&cat, &mut rest, || {
        fertig("A.NEF", "A.xmp") && fertig("C.NEF", "C.xmp") && fertig("D.NEF", "D.xmp")
    });
    assert_eq!(meta(&t.paths(), "A.NEF"), (2, None, "none".to_owned()));
    assert_eq!(meta(&t.paths(), "D.NEF"), (0, None, "none".to_owned()));
    assert_eq!(
        meta(&t.paths(), "C.NEF"),
        (3, Some("yellow".to_owned()), "none".to_owned())
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn spaeter_letzte_aenderung_gewinnt_mit_2s_toleranz() {
    let t = TempDir::new("xmp-zeit");
    let root = t.0.join("fotos");
    fotos(&root, &["A.NEF"]);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__watch_enabled(false);
    cat.set_xmp_write(false);
    import(&cat, &mut rest, &root);
    let a = id_von(&t.paths(), "A.NEF");
    setze(&cat, &mut rest, a, sterne_label(3, ColorLabel::Yellow));
    let mc = meta_changed_at(&t.paths(), "A.NEF");
    let ax = root.join("A.xmp");
    // Innerhalb der Toleranz (1,5 s nach der Lumen-Aenderung): Katalog bleibt.
    datei(&ax, &xmp_mit(5, "Rot"));
    setze_mtime(&ax, ms_zu_zeit(mc + 1_500));
    cat.__check_xmp(vec![a]);
    assert_eq!(
        meta(&t.paths(), "A.NEF"),
        (3, Some("yellow".to_owned()), "none".to_owned())
    );
    // Genau an der Grenze (+2 000 ms) ebenfalls.
    std::fs::write(&ax, xmp_mit(5, "Rot")).unwrap();
    setze_mtime(&ax, ms_zu_zeit(mc + 2_000));
    cat.__check_xmp(vec![a]);
    assert_eq!(meta(&t.paths(), "A.NEF").0, 3);
    // Spaeter (+2,5 s): die Datei gewinnt.
    std::fs::write(&ax, xmp_mit(-1, "Gruen")).unwrap();
    setze_mtime(&ax, ms_zu_zeit(mc + 2_500));
    cat.__check_xmp(vec![a]);
    assert_eq!(
        meta(&t.paths(), "A.NEF"),
        (0, Some("green".to_owned()), "reject".to_owned())
    );
    // Neue Lumen-Aenderung danach: eine aeltere Datei gilt nicht mehr.
    setze(&cat, &mut rest, a, sterne(1));
    let mc2 = meta_changed_at(&t.paths(), "A.NEF");
    std::fs::write(&ax, xmp_mit(4, "Blau")).unwrap();
    setze_mtime(&ax, ms_zu_zeit(mc2 - 10_000));
    cat.__check_xmp(vec![a]);
    assert_eq!(meta(&t.paths(), "A.NEF").0, 1);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn eigenes_schreiben_kein_abgleich() {
    let t = TempDir::new("xmp-eigen");
    let root = t.0.join("fotos");
    fotos(&root, &["A.NEF"]);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let a = id_von(&t.paths(), "A.NEF");
    let ax = root.join("A.xmp");
    setze(&cat, &mut rest, a, sterne(4));
    warte_datei(&cat, &mut rest, &ax);
    warte_db(&cat, &mut rest, || xmp_pending(&t.paths()) == 0);
    // Der Watcher sieht Lumens eigenes Schreiben als solches (A61).
    warte_db(&cat, &mut rest, || cat.__watch_stats().own_hits >= 1);
    cat.__check_xmp(vec![a]);
    assert_eq!(cat.__xmp_stats().foreign, 0);
    // Angemeldete Bytes (wie ein eigenes Schreiben) zaehlen nicht als fremd,
    // auch wenn die Datei neuer ist und anderes sagt.
    let bytes = xmp_mit(1, "Rot");
    cat.own_writes()
        .announce(ax.clone(), bytes.len() as u64, sha(&bytes), jetzt_ms());
    std::fs::write(&ax, &bytes).unwrap();
    setze_mtime(&ax, SystemTime::now() + Duration::from_secs(10));
    cat.__check_xmp(vec![a]);
    assert_eq!(meta(&t.paths(), "A.NEF").0, 4);
    assert_eq!(cat.__xmp_stats().foreign, 0);
    // Ohne Anmeldung: Fremdaenderung, die Datei ist neuer und gewinnt.
    let fremd = xmp_mit(2, "Lila");
    std::fs::write(&ax, &fremd).unwrap();
    setze_mtime(&ax, SystemTime::now() + Duration::from_secs(20));
    cat.__check_xmp(vec![a]);
    assert_eq!(
        meta(&t.paths(), "A.NEF"),
        (2, Some("purple".to_owned()), "none".to_owned())
    );
    assert!(cat.__xmp_stats().foreign >= 1);
    // Uebernommene XMP-Werte loesen kein Zurueckschreiben aus.
    assert_eq!(xmp_pending(&t.paths()), 0);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn nie_auf_karte() {
    let t = TempDir::new("xmp-karte");
    let karte = t.0.join("karte");
    let dir = karte.join("DCIM").join("100NIKON");
    fotos(&dir, &["DSC_0001.NEF"]);
    let mut kv = volume("uuid:karte:/", &karte, VolumeKind::Removable);
    kv.is_card = true;
    let (cat, _fake, mut rest) = katalog(&t, vec![kv]);
    import(&cat, &mut rest, &karte);
    let id = id_von(&t.paths(), "DSC_0001.NEF");
    setze(&cat, &mut rest, id, sterne(5));
    assert_eq!(xmp_pending(&t.paths()), 0, "kein Auftrag auf Karten (A47)");
    ruhe(&cat, &mut rest, nach_entprellung());
    let namen: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        namen,
        vec!["DSC_0001.NEF".to_owned()],
        "nichts auf der Karte"
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

#[cfg(unix)]
#[test]
fn schreibgeschuetzt_nur_zaehler() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("SKIP schreibgeschuetzt_nur_zaehler (root)");
        return;
    }
    let t = TempDir::new("xmp-rw");
    let root = t.0.join("fotos");
    fotos(&root, &["A.NEF"]);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let a = id_von(&t.paths(), "A.NEF");
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
    setze(&cat, &mut rest, a, sterne(3));
    warte_db(&cat, &mut rest, || cat.__xmp_stats().unwritable == 1);
    let namen: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        namen,
        vec!["A.NEF".to_owned()],
        "keine XMP-, keine Temp-Datei"
    );
    assert_eq!(xmp_pending(&t.paths()), 0, "kein Neuversuch, nur Zaehler");
    // Kein Ausweichordner fuer XMP.
    let data = t.paths().data_dir;
    let xmps = walk_xmp(&data);
    assert!(xmps.is_empty(), "{xmps:?}");
    // Kein Fehler an die App (nur Zaehler).
    ohne_fehler(&rest);
    cat.shutdown();
}

#[cfg(windows)]
#[test]
fn schreibgeschuetzt_nur_zaehler() {
    eprintln!("SKIP schreibgeschuetzt_nur_zaehler (Windows)");
}

/// CATB-5 r2: eine als Symlink abgelegte `<base>.xmp` wird beim Import
/// gelesen und angewandt; beim Setzen der Sterne bleibt der Link ein Link
/// und sein Ziel unveraendert (nie ersetzt, nur Zaehler).
#[cfg(unix)]
#[test]
fn xmp_symlink_wird_gelesen_aber_nicht_ersetzt() {
    let t = TempDir::new("xmp-link");
    let root = t.0.join("fotos");
    fotos(&root, &["DSC.NEF"]);
    let ablage = t.0.join("xmp");
    std::fs::create_dir_all(&ablage).unwrap();
    let ziel = ablage.join("DSC.xmp");
    std::fs::write(&ziel, xmp_mit(4, "")).unwrap();
    let link = root.join("DSC.xmp");
    std::os::unix::fs::symlink(&ziel, &link).unwrap();
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    assert_eq!(meta(&t.paths(), "DSC.NEF").0, 4, "Bewertung aus dem Link");
    // Unveraendert: der Abgleich liest das verlinkte XMP nicht erneut.
    let a = id_von(&t.paths(), "DSC.NEF");
    let gelesen = cat.__xmp_stats().files_read;
    cat.__check_xmp(vec![a]);
    assert_eq!(cat.__xmp_stats().files_read, gelesen);
    setze(&cat, &mut rest, a, sterne(2));
    warte_db(&cat, &mut rest, || cat.__xmp_stats().unexpected == 1);
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read(&ziel).unwrap(), xmp_mit(4, ""));
    assert_eq!(meta(&t.paths(), "DSC.NEF").0, 2);
    cat.shutdown();
}

#[cfg(windows)]
#[test]
fn xmp_symlink_wird_gelesen_aber_nicht_ersetzt() {
    eprintln!("SKIP xmp_symlink_wird_gelesen_aber_nicht_ersetzt (Windows)");
}

/// Alle `.xmp` unter einem Ordner.
fn walk_xmp(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "xmp") {
                out.push(p);
            }
        }
    }
    out
}

#[test]
fn xmp_temp_beim_start_geraeumt() {
    let t = TempDir::new("xmp-temp");
    let root = t.0.join("fotos");
    let fremd = t.0.join("anders");
    fotos(&root, &["A.NEF"]);
    std::fs::create_dir_all(&fremd).unwrap();
    {
        let (cat, _fake, mut rest) = katalog(&t, Vec::new());
        import(&cat, &mut rest, &root);
        cat.shutdown();
    }
    let alt = SystemTime::now() - Duration::from_secs(3_600);
    let neu_temp = |p: &Path, t: SystemTime| {
        datei(p, b"halb");
        setze_mtime(p, t);
    };
    let alt_katalog = root.join(".A.xmp.4242.7.tmp");
    let jung_katalog = root.join(".A.xmp.4242.8.tmp");
    let alt_fremd = fremd.join(".B.xmp.4242.9.tmp");
    neu_temp(&alt_katalog, alt);
    neu_temp(&jung_katalog, SystemTime::now());
    neu_temp(&alt_fremd, alt);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    warte_db(&cat, &mut rest, || !alt_katalog.exists());
    assert!(jung_katalog.exists(), "frische Temp-Datei bleibt");
    assert!(alt_fremd.exists(), "nur Katalog-Ordner");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn jpeg_schreibt_nie() {
    let t = TempDir::new("xmp-jpeg");
    let root = t.0.join("fotos");
    let f = fotos(&root, &["DSC_0001.NEF", "DSC_0001.JPG", "DSC_0002.JPG"]);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    // JPEG eines RAW+JPEG-Paars: nie XMP (weder <base>.xmp noch <name>.xmp).
    let paar = id_von(&t.paths(), "DSC_0001.JPG");
    setze(&cat, &mut rest, paar, sterne_label(3, ColorLabel::Blue));
    warte_db(&cat, &mut rest, || cat.__xmp_stats().not_owner == 1);
    warte_db(&cat, &mut rest, || xmp_pending(&t.paths()) == 0);
    assert!(!root.join("DSC_0001.xmp").exists());
    assert!(!root.join("DSC_0001.JPG.xmp").exists());
    // Einzelnes JPEG: <base>.xmp gehoert ihm (A45); das Foto selbst bekommt
    // nie eingebettetes XMP.
    let einzeln = id_von(&t.paths(), "DSC_0002.JPG");
    setze(&cat, &mut rest, einzeln, sterne(2));
    warte_datei(&cat, &mut rest, &root.join("DSC_0002.xmp"));
    for p in &f {
        assert_eq!(std::fs::read(p).unwrap(), jpeg(), "{p:?} unveraendert");
    }
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn jpeg_liest_nicht_raw_base_xmp() {
    let t = TempDir::new("xmp-jpeg-lesen");
    let root = t.0.join("fotos");
    fotos(
        &root,
        &[
            "DSC_0001.NEF",
            "DSC_0001.JPG",
            "DSC_0002.NEF",
            "DSC_0002.JPG",
        ],
    );
    datei(&root.join("DSC_0001.xmp"), &xmp_mit(5, "Rot"));
    datei(&root.join("DSC_0002.xmp"), &xmp_mit(5, "Rot"));
    datei(&root.join("DSC_0002.JPG.xmp"), &xmp_mit(2, "Blau"));
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__watch_enabled(false);
    cat.set_xmp_write(false);
    import(&cat, &mut rest, &root);
    assert_eq!(
        meta(&t.paths(), "DSC_0001.NEF"),
        (5, Some("red".to_owned()), "none".to_owned())
    );
    assert_eq!(
        meta(&t.paths(), "DSC_0001.JPG"),
        (0, None, "none".to_owned())
    );
    assert_eq!(meta(&t.paths(), "DSC_0002.NEF").0, 5);
    assert_eq!(
        meta(&t.paths(), "DSC_0002.JPG"),
        (2, Some("blue".to_owned()), "none".to_owned())
    );
    let xn: Option<String> = wert(
        &t.paths(),
        "SELECT xmp_name FROM images WHERE file_name = 'DSC_0002.JPG'",
    );
    assert_eq!(xn.as_deref(), Some("DSC_0002.JPG.xmp"));
    // Auch der Abgleich liest fuer das JPEG nie die <base>.xmp des RAW.
    let jpg = id_von(&t.paths(), "DSC_0001.JPG");
    let bx = root.join("DSC_0001.xmp");
    std::fs::write(&bx, xmp_mit(1, "Gelb")).unwrap();
    setze_mtime(&bx, SystemTime::now() + Duration::from_secs(10));
    cat.__check_xmp(vec![jpg, id_von(&t.paths(), "DSC_0001.NEF")]);
    assert_eq!(meta(&t.paths(), "DSC_0001.JPG").0, 0);
    assert_eq!(meta(&t.paths(), "DSC_0001.NEF").0, 1);
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn xmp_offline_pending_dann_geschrieben() {
    let t = TempDir::new("xmp-offline");
    let usb_root = t.0.join("usb");
    let root = usb_root.join("fotos");
    fotos(&root, &["DSC_0001.NEF"]);
    let u = volume("uuid:usb:/", &usb_root, VolumeKind::Removable);
    let feste = volume("uuid:test:/", &t.0, VolumeKind::Fixed);
    let (cat, fake, mut rest) = katalog(&t, vec![u.clone()]);
    import(&cat, &mut rest, &root);
    let id = id_von(&t.paths(), "DSC_0001.NEF");
    fake.set(vec![feste.clone()]);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(v) if v.iter().any(|s| !s.online) => Some(()),
        _ => None,
    });
    setze(&cat, &mut rest, id, sterne_label(4, ColorLabel::Purple));
    assert_eq!(xmp_pending(&t.paths()), 1);
    ruhe(&cat, &mut rest, nach_entprellung());
    let ziel = root.join("DSC_0001.xmp");
    assert!(!ziel.exists(), "offline: keine Datei");
    assert_eq!(xmp_pending(&t.paths()), 1, "Auftrag bleibt");
    fake.set(vec![feste, u]);
    warte_datei(&cat, &mut rest, &ziel);
    warte_db(&cat, &mut rest, || xmp_pending(&t.paths()) == 0);
    let m = read_xmp(&std::fs::read(&ziel).unwrap()).unwrap();
    assert_eq!(m.rating, Some(4));
    assert_eq!(m.label.and_then(|l| l.color), Some(ColorLabel::Purple));
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn reject_ohne_sterne_schreibt_null() {
    // Abgelehnt in Lumen: xmp:Rating = Sterne (0), nie −1.
    let t = TempDir::new("xmp-reject");
    let root = t.0.join("fotos");
    fotos(&root, &["A.NEF"]);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let a = id_von(&t.paths(), "A.NEF");
    setze(
        &cat,
        &mut rest,
        a,
        ImageMetaPatch {
            flag: Some(ImageFlag::Reject),
            ..ImageMetaPatch::default()
        },
    );
    let ax = root.join("A.xmp");
    warte_datei(&cat, &mut rest, &ax);
    assert_eq!(
        read_xmp(&std::fs::read(&ax).unwrap()).unwrap().rating,
        Some(0)
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

// ------------------------------------------------------------ Review r1 (CATB-1/3/7)

/// CATB-1: der Abgleich liest eine unveraenderte XMP-Datei (Name + mtime wie
/// gemerkt) nicht; eine geaenderte schon.
#[test]
fn xmp_check_liest_unveraenderte_datei_nicht() {
    let t = TempDir::new("xmp-unveraendert");
    let root = t.0.join("fotos");
    fotos(&root, &["A.NEF"]);
    let ax = root.join("A.xmp");
    std::fs::write(&ax, xmp_mit(3, "Rot")).unwrap();
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let a = id_von(&t.paths(), "A.NEF");
    assert_eq!(meta(&t.paths(), "A.NEF").0, 3);
    let vorher = cat.__xmp_stats().files_read;
    cat.__check_xmp(vec![a]);
    cat.__check_xmp(vec![a]);
    assert_eq!(cat.__xmp_stats().files_read, vorher);
    std::fs::write(&ax, xmp_mit(5, "Rot")).unwrap();
    setze_mtime(&ax, SystemTime::now() + Duration::from_secs(10));
    cat.__check_xmp(vec![a]);
    assert_eq!(cat.__xmp_stats().files_read, vorher + 1);
    assert_eq!(meta(&t.paths(), "A.NEF").0, 5);
    cat.shutdown();
}

/// CATB-3: `A.XMP` (Endung gross) wird gelesen und beim Schreiben
/// wiederverwendet; es entsteht keine zweite `A.xmp`.
#[test]
fn grossgeschriebene_xmp_wird_gelesen_und_beschrieben() {
    let t = TempDir::new("xmp-gross");
    let root = t.0.join("fotos");
    fotos(&root, &["A.NEF"]);
    let gross = root.join("A.XMP");
    std::fs::write(&gross, xmp_mit(3, "")).unwrap();
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    assert_eq!(meta(&t.paths(), "A.NEF").0, 3);
    let a = id_von(&t.paths(), "A.NEF");
    setze(&cat, &mut rest, a, sterne(5));
    warte_db(&cat, &mut rest, || xmp_pending(&t.paths()) == 0);
    let xmps: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_ascii_lowercase().ends_with(".xmp"))
        .collect();
    assert_eq!(xmps, ["A.XMP"]);
    let m = read_xmp(&std::fs::read(&gross).unwrap()).unwrap();
    assert_eq!(m.rating, Some(5));
    assert_eq!(cat.__xmp_stats().written, 1);
    cat.shutdown();
}

/// CATB-7: ein faelliger XMP-Auftrag wird auch geschrieben, solange der
/// Writer-Kanal nie leer wird (Dauerlast wie bei einem grossen Import).
#[test]
fn xmp_faellig_trotz_dauerlast() {
    let t = TempDir::new("xmp-dauerlast");
    let root = t.0.join("fotos");
    fotos(&root, &["A.NEF"]);
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    import(&cat, &mut rest, &root);
    let a = id_von(&t.paths(), "A.NEF");
    let ax = root.join("A.xmp");
    setze(&cat, &mut rest, a, sterne(4));
    let start = Instant::now();
    // Immer mindestens 500 unbeantwortete Auftraege im Kanal.
    let mut gesendet = 0u64;
    let mut beantwortet = 0u64;
    let mut gesehen = false;
    while start.elapsed() < nach_entprellung() + Duration::from_secs(1) {
        while gesendet < beantwortet + 1_000 {
            gesendet += 1;
            cat.load_edit(a, 1_000_000 + gesendet);
        }
        for e in cat.poll() {
            if let CatalogEvent::Edit { req, .. } = e
                && req > 1_000_000
            {
                beantwortet = beantwortet.max(req - 1_000_000);
            }
        }
        if ax.is_file() {
            gesehen = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(gesehen, "XMP unter Dauerlast nicht geschrieben");
    assert!(gesendet > beantwortet, "Kanal war leer gelaufen");
    rest.clear();
    cat.shutdown();
}
