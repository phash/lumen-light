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
