//! Masken-Wirkungs-Textur (Manuel E2 = A, Spec N4 „Masken-Wirkungs-Textur“,
//! Plan Task 10).
//!
//! Die gemeinsame Wirkung aller gepackten Masken (`Σ m_i · local_i`, vec4
//! Belichtung/Kontrast/Saettigung/Temperatur, ohne die globalen Werte) wird
//! in eine `Rgba16Float`-Textur in Zielgroesse gerendert (Pipeline
//! `mask-effect`, `shaders/mask_effect.wgsl`); der Develop-Pass liest je Pixel
//! einen Wert an Bindung 8. Gerendert wird nur bei einem Cache-Fehlschlag:
//! der Schluessel `MaskEffectKey` enthaelt die Bytes der gepackten Masken,
//! die UV-Matrix (Crop, Begradigen) und die Zielgroesse, aber weder globale
//! Regler noch Bypass noch (ohne Rastermasken) die Linse.
//! `MaskEffectCache` haelt hoechstens `MASK_EFFECT_ENTRIES` Eintraege (voller
//! Proxy und Drag-Proxy) und verdraengt den am laengsten ungenutzten.

use crate::masks::Masks;
use crate::params::Geo;

/// Format der Masken-Wirkungs-Textur (Manuel E2 = A).
pub const MASK_EFFECT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Eintraege im Cache: voller Proxy und Drag-Proxy.
pub const MASK_EFFECT_ENTRIES: usize = 2;

/// Raster-Anteil des Schluessels (KI-Masken nach N9): Bits von `geo.lens.x`
/// (Verzeichnung, Rastermasken liegen im Quellbildraum) und Generation der
/// Raster-Layer. In N4 nie gesetzt (`counts.z` = 0).
pub(crate) type RasterKey = (u32, u64);

/// Alles, wovon die Masken-Wirkungs-Textur abhaengt. Ohne Heap: der
/// Schluessel entsteht in jedem Frame mit Masken, auch bei einem Treffer.
#[derive(Clone, Debug)]
pub(crate) struct MaskEffectKey {
    /// Zielgroesse `[w, h]`.
    pub(crate) size: [u32; 2],
    /// Gepacktes `Masks` inkl. `counts`, verglichen Byte fuer Byte
    /// (`PartialEq` unten, nicht per Float-Vergleich: -0 != 0, NaN == NaN).
    masks: Masks,
    /// Bits von `geo.uv_c0..c2` (Crop, Seitenverhaeltnis, Begradigen).
    uv: [u32; 12],
    /// Nur mit Rastermasken (`counts.z > 0`), in N4 immer `None`.
    raster: Option<RasterKey>,
}

impl MaskEffectKey {
    /// `None`, wenn nach dem Packen keine Maske uebrig ist (dann laeuft kein
    /// Masken-Pass und Develop nutzt die Variante ohne Masken).
    pub(crate) fn new(geo: &Geo, masks: &Masks, size: [u32; 2]) -> Option<MaskEffectKey> {
        let c = masks.counts;
        if c[0] + c[1] + c[2] == 0 {
            return None;
        }
        let mut uv = [0u32; 12];
        for (i, x) in geo
            .uv_c0
            .iter()
            .chain(&geo.uv_c1)
            .chain(&geo.uv_c2)
            .enumerate()
        {
            uv[i] = x.to_bits();
        }
        Some(MaskEffectKey {
            size,
            masks: *masks,
            uv,
            // Raster-Generation gibt es erst mit dem KI-Masken-Meilenstein.
            raster: (c[2] > 0).then(|| (geo.lens[0].to_bits(), 0)),
        })
    }
}

impl PartialEq for MaskEffectKey {
    fn eq(&self, o: &Self) -> bool {
        self.size == o.size
            && self.uv == o.uv
            && self.raster == o.raster
            && bytemuck::bytes_of(&self.masks) == bytemuck::bytes_of(&o.masks)
    }
}

/// Ergebnis von `MaskEffectCache::lookup`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lookup {
    /// Eintrag `i` passt (als zuletzt benutzt markiert).
    Hit(usize),
    /// Kein Eintrag passt; `i` ist der freie oder am laengsten ungenutzte
    /// Platz, den `store` belegen soll.
    Miss(usize),
}

