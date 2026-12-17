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
const STEPS: [&str; 10] = [
    "window",
    "open",
    "editable",
    "render_curve_s",
    "golden_compare",
    "sidecar_roundtrip",
    "geometry_sidecar",
    "data_dir_localappdata",
    "software_adapter",
    "export",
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
    // N8: Web-Export der Bildkopie mit Datei-, ICC-, EXIF- und Groessenpruefung.
    let export = steps[9]["detail"].as_str().unwrap();
    assert!(
        export.contains("ICC, EXIF") && export.contains(".jpg"),
        "{export}"
    );
    assert_eq!(j["ok"], true, "{text}\n{stderr}");
    assert!(out.status.success(), "Exit {:?}\n{stderr}", out.status);
}

/// Name, Groesse und SHA-256 aller Dateien unter `dir`, nach Namen sortiert.
#[cfg(unix)]
fn bestand(dir: &std::path::Path) -> Vec<(String, u64, String)> {
    use sha2::{Digest, Sha256};
    let mut out: Vec<(String, u64, String)> = walk(dir)
        .into_iter()
        .map(|p| {
            let bytes = std::fs::read(&p).unwrap();
            let name = p.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
            let hash: String = Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            (name, bytes.len() as u64, hash)
        })
        .collect();
    out.sort();
    out
}

/// Schritte von `catalog-selftest.json` (N6 Task 22, N7 Task 16: Presets,
/// Lupe, Batch vor der Watcher-Messung) in dieser Reihenfolge.
#[cfg(unix)]
const KATALOG_STEPS: [&str; 11] = [
    "katalog_anlegen",
    "referenz_import",
    "karte_erkannt",
    "kamera_import",
    "duplikat_zweiter_lauf",
    "bewertung",
    "xmp_geschrieben",
    "presets_default",
    "lupe",
    "batch_applied",
    "watcher_start_ms",
];

/// Dateien im Referenz-Ordner bzw. auf der Karte (wie `install.bat`).
#[cfg(unix)]
const REFERENZ: [&str; 2] = ["Nikon_D7100.NEF", "Sony_A7M3.ARW"];
#[cfg(unix)]
const KARTE: [&str; 3] = [
    "Nikon_1_S2_portrait.NEF",
    "Olympus_E-M5.ORF",
    "Canon_EOS_R.CR3",
];

#[cfg(not(unix))]
#[test]
fn catalog_selftest_mit_lupe_presets_batch() {
    eprintln!("SKIP catalog_selftest_mit_lupe_presets_batch (Windows)");
}

