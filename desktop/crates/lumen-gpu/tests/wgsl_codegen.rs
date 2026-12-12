//! Konstanten-Codegen lumen-core -> WGSL (Builder-Ruling 5).
//!
//! Ersetzt den frueheren Textabgleich `lumen-core/tests/wgsl_sync.rs`: die
//! Shader-Konstanten leben nur noch in lumen-core, `shader::wgsl_prelude()`
//! schreibt sie vor `develop.wgsl`. Hier wird geprueft, dass jede Konstante
//! genau einmal im Prelude steht, mit dem f32-Wert aus lumen-core, und dass
//! der WGSL-Koerper keine davon selbst deklariert.

#[path = "common/golden.rs"]
mod golden;

use lumen_core::adjustments::Adjustments;
use lumen_gpu::shader::{
    WgslConst, codegen_table, denoise_wgsl, detail_cache_wgsl, develop_wgsl, develop_wgsl_for,
    f32_literal, mask_effect_wgsl, wgsl_prelude,
};
use lumen_gpu::{DetailFilter, DevelopParams, Developer, SourceTexture, flag};
use lumen_raw::Rgb16Image;

/// Der WGSL-Koerper, so wie er im Repo steht (ohne Prelude).
const BODY: &str = include_str!("../src/shaders/develop.wgsl");
/// `detail_at` mit Hardware-Bilinear (`FLOAT32_FILTERABLE`, Task 8b).
const DETAIL_AT_HW: &str = include_str!("../src/shaders/detail_at_hw.wgsl");
/// `detail_at` mit eigener Interpolation aus 4 `textureLoad` (Rueckfall).
const DETAIL_AT_LOAD4: &str = include_str!("../src/shaders/detail_at_load4.wgsl");

/// WGSL ohne `//`-Kommentare.
fn ohne_kommentare(src: &str) -> String {
    src.lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn name_of(c: &WgslConst) -> &'static str {
    match *c {
        WgslConst::F32(n, _) | WgslConst::U32(n, _) => n,
    }
}

/// Ganzes Wort `name` im Code (nicht als Teil eines laengeren Bezeichners).
fn contains_word(code: &str, name: &str) -> bool {
    code.match_indices(name).any(|(i, _)| {
        let before = code[..i].chars().next_back();
        let after = code[i + name.len()..].chars().next();
        let ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        !ident(before) && !ident(after)
    })
}

/// Rechte Seite von `const NAME: <typ> = <literal>;` (genau eine Zeile).
fn prelude_literal<'a>(prelude: &'a str, name: &str, typ: &str) -> &'a str {
    let prefix = format!("const {name}:");
    let hits: Vec<&str> = prelude
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(&prefix))
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "{name}: {} Deklarationen im Prelude",
        hits.len()
    );
    let line = hits[0];
    let rest = line[prefix.len()..].trim_start();
    let rest = rest
        .strip_prefix(typ)
        .unwrap_or_else(|| panic!("{name}: Typ {typ} erwartet in {line:?}"));
    let lit = rest
        .trim_start()
        .strip_prefix('=')
        .and_then(|r| r.trim().strip_suffix(';'))
        .unwrap_or_else(|| panic!("{name}: Form `= <literal>;` erwartet in {line:?}"));
    lit.trim()
}

#[test]
fn prelude_hat_alle_konstanten() {
    let prelude = wgsl_prelude();
    let table = codegen_table();
    assert_eq!(table.len(), 40, "Eintraege in der Codegen-Tabelle");
    for c in &table {
        match *c {
            WgslConst::F32(name, x) => {
                let lit = prelude_literal(&prelude, name, "f32");
                assert!(
                    lit.contains('.') || lit.contains('e'),
                    "{name}: {lit:?} waere in WGSL kein f32-Literal"
                );
                let back: f32 = lit
                    .parse()
                    .unwrap_or_else(|e| panic!("{name}: {lit:?} nicht lesbar: {e}"));
                assert_eq!(
                    back.to_bits(),
                    (x as f32).to_bits(),
                    "{name}: Prelude {back} != core {x} als f32"
                );
            }
            WgslConst::U32(name, n) => {
                let lit = prelude_literal(&prelude, name, "u32");
                let digits = lit
                    .strip_suffix('u')
                    .unwrap_or_else(|| panic!("{name}: {lit:?} ohne u-Suffix"));
                assert_eq!(digits.parse::<u32>().ok(), Some(n), "{name}: {lit:?}");
            }
        }
    }
    // Keine doppelten Namen in der Tabelle selbst.
    let mut names: Vec<&str> = table.iter().map(name_of).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 40, "doppelte Namen in der Codegen-Tabelle");
}

