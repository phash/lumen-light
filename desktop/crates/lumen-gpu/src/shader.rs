//! WGSL-Quelle des Entwicklungs-Shaders mit Konstanten aus lumen-core.
//!
//! Spec (Codegen): Masken-Limits und -Plaetze, HSL-Gains, Tonemap-Pivot/
//! Knee/Tail, `DISTORTION_GAIN`, `VIGNETTE_GAIN` leben einmal in Rust und werden in das
//! WGSL eingesetzt. `develop.wgsl` deklariert keine dieser Konstanten selbst;
//! `wgsl_prelude()` schreibt sie als `const NAME: f32 = <literal>;` davor.
//! Seit N4 Task 10 teilen Develop und der Masken-Pass (`mask_effect_wgsl`)
//! den Block `shaders/shared.wgsl` (Bindungen 2, 5, 6, 7 und `vs_main`).
//! Der Detail-Cache-Pass (`detail_cache_wgsl`, N5 Task 3) und der
//! Entrauschen-Vorpass (`denoise_wgsl`, N5 Task 6) haben eigene
//! Vertex-Shader. Das Schaerfe-Overlay (`sharpness_overlay_wgsl`, N7 Task
//! 7b) nutzt `shared.wgsl` (Geo, `vs_main`, `lens_uv`) und eigene Konstanten
//! `OV_*` aus `sharpness_overlay`.

use lumen_core::adjustments::{
    HSL_HUE_GAIN, HSL_LUM_GAIN, HSL_SIGMA, HslChannel, LOCAL_CONTRAST_GAIN,
};
use lumen_core::lens::{DISTORTION_GAIN, TCA_GAIN, VIGNETTE_GAIN};
use lumen_core::mask::{MAX_LINEAR_MASKS, MAX_RADIAL_MASKS};
use lumen_core::tonemap::{TEMP_GAIN, TINT_GAIN, TONEMAP_SHADER_CONSTANTS};

use crate::denoise::{DENOISE_LEVELS, NOISE_CLASSES};
use crate::detail::{DETAIL_BORDER, DetailFilter};
use crate::masks::{LINEAR_BASE, MASK_SLOTS, RADIAL_BASE, RASTER_BASE};
use crate::params::flag;

/// WGSL-Koerper ohne Prelude.
const DEVELOP_BODY: &str = include_str!("shaders/develop.wgsl");
/// Gemeinsame Deklarationen (Bindungen 2, 5, 6, 7, `VsOut`, `vs_main`) von
/// Develop und Masken-Pass (N4 Task 10).
const SHARED_DECLS: &str = include_str!("shaders/shared.wgsl");
/// Fragment-Shader des Masken-Passes (`fs_mask`, N4 Task 10).
const MASK_EFFECT_BODY: &str = include_str!("shaders/mask_effect.wgsl");
/// `detail_at` mit Hardware-Bilinear (N5 Task 8b, `DetailFilter::Hardware`).
const DETAIL_AT_HW: &str = include_str!("shaders/detail_at_hw.wgsl");
/// `detail_at` aus 4 `textureLoad` (N5 Task 8b, `DetailFilter::Load4`).
const DETAIL_AT_LOAD4: &str = include_str!("shaders/detail_at_load4.wgsl");
/// Pass des Detail-Caches (`vs_detail`, `fs_detail`, N5 Task 3).
const DETAIL_CACHE_BODY: &str = include_str!("shaders/detail_cache.wgsl");
/// Starlet-Entrauschen (`vs_denoise`, `fs_h1`, `fs_h`, `fs_v1`, `fs_v`,
/// `fs_compose`, N5 Task 6).
const DENOISE_BODY: &str = include_str!("shaders/denoise.wgsl");
/// Schaerfe-Overlay (`fs_edges`, `fs_heat`, N7 Task 7b).
const SHARPNESS_OVERLAY_BODY: &str = include_str!("shaders/sharpness_overlay.wgsl");

