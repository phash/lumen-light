//! Fixture-Pfade zur Laufzeit (Plan N2, Task 14): `LUMEN_REPO_ROOT` gewinnt
//! vor dem Compile-Zeit-Pfad, damit Testbinaries auf einem anderen Rechner
//! (Windows-VM, CachyTop) ihre Beilagen finden.

mod common;

use std::path::PathBuf;

#[test]
fn repo_root_bevorzugt_umgebung() {
    let root = common::repo_root();
    match std::env::var_os("LUMEN_REPO_ROOT") {
        Some(p) => assert_eq!(root, PathBuf::from(p)),
        None => assert!(
            root.join("desktop/crates/lumen-core/Cargo.toml").is_file(),
            "{} ist keine Repo-Wurzel",
            root.display()
        ),
    }
}

#[test]
fn fixture_pfad_unter_repo_root() {
    let p = common::fixture_path("js.json");
    assert_eq!(
        p,
        common::repo_root().join("desktop/crates/lumen-core/tests/fixtures/js.json")
    );
    assert!(p.is_file(), "{} fehlt", p.display());
}