#[test]
fn prelude_masken_plaetze() {
    // N4: feste Basen je Maskenart im Uniform-Puffer `Masks`.
    let prelude = wgsl_prelude();
    for zeile in [
        "const MASK_SLOTS: u32 = 8u;",
        "const LINEAR_BASE: u32 = 0u;",
        "const RADIAL_BASE: u32 = 4u;",
    ] {
        assert_eq!(
            prelude.lines().filter(|l| l.trim() == zeile).count(),
            1,
            "{zeile:?} fehlt im Prelude"
        );
    }
}

#[test]
fn denoise_konstanten_im_prelude() {
    // N5 Ruling 16: der Shader kennt nur Klassen- und Stufenzahl; Faktoren,
    // Gains und E0 rechnet die CPU in die Stufen-Uniforms.
    let prelude = wgsl_prelude();
    for zeile in [
        "const NOISE_CLASSES: u32 = 8u;",
        "const DENOISE_LEVELS: u32 = 5u;",
    ] {
        assert_eq!(
            prelude.lines().filter(|l| l.trim() == zeile).count(),
            1,
            "{zeile:?} fehlt im Prelude"
        );
    }
    assert_eq!(lumen_gpu::NOISE_CLASSES, 8);
    assert_eq!(lumen_gpu::DENOISE_LEVELS, 5);
    assert_eq!(
        codegen_table().len(),
        40,
        "Eintraege in der Codegen-Tabelle"
    );
}

#[test]
fn flag_konstanten_im_prelude() {
    // N5 Ruling 1: die Schalter-Bits von `Params.flags` kommen aus Rust.
    let prelude = wgsl_prelude();
    for (name, wert) in [
        ("FLAG_TONE_CURVE", flag::TONE_CURVE),
        ("FLAG_BYPASS", flag::BYPASS),
        ("FLAG_MASK_EFFECT", flag::MASK_EFFECT),
        ("FLAG_DETAIL", flag::DETAIL),
    ] {
        let zeile = format!("const {name}: u32 = {wert}u;");
        assert_eq!(
            prelude.lines().filter(|l| l.trim() == zeile).count(),
            1,
            "{zeile:?} fehlt im Prelude"
        );
    }
    assert_eq!(
        [
            flag::TONE_CURVE,
            flag::BYPASS,
            flag::MASK_EFFECT,
            flag::DETAIL
        ],
        [1, 2, 4, 8]
    );
    // Der Koerper liest die alten Einzelschalter nicht mehr.
    let code = ohne_kommentare(BODY);
    for alt in [
        "u.bypass",
        "u.tone_curve_active",
        "u.mask_effect_on",
        "u.target_size",
    ] {
        assert!(!code.contains(alt), "{alt} noch im Develop-Koerper");
    }
}

#[test]
fn raster_basis_im_prelude() {
    // N4 Raster-Naht: Rastermasken bekaemen die Plaetze ab RASTER_BASE
    // (= RADIAL_BASE + MAX_RADIAL_MASKS); in N4 ungenutzt, `counts.z` = 0.
    let prelude = wgsl_prelude();
    let zeile = "const RASTER_BASE: u32 = 8u;";
    assert_eq!(
        prelude.lines().filter(|l| l.trim() == zeile).count(),
        1,
        "{zeile:?} fehlt im Prelude"
    );
    assert_eq!(lumen_gpu::RASTER_BASE, lumen_gpu::RADIAL_BASE + 4);
}

/// Bindung 7 (`mask_raster`) im WGSL: `texture_2d_array<f32>`, Gruppe 0.
fn bindung_7_im_wgsl() -> bool {
    let src = develop_wgsl();
    let module = naga::front::wgsl::parse_str(&src).expect("WGSL lesbar");
    module.global_variables.iter().any(|(_, g)| {
        let Some(b) = &g.binding else {
            return false;
        };
        b.group == 0
            && b.binding == 7
            && g.name.as_deref() == Some("mask_raster")
            && matches!(
                module.types[g.ty].inner,
                naga::TypeInner::Image {
                    dim: naga::ImageDimension::D2,
                    arrayed: true,
                    class: naga::ImageClass::Sampled {
                        kind: naga::ScalarKind::Float,
                        multi: false
                    }
                }
            )
    })
}

