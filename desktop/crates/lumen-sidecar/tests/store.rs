//! Schreiben ueber `SidecarStore`: stilles Ausweichen bei Schreibschutz,
//! Rueckkehr neben das Foto, Konflikte, Sicherung `.bak` (Spec „Name und
//! Ort“, „Lesen, Pruefen, Ausnahmen“, „Konflikt“).
//!
//! Rechte-Tests sind Unix-only (Plan-Ruling 17): unter Windows blockiert
//! `chmod` das Anlegen nicht. Dort meldet je Test ein Zwilling
//! `SKIP <name> (Windows)`. Als root greifen Dateirechte nicht: dann
//! `SKIP <name> (root)`, einmal je Test.

mod common;

#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

use common::{TempDir, datei, inventory};
#[cfg(unix)]
use lumen_sidecar::fallback_path;
use lumen_sidecar::{Loaded, Location, SidecarStore, WriteError, beside_path, load};

fn foto(dir: &TempDir, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, b"kein echtes RAW").unwrap();
    p
}

#[cfg(unix)]
fn root_skip(name: &str) -> bool {
    if common::ist_root() {
        eprintln!("SKIP {name} (root)");
        return true;
    }
    false
}

#[cfg(unix)]
fn kanonisch(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap()
}

/// Schreibgeschuetzter Ordner mit Foto; liefert (Temp, Foto, Datenordner).
#[cfg(unix)]
fn schreibgeschuetzt(name: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = TempDir::new(name);
    std::fs::create_dir(dir.join("karte")).unwrap();
    let photo = dir.join("karte/DSC_0001.NEF");
    std::fs::write(&photo, b"kein echtes RAW").unwrap();
    common::chmod(&dir.join("karte"), 0o555);
    let data = dir.join("data");
    (dir, photo, data)
}

#[cfg(unix)]
#[test]
fn schreibgeschuetzt_weicht_still_aus() {
    if root_skip("schreibgeschuetzt_weicht_still_aus") {
        return;
    }
    let (_dir, photo, data) = schreibgeschuetzt("store-ro");
    let mut store = SidecarStore::new(Some(data.clone()));
    let f = datei("2026-11-30T14:03:12.345Z", 0.5, None);
    let w = store.write(&photo, &f, None).unwrap();
    assert_eq!(w.at, Location::Fallback);
    assert!(!beside_path(&photo).exists());
    let fb = fallback_path(&kanonisch(&photo), &data);
    assert!(fb.is_file());
    match load(&photo, Some(&data)) {
        Loaded::Ok { file, at, disk } => {
            assert_eq!(at, Location::Fallback);
            assert_eq!(disk, w.disk);
            assert_eq!(
                file.image.path.as_deref(),
                Some(kanonisch(&photo).to_str().unwrap())
            );
            assert_eq!(file.edit_state.adjustments.exposure, 0.5);
        }
        other => panic!("{other:?}"),
    }
    // Zweiter Schreibvorgang: Ordner ist gemerkt, wieder Ausweichordner.
    let w2 = store
        .write(
            &photo,
            &datei("2026-11-30T14:03:13.000Z", 0.6, None),
            Some(&w.disk),
        )
        .unwrap();
    assert_eq!(w2.at, Location::Fallback);
    assert_eq!(store.disk_state(&photo), Some(w2.disk));
}

#[cfg(unix)]
#[test]
fn zurueck_im_beschreibbaren_ordner() {
    if root_skip("zurueck_im_beschreibbaren_ordner") {
        return;
    }
    let (dir, photo, data) = schreibgeschuetzt("store-zurueck");
    let w = SidecarStore::new(Some(data.clone()))
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.5, None), None)
        .unwrap();
    assert_eq!(w.at, Location::Fallback);
    common::chmod(&dir.join("karte"), 0o755);

    let mut store = SidecarStore::new(Some(data.clone()));
    let w2 = store
        .write(
            &photo,
            &datei("2026-11-30T14:03:13.000Z", 0.7, None),
            Some(&w.disk),
        )
        .unwrap();
    assert_eq!(w2.at, Location::Beside);
    assert!(beside_path(&photo).is_file());
    assert!(!fallback_path(&kanonisch(&photo), &data).exists());
    match load(&photo, Some(&data)) {
        Loaded::Ok { file, at, .. } => {
            assert_eq!(at, Location::Beside);
            assert_eq!(file.image.path, None);
            assert_eq!(file.edit_state.adjustments.exposure, 0.7);
        }
        other => panic!("{other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn ohne_datenordner_echter_fehler() {
    if root_skip("ohne_datenordner_echter_fehler") {
        return;
    }
    let (_dir, photo, _data) = schreibgeschuetzt("store-ohne-daten");
    let mut store = SidecarStore::new(None);
    let r = store.write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.5, None), None);
    assert!(matches!(r, Err(WriteError::NoFallbackDir)), "{r:?}");
}

