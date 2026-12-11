//! Atomar schreiben (Spec „Atomar schreiben“) und Aufraeumen alter
//! Temp-Dateien.

mod common;

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use common::{TempDir, inventory};
use lumen_sidecar::{cleanup_temp, is_readonly_error, write_atomic};

fn temp_dateien(dir: &std::path::Path) -> Vec<String> {
    inventory(dir)
        .keys()
        .map(|k| k.to_string_lossy().into_owned())
        .filter(|k| k.ends_with(".tmp"))
        .collect()
}

#[test]
fn abbruch_vor_rename_laesst_alte_datei_heil() {
    let dir = TempDir::new("atomic-abbruch");
    let ziel = dir.join("a.NEF.lumen");
    std::fs::write(&ziel, b"alt").unwrap();
    let err = write_atomic(&ziel, b"neu", |_| Err(std::io::Error::other("halt"))).unwrap_err();
    assert_eq!(err.to_string(), "halt");
    assert_eq!(std::fs::read(&ziel).unwrap(), b"alt");
    assert!(temp_dateien(dir.path()).is_empty());

    // Ohne Abbruch: neuer Inhalt, keine Temp-Datei.
    write_atomic(&ziel, b"neu", |_| Ok(())).unwrap();
    assert_eq!(std::fs::read(&ziel).unwrap(), b"neu");
    assert!(temp_dateien(dir.path()).is_empty());
}

#[test]
fn temp_im_selben_ordner() {
    let dir = TempDir::new("atomic-ordner");
    let ziel = dir.join("a.lumen");
    let mut gesehen: Option<PathBuf> = None;
    write_atomic(&ziel, b"inhalt", |tmp| {
        assert_eq!(std::fs::read(tmp).unwrap(), b"inhalt");
        gesehen = Some(tmp.to_path_buf());
        Ok(())
    })
    .unwrap();
    let tmp = gesehen.unwrap();
    assert_eq!(tmp.parent(), ziel.parent());
    let name = tmp.file_name().unwrap().to_string_lossy().into_owned();
    let pid = std::process::id().to_string();
    assert!(name.starts_with(&format!(".a.lumen.{pid}.")), "{name}");
    assert!(name.ends_with(".tmp"), "{name}");
    assert!(!tmp.exists());
}

#[test]
fn alte_temp_dateien_geloescht() {
    let dir = TempDir::new("atomic-aufraeumen");
    let jetzt = SystemTime::now();
    let setze = |name: &str, alter_min: u64| {
        let p = dir.join(name);
        let f = std::fs::File::create(&p).unwrap();
        f.set_modified(jetzt - Duration::from_secs(alter_min * 60))
            .unwrap();
        p
    };
    let alt = setze(".a.lumen.1.2.tmp", 11);
    let jung = setze(".b.lumen.1.3.tmp", 9);
    let fremd_tmp = setze("x.tmp", 60);
    let fremd_lumen = setze("a.lumen", 60);
    let ohne_zahlen = setze(".c.lumen.x.y.tmp", 60);
    assert_eq!(cleanup_temp(dir.path(), jetzt), 1);
    assert!(!alt.exists());
    for p in [jung, fremd_tmp, fremd_lumen, ohne_zahlen] {
        assert!(p.exists(), "{p:?}");
    }
}

/// N6 Task 19 (A62): auch XMP-Temp-Dateien (`.<name>.xmp.<pid>.<n>.tmp`)
/// werden geraeumt; andere Endungen bleiben.
#[test]
fn alte_xmp_temp_dateien_geloescht() {
    let dir = TempDir::new("atomic-xmp-aufraeumen");
    let jetzt = SystemTime::now();
    let setze = |name: &str, alter_min: u64| {
        let p = dir.join(name);
        let f = std::fs::File::create(&p).unwrap();
        f.set_modified(jetzt - Duration::from_secs(alter_min * 60))
            .unwrap();
        p
    };
    let alt = setze(".DSC_0001.xmp.12.3.tmp", 11);
    let jung = setze(".DSC_0002.xmp.12.4.tmp", 9);
    let nur_xmp = setze(".xmp.12.5.tmp", 60);
    let fremd = setze(".DSC_0003.jpg.12.6.tmp", 60);
    let echte_xmp = setze("DSC_0001.xmp", 60);
    assert_eq!(cleanup_temp(dir.path(), jetzt), 1);
    assert!(!alt.exists());
    for p in [jung, nur_xmp, fremd, echte_xmp] {
        assert!(p.exists(), "{p:?}");
    }
    // Der Temp-Name von write_atomic fuer eine XMP-Datei passt zum Muster.
    let ziel = dir.join("DSC_0004.xmp");
    let mut temp = None;
    write_atomic(&ziel, b"x", |t| {
        temp = Some(t.to_path_buf());
        Ok(())
    })
    .unwrap();
    let name = temp
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(name.starts_with(".DSC_0004.xmp."), "{name}");
}

#[test]
fn schreibschutz_fehler_erkannt() {
    use std::io::{Error, ErrorKind};
    assert!(is_readonly_error(&Error::from(ErrorKind::PermissionDenied)));
    assert!(is_readonly_error(&Error::from(
        ErrorKind::ReadOnlyFilesystem
    )));
    assert!(!is_readonly_error(&Error::from(ErrorKind::StorageFull)));
    assert!(!is_readonly_error(&Error::from(ErrorKind::NotFound)));
    #[cfg(windows)]
    {
        assert!(is_readonly_error(&Error::from_raw_os_error(5)));
        assert!(is_readonly_error(&Error::from_raw_os_error(19)));
    }
}