#[test]
fn bindung_7_im_layout() {
    assert!(bindung_7_im_wgsl(), "mask_raster (Bindung 7) fehlt im WGSL");
    let gpu = golden::gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(
        dev.__layout_bindings(),
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        "Eintraege des Bind-Group-Layouts"
    );
    // Ein Render mit dem gebundenen Platzhalter (1x1x1 R8Unorm, D2Array)
    // laeuft ohne Validierungsfehler, auch auf WARP.
    let img = Rgb16Image {
        width: 4,
        height: 3,
        data: vec![30000; 4 * 3 * 3],
    };
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let out = dev
        .render_to_rgba8(
            gpu,
            &src,
            &DevelopParams::from_adjustments(&Adjustments::new_image()),
        )
        .expect("Rendern");
    let fehler = pollster::block_on(scope.pop());
    assert!(fehler.is_none(), "wgpu-Validierungsfehler: {fehler:?}");
    assert_eq!(out.len(), 4 * 3 * 4);
}

#[test]
fn koerper_ohne_eigene_konstanten() {
    let code = ohne_kommentare(BODY);
    for c in codegen_table() {
        let name = name_of(&c);
        for kw in ["const", "override", "var<private>", "let"] {
            for line in code.lines().map(str::trim) {
                if let Some(rest) = line.strip_prefix(kw) {
                    let ident = rest
                        .trim_start()
                        .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                        .next()
                        .unwrap_or("");
                    assert_ne!(
                        ident, name,
                        "develop.wgsl deklariert {name} selbst: {line:?}"
                    );
                }
            }
        }
    }
    let zeile = |prefix: &str| -> String {
        let hits: Vec<&str> = code
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with(prefix))
            .collect();
        assert_eq!(hits.len(), 1, "{prefix:?}: {} Zeilen", hits.len());
        hits[0].to_string()
    };
    // WGSL `%` auf f32 schneidet ab (Vorzeichen des Dividenden), GLSL `mod`
    // rundet ab: jedes `mod` wird `glsl_mod`, nie `%` (Task 9).
    for (nr, line) in code.lines().enumerate() {
        assert!(
            !line.contains('%'),
            "develop.wgsl Zeile {}: `%` statt glsl_mod: {line:?}",
            nr + 1
        );
    }
    // Eigene Pipeline-Konstanten: der Test-Schalter fuer Stufe 7/7b, die
    // vier Varianten-Schalter (N4, `Variant::overrides`, Detail seit N5
    // Ruling 10) und der Test-Schalter der Detail-Cache-Paritaet (N5
    // Ruling 14).
    let overrides: Vec<&str> = code
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("override"))
        .collect();
    assert_eq!(
        overrides,
        [
            "override HSL_STAGE: bool = true;",
            "override MASK_STAGE: bool = true;",
            "override TCA_STAGE: bool = true;",
            "override LENS_STAGE: bool = true;",
            "override DETAIL_STAGE: bool = true;",
        ],
        "override-Deklarationen im Koerper"
    );
    let temp = zeile("let temp_k =");
    assert!(contains_word(&temp, "TEMP_GAIN"), "{temp:?} ohne TEMP_GAIN");
    let tint = zeile("let tint_k =");
    assert!(contains_word(&tint, "TINT_GAIN"), "{tint:?} ohne TINT_GAIN");
    // Das Modul beginnt mit dem Prelude, danach kommt der Koerper unveraendert.
    // Task 8b: danach genau ein `detail_at` (Hardware-Bilinear als Standard).
    let full = develop_wgsl();
    assert!(full.starts_with(&wgsl_prelude()));
    assert!(full.contains(BODY));
    assert!(full.ends_with(DETAIL_AT_HW));
    assert_eq!(full, develop_wgsl_for(DetailFilter::Hardware));
    let rueckfall = develop_wgsl_for(DetailFilter::Load4);
    assert!(rueckfall.contains(BODY) && rueckfall.ends_with(DETAIL_AT_LOAD4));
}

#[test]
fn detail_rand_im_prelude() {
    // Task 8b (Manuel 1): Rand des erweiterten Detail-Caches aus Rust.
    let zeile = "const DETAIL_BORDER: u32 = 2u;";
    assert_eq!(
        wgsl_prelude().lines().filter(|l| l.trim() == zeile).count(),
        1,
        "{zeile:?} fehlt im Prelude"
    );
    assert_eq!(lumen_gpu::DETAIL_BORDER, 2);
}