struct Slot<T> {
    key: MaskEffectKey,
    value: T,
    last_use: u64,
}

/// LRU-Cache ueber `MASK_EFFECT_ENTRIES` Plaetze. `T` ist im `Developer`
/// die Textur samt Sicht; die Tests nehmen Zahlen.
pub(crate) struct MaskEffectCache<T> {
    slots: [Option<Slot<T>>; MASK_EFFECT_ENTRIES],
    clock: u64,
}

impl<T> Default for MaskEffectCache<T> {
    fn default() -> Self {
        MaskEffectCache {
            slots: std::array::from_fn(|_| None),
            clock: 0,
        }
    }
}

impl<T> MaskEffectCache<T> {
    pub(crate) fn lookup(&mut self, key: &MaskEffectKey) -> Lookup {
        self.clock += 1;
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| &s.key == key))
        {
            if let Some(s) = self.slots[i].as_mut() {
                s.last_use = self.clock;
            }
            return Lookup::Hit(i);
        }
        let frei = self.slots.iter().position(Option::is_none);
        let i = frei.unwrap_or_else(|| {
            (0..MASK_EFFECT_ENTRIES)
                .min_by_key(|&i| self.slots[i].as_ref().map_or(0, |s| s.last_use))
                .unwrap_or(0)
        });
        Lookup::Miss(i)
    }

    /// Belegt Platz `i` (nach `Lookup::Miss(i)`); liefert den alten Inhalt
    /// zurueck (zum Wiederverwenden einer Textur gleicher Groesse).
    pub(crate) fn store(
        &mut self,
        i: usize,
        key: MaskEffectKey,
        value: T,
    ) -> Option<(MaskEffectKey, T)> {
        let alt = self.slots[i].take().map(|s| (s.key, s.value));
        self.slots[i] = Some(Slot {
            key,
            value,
            last_use: self.clock,
        });
        alt
    }

    /// Nimmt den Inhalt von Platz `i` heraus.
    pub(crate) fn take(&mut self, i: usize) -> Option<(MaskEffectKey, T)> {
        self.slots[i].take().map(|s| (s.key, s.value))
    }

    pub(crate) fn value(&self, i: usize) -> Option<&T> {
        self.slots[i].as_ref().map(|s| &s.value)
    }

    /// Zuletzt benutzter Eintrag der Groesse `size`.
    pub(crate) fn newest_of_size(&self, size: [u32; 2]) -> Option<&T> {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.key.size == size)
            .max_by_key(|s| s.last_use)
            .map(|s| &s.value)
    }

    /// Belegte Plaetze.
    pub(crate) fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    /// Leert den Cache (Geraeteverlust, Neuanlage der Ziele).
    pub(crate) fn clear(&mut self) {
        self.slots = std::array::from_fn(|_| None);
    }
}

