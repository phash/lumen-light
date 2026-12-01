//! Daten- und Konfigordner ohne `dirs` (Spec „Daten- und Konfigordner“).
//! Die XDG-Tests sind Unix-only: XDG gilt nur unter Linux (`platform_dir`
//! unter Windows ruft `xdg_dir` nie), und `/x/data` ist dort nicht absolut.
//! Die XDG-Regeln laufen als reine Funktion; die Umlenkung per
//! `LUMEN_DATA_DIR`/`LUMEN_CONFIG_DIR` prueft ein Kindprozess, damit die
//! Prozess-Umgebung des Testlaufs unangetastet bleibt.

#[cfg(unix)]
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Command;

#[cfg(unix)]
use lumen_sidecar::app_dirs::xdg_dir;
use lumen_sidecar::app_dirs::{config_dir, data_dir};

const KIND_VAR: &str = "LUMEN_APP_DIRS_KIND";

#[cfg(unix)]
#[test]
fn xdg_gesetzt_absolut() {
    assert_eq!(
        xdg_dir(
            Some(OsStr::new("/x/data")),
            Some(OsStr::new("/h")),
            ".local/share"
        ),
        Some(PathBuf::from("/x/data/lumen"))
    );
}

#[cfg(unix)]
#[test]
fn xdg_leer_faellt_auf_home() {
    assert_eq!(
        xdg_dir(Some(OsStr::new("")), Some(OsStr::new("/h")), ".local/share"),
        Some(PathBuf::from("/h/.local/share/lumen"))
    );
    assert_eq!(
        xdg_dir(None, Some(OsStr::new("/h")), ".config"),
        Some(PathBuf::from("/h/.config/lumen"))
    );
}

#[cfg(unix)]
#[test]
fn xdg_relativ_faellt_auf_home() {
    assert_eq!(
        xdg_dir(
            Some(OsStr::new("rel/x")),
            Some(OsStr::new("/h")),
            ".local/share"
        ),
        Some(PathBuf::from("/h/.local/share/lumen"))
    );
}

#[cfg(unix)]
#[test]
fn ohne_home_kein_ordner() {
    assert_eq!(xdg_dir(None, None, ".local/share"), None);
    assert_eq!(xdg_dir(Some(OsStr::new("rel")), None, ".config"), None);
    assert_eq!(
        xdg_dir(None, Some(OsStr::new("")), ".config"),
        None,
        "leeres HOME zaehlt wie fehlendes"
    );
}

/// Laeuft nur als Kindprozess von `lumen_data_dir_ersetzt_alles`.
#[test]
fn kind_druckt_ordner() {
    if std::env::var_os(KIND_VAR).is_none() {
        return;
    }
    println!("DATA_DIR={:?}", data_dir());
    println!("CONFIG_DIR={:?}", config_dir());
}

fn kind_ausgabe(envs: &[(&str, &str)]) -> String {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "kind_druckt_ordner",
        "--nocapture",
        "--test-threads=1",
    ])
    .env(KIND_VAR, "1");
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "Kindprozess scheiterte: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn lumen_data_dir_ersetzt_alles() {
    let out = kind_ausgabe(&[
        ("LUMEN_DATA_DIR", "/tmp/x"),
        ("LUMEN_CONFIG_DIR", "/tmp/y"),
        ("XDG_DATA_HOME", "/nie/data"),
        ("XDG_CONFIG_HOME", "/nie/config"),
    ]);
    let data = format!("DATA_DIR={:?}", Some(PathBuf::from("/tmp/x")));
    let config = format!("CONFIG_DIR={:?}", Some(PathBuf::from("/tmp/y")));
    assert!(out.contains(&data), "{out}");
    assert!(out.contains(&config), "{out}");
}

#[cfg(unix)]
#[test]
fn ohne_umlenkung_gilt_xdg() {
    let out = kind_ausgabe(&[
        ("LUMEN_DATA_DIR", ""),
        ("LUMEN_CONFIG_DIR", ""),
        ("XDG_DATA_HOME", "/x/data"),
        ("XDG_CONFIG_HOME", "/x/config"),
    ]);
    let data = format!("DATA_DIR={:?}", Some(PathBuf::from("/x/data/lumen")));
    let config = format!("CONFIG_DIR={:?}", Some(PathBuf::from("/x/config/lumen")));
    assert!(out.contains(&data), "{out}");
    assert!(out.contains(&config), "{out}");
}
