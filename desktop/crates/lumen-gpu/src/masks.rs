//! Lokale Masken als Uniform-Puffer fuer `develop.wgsl` (Bindung 6, N4).
//!
//! Spec N4 „GPU-Stufen und Bindungen“, Abschnitt „Koeffizienten“: die CPU
//! rechnet je Maske in f64 Koeffizienten ohne Division und schreibt sie als
//! f32. Der Shader wertet eine Verlaufsmaske mit einem Skalarprodukt und
//! einer Klemmung aus, eine Radialmaske mit `q = uv * geom.xy + geom.zw`;
//! beide danach mit `x * x * (3 - 2x)` (smoothstep ohne Division).
//!
//! Lineare Masken liegen ab `LINEAR_BASE`, radiale ab `RADIAL_BASE`, je in
//! Listenreihenfolge (Summationsreihenfolge wie im Web: linear vor radial).
//! Nicht gepackt (Beitrag exakt 0) werden Masken mit allen vier lokalen
//! Werten 0 und Masken mit nicht endlichen Eingaben (Entscheidung des
//! Spec-Autors 30).

use bytemuck::{Pod, Zeroable};
use lumen_core::mask::{
    LinearMask, LocalAdjustments, MAX_LINEAR_MASKS, MAX_RADIAL_MASKS, MaskInstance, MaskShape,
    RadialMask,
};

/// Plaetze im Puffer: alle linearen und alle radialen Masken.
pub const MASK_SLOTS: usize = MAX_LINEAR_MASKS + MAX_RADIAL_MASKS;
/// Erster Platz der linearen Masken (Prelude `LINEAR_BASE`).
pub const LINEAR_BASE: usize = 0;
/// Erster Platz der radialen Masken (Prelude `RADIAL_BASE`).
pub const RADIAL_BASE: usize = MAX_LINEAR_MASKS;
/// Erster Platz fuer Rastermasken (Raster-Naht, KI-Masken-Meilenstein nach
/// N9). In N4 ungenutzt: `Masks.counts[2]` ist immer 0, die Plaetze gibt es
/// noch nicht (`MASK_SLOTS` waechst erst mit den Rastermasken).
pub const RASTER_BASE: usize = RADIAL_BASE + MAX_RADIAL_MASKS;

/// Ein Maskenplatz (`struct MaskSlot` im WGSL), 48 Byte.
///
/// Linear: `geom = (a.x, a.y, b, 0)`, `ramp` unbenutzt (0).
/// Radial: `geom = (1/rx, 1/ry, -cu/rx, -cv/ry)`, `ramp = (s, -(1 - hf) s, 0, 0)`.
/// `local` = (exposure, contrast, saturation, temperature).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Pod, Zeroable)]
pub struct MaskSlot {
    pub geom: [f32; 4],
    pub ramp: [f32; 4],
    pub local: [f32; 4],
}

/// Masken-Puffer (`struct Masks` im WGSL), 400 Byte.
///
/// `counts` = (linear, radial, raster, reserviert); raster ist in N4 immer 0
/// (Bindung 7 ist fuer Rastermasken reserviert).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Masks {
    pub counts: [u32; 4],
    pub slots: [MaskSlot; MASK_SLOTS],
}

const _: () = assert!(std::mem::size_of::<MaskSlot>() == 48);
const _: () = assert!(std::mem::size_of::<Masks>() == 400);

/// `max(0.001, feather * 0.5)` wie `computeLinearMaskN`/`computeRadialMaskN`.
fn half_feather(feather: f64) -> f64 {
    (feather * 0.5).max(0.001)
}

fn local_vec(l: &LocalAdjustments) -> [f64; 4] {
    [l.exposure, l.contrast, l.saturation, l.temperature]
}

fn f32x4(v: [f64; 4]) -> [f32; 4] {
    v.map(|x| x as f32)
}

/// Alle Eingaben endlich (Punkte, Radien, Feather, lokale Werte).
fn endlich(m: &MaskInstance) -> bool {
    let geometrie = match &m.shape {
        MaskShape::Linear(l) => [l.p1.u, l.p1.v, l.p2.u, l.p2.v, l.feather],
        MaskShape::Radial(r) => [r.center.u, r.center.v, r.rx, r.ry, r.feather],
    };
    geometrie
        .iter()
        .chain(local_vec(&m.local_adj).iter())
        .all(|x| x.is_finite())
}

