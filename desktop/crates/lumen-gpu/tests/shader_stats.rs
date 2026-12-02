//! Shader-Statistik fuer `scripts/shader-stats.sh` (N4-Plan „How tests run“,
//! `STATS`): baut genau die Develop-Pipeline der Variante aus
//! `LUMEN_SHADER_VARIANT` und rendert einen Frame. Mit `INTEL_DEBUG=fs` und
//! `MESA_SHADER_CACHE_DISABLE=true` gibt anv dabei Befehlszahl, SIMD-Breiten
//! und Spills/Fills von `fs_main` auf stderr aus. Ignoriert: laeuft nur ueber
//! das Skript, je Variante ein eigener Prozess.
//!
//! Task 1 kennt nur `n3` (der Shader von heute, ohne Override-Konstanten).

use lumen_core::adjustments::Adjustments;
use lumen_gpu::{DevelopParams, Developer, Gpu, SourceTexture};
use lumen_raw::Rgb16Image;

/// Varianten, die dieser Stand bauen kann.
const VARIANTEN: [&str; 1] = ["n3"];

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
        VARIANTEN.contains(&variante.as_str()),
        "unbekannte Variante {variante:?} (erlaubt: {VARIANTEN:?})"
    );
    let gpu = Gpu::headless().expect("GPU fuer die Shader-Statistik noetig");
    eprintln!(
        "[stats] Adapter {} ({:?}, Treiber {} {}), Variante {variante}",
        gpu.adapter_info.name,
        gpu.adapter_info.backend,
        gpu.adapter_info.driver,
        gpu.adapter_info.driver_info
    );
    // Rgba8Unorm = Readback-Format: genau eine Pipeline (keine zweite fuer
    // `render_to_rgba8`).
    let dev = Developer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    let img = verlauf(64, 48);
    let src = SourceTexture::upload(&gpu, &img).expect("Upload");
    let p = DevelopParams::from_adjustments(&Adjustments::new_image());
    let out = dev.render_to_rgba8(&gpu, &src, &p).expect("Rendern");
    assert_eq!(out.len(), 64 * 48 * 4);
}
