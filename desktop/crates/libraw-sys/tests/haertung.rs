//! Review r1 RAW-8: die statische LibRaw ist mit Stack-Schutz gebaut.
//! Nur Linux (Windows-Testbinaries von libraw-sys laufen nicht in der VM).
#![cfg(target_os = "linux")]

#[test]
fn libraw_mit_stack_schutz() {
    let lib = std::path::Path::new(env!("OUT_DIR")).join("libraw.a");
    let bytes = std::fs::read(&lib).unwrap_or_else(|e| panic!("{}: {e}", lib.display()));
    let hat = |s: &[u8]| bytes.windows(s.len()).any(|w| w == s);
    assert!(
        hat(b"__stack_chk_fail"),
        "kein Stack-Schutz in {}",
        lib.display()
    );
    assert!(
        hat(b"__memcpy_chk") || hat(b"__fprintf_chk") || hat(b"__sprintf_chk"),
        "kein _FORTIFY_SOURCE"
    );
}

/// Review r2 RAW-4: build.rs setzt die Haertung selbst, nicht nur der
/// Standard des Compilers (Ubuntu-GCC setzt Stack-Schutz und FORTIFY schon
/// von sich aus, der Test oben bliebe ohne den build.rs-Block gruen).
/// Review r2 RAW-5: FORTIFY-Stufe 3, nie unter dem Standard der
/// Distribution.
#[test]
fn flags_im_build() {
    let pfad = std::path::Path::new(env!("OUT_DIR")).join("haertung.txt");
    let text = std::fs::read_to_string(&pfad).unwrap_or_else(|e| panic!("{}: {e}", pfad.display()));
    let flags: Vec<&str> = text.lines().collect();
    for erwartet in [
        "-fstack-protector-strong",
        "-fstack-clash-protection",
        "-U_FORTIFY_SOURCE",
        "-D_FORTIFY_SOURCE=3",
    ] {
        assert!(flags.contains(&erwartet), "{erwartet} fehlt: {flags:?}");
    }
    assert!(
        !flags
            .iter()
            .any(|f| f.starts_with("-D_FORTIFY_SOURCE=") && *f != "-D_FORTIFY_SOURCE=3"),
        "{flags:?}"
    );
}
