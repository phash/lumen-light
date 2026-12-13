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