/// Koeffizienten einer Verlaufsmaske. Entartet (`len2 < 1e-8`) ergibt
/// `geom = (0, 0, -1, 0)`, also im Shader `x = 0` und Faktor 0.
fn linear_slot(l: &LinearMask, local: [f64; 4]) -> MaskSlot {
    let dx = l.p2.u - l.p1.u;
    let dy = l.p2.v - l.p1.v;
    let len2 = dx * dx + dy * dy;
    let geom = if len2 < 1e-8 {
        [0.0, 0.0, -1.0, 0.0]
    } else {
        let hf = half_feather(l.feather);
        let s = 1.0 / (2.0 * hf);
        let ax = dx / len2 * s;
        let ay = dy / len2 * s;
        let b = (-(l.p1.u * dx + l.p1.v * dy) / len2 - 0.5 + hf) * s;
        [ax, ay, b, 0.0]
    };
    MaskSlot {
        geom: f32x4(geom),
        ramp: [0.0; 4],
        local: f32x4(local),
    }
}

/// Koeffizienten einer Radialmaske; Radien wie im Shader auf >= 0.001.
fn radial_slot(r: &RadialMask, local: [f64; 4]) -> MaskSlot {
    let rx = r.rx.max(0.001);
    let ry = r.ry.max(0.001);
    let hf = half_feather(r.feather);
    let s = 1.0 / (2.0 * hf);
    MaskSlot {
        geom: f32x4([1.0 / rx, 1.0 / ry, -r.center.u / rx, -r.center.v / ry]),
        ramp: f32x4([s, -(1.0 - hf) * s, 0.0, 0.0]),
        local: f32x4(local),
    }
}