#[cfg(unix)]
#[test]
fn ausweichordner_0700() {
    use std::os::unix::fs::PermissionsExt;
    if root_skip("ausweichordner_0700") {
        return;
    }
    let (dir, photo, _) = schreibgeschuetzt("store-0700");
    let data = dir.join("neu/tief/data");
    let mut store = SidecarStore::new(Some(data.clone()));
    let w = store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.5, None), None)
        .unwrap();
    assert_eq!(w.at, Location::Fallback);
    for p in [
        dir.join("neu"),
        dir.join("neu/tief"),
        data.clone(),
        data.join("sidecars"),
    ] {
        let mode = std::fs::metadata(&p).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{p:?}");
    }
}

#[cfg(unix)]
#[test]
fn nicht_lesbar_nie_schreiben() {
    if root_skip("nicht_lesbar_nie_schreiben") {
        return;
    }
    let dir = TempDir::new("store-unlesbar");
    let photo = foto(&dir, "DSC_0001.NEF");
    let neben = beside_path(&photo);
    std::fs::write(&neben, b"fremder Inhalt").unwrap();
    common::chmod(&neben, 0o000);
    assert!(matches!(
        load(&photo, None),
        Loaded::Unreadable {
            at: Location::Beside,
            ..
        }
    ));
    let mut store = SidecarStore::new(Some(dir.join("data")));
    let r = store.write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.5, None), None);
    assert!(
        matches!(
            r,
            Err(WriteError::Conflict {
                current: Loaded::Unreadable { .. }
            })
        ),
        "{r:?}"
    );
    common::chmod(&neben, 0o644);
    assert_eq!(std::fs::read(&neben).unwrap(), b"fremder Inhalt");
}

#[cfg(windows)]
#[test]
fn schreibgeschuetzt_weicht_still_aus() {
    eprintln!("SKIP schreibgeschuetzt_weicht_still_aus (Windows)");
}

#[cfg(windows)]
#[test]
fn zurueck_im_beschreibbaren_ordner() {
    eprintln!("SKIP zurueck_im_beschreibbaren_ordner (Windows)");
}

#[cfg(windows)]
#[test]
fn ohne_datenordner_echter_fehler() {
    eprintln!("SKIP ohne_datenordner_echter_fehler (Windows)");
}

#[cfg(windows)]
#[test]
fn ausweichordner_0700() {
    eprintln!("SKIP ausweichordner_0700 (Windows)");
}

#[cfg(windows)]
#[test]
fn nicht_lesbar_nie_schreiben() {
    eprintln!("SKIP nicht_lesbar_nie_schreiben (Windows)");
}

