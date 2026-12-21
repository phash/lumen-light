//! `.desktop`-Vorlage und MIME-Liste (N10 Task 8): Pflichtzeilen stehen drin,
//! und jede Endung aus `SUPPORTED_EXT` hat einen MIME-Typ.

mod common;

#[cfg(unix)]
use std::collections::BTreeSet;
#[cfg(unix)]
use std::process::Command;

use common::repo_root;
#[cfg(unix)]
use lumen_core::formats::SUPPORTED_EXT;

fn vorlage() -> String {
    let p = repo_root().join("desktop/packaging/linux/lumen.desktop.in");
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn pflichtzeilen_stehen_in_der_vorlage() {
    let text = vorlage();
    let zeilen: Vec<&str> = text.lines().collect();
    for soll in [
        "[Desktop Entry]",
        "Type=Application",
        "Name=Lumen",
        "GenericName=RAW-Entwickler",
        "Comment=Fotos entwickeln und verwalten",
        "Exec=lumen %f",
        "Icon=lumen",
        "Categories=Graphics;Photography;",
        "StartupWMClass=lumen",
        "MimeType=@MIMETYPES@",
    ] {
        assert!(zeilen.contains(&soll), "Zeile fehlt: {soll}");
    }
}

/// Braucht `bash` (Skript `release-common.sh`); die Windows-VM hat keins.
#[cfg(not(unix))]
#[test]
fn jede_endung_hat_einen_mime_typ() {
    eprintln!("SKIP jede_endung_hat_einen_mime_typ (Windows)");
}

#[cfg(unix)]
#[test]
fn jede_endung_hat_einen_mime_typ() {
    let skript = repo_root().join("desktop/scripts/release-common.sh");
    let out = Command::new("bash")
        .arg(&skript)
        .arg("mime-types")
        .output()
        .expect("bash startet");
    assert!(
        out.status.success(),
        "mime-types: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).expect("utf8");
    let zeile = text.trim();
    assert!(zeile.starts_with("MimeType="), "Zeile: {zeile}");
    assert!(zeile.ends_with(';'), "Zeile endet ohne ;: {zeile}");
    let typen: Vec<&str> = zeile["MimeType=".len()..]
        .trim_end_matches(';')
        .split(';')
        .collect();
    let eindeutig: BTreeSet<&str> = typen.iter().copied().collect();
    assert_eq!(typen.len(), eindeutig.len(), "Dubletten: {typen:?}");

    // Tabelle aus dem Skript: Endung -> MIME, per Subkommando.
    let out = Command::new("bash")
        .arg(&skript)
        .arg("mime-table")
        .output()
        .expect("bash startet");
    assert!(out.status.success());
    let tabelle = String::from_utf8(out.stdout).expect("utf8");
    for ext in SUPPORTED_EXT {
        let mime = tabelle
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{ext} ")))
            .unwrap_or_else(|| panic!("kein MIME-Typ fuer Endung {ext}"));
        assert!(eindeutig.contains(mime), "{mime} fehlt in MimeType");
    }
}
