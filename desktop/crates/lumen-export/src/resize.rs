//! Verkleinern fuer den Export: Box bis hoechstens 2x Ziel, dann Lanczos3.

use std::borrow::Cow;

use image::imageops::{FilterType, resize};
use image::{ImageBuffer, Rgb};
use lumen_raw::{Rgb16Image, box_downscale};

use crate::options::Size;

/// Skaliert auf die lange Kante `Size::LongEdge(n)`; nie hoch, `Original` unveraendert.
///
/// Lanczos3 rechnet auf den sRGB-kodierten Werten (nicht linear, Spec E5).
pub fn resize_to(img: &Rgb16Image, size: Size) -> Cow<'_, Rgb16Image> {
    let Size::LongEdge(n) = size else {
        return Cow::Borrowed(img);
    };
    let long = img.width.max(img.height);
    if n == 0 || n >= long {
        return Cow::Borrowed(img);
    }
    let (tw, th) = if img.width >= img.height {
        (n, scaled(img.height, n, long))
    } else {
        (scaled(img.width, n, long), n)
    };
    // Box-Vorstufe nur wenn mehr als 2x zu verkleinern ist (Aliasing, Zeit).
    let pre;
    let src: &Rgb16Image = if long > n.saturating_mul(2) {
        pre = box_downscale(img, n * 2);
        &pre
    } else {
        img
    };
    let buf = ImageBuffer::<Rgb<u16>, &[u16]>::from_raw(src.width, src.height, &src.data[..])
        .expect("Puffergroesse passt");
    let out = resize(&buf, tw, th, FilterType::Lanczos3);
    Cow::Owned(Rgb16Image {
        width: tw,
        height: th,
        data: out.into_raw(),
    })
}

/// `short * n / long`, gerundet, mindestens 1.
fn scaled(short: u32, n: u32, long: u32) -> u32 {
    ((f64::from(short) * f64::from(n) / f64::from(long)).round() as u32).max(1)
}
