//! Bypass-Flag im Uniform: der Shader gibt die Quelle zurueck, an der
//! GLSL-Stelle `shaders.ts:283` (`if (u_bypass > 0.5) { outColor = src; }`).
//! In N3 sind Linse, TCA und Rauschminderung davor noch neutral, Bypass ist
//! damit das unbearbeitete Quellbild.

#[path = "common/golden.rs"]
mod golden;

use std::mem::{offset_of, size_of};

use golden::{golden_root, gpu_fuer_test, load_sets, read_source};
use lumen_core::adjustments::Adjustments;
use lumen_gpu::{DevelopParams, Developer, SourceTexture, Uniforms, flag};

fn set_adjustments(id: &str) -> Adjustments {
    load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt in sets.json"))
        .adjustments
}

#[test]
fn bypass_ist_quelle() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let img = read_source(&golden_root().join("Nikon_D7100"));
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let p = DevelopParams::from_adjustments(&set_adjustments("combo-pv2")).with_bypass(true);
    assert!(p.bypass);
    let out = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    assert_eq!(out.len(), img.data.len() / 3 * 4);
    let mut max = 0u8;
    for (px, quelle) in out
        .as_chunks::<4>()
        .0
        .iter()
        .zip(img.data.as_chunks::<3>().0)
    {
        for k in 0..3 {
            let erwartet = (quelle[k] >> 8) as u8;
            max = max.max(px[k].abs_diff(erwartet));
        }
        assert_eq!(px[3], 255, "Alpha der Quelle ist 1");
    }
    eprintln!("Bypass gegen Quelle: max Abweichung {max}/255");
    assert!(max <= 1, "Bypass weicht um {max}/255 von der Quelle ab");
}

#[test]
fn bypass_ignoriert_kurve_und_hsl() {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let img = read_source(&golden_root().join("Nikon_D7100"));
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let rendere = |id: &str| {
        let a = set_adjustments(id);
        dev.render_to_rgba8(
            gpu,
            &src,
            &DevelopParams::from_adjustments(&a).with_bypass(true),
        )
        .expect("Rendern")
    };
    let basis = rendere("combo-pv2");
    let kurve = rendere("curve-s");
    let hsl = rendere("hsl-mix");
    assert!(basis == kurve, "curve-s mit Bypass weicht ab");
    assert!(basis == hsl, "hsl-mix mit Bypass weicht ab");
    // Ohne Bypass muss sich die Kurve auswirken, sonst prueft der Test nichts.
    let ohne = dev
        .render_to_rgba8(
            gpu,
            &src,
            &DevelopParams::from_adjustments(&set_adjustments("curve-s")),
        )
        .expect("Rendern");
    assert!(ohne != kurve, "curve-s ohne Bypass gleicht der Quelle");
}

#[test]
fn layout_160() {
    assert_eq!(size_of::<Uniforms>(), 160);
    // N5 Ruling 1: Schalter als Bitfeld an 44, Detail-Regler an 48..56.
    assert_eq!(offset_of!(Uniforms, flags), 44);
    assert_eq!(offset_of!(Uniforms, highlight_recovery), 48);
    assert_eq!(offset_of!(Uniforms, hsl_hue), 64);
}

#[test]
fn bypass_landet_im_uniform() {
    let a = Adjustments::new_image();
    let aus = DevelopParams::from_adjustments(&a);
    assert!(!aus.bypass, "from_adjustments setzt bypass = false");
    assert_eq!(Uniforms::new(&aus).flags & flag::BYPASS, 0);
    let an = aus.clone().with_bypass(true);
    assert_eq!(Uniforms::new(&an).flags & flag::BYPASS, flag::BYPASS);
    assert_eq!(an.adjustments, aus.adjustments, "Regler bleiben");
    assert_eq!(an.with_bypass(false), aus);
}