/// Eine Konstante des Prelude: Name und Wert aus lumen-core.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WgslConst {
    /// `const NAME: f32 = <literal>;` — der f64-Wert wird als f32 geschrieben.
    F32(&'static str, f64),
    /// `const NAME: u32 = <n>u;`
    U32(&'static str, u32),
}

fn u32_of(n: usize, name: &str) -> u32 {
    u32::try_from(n).unwrap_or_else(|_| panic!("{name} = {n} passt nicht in u32"))
}

/// Alle Konstanten, die der Shader aus lumen-core bekommt (40 Eintraege;
/// die Masken-Plaetze `MASK_SLOTS`, `LINEAR_BASE`, `RADIAL_BASE` und das
/// noch ungenutzte `RASTER_BASE` der Raster-Naht seit N4, die Bits von
/// `Params.flags` (`FLAG_*`, `params::flag`) seit N5, `NOISE_CLASSES` und
/// `DENOISE_LEVELS` des Entrauschens seit N5 Task 5; Faktoren, Gains und
/// E0 rechnet die CPU in die Stufen-Uniforms, Ruling 16; `DETAIL_BORDER`
/// des erweiterten Detail-Caches seit N5 Task 8b).
pub fn codegen_table() -> Vec<WgslConst> {
    let mut t: Vec<WgslConst> = TONEMAP_SHADER_CONSTANTS
        .iter()
        .map(|&(name, v)| WgslConst::F32(name, v))
        .collect();
    t.extend([
        WgslConst::F32("TEMP_GAIN", TEMP_GAIN),
        WgslConst::F32("TINT_GAIN", TINT_GAIN),
        WgslConst::U32(
            "HSL_CHANNELS",
            u32_of(HslChannel::ALL.len(), "HSL_CHANNELS"),
        ),
        WgslConst::F32("HSL_SIGMA", HSL_SIGMA),
        WgslConst::F32("HSL_HUE_GAIN", HSL_HUE_GAIN),
        WgslConst::F32("HSL_LUM_GAIN", HSL_LUM_GAIN),
        WgslConst::F32("LOCAL_CONTRAST_GAIN", LOCAL_CONTRAST_GAIN),
        WgslConst::U32(
            "MAX_LINEAR_MASKS",
            u32_of(MAX_LINEAR_MASKS, "MAX_LINEAR_MASKS"),
        ),
        WgslConst::U32(
            "MAX_RADIAL_MASKS",
            u32_of(MAX_RADIAL_MASKS, "MAX_RADIAL_MASKS"),
        ),
        WgslConst::F32("DISTORTION_GAIN", DISTORTION_GAIN),
        WgslConst::F32("VIGNETTE_GAIN", VIGNETTE_GAIN),
        WgslConst::F32("TCA_GAIN", TCA_GAIN),
        WgslConst::U32("MASK_SLOTS", u32_of(MASK_SLOTS, "MASK_SLOTS")),
        WgslConst::U32("LINEAR_BASE", u32_of(LINEAR_BASE, "LINEAR_BASE")),
        WgslConst::U32("RADIAL_BASE", u32_of(RADIAL_BASE, "RADIAL_BASE")),
        WgslConst::U32("RASTER_BASE", u32_of(RASTER_BASE, "RASTER_BASE")),
        WgslConst::U32("FLAG_TONE_CURVE", flag::TONE_CURVE),
        WgslConst::U32("FLAG_BYPASS", flag::BYPASS),
        WgslConst::U32("FLAG_MASK_EFFECT", flag::MASK_EFFECT),
        WgslConst::U32("FLAG_DETAIL", flag::DETAIL),
        WgslConst::U32("NOISE_CLASSES", u32_of(NOISE_CLASSES, "NOISE_CLASSES")),
        WgslConst::U32("DENOISE_LEVELS", u32_of(DENOISE_LEVELS, "DENOISE_LEVELS")),
        WgslConst::U32("DETAIL_BORDER", DETAIL_BORDER),
    ]);
    t
}

/// WGSL-Literal fuer `x as f32`: kuerzeste Darstellung, die beim Lesen
/// denselben f32 ergibt, immer mit `.` oder `e`, damit WGSL sie als
/// Gleitkommazahl liest (`5` waere ein abstraktes Integer-Literal).
///
/// Panikt bei nicht endlichen Werten: WGSL hat keine Literale dafuer.
pub fn f32_literal(x: f64) -> String {
    let f = x as f32;
    assert!(
        f.is_finite(),
        "Shader-Konstante {x} ist als f32 nicht endlich"
    );
    // Display von f32 ist die kuerzeste Rundreise-Darstellung, ohne Exponent.
    let s = format!("{f}");
    if s.contains(['.', 'e']) {
        s
    } else {
        format!("{s}.0")
    }
}

/// Prelude mit einer Zeile `const NAME: <typ> = <literal>;` pro Konstante.
pub fn wgsl_prelude() -> String {
    let mut s = String::from(
        "// Generiert von lumen_gpu::shader::wgsl_prelude() aus lumen-core. Nicht von Hand aendern.\n",
    );
    for c in codegen_table() {
        let line = match c {
            WgslConst::F32(name, x) => format!("const {name}: f32 = {};\n", f32_literal(x)),
            WgslConst::U32(name, n) => format!("const {name}: u32 = {n}u;\n"),
        };
        s.push_str(&line);
    }
    s.push('\n');
    s
}

/// Prelude, gemeinsame Deklarationen, dann `body`.
fn modul(body: &str) -> String {
    let mut s = wgsl_prelude();
    s.push_str(SHARED_DECLS);
    s.push('\n');
    s.push_str(body);
    s
}

/// Vollstaendiges Develop-Modul mit Hardware-Bilinear auf dem Detail-Cache
/// (`develop_wgsl_for(DetailFilter::Hardware)`, Standard auf allen
/// geprueften Adaptern).
pub fn develop_wgsl() -> String {
    develop_wgsl_for(DetailFilter::Hardware)
}

/// Vollstaendiges Develop-Modul: Prelude, `shared.wgsl`, `develop.wgsl`
/// unveraendert, danach `detail_at` fuer den Leseweg `filter` (N5 Task 8b).
/// Zwei Quellen statt eines `override`: wgpu prueft Textur-Sampler-Paare
/// beim Anlegen des Moduls, auch in abgeschalteten Zweigen; ein
/// `textureSampleLevel` auf dem nicht filterbaren Cache waere ein
/// Validierungsfehler.
pub fn develop_wgsl_for(filter: DetailFilter) -> String {
    __develop_wgsl_mit_detail_at(match filter {
        DetailFilter::Hardware => DETAIL_AT_HW,
        DetailFilter::Load4 => DETAIL_AT_LOAD4,
    })
}

/// Nur Tests: Develop-Modul mit einem eigenen `detail_at` (z. B. dem
/// direkten Referenzfilter in `tests/detail_cache.rs`).
#[doc(hidden)]
pub fn __develop_wgsl_mit_detail_at(detail_at: &str) -> String {
    let mut s = modul(DEVELOP_BODY);
    s.push_str(detail_at);
    s
}

/// Vollstaendiges Modul des Masken-Passes (`vs_main` + `fs_mask`):
/// Prelude, `shared.wgsl` (textgleich mit Develop), `mask_effect.wgsl`.
pub fn mask_effect_wgsl() -> String {
    modul(MASK_EFFECT_BODY)
}

/// Vollstaendiges Modul des Detail-Cache-Passes (`vs_detail` + `fs_detail`,
/// N5 Task 3): Prelude, dann `detail_cache.wgsl` (ohne `shared.wgsl`: kein
/// Geo, Ausgabepixel = Eingangstexel).
pub fn detail_cache_wgsl() -> String {
    let mut s = wgsl_prelude();
    s.push_str(DETAIL_CACHE_BODY);
    s
}

/// Vollstaendiges Modul des Entrauschen-Vorpasses (N5 Task 6): Prelude
/// (`NOISE_CLASSES`, `DENOISE_LEVELS`), dann `denoise.wgsl` (ohne
/// `shared.wgsl`: kein Geo, Ausgabepixel = Eingangstexel).
pub fn denoise_wgsl() -> String {
    let mut s = wgsl_prelude();
    s.push_str(DENOISE_BODY);
    s
}

/// Konstantenblock des Schaerfe-Overlays (`OV_*`) aus den Rust-Konstanten in
/// `sharpness` und `sharpness_overlay` (eine Quelle fuer Shader und Tests).
fn overlay_consts() -> String {
    use crate::sharpness::{EDGE_MIN, EDGE_RAND, HEAT_HI, HEAT_LO};
    use crate::sharpness_overlay::{
        CIVIDIS, EDGE_RAND_ALPHA, EDGE_RGB, HEAT_ALPHA, NO_STRUCTURE_ALPHA, NO_STRUCTURE_GRAY,
    };
    let f = |x: f32| f32_literal(f64::from(x));
    let v3 = |c: [f32; 3]| format!("vec3<f32>({}, {}, {})", f(c[0]), f(c[1]), f(c[2]));
    let rgb = EDGE_RGB.map(|c| f32::from(c) / 255.0);
    let mut s = String::from(
        "// Generiert von lumen_gpu::shader (Schaerfe-Overlay). Nicht von Hand aendern.\n",
    );
    s.push_str(&format!("const OV_EDGE_RAND: u32 = {EDGE_RAND}u;\n"));
    s.push_str(&format!("const OV_EDGE_MIN: u32 = {EDGE_MIN}u;\n"));
    s.push_str(&format!("const OV_EDGE_RGB: vec3<f32> = {};\n", v3(rgb)));
    s.push_str(&format!(
        "const OV_RAND_ALPHA: f32 = {};\n",
        f(EDGE_RAND_ALPHA)
    ));
    s.push_str(&format!("const OV_HEAT_ALPHA: f32 = {};\n", f(HEAT_ALPHA)));
    s.push_str(&format!("const OV_GRAY: f32 = {};\n", f(NO_STRUCTURE_GRAY)));
    s.push_str(&format!(
        "const OV_GRAY_ALPHA: f32 = {};\n",
        f(NO_STRUCTURE_ALPHA)
    ));
    s.push_str(&format!("const OV_LOG_LO: f32 = {};\n", f(HEAT_LO.ln())));
    s.push_str(&format!("const OV_LOG_HI: f32 = {};\n", f(HEAT_HI.ln())));
    for (i, c) in CIVIDIS.iter().enumerate() {
        s.push_str(&format!("const OV_CIVIDIS_{i}: vec3<f32> = {};\n", v3(*c)));
    }
    s.push('\n');
    s
}

/// Vollstaendiges Modul des Schaerfe-Overlays (`vs_main` + `fs_edges` /
/// `fs_heat`, N7 Task 7b): Prelude, `shared.wgsl` (Geo, `vs_main`,
/// `lens_uv` textgleich mit Develop), Overlay-Konstanten,
/// `sharpness_overlay.wgsl`.
pub fn sharpness_overlay_wgsl() -> String {
    let mut s = wgsl_prelude();
    s.push_str(SHARED_DECLS);
    s.push('\n');
    s.push_str(&overlay_consts());
    s.push_str(SHARPNESS_OVERLAY_BODY);
    s
}
