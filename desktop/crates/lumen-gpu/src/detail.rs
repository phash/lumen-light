//! Detail-Cache (N5 Task 3, Spec „Detail-Cache“, Manuel 3).
//!
//! Schaerfen (7d) und lokaler Kontrast (7e) brauchen je Pixel die Nachbarn
//! der Quelle: `avg4` (4 Taps) und `gauss5x5(Y)` (25 Taps). Beides sind
//! lineare Filter mit Offsets in ganzen Texeln; im Bildinneren gilt darum
//! `filter(bilinear(quelle)) == bilinear(filter an Texelmitten)`. Ein Pass
//! (`detail-cache`, `shaders/detail_cache.wgsl`) schreibt einmal je Quelle
//! `rgb = avg4`, `a = gauss5x5(Y)` als `Rgba32Float`, um `DETAIL_BORDER` = 2
//! Texel je Seite groesser als die Quelle (Task 8b, Manuel 1, 2026-12-05):
//! Texel `j + 2` haelt den Filter am Quelltexel `j` mit geklemmten Taps. Weil
//! ein Filter mit Taps bis ±2 fuer `j <= -2` bzw. `j >= size + 1` nur noch den
//! Randtexel sieht, ist der Cache dort konstant; bilineares Lesen mit
//! geklemmten Cache-Indizes ist darum ueberall (auch im halben Randtexel und
//! ausserhalb des Bildes) gleich dem direkten GLSL-Filter mit
//! CLAMP_TO_EDGE-Taps. Develop liest mit Hardware-Bilinear, wenn das Geraet
//! `FLOAT32_FILTERABLE` hat (`DetailFilter::Hardware`), sonst selbst aus 4
//! `textureLoad` (`DetailFilter::Load4`); Praezision bleibt f32 (Manuel 3b).
//! Gerendert wird nur bei einem Cache-Fehlschlag: der Schluessel
//! `DetailKey` enthaelt nur die Eingangstextur (Quell-ID) und ihre Groesse,
//! keinen Regler. Seit Task 6 ist die Eingangstextur bei aktivem
//! Entrauschen `denoised` (Schluessel `DetailInput::Denoised`).

use crate::denoise::DenoiseKey;
use crate::device::SourceTexture;
use crate::lru::CacheKey;
use crate::params::{DevelopParams, detail_active};

/// Format des Detail-Caches (Manuel 3: f32; Hardware-Bilinear nur mit
/// `FLOAT32_FILTERABLE`, sonst eigene Interpolation, Task 8b).
pub const DETAIL_CACHE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// Rand des Detail-Caches in Texeln je Seite (Task 8b, Manuel 1): so weit
/// reichen die Taps von `gauss5x5`. Per Codegen im Shader (`DETAIL_BORDER`).
pub const DETAIL_BORDER: u32 = 2;

/// Groesse der Cache-Textur zur Quellgroesse `src`.
pub fn detail_cache_size(src: [u32; 2]) -> [u32; 2] {
    src.map(|n| n + 2 * DETAIL_BORDER)
}

/// Wie Develop den Detail-Cache bilinear liest (Task 8b, Manuel 1 ii).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailFilter {
    /// Ein `textureSampleLevel` mit dem Develop-Sampler (LINEAR,
    /// CLAMP_TO_EDGE); braucht `wgpu::Features::FLOAT32_FILTERABLE`.
    Hardware,
    /// Eigene bilineare Interpolation aus 4 `textureLoad` (Rueckfall ohne
    /// das Feature).
    Load4,
}

impl DetailFilter {
    /// `Hardware`, wenn `features` `FLOAT32_FILTERABLE` enthaelt, sonst `Load4`.
    pub fn for_features(features: wgpu::Features) -> DetailFilter {
        if features.contains(wgpu::Features::FLOAT32_FILTERABLE) {
            DetailFilter::Hardware
        } else {
            DetailFilter::Load4
        }
    }

    /// Ob Bindung 9 im Layout filterbar ist.
    pub(crate) fn filterable(self) -> bool {
        self == DetailFilter::Hardware
    }
}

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
    /// Quellgroesse `[w, h]` (Cache-Textur: `detail_cache_size(size)`).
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

    /// `SourceTexture::id` der Quelle, auch wenn der Cache aus `denoised`
    /// gerechnet wurde (`Developer::evict_source`).
    pub(crate) fn source(&self) -> u64 {
        match &self.input {
            DetailInput::Source(id) => *id,
            DetailInput::Denoised(key) => key.source(),
        }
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
    fn cache_groesse_mit_rand() {
        assert_eq!(DETAIL_BORDER, 2);
        assert_eq!(detail_cache_size(SIZE), [516, 345]);
        assert_eq!(detail_cache_size([1, 37]), [5, 41]);
    }

    #[test]
    fn filter_nach_features() {
        assert_eq!(
            DetailFilter::for_features(wgpu::Features::empty()),
            DetailFilter::Load4
        );
        assert_eq!(
            DetailFilter::for_features(
                wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::TIMESTAMP_QUERY
            ),
            DetailFilter::Hardware
        );
        assert!(DetailFilter::Hardware.filterable());
        assert!(!DetailFilter::Load4.filterable());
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
