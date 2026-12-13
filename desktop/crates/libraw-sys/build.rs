//! Baut LibRaw statisch aus `vendor/LibRaw` und erzeugt die Bindings.
//!
//! Dateiliste = `LIB_MT_OBJECTS` aus `vendor/LibRaw/Makefile.dist`
//! (thread-sichere Variante, also ohne `LIBRAW_NOTHREADS`). Ohne zlib,
//! libjpeg, LCMS, RawSpeed, DNG-SDK und X3F-Tools.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const SOURCES: &[&str] = &[
    "src/libraw_datastream.cpp",
    "src/libraw_c_api.cpp",
    "src/tables/cameralist.cpp",
    "src/decoders/fuji_compressed.cpp",
    "src/decoders/crx.cpp",
    "src/decoders/pana8.cpp",
    "src/decoders/fp_dng.cpp",
    "src/decoders/decoders_libraw.cpp",
    "src/decoders/olympus14.cpp",
    "src/decoders/sonycc.cpp",
    "src/decompressors/losslessjpeg.cpp",
    "src/decoders/unpack.cpp",
    "src/decoders/unpack_thumb.cpp",
    "src/integration/rawspeed_glue.cpp",
    "src/integration/dngsdk_glue.cpp",
    "src/tables/colorconst.cpp",
    "src/utils/utils_libraw.cpp",
    "src/utils/init_close_utils.cpp",
    "src/utils/decoder_info.cpp",
    "src/utils/open.cpp",
    "src/utils/phaseone_processing.cpp",
    "src/utils/thumb_utils.cpp",
    "src/write/tiff_writer.cpp",
    "src/preprocessing/subtract_black.cpp",
    "src/postprocessing/postprocessing_utils.cpp",
    "src/postprocessing/dcraw_process.cpp",
    "src/preprocessing/raw2image.cpp",
    "src/postprocessing/mem_image.cpp",
    "src/x3f/x3f_utils_patched.cpp",
    "src/x3f/x3f_parse_process.cpp",
    "src/utils/read_utils.cpp",
    "src/utils/curves.cpp",
    "src/utils/utils_dcraw.cpp",
    "src/tables/colordata.cpp",
    "src/decoders/canon_600.cpp",
    "src/decoders/decoders_dcraw.cpp",
    "src/decoders/decoders_libraw_dcrdefs.cpp",
    "src/decoders/generic.cpp",
    "src/decoders/kodak_decoders.cpp",
    "src/decoders/dng.cpp",
    "src/decoders/smal.cpp",
    "src/decoders/load_mfbacks.cpp",
    "src/metadata/sony.cpp",
    "src/metadata/nikon.cpp",
    "src/metadata/samsung.cpp",
    "src/metadata/cr3_parser.cpp",
    "src/metadata/canon.cpp",
    "src/metadata/epson.cpp",
    "src/metadata/olympus.cpp",
    "src/metadata/leica.cpp",
    "src/metadata/fuji.cpp",
    "src/metadata/adobepano.cpp",
    "src/metadata/pentax.cpp",
    "src/metadata/p1.cpp",
    "src/metadata/makernotes.cpp",
    "src/metadata/exif_gps.cpp",
    "src/metadata/kodak.cpp",
    "src/metadata/tiff.cpp",
    "src/metadata/ciff.cpp",
    "src/metadata/mediumformat.cpp",
    "src/metadata/minolta.cpp",
    "src/metadata/identify_tools.cpp",
    "src/metadata/hasselblad_model.cpp",
    "src/metadata/normalize_model.cpp",
    "src/metadata/identify.cpp",
    "src/metadata/misc_parsers.cpp",
    "src/tables/wblists.cpp",
    "src/postprocessing/postprocessing_aux.cpp",
    "src/postprocessing/postprocessing_utils_dcrdefs.cpp",
    "src/postprocessing/aspect_ratio.cpp",
    "src/demosaic/misc_demosaic.cpp",
    "src/demosaic/xtrans_demosaic.cpp",
    "src/demosaic/ahd_demosaic.cpp",
    "src/demosaic/dht_demosaic.cpp",
    "src/demosaic/aahd_demosaic.cpp",
    "src/demosaic/dcb_demosaic.cpp",
    "src/write/file_write.cpp",
    "src/preprocessing/ext_preprocess.cpp",
    "src/write/apply_profile.cpp",
];

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let vendor = manifest.join("vendor/LibRaw");
    if !vendor.join("libraw/libraw.h").exists() {
        panic!(
            "LibRaw-Quellen fehlen unter {}. Bitte `git submodule update --init` ausfuehren.",
            vendor.display()
        );
    }

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=wrapper.h");
    println!("cargo:rerun-if-changed=vendor/LibRaw/libraw");
    println!("cargo:rerun-if-changed=vendor/LibRaw/src");

    build_libraw(&vendor);
    generate_bindings(&manifest, &vendor);
}

