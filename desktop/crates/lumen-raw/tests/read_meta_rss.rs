//! `read_meta` haelt den Speicher klein: Spitzen-RSS (`VmHWM`) waechst je
//! Datei um weniger als 64 MiB. Eigenes Testbinary mit genau einem Test
//! (Lauf mit `--test-threads=1`), damit kein anderer Test die Spitze hebt.
//! Vor jeder Messung wird die Spitze per `/proc/self/clear_refs` (`5`) auf
//! den aktuellen RSS zurueckgesetzt, sonst verdeckte die Spitze der zuvor
//! geladenen Dateien jeden Zuwachs.

#[cfg(target_os = "linux")]
#[path = "common/tiff_builder.rs"]
mod tiff_builder;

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

    // Review r1 RAW-5: grosse TIFF (128 MiB Bilddaten, EXIF dahinter) ohne
    // Kopie der ganzen Datei fuer das EXIF.
    {
        use tiff_builder::{Ifd, Wert, tiff};
        let (w, h) = (8192u32, 5462u32);
        let n = (w * h * 3) as usize;
        let tif = tiff(
            true,
            &Ifd::neu(vec![
                (0x0100, Wert::Long(w)),
                (0x0101, Wert::Long(h)),
                (
                    0x0102,
                    Wert::Roh {
                        typ: 3,
                        count: 3,
                        daten: [8u16, 8, 8].iter().flat_map(|v| v.to_le_bytes()).collect(),
                    },
                ),
                (0x0103, Wert::Short(1)),
                (0x0106, Wert::Short(2)),
                (
                    0x0111,
                    Wert::Roh {
                        typ: 4,
                        count: 1,
                        daten: vec![0x33; n],
                    },
                ),
                (0x0115, Wert::Short(3)),
                (0x0116, Wert::Long(h)),
                (0x0117, Wert::Long(n as u32)),
                (
                    0x8769,
                    Wert::Ifd(Ifd::neu(vec![(
                        0xA434,
                        Wert::Ascii("Grosses Objektiv".to_owned()),
                    )])),
                ),
            ]),
        );
        let src = RawSource::from_bytes("gross.tif", tif);
        std::fs::write("/proc/self/clear_refs", "5").expect("VmHWM zuruecksetzen");
        let vorher = vm_hwm_kib();
        let m = read_meta(&src, &reg, &TaskCx::default()).expect("TIFF-Meta");
        let zuwachs = vm_hwm_kib().saturating_sub(vorher);
        eprintln!("gross.tif: VmHWM +{zuwachs} KiB");
        assert_eq!(m.lens.as_deref(), Some("Grosses Objektiv"));
        assert!(zuwachs < 64 * 1024, "gross.tif: VmHWM +{zuwachs} KiB");
    }
    if testutil::require_fixtures() {
        assert_eq!(checked, namen.len(), "geprueft");
    }
}

#[cfg(windows)]
#[test]
fn rss_zuwachs_unter_64mib() {
    eprintln!("SKIP rss_zuwachs_unter_64mib (Windows)");
}
