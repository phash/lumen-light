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
use lumen_sidecar::app_dirs::{cache_dir, config_dir, data_dir, platform_cache_dir};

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
    println!("CACHE_DIR={:?}", cache_dir());
    println!("PLATFORM_CACHE_DIR={:?}", platform_cache_dir());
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

/// N6 A5: `LUMEN_CACHE_DIR` ersetzt alles; sonst Linux
/// `$XDG_CACHE_HOME/lumen` bzw. `~/.cache/lumen`, Windows
/// `%LOCALAPPDATA%\Lumen\cache`.
#[test]
fn cache_dir_env_und_xdg() {
    let out = kind_ausgabe(&[
        ("LUMEN_CACHE_DIR", "/tmp/z"),
        ("XDG_CACHE_HOME", "/nie/cache"),
    ]);
    let cache = format!("CACHE_DIR={:?}", Some(PathBuf::from("/tmp/z")));
    assert!(out.contains(&cache), "{out}");

    #[cfg(unix)]
    {
        assert_eq!(
            xdg_dir(
                Some(OsStr::new("/x/cache")),
                Some(OsStr::new("/h")),
                ".cache"
            ),
            Some(PathBuf::from("/x/cache/lumen"))
        );
        assert_eq!(
            xdg_dir(None, Some(OsStr::new("/h")), ".cache"),
            Some(PathBuf::from("/h/.cache/lumen"))
        );
        let out = kind_ausgabe(&[
            ("LUMEN_CACHE_DIR", ""),
            ("XDG_CACHE_HOME", "/x/cache"),
            ("HOME", "/h"),
        ]);
        let cache = format!("CACHE_DIR={:?}", Some(PathBuf::from("/x/cache/lumen")));
        assert!(out.contains(&cache), "{out}");
        let out = kind_ausgabe(&[
            ("LUMEN_CACHE_DIR", "/tmp/z"),
            ("XDG_CACHE_HOME", ""),
            ("HOME", "/h"),
        ]);
        let platform = format!(
            "PLATFORM_CACHE_DIR={:?}",
            Some(PathBuf::from("/h/.cache/lumen"))
        );
        assert!(out.contains(&platform), "Plattform ohne Umlenkung: {out}");
    }

    #[cfg(windows)]
    {
        let p = platform_cache_dir().expect("LocalAppData");
        assert!(p.ends_with("Lumen\\cache"), "{p:?}");
        let data = lumen_sidecar::app_dirs::platform_data_dir().unwrap();
        assert_eq!(p, data.join("cache"));
    }
}

// N11: Wurzeln aus `[storage] dir`, Env-Vorrang je Wurzel (Spec „Lumen-Ordner“).

use lumen_sidecar::app_dirs::{CACHE_SUBDIR, RootSource, resolve_roots};

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

#[test]
fn einstellung_setzt_beide_wurzeln() {
    let setting = p("/d/L");
    let r = resolve_roots(
        None,
        None,
        Some(&setting),
        Some(p("/plat/data")),
        Some(p("/plat/cache")),
    )
    .expect("Wurzeln");
    assert_eq!(r.data_dir, p("/d/L"));
    assert_eq!(r.cache_dir, p("/d/L").join(CACHE_SUBDIR));
    assert_eq!(r.cache_dir, p("/d/L").join("cache"));
    assert_eq!(r.data_source, RootSource::Setting);
    assert_eq!(r.cache_source, RootSource::Setting);
    assert!(!r.any_env());
}

#[test]
fn env_gewinnt_je_wurzel() {
    let setting = p("/d/L");
    let r = resolve_roots(
        Some(p("/env/data")),
        None,
        Some(&setting),
        Some(p("/plat/data")),
        Some(p("/plat/cache")),
    )
    .expect("Wurzeln");
    assert_eq!(r.data_dir, p("/env/data"));
    assert_eq!(r.data_source, RootSource::Env);
    assert_eq!(r.cache_dir, p("/d/L").join("cache"));
    assert_eq!(r.cache_source, RootSource::Setting);
    assert!(r.any_env());

    // Spiegelfall: nur die Cache-Wurzel aus der Umgebung.
    let r = resolve_roots(
        None,
        Some(p("/env/cache")),
        Some(&setting),
        Some(p("/plat/data")),
        Some(p("/plat/cache")),
    )
    .expect("Wurzeln");
    assert_eq!(r.data_dir, p("/d/L"));
    assert_eq!(r.data_source, RootSource::Setting);
    assert_eq!(r.cache_dir, p("/env/cache"));
    assert_eq!(r.cache_source, RootSource::Env);
    assert!(r.any_env());
}

#[test]
fn ohne_einstellung_plattform() {
    let r = resolve_roots(
        None,
        None,
        None,
        Some(p("/plat/data")),
        Some(p("/plat/cache")),
    )
    .expect("Wurzeln");
    assert_eq!(r.data_dir, p("/plat/data"));
    assert_eq!(r.cache_dir, p("/plat/cache"));
    assert_eq!(r.data_source, RootSource::Platform);
    assert_eq!(r.cache_source, RootSource::Platform);
    assert!(!r.any_env());
}

#[test]
fn ohne_plattform_none() {
    assert!(resolve_roots(None, None, None, None, None).is_none());
    // Fehlt nur eine Plattform-Wurzel, gibt es ebenfalls keine Wurzeln.
    assert!(resolve_roots(None, None, None, Some(p("/plat/data")), None).is_none());
    assert!(resolve_roots(None, None, None, None, Some(p("/plat/cache"))).is_none());
}
