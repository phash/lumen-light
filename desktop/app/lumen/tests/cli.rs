//! Kommandozeile (Spec „Öffnen“, „Kommandozeile“).

mod common;

use std::ffi::OsString;
use std::path::PathBuf;

use common::TempDir;
use lumen::{cli, strings};

fn args(v: &[&str]) -> Result<cli::Args, String> {
    cli::parse(v.iter().map(OsString::from))
}

#[test]
fn version_und_hilfe() {
    let a = args(&["--version"]).unwrap();
    assert!(a.version && !a.help && a.paths.is_empty());
    let a = args(&["--help"]).unwrap();
    assert!(a.help && !a.version);
    assert!(args(&["-h"]).unwrap().help);
    assert!(args(&["-V"]).unwrap().version);
    assert_eq!(strings::VERSION_TEXT, "lumen 0.1.0");
    for opt in ["--selftest PFAD", "--version", "--help", "lumen [PFAD]"] {
        assert!(strings::HELP_TEXT.contains(opt), "Hilfe ohne {opt}");
    }
    let leer = args(&[]).unwrap();
    assert_eq!(leer, cli::Args::default());
    let e = args(&["--gibtsnicht"]).unwrap_err();
    assert!(e.starts_with(strings::CLI_UNKNOWN_OPTION_PREFIX) && e.contains("--gibtsnicht"));
}

#[test]
fn mehrere_pfade_erster_gilt() {
    let a = args(&["a.NEF", "b.NEF", "Ordner mit Ä"]).unwrap();
    assert_eq!(a.paths.len(), 3);
    assert_eq!(a.paths[0], PathBuf::from("a.NEF"));
    let w = cli::warn_extra(&a).expect("Warnung bei mehreren Pfaden");
    assert!(w.starts_with(strings::CLI_EXTRA_PATHS_PREFIX), "{w}");
    assert!(
        w.contains("a.NEF") && w.contains("b.NEF") && w.contains("Ordner mit Ä"),
        "{w}"
    );
    let ignoriert = w.split(strings::CLI_EXTRA_PATHS_IGNORED).nth(1).unwrap();
    assert!(!ignoriert.contains("a.NEF"), "{w}");

    assert_eq!(cli::warn_extra(&args(&["a.NEF"]).unwrap()), None);
    assert_eq!(cli::warn_extra(&args(&[]).unwrap()), None);
    // Nach `--` ist alles ein Pfad.
    let a = args(&["--", "--version"]).unwrap();
    assert!(!a.version);
    assert_eq!(a.paths, vec![PathBuf::from("--version")]);
}

#[test]
fn selftest_braucht_pfad() {
    assert_eq!(
        args(&["--selftest"]).unwrap_err(),
        strings::CLI_SELFTEST_NEEDS_PATH
    );
    assert_eq!(
        args(&["--selftest", "--version"]).unwrap_err(),
        strings::CLI_SELFTEST_NEEDS_PATH
    );
    let a = args(&["--selftest", "repo/D7100.NEF"]).unwrap();
    assert_eq!(a.selftest, Some(PathBuf::from("repo/D7100.NEF")));
    assert!(a.paths.is_empty());
}

/// N6 Task 22: `--selftest-catalog ORDNER` (Katalog-Selbsttest ohne Fenster).
#[test]
fn selftest_catalog_argument() {
    assert_eq!(
        args(&["--selftest-catalog"]).unwrap_err(),
        strings::CLI_SELFTEST_CATALOG_NEEDS_PATH
    );
    assert_eq!(
        args(&["--selftest-catalog", "--version"]).unwrap_err(),
        strings::CLI_SELFTEST_CATALOG_NEEDS_PATH
    );
    let a = args(&["--selftest-catalog", "C:\\lumen-ref"]).unwrap();
    assert_eq!(a.selftest_catalog, Some(PathBuf::from("C:\\lumen-ref")));
    assert_eq!(a.selftest, None);
    assert!(a.paths.is_empty());
    // Bild-Selbsttest und Katalog-Selbsttest getrennt.
    let a = args(&["--selftest", "x.NEF"]).unwrap();
    assert_eq!(a.selftest_catalog, None);
    assert!(
        strings::HELP_TEXT.contains("--selftest-catalog ORDNER"),
        "{}",
        strings::HELP_TEXT
    );
}

/// Final-Review 2. Runde: `..` faellt weg, damit `lumen ../x.NEF` denselben
/// Pfad (Sitzung, Autosave-Schluessel) hat wie derselbe Ordner im Dialog.
#[test]
fn absolut_ohne_elternverweis() {
    let d = TempDir::new("cli-elternverweis");
    std::fs::create_dir(d.join("sub")).unwrap();
    std::fs::write(d.join("a.jpg"), b"x").unwrap();
    let p = d.join("sub").join("..").join("a.jpg");
    assert_eq!(cli::absolute(p), d.join("a.jpg"));
}

/// Fuehrt `..` hinter einem Symlink woanders hin als rein lexikalisch,
/// gilt der echte Ort (der Kernel loest `link/..` physisch auf).
#[cfg(unix)]
#[test]
fn elternverweis_hinter_symlink_bleibt_richtig() {
    let d = TempDir::new("cli-elternverweis-symlink");
    std::fs::create_dir_all(d.join("x").join("y")).unwrap();
    std::fs::write(d.join("x").join("a.jpg"), b"echt").unwrap();
    std::fs::write(d.join("a.jpg"), b"falsch").unwrap();
    std::os::unix::fs::symlink(d.join("x").join("y"), d.join("link")).unwrap();
    let p = d.join("link").join("..").join("a.jpg");
    let r = cli::absolute(p);
    assert!(
        !r.components().any(|c| c == std::path::Component::ParentDir),
        "{}",
        r.display()
    );
    assert_eq!(std::fs::read(&r).unwrap(), b"echt");
}
