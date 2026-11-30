//! Kommandozeile (Spec „Öffnen“, „Kommandozeile“).

use std::ffi::OsString;
use std::path::PathBuf;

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
