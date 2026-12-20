//! Vertragstest `releases.json`: dieselben Vektoren wie `frontend/tests/releases-fixtures.test.ts`
//! (`schemas/fixtures/releases/`, README dort). Aenderungen nur gemeinsam auf beiden Seiten.

use std::path::PathBuf;

use lumen_net::{Platform, RELEASES_LIMIT, is_newer, parse_releases};
use semver::Version;

const MIN_VALID: usize = 4;
const MIN_INVALID: usize = 12;

fn repo_root() -> PathBuf {
    match std::env::var_os("LUMEN_REPO_ROOT") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
    }
}

fn vektoren(dir: &str) -> Vec<(String, Vec<u8>)> {
    let pfad = repo_root().join("schemas/fixtures/releases").join(dir);
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(&pfad)
        .unwrap_or_else(|e| panic!("{}: {e}", pfad.display()))
        .map(|e| e.expect("Eintrag").path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let name = p.file_name().expect("Name").to_string_lossy().into_owned();
            (name, std::fs::read(&p).expect("lesen"))
        })
        .collect();
    out.sort();
    out
}

#[test]
fn gueltige_vektoren_werden_angenommen() {
    let v = vektoren("valid");
    assert!(
        v.len() >= MIN_VALID,
        "zu wenige valide Vektoren: {}",
        v.len()
    );
    for (name, bytes) in v {
        assert!(parse_releases(&bytes).is_some(), "valid/{name} abgelehnt");
    }
}

#[test]
fn ungueltige_vektoren_werden_abgelehnt() {
    let v = vektoren("invalid");
    assert!(
        v.len() >= MIN_INVALID,
        "zu wenige invalide Vektoren: {}",
        v.len()
    );
    for (name, bytes) in v {
        assert!(
            parse_releases(&bytes).is_none(),
            "invalid/{name} angenommen"
        );
    }
}

#[test]
fn all_three_in_dateireihenfolge() {
    let (_, bytes) = vektoren("valid")
        .into_iter()
        .find(|(n, _)| n == "all-three.json")
        .expect("all-three.json");
    let r = parse_releases(&bytes).expect("gueltig");
    assert_eq!(r.version, Version::new(0, 1, 0));
    assert_eq!(r.date, "2026-12-18");
    let namen: Vec<&str> = r.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        namen,
        [
            "Lumen-0.1.0-x86_64.AppImage",
            "lumen_0.1.0_amd64.deb",
            "Lumen-0.1.0-setup.exe"
        ]
    );
    assert_eq!(r.files[0].platform, Platform::Linux);
    assert_eq!(r.files[2].platform, Platform::Windows);
    assert_eq!(r.files[1].kind, "deb");
}

#[test]
fn unbekannte_plattform_wird_uebersprungen() {
    let (_, bytes) = vektoren("valid")
        .into_iter()
        .find(|(n, _)| n == "unknown-platform.json")
        .expect("unknown-platform.json");
    assert_eq!(parse_releases(&bytes).expect("gueltig").files.len(), 1);
}

#[test]
fn mehr_als_das_limit_ist_ungueltig() {
    let (_, mut bytes) = vektoren("valid").remove(0);
    assert!(parse_releases(&bytes).is_some());
    bytes.resize(usize::try_from(RELEASES_LIMIT).expect("klein") + 1, b' ');
    assert!(parse_releases(&bytes).is_none());
}

fn v(s: &str) -> Version {
    Version::parse(s).expect("Version")
}

#[test]
fn is_newer_regeln() {
    assert!(is_newer(&v("0.1.1"), &v("0.1.0")));
    assert!(!is_newer(&v("0.1.0"), &v("0.1.0")));
    assert!(!is_newer(&v("0.2.0-rc.1"), &v("0.1.0")));
    assert!(is_newer(&v("0.2.0-rc.2"), &v("0.2.0-rc.1")));
    assert!(!is_newer(&v("0.1.0"), &v("0.2.0")));
}
