//! N10: Windows-Ressource (Icon, Produktinfo) fuer `lumen.exe`.
//!
//! Build-Abhaengigkeiten kennen kein `cfg(target)` des Ziels, deshalb wird
//! zur Laufzeit ueber `CARGO_CFG_TARGET_OS` entschieden. Auf anderen Zielen
//! tut das Skript nichts ausser `rerun-if-changed`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../packaging/icons/lumen.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../packaging/icons/lumen.ico")
        .set("ProductName", "Lumen")
        .set("FileDescription", "Lumen RAW-Entwickler")
        .set("CompanyName", "MR Development")
        .set("ProductVersion", &version)
        .set("FileVersion", &version);
    res.compile().expect("Windows-Ressource kompilieren");
}
