//! Pipeline-Varianten des Develop-Shaders (Spec N4 „Pipeline-Varianten“,
//! Builder-Ruling 10).
//!
//! Die Stufen Masken (`MASK_STAGE`), TCA (`TCA_STAGE`) und Linse
//! (`LENS_STAGE`, Leistungsleiter Stufe 5) sind WGSL-`override`-Konstanten.
//! `UBER` (alles an) ist fuer jede Eingabe korrekt; die spezifischeren
//! Varianten lassen Code weg, den die Parameter nicht brauchen, und liefern
//! dann dieselben Bytes (Test `varianten_gleich_uber`). Die Menge ist
//! indizierbar (`COUNT`, `ALL`, `index`), damit spaetere Stufen nur Felder
//! hinzufuegen. Seit N4 Task 10 (Manuel E2 = A) heisst `masks` „liest die
//! Masken-Wirkungs-Textur an Bindung 8“; die Masken-Schleifen stehen nur
//! noch im Masken-Pass (`mask_effect`, keine Variante).
//!
//! TCA schaltet die Verzeichnungsrechnung ein (`Geo.flags.x`), also waehlt
//! `for_params` TCA nie ohne Linse; die beiden Varianten mit TCA ohne Linse
//! werden trotzdem gebaut (Bit-Menge) und sind fuer Parameter ohne Linse
//! korrekt.
//!
//! N5 Task 3 (Builder-Ruling 10): Schaerfen und lokaler Kontrast
//! (`DETAIL_STAGE`, Bit 3) sind ein viertes Varianten-Bit, weil der
//! Detail-Code als uniformer Zweig die Variante `plain` von 381 auf 667
//! Befehle (SIMD16) aufblaehte und SIMD32 kostete. Die 8 Varianten ohne
//! Detail behalten ihre N4-Labels.

use crate::detail::detail_noetig;
use crate::masks::{Masks, pack_masks};
use crate::params::{DevelopParams, Geo, Uniforms, flag};

/// Eine Kombination der schaltbaren Shader-Stufen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Variant {
    /// Masken-Wirkung an Bindung 8 lesen (`MASK_STAGE`).
    pub masks: bool,
    /// Drei Fetches fuer TCA (`TCA_STAGE`).
    pub tca: bool,
    /// Verzeichnung und Vignette (`LENS_STAGE`).
    pub lens: bool,
    /// Schaerfen und lokaler Kontrast ueber den Detail-Cache an Bindung 9
    /// (`DETAIL_STAGE`, N5 Task 3).
    pub detail: bool,
}

impl Variant {
    /// Alle Stufen an: korrekt fuer jede Eingabe.
    pub const UBER: Variant = Variant {
        masks: true,
        tca: true,
        lens: true,
        detail: true,
    };
    /// Alle schaltbaren Stufen aus.
    pub const PLAIN: Variant = Variant {
        masks: false,
        tca: false,
        lens: false,
        detail: false,
    };
    /// Anzahl der Varianten.
    pub const COUNT: usize = 16;
    /// Alle Varianten, `ALL[v.index()] == v`.
    pub const ALL: [Variant; Variant::COUNT] = {
        let mut all = [Variant::PLAIN; Variant::COUNT];
        let mut i = 0;
        while i < Variant::COUNT {
            all[i] = Variant {
                masks: i & 1 != 0,
                tca: i & 2 != 0,
                lens: i & 4 != 0,
                detail: i & 8 != 0,
            };
            i += 1;
        }
        all
    };

    /// Index in `ALL` (Bit 0 = Masken, Bit 1 = TCA, Bit 2 = Linse, Bit 3 =
    /// Detail).
    pub const fn index(self) -> usize {
        (self.masks as usize)
            | ((self.tca as usize) << 1)
            | ((self.lens as usize) << 2)
            | ((self.detail as usize) << 3)
    }

    /// Spezifischste Variante fuer gepackte Parameter: Masken genau dann,
    /// wenn nach dem Packen eine Maske uebrig ist, TCA genau dann, wenn
    /// `geo.flags.z` gesetzt ist (Web-Schwelle 0,001), Linse genau dann,
    /// wenn Verzeichnung (`flags.x`, auch durch TCA) oder Vignette
    /// (`flags.y`) gerechnet werden, Detail genau dann, wenn in `u` das Bit
    /// `flag::DETAIL` gesetzt ist (Detail-Cache gebunden).
    pub fn for_params(geo: &Geo, masks: &Masks, u: &Uniforms) -> Variant {
        Variant {
            masks: masks.counts[0] + masks.counts[1] > 0,
            tca: geo.flags[2] != 0,
            lens: geo.flags[0] != 0 || geo.flags[1] != 0,
            detail: u.flags & flag::DETAIL != 0,
        }
    }

