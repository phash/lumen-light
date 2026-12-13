//! Name und Ort der Begleitdatei (Spec „Name und Ort“), Suche beim Oeffnen
//! (Ruling 10) und Bildbezug (`ImageRef::for_photo`).

mod common;

use std::path::{Path, PathBuf};

use common::{TempDir, beispiel_fingerabdruck, datei, inventory};
use lumen_sidecar::{
    ImageRef, Loaded, Location, SidecarFile, SidecarStore, beside_path, fallback_name,
    fallback_path, load, to_bytes,
};

fn kanonisch(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap()
}

fn kanonisch_str(p: &Path) -> String {
    kanonisch(p).to_string_lossy().into_owned()
}

/// Foto (Inhalt egal) in `dir` anlegen.
fn foto(dir: &TempDir, name: impl AsRef<Path>) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, b"kein echtes RAW").unwrap();
    p
}

/// Ausweichdatei direkt in den Ausweichordner legen (ohne Store).
fn ausweich_schreiben(data: &Path, photo: &Path, f: &SidecarFile) -> PathBuf {
    let p = fallback_path(&kanonisch(photo), data);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, to_bytes(f)).unwrap();
    p
}

fn exposure(l: &Loaded) -> (Location, f64) {
    match l {
        Loaded::Ok { file, at, .. } => (*at, file.edit_state.adjustments.exposure),
        other => panic!("erwartet Ok, bekommen {other:?}"),
    }
}

#[test]
fn name_neben_foto() {
    assert_eq!(
        beside_path(Path::new("/x/DSC_0001.NEF")),
        PathBuf::from("/x/DSC_0001.NEF.lumen")
    );
    assert_eq!(
        beside_path(Path::new("/x/img_0042.jpg")),
        PathBuf::from("/x/img_0042.jpg.lumen")
    );
}

#[test]
fn ausweichname_32_hex() {
    let a = fallback_name(Path::new("/x/DSC_0001.NEF"));
    let b = fallback_name(Path::new("/x/DSC_0002.NEF"));
    for n in [&a, &b] {
        let hex = n.strip_suffix(".lumen").expect("Endung .lumen");
        assert_eq!(hex.len(), 32, "{n}");
        assert!(
            hex.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')),
            "{n}"
        );
    }
    assert_ne!(a, b);
    assert_eq!(a, fallback_name(Path::new("/x/DSC_0001.NEF")));
    #[cfg(unix)]
    {
        use sha2::Digest;
        let d = sha2::Sha256::digest(b"/x/DSC_0001.NEF");
        let erwartet: String = d.iter().take(16).map(|b| format!("{b:02x}")).collect();
        assert_eq!(a, format!("{erwartet}.lumen"));
    }
    assert_eq!(
        fallback_path(Path::new("/x/DSC_0001.NEF"), Path::new("/d")),
        Path::new("/d").join("sidecars").join(&a)
    );
}

#[test]
fn gleicher_zeitstempel_neben_gewinnt() {
    let dir = TempDir::new("loc-gleich");
    let data = dir.join("data");
    let photo = foto(&dir, "DSC_0001.NEF");
    let t = "2026-11-30T14:03:12.345Z";
    std::fs::write(beside_path(&photo), to_bytes(&datei(t, 0.1, None))).unwrap();
    ausweich_schreiben(&data, &photo, &datei(t, 0.2, Some(kanonisch_str(&photo))));
    assert_eq!(
        exposure(&load(&photo, Some(&data))),
        (Location::Beside, 0.1)
    );
}

#[test]
fn neuere_ausweichdatei_gewinnt() {
    let dir = TempDir::new("loc-neuer");
    let data = dir.join("data");
    let photo = foto(&dir, "DSC_0001.NEF");
    std::fs::write(
        beside_path(&photo),
        to_bytes(&datei("2026-11-30T14:03:12.345Z", 0.1, None)),
    )
    .unwrap();
    ausweich_schreiben(
        &data,
        &photo,
        &datei("2026-11-30T14:03:12.346Z", 0.2, Some(kanonisch_str(&photo))),
    );
    assert_eq!(
        exposure(&load(&photo, Some(&data))),
        (Location::Fallback, 0.2)
    );
    // Ohne Datenordner zaehlt nur die Datei daneben.
    assert_eq!(exposure(&load(&photo, None)), (Location::Beside, 0.1));
}

#[test]
fn fremde_ausweichdatei_ignoriert() {
    let dir = TempDir::new("loc-fremd");
    let data = dir.join("data");
    let photo = foto(&dir, "DSC_0001.NEF");
    let anderes = foto(&dir, "DSC_0002.NEF");
    let p = ausweich_schreiben(
        &data,
        &photo,
        &datei(
            "2026-11-30T14:03:12.345Z",
            0.2,
            Some(kanonisch_str(&anderes)),
        ),
    );
    assert!(matches!(load(&photo, Some(&data)), Loaded::Missing));
    // Auch ohne Pfad in der Datei: nie unserem Foto zugeordnet.
    let vorher = std::fs::read(&p).unwrap();
    std::fs::write(&p, to_bytes(&datei("2026-11-30T14:03:12.345Z", 0.2, None))).unwrap();
    assert!(matches!(load(&photo, Some(&data)), Loaded::Missing));
    std::fs::write(&p, &vorher).unwrap();

    // Schreiben neben das Foto loescht die fremde Ausweichdatei nicht.
    let mut store = SidecarStore::new(Some(data.clone()));
    let f = datei("2026-11-30T15:00:00.000Z", 0.3, None);
    let w = store.write(&photo, &f, None).unwrap();
    assert_eq!(w.at, Location::Beside);
    assert_eq!(std::fs::read(&p).unwrap(), vorher);
}

