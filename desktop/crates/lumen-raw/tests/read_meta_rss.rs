//! `read_meta` haelt den Speicher klein: Spitzen-RSS (`VmHWM`) waechst je
//! Datei um weniger als 64 MiB. Eigenes Testbinary mit genau einem Test
//! (Lauf mit `--test-threads=1`), damit kein anderer Test die Spitze hebt.
//! Vor jeder Messung wird die Spitze per `/proc/self/clear_refs` (`5`) auf
//! den aktuellen RSS zurueckgesetzt, sonst verdeckte die Spitze der zuvor
//! geladenen Dateien jeden Zuwachs.

#[cfg(target_os = "linux")]
fn vm_hwm_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("/proc/self/status");
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|r| r.trim().trim_end_matches("kB").trim().parse().ok())
        .expect("VmHWM")
}

#[cfg(target_os = "linux")]
#[test]
fn rss_zuwachs_unter_64mib() {
    use lumen_raw::{DecoderRegistry, RawSource, TaskCx, read_meta, testutil};

    let text = std::fs::read_to_string(testutil::repo_path("tests-fixtures/manifest.json"))
        .expect("manifest.json lesbar");
    let json: serde_json::Value = serde_json::from_str(&text).expect("manifest.json gueltig");
    let namen: Vec<String> = json["samples"]
        .as_array()
        .expect("samples")
        .iter()
        .map(|s| s["filename"].as_str().expect("filename").to_owned())
        .collect();
    let reg = DecoderRegistry::with_builtin();
    let mut checked = 0;
    for name in &namen {
        let Some(path) = testutil::fixture(name) else {
            continue;
        };
        let src = RawSource::from_bytes(name, std::fs::read(&path).expect("lesbar"));
        std::fs::write("/proc/self/clear_refs", "5").expect("VmHWM zuruecksetzen");
        let vorher = vm_hwm_kib();
        let m = read_meta(&src, &reg, &TaskCx::default());
        let nachher = vm_hwm_kib();
        let zuwachs = nachher.saturating_sub(vorher);
        eprintln!("{name}: VmHWM +{zuwachs} KiB ({})", m.is_ok());
        assert!(m.is_ok(), "{name}: {m:?}");
        assert!(zuwachs < 64 * 1024, "{name}: VmHWM +{zuwachs} KiB");
        checked += 1;
    }
    eprintln!("RSS-Zuwachs: {checked} Dateien");
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }
}

#[cfg(windows)]
#[test]
fn rss_zuwachs_unter_64mib() {
    eprintln!("SKIP rss_zuwachs_unter_64mib (Windows)");
}