#[test]
fn konflikt_fremd_geaendert() {
    let dir = TempDir::new("store-konflikt");
    let photo = foto(&dir, "DSC_0001.NEF");
    let mut store = SidecarStore::new(None);
    let w = store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.1, None), None)
        .unwrap();
    // Fremdes Programm schreibt eine gueltige, andere Datei.
    let fremd = lumen_sidecar::to_bytes(&datei("2026-11-30T14:04:00.000Z", 0.9, None));
    std::fs::write(beside_path(&photo), &fremd).unwrap();

    let r = store.write(
        &photo,
        &datei("2026-11-30T14:05:00.000Z", 0.2, None),
        Some(&w.disk),
    );
    match r {
        Err(WriteError::Conflict {
            current: Loaded::Ok { file, at, disk },
        }) => {
            assert_eq!(at, Location::Beside);
            assert_eq!(file.edit_state.adjustments.exposure, 0.9);
            assert_ne!(disk, w.disk);
            // Mit dem neuen Stand als Erwartung geht es weiter.
            let w3 = store
                .write(
                    &photo,
                    &datei("2026-11-30T14:06:00.000Z", 0.3, None),
                    Some(&disk),
                )
                .unwrap();
            assert_eq!(w3.at, Location::Beside);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(std::fs::read(beside_path(&photo)).unwrap().len() as u64, {
        store.disk_state(&photo).unwrap().len
    });

    // Ohne Erwartung, aber mit vorhandener Datei: ebenfalls Konflikt.
    let r = store.write(&photo, &datei("2026-11-30T14:07:00.000Z", 0.4, None), None);
    assert!(matches!(r, Err(WriteError::Conflict { .. })), "{r:?}");
}

#[test]
fn geloescht_ist_kein_konflikt() {
    let dir = TempDir::new("store-geloescht");
    let photo = foto(&dir, "DSC_0001.NEF");
    let mut store = SidecarStore::new(None);
    let w = store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.1, None), None)
        .unwrap();
    std::fs::remove_file(beside_path(&photo)).unwrap();
    assert_eq!(store.disk_state(&photo), None);
    let w2 = store
        .write(
            &photo,
            &datei("2026-11-30T14:04:00.000Z", 0.2, None),
            Some(&w.disk),
        )
        .unwrap();
    assert_eq!(w2.at, Location::Beside);
    assert!(beside_path(&photo).is_file());
}

#[test]
fn bak_ersetzt_aelteres() {
    let dir = TempDir::new("store-bak");
    let photo = foto(&dir, "DSC_0001.NEF");
    let neben = beside_path(&photo);
    let bak = dir.join("DSC_0001.NEF.lumen.bak");
    let store = SidecarStore::new(None);

    std::fs::write(&neben, b"erste").unwrap();
    store.backup(&neben).unwrap();
    assert!(!neben.exists());
    assert_eq!(std::fs::read(&bak).unwrap(), b"erste");

    std::fs::write(&neben, b"zweite").unwrap();
    store.backup(&neben).unwrap();
    assert!(!neben.exists());
    assert_eq!(std::fs::read(&bak).unwrap(), b"zweite");
}

#[test]
fn fremde_dateien_unberuehrt() {
    let dir = TempDir::new("store-fremd");
    let photo = foto(&dir, "DSC_0001.NEF");
    std::fs::write(dir.join("DSC_0001.xmp"), b"lr").unwrap();
    std::fs::write(dir.join("DSC_0001.NEF.xmp"), b"dt").unwrap();
    std::fs::write(dir.join("foo.lumen.bak.old"), b"alt").unwrap();
    std::fs::write(dir.join("bar.txt"), b"text").unwrap();
    let vorher = inventory(dir.path());

    let mut store = SidecarStore::new(Some(dir.join("data")));
    store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.1, None), None)
        .unwrap();
    store.backup(&beside_path(&photo)).unwrap();

    let nachher = inventory(dir.path());
    for (k, v) in &vorher {
        assert_eq!(nachher.get(k), Some(v), "{k:?} veraendert");
    }
    let neu: Vec<_> = nachher
        .keys()
        .filter(|k| !vorher.contains_key(*k))
        .collect();
    assert_eq!(neu, [std::ffi::OsStr::new("DSC_0001.NEF.lumen.bak")]);
}

#[test]
fn bilddatei_bleibt_unberuehrt() {
    let dir = TempDir::new("store-foto");
    let photo = foto(&dir, "DSC_0001.NEF");
    let meta = std::fs::metadata(&photo).unwrap();
    let mut store = SidecarStore::new(None);
    store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.1, None), None)
        .unwrap();
    let _ = load(&photo, None);
    assert_eq!(std::fs::read(&photo).unwrap(), b"kein echtes RAW");
    assert_eq!(
        std::fs::metadata(&photo).unwrap().modified().unwrap(),
        meta.modified().unwrap()
    );
}