#[test]
fn literal_format() {
    assert_eq!(f32_literal(5.0), "5.0");
    let eps = f32_literal(0.00001);
    assert!(eps == "0.00001" || eps == "1e-5", "{eps}");
    assert_eq!(f32_literal(-4.5), "-4.5");
    assert_eq!(f32_literal(0.18), "0.18");
    assert_eq!(f32_literal(-3.0), "-3.0");
    assert_eq!(f32_literal(0.0), "0.0");
    // Kuerzeste Darstellung des f32, nicht des f64.
    assert_eq!(f32_literal(0.1), "0.1");
    assert_eq!(f32_literal(1.0 / 3.0), "0.33333334");
}

#[test]
#[should_panic(expected = "endlich")]
fn literal_lehnt_nan_ab() {
    let _ = f32_literal(f64::NAN);
}

#[test]
fn modul_validiert() {
    let src = develop_wgsl();
    let module = naga::front::wgsl::parse_str(&src)
        .unwrap_or_else(|e| panic!("WGSL nicht lesbar:\n{}", e.emit_to_string(&src)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("WGSL ungueltig:\n{}", e.emit_to_string(&src)));
    // Jede Tabellenkonstante ist im Modul als Konstante sichtbar.
    for c in codegen_table() {
        let name = name_of(&c);
        assert!(
            module
                .constants
                .iter()
                .any(|(_, k)| k.name.as_deref() == Some(name)),
            "{name} fehlt im naga-Modul"
        );
    }
}

/// Text von `fn tone_process_v1` bis zur schliessenden Klammer am Zeilenanfang.
fn pv1_funktion(src: &str) -> &str {
    let start = src
        .find("fn tone_process_v1(")
        .expect("fn tone_process_v1 fehlt");
    let end = src[start..]
        .find("\n}")
        .map(|i| start + i + 2)
        .expect("Ende von tone_process_v1 fehlt");
    &src[start..end]
}

#[test]
fn pv1_block_eingefroren() {
    let full = develop_wgsl();
    let pv1 = pv1_funktion(&full);
    let code = ohne_kommentare(pv1);
    let prelude = wgsl_prelude();
    let genutzt: Vec<&str> = codegen_table()
        .iter()
        .map(name_of)
        .filter(|n| contains_word(&code, n))
        .map(|n| {
            prelude
                .lines()
                .find(|l| l.trim().starts_with(&format!("const {n}:")))
                .unwrap_or_else(|| panic!("{n} fehlt im Prelude"))
        })
        .collect();
    let mut text = String::from("// Prelude-Zeilen, die tone_process_v1 nutzt:\n");
    if genutzt.is_empty() {
        text.push_str("// (keine)\n");
    }
    for l in genutzt {
        text.push_str(l);
        text.push('\n');
    }
    text.push_str(pv1);
    text.push('\n');
    insta::assert_snapshot!("pv1_block", text);
}

/// naga-Pruefung eines vollstaendigen Moduls.
fn validiere(src: &str) -> naga::Module {
    let module = naga::front::wgsl::parse_str(src)
        .unwrap_or_else(|e| panic!("WGSL nicht lesbar:\n{}", e.emit_to_string(src)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("WGSL ungueltig:\n{}", e.emit_to_string(src)));
    module
}

#[test]
fn mask_effect_modul_gueltig() {
    let src = mask_effect_wgsl();
    let module = validiere(&src);
    let eintraege: Vec<_> = module
        .entry_points
        .iter()
        .map(|e| (e.name.as_str(), e.stage))
        .collect();
    assert_eq!(
        eintraege,
        [
            ("vs_main", naga::ShaderStage::Vertex),
            ("fs_mask", naga::ShaderStage::Fragment)
        ]
    );
    // Gleiches Prelude wie Develop (Masken-Plaetze aus lumen-core).
    assert!(src.starts_with(&wgsl_prelude()));
}

#[test]
fn develop_ohne_masken_schleifen() {
    let code = ohne_kommentare(&develop_wgsl());
    assert!(
        code.contains("textureLoad(mask_effect"),
        "Develop liest die Masken-Wirkung nicht"
    );
    assert!(
        !code.contains("masks.slots"),
        "Develop rechnet die Masken noch selbst"
    );
    let maske = ohne_kommentare(&mask_effect_wgsl());
    assert!(maske.contains("masks.slots"), "Masken-Pass ohne Masken");
    assert!(
        !maske.contains("mask_effect"),
        "Masken-Pass liest seine eigene Ausgabe"
    );
}

#[test]
fn develop_liest_masken_puffer_nicht() {
    // E3 (a): ob die Wirkungs-Textur gebunden ist, sagt das Bit
    // `FLAG_MASK_EFFECT` in `u.flags` (N5 Ruling 1); Develop liest Bindung 6 nicht.
    let code = ohne_kommentare(BODY);
    assert!(
        !code.contains("masks."),
        "Develop liest noch den Masken-Puffer"
    );
    assert!(
        code.contains("u.flags & FLAG_MASK_EFFECT"),
        "Develop prueft den Schalter nicht"
    );
}

/// Zeilen `@group(0) @binding(n) ...` eines Moduls.
fn bindungs_zeile(src: &str, n: u32) -> Option<String> {
    let prefix = format!("@group(0) @binding({n})");
    let hits: Vec<&str> = src
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(&prefix))
        .collect();
    assert!(hits.len() <= 1, "Bindung {n} mehrfach: {hits:?}");
    hits.first().map(|l| (*l).to_owned())
}

/// Text von `@vertex` bis zur schliessenden Klammer am Zeilenanfang.
fn vertex_block(src: &str) -> &str {
    let start = src.find("@vertex").expect("@vertex fehlt");
    let end = src[start..]
        .find("\n}")
        .map(|i| start + i + 2)
        .expect("Ende von vs_main fehlt");
    &src[start..end]
}

#[test]
fn deklarationen_geteilt() {
    let dev = develop_wgsl();
    let maske = mask_effect_wgsl();
    for n in [2, 5, 6, 7] {
        let a = bindungs_zeile(&dev, n).unwrap_or_else(|| panic!("Develop ohne Bindung {n}"));
        let b = bindungs_zeile(&maske, n).unwrap_or_else(|| panic!("Masken-Pass ohne Bindung {n}"));
        assert_eq!(a, b, "Bindung {n}");
    }
    for n in [0, 1, 3, 4, 8, 9] {
        assert!(
            bindungs_zeile(&maske, n).is_none(),
            "Masken-Pass deklariert Bindung {n}"
        );
    }
    assert!(bindungs_zeile(&dev, 8).is_some(), "Develop ohne Bindung 8");
    assert_eq!(vertex_block(&dev), vertex_block(&maske), "vs_main");
    for name in [
        "struct Geo {",
        "struct MaskSlot {",
        "struct Masks {",
        "struct VsOut {",
    ] {
        assert_eq!(dev.matches(name).count(), 1, "{name} in Develop");
        assert_eq!(maske.matches(name).count(), 1, "{name} im Masken-Pass");
    }
}

#[test]
fn detail_cache_modul_gueltig() {
    let src = detail_cache_wgsl();
    let module = validiere(&src);
    let eintraege: Vec<_> = module
        .entry_points
        .iter()
        .map(|e| (e.name.as_str(), e.stage))
        .collect();
    assert_eq!(
        eintraege,
        [
            ("vs_detail", naga::ShaderStage::Vertex),
            ("fs_detail", naga::ShaderStage::Fragment)
        ]
    );
    assert!(src.starts_with(&wgsl_prelude()));
    // Nur Bindung 0 (Eingangstextur), per textureLoad ohne Sampler.
    let code = ohne_kommentare(&src);
    assert!(bindungs_zeile(&src, 0).is_some(), "Bindung 0 fehlt");
    for n in 1..=9 {
        assert!(
            bindungs_zeile(&src, n).is_none(),
            "Bindung {n} im Detail-Pass"
        );
    }
    assert!(
        code.contains("textureLoad("),
        "Detail-Pass ohne textureLoad"
    );
    assert!(!code.contains("textureSample"), "Detail-Pass sampelt");
    // Gewichte exp(-r²/4.5) wie shaders.ts:408-418, Luminanz Rec.709.
    assert!(code.contains("/ 4.5"), "Gauss-Gewichte");
    // Erweiterter Cache (Task 8b): Ausgabetexel minus DETAIL_BORDER.
    assert!(
        code.contains("- i32(DETAIL_BORDER)"),
        "Detail-Pass ohne Rand-Verschiebung"
    );
    assert!(code.contains("0.2126") && code.contains("0.7152") && code.contains("0.0722"));
}

#[test]
fn develop_liest_bindung_9() {
    for weg in [DetailFilter::Hardware, DetailFilter::Load4] {
        let src = develop_wgsl_for(weg);
        let zeile = bindungs_zeile(&src, 9).expect("Develop ohne Bindung 9");
        assert!(
            zeile.contains("detail_cache") && zeile.contains("texture_2d<f32>"),
            "{zeile}"
        );
        let module = validiere(&src);
        assert!(
            module.global_variables.iter().any(|(_, g)| {
                g.binding
                    .as_ref()
                    .is_some_and(|b| b.group == 0 && b.binding == 9)
                    && g.name.as_deref() == Some("detail_cache")
            }),
            "{weg:?}: detail_cache nicht im Modul"
        );
        assert_eq!(
            ohne_kommentare(&src).matches("fn detail_at(").count(),
            1,
            "{weg:?}: genau ein detail_at"
        );
    }
    let code = ohne_kommentare(BODY);
    // Task 8b (Manuel 1): kein Randband und kein direkter Pfad mehr im Koerper.
    assert!(
        !code.contains("fn detail_at("),
        "detail_at kommt per Codegen"
    );
    assert_eq!(code.matches("detail_at(win_uv(src_uv))").count(), 1);
    for alt in ["DETAIL_DIRECT", "detail_direkt", "bilinear_load", "rand"] {
        assert!(
            !code
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|w| w == alt),
            "{alt} noch im Develop-Koerper"
        );
    }
    assert!(
        code.contains("u.flags & FLAG_DETAIL"),
        "Develop prueft den Detail-Schalter nicht"
    );
    // Hardware: genau ein Sample des Caches mit dem Develop-Sampler.
    let hw = ohne_kommentare(DETAIL_AT_HW);
    assert_eq!(
        hw.matches("textureSampleLevel(detail_cache, src_sampler")
            .count(),
        1,
        "Hardware-Weg: ein textureSampleLevel"
    );
    assert!(!hw.contains("textureLoad"), "Hardware-Weg ohne textureLoad");
    assert!(hw.contains("DETAIL_BORDER"), "Hardware-Weg ohne Rand");
    // Rueckfall: eigene bilineare Interpolation aus 4 textureLoad.
    let l4 = ohne_kommentare(DETAIL_AT_LOAD4);
    assert!(l4.contains("bilinear_load(detail_cache"));
    assert_eq!(l4.matches("textureLoad(t,").count(), 4, "4 textureLoad");
    assert!(!l4.contains("textureSample"), "Rueckfall sampelt nicht");
    assert!(l4.contains("DETAIL_BORDER"), "Rueckfall ohne Rand");
}

