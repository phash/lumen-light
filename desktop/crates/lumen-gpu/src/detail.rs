//! Detail-Cache (N5 Task 3, Spec „Detail-Cache“, Manuel 3).
//!
//! Schaerfen (7d) und lokaler Kontrast (7e) brauchen je Pixel die Nachbarn
//! der Quelle: `avg4` (4 Taps) und `gauss5x5(Y)` (25 Taps). Beides sind
//! lineare Filter mit Offsets in ganzen Texeln; im Bildinneren gilt darum
//! `filter(bilinear(quelle)) == bilinear(filter an Texelmitten)`. Ein Pass
//! (`detail-cache`, `shaders/detail_cache.wgsl`) schreibt einmal je Quelle
//! `rgb = avg4`, `a = gauss5x5(Y)` als `Rgba32Float` in Quellgroesse; Develop
//! interpoliert selbst (4 `textureLoad`) und rechnet im Randband direkt aus
//! der Quelle. Gerendert wird nur bei einem Cache-Fehlschlag: der Schluessel
//! `DetailKey` enthaelt nur die Eingangstextur (Quell-ID) und ihre Groesse,
//! keinen Regler.

use crate::device::SourceTexture;
use crate::lru::CacheKey;
use crate::params::{DevelopParams, detail_active};

/// Format des Detail-Caches (Manuel 3: f32, eigene bilineare Interpolation,
/// keine Abhaengigkeit von `FLOAT32_FILTERABLE`).
pub const DETAIL_CACHE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// Textur, aus der der Detail-Cache gerechnet wird. Ab Task 6 kommt das
/// Entrauschen-Ergebnis dazu (`Denoised`).
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum DetailInput {
    /// Die Quelltextur mit dieser `SourceTexture::id`.
    Source(u64),
}

/// Alles, wovon der Detail-Cache abhaengt.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct DetailKey {
    input: DetailInput,
    /// Quellgroesse `[w, h]` (= Groesse des Caches).
    size: [u32; 2],
}

/// `true`, wenn ein Render mit `p` den Detail-Cache braucht: Schaerfen
/// oder lokaler Kontrast aktiv (`detail_active`) und kein Bypass. Gleiche
/// Bedingung fuer den Schluessel und das Varianten-Bit (`Variant::for_render`).
pub(crate) fn detail_noetig(p: &DevelopParams) -> bool {
    !p.bypass && detail_active(&p.adjustments)
}

impl DetailKey {
    /// `None` bei Bypass oder ohne aktive Detail-Stufe (`detail_active`);
    /// dann laeuft kein Pass und Develop liest den Platzhalter nicht.
    pub(crate) fn new(p: &DevelopParams, src: &SourceTexture) -> Option<DetailKey> {
        Self::for_source(p, src.id, [src.width, src.height])
    }

    /// Wie `new`, mit Quell-ID und -Groesse statt der Textur.
    pub(crate) fn for_source(p: &DevelopParams, id: u64, size: [u32; 2]) -> Option<DetailKey> {
        if !detail_noetig(p) {
            return None;
        }
        Some(DetailKey {
            input: DetailInput::Source(id),
            size,
        })
    }
}

impl CacheKey for DetailKey {
    fn size(&self) -> [u32; 2] {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_sets;
    use crate::params::Geometry;
    use lumen_core::adjustments::{Adjustments, HslAdjustments, HslChannel, ToneCurve};
    use lumen_core::lens::LensCorrection;
    use lumen_core::transform::CropRect;

    const ID: u64 = 7;
    const SIZE: [u32; 2] = [512, 341];

    fn mit(f: impl FnOnce(&mut Adjustments)) -> DevelopParams {
        let mut a = Adjustments::new_image();
        f(&mut a);
        DevelopParams::from_adjustments(&a)
    }

    fn schaerfe(s: f64) -> DevelopParams {
        mit(|a| a.sharpness = s)
    }

    #[test]
    fn schluessel_none_ohne_detail() {
        let n3 = DevelopParams::from_adjustments(&Adjustments::new_image());
        assert_eq!(DetailKey::for_source(&n3, ID, SIZE), None, "N3-Set");
        assert_eq!(
            DetailKey::for_source(&schaerfe(0.001), ID, SIZE),
            None,
            "Schwelle"
        );
        assert_eq!(
            DetailKey::for_source(&mit(|a| a.local_contrast = -0.001), ID, SIZE),
            None,
            "Schwelle lokaler Kontrast"
        );
        assert_eq!(
            DetailKey::for_source(&schaerfe(0.8).with_bypass(true), ID, SIZE),
            None,
            "Bypass"
        );
        assert!(DetailKey::for_source(&schaerfe(0.0011), ID, SIZE).is_some());
        assert!(DetailKey::for_source(&mit(|a| a.local_contrast = -0.0011), ID, SIZE).is_some());
    }

    #[test]
    fn schluessel_ignoriert_andere_regler() {
        let basis = DetailKey::for_source(&schaerfe(0.3), ID, SIZE).expect("Schluessel");
        let mut hsl = HslAdjustments::default();
        hsl.hue.set(HslChannel::Red, 0.4);
        let mut p = mit(|a| {
            a.sharpness = 0.9;
            a.exposure = 1.2;
            a.contrast = -0.3;
            a.local_contrast = 0.5;
            a.hsl = Some(hsl);
            a.tone_curve = Some(ToneCurve::identity());
        });
        p = frame_sets::frame_edit(p);
        p = p.clone().with_geometry(Geometry {
            crop: CropRect {
                x0: 0.1,
                y0: 0.2,
                x1: 0.9,
                y1: 0.7,
            },
            straighten_angle: 0.1,
            lens: LensCorrection {
                distortion: -0.4,
                vignette: 0.3,
                tca_r: 0.5,
                tca_b: -0.5,
            },
        });
        assert!(!p.masks.is_empty(), "frame_edit hat Masken");
        assert_eq!(DetailKey::for_source(&p, ID, SIZE), Some(basis));
    }

    #[test]
    fn schluessel_aendert_sich() {
        let basis = DetailKey::for_source(&schaerfe(0.5), ID, SIZE).expect("Schluessel");
        let andere_quelle = DetailKey::for_source(&schaerfe(0.5), ID + 1, SIZE);
        let andere_groesse = DetailKey::for_source(&schaerfe(0.5), ID, [256, 170]);
        assert_ne!(andere_quelle, Some(basis.clone()), "andere Quell-ID");
        assert_ne!(andere_groesse, Some(basis.clone()), "andere Groesse");
        assert_ne!(andere_quelle, andere_groesse);
        assert_eq!(basis.size(), SIZE);
    }
}
