//! Frame-Sets der Leistungsmessung (Spec N4 „Leistungsplan“, Builder-Ruling 2
//! und 3): `FRAME_EDIT` (Gate `edit_p95`) und `heavy` (Gates `heavy_p95` und
//! `heavy_drag_p95`). Beide legen Geometrie und Masken auf eine Basis
//! (`lumen-bench` und `LUMEN_DIAG=frames` geben das N3-Set hinein); die
//! Regler der Basis bleiben unveraendert. Kein Ladder-Task darf die Werte
//! aendern.
//!
//! N5 (Manuel 2, Plan Task 8): `detail` schaltet alle vier Detail-Stufen an
//! (Gates `detail_p95`, `denoise_drag_ms`, `denoise_proxy_ms`); Geometrie und
//! Masken der Basis bleiben.

use lumen_core::lens::LensCorrection;
use lumen_core::lens_profile::{profile_to_correction, profiles};
use lumen_core::mask::{
    CountingIds, LinearMask, LocalAdjustments, MaskIdSource, MaskInstance, MaskShape, PointUv,
    RadialMask,
};

use crate::denoise::NoiseModel;
use crate::params::{DevelopParams, Geometry};

/// Objektivprofil beider Sets (distortion -0.7, vignette 0.3).
pub const FRAME_EDIT_PROFILE: &str = "nikon-d7100-dx-wide";

/// Linse aus `FRAME_EDIT_PROFILE` ueber `profile_to_correction` (TCA 0).
fn profil_linse() -> LensCorrection {
    let profil = profiles()
        .iter()
        .find(|p| p.id == FRAME_EDIT_PROFILE)
        .unwrap_or_else(|| panic!("Profil {FRAME_EDIT_PROFILE} fehlt in profiles.json"));
    profile_to_correction(profil)
}

fn punkt(u: f64, v: f64) -> PointUv {
    PointUv { u, v }
}

fn lokal(exposure: f64, contrast: f64, saturation: f64, temperature: f64) -> LocalAdjustments {
    LocalAdjustments {
        exposure,
        contrast,
        saturation,
        temperature,
    }
}

fn maske(ids: &mut CountingIds, shape: MaskShape, local_adj: LocalAdjustments) -> MaskInstance {
    MaskInstance {
        id: ids.next_id(),
        shape,
        local_adj,
    }
}

/// `FRAME_EDIT` (Gate `edit_p95`): Linse aus dem Profil, ein Himmelverlauf
/// (p1 0.5/0.1 -> p2 0.5/0.6, feather 0.5, exposure -0.8, temperature -0.2)
/// und ein Lichtpunkt (Mitte 0.45/0.55, rx 0.3, ry 0.25, feather 0.6,
/// exposure 0.5, contrast 0.2, saturation 0.15); kein Zuschnitt, Winkel 0.
pub fn frame_edit(base: DevelopParams) -> DevelopParams {
    let mut ids = CountingIds::default();
    let verlauf = maske(
        &mut ids,
        MaskShape::Linear(LinearMask {
            p1: punkt(0.5, 0.1),
            p2: punkt(0.5, 0.6),
            feather: 0.5,
        }),
        lokal(-0.8, 0.0, 0.0, -0.2),
    );
    let radial = maske(
        &mut ids,
        MaskShape::Radial(RadialMask {
            center: punkt(0.45, 0.55),
            rx: 0.3,
            ry: 0.25,
            feather: 0.6,
        }),
        lokal(0.5, 0.2, 0.15, 0.0),
    );
    base.with_geometry(Geometry {
        lens: profil_linse(),
        ..Geometry::default()
    })
    .with_masks(vec![verlauf, radial])
}

/// `heavy` (Gates `heavy_p95`, `heavy_drag_p95`, Builder-Ruling 3): 4
/// Verlaeufe, dann 4 Radialmasken, alle lokalen Werte != 0; Linse aus dem
/// Profil plus TCA Rot 0.6 / Blau -0.6; kein Zuschnitt, Winkel 0. Die
/// Radial-Boxen decken je >= 75 % des Bildes (Box-Skip spart hier nichts).
pub fn heavy(base: DevelopParams) -> DevelopParams {
    let mut ids = CountingIds::default();
    let mut masks = Vec::with_capacity(8);
    for i in 0..4 {
        let f = f64::from(i);
        let vorzeichen = if i % 2 == 0 { 1.0 } else { -1.0 };
        masks.push(maske(
            &mut ids,
            MaskShape::Linear(LinearMask {
                p1: punkt(0.1 + 0.2 * f, 0.05),
                p2: punkt(0.9 - 0.2 * f, 0.95),
                feather: 0.3 + 0.1 * f,
            }),
            lokal(0.2 * (f + 1.0) * vorzeichen, 0.1, -0.1, 0.05 * (f + 1.0)),
        ));
    }
    for i in 0..4u32 {
        masks.push(maske(
            &mut ids,
            MaskShape::Radial(RadialMask {
                center: punkt(0.4 + 0.2 * f64::from(i % 2), 0.4 + 0.2 * f64::from(i / 2)),
                rx: 0.45,
                ry: 0.4,
                feather: 0.5,
            }),
            lokal(0.3, -0.1, 0.2, -0.1),
        ));
    }
    base.with_geometry(Geometry {
        lens: LensCorrection {
            tca_r: 0.6,
            tca_b: -0.6,
            ..profil_linse()
        },
        ..Geometry::default()
    })
    .with_masks(masks)
}

