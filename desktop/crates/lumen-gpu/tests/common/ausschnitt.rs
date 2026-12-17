//! Ausschnitt und Einsetzen fuer Kachel-Tests (Abschluss-Review R1 gpu-raw:
//! vorher je eine Kopie in `zoom_tile.rs`, `source_upload.rs`,
//! `render_ref.rs` und `sharpness_overlay.rs`). Einbinden per
//! `#[path = "common/ausschnitt.rs"] mod ausschnitt;`.
//!
//! Fenster `f = [x, y, w, h]` muessen ganz im Bild liegen (sonst Panik
//! beim Slicen, gewollt: ein Testfehler).

#![allow(dead_code)]

use lumen_raw::Rgb16Image;

/// RGB16-Ausschnitt `f` (x, y, w, h).
pub fn ausschnitt_rgb16(img: &Rgb16Image, f: [u32; 4]) -> Rgb16Image {
    Rgb16Image {
        width: f[2],
        height: f[3],
        data: ausschnitt_kanaele(&img.data, img.width, f, 3),
    }
}

/// Setzt die RGB16-Kachel `k` an `t` in eine Kopie von `ganz`
/// (Naht-Pruefung).
pub fn einsetzen_rgb16(ganz: &Rgb16Image, t: [u32; 4], k: &Rgb16Image) -> Rgb16Image {
    assert_eq!([k.width, k.height], [t[2], t[3]], "Kachelgroesse");
    let mut out = ganz.clone();
    einsetzen_kanaele(&mut out.data, ganz.width, t, &k.data, 3);
    out
}

/// RGBA8-Ausschnitt `f` eines Bildes der Breite `w`.
pub fn ausschnitt_rgba8(img: &[u8], w: u32, f: [u32; 4]) -> Vec<u8> {
    ausschnitt_kanaele(img, w, f, 4)
}

/// Setzt die RGBA8-Kachel `k` an `t` in eine Kopie von `ganz` (Breite `w`).
pub fn einsetzen_rgba8(ganz: &[u8], w: u32, t: [u32; 4], k: &[u8]) -> Vec<u8> {
    let mut out = ganz.to_vec();
    einsetzen_kanaele(&mut out, w, t, k, 4);
    out
}

fn ausschnitt_kanaele<T: Copy>(img: &[T], w: u32, f: [u32; 4], kanaele: usize) -> Vec<T> {
    let zeile = f[2] as usize * kanaele;
    let mut out = Vec::with_capacity(zeile * f[3] as usize);
    for y in f[1] as usize..(f[1] + f[3]) as usize {
        let s = (y * w as usize + f[0] as usize) * kanaele;
        out.extend_from_slice(&img[s..s + zeile]);
    }
    out
}

fn einsetzen_kanaele<T: Copy>(ganz: &mut [T], w: u32, t: [u32; 4], k: &[T], kanaele: usize) {
    let zeile = t[2] as usize * kanaele;
    assert_eq!(k.len(), zeile * t[3] as usize, "Kachellaenge");
    for j in 0..t[3] as usize {
        let d = ((t[1] as usize + j) * w as usize + t[0] as usize) * kanaele;
        ganz[d..d + zeile].copy_from_slice(&k[j * zeile..(j + 1) * zeile]);
    }
}
