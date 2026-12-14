//! Review r2 RAW-1: ein winziges TIFF mit tausenden gleichen EXIF-Tags auf
//! denselben Offset darf `read_meta` keine GiB-Allokation abringen.
//! Eigenes Testbinary mit genau einem Test, damit kein anderer Test die
//! Spitze (`VmHWM`) hebt.

#[cfg(target_os = "linux")]
fn vm_hwm_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("/proc/self/status");
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|r| r.trim().trim_end_matches("kB").trim().parse().ok())
        .expect("VmHWM")
}

/// Graues 1x1-TIFF (little endian). IFD0: Bildkopf, ExifIFD-Zeiger und
/// `n` Make-Eintraege (ASCII, 65536 Bytes, alle auf denselben Offset);
/// ExifIFD: `n` LensModel-Eintraege auf denselben Offset.
fn bomben_tiff(n: u16) -> Vec<u8> {
    const WERT: u32 = 65_536;
    let ifd_len = |k: u32| 2 + 12 * k + 4;
    let kopf_tags = 9u32;
    let ifd0 = 8u32;
    let exif = ifd0 + ifd_len(kopf_tags + 1 + u32::from(n));
    let pixel = exif + ifd_len(u32::from(n));
    let daten = pixel + 2;
    let mut out = b"II*\0".to_vec();
    out.extend_from_slice(&ifd0.to_le_bytes());
    let eintrag = |out: &mut Vec<u8>, tag: u16, typ: u16, count: u32, wert: u32| {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&typ.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&wert.to_le_bytes());
    };
    out.extend_from_slice(&(kopf_tags as u16 + 1 + n).to_le_bytes());
    eintrag(&mut out, 0x0100, 4, 1, 1); // Breite
    eintrag(&mut out, 0x0101, 4, 1, 1); // Hoehe
    eintrag(&mut out, 0x0102, 3, 1, 8); // Bits je Wert
    eintrag(&mut out, 0x0103, 3, 1, 1); // unkomprimiert
    eintrag(&mut out, 0x0106, 3, 1, 1); // Schwarz ist null
    eintrag(&mut out, 0x0111, 4, 1, pixel); // Streifen-Offset
    eintrag(&mut out, 0x0115, 3, 1, 1); // ein Kanal
    eintrag(&mut out, 0x0116, 4, 1, 1); // Zeilen je Streifen
    eintrag(&mut out, 0x0117, 4, 1, 1); // Streifen-Bytes
    eintrag(&mut out, 0x8769, 4, 1, exif);
    for _ in 0..n {
        eintrag(&mut out, 0x010F, 2, WERT, daten);
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    for _ in 0..n {
        eintrag(&mut out, 0xA434, 2, WERT, daten);
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(out.len() as u32, pixel);
    out.extend_from_slice(&[0x80, 0]);
    let mut text = vec![b'K'; WERT as usize];
    text[WERT as usize - 1] = 0;
    out.extend_from_slice(&text);
    out
}

#[cfg(target_os = "linux")]
#[test]
fn mini_tiff_doppelte_tags_begrenzt() {
    use lumen_raw::{DecoderRegistry, MAX_META_TEXT_BYTES, RawSource, TaskCx, read_meta};

    let tif = bomben_tiff(4000);
    assert!(tif.len() < 200 * 1024, "{} Bytes", tif.len());
    let reg = DecoderRegistry::with_builtin();
    let src = RawSource::from_bytes("bombe.tif", tif);
    std::fs::write("/proc/self/clear_refs", "5").expect("VmHWM zuruecksetzen");
    let vorher = vm_hwm_kib();
    let m = read_meta(&src, &reg, &TaskCx::default()).expect("TIFF-Meta");
    let zuwachs = vm_hwm_kib().saturating_sub(vorher);
    eprintln!("bombe.tif: VmHWM +{zuwachs} KiB");
    assert_eq!(m.make, "K".repeat(MAX_META_TEXT_BYTES));
    assert_eq!(m.lens, Some("K".repeat(MAX_META_TEXT_BYTES)));
    assert!(zuwachs < 16 * 1024, "bombe.tif: VmHWM +{zuwachs} KiB");
}

#[cfg(windows)]
#[test]
fn mini_tiff_doppelte_tags_begrenzt() {
    let _ = bomben_tiff;
    eprintln!("SKIP mini_tiff_doppelte_tags_begrenzt (Windows)");
}