#[test]
fn denoise_modul_gueltig() {
    let src = denoise_wgsl();
    let module = validiere(&src);
    let eintraege: Vec<_> = module
        .entry_points
        .iter()
        .map(|e| (e.name.as_str(), e.stage))
        .collect();
    assert_eq!(
        eintraege,
        [
            ("vs_denoise", naga::ShaderStage::Vertex),
            ("fs_h1", naga::ShaderStage::Fragment),
            ("fs_h", naga::ShaderStage::Fragment),
            ("fs_v1", naga::ShaderStage::Fragment),
            ("fs_v", naga::ShaderStage::Fragment),
            ("fs_compose", naga::ShaderStage::Fragment),
        ]
    );
    assert!(src.starts_with(&wgsl_prelude()));
    // Bindungen 0..=3: Stufen-Uniform und drei Texturen, nur textureLoad.
    for n in 0..=3 {
        assert!(bindungs_zeile(&src, n).is_some(), "Bindung {n} fehlt");
    }
    for n in 4..=9 {
        assert!(
            bindungs_zeile(&src, n).is_none(),
            "Bindung {n} im Entrauschen"
        );
    }
    let code = ohne_kommentare(&src);
    assert!(!code.contains("textureSample"), "Entrauschen sampelt");
    assert!(
        code.contains("array<vec4<f32>, NOISE_CLASSES>"),
        "Stufentabelle"
    );
    // fs_v1 schreibt drei Farbziele (c_1, d_1', Y(c_1)), fs_v zwei.
    let ziele = |name: &str| {
        let ep = module
            .entry_points
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("{name} fehlt"));
        let ty = ep
            .function
            .result
            .as_ref()
            .map(|r| &module.types[r.ty].inner);
        match ty {
            Some(naga::TypeInner::Struct { members, .. }) => members.len(),
            Some(_) => 1,
            None => 0,
        }
    };
    assert_eq!(ziele("fs_v1"), 3);
    assert_eq!(ziele("fs_v"), 2);
    assert_eq!(ziele("fs_h"), 1);
    assert_eq!(ziele("fs_compose"), 1);
}