/// IEEE-754-Halbwert -> f32 (Readback der Textur in Tests).
pub(crate) fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0f32 } else { 1.0 };
    let exp = i32::from((bits >> 10) & 0x1f);
    let frac = f32::from(bits & 0x3ff);
    match exp {
        0 => sign * frac * 2f32.powi(-24),
        31 if frac == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        e => sign * (1.0 + frac / 1024.0) * 2f32.powi(e - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_sets;
    use crate::masks::pack_masks;
    use crate::params::{DevelopParams, Geo, Geometry};
    use lumen_core::adjustments::{Adjustments, HslAdjustments, ProcessVersion, ToneCurve};
    use lumen_core::lens::LensCorrection;
    use lumen_core::mask::{
        LinearMask, LocalAdjustments, MaskId, MaskInstance, MaskShape, PointUv, RadialMask,
    };
    use lumen_core::transform::CropRect;

    const W: u32 = 2560;
    const H: u32 = 1706;
    const VOLL: [u32; 2] = [2560, 1706];
    const DRAG: [u32; 2] = [1280, 853];

    fn n3() -> DevelopParams {
        DevelopParams::from_adjustments(&Adjustments::new_image())
    }

    fn edit() -> DevelopParams {
        frame_sets::frame_edit(n3())
    }

    fn schluessel(p: &DevelopParams, size: [u32; 2]) -> Option<MaskEffectKey> {
        MaskEffectKey::new(&Geo::new(p, W, H), &pack_masks(&p.masks), size)
    }

    fn null_maske() -> MaskInstance {
        MaskInstance {
            id: MaskId("null".into()),
            shape: MaskShape::Radial(RadialMask {
                center: PointUv { u: 0.3, v: 0.4 },
                rx: 0.2,
                ry: 0.2,
                feather: 0.5,
            }),
            local_adj: LocalAdjustments::default(),
        }
    }

    #[test]
    fn schluessel_ohne_masken_none() {
        assert_eq!(schluessel(&n3(), VOLL), None, "N3-Set");
        let nur_null = n3().with_masks(vec![null_maske(), null_maske()]);
        assert_eq!(schluessel(&nur_null, VOLL), None, "nur Null-Masken");
        assert!(schluessel(&edit(), VOLL).is_some(), "FRAME_EDIT");
    }

    #[test]
    fn schluessel_ignoriert_globale_regler() {
        let basis = schluessel(&edit(), VOLL).expect("Schluessel");
        let mut p = edit();
        p.adjustments.exposure = 1.3;
        p.adjustments.contrast = -0.4;
        p.adjustments.vibrance = 0.5;
        p.adjustments.hsl = Some(HslAdjustments::default());
        p.adjustments.tone_curve = Some(ToneCurve::identity());
        p.adjustments.process_version = Some(ProcessVersion::V1);
        assert_eq!(schluessel(&p, VOLL), Some(basis.clone()), "Regler");
        let p = edit().with_bypass(true);
        assert_eq!(schluessel(&p, VOLL), Some(basis), "Bypass");
    }

    fn mit_linse(p: DevelopParams, lens: LensCorrection) -> DevelopParams {
        let g = Geometry { lens, ..p.geometry };
        p.with_geometry(g)
    }

    #[test]
    fn schluessel_ignoriert_linse_ohne_raster() {
        let basis = schluessel(&edit(), VOLL).expect("Schluessel");
        let l = edit().geometry.lens;
        for (name, lens) in [
            (
                "Verzeichnung 0",
                LensCorrection {
                    distortion: 0.0,
                    ..l
                },
            ),
            ("Vignette 0", LensCorrection { vignette: 0.0, ..l }),
            (
                "TCA",
                LensCorrection {
                    tca_r: 0.6,
                    tca_b: -0.6,
                    ..l
                },
            ),
            ("ohne Linse", LensCorrection::default()),
        ] {
            assert_eq!(
                schluessel(&mit_linse(edit(), lens), VOLL),
                Some(basis.clone()),
                "{name}"
            );
        }
    }

    #[test]
    fn schluessel_aendert_sich() {
        let basis = schluessel(&edit(), VOLL).expect("Schluessel");
        let mut faelle: Vec<(&str, DevelopParams, [u32; 2])> = Vec::new();
        let mut p = edit();
        p.masks[0].local_adj.exposure = -0.7;
        faelle.push(("lokaler Wert", p, VOLL));
        let mut p = edit();
        if let MaskShape::Linear(l) = &mut p.masks[0].shape {
            l.p1.u = 0.45;
        }
        faelle.push(("Verlauf p1", p, VOLL));
        let mut p = edit();
        if let MaskShape::Radial(r) = &mut p.masks[1].shape {
            r.rx = 0.31;
        }
        faelle.push(("Radial rx", p, VOLL));
        let mut p = edit();
        if let MaskShape::Radial(r) = &mut p.masks[1].shape {
            r.feather = 0.7;
        }
        faelle.push(("Feather", p, VOLL));
        let mut p = edit();
        p.masks.push(MaskInstance {
            id: MaskId("neu".into()),
            shape: MaskShape::Linear(LinearMask {
                p1: PointUv { u: 0.1, v: 0.9 },
                p2: PointUv { u: 0.2, v: 0.5 },
                feather: 0.3,
            }),
            local_adj: LocalAdjustments {
                saturation: 0.4,
                ..LocalAdjustments::default()
            },
        });
        faelle.push(("Maske dazu", p.clone(), VOLL));
        let mut getauscht = p.clone();
        getauscht.masks.swap(0, 2);
        faelle.push(("zwei Masken getauscht", getauscht, VOLL));
        let crop = edit().with_geometry(Geometry {
            crop: CropRect {
                x0: 0.1,
                y0: 0.1,
                x1: 0.9,
                y1: 0.8,
            },
            ..edit().geometry
        });
        faelle.push(("Crop", crop, VOLL));
        let winkel = edit().with_geometry(Geometry {
            straighten_angle: 3f64.to_radians(),
            ..edit().geometry
        });
        faelle.push(("Begradigen 3 Grad", winkel, VOLL));
        faelle.push(("Drag-Groesse", edit(), DRAG));
        let mut gesehen = vec![basis];
        for (name, p, size) in faelle {
            let k = schluessel(&p, size).unwrap_or_else(|| panic!("{name}: kein Schluessel"));
            assert!(
                !gesehen.contains(&k),
                "{name}: Schluessel gleich einem frueheren"
            );
            gesehen.push(k);
        }
    }

    #[test]
    fn null_maske_aendert_schluessel_nicht() {
        let basis = schluessel(&edit(), VOLL);
        let mut p = edit();
        p.masks.insert(1, null_maske());
        assert_eq!(schluessel(&p, VOLL), basis);
    }

    #[test]
    fn nan_maske_aendert_schluessel_nicht() {
        let basis = schluessel(&edit(), VOLL);
        let mut nan = null_maske();
        nan.local_adj.exposure = 0.8;
        if let MaskShape::Radial(r) = &mut nan.shape {
            r.center.u = f64::NAN;
        }
        let mut p = edit();
        p.masks.push(nan);
        assert_eq!(schluessel(&p, VOLL), basis, "NaN-Maske nicht gepackt");
    }

    #[test]
    fn lru_zwei_eintraege() {
        assert_eq!(MASK_EFFECT_ENTRIES, 2);
        let k = |size| schluessel(&edit(), size).expect("Schluessel");
        let (a, b, c) = (k([100, 50]), k([200, 100]), k([300, 150]));
        let mut cache: MaskEffectCache<u32> = MaskEffectCache::default();
        let hole = |cache: &mut MaskEffectCache<u32>, key: &MaskEffectKey, wert: u32| match cache
            .lookup(key)
        {
            Lookup::Hit(_) => true,
            Lookup::Miss(i) => {
                cache.store(i, key.clone(), wert);
                false
            }
        };
        assert!(!hole(&mut cache, &a, 1), "A: Fehlschlag");
        assert!(!hole(&mut cache, &b, 2), "B: Fehlschlag");
        assert!(hole(&mut cache, &a, 3), "A: Treffer");
        assert_eq!(cache.len(), 2);
        assert!(!hole(&mut cache, &c, 4), "C: Fehlschlag, verdraengt B");
        assert_eq!(cache.len(), 2);
        assert!(hole(&mut cache, &a, 5), "A bleibt");
        assert!(hole(&mut cache, &c, 6), "C ist da");
        assert!(!hole(&mut cache, &b, 7), "B: Fehlschlag (verdraengt)");
        // Treffer liefert den gespeicherten Wert.
        let Lookup::Hit(i) = cache.lookup(&b) else {
            panic!("B erwartet");
        };
        assert_eq!(cache.value(i), Some(&7));
    }

    #[test]
    fn geraeteverlust_leert_cache() {
        let mut cache: MaskEffectCache<u32> = MaskEffectCache::default();
        let key = schluessel(&edit(), VOLL).expect("Schluessel");
        let Lookup::Miss(i) = cache.lookup(&key) else {
            panic!("leerer Cache trifft");
        };
        cache.store(i, key.clone(), 1);
        assert_eq!(cache.len(), 1);
        cache.clear();
        assert_eq!(cache.len(), 0);
        assert!(matches!(cache.lookup(&key), Lookup::Miss(_)));
    }

    #[test]
    fn halbe_genauigkeit_zurueck() {
        // f16 -> f32 fuer `__read_mask_effect`.
        for (bits, wert) in [
            (0x0000u16, 0.0f32),
            (0x3c00, 1.0),
            (0xbc00, -1.0),
            (0x3800, 0.5),
            (0x7bff, 65504.0),
            (0x0001, 5.960_464_5e-8),
            (0x3555, 0.333_251_95),
        ] {
            assert_eq!(half_to_f32(bits), wert, "{bits:#06x}");
        }
        assert!(half_to_f32(0x7e00).is_nan());
        assert_eq!(half_to_f32(0x7c00), f32::INFINITY);
    }
}
