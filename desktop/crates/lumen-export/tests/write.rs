use lumen_export::ExportError;
use lumen_export::write_new;
use std::fs;
use std::path::Path;

fn tmp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("lumen-export-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn no_temp_left(dir: &Path) {
    for e in fs::read_dir(dir).unwrap() {
        let n = e.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!n.ends_with(".lumen-tmp"), "Temp uebrig: {n}");
    }
}

#[test]
fn schreibt_neu() {
    let d = tmp_dir("neu");
    let p = write_new(&d, "x", "jpg", b"abc").unwrap();
    assert_eq!(p, d.join("x.jpg"));
    assert_eq!(fs::read(&p).unwrap(), b"abc");
    no_temp_left(&d);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn kollision_zaehlt_hoch() {
    let d = tmp_dir("kol");
    fs::write(d.join("x.jpg"), b"orig").unwrap();
    let p2 = write_new(&d, "x", "jpg", b"b").unwrap();
    assert_eq!(p2, d.join("x-2.jpg"));
    let p3 = write_new(&d, "x", "jpg", b"c").unwrap();
    assert_eq!(p3, d.join("x-3.jpg"));
    assert_eq!(fs::read(d.join("x.jpg")).unwrap(), b"orig");
    no_temp_left(&d);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn zwei_threads_gleicher_name() {
    let d = tmp_dir("thr");
    let hs: Vec<_> = (0..8u8)
        .map(|i| {
            let d = d.clone();
            std::thread::spawn(move || write_new(&d, "x", "jpg", &[i]).unwrap())
        })
        .collect();
    let mut paths: Vec<_> = hs.into_iter().map(|h| h.join().unwrap()).collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), 8);
    let mut inhalt: Vec<u8> = paths.iter().map(|p| fs::read(p).unwrap()[0]).collect();
    inhalt.sort();
    assert_eq!(inhalt, (0..8u8).collect::<Vec<_>>());
    no_temp_left(&d);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn nicht_beschreibbar() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp_dir("ro");
        fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
        // Als root greift die Rechtepruefung nicht.
        if unsafe { libc::geteuid() } == 0 {
            println!("SKIP nicht_beschreibbar (root)");
        } else {
            let r = write_new(&d, "x", "jpg", b"a");
            assert!(matches!(r, Err(ExportError::NotWritable(_))), "{r:?}");
            no_temp_left(&d);
        }
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(&d).unwrap();
    }
    #[cfg(not(unix))]
    println!("SKIP nicht_beschreibbar (Windows)");
}

#[test]
fn legt_export_ordner_an() {
    let d = tmp_dir("anlegen");
    let p = write_new(&d.join("Export"), "x", "png", b"z").unwrap();
    assert_eq!(p, d.join("Export").join("x.png"));
    fs::remove_dir_all(&d).unwrap();
}

/// N8 Review Minor 7: ein fehlender fester Zielordner (z. B. abgezogenes
/// Laufwerk unter einem Mountpunkt) wird nie still angelegt.
#[test]
fn fester_ordner_fehlt_wird_nicht_angelegt() {
    use lumen_export::{DirMode, ExportError, write_new_in};
    let d = tmp_dir("fehlt");
    let ziel = d.join("usb/Bilder");
    let r = write_new_in(&ziel, "x", "jpg", b"a", DirMode::MustExist);
    assert_eq!(r, Err(ExportError::TargetMissing(ziel.clone())));
    assert!(!d.join("usb").exists());
    // Vorhanden: normal geschrieben.
    fs::create_dir_all(&ziel).unwrap();
    let p = write_new_in(&ziel, "x", "jpg", b"a", DirMode::MustExist).unwrap();
    assert_eq!(p, ziel.join("x.jpg"));
    fs::remove_dir_all(&d).unwrap();
}

/// N8 Review Minor 6: liegengebliebene eigene Temp-Dateien (Absturz) raeumt
/// der naechste Export in denselben Ordner, wenn sie aelter als eine Stunde
/// sind; fremde Dateien und frische Temp-Dateien bleiben.
#[test]
fn alte_eigene_temp_dateien_aufgeraeumt() {
    use std::time::{Duration, SystemTime};
    let d = tmp_dir("alttemp");
    let alt = d.join(".DSC_0001.1a2b3c.lumen-tmp");
    let frisch = d.join(".DSC_0002.4d5e6f.lumen-tmp");
    let fremd_import = d.join(".lumen-tmp-0123456789abcdef-z.jpg");
    let fremd = d.join(".notiz.lumen-tmp.txt");
    for p in [&alt, &frisch, &fremd_import, &fremd] {
        fs::write(p, b"x").unwrap();
    }
    let vor_2h = SystemTime::now() - Duration::from_secs(2 * 3600);
    for p in [&alt, &fremd_import, &fremd] {
        fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(vor_2h)
            .unwrap();
    }
    write_new(&d, "y", "jpg", b"a").unwrap();
    assert!(!alt.exists(), "alte eigene Temp-Datei bleibt");
    assert!(frisch.exists());
    assert!(fremd_import.exists());
    assert!(fremd.exists());
    fs::remove_dir_all(&d).unwrap();
}