/// `lumen --selftest-catalog` wie in der Windows-VM, nur mit
/// `LUMEN_CARD_ROOTS` statt `subst K:`: gleiche Schritte, `ok: true`,
/// erwartete Zahlen, `.xmp` neben dem Referenz-RAW und nie auf der Karte.
/// N7 Task 16 (frueher `catalog_selftest_linux`): Lupe mit Kachel-Hash,
/// 20 Default-Presets, Batch auf die ersten 2 Kamera-Kopien; der
/// Referenz-Ordner bleibt bis auf das N6-XMP unveraendert, ohne `.lumen`.
#[cfg(unix)]
#[test]
fn catalog_selftest_mit_lupe_presets_batch() {
    let root = common::repo_root();
    let korpus = root.join("tests-fixtures/raw-samples");
    let fehlt: Vec<&str> = REFERENZ
        .iter()
        .chain(KARTE.iter())
        .copied()
        .filter(|n| !korpus.join(n).is_file())
        .collect();
    if !fehlt.is_empty() {
        assert!(
            !lumen_raw::testutil::require_fixtures(),
            "Korpus-Dateien fehlen: {fehlt:?}"
        );
        eprintln!("SKIP catalog_selftest_mit_lupe_presets_batch (Korpus fehlt)");
        return;
    }
    let tmp = common::TempDir::new("selftest-catalog");
    let referenz = tmp.join("lumen-ref");
    let karte = tmp.join("lumen-card");
    let dcim = karte.join("DCIM").join("100NIKON");
    let watch = tmp.join("lumen-watch");
    std::fs::create_dir_all(&referenz).unwrap();
    std::fs::create_dir_all(&dcim).unwrap();
    for n in REFERENZ {
        std::fs::copy(korpus.join(n), referenz.join(n)).unwrap();
    }
    for n in KARTE {
        std::fs::copy(korpus.join(n), dcim.join(n)).unwrap();
    }
    // Wie selftest.ps1: 10 000 leere Dateien in 50 Unterordnern.
    for i in 0..10_000u32 {
        let d = watch.join(format!("{:02}", i / 200));
        if i % 200 == 0 {
            std::fs::create_dir_all(&d).unwrap();
        }
        std::fs::File::create(d.join(format!("IMG_{:05}.JPG", i + 1))).unwrap();
    }
    let vorher = bestand(&referenz);
    let out = Command::new(env!("CARGO_BIN_EXE_lumen"))
        .arg("--selftest-catalog")
        .arg(&referenz)
        .current_dir(tmp.path())
        .env("LUMEN_CARD_ROOTS", &karte)
        .env("LUMEN_SELFTEST_WATCH", &watch)
        .env("LUMEN_DATA_DIR", tmp.join("daten"))
        .env("LUMEN_CACHE_DIR", tmp.join("cache"))
        .env("LUMEN_CONFIG_DIR", tmp.join("config"))
        .env("LUMEN_REPO_ROOT", &root)
        .output()
        .expect("lumen startet");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let text = std::fs::read_to_string(tmp.join("catalog-selftest.json"))
        .unwrap_or_else(|e| panic!("catalog-selftest.json fehlt ({e}): {stderr}"));
    eprintln!("{text}");
    let j: serde_json::Value = serde_json::from_str(&text).unwrap();
    let steps = j["steps"].as_array().unwrap();
    let namen: Vec<&str> = steps.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(namen, KATALOG_STEPS, "{text}");
    for s in steps {
        assert_eq!(s["ok"], true, "{}: {}\n{stderr}", s["name"], s["detail"]);
    }
    let wert = |name: &str| -> i64 {
        steps
            .iter()
            .find(|s| s["name"] == name)
            .and_then(|s| s["value"].as_i64())
            .unwrap_or_else(|| panic!("{name} ohne value: {text}"))
    };
    assert_eq!(wert("referenz_import"), 2, "{text}");
    assert_eq!(wert("kamera_import"), 3, "{text}");
    assert_eq!(wert("duplikat_zweiter_lauf"), 3, "{text}");
    assert_eq!(wert("bewertung"), 3, "{text}");
    let ms = wert("watcher_start_ms");
    assert!((0..=5_000).contains(&ms), "{text}");
    let karte_id = steps[2]["detail"].as_str().unwrap();
    assert_eq!(karte_id, format!("path:{}", karte.display()), "{text}");
    // XMP neben dem Referenz-RAW (Name zuerst sortiert), nie auf der Karte.
    let xmp = std::fs::read_to_string(referenz.join("Nikon_D7100.xmp"))
        .unwrap_or_else(|e| panic!("Nikon_D7100.xmp fehlt ({e}): {text}"));
    assert!(xmp.contains("xmp:Rating=\"3\""), "{xmp}");
    let auf_karte: Vec<_> = walk(&karte)
        .into_iter()
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xmp") || e.eq_ignore_ascii_case("lumen"))
        })
        .collect();
    assert!(auf_karte.is_empty(), "{auf_karte:?}");
    // Kartendateien unveraendert.
    for n in KARTE {
        assert_eq!(
            std::fs::read(dcim.join(n)).unwrap(),
            std::fs::read(korpus.join(n)).unwrap(),
            "{n}"
        );
    }
    // N7 Task 16: Lupe, Presets, Batch.
    let hash = j["loupe_tile_hash"].as_str().unwrap_or_default();
    assert!(
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "loupe_tile_hash: {text}"
    );
    // Abschluss-Review R2 tooling: keine leere/einfarbige Kachel.
    assert!(
        j["loupe_tile_colors"].as_i64().is_some_and(|n| n > 1),
        "loupe_tile_colors: {text}"
    );
    assert_eq!(j["presets_default"], 20, "{text}");
    assert_eq!(j["batch_applied"], 2, "{text}");
    assert_eq!(wert("presets_default"), 20, "{text}");
    assert_eq!(wert("batch_applied"), 2, "{text}");
    // Die zwei Begleitdateien lagen neben den Kamera-Kopien (der
    // Scratch-Ordner ist nach dem Lauf weg; der Selbsttest prueft sie dort).
    let neben: Vec<&str> = j["batch_sidecars"]
        .as_array()
        .unwrap_or_else(|| panic!("batch_sidecars fehlt: {text}"))
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(
        neben,
        ["Canon_EOS_R.CR3.lumen", "Nikon_1_S2_portrait.NEF.lumen"],
        "{text}"
    );
    // Referenz-Ordner: Namen, Groessen, SHA-256 unveraendert; einzige neue
    // Datei ist das N6-XMP (Schritt `xmp_geschrieben`), keine `.lumen`.
    let mut nachher = bestand(&referenz);
    nachher.retain(|(n, _, _)| n != "Nikon_D7100.xmp");
    assert_eq!(nachher, vorher, "Referenz-Ordner veraendert");
    assert!(
        walk(&referenz).iter().all(|p| !p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lumen"))),
        "{:?}",
        walk(&referenz)
    );
    assert_eq!(j["ok"], true, "{text}\n{stderr}");
    assert!(out.status.success(), "Exit {:?}\n{stderr}", out.status);
}

#[cfg(unix)]
fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}
