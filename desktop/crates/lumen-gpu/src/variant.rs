//! Pipeline-Varianten des Develop-Shaders (Spec N4 „Pipeline-Varianten“,
//! Builder-Ruling 10).
//!
//! Die Stufen Masken (`MASK_STAGE`) und TCA (`TCA_STAGE`) sind WGSL-
//! `override`-Konstanten. `UBER` (alles an) ist fuer jede Eingabe korrekt;
//! die spezifischeren Varianten lassen Code weg, den die Parameter nicht
//! brauchen, und liefern dann dieselben Bytes (Test `varianten_gleich_uber`).
//! Die Menge ist indizierbar (`COUNT`, `ALL`, `index`), damit spaetere
//! Stufen (Linse, Delta-Feld) nur Felder hinzufuegen.

use crate::masks::Masks;
use crate::params::Geo;

/// Eine Kombination der schaltbaren Shader-Stufen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Variant {
    /// Masken-Schleifen (`MASK_STAGE`).
    pub masks: bool,
    /// Drei Fetches fuer TCA (`TCA_STAGE`).
    pub tca: bool,
}

impl Variant {
    /// Alle Stufen an: korrekt fuer jede Eingabe.
    pub const UBER: Variant = Variant {
        masks: true,
        tca: true,
    };
    /// Alle schaltbaren Stufen aus.
    pub const PLAIN: Variant = Variant {
        masks: false,
        tca: false,
    };
    /// Anzahl der Varianten.
    pub const COUNT: usize = 4;
    /// Alle Varianten, `ALL[v.index()] == v`.
    pub const ALL: [Variant; Variant::COUNT] = [
        Variant::PLAIN,
        Variant {
            masks: true,
            tca: false,
        },
        Variant {
            masks: false,
            tca: true,
        },
        Variant::UBER,
    ];

    /// Index in `ALL` (Bit 0 = Masken, Bit 1 = TCA).
    pub const fn index(self) -> usize {
        (self.masks as usize) | ((self.tca as usize) << 1)
    }

    /// Spezifischste Variante fuer gepackte Parameter: Masken genau dann,
    /// wenn nach dem Packen eine Maske uebrig ist, TCA genau dann, wenn
    /// `geo.flags.z` gesetzt ist (Web-Schwelle 0,001).
    pub fn for_params(geo: &Geo, masks: &Masks) -> Variant {
        Variant {
            masks: masks.counts[0] + masks.counts[1] > 0,
            tca: geo.flags[2] != 0,
        }
    }

    /// Kurzname fuer Labels und Messungen: `develop-m{0|1}-t{0|1}`.
    pub fn label(self) -> &'static str {
        match (self.masks, self.tca) {
            (false, false) => "develop-m0-t0",
            (true, false) => "develop-m1-t0",
            (false, true) => "develop-m0-t1",
            (true, true) => "develop-m1-t1",
        }
    }

    /// Werte der WGSL-`override`-Konstanten dieser Variante.
    pub fn overrides(self) -> Vec<(&'static str, f64)> {
        let b = |x: bool| if x { 1.0 } else { 0.0 };
        vec![("MASK_STAGE", b(self.masks)), ("TCA_STAGE", b(self.tca))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::masks::pack_masks;
    use crate::params::{DevelopParams, Geometry};
    use lumen_core::adjustments::Adjustments;
    use lumen_core::lens::LensCorrection;
    use lumen_core::mask::{LocalAdjustments, MaskId, MaskInstance, MaskShape, RadialMask};

    #[test]
    fn index_bijektiv() {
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
                masks: true,
                tca: true
            }
        );
        assert_eq!(
            Variant::PLAIN,
            Variant {
                masks: false,
                tca: false
            }
        );
        assert_eq!(
            Variant::UBER.overrides(),
            [("MASK_STAGE", 1.0), ("TCA_STAGE", 1.0)]
        );
        assert_eq!(
            Variant::PLAIN.overrides(),
            [("MASK_STAGE", 0.0), ("TCA_STAGE", 0.0)]
        );
        assert_eq!(Variant::UBER.label(), "develop-m1-t1");
        assert_eq!(Variant::PLAIN.label(), "develop-m0-t0");
    }

    fn waehle(tca_r: f64, maske: bool) -> Variant {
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
        let p = DevelopParams::from_adjustments(&Adjustments::new_image())
            .with_geometry(Geometry {
                lens: LensCorrection {
                    distortion: -0.7,
                    vignette: 0.3,
                    tca_r,
                    tca_b: 0.0,
                },
                ..Geometry::default()
            })
            .with_masks(masken);
        Variant::for_params(&Geo::new(&p, 300, 200), &pack_masks(&p.masks))
    }

    #[test]
    fn for_params_waehlt_spezifisch() {
        assert_eq!(waehle(0.0, false), Variant::PLAIN);
        assert_eq!(
            waehle(0.0, true),
            Variant {
                masks: true,
                tca: false
            }
        );
        assert_eq!(
            waehle(0.6, false),
            Variant {
                masks: false,
                tca: true
            }
        );
        assert_eq!(waehle(0.6, true), Variant::UBER);
        // TCA unter der Web-Schwelle zaehlt nicht.
        assert_eq!(waehle(0.0005, false), Variant::PLAIN);
    }
}