    /// Die Variante, die `Developer::render*` fuer `p` auf einer Quelle
    /// `src_w` x `src_h` waehlt (`for_params` mit gepackten Parametern und
    /// dem Detail-Bit wie im Render; fuer Tests und Messung).
    pub fn for_render(p: &DevelopParams, src_w: u32, src_h: u32) -> Variant {
        Self::for_params(
            &Geo::new(p, src_w, src_h),
            &pack_masks(&p.masks),
            &Uniforms::new(p).mit_detail_cache(detail_noetig(p)),
        )
    }

    /// Kurzname fuer Labels und Messungen: `develop-m{0|1}-t{0|1}-l{0|1}`,
    /// mit Detail zusaetzlich `-d1` (die N4-Labels bleiben).
    pub fn label(self) -> &'static str {
        const LABELS: [&str; Variant::COUNT] = [
            "develop-m0-t0-l0",
            "develop-m1-t0-l0",
            "develop-m0-t1-l0",
            "develop-m1-t1-l0",
            "develop-m0-t0-l1",
            "develop-m1-t0-l1",
            "develop-m0-t1-l1",
            "develop-m1-t1-l1",
            "develop-m0-t0-l0-d1",
            "develop-m1-t0-l0-d1",
            "develop-m0-t1-l0-d1",
            "develop-m1-t1-l0-d1",
            "develop-m0-t0-l1-d1",
            "develop-m1-t0-l1-d1",
            "develop-m0-t1-l1-d1",
            "develop-m1-t1-l1-d1",
        ];
        LABELS[self.index()]
    }

    /// Werte der WGSL-`override`-Konstanten dieser Variante.
    pub fn overrides(self) -> Vec<(&'static str, f64)> {
        let b = |x: bool| if x { 1.0 } else { 0.0 };
        vec![
            ("MASK_STAGE", b(self.masks)),
            ("TCA_STAGE", b(self.tca)),
            ("LENS_STAGE", b(self.lens)),
            ("DETAIL_STAGE", b(self.detail)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_sets;
    use crate::masks::pack_masks;
    use crate::params::{DevelopParams, Geometry};
    use lumen_core::adjustments::Adjustments;
    use lumen_core::lens::LensCorrection;
    use lumen_core::mask::{LocalAdjustments, MaskId, MaskInstance, MaskShape, RadialMask};

    fn var(masks: bool, tca: bool, lens: bool) -> Variant {
        Variant {
            masks,
            tca,
            lens,
            detail: false,
        }
    }

    #[test]
    fn index_bijektiv() {
        assert_eq!(Variant::COUNT, 16);
        for (i, v) in Variant::ALL.iter().enumerate() {
            assert_eq!(v.index(), i, "{v:?}");
            assert_eq!(Variant::ALL[v.index()], *v);
        }
        let mut labels: Vec<_> = Variant::ALL.iter().map(|v| v.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), Variant::COUNT, "Labels eindeutig");
    }

    #[test]
    fn uber_und_plain() {
        assert_eq!(
            Variant::UBER,
            Variant {
                detail: true,
                ..var(true, true, true)
            }
        );
        assert_eq!(Variant::PLAIN, var(false, false, false));
        assert_eq!(
            Variant::UBER.overrides(),
            [
                ("MASK_STAGE", 1.0),
                ("TCA_STAGE", 1.0),
                ("LENS_STAGE", 1.0),
                ("DETAIL_STAGE", 1.0)
            ]
        );
        assert_eq!(
            Variant::PLAIN.overrides(),
            [
                ("MASK_STAGE", 0.0),
                ("TCA_STAGE", 0.0),
                ("LENS_STAGE", 0.0),
                ("DETAIL_STAGE", 0.0)
            ]
        );
        assert_eq!(Variant::UBER.label(), "develop-m1-t1-l1-d1");
        assert_eq!(Variant::PLAIN.label(), "develop-m0-t0-l0");
        assert_eq!(var(true, false, true).label(), "develop-m1-t0-l1");
        // N4-Labels der Varianten ohne Detail unveraendert.
        for v in &Variant::ALL[..8] {
            assert!(!v.detail && !v.label().ends_with("-d1"), "{v:?}");
        }
        for v in &Variant::ALL[8..] {
            assert!(v.detail && v.label().ends_with("-d1"), "{v:?}");
        }
    }

    fn params(distortion: f64, vignette: f64, tca_r: f64, maske: bool) -> DevelopParams {
        let masken = if maske {
            vec![MaskInstance {
                id: MaskId("m0".into()),
                shape: MaskShape::Radial(RadialMask::default()),
                local_adj: LocalAdjustments {
                    exposure: 0.5,
                    ..LocalAdjustments::default()
                },
            }]
        } else {
            Vec::new()
        };
        DevelopParams::from_adjustments(&Adjustments::new_image())
            .with_geometry(Geometry {
                lens: LensCorrection {
                    distortion,
                    vignette,
                    tca_r,
                    tca_b: 0.0,
                },
                ..Geometry::default()
            })
            .with_masks(masken)
    }

    fn waehle(p: &DevelopParams) -> Variant {
        Variant::for_render(p, 300, 200)
    }

    #[test]
    fn for_params_waehlt_spezifisch() {
        assert_eq!(
            waehle(&params(-0.7, 0.3, 0.0, false)),
            var(false, false, true)
        );
        assert_eq!(
            waehle(&params(-0.7, 0.3, 0.0, true)),
            var(true, false, true)
        );
        assert_eq!(
            waehle(&params(-0.7, 0.3, 0.6, false)),
            var(false, true, true)
        );
        assert_eq!(waehle(&params(-0.7, 0.3, 0.6, true)), var(true, true, true));
        // TCA unter der Web-Schwelle zaehlt nicht.
        assert_eq!(
            waehle(&params(-0.7, 0.3, 0.0005, false)),
            var(false, false, true)
        );
        // Ohne Linse: keine Linsenstufe.
        assert_eq!(waehle(&params(0.0, 0.0, 0.0, false)), Variant::PLAIN);
        assert_eq!(
            waehle(&params(0.0, 0.0, 0.0, true)),
            var(true, false, false)
        );
    }

    #[test]
    fn for_params_linsen_flag() {
        // N3-Set: keine Geometrie, also ohne Linsenstufe.
        let n3 = DevelopParams::from_adjustments(&Adjustments::new_image());
        assert!(!waehle(&n3).lens, "N3-Set ohne Linse");
        assert_eq!(waehle(&n3), Variant::PLAIN);
        // FRAME_EDIT: Profil-Linse (Verzeichnung und Vignette).
        let edit = frame_sets::frame_edit(n3.clone());
        assert!(waehle(&edit).lens, "FRAME_EDIT mit Linse");
        assert_eq!(waehle(&edit), var(true, false, true));
        // Nur Verzeichnung bzw. nur Vignette reicht; nur TCA setzt die
        // Verzeichnungsrechnung (flags.x) und damit auch die Linsenstufe.
        assert!(waehle(&params(-0.2, 0.0, 0.0, false)).lens);
        assert!(waehle(&params(0.0, 0.4, 0.0, false)).lens);
        assert_eq!(
            waehle(&params(0.0, 0.0, 0.6, false)),
            var(false, true, true)
        );
        assert_eq!(
            waehle(&frame_sets::heavy(n3)),
            Variant {
                detail: false,
                ..Variant::UBER
            }
        );
    }

    #[test]
    fn for_params_detail_bit() {
        let mit = |f: fn(&mut Adjustments)| {
            let mut a = Adjustments::new_image();
            f(&mut a);
            DevelopParams::from_adjustments(&a)
        };
        assert!(!waehle(&mit(|_| {})).detail, "N3-Set ohne Detail");
        assert!(!waehle(&mit(|a| a.sharpness = 0.001)).detail, "Schwelle");
        assert!(waehle(&mit(|a| a.sharpness = 0.5)).detail);
        assert!(waehle(&mit(|a| a.local_contrast = -0.5)).detail);
        assert!(
            !waehle(&mit(|a| a.sharpness = 0.5).with_bypass(true)).detail,
            "Bypass ohne Detail-Cache"
        );
        // for_params liest nur das Bit.
        let p = mit(|a| a.sharpness = 0.5);
        let geo = Geo::new(&p, 300, 200);
        let masks = pack_masks(&p.masks);
        let u = Uniforms::new(&p);
        assert!(!Variant::for_params(&geo, &masks, &u).detail);
        assert!(Variant::for_params(&geo, &masks, &u.mit_detail_cache(true)).detail);
    }
}
