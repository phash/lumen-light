//! Pruefung eines gewaehlten Lumen-Ordners (N11 Task 4, Spec „Prüfung eines
//! gewählten Ordners“): leer/neu/vorhandener Katalog, abgelehnt bei Karte,
//! Netz, nicht beschreibbar, innerhalb des aktuellen Ordners.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use lumen_catalog::db::{APPLICATION_ID, CatalogProbe, KNOWN_VERSION, probe_catalog};
use lumen_catalog::lumen_dir::{PROBE_PREFIX, TargetKind, TargetRefusal, check_target};
use lumen_catalog::{VolumeInfo, VolumeKind};
use rusqlite::Connection;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "lumen-dir-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        // Kanonisch: Volumes und Vergleiche arbeiten auf echten Pfaden.
        Self(std::fs::canonicalize(&p).unwrap())
    }

    fn join(&self, s: &str) -> PathBuf {
        self.0.join(s)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn volume(mount: &Path, kind: VolumeKind) -> VolumeInfo {
    VolumeInfo {
        identity: format!("path:{}", mount.display()),
        kind,
        is_card: false,
        case_insensitive: false,
        label: None,
        mount_path: mount.to_path_buf(),
    }
}

/// Ein festes Volume ueber dem ganzen Temp-Ordner.
fn fest(t: &TempDir) -> Vec<VolumeInfo> {
    vec![volume(&t.0, VolumeKind::Fixed)]
}

fn eintraege(p: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(p)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// SQLite-Datei mit `application_id` und `user_version`.
fn sqlite(p: &Path, app_id: i32, version: u32) {
    let c = Connection::open(p).unwrap();
    c.execute_batch("CREATE TABLE t (x)").unwrap();
    c.pragma_update(None, "application_id", app_id).unwrap();
    c.pragma_update(None, "user_version", version).unwrap();
}

#[test]
fn nicht_vorhanden_ist_new() {
    let t = TempDir::new("neu");
    let ziel = t.join("a/b/Lumen");
    let ok = check_target(&ziel, None, &fest(&t), &[], false).unwrap();
    assert_eq!(ok.kind, TargetKind::New);
    assert!(!ok.removable);
    assert!(!t.join("a").exists(), "nichts angelegt");
    assert!(
        eintraege(&t.0).is_empty(),
        "keine Probedatei: {:?}",
        eintraege(&t.0)
    );
}

#[test]
fn leer_ok() {
    let t = TempDir::new("leer");
    let ziel = t.join("Lumen");
    std::fs::create_dir(&ziel).unwrap();
    let ok = check_target(&ziel, None, &fest(&t), &[], false).unwrap();
    assert_eq!(ok.kind, TargetKind::Empty);
    assert!(eintraege(&ziel).is_empty(), "{:?}", eintraege(&ziel));
    assert!(PROBE_PREFIX.starts_with(".lumen-probe-"));
}

#[test]
fn alte_probedatei_zaehlt_nicht() {
    let t = TempDir::new("probe-alt");
    let ziel = t.join("Lumen");
    std::fs::create_dir(&ziel).unwrap();
    std::fs::write(ziel.join(format!("{PROBE_PREFIX}0123456789abcdef")), b"").unwrap();
    let ok = check_target(&ziel, None, &fest(&t), &[], false).unwrap();
    assert_eq!(ok.kind, TargetKind::Empty);
}

#[test]
fn fremde_datei_not_empty() {
    let t = TempDir::new("fremd");
    let ziel = t.join("Lumen");
    std::fs::create_dir(&ziel).unwrap();
    std::fs::write(ziel.join("notiz.txt"), b"x").unwrap();
    for allow in [false, true] {
        assert_eq!(
            check_target(&ziel, None, &fest(&t), &[], allow),
            Err(TargetRefusal::NotEmpty)
        );
    }
    assert_eq!(eintraege(&ziel), vec!["notiz.txt".to_owned()]);
}

#[test]
fn katalog_nur_mit_allow() {
    let t = TempDir::new("katalog");
    let ziel = t.join("Lumen");
    std::fs::create_dir(&ziel).unwrap();
    sqlite(&ziel.join("catalog.sqlite"), APPLICATION_ID, KNOWN_VERSION);
    assert_eq!(
        probe_catalog(&ziel.join("catalog.sqlite")),
        CatalogProbe::Lumen {
            user_version: KNOWN_VERSION
        }
    );
    let ok = check_target(&ziel, None, &fest(&t), &[], true).unwrap();
    assert_eq!(ok.kind, TargetKind::ExistingCatalog);
    assert_eq!(
        check_target(&ziel, None, &fest(&t), &[], false),
        Err(TargetRefusal::NotEmpty)
    );
    // Aelterer Lumen-Katalog (wird beim Oeffnen migriert) zaehlt auch.
    let alt = t.join("Alt");
    std::fs::create_dir(&alt).unwrap();
    sqlite(&alt.join("catalog.sqlite"), APPLICATION_ID, 1);
    let ok = check_target(&alt, None, &fest(&t), &[], true).unwrap();
    assert_eq!(ok.kind, TargetKind::ExistingCatalog);
}

#[test]
fn fremde_sqlite_foreign() {
    let t = TempDir::new("fremde-sqlite");
    let ziel = t.join("Lumen");
    std::fs::create_dir(&ziel).unwrap();
    sqlite(&ziel.join("catalog.sqlite"), 0x1234_5678, 1);
    assert_eq!(
        probe_catalog(&ziel.join("catalog.sqlite")),
        CatalogProbe::Foreign
    );
    assert_eq!(
        check_target(&ziel, None, &fest(&t), &[], true),
        Err(TargetRefusal::ForeignCatalog)
    );
    // Keine SQLite-Datei: ebenso fremd.
    std::fs::write(ziel.join("catalog.sqlite"), b"kein sqlite").unwrap();
    assert_eq!(
        probe_catalog(&ziel.join("catalog.sqlite")),
        CatalogProbe::Foreign
    );
    assert_eq!(
        probe_catalog(&ziel.join("fehlt.sqlite")),
        CatalogProbe::Missing
    );
}

#[test]
fn neuerer_katalog() {
    let t = TempDir::new("neuer");
    let ziel = t.join("Lumen");
    std::fs::create_dir(&ziel).unwrap();
    sqlite(
        &ziel.join("catalog.sqlite"),
        APPLICATION_ID,
        KNOWN_VERSION + 1,
    );
    assert_eq!(
        probe_catalog(&ziel.join("catalog.sqlite")),
        CatalogProbe::Newer {
            found: KNOWN_VERSION + 1
        }
    );
    assert_eq!(
        check_target(&ziel, None, &fest(&t), &[], true),
        Err(TargetRefusal::NewerCatalog)
    );
}

#[test]
fn karte_abgelehnt() {
    let t = TempDir::new("karte");
    let karte = t.join("karte");
    std::fs::create_dir(&karte).unwrap();
    // Ziel unterhalb der Karte, vorhanden oder nicht.
    for ziel in [karte.clone(), karte.join("DCIM/Lumen")] {
        assert_eq!(
            check_target(&ziel, None, &fest(&t), std::slice::from_ref(&karte), true),
            Err(TargetRefusal::Card)
        );
    }
    assert_eq!(eintraege(&karte), Vec::<String>::new(), "nichts angelegt");
}

#[test]
fn netz_abgelehnt() {
    let t = TempDir::new("netz");
    let netz = t.join("netz");
    std::fs::create_dir(&netz).unwrap();
    let mut vols = fest(&t);
    vols.push(volume(&netz, VolumeKind::Network));
    for ziel in [netz.join("Lumen"), netz.clone()] {
        assert_eq!(
            check_target(&ziel, None, &vols, &[], true),
            Err(TargetRefusal::Network)
        );
    }
    assert!(eintraege(&netz).is_empty());
}

#[test]
fn wechsel_erlaubt_mit_hinweis() {
    let t = TempDir::new("wechsel");
    let platte = t.join("usb");
    std::fs::create_dir(&platte).unwrap();
    let mut vols = fest(&t);
    vols.push(volume(&platte, VolumeKind::Removable));
    let ok = check_target(&platte.join("Lumen"), None, &vols, &[], true).unwrap();
    assert_eq!(ok.kind, TargetKind::New);
    assert!(ok.removable);
    let ok = check_target(&t.join("intern"), None, &vols, &[], true).unwrap();
    assert!(!ok.removable);
}

#[test]
fn innerhalb_aktuellem() {
    let t = TempDir::new("innen");
    let a = t.join("a");
    std::fs::create_dir(&a).unwrap();
    for ziel in [a.join("x"), a.clone(), t.join("a/./x/../")] {
        assert_eq!(
            check_target(&ziel, Some(&a), &fest(&t), &[], true),
            Err(TargetRefusal::InsideCurrent),
            "{}",
            ziel.display()
        );
    }
    // Daneben ist erlaubt, auch mit gleichem Namensanfang.
    let ok = check_target(&t.join("ab"), Some(&a), &fest(&t), &[], true).unwrap();
    assert_eq!(ok.kind, TargetKind::New);
}

#[cfg(unix)]
#[test]
fn nicht_beschreibbar() {
    use std::os::unix::fs::PermissionsExt;
    let t = TempDir::new("rechte");
    let ziel = t.join("Lumen");
    std::fs::create_dir(&ziel).unwrap();
    std::fs::set_permissions(&ziel, std::fs::Permissions::from_mode(0o500)).unwrap();
    // Als root greift der Rechte-Test nicht.
    if std::fs::write(ziel.join("root-test"), b"").is_ok() {
        let _ = std::fs::remove_file(ziel.join("root-test"));
        eprintln!("SKIP nicht_beschreibbar (root)");
        return;
    }
    let r = check_target(&ziel, None, &fest(&t), &[], true);
    assert!(matches!(r, Err(TargetRefusal::NotWritable(_))), "{r:?}");
    // Nicht vorhandenes Ziel unter dem gesperrten Ordner: Probe im Vorfahren.
    let r = check_target(&ziel.join("neu"), None, &fest(&t), &[], true);
    assert!(matches!(r, Err(TargetRefusal::NotWritable(_))), "{r:?}");
    std::fs::set_permissions(&ziel, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(eintraege(&ziel).is_empty());
}

#[cfg(not(unix))]
#[test]
fn nicht_beschreibbar() {
    eprintln!("SKIP nicht_beschreibbar (Windows)");
}

// ----- Verschieben (N11 Task 5) -----

use std::sync::atomic::AtomicBool;

use lumen_catalog::lumen_dir::{
    __copy_and_verify_with, CONFIG_FILES, MOVE_TMP, MoveError, MoveHooks, MoveProgress,
    check_move_target, check_space, check_target_with_config, copy_and_verify, delete_moved_parts,
    delete_moved_parts_except, discard_move, finish_move, moved_parts_size,
    moved_parts_size_except, plan_move, space_needed,
};
use lumen_catalog::{Catalog, CatalogEvent, CatalogPaths, OpenMode};
use sha2::{Digest, Sha256};

fn still() -> lumen_catalog::Notify {
    std::sync::Arc::new(|| {})
}

/// Wartet auf `Opened` und liefert die `catalog_uuid`.
fn oeffnen(paths: &CatalogPaths, mode: OpenMode) -> String {
    let cat = Catalog::open_with_mode(paths.clone(), mode, still());
    let ende = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        for ev in cat.poll() {
            match ev {
                CatalogEvent::Opened(info) => {
                    cat.shutdown();
                    return info.catalog_uuid;
                }
                CatalogEvent::OpenFailed(e) => panic!("Oeffnen gescheitert: {e}"),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < ende, "kein Oeffnen-Ergebnis");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn sha_datei(p: &Path) -> [u8; 32] {
    Sha256::digest(std::fs::read(p).unwrap()).into()
}

/// Alle Dateien unter `p` (relativ, mit SHA-256), sortiert.
fn baum(p: &Path) -> Vec<(String, [u8; 32])> {
    let mut v: Vec<(String, [u8; 32])> = walkdir::WalkDir::new(p)
        .into_iter()
        .map(Result::unwrap)
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            (
                e.path()
                    .strip_prefix(p)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                sha_datei(e.path()),
            )
        })
        .collect();
    v.sort();
    v
}

/// Echter Katalog (angelegt, geschlossen) plus je eine Datei in
/// `backups/`, `sidecars/`, Cache.
fn alter_ordner(t: &TempDir) -> (CatalogPaths, String) {
    let paths = CatalogPaths {
        data_dir: t.join("alt"),
        cache_dir: t.join("alt-cache"),
    };
    let uuid = oeffnen(&paths, OpenMode::CreateIfMissing);
    std::fs::create_dir_all(paths.backups()).unwrap();
    std::fs::write(
        paths.backups().join("catalog-v2-20261201-000000.sqlite"),
        b"sicherung",
    )
    .unwrap();
    std::fs::create_dir_all(paths.data_dir.join("sidecars")).unwrap();
    std::fs::write(
        paths.data_dir.join("sidecars/0123.lumen"),
        b"lumenSidecar: 1",
    )
    .unwrap();
    std::fs::create_dir_all(paths.thumbs_dir().join("ab/cd")).unwrap();
    std::fs::write(paths.thumbs_dir().join("ab/cd/1-x-1600.jpg"), b"jpeg").unwrap();
    if !paths.thumbs_db().exists() {
        std::fs::write(paths.thumbs_db(), b"thumbs").unwrap();
    }
    (paths, uuid)
}

#[test]
fn verschieben_erfolg() {
    let t = TempDir::new("move-ok");
    let (alt, uuid) = alter_ordner(&t);
    let vorher_data = baum(&alt.data_dir);
    let vorher_cache = baum(&alt.cache_dir);
    let ziel = t.join("neu/Lumen");
    let plan = plan_move(&alt, &ziel).unwrap();
    assert!(plan.target_created);
    assert!(
        plan.files
            .iter()
            .all(|f| f.rel != Path::new("catalog.lock"))
    );
    assert_eq!(
        plan.total_bytes,
        plan.files.iter().map(|f| f.len).sum::<u64>()
    );
    let mut schritte = Vec::new();
    copy_and_verify(&plan, &AtomicBool::new(false), &mut |p| schritte.push(p)).unwrap();
    assert!(
        schritte
            .iter()
            .any(|p| matches!(p, MoveProgress::Copying { .. }))
    );
    assert!(
        schritte
            .iter()
            .any(|p| matches!(p, MoveProgress::Verifying { .. }))
    );
    finish_move(&plan).unwrap();
    assert_eq!(
        sha_datei(&ziel.join("catalog.sqlite")),
        sha_datei(&alt.catalog())
    );
    assert!(ziel.join("cache/thumbs.sqlite").is_file());
    assert!(ziel.join("cache/thumbs/ab/cd/1-x-1600.jpg").is_file());
    assert!(
        ziel.join("backups/catalog-v2-20261201-000000.sqlite")
            .is_file()
    );
    assert!(ziel.join("sidecars/0123.lumen").is_file());
    assert!(!ziel.join("catalog.lock").exists());
    assert!(!ziel.join(MOVE_TMP).exists());
    assert_eq!(baum(&alt.data_dir), vorher_data, "Quelle unveraendert");
    assert_eq!(baum(&alt.cache_dir), vorher_cache, "Cache unveraendert");
    let neu = CatalogPaths {
        data_dir: ziel.clone(),
        cache_dir: ziel.join("cache"),
    };
    assert_eq!(oeffnen(&neu, OpenMode::MustExist), uuid);
}

#[test]
fn abbruch_mitten_im_kopieren() {
    let t = TempDir::new("move-abbruch");
    let (alt, _) = alter_ordner(&t);
    let vorher = baum(&alt.data_dir);
    let ziel = t.join("neu");
    let plan = plan_move(&alt, &ziel).unwrap();
    let hooks = MoveHooks {
        cancel_after_files: Some(1),
        flip_byte: None,
    };
    let r = __copy_and_verify_with(&plan, &AtomicBool::new(false), &mut |_| {}, &hooks);
    assert_eq!(r, Err(MoveError::Cancelled));
    assert!(ziel.exists(), "Kopie lag schon im Ziel");
    discard_move(&plan);
    assert!(!ziel.exists(), "Ziel wieder weg");
    assert_eq!(baum(&alt.data_dir), vorher);
    // Abbruch ueber die Flagge vor dem ersten Byte.
    let r = copy_and_verify(&plan, &AtomicBool::new(true), &mut |_| {});
    assert_eq!(r, Err(MoveError::Cancelled));
    discard_move(&plan);
    assert!(!ziel.exists());
}

#[test]
fn pruefsummenfehler() {
    let t = TempDir::new("move-sha");
    let (alt, _) = alter_ordner(&t);
    let ziel = t.join("neu");
    std::fs::create_dir(&ziel).unwrap();
    let plan = plan_move(&alt, &ziel).unwrap();
    assert!(!plan.target_created);
    let hooks = MoveHooks {
        cancel_after_files: None,
        flip_byte: Some(PathBuf::from("catalog.sqlite")),
    };
    let r = __copy_and_verify_with(&plan, &AtomicBool::new(false), &mut |_| {}, &hooks);
    assert_eq!(
        r,
        Err(MoveError::Checksum {
            rel: PathBuf::from("catalog.sqlite")
        })
    );
    discard_move(&plan);
    assert!(ziel.is_dir(), "vorhandener leerer Ordner bleibt");
    assert!(eintraege(&ziel).is_empty(), "{:?}", eintraege(&ziel));
}

#[test]
fn ziel_voll() {
    assert_eq!(space_needed(1000), 1100);
    assert_eq!(
        check_space(1100, Some(1099)),
        Err(MoveError::NoSpace {
            need: 1100,
            free: 1099
        })
    );
    assert_eq!(check_space(1100, Some(1100)), Ok(()));
    assert_eq!(check_space(1100, None), Ok(()));
}

#[test]
fn alte_daten_loeschen_genau_die_teile() {
    let t = TempDir::new("move-alt-weg");
    let paths = CatalogPaths {
        data_dir: t.join("alt"),
        cache_dir: t.join("alt/cache"),
    };
    oeffnen(&paths, OpenMode::CreateIfMissing);
    std::fs::create_dir_all(paths.backups()).unwrap();
    std::fs::write(paths.backups().join("b.sqlite"), b"b").unwrap();
    std::fs::create_dir_all(paths.data_dir.join("sidecars")).unwrap();
    std::fs::write(paths.data_dir.join("sidecars/s.lumen"), b"s").unwrap();
    std::fs::create_dir_all(paths.thumbs_dir().join("ab")).unwrap();
    std::fs::write(paths.thumbs_dir().join("ab/x.jpg"), b"x").unwrap();
    std::fs::write(paths.data_dir.join("catalog.sqlite-wal"), b"w").unwrap();
    std::fs::write(paths.data_dir.join("settings.toml"), b"[storage]\n").unwrap();
    std::fs::write(paths.data_dir.join("fremd.txt"), b"f").unwrap();
    std::fs::write(paths.data_dir.join("catalog.lock"), b"").unwrap();
    let groesse = moved_parts_size(&paths);
    assert!(groesse > 0);
    let geloescht = delete_moved_parts(&paths).unwrap();
    assert_eq!(geloescht, groesse);
    let mut rest = eintraege(&paths.data_dir);
    rest.retain(|n| n != "cache");
    assert_eq!(rest, ["fremd.txt", "settings.toml"]);
    assert!(!paths.thumbs_db().exists());
    assert!(!paths.thumbs_dir().exists());
    assert_eq!(moved_parts_size(&paths), 0);
}

/// Review Task 5 (wichtig): Ziel im aktuellen Cache-Ordner (getrennt vom
/// Datenordner, Linux-Standard `~/.cache/lumen`) wird abgelehnt wie eines im
/// Datenordner.
#[test]
fn ziel_im_cache_abgelehnt() {
    let t = TempDir::new("move-im-cache");
    let (alt, _) = alter_ordner(&t);
    assert_ne!(alt.cache_dir.parent(), Some(alt.data_dir.as_path()));
    let vols = fest(&t);
    for innen in [
        t.join("alt-cache/thumbs/Lumen"),
        t.join("alt-cache/neu"),
        t.join("alt-cache"),
        t.join("alt/Lumen"),
    ] {
        assert_eq!(
            check_move_target(&innen, &alt, &vols, &[], None, &[]).unwrap_err(),
            TargetRefusal::InsideCurrent,
            "{}",
            innen.display()
        );
    }
    assert!(!t.join("alt-cache/thumbs/Lumen").exists());
    assert_eq!(
        check_move_target(&t.join("neu"), &alt, &vols, &[], None, &[])
            .unwrap()
            .kind,
        TargetKind::New
    );
}

/// Review Task 5 (wichtig): liegt der aktuelle Lumen-Ordner unter einem
/// alten Wurzelordner (hier `alt-cache/thumbs/Lumen`), loescht „Alte Daten
/// löschen“ nichts davon; Groesse und Loeschen zaehlen nur die alten Teile.
#[test]
fn alte_daten_loeschen_schont_aktuellen_ort() {
    let t = TempDir::new("move-alt-schont");
    let (alt, _) = alter_ordner(&t);
    let nur_alt = moved_parts_size(&alt);
    let live = CatalogPaths {
        data_dir: t.join("alt-cache/thumbs/Lumen"),
        cache_dir: t.join("alt-cache/thumbs/Lumen/cache"),
    };
    oeffnen(&live, OpenMode::CreateIfMissing);
    std::fs::create_dir_all(live.backups()).unwrap();
    std::fs::write(live.backups().join("b.sqlite"), b"b").unwrap();
    std::fs::create_dir_all(live.data_dir.join("sidecars")).unwrap();
    std::fs::write(live.data_dir.join("sidecars/s.lumen"), b"s").unwrap();
    std::fs::create_dir_all(live.thumbs_dir()).unwrap();
    std::fs::write(live.thumbs_dir().join("x.jpg"), b"x").unwrap();
    let live_vorher = baum(&live.data_dir);
    // Ohne Schutz zaehlt der neue Ort mit (das war der Fehler).
    assert!(moved_parts_size(&alt) > nur_alt);
    let schutz = [live.data_dir.as_path(), live.cache_dir.as_path()];
    assert_eq!(moved_parts_size_except(&alt, &schutz), nur_alt);
    assert_eq!(delete_moved_parts_except(&alt, &schutz).unwrap(), nur_alt);
    assert_eq!(
        baum(&live.data_dir),
        live_vorher,
        "aktueller Ort unberuehrt"
    );
    assert!(!alt.data_dir.join("catalog.sqlite").exists());
    assert!(!alt.thumbs_db().exists());
    assert!(!t.join("alt-cache/thumbs/ab/cd/1-x-1600.jpg").exists());
    assert_eq!(moved_parts_size_except(&alt, &schutz), 0);
    // Der Schutz greift auch fuer einen alten Ort unter dem aktuellen.
    let t2 = TempDir::new("move-alt-unter");
    let (aussen, _) = alter_ordner(&t2);
    let innen_alt = CatalogPaths {
        data_dir: aussen.data_dir.clone(),
        cache_dir: aussen.data_dir.join("x"),
    };
    let vorher = baum(&aussen.data_dir);
    assert_eq!(
        delete_moved_parts_except(&innen_alt, &[t2.join("alt").as_path()]).unwrap(),
        0
    );
    assert_eq!(baum(&aussen.data_dir), vorher);
}

/// Review Task 5 (2a): der Katalog-Drop (wie `self.catalog = None` vor dem
/// Kopieren) schliesst die letzte Verbindung; SQLite checkpointet dabei und
/// loescht `-wal`, `catalog.sqlite` allein ist vollstaendig.
#[test]
fn schliessen_checkpointet_wal() {
    let t = TempDir::new("move-wal");
    let paths = CatalogPaths {
        data_dir: t.join("d"),
        cache_dir: t.join("c"),
    };
    let cat = Catalog::open_with_mode(paths.clone(), OpenMode::CreateIfMissing, still());
    let ende = std::time::Instant::now() + std::time::Duration::from_secs(20);
    'warten: loop {
        for ev in cat.poll() {
            if matches!(ev, CatalogEvent::Opened(_)) {
                break 'warten;
            }
        }
        assert!(std::time::Instant::now() < ende, "kein Opened");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    // Offen: WAL-Modus mit `-wal` (Seeding der Default-Presets schreibt).
    assert!(paths.data_dir.join("catalog.sqlite-wal").exists());
    drop(cat);
    for p in [
        paths.data_dir.join("catalog.sqlite-wal"),
        paths.data_dir.join("catalog.sqlite-shm"),
    ] {
        assert!(!p.exists(), "{}", p.display());
    }
    let plan = plan_move(&paths, &t.join("neu")).unwrap();
    assert!(
        plan.files
            .iter()
            .all(|f| !f.rel.to_string_lossy().starts_with("catalog.sqlite-"))
    );
    // Die Hauptdatei allein enthaelt alles: Presets sind da.
    let c = Connection::open(paths.data_dir.join("catalog.sqlite")).unwrap();
    let n: i64 = c
        .query_row("SELECT count(*) FROM presets", [], |r| r.get(0))
        .unwrap();
    assert!(n > 0);
}

/// Review Task 5 (2b): freier Platz eines noch fehlenden Ziels = Platz des
/// naechsten vorhandenen Vorfahren, nicht `None`/0.
#[test]
fn freier_platz_am_vorfahren() {
    let t = TempDir::new("move-frei");
    let fehlt = t.join("a/b/Lumen");
    assert!(!fehlt.exists());
    let frei = lumen_catalog::card_import::free_bytes(&fehlt);
    assert!(frei.is_some_and(|f| f > 0), "{frei:?}");
    let vorfahr = lumen_catalog::card_import::free_bytes(&t.0).unwrap();
    // Gleiches Dateisystem; Abstand nur durch parallele Tests.
    let diff = frei.unwrap().abs_diff(vorfahr);
    assert!(diff < 1 << 30, "{diff}");
}

/// Final-Review storage-1: ein Ziel in einer Fotowurzel des Katalogs (oder
/// die Wurzel selbst) wird abgelehnt; daneben ist erlaubt.
#[test]
fn ziel_in_fotowurzel_abgelehnt() {
    let t = TempDir::new("move-fotowurzel");
    let (alt, _) = alter_ordner(&t);
    let fotos = t.join("Fotos");
    std::fs::create_dir_all(fotos.join("2026")).unwrap();
    std::fs::write(fotos.join("2026/a.jpg"), b"x").unwrap();
    let vols = fest(&t);
    let wurzeln = [fotos.clone()];
    for innen in [fotos.join("Lumen"), fotos.join("2026/Lumen"), fotos.clone()] {
        assert_eq!(
            check_move_target(&innen, &alt, &vols, &[], None, &wurzeln).unwrap_err(),
            TargetRefusal::InsidePhotoRoot,
            "{}",
            innen.display()
        );
    }
    assert!(!fotos.join("Lumen").exists());
    let ok = check_move_target(&t.join("Fotos2"), &alt, &vols, &[], None, &wurzeln).unwrap();
    assert_eq!(ok.kind, TargetKind::New);
}

/// Final-Review storage-4: ist das Ziel der Konfigordner (Windows: gleich
/// dem Plattform-Datenordner), zaehlen `settings.toml` und `.bak` nicht als
/// fremde Dateien; in jedem anderen Ordner schon.
#[test]
fn konfigordner_mit_einstellungen_gilt_als_leer() {
    let t = TempDir::new("ziel-konfig");
    let konfig = t.join("Lumen");
    std::fs::create_dir_all(&konfig).unwrap();
    for n in CONFIG_FILES {
        std::fs::write(konfig.join(n), b"[storage]\n").unwrap();
    }
    std::fs::write(konfig.join(".settings.toml.123.4.tmp"), b"x").unwrap();
    let ok = check_target_with_config(&konfig, None, &fest(&t), &[], true, Some(&konfig)).unwrap();
    assert_eq!(ok.kind, TargetKind::Empty);
    // Ohne Konfigordner (oder ein anderer): fremde Dateien.
    assert_eq!(
        check_target(&konfig, None, &fest(&t), &[], true),
        Err(TargetRefusal::NotEmpty)
    );
    assert_eq!(
        check_target_with_config(&konfig, None, &fest(&t), &[], true, Some(&t.join("x"))),
        Err(TargetRefusal::NotEmpty)
    );
    // Verschieben zurueck an den Standard (Konfigordner), alte Daten geloescht.
    let (alt, _) = alter_ordner(&t);
    let ok = check_move_target(&konfig, &alt, &fest(&t), &[], Some(&konfig), &[]).unwrap();
    assert_eq!(ok.kind, TargetKind::Empty);
    // Eine echte fremde Datei bleibt fremd.
    std::fs::write(konfig.join("fremd.txt"), b"f").unwrap();
    assert_eq!(
        check_target_with_config(&konfig, None, &fest(&t), &[], true, Some(&konfig)),
        Err(TargetRefusal::NotEmpty)
    );
}

/// Final-Review cross-3: ist ein Teilordner (`cache/thumbs`, `sidecars`,
/// `backups`) ein symbolischer Link, loescht „Alte Daten löschen“ nichts im
/// Linkziel; Groesse zaehlt es nicht.
#[cfg(unix)]
#[test]
fn alte_daten_loeschen_folgt_keinem_link() {
    let t = TempDir::new("move-alt-link");
    let (alt, _) = alter_ordner(&t);
    let fremd = t.join("fremd-thumbs");
    std::fs::create_dir_all(fremd.join("zz")).unwrap();
    std::fs::write(fremd.join("zz/fremd.jpg"), b"fremd").unwrap();
    std::fs::remove_dir_all(alt.thumbs_dir()).unwrap();
    std::os::unix::fs::symlink(&fremd, alt.thumbs_dir()).unwrap();
    let fremd_sc = t.join("fremd-sidecars");
    std::fs::create_dir_all(fremd_sc.join("leer")).unwrap();
    std::fs::write(fremd_sc.join("s.lumen"), b"s").unwrap();
    std::fs::remove_dir_all(alt.data_dir.join("sidecars")).unwrap();
    std::os::unix::fs::symlink(&fremd_sc, alt.data_dir.join("sidecars")).unwrap();
    let vorher = baum(&fremd);
    let vorher_sc = baum(&fremd_sc);
    let groesse = moved_parts_size(&alt);
    assert_eq!(delete_moved_parts(&alt).unwrap(), groesse);
    assert_eq!(baum(&fremd), vorher, "Linkziel thumbs unberuehrt");
    assert_eq!(baum(&fremd_sc), vorher_sc, "Linkziel sidecars unberuehrt");
    assert!(
        fremd_sc.join("leer").is_dir(),
        "leerer Ordner im Linkziel bleibt"
    );
    assert!(!alt.data_dir.join("catalog.sqlite").exists());
}

#[cfg(not(unix))]
#[test]
fn alte_daten_loeschen_folgt_keinem_link() {
    eprintln!("SKIP alte_daten_loeschen_folgt_keinem_link (Windows)");
}

/// Final-Review storage-3: `MustExist` mit vorhandenem Katalog, aber
/// fehlendem Ordner ueber dem Cache (Daten aus der Umgebung, Cache aus
/// `[storage] dir` auf einer nicht eingehaengten Platte): `Missing` mit dem
/// Cache-Ort, nichts angelegt.
#[test]
fn must_exist_legt_keinen_cache_auf_fehlender_platte_an() {
    let t = TempDir::new("must-cache");
    let daten = t.join("daten");
    oeffnen(
        &CatalogPaths {
            data_dir: daten.clone(),
            cache_dir: t.join("c1"),
        },
        OpenMode::CreateIfMissing,
    );
    let weg = t.join("weg");
    let paths = CatalogPaths {
        data_dir: daten,
        cache_dir: weg.join("cache"),
    };
    let cat = Catalog::open_with_mode(paths, OpenMode::MustExist, still());
    let ende = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let fehler = 'warten: loop {
        for ev in cat.poll() {
            match ev {
                CatalogEvent::OpenFailed(e) => break 'warten e,
                CatalogEvent::Opened(_) => panic!("geoeffnet statt Missing"),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < ende, "kein Oeffnen-Ergebnis");
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    cat.shutdown();
    assert_eq!(
        fehler,
        lumen_catalog::OpenError::Missing { dir: weg.clone() }
    );
    assert!(!weg.exists(), "nichts auf der fehlenden Platte angelegt");
}
