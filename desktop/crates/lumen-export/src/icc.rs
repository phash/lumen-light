//! Eingebettetes sRGB-Profil (ICC v2, Matrix/TRC, 456 Byte).
//! Quelle und Lizenz (CC0): `assets/LICENSE-icc.txt`.

pub const SRGB_ICC: &[u8] = include_bytes!("../assets/sRGB-v2-micro.icc");
