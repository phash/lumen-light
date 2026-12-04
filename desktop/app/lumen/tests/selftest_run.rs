//! `lumen --selftest` ohne Fenster (`LUMEN_SELFTEST_HEADLESS=1`, Ruling 18)
//! auf `Nikon_D7100.NEF` mit echter GPU, als eigener Prozess (Plan Task 18).
//! Bis N4 lief der Selbsttest nur in der Windows-VM; dieser Test faengt
//! Fehler im Ablauf schon im `make ci` (N4: die Profil-Automatik beim
//! Oeffnen einer RAW-Datei verfaelschte `golden_compare`). In der
//! Windows-VM gibt es `CARGO_BIN_EXE_lumen` (Pfad auf dem Build-Rechner)
//! nicht; dort laeuft der Selbsttest ueber `install.bat` (gezaehlter SKIP).

mod common;

#[cfg(unix)]
use std::process::Command;

#[cfg(unix)]
const STEPS: [&str; 9] = [
    "window",
    "open",
    "editable",
    "render_curve_s",
    "golden_compare",
    "sidecar_roundtrip",
    "geometry_sidecar",
    "data_dir_localappdata",
    "software_adapter",
];

#[cfg(not(unix))]
#[test]
fn selbsttest_ohne_fenster_d7100() {
    eprintln!("SKIP selbsttest_ohne_fenster_d7100 (Windows)");
}

#[cfg(unix)]
#[test]
fn selbsttest_ohne_fenster_d7100() {
    let root = common::repo_root();
    let nef = root.join("tests-fixtures/raw-samples/Nikon_D7100.NEF");
    if !nef.is_file() {
        assert!(
            !lumen_raw::testutil::require_fixtures(),
            "{} fehlt",
            nef.display()
        );
        eprintln!("SKIP selbsttest_ohne_fenster_d7100 (Korpus fehlt)");
        return;
    }
    let tmp = common::TempDir::new("selftest-run");
    let daten = tmp.join("daten");
    let out = Command::new(env!("CARGO_BIN_EXE_lumen"))
        .arg("--selftest")
        .arg(&nef)
        .current_dir(tmp.path())
        .env("LUMEN_SELFTEST_HEADLESS", "1")
        .env("LUMEN_DATA_DIR", &daten)
        .env("LUMEN_REPO_ROOT", &root)
        .output()
        .expect("lumen startet");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let text = std::fs::read_to_string(tmp.join("selftest.json"))
        .unwrap_or_else(|e| panic!("selftest.json fehlt ({e}): {stderr}"));
    let j: serde_json::Value = serde_json::from_str(&text).unwrap();
    let steps = j["steps"].as_array().unwrap();
    let namen: Vec<&str> = steps.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(namen, STEPS, "{text}");
    for s in &steps[1..] {
        assert_eq!(s["ok"], true, "{}: {}\n{stderr}", s["name"], s["detail"]);
    }
    assert_eq!(steps[0]["detail"], "nicht pruefbar", "{text}");
    let geo = steps[6]["detail"].as_str().unwrap();
    assert!(geo.contains("geo-combo-pv1.png"), "{geo}");
    assert_eq!(j["ok"], true, "{text}\n{stderr}");
    assert!(out.status.success(), "Exit {:?}\n{stderr}", out.status);
}
