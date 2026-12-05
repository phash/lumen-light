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
//! keinen Regler. Seit Task 6 ist die Eingangstextur bei aktivem
//! Entrauschen `denoised` (Schluessel `DetailInput::Denoised`).

use crate::denoise::DenoiseKey;
use crate::device::SourceTexture;
use crate::lru::CacheKey;
use crate::params::{DevelopParams, detail_active};

/// Format des Detail-Caches (Manuel 3: f32, eigene bilineare Interpolation,
/// keine Abhaengigkeit von `FLOAT32_FILTERABLE`).
pub const DETAIL_CACHE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// Textur, aus der der Detail-Cache gerechnet wird: die Quelle oder (seit
/// Task 6) das Entrauschen-Ergebnis `denoised` mit diesem Schluessel.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum DetailInput {
    /// Die Quelltextur mit dieser `SourceTexture::id`.
    Source(u64),
    /// `denoised` zu diesem Schluessel (Nachbarn aus `denoised`, Spec).
    Denoised(DenoiseKey),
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
    /// `denoised`: Schluessel des Entrauschen-Vorpasses dieses Renders
    /// (`DenoiseKey::new`); dann rechnet der Cache aus `denoised`.
    pub(crate) fn new(
        p: &DevelopParams,
        src: &SourceTexture,
        denoised: Option<&DenoiseKey>,
    ) -> Option<DetailKey> {
        Self::for_source(p, src.id, [src.width, src.height], denoised)
    }

    /// Wie `new`, mit Quell-ID und -Groesse statt der Textur.
    pub(crate) fn for_source(
        p: &DevelopParams,
        id: u64,
        size: [u32; 2],
        denoised: Option<&DenoiseKey>,
    ) -> Option<DetailKey> {
        if !detail_noetig(p) {
            return None;
        }
        let input = match denoised {
            Some(key) => DetailInput::Denoised(key.clone()),
            None => DetailInput::Source(id),
        };
        Some(DetailKey { input, size })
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
        assert_eq!(DetailKey::for_source(&n3, ID, SIZE, None), None, "N3-Set");
        assert_eq!(
            DetailKey::for_source(&schaerfe(0.001), ID, SIZE, None),
            None,
            "Schwelle"
        );
        assert_eq!(
            DetailKey::for_source(&mit(|a| a.local_contrast = -0.001), ID, SIZE, None),
            None,
            "Schwelle lokaler Kontrast"
        );
        assert_eq!(
            DetailKey::for_source(&schaerfe(0.8).with_bypass(true), ID, SIZE, None),
            None,
            "Bypass"
        );
        assert!(DetailKey::for_source(&schaerfe(0.0011), ID, SIZE, None).is_some());
        assert!(
            DetailKey::for_source(&mit(|a| a.local_contrast = -0.0011), ID, SIZE, None).is_some()
        );
    }

    #[test]
    fn schluessel_ignoriert_andere_regler() {
        let basis = DetailKey::for_source(&schaerfe(0.3), ID, SIZE, None).expect("Schluessel");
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
        assert_eq!(DetailKey::for_source(&p, ID, SIZE, None), Some(basis));
    }

    #[test]
    fn schluessel_aendert_sich() {
        let basis = DetailKey::for_source(&schaerfe(0.5), ID, SIZE, None).expect("Schluessel");
        let andere_quelle = DetailKey::for_source(&schaerfe(0.5), ID + 1, SIZE, None);
        let andere_groesse = DetailKey::for_source(&schaerfe(0.5), ID, [256, 170], None);
        assert_ne!(andere_quelle, Some(basis.clone()), "andere Quell-ID");
        assert_ne!(andere_groesse, Some(basis.clone()), "andere Groesse");
        assert_ne!(andere_quelle, andere_groesse);
        assert_eq!(basis.size(), SIZE);
    }

    #[test]
    fn schluessel_mit_entrauschen() {
        use crate::denoise::{NOISE_CLASSES, NoiseModel};
        let modell = NoiseModel {
            sigma: [[0.01; NOISE_CLASSES]; 3],
            ref_long_edge: 512,
        };
        let p = mit(|a| {
            a.sharpness = 0.5;
            a.noise_reduction = 0.5;
        })
        .with_noise(Some(modell));
        let dn = DenoiseKey::for_source(&p, ID, SIZE).expect("Entrauschen aktiv");
        let aus_quelle = DetailKey::for_source(&p, ID, SIZE, None).expect("Schluessel");
        let aus_denoised = DetailKey::for_source(&p, ID, SIZE, Some(&dn)).expect("Schluessel");
        assert_ne!(aus_quelle, aus_denoised, "Eingang denoised statt Quelle");
        let mut q = p.clone();
        q.adjustments.noise_reduction = 0.7;
        let dn2 = DenoiseKey::for_source(&q, ID, SIZE).expect("Entrauschen aktiv");
        assert_ne!(
            DetailKey::for_source(&q, ID, SIZE, Some(&dn2)),
            Some(aus_denoised),
            "neues denoised = neuer Detail-Cache"
        );
        assert_eq!(
            DetailKey::for_source(&p.clone().with_bypass(true), ID, SIZE, Some(&dn)),
            None,
            "Bypass"
        );
    }
}