/// Ausweichdatei des Fotos mit verbogenem JSON (`lumenSidecar` gesetzt oder
/// entfernt) direkt in den Ausweichordner legen.
fn ausweich_roh(data: &std::path::Path, photo: &std::path::Path, version: Option<u64>) -> PathBuf {
    let c = std::fs::canonicalize(photo).unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&lumen_sidecar::to_bytes(&datei(
        "2026-11-30T14:03:12.345Z",
        0.8,
        Some(c.to_string_lossy().into_owned()),
    )))
    .unwrap();
    match version {
        Some(n) => v["lumenSidecar"] = serde_json::json!(n),
        None => {
            v.as_object_mut().unwrap().remove("lumenSidecar");
        }
    }
    let p = lumen_sidecar::fallback_path(&c, data);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, common::bytes(&v)).unwrap();
    p
}

#[test]
fn neuere_ausweichdatei_nie_ueberschrieben() {
    let dir = TempDir::new("store-neuer-fb");
    let data = dir.join("data");
    let photo = foto(&dir, "DSC_0001.NEF");
    let mut store = SidecarStore::new(Some(data.clone()));
    let w = store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.1, None), None)
        .unwrap();
    let fb = ausweich_roh(&data, &photo, Some(2));
    let fb_bytes = std::fs::read(&fb).unwrap();
    let neuer_disk = match load(&photo, Some(&data)) {
        Loaded::Newer { at, disk } => {
            assert_eq!(at, Location::Fallback);
            disk
        }
        other => panic!("{other:?}"),
    };
    // Weder mit dem alten Stand daneben noch mit dem Stand der neueren Datei
    // als Erwartung wird geschrieben oder geloescht.
    for expected in [w.disk, neuer_disk] {
        let r = store.write(
            &photo,
            &datei("2026-11-30T14:04:00.000Z", 0.2, None),
            Some(&expected),
        );
        assert!(
            matches!(
                r,
                Err(WriteError::Conflict {
                    current: Loaded::Newer {
                        at: Location::Fallback,
                        ..
                    }
                })
            ),
            "{r:?}"
        );
        assert_eq!(std::fs::read(&fb).unwrap(), fb_bytes);
    }
}

#[test]
fn defekte_ausweichdatei_nie_geloescht() {
    let dir = TempDir::new("store-defekt-fb");
    let data = dir.join("data");
    let photo = foto(&dir, "DSC_0001.NEF");
    let mut store = SidecarStore::new(Some(data.clone()));
    let w = store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.1, None), None)
        .unwrap();
    let fb = ausweich_roh(&data, &photo, None);
    let fb_bytes = std::fs::read(&fb).unwrap();
    assert!(matches!(
        load(&photo, Some(&data)),
        Loaded::Ok {
            at: Location::Beside,
            ..
        }
    ));
    let w2 = store
        .write(
            &photo,
            &datei("2026-11-30T14:04:00.000Z", 0.2, None),
            Some(&w.disk),
        )
        .unwrap();
    assert_eq!(w2.at, Location::Beside);
    assert_eq!(std::fs::read(&fb).unwrap(), fb_bytes);
}

#[test]
fn defekt_daneben_gueltige_ausweichdatei_gewinnt_und_bak() {
    let dir = TempDir::new("store-defekt-neben");
    let data = dir.join("data");
    let photo = foto(&dir, "DSC_0001.NEF");
    let neben = beside_path(&photo);
    std::fs::write(&neben, b"kein JSON").unwrap();
    let fb = ausweich_roh(&data, &photo, Some(1));
    let fb_disk = match load(&photo, Some(&data)) {
        Loaded::Ok { at, disk, file } => {
            assert_eq!(at, Location::Fallback);
            assert_eq!(file.edit_state.adjustments.exposure, 0.8);
            disk
        }
        other => panic!("{other:?}"),
    };
    let mut store = SidecarStore::new(Some(data.clone()));
    let w = store
        .write(
            &photo,
            &datei("2026-11-30T14:04:00.000Z", 0.2, None),
            Some(&fb_disk),
        )
        .unwrap();
    assert_eq!(w.at, Location::Beside);
    // Die kaputte Datei daneben wird nie ohne Sicherung ersetzt.
    assert_eq!(
        std::fs::read(dir.join("DSC_0001.NEF.lumen.bak")).unwrap(),
        b"kein JSON"
    );
    assert!(!fb.exists());
    assert!(matches!(
        load(&photo, Some(&data)),
        Loaded::Ok {
            at: Location::Beside,
            ..
        }
    ));
}