/// EB-2: „Neben dem Original“ legt nur `Export/` an; fehlt schon der Ordner
/// des Originals (ausgehaengtes Laufwerk), entsteht nichts.
#[test]
fn neben_original_ohne_ordner_des_originals_ist_offline() {
    use lumen_export::{DirMode, ExportError, write_new_in};
    let d = tmp_dir("ohne-original");
    let r = write_new_in(&d.join("weg/sub/Export"), "x", "jpg", b"a", DirMode::Create);
    assert_eq!(r, Err(ExportError::Offline));
    assert!(!d.join("weg").exists());
    // Ordner des Originals da: `Export/` wird angelegt.
    fs::create_dir_all(d.join("weg/sub")).unwrap();
    let p = write_new_in(&d.join("weg/sub/Export"), "x", "jpg", b"a", DirMode::Create).unwrap();
    assert_eq!(p, d.join("weg/sub/Export/x.jpg"));
    // Vorhandenes `Export/` ist kein Fehler.
    write_new_in(&d.join("weg/sub/Export"), "x", "jpg", b"b", DirMode::Create).unwrap();
    fs::remove_dir_all(&d).unwrap();
}

/// EB-4: der Temp-Name haengt nicht am Stamm; ein langer Stamm, dessen
/// Endname passt, wird geschrieben. Unter Windows liegt der Gesamtpfad
/// dabei ueber `MAX_PATH` (260).
#[test]
fn langer_stamm_wird_geschrieben() {
    let d = tmp_dir("langer-stamm");
    let stamm = "a".repeat(240);
    let p = write_new(&d, &stamm, "jpg", b"x").unwrap();
    assert_eq!(p, d.join(format!("{stamm}.jpg")));
    assert_eq!(fs::read(&p).unwrap(), b"x");
    no_temp_left(&d);
    fs::remove_dir_all(&d).unwrap();
}

/// EB-4: Endname zu lang fuer das Dateisystem: eigener Fehler, keine
/// Temp-Datei bleibt. Auch unter Windows (NTFS: 255 UTF-16-Einheiten je
/// Name), dort mit langem Gesamtpfad nie `Io(NotFound)`.
#[test]
fn zu_langer_name_eigener_fehler() {
    let d = tmp_dir("zu-lang");
    let r = write_new(&d, &"a".repeat(300), "jpg", b"x");
    assert!(matches!(r, Err(ExportError::BadName(_))), "{r:?}");
    no_temp_left(&d);
    fs::remove_dir_all(&d).unwrap();
}

/// EB-11: echtes volles Dateisystem (`LUMEN_TEST_FULL_FS`, siehe
/// `scripts/n6-loopfs.sh`, 64 MiB): `DiskFull`, keine Temp-Datei, keine
/// Zieldatei. Mit `LUMEN_REQUIRE_FULL_FS=1` (setzt
/// `scripts/n6-card-tests.sh`) ist SKIP ein Fehler (Review r2
/// EXPORTBENCH-5).
#[test]
fn platte_voll_temp_weg() {
    use lumen_export::ExportError;
    let Some(voll) = std::env::var_os("LUMEN_TEST_FULL_FS") else {
        assert!(
            std::env::var_os("LUMEN_REQUIRE_FULL_FS").is_none_or(|v| v != "1"),
            "LUMEN_REQUIRE_FULL_FS=1, aber LUMEN_TEST_FULL_FS fehlt"
        );
        println!("SKIP platte_voll_temp_weg (LUMEN_TEST_FULL_FS nicht gesetzt)");
        return;
    };
    let d = Path::new(&voll).join(format!("export-voll-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    let r = write_new(&d, "x", "tif", &vec![0u8; 80 << 20]);
    assert_eq!(r, Err(ExportError::DiskFull));
    no_temp_left(&d);
    assert!(!d.join("x.tif").exists());
    fs::remove_dir_all(&d).unwrap();
}

/// CATALOGA-2: `rename_noreplace` ist oeffentlich (Kamera-Import) und
/// ersetzt nie ein vorhandenes Ziel, auch keinen Ordner.
#[test]
fn rename_noreplace_oeffentlich_ersetzt_nie() {
    let d = tmp_dir("rn-pub");
    fs::write(d.join("t"), b"neu").unwrap();
    fs::write(d.join("x.jpg"), b"alt").unwrap();
    assert!(!lumen_export::rename_noreplace(&d.join("t"), &d.join("x.jpg")).unwrap());
    assert_eq!(fs::read(d.join("x.jpg")).unwrap(), b"alt");
    assert_eq!(fs::read(d.join("t")).unwrap(), b"neu");
    #[cfg(unix)]
    {
        fs::create_dir(d.join("ordner.jpg")).unwrap();
        assert!(!lumen_export::rename_noreplace(&d.join("t"), &d.join("ordner.jpg")).unwrap());
        assert!(d.join("ordner.jpg").is_dir());
    }
    assert!(lumen_export::rename_noreplace(&d.join("t"), &d.join("x-2.jpg")).unwrap());
    assert_eq!(fs::read(d.join("x-2.jpg")).unwrap(), b"neu");
    assert!(!d.join("t").exists());
    fs::remove_dir_all(&d).unwrap();
}