/// `detail` (Gates `detail_p95`, `denoise_drag_ms`, `denoise_proxy_ms`):
/// `base` mit Lichterrettung 0.5, Schaerfen 0.5, lokalem Kontrast 0.4,
/// Entrauschen Luminanz 0.4, Farbe 0.5, Detail 0.5 und dem Rauschmodell
/// `noise`; alles andere wie `base`.
pub fn detail(base: DevelopParams, noise: NoiseModel) -> DevelopParams {
    let mut p = base.with_noise(Some(noise));
    let a = &mut p.adjustments;
    a.highlight_recovery = 0.5;
    a.sharpness = 0.5;
    a.local_contrast = 0.4;
    a.noise_reduction = 0.4;
    a.noise_reduction_color = 0.5;
    a.noise_reduction_detail = 0.5;
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::adjustments::Adjustments;
    use lumen_core::transform::CropRect;

    use crate::denoise::{NOISE_CLASSES, NoiseModel};
    use crate::params::{denoise_active, detail_active};

    fn basis() -> DevelopParams {
        let a = Adjustments {
            exposure: 0.7,
            contrast: 0.3,
            vibrance: 0.3,
            ..Adjustments::new_image()
        };
        DevelopParams::from_adjustments(&a)
    }

    fn nah(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    fn punkt_nah(p: PointUv, u: f64, v: f64) -> bool {
        nah(p.u, u) && nah(p.v, v)
    }

    #[test]
    fn frame_edit_werte() {
        let b = basis();
        let p = frame_edit(b.clone());
        assert_eq!(p.adjustments, b.adjustments);
        assert!(!p.bypass);
        let g = &p.geometry;
        assert!(nah(g.lens.distortion, -0.7), "{}", g.lens.distortion);
        assert!(nah(g.lens.vignette, 0.3), "{}", g.lens.vignette);
        assert_eq!((g.lens.tca_r, g.lens.tca_b), (0.0, 0.0));
        assert_eq!(g.crop, CropRect::default());
        assert_eq!(g.straighten_angle, 0.0);
        assert_eq!(p.masks.len(), 2);
        let MaskShape::Linear(l) = p.masks[0].shape else {
            panic!("erste Maske kein Verlauf: {:?}", p.masks[0]);
        };
        assert!(
            punkt_nah(l.p1, 0.5, 0.1) && punkt_nah(l.p2, 0.5, 0.6),
            "{l:?}"
        );
        assert!(nah(l.feather, 0.5));
        let la = p.masks[0].local_adj;
        assert!(
            nah(la.exposure, -0.8) && nah(la.temperature, -0.2),
            "{la:?}"
        );
        assert_eq!((la.contrast, la.saturation), (0.0, 0.0));
        let MaskShape::Radial(r) = p.masks[1].shape else {
            panic!("zweite Maske nicht radial: {:?}", p.masks[1]);
        };
        assert!(punkt_nah(r.center, 0.45, 0.55), "{r:?}");
        assert!(
            nah(r.rx, 0.3) && nah(r.ry, 0.25) && nah(r.feather, 0.6),
            "{r:?}"
        );
        let ra = p.masks[1].local_adj;
        assert!(
            nah(ra.exposure, 0.5) && nah(ra.contrast, 0.2) && nah(ra.saturation, 0.15),
            "{ra:?}"
        );
        assert_eq!(ra.temperature, 0.0);
        assert_eq!(FRAME_EDIT_PROFILE, "nikon-d7100-dx-wide");
        assert_ne!(p.masks[0].id, p.masks[1].id);
    }

    /// Anteil der um die Rampe erweiterten Ellipsen-Box an [0, 1]^2.
    fn box_anteil(c: PointUv, rx: f64, ry: f64, feather: f64) -> f64 {
        let s = (1.0 + feather / 2.0).sqrt();
        let breite = (c.u + rx * s).min(1.0) - (c.u - rx * s).max(0.0);
        let hoehe = (c.v + ry * s).min(1.0) - (c.v - ry * s).max(0.0);
        breite.max(0.0) * hoehe.max(0.0)
    }

    #[test]
    fn detail_werte() {
        let b = heavy(basis());
        let modell = NoiseModel {
            sigma: [
                [0.001; NOISE_CLASSES],
                [0.002; NOISE_CLASSES],
                [0.003; NOISE_CLASSES],
            ],
            ref_long_edge: 2560,
        };
        let p = detail(b.clone(), modell);
        let a = &p.adjustments;
        assert_eq!(a.highlight_recovery, 0.5);
        assert_eq!(a.sharpness, 0.5);
        assert_eq!(a.local_contrast, 0.4);
        assert_eq!(a.noise_reduction, 0.4);
        assert_eq!(a.noise_reduction_color, 0.5);
        assert_eq!(a.noise_reduction_detail, 0.5);
        assert_eq!(p.noise, Some(modell));
        assert!(detail_active(a) && denoise_active(a));
        // Uebrige Felder = Basis.
        let mut rest = p.adjustments.clone();
        rest.highlight_recovery = b.adjustments.highlight_recovery;
        rest.sharpness = b.adjustments.sharpness;
        rest.local_contrast = b.adjustments.local_contrast;
        rest.noise_reduction = b.adjustments.noise_reduction;
        rest.noise_reduction_color = b.adjustments.noise_reduction_color;
        rest.noise_reduction_detail = b.adjustments.noise_reduction_detail;
        assert_eq!(rest, b.adjustments);
        assert_eq!(p.geometry, b.geometry);
        assert_eq!(p.masks, b.masks);
        assert_eq!(p.bypass, b.bypass);
    }

    #[test]
    fn heavy_werte() {
        let b = basis();
        let p = heavy(b.clone());
        assert_eq!(p.adjustments, b.adjustments);
        let g = &p.geometry;
        assert!(nah(g.lens.distortion, -0.7) && nah(g.lens.vignette, 0.3));
        assert_eq!((g.lens.tca_r, g.lens.tca_b), (0.6, -0.6));
        assert!(g.crop.is_identity());
        assert_eq!(g.crop, CropRect::default());
        assert_eq!(g.straighten_angle, 0.0);
        assert_eq!(p.masks.len(), 8);
        let belichtung = [0.2, -0.4, 0.6, -0.8];
        for (i, m) in p.masks[..4].iter().enumerate() {
            let MaskShape::Linear(l) = m.shape else {
                panic!("Maske {i} kein Verlauf: {m:?}");
            };
            let f = i as f64;
            assert!(punkt_nah(l.p1, 0.1 + 0.2 * f, 0.05), "{i}: {l:?}");
            assert!(punkt_nah(l.p2, 0.9 - 0.2 * f, 0.95), "{i}: {l:?}");
            assert!(nah(l.feather, 0.3 + 0.1 * f), "{i}: {l:?}");
            let a = m.local_adj;
            assert!(nah(a.exposure, belichtung[i]), "{i}: {a:?}");
            assert!(
                nah(a.contrast, 0.1) && nah(a.saturation, -0.1),
                "{i}: {a:?}"
            );
            assert!(nah(a.temperature, 0.05 * (f + 1.0)), "{i}: {a:?}");
        }
        for (i, m) in p.masks[4..].iter().enumerate() {
            let MaskShape::Radial(r) = m.shape else {
                panic!("Maske {} nicht radial: {m:?}", i + 4);
            };
            let cu = 0.4 + 0.2 * (i % 2) as f64;
            let cv = 0.4 + 0.2 * (i / 2) as f64;
            assert!(punkt_nah(r.center, cu, cv), "{i}: {r:?}");
            assert!(
                nah(r.rx, 0.45) && nah(r.ry, 0.4) && nah(r.feather, 0.5),
                "{r:?}"
            );
            let a = m.local_adj;
            assert!(
                nah(a.exposure, 0.3)
                    && nah(a.contrast, -0.1)
                    && nah(a.saturation, 0.2)
                    && nah(a.temperature, -0.1),
                "{i}: {a:?}"
            );
            // Stufe 4 der Leiter (Box-Skip) darf das Set nicht billig machen.
            let anteil = box_anteil(r.center, r.rx, r.ry, r.feather);
            assert!(anteil >= 0.6, "Radial {i}: Box deckt nur {anteil:.3}");
        }
        for m in &p.masks {
            let a = m.local_adj;
            assert!(
                [a.exposure, a.contrast, a.saturation, a.temperature]
                    .iter()
                    .all(|v| *v != 0.0),
                "lokaler Wert 0: {m:?}"
            );
        }
        let mut ids: Vec<_> = p.masks.iter().map(|m| m.id.0.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 8, "Kennungen nicht eindeutig");
    }
}