#[cfg(unix)]
#[test]
fn schreibgeschuetzt_defekt_daneben_kein_konfliktkreis() {
    if root_skip("schreibgeschuetzt_defekt_daneben_kein_konfliktkreis") {
        return;
    }
    let dir = TempDir::new("store-ro-defekt");
    std::fs::create_dir(dir.join("karte")).unwrap();
    let photo = dir.join("karte/DSC_0001.NEF");
    std::fs::write(&photo, b"kein echtes RAW").unwrap();
    let neben = beside_path(&photo);
    std::fs::write(&neben, b"kein JSON").unwrap();
    common::chmod(&dir.join("karte"), 0o555);
    let data = dir.join("data");

    let defekt = match load(&photo, Some(&data)) {
        Loaded::Corrupt { at, disk, .. } => {
            assert_eq!(at, Location::Beside);
            disk
        }
        other => panic!("{other:?}"),
    };
    let mut store = SidecarStore::new(Some(data.clone()));
    // Sicherung scheitert im schreibgeschuetzten Ordner.
    assert!(store.backup(&neben).is_err());
    let w = store
        .write(
            &photo,
            &datei("2026-11-30T14:04:00.000Z", 0.2, None),
            Some(&defekt),
        )
        .unwrap();
    assert_eq!(w.at, Location::Fallback);
    match load(&photo, Some(&data)) {
        Loaded::Ok { at, disk, file } => {
            assert_eq!(at, Location::Fallback);
            assert_eq!(disk, w.disk);
            assert_eq!(file.edit_state.adjustments.exposure, 0.2);
        }
        other => panic!("{other:?}"),
    }
    let w2 = store
        .write(
            &photo,
            &datei("2026-11-30T14:05:00.000Z", 0.3, None),
            Some(&w.disk),
        )
        .unwrap();
    assert_eq!(w2.at, Location::Fallback);
    // Neue Sitzung (neuer Store) ebenso.
    let w3 = SidecarStore::new(Some(data.clone()))
        .write(
            &photo,
            &datei("2026-11-30T14:06:00.000Z", 0.4, None),
            Some(&w2.disk),
        )
        .unwrap();
    assert_eq!(w3.at, Location::Fallback);
    assert_eq!(std::fs::read(&neben).unwrap(), b"kein JSON");
    common::chmod(&dir.join("karte"), 0o755);
}

#[cfg(windows)]
#[test]
fn schreibgeschuetzt_defekt_daneben_kein_konfliktkreis() {
    eprintln!("SKIP schreibgeschuetzt_defekt_daneben_kein_konfliktkreis (Windows)");
}

#[test]
fn gesperrtes_umbenennen_ist_io_fehler() {
    let dir = TempDir::new("store-rename-gesperrt");
    let data = dir.join("data");
    let photo = foto(&dir, "DSC_0001.NEF");
    let mut store = SidecarStore::new(Some(data.clone()));
    let w = store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.1, None), None)
        .unwrap();
    let vorher = inventory(dir.path());

    // Virenscanner/Sync-Dienst haelt das Ziel offen: Windows meldet
    // ERROR_ACCESS_DENIED beim Umbenennen.
    store.fail_next_rename(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    let r = store.write(
        &photo,
        &datei("2026-11-30T14:04:00.000Z", 0.2, None),
        Some(&w.disk),
    );
    match r {
        Err(WriteError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied),
        other => panic!("{other:?}"),
    }
    // Nichts ausgewichen, keine Temp-Datei liegen geblieben.
    assert!(!data.exists());
    assert_eq!(inventory(dir.path()), vorher);

    // Wiederholung landet wieder daneben (Ordner nicht als schreibgeschuetzt
    // gemerkt).
    let w2 = store
        .write(
            &photo,
            &datei("2026-11-30T14:04:00.000Z", 0.2, None),
            Some(&w.disk),
        )
        .unwrap();
    assert_eq!(w2.at, Location::Beside);
}