/// Packt `masks` (Store-Reihenfolge) in den Uniform-Puffer: lineare ab
/// `LINEAR_BASE`, radiale ab `RADIAL_BASE`, je in Listenreihenfolge. Masken
/// mit allen lokalen Werten 0 oder nicht endlichen Eingaben fallen weg;
/// mehr als `MAX_LINEAR_MASKS`/`MAX_RADIAL_MASKS` je Art (der Store laesst
/// das nicht zu) werden abgeschnitten.
pub fn pack_masks(masks: &[MaskInstance]) -> Masks {
    let mut out = Masks::zeroed();
    let mut n_lin = 0usize;
    let mut n_rad = 0usize;
    for m in masks {
        let local = local_vec(&m.local_adj);
        if local == [0.0; 4] || !endlich(m) {
            continue;
        }
        match &m.shape {
            MaskShape::Linear(l) if n_lin < MAX_LINEAR_MASKS => {
                out.slots[LINEAR_BASE + n_lin] = linear_slot(l, local);
                n_lin += 1;
            }
            MaskShape::Radial(r) if n_rad < MAX_RADIAL_MASKS => {
                out.slots[RADIAL_BASE + n_rad] = radial_slot(r, local);
                n_rad += 1;
            }
            _ => {}
        }
    }
    out.counts = [n_lin as u32, n_rad as u32, 0, 0];
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::mask::{MaskId, PointUv};
    use std::mem::{offset_of, size_of};

    fn pt(u: f64, v: f64) -> PointUv {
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

    fn lin(id: &str, p1: PointUv, p2: PointUv, feather: f64, l: LocalAdjustments) -> MaskInstance {
        MaskInstance {
            id: MaskId(id.into()),
            shape: MaskShape::Linear(LinearMask { p1, p2, feather }),
            local_adj: l,
        }
    }

    fn rad(
        id: &str,
        c: PointUv,
        rx: f64,
        ry: f64,
        feather: f64,
        l: LocalAdjustments,
    ) -> MaskInstance {
        MaskInstance {
            id: MaskId(id.into()),
            shape: MaskShape::Radial(RadialMask {
                center: c,
                rx,
                ry,
                feather,
            }),
            local_adj: l,
        }
    }

    /// Shader-Formel der Verlaufsmaske in f32 (wie `develop.wgsl`).
    fn shader_linear(s: &MaskSlot, uv: [f32; 2]) -> f32 {
        let x = (uv[0] * s.geom[0] + uv[1] * s.geom[1] + s.geom[2]).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    }

    #[test]
    fn degenerierter_verlauf_null() {
        let m = lin(
            "a",
            pt(0.3, 0.3),
            pt(0.3, 0.3),
            0.5,
            lokal(1.0, 0.0, 0.0, 0.0),
        );
        let p = pack_masks(std::slice::from_ref(&m));
        assert_eq!(p.counts, [1, 0, 0, 0]);
        let s = p.slots[LINEAR_BASE];
        assert_eq!(s.geom, [0.0, 0.0, -1.0, 0.0]);
        for uv in [[0.0, 0.0], [0.3, 0.3], [1.0, 1.0], [0.5, 0.2]] {
            assert_eq!(shader_linear(&s, uv), 0.0, "uv {uv:?}");
            let f = m.shape.factor(pt(f64::from(uv[0]), f64::from(uv[1])));
            assert_eq!(f, 0.0, "factor bei {uv:?}");
        }
    }

    #[test]
    fn null_masken_fallen_weg() {
        let null = lokal(0.0, 0.0, 0.0, 0.0);
        let masken = [
            lin("l0", pt(0.1, 0.1), pt(0.9, 0.9), 0.2, null),
            rad("r0", pt(0.5, 0.5), 0.3, 0.3, 0.1, lokal(0.5, 0.0, 0.0, 0.0)),
            lin(
                "l1",
                pt(0.2, 0.1),
                pt(0.2, 0.9),
                0.2,
                lokal(0.0, 0.2, 0.0, 0.0),
            ),
            rad("r1", pt(0.4, 0.5), 0.3, 0.3, 0.1, null),
            lin("l2", pt(0.3, 0.1), pt(0.3, 0.9), 0.2, null),
            lin(
                "l3",
                pt(0.4, 0.1),
                pt(0.4, 0.9),
                0.2,
                lokal(0.0, 0.0, 0.0, -0.3),
            ),
            rad("r2", pt(0.6, 0.5), 0.3, 0.3, 0.1, lokal(0.0, 0.0, 0.7, 0.0)),
        ];
        let p = pack_masks(&masken);
        assert_eq!(p.counts, [2, 2, 0, 0]);
        // Reihenfolge der uebrigen bleibt: l1, l3 bzw. r0, r2.
        assert_eq!(p.slots[LINEAR_BASE].local, [0.0, 0.2, 0.0, 0.0]);
        assert_eq!(p.slots[LINEAR_BASE + 1].local, [0.0, 0.0, 0.0, -0.3]);
        assert_eq!(p.slots[RADIAL_BASE].local, [0.5, 0.0, 0.0, 0.0]);
        assert_eq!(p.slots[RADIAL_BASE + 1].local, [0.0, 0.0, 0.7, 0.0]);
        // Unbenutzte Plaetze bleiben 0.
        assert_eq!(p.slots[LINEAR_BASE + 2], MaskSlot::default());
        assert_eq!(p.slots[RADIAL_BASE + 2], MaskSlot::default());
        // Nur Null-Masken: nichts gepackt.
        let leer = pack_masks(&[masken[0].clone(), masken[3].clone()]);
        assert_eq!(leer, Masks::zeroed());
    }

    #[test]
    fn nicht_endliche_maske_nicht_gepackt() {
        let l = lokal(1.0, 0.0, 0.0, 0.0);
        let masken = [
            lin("nan-p1", pt(f64::NAN, 0.1), pt(0.5, 0.9), 0.2, l),
            rad("inf-rx", pt(0.5, 0.5), f64::INFINITY, 0.3, 0.1, l),
            lin("nan-feather", pt(0.1, 0.1), pt(0.5, 0.9), f64::NAN, l),
            rad("ninf-c", pt(f64::NEG_INFINITY, 0.5), 0.3, 0.3, 0.1, l),
            rad("nan-feather", pt(0.5, 0.5), 0.3, 0.3, f64::NAN, l),
            lin(
                "nan-lokal",
                pt(0.1, 0.1),
                pt(0.5, 0.9),
                0.2,
                lokal(f64::NAN, 0.0, 0.0, 0.0),
            ),
        ];
        let p = pack_masks(&masken);
        assert_eq!(p.counts, [0, 0, 0, 0]);
        assert_eq!(p, Masks::zeroed());
        // Eine endliche Maske daneben wird weiter gepackt.
        let mut mit = masken.to_vec();
        mit.insert(2, lin("ok", pt(0.1, 0.1), pt(0.5, 0.9), 0.2, l));
        let p = pack_masks(&mit);
        assert_eq!(p.counts, [1, 0, 0, 0]);
        assert!(p.slots[LINEAR_BASE].geom.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn linear_vor_radial() {
        let masken = [
            rad("r1", pt(0.5, 0.5), 0.3, 0.3, 0.1, lokal(1.0, 0.0, 0.0, 0.0)),
            lin(
                "l1",
                pt(0.1, 0.1),
                pt(0.9, 0.9),
                0.2,
                lokal(2.0, 0.0, 0.0, 0.0),
            ),
            rad("r2", pt(0.4, 0.4), 0.2, 0.3, 0.1, lokal(3.0, 0.0, 0.0, 0.0)),
            lin(
                "l2",
                pt(0.1, 0.9),
                pt(0.9, 0.1),
                0.2,
                lokal(-1.0, 0.0, 0.0, 0.0),
            ),
        ];
        let p = pack_masks(&masken);
        assert_eq!(p.counts, [2, 2, 0, 0]);
        let belichtung = |i: usize| p.slots[i].local[0];
        assert_eq!(LINEAR_BASE, 0);
        assert_eq!(RADIAL_BASE, MAX_LINEAR_MASKS);
        assert_eq!(belichtung(LINEAR_BASE), 2.0);
        assert_eq!(belichtung(LINEAR_BASE + 1), -1.0);
        assert_eq!(belichtung(RADIAL_BASE), 1.0);
        assert_eq!(belichtung(RADIAL_BASE + 1), 3.0);
        // Radial: geom = (1/rx, 1/ry, -cu/rx, -cv/ry).
        let r2 = p.slots[RADIAL_BASE + 1].geom;
        let erwartet = [1.0 / 0.2, 1.0 / 0.3, -0.4 / 0.2, -0.4 / 0.3].map(|x: f64| x as f32);
        assert_eq!(r2, erwartet);
    }

    #[test]
    fn zu_viele_masken_abgeschnitten() {
        let l = lokal(0.5, 0.0, 0.0, 0.0);
        let masken: Vec<MaskInstance> = (0..MAX_LINEAR_MASKS + 2)
            .map(|i| {
                lin(
                    &format!("l{i}"),
                    pt(0.1, 0.1),
                    pt(0.9, 0.9),
                    0.1 * i as f64,
                    l,
                )
            })
            .collect();
        let p = pack_masks(&masken);
        assert_eq!(p.counts[0] as usize, MAX_LINEAR_MASKS);
        assert_eq!(p.slots[RADIAL_BASE], MaskSlot::default());
    }

    /// (Name, Offset) der Mitglieder eines naga-Structs.
    fn mitglieder(
        module: &naga::Module,
        ty: naga::Handle<naga::Type>,
    ) -> (Vec<(String, usize)>, usize) {
        let naga::TypeInner::Struct { members, span } = &module.types[ty].inner else {
            panic!("kein Struct: {:?}", module.types[ty].inner);
        };
        (
            members
                .iter()
                .map(|m| (m.name.clone().unwrap_or_default(), m.offset as usize))
                .collect(),
            *span as usize,
        )
    }

    #[test]
    fn masken_layout_wie_wgsl() {
        let src = crate::shader::develop_wgsl();
        let module = naga::front::wgsl::parse_str(&src)
            .unwrap_or_else(|e| panic!("WGSL nicht lesbar:\n{}", e.emit_to_string(&src)));
        let globals: Vec<_> = module
            .global_variables
            .iter()
            .filter(|(_, g)| {
                g.space == naga::AddressSpace::Uniform
                    && g.binding.as_ref().is_some_and(|b| b.binding == 6)
            })
            .collect();
        assert_eq!(globals.len(), 1, "genau ein Masks-Puffer an Bindung 6");
        let (masks, span) = mitglieder(&module, globals[0].1.ty);
        assert_eq!(
            masks,
            [
                ("counts".to_owned(), offset_of!(Masks, counts)),
                ("slots".to_owned(), offset_of!(Masks, slots)),
            ]
        );
        assert_eq!(span, size_of::<Masks>());
        assert_eq!(size_of::<Masks>(), 400);
        // slots: array<MaskSlot, MASK_SLOTS> mit Schrittweite 48.
        let naga::TypeInner::Struct { members, .. } = &module.types[globals[0].1.ty].inner else {
            unreachable!();
        };
        let naga::TypeInner::Array { base, size, stride } = module.types[members[1].ty].inner
        else {
            panic!("slots ist kein Array");
        };
        assert_eq!(stride as usize, size_of::<MaskSlot>());
        assert_eq!(
            size,
            naga::ArraySize::Constant(std::num::NonZeroU32::new(MASK_SLOTS as u32).unwrap())
        );
        let (slot, slot_span) = mitglieder(&module, base);
        assert_eq!(
            slot,
            [
                ("geom".to_owned(), offset_of!(MaskSlot, geom)),
                ("ramp".to_owned(), offset_of!(MaskSlot, ramp)),
                ("local".to_owned(), offset_of!(MaskSlot, local)),
            ]
        );
        assert_eq!(slot_span, 48);
        assert_eq!(size_of::<MaskSlot>(), 48);
    }
}
