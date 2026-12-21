//! N10: Fenster-Icon und Icon-Dateien der Pakete.

use std::path::PathBuf;

/// Laufzeit-Pfad ueber `LUMEN_REPO_ROOT` (Windows-VM: Repo-Spiegel in `share/repo`),
/// sonst relativ zum Crate (CLAUDE.md: nie direkt `CARGO_MANIFEST_DIR`).
fn icon_dir() -> PathBuf {
    let root = match std::env::var_os("LUMEN_REPO_ROOT") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
    };
    root.join("desktop/packaging/icons")
}

#[test]
fn fenster_icon_ist_256_quadrat_rgba() {
    let icon = lumen::device::window_icon();
    assert_eq!((icon.width, icon.height), (256, 256));
    assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    assert!(icon.rgba.chunks(4).any(|p| p[3] != 0), "alles transparent");
}

#[test]
fn png_groessen_stimmen_mit_dem_namen() {
    for n in [16u32, 32, 48, 64, 128, 256, 512] {
        let pfad = icon_dir().join(format!("lumen-{n}.png"));
        let bytes = std::fs::read(&pfad).unwrap_or_else(|e| panic!("{pfad:?}: {e}"));
        let dec = png::Decoder::new(std::io::Cursor::new(bytes));
        let reader = dec.read_info().expect("png lesbar");
        let info = reader.info();
        assert_eq!((info.width, info.height), (n, n), "lumen-{n}.png");
    }
}

#[test]
fn ico_hat_kopf_und_alle_groessen() {
    let b = std::fs::read(icon_dir().join("lumen.ico")).expect("lumen.ico");
    assert_eq!(&b[..4], &[0, 0, 1, 0]);
    let anzahl = u16::from_le_bytes([b[4], b[5]]) as usize;
    let breiten: Vec<u32> = (0..anzahl)
        .map(|i| match b[6 + i * 16] {
            0 => 256,
            w => u32::from(w),
        })
        .collect();
    for n in [16, 32, 48, 256] {
        assert!(breiten.contains(&n), "{n} fehlt in {breiten:?}");
    }
}