/// Final-Review 2: eine Ausweichdatei ohne lesbaren Eigentuemer (neuere
/// Version mit anderem `image`-Aufbau oder kein JSON) wird nie ueberschrieben
/// und nie nach `.bak` verschoben; das Schreiben scheitert wie bei einer
/// fremden Ausweichdatei (Ruling 10).
#[cfg(unix)]
#[test]
fn ausweichdatei_ohne_eigentuemer_bleibt() {
    if root_skip("ausweichdatei_ohne_eigentuemer_bleibt") {
        return;
    }
    let (_dir, photo, data) = schreibgeschuetzt("store-fb-unbekannt");
    let c = kanonisch(&photo);
    let fb = fallback_path(&c, &data);
    std::fs::create_dir_all(fb.parent().unwrap()).unwrap();
    let neuer = common::bytes(&serde_json::json!({
        "lumenSidecar": 2,
        "image": { "ref": { "absolutePath": c.to_string_lossy() } },
        "editState": { "kuenftig": true },
    }));
    for inhalt in [neuer, b"kein JSON".to_vec()] {
        std::fs::write(&fb, &inhalt).unwrap();
        let mut store = SidecarStore::new(Some(data.clone()));
        let r = store.write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.5, None), None);
        match r {
            Err(WriteError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists),
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read(&fb).unwrap(), inhalt, "byte-gleich");
        let mut bak = fb.clone().into_os_string();
        bak.push(".bak");
        assert!(!PathBuf::from(bak).exists(), "nicht gesichert und ersetzt");
        assert!(!beside_path(&photo).exists());
    }
}

#[cfg(windows)]
#[test]
fn ausweichdatei_ohne_eigentuemer_bleibt() {
    eprintln!("SKIP ausweichdatei_ohne_eigentuemer_bleibt (Windows)");
}

/// CORE-2 / CATALOGB-3: ein ungueltiger Stand (NaN) wird nie geschrieben,
/// weder neben das Foto noch in den Ausweichordner; die vorhandene Datei
/// bleibt bytegleich, keine Temp-Datei.
#[test]
fn ungueltiger_stand_wird_nie_geschrieben() {
    let dir = TempDir::new("store-nan");
    let data = dir.join("daten");
    let photo = foto(&dir, "DSC_0001.NEF");
    let mut store = SidecarStore::new(Some(data.clone()));
    let w = store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.5, None), None)
        .unwrap();
    let neben = beside_path(&photo);
    let vorher = std::fs::read(&neben).unwrap();
    let mut kaputt = datei("2026-11-30T14:03:13.000Z", 0.6, None);
    kaputt.edit_state.straighten_angle = f64::NAN;
    let r = store.write(&photo, &kaputt, Some(&w.disk));
    assert!(matches!(r, Err(WriteError::Invalid(_))), "{r:?}");
    let r = store.write_fallback(&photo, &kaputt, Some(&w.disk));
    assert!(matches!(r, Err(WriteError::Invalid(_))), "{r:?}");
    kaputt.edit_state.straighten_angle = 0.0;
    kaputt.edit_state.adjustments.exposure = f64::INFINITY;
    let r = store.write(&photo, &kaputt, Some(&w.disk));
    assert!(matches!(r, Err(WriteError::Invalid(_))), "{r:?}");
    assert_eq!(std::fs::read(&neben).unwrap(), vorher);
    // Kein Ausweichordner angelegt, nichts darin.
    let sidecars = data.join("sidecars");
    assert!(
        !sidecars.exists() || inventory(&sidecars).is_empty(),
        "Ausweichdatei geschrieben"
    );
    let namen: Vec<String> = inventory(&dir.0)
        .keys()
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    assert!(
        namen.iter().all(|n| !n.contains("tmp")),
        "Temp uebrig: {namen:?}"
    );
    assert!(matches!(load(&photo, Some(&data)), Loaded::Ok { .. }));
}
