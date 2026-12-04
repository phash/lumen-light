//! CPU-Port des Web-Bilaterals (`frontend/src/editor/shaders.ts:259-281`)
//! als Vergleich: 3x3, Tonal-Sigma `0.05 + (1 - nr) * 0.3`, raeumlich Mitte
//! 1 / Kante 0.5 / Diagonale 0.25, Nachbarn mit CLAMP_TO_EDGE an
//! Texelmitten, Ergebnis `mix(src, denoised, nr)`. Rechnet auf den
//! sRGB-kodierten Werten wie das GLSL (`luminance` = Rec.709 auf sRGB).

use crate::starlet::Img;

fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

pub fn bilateral_cpu(img: &Img, nr: f32) -> Img {
    if nr <= 0.001 {
        return img.clone();
    }
    let tonal = 0.05 + (1.0 - nr) * 0.3;
    let mut px = Vec::with_capacity(img.px.len());
    for y in 0..img.h as isize {
        for x in 0..img.w as isize {
            let src = img.at(x, y);
            let ls = luminance(src);
            let mut sum = [0.0f32; 3];
            let mut wsum = 0.0f32;
            for oy in -1..=1isize {
                for ox in -1..=1isize {
                    let sn = img.at(x + ox, y + oy);
                    let dl = luminance(sn) - ls;
                    let wt = (-(dl * dl) / (tonal * tonal)).exp();
                    let wsx = if ox == 0 { 1.0 } else { 0.5 };
                    let wsy = if oy == 0 { 1.0 } else { 0.5 };
                    let w = wt * wsx * wsy;
                    for i in 0..3 {
                        sum[i] += sn[i] * w;
                    }
                    wsum += w;
                }
            }
            let d = wsum.max(1e-4);
            px.push([
                src[0] + (sum[0] / d - src[0]) * nr,
                src[1] + (sum[1] / d - src[1]) * nr,
                src[2] + (sum[2] / d - src[2]) * nr,
            ]);
        }
    }
    Img {
        w: img.w,
        h: img.h,
        px,
    }
}
