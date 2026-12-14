//! Shader-Statistik fuer `scripts/shader-stats.sh` (N4-Plan „How tests run“,
//! `STATS`): baut genau die Develop-Pipeline der Variante aus
//! `LUMEN_SHADER_VARIANT` und rendert einen Frame. Mit `INTEL_DEBUG=fs` und
//! `MESA_SHADER_CACHE_DISABLE=true` gibt anv dabei Befehlszahl, SIMD-Breiten
//! und Spills/Fills von `fs_main` auf stderr aus. Ignoriert: laeuft nur ueber
//! das Skript, je Variante ein eigener Prozess.
//!
//! Varianten (N4 Task 2, Stufe 5 in Task 9): `uber`, `plain` (alles aus,
//! auch die Linse), `lens` (nur Linse), `masks` (Masken + Linse, die
//! FRAME_EDIT-Variante), `masks-ohne-linse`, `tca` (TCA + Linse), `detail`
//! (nur Detail, N5 Task 3) ueber `Developer::__with_variant`; `codegen-plain` = derselbe Quelltext, aber
//! `MASK_STAGE`/`TCA_STAGE`/`LENS_STAGE`/`DETAIL_STAGE` als `const ... = false;` statt `override`
//! (Builder-Ruling 5: Kosten des Override-Mechanismus). `n3` (der Shader
//! vor N4) gibt es nicht mehr; seine Zahl aus Task 1 (390 Befehle SIMD16)
//! bleibt die Referenz im Ledger. `mask-effect` (N4 Task 10) baut nur die
//! Pipeline des Masken-Passes (`fs_mask`), keine Develop-Pipeline; die
//! Develop-Varianten bauen umgekehrt den Masken-Pass nicht (er entsteht in
//! den Test-Konstruktoren erst beim ersten Masken-Render). `detail-cache`
//! (N5 Task 3) baut ebenso nur die Pipeline des Detail-Cache-Passes
//! (`fs_detail`); der Develop-Render mit neutralen Reglern loest keinen
//! Detail-Pass aus. `denoise` (N5 Task 6) baut nur die fuenf Pipelines des
//! Entrauschen-Vorpasses (`fs_h1`, `fs_h`, `fs_v1`, `fs_v`, `fs_compose`).
//! Seit N7 Task 1 auch jede der 16 Develop-Varianten ueber ihr Label
//! (`Variant::label`, z. B. `develop-m1-t0-l1-d1`).

use lumen_core::adjustments::Adjustments;
use lumen_gpu::shader::develop_wgsl;
use lumen_gpu::{
    __build_denoise_pipelines, __build_detail_cache_pipeline, __build_mask_effect_pipeline,
    DevelopParams, Developer, Gpu, SourceTexture, Variant,
};
use lumen_raw::Rgb16Image;

/// Varianten, die dieser Stand bauen kann.
const VARIANTEN: [&str; 11] = [
    "uber",
    "plain",
    "lens",
    "masks",
    "masks-ohne-linse",
    "tca",
    "detail",
    "codegen-plain",
    "mask-effect",
    "detail-cache",
    "denoise",
];

/// `develop_wgsl()` mit allen Varianten-Schaltern als Konstante `false`.
fn codegen_plain() -> String {
    let src = develop_wgsl();
    let mut out = src.clone();
    for name in ["MASK_STAGE", "TCA_STAGE", "LENS_STAGE", "DETAIL_STAGE"] {
        let alt = format!("override {name}: bool = true;");
        assert_eq!(src.matches(&alt).count(), 1, "{alt} fehlt im Shader");
        out = out.replace(&alt, &format!("const {name}: bool = false;"));
    }
    out
}

/// Variante zum Label (`Variant::label`, N4/N5-Pipeline-Labels).
fn variante_aus_label(label: &str) -> Option<Variant> {
    Variant::ALL.into_iter().find(|v| v.label() == label)
}

/// Genau eine Develop-Pipeline der Variante `name`.
fn developer(gpu: &Gpu, name: &str) -> Developer {
    let v = |masks, tca, lens, detail| {
        Developer::__with_variant(
            gpu,
            Variant {
                masks,
                tca,
                lens,
                detail,
            },
        )
    };
    match name {
        "uber" => v(true, true, true, true),
        "plain" => v(false, false, false, false),
        "lens" => v(false, false, true, false),
        "masks" => v(true, false, true, false),
        "masks-ohne-linse" => v(true, false, false, false),
        "tca" => v(false, true, true, false),
        "detail" => v(false, false, false, true),
        "codegen-plain" => Developer::__from_wgsl(gpu, &codegen_plain()),
        // N7 Task 1: jede der 16 Varianten ueber ihr Label
        // (`Variant::label`, z. B. `develop-m1-t0-l1-d1`).
        other => match variante_aus_label(other) {
            Some(v) => Developer::__with_variant(gpu, v),
            None => panic!("unbekannte Variante {other:?}"),
        },
    }
}

/// Kleines Verlaufsbild; die Statistik haengt nicht von der Groesse ab.
fn verlauf(w: u32, h: u32) -> Rgb16Image {
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            data.push((x * 65535 / (w - 1)) as u16);
            data.push((y * 65535 / (h - 1)) as u16);
            data.push(((x + y) * 65535 / (w + h - 2)) as u16);
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

#[test]
#[ignore = "nur ueber scripts/shader-stats.sh (INTEL_DEBUG=fs)"]
fn develop_pipeline_einer_variante() {
    let variante = std::env::var("LUMEN_SHADER_VARIANT")
        .unwrap_or_else(|_| panic!("LUMEN_SHADER_VARIANT fehlt (erlaubt: {VARIANTEN:?})"));
    assert!(
        VARIANTEN.contains(&variante.as_str()) || variante_aus_label(&variante).is_some(),
        "unbekannte Variante {variante:?} (erlaubt: {VARIANTEN:?} oder ein Variant::label)"
    );
    let gpu = Gpu::headless().expect("GPU fuer die Shader-Statistik noetig");
    eprintln!(
        "[stats] Adapter {} ({:?}, Treiber {} {}), Variante {variante}",
        gpu.adapter_info.name,
        gpu.adapter_info.backend,
        gpu.adapter_info.driver,
        gpu.adapter_info.driver_info
    );
    if variante == "mask-effect" {
        // Nur der Masken-Pass: anv uebersetzt beim Anlegen der Pipeline.
        let _ = __build_mask_effect_pipeline(&gpu);
        return;
    }
    if variante == "denoise" {
        // Nur der Entrauschen-Vorpass (N5 Task 6).
        __build_denoise_pipelines(&gpu);
        return;
    }
    if variante == "detail-cache" {
        // Nur der Detail-Cache-Pass (N5 Task 3).
        let _ = __build_detail_cache_pipeline(&gpu);
        return;
    }
    // Readback-Format (Rgba8Unorm): genau eine Pipeline, keine zweite fuer
    // `render_to_rgba8`.
    let dev = developer(&gpu, &variante);
    let img = verlauf(64, 48);
    let src = SourceTexture::upload(&gpu, &img).expect("Upload");
    let p = DevelopParams::from_adjustments(&Adjustments::new_image());
    let out = dev.render_to_rgba8(&gpu, &src, &p).expect("Rendern");
    assert_eq!(out.len(), 64 * 48 * 4);
}
