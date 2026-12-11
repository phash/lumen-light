#[cfg(unix)]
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