fn build_libraw(vendor: &Path) {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .include(vendor)
        // Statisch linken: kein dllimport/dllexport.
        .define("LIBRAW_NODLL", None)
        // LibRaw immer optimiert, auch im Debug-Profil (Demosaic sonst sehr langsam).
        .opt_level(3)
        .debug(false)
        .warnings(false)
        .files(SOURCES.iter().map(|s| vendor.join(s)));

    if target_env == "msvc" {
        build
            .define("_CRT_SECURE_NO_WARNINGS", None)
            .flag_if_supported("/EHsc");
    }

    // Haertung (Review r1 RAW-8): LibRaw parst fremde Dateien im App-Prozess.
    // Nicht jeder Compiler setzt das per Standard; nur unterstuetzte Optionen,
    // damit ein Compiler ohne die Option den Build nicht bricht. Gesetzte
    // Optionen stehen in `OUT_DIR/haertung.txt` (Review r2 RAW-4, geprueft in
    // `tests/haertung.rs`, auch wo der Compiler sie ohnehin per Standard
    // setzt).
    let mut haertung: Vec<String> = Vec::new();
    let mut flag_wenn_moeglich = |build: &mut cc::Build, flag: &str| {
        if build.is_flag_supported(flag).unwrap_or(false) {
            build.flag(flag);
            haertung.push(flag.to_owned());
        }
    };
    if target_env == "msvc" {
        // /guard:cf wirkt nur mit /GUARD:CF beim Linken: das setzt
        // `-C control-flow-guard=yes` in `desktop/.cargo/config.toml`
        // (Review r2 RAW-5).
        flag_wenn_moeglich(&mut build, "/GS");
        flag_wenn_moeglich(&mut build, "/guard:cf");
    } else {
        flag_wenn_moeglich(&mut build, "-fstack-protector-strong");
        flag_wenn_moeglich(&mut build, "-fstack-clash-protection");
        if target_os == "linux" {
            // Stufe 3 (Review r2 RAW-5: nie unter den Standard von Ubuntu/
            // Fedora senken); glibc nimmt von sich aus 2, wenn der Compiler 3
            // nicht kann (GCC < 12, clang < 9). Erst aufheben, dann festlegen
            // (sonst Warnung „redefined“).
            flag_wenn_moeglich(&mut build, "-U_FORTIFY_SOURCE");
            build.define("_FORTIFY_SOURCE", Some("3"));
            haertung.push("-D_FORTIFY_SOURCE=3".to_owned());
        }
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let mut text = haertung.join("\n");
    text.push('\n');
    fs::write(out_dir.join("haertung.txt"), text).expect("haertung.txt schreiben");

    // OpenMP (Ruling 10): standardmaessig an, `LUMEN_OPENMP=0` schaltet ab.
    // LibRaw parallelisiert dann AHD/X-Trans-Demosaic und einige Decoder;
    // `_OPENMP` schaltet in `libraw_types.h` LIBRAW_USE_OPENMP ein. Ueber die
    // Umgebung statt ueber ein Cargo-Feature, weil ein Default-Feature von den
    // Blatt-Crates nicht abschaltbar waere.
    println!("cargo:rerun-if-env-changed=LUMEN_OPENMP");
    println!("cargo:rerun-if-env-changed=LUMEN_LIBOMP_DIR");
    println!("cargo:rustc-check-cfg=cfg(lumen_openmp)");
    let openmp = openmp_enabled(env::var("LUMEN_OPENMP").ok().as_deref());
    // Unter MSVC nur mit LLVM-libomp: ohne LUMEN_LIBOMP_DIR griffe libomp.lib aus
    // der MSVC-CRT, die auf libomp140.x86_64.dll zeigt (nur Debug-Redist, nicht
    // weitergebbar). Deshalb lieber hart abbrechen als still falsch linken.
    let libomp_dir = env::var_os("LUMEN_LIBOMP_DIR");
    if openmp && target_env == "msvc" && libomp_dir.is_none() {
        panic!(
            "LUMEN_LIBOMP_DIR fehlt: OpenMP unter Windows braucht die LLVM-libomp (siehe desktop/scripts/build-windows.sh) – oder LUMEN_OPENMP=0"
        );
    }
    if openmp {
        println!("cargo:rustc-cfg=lumen_openmp");
        if target_env == "msvc" {
            // clang-cl: LLVM-OpenMP.
            build.flag("/openmp");
        } else {
            build.flag("-fopenmp");
        }
    }

    build.compile("raw");

    if openmp {
        if target_env == "msvc" {
            let dir = libomp_dir.expect("oben geprueft");
            // LLVM-libomp (Apache-2.0, z. B. conda-forge llvm-openmp); libomp.dll
            // muss neben der exe liegen. Unter eigenem Namen linken: sonst gewinnt
            // die gleichnamige libomp.lib aus dem LIB-Pfad von cargo-xwin.
            let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
            fs::copy(
                Path::new(&dir).join("libomp.lib"),
                out.join("lumen_libomp.lib"),
            )
            .expect("libomp.lib in LUMEN_LIBOMP_DIR fehlt");
            println!("cargo:rustc-link-search=native={}", out.display());
            println!("cargo:rustc-link-lib=lumen_libomp");
        } else {
            // GCC-Laufzeit, dynamisch (Runtime-Library-Exception); mit clang waere es libomp.
            println!("cargo:rustc-link-lib=gomp");
        }
    }

    if target_os == "windows" {
        // LibRaw nutzt htonl/ntohl aus Winsock.
        println!("cargo:rustc-link-lib=ws2_32");
    }
}

/// `LUMEN_OPENMP`: nicht gesetzt oder `1` = an, `0` = aus, alles andere ist ein Tippfehler.
fn openmp_enabled(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        None | Some("") | Some("1") => true,
        Some("0") => false,
        Some(other) => panic!("LUMEN_OPENMP={other:?} ungueltig: erlaubt sind 0 oder 1"),
    }
}

fn generate_bindings(manifest: &Path, vendor: &Path) {
    let bindings = bindgen::Builder::default()
        .header(manifest.join("wrapper.h").to_string_lossy())
        .clang_arg(format!("-I{}", vendor.display()))
        .clang_arg("-DLIBRAW_NODLL")
        .allowlist_function("libraw_.*")
        .allowlist_type("libraw_.*")
        .allowlist_type("LibRaw_.*")
        .allowlist_var("LIBRAW_.*")
        // Enum-Konstanten ohne Typ-Praefix: `LIBRAW_SUCCESS` statt `LibRaw_errors_LIBRAW_SUCCESS`.
        .prepend_enum_name(false)
        .rust_edition(bindgen::RustEdition::Edition2024)
        .layout_tests(false)
        .generate()
        .expect("bindgen konnte libraw.h nicht verarbeiten");

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("bindings.rs");
    bindings
        .write_to_file(&out)
        .expect("bindings.rs nicht schreibbar");
}