fn rundreise(dir: &TempDir, name: &std::ffi::OsStr, erwarteter_name: &str) {
    let data = dir.join("data");
    let photo = foto(dir, name);
    let img = ImageRef::for_photo(&photo, 15, beispiel_fingerabdruck(), None);
    assert_eq!(img.file_name, erwarteter_name);
    let mut f = datei("2026-11-30T14:03:12.345Z", 0.4, None);
    f.image = img;

    let mut store = SidecarStore::new(Some(data.clone()));
    let w = store.write(&photo, &f, None).unwrap();
    assert_eq!(w.at, Location::Beside);
    let mut neben = name.to_os_string();
    neben.push(".lumen");
    assert!(dir.join(&neben).is_file());
    match load(&photo, Some(&data)) {
        Loaded::Ok { file, at, disk } => {
            assert_eq!(at, Location::Beside);
            assert_eq!(file.image.file_name, erwarteter_name);
            assert_eq!(file.image.path, None);
            assert_eq!(Some(disk), store.disk_state(&photo));
        }
        other => panic!("{other:?}"),
    }

    // Ueber den Ausweichordner: Datei daneben weg, Ausweichdatei mit Pfad.
    std::fs::remove_file(dir.join(&neben)).unwrap();
    let mut g = f.clone();
    g.image.path = Some(kanonisch_str(&photo));
    ausweich_schreiben(&data, &photo, &g);
    match load(&photo, Some(&data)) {
        Loaded::Ok { file, at, .. } => {
            assert_eq!(at, Location::Fallback);
            assert_eq!(file.image.file_name, erwarteter_name);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn sonderzeichen_im_namen_rundreise() {
    let dir = TempDir::new("loc-umlaut");
    rundreise(&dir, std::ffi::OsStr::new("Ärger 01.NEF"), "Ärger 01.NEF");
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let dir = TempDir::new("loc-nicht-utf8");
        rundreise(
            &dir,
            std::ffi::OsStr::from_bytes(b"IMG_\xff.jpg"),
            "IMG_\u{fffd}.jpg",
        );
    }
}

#[test]
fn bildbezug_aus_pfad() {
    let fp = beispiel_fingerabdruck();
    let r = ImageRef::for_photo(Path::new("/x/Ärger 01.NEF"), 12, fp, None);
    assert_eq!(r.file_name, "Ärger 01.NEF");
    assert_eq!(r.path, None);
    assert_eq!(r.size, 12);
    assert_eq!(r.fingerprint, fp);
    let r = ImageRef::for_photo(
        Path::new("/x/Ärger 01.NEF"),
        12,
        fp,
        Some("/y/../x/Ärger 01.NEF".to_owned()),
    );
    assert_eq!(r.path.as_deref(), Some("/y/../x/Ärger 01.NEF"));
}

#[test]
fn nie_xmp() {
    let dir = TempDir::new("loc-xmp");
    let data = dir.join("data");
    let photo = foto(&dir, "DSC_0001.NEF");
    std::fs::write(dir.join("DSC_0001.xmp"), b"lightroom").unwrap();
    std::fs::write(dir.join("DSC_0001.NEF.xmp"), b"darktable").unwrap();
    let vorher = inventory(dir.path());

    assert!(matches!(load(&photo, Some(&data)), Loaded::Missing));
    let mut store = SidecarStore::new(Some(data.clone()));
    store
        .write(&photo, &datei("2026-11-30T14:03:12.345Z", 0.1, None), None)
        .unwrap();
    assert!(matches!(load(&photo, Some(&data)), Loaded::Ok { .. }));

    let nachher = inventory(dir.path());
    for (k, v) in &vorher {
        assert_eq!(nachher.get(k), Some(v), "{k:?} veraendert");
    }
    let neu: Vec<_> = nachher
        .keys()
        .filter(|k| !vorher.contains_key(*k))
        .collect();
    assert_eq!(neu, [std::ffi::OsStr::new("DSC_0001.NEF.lumen")]);
}

/// CATB-10: ein nicht lesbares `savedAt` daneben verliert nicht gegen eine
/// alte Ausweichdatei; nicht vergleichbar gilt wie Gleichstand (daneben).
#[test]
fn ungueltiges_savedat_daneben_gewinnt() {
    let dir = TempDir::new("loc-ungueltig");
    let data = dir.join("data");
    let photo = foto(&dir, "DSC_0001.NEF");
    std::fs::write(
        beside_path(&photo),
        to_bytes(&datei("2026-12-12 10:00", 0.1, None)),
    )
    .unwrap();
    ausweich_schreiben(
        &data,
        &photo,
        &datei("2026-07-01T08:00:00.000Z", 0.2, Some(kanonisch_str(&photo))),
    );
    assert_eq!(
        exposure(&load(&photo, Some(&data))),
        (Location::Beside, 0.1)
    );
}
