//! Entwicklungs-Parameter aus `lumen_core::Adjustments` und ihr Uniform-Puffer.
//!
//! Einziger Eingangsvertrag ist das typisierte `Adjustments` (Ruling 6).
//! JSON wird mit serde gelesen (`deny_unknown_fields`), nie von Hand.

use crate::denoise::NoiseModel;
use bytemuck::{Pod, Zeroable};
use lumen_core::adjustments::{Adjustments, HSL_SIGMA, HslAxis, normalize_process_version};
use lumen_core::lens::{LensCorrection, clamp_lens};
use lumen_core::mask::MaskInstance;
use lumen_core::transform::{
    CropRect, crop_output_size, uv_transform_matrix, uv_transform_matrix_f64,
};

/// Geometrie eines Render-Durchlaufs (N4): Zuschnitt, Begradigung und
/// Objektivkorrektur. `Default` = Identitaet (kein Zuschnitt, Winkel 0,
/// Linse 0).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Geometry {
    pub crop: CropRect,
    /// Begradigungswinkel in Radiant wie `straightenAngle` im Store
    /// (`uv_transform_matrix`, positiv = Bild dreht im Uhrzeigersinn).
    pub straighten_angle: f64,
    pub lens: LensCorrection,
}

/// Parameter eines Render-Durchlaufs. Die Prozessversion ist normalisiert
/// (fehlend = PV1 wie `normalizeProcessVersion` im Edit-State).
#[derive(Debug, Clone, PartialEq)]
pub struct DevelopParams {
    pub adjustments: Adjustments,
    /// Original anzeigen: der Shader gibt die Quelle zurueck (`shaders.ts:283`),
    /// Regler, HSL und Kurve wirken nicht. Nicht im Verlauf (Store `set_bypass`).
    pub bypass: bool,
    /// Zuschnitt, Winkel, Linse (N4; im Shader ueber `Geo`, Bindung 5).
    /// `output_size` folgt dem Zuschnitt.
    pub geometry: Geometry,
    /// Lokale Masken in Store-Reihenfolge; `pack_masks` sortiert nach Art
    /// (`Masks`, Bindung 6).
    pub masks: Vec<MaskInstance>,
    /// Rauschmodell des Entrauschens (N5 Task 5); `None` = keins.
    pub noise: Option<NoiseModel>,
}

impl DevelopParams {
    /// Kopiert die Regler; `process_version` danach immer `Some`, `bypass`
    /// aus, Geometrie Identitaet, keine Masken.
    pub fn from_adjustments(a: &Adjustments) -> DevelopParams {
        let mut adjustments = a.clone();
        adjustments.process_version = Some(normalize_process_version(a.process_version));
        DevelopParams {
            adjustments,
            bypass: false,
            geometry: Geometry::default(),
            masks: Vec::new(),
            noise: None,
        }
    }

    /// Gleiche Regler mit gesetztem Bypass-Flag.
    pub fn with_bypass(self, b: bool) -> Self {
        DevelopParams { bypass: b, ..self }
    }

    /// Gleiche Regler mit Geometrie `g`.
    pub fn with_geometry(self, g: Geometry) -> Self {
        DevelopParams {
            geometry: g,
            ..self
        }
    }

    /// Gleiche Regler mit den Masken `m`.
    pub fn with_masks(self, m: Vec<MaskInstance>) -> Self {
        DevelopParams { masks: m, ..self }
    }

    /// Gleiche Regler mit dem Rauschmodell `n`.
    pub fn with_noise(self, n: Option<NoiseModel>) -> Self {
        DevelopParams { noise: n, ..self }
    }
}

/// Groesse des Ausgabeziels in Pixeln fuer eine Quelle `src_w` x `src_h`:
/// `crop_output_size` des Zuschnitts (Identitaet = Quellgroesse).
pub fn output_size(src_w: u32, src_h: u32, p: &DevelopParams) -> [u32; 2] {
    let s = crop_output_size(src_w, src_h, &p.geometry.crop);
    [s.width, s.height]
}

/// TCA-Schwelle des Web-Shaders (`abs(u_lensTcaR) > 0.001`).
const TCA_THRESHOLD: f64 = 0.001;

/// Bezug eines Renders (N8 Task 5): welcher Ausschnitt der Quelle
/// hochgeladen ist und welche Kachel der Ausgabe gerendert wird. Alle
/// aufloesungsabhaengigen Groessen (Seitenverhaeltnis, UV-Matrix,
/// Entrauschen-Stufen) kommen aus der ganzen Quelle bzw. Ausgabe, nie aus
/// Fenster oder Kachel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderRef {
    /// Groesse der ganzen Quelle in Pixeln.
    pub src_size: [u32; 2],
    /// x, y, w, h des hochgeladenen Quell-Ausschnitts in der ganzen Quelle
    /// (= Groesse der `SourceTexture`).
    pub window: [u32; 4],
    /// Groesse der ganzen Ausgabe in Pixeln.
    pub out_size: [u32; 2],
    /// x, y, w, h der Kachel in der ganzen Ausgabe (= Groesse des Ziels).
    pub out_tile: [u32; 4],
}

impl RenderRef {
    /// Ganze Quelle `src_w` x `src_h`, ganze Ausgabe `out` (Editor,
    /// Vorschaubilder).
    pub fn whole(src_w: u32, src_h: u32, out: [u32; 2]) -> RenderRef {
        RenderRef {
            src_size: [src_w, src_h],
            window: [0, 0, src_w, src_h],
            out_size: out,
            out_tile: [0, 0, out[0], out[1]],
        }
    }

    /// Fenster = ganze Quelle.
    pub fn window_is_whole(&self) -> bool {
        self.window == [0, 0, self.src_size[0], self.src_size[1]]
    }

    /// Kachel = ganze Ausgabe.
    pub fn tile_is_whole(&self) -> bool {
        self.out_tile == [0, 0, self.out_size[0], self.out_size[1]]
    }

    /// Lange Kante der ganzen Quelle (Bezug der Entrauschen-Stufen).
    pub fn src_long_edge(&self) -> u32 {
        self.src_size[0].max(self.src_size[1])
    }

    /// Prueft Fenster und Kachel: nicht leer, ganz innerhalb von Quelle
    /// bzw. Ausgabe. `Err` mit einer Beschreibung sonst.
    pub fn check(&self) -> Result<(), String> {
        let innen = |r: [u32; 4], ganz: [u32; 2]| {
            r[2] > 0
                && r[3] > 0
                && u64::from(r[0]) + u64::from(r[2]) <= u64::from(ganz[0])
                && u64::from(r[1]) + u64::from(r[3]) <= u64::from(ganz[1])
        };
        if !innen(self.window, self.src_size) {
            return Err(format!(
                "Fenster {:?} liegt nicht in der Quelle {:?}",
                self.window, self.src_size
            ));
        }
        if !innen(self.out_tile, self.out_size) {
            return Err(format!(
                "Kachel {:?} liegt nicht in der Ausgabe {:?}",
                self.out_tile, self.out_size
            ));
        }
        Ok(())
    }
}

/// Geometrie-Uniform fuer `develop.wgsl` (`struct Geo`, Bindung 5,
/// `VERTEX | FRAGMENT`), 96 Byte.
///
/// `uv_c0..c2` = Spalten der UV-Matrix (Ziel-UV -> Quell-UV der ganzen
/// Quelle, `uv_transform_matrix`, column-major, w = 0; bei einer Kachel
/// vorne mit Kachel-UV -> Ausgabe-UV multipliziert); `lens` = (distortion,
/// vignette, tca_r, tca_b) nach `clamp_lens`; `flags` = (Verzeichnung
/// rechnen, Vignette, TCA, 0) als 0/1; `src_win` = (offset_u, offset_v,
/// scale_u, scale_v) des hochgeladenen Fensters (N8 Task 5): Quell-Texturen
/// werden bei `src_win.xy + uv * src_win.zw` gelesen, Identitaet
/// `(0, 0, 1, 1)`. Der Test `geo_layout_wie_wgsl` vergleicht jeden Offset
/// per naga mit dem Shader.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Geo {
    pub uv_c0: [f32; 4],
    pub uv_c1: [f32; 4],
    pub uv_c2: [f32; 4],
    pub lens: [f32; 4],
    pub flags: [u32; 4],
    pub src_win: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<Geo>() == 96);

/// Fenster-Identitaet von `Geo::src_win`.
pub const SRC_WIN_IDENTITY: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

impl Geo {
    /// Aus der Geometrie von `p` fuer eine Quelle `src_w` x `src_h`
    /// (Seitenverhaeltnis = `src_w / src_h` wie `aspectOf` in `Canvas.tsx`).
    /// Flags: x = Verzeichnung != 0 oder TCA aktiv, y = Vignette != 0,
    /// z = |tcaR| > 0,001 oder |tcaB| > 0,001 (Web-Schwelle).
    pub fn new(p: &DevelopParams, src_w: u32, src_h: u32) -> Geo {
        let g = &p.geometry;
        let aspect = f64::from(src_w) / f64::from(src_h);
        let m = uv_transform_matrix(&g.crop, g.straighten_angle, aspect);
        let lens = clamp_lens(g.lens);
        let tca = lens.tca_r.abs() > TCA_THRESHOLD || lens.tca_b.abs() > TCA_THRESHOLD;
        Geo {
            uv_c0: [m[0], m[1], m[2], 0.0],
            uv_c1: [m[3], m[4], m[5], 0.0],
            uv_c2: [m[6], m[7], m[8], 0.0],
            lens: [
                lens.distortion as f32,
                lens.vignette as f32,
                lens.tca_r as f32,
                lens.tca_b as f32,
            ],
            flags: [
                u32::from(lens.distortion != 0.0 || tca),
                u32::from(lens.vignette != 0.0),
                u32::from(tca),
                0,
            ],
            src_win: SRC_WIN_IDENTITY,
        }
    }

    /// Wie `new` fuer den Bezug `r` (N8 Task 5): Seitenverhaeltnis aus der
    /// ganzen Quelle; bei einer Kachel UV-Matrix der ganzen Ausgabe (f64)
    /// mal Kachel-UV -> Ausgabe-UV, erst danach auf f32 gerundet; `src_win`
    /// aus Fenster und Quellgroesse. Ganze Kachel und ganzes Fenster sind
    /// bytegleich `new(p, src_w, src_h)`.
    pub fn for_ref(p: &DevelopParams, r: &RenderRef) -> Geo {
        let [sw, sh] = r.src_size;
        let mut geo = Geo::new(p, sw, sh);
        if !r.tile_is_whole() {
            let g = &p.geometry;
            let aspect = f64::from(sw) / f64::from(sh);
            let m = uv_transform_matrix_f64(&g.crop, g.straighten_angle, aspect);
            let [ow, oh] = r.out_size.map(f64::from);
            let [tx, ty, tw, th] = r.out_tile.map(f64::from);
            // Kachel-UV -> Ausgabe-UV: (tx + u * tw) / ow, (ty + v * th) / oh.
            let (sx, sy, ox, oy) = (tw / ow, th / oh, tx / ow, ty / oh);
            let c0 = [m[0] * sx, m[1] * sx, m[2] * sx];
            let c1 = [m[3] * sy, m[4] * sy, m[5] * sy];
            let c2: [f64; 3] = std::array::from_fn(|i| ox * m[i] + oy * m[3 + i] + m[6 + i]);
            geo.uv_c0 = [c0[0] as f32, c0[1] as f32, c0[2] as f32, 0.0];
            geo.uv_c1 = [c1[0] as f32, c1[1] as f32, c1[2] as f32, 0.0];
            geo.uv_c2 = [c2[0] as f32, c2[1] as f32, c2[2] as f32, 0.0];
        }
        if !r.window_is_whole() {
            let [x, y, w, h] = r.window.map(f64::from);
            let [sw, sh] = [f64::from(sw), f64::from(sh)];
            // Fenster-UV = (uv * Quelle - xy) / wh.
            geo.src_win = [
                (0.0 - x / w) as f32,
                (0.0 - y / h) as f32,
                (sw / w) as f32,
                (sh / h) as f32,
            ];
        }
        geo
    }
}

/// Bits von `Uniforms::flags` (N5 Ruling 1). Der Shader bekommt sie per
/// Codegen als `FLAG_*` (`shader::codegen_table`).
pub mod flag {
    /// Stufe 7c (Tonkurve) aktiv, sobald `tone_curve` gesetzt ist, auch fuer
    /// die Identitaetskurve (`webgl.ts:736`).
    pub const TONE_CURVE: u32 = 1;
    /// Bypass (`DevelopParams::bypass`): Ausgabe = Quelle.
    pub const BYPASS: u32 = 2;
    /// An Bindung 8 haengt ein Eintrag der Masken-Wirkung, nicht der
    /// 1x1-Platzhalter (E3 a); setzt `Developer::encode`.
    pub const MASK_EFFECT: u32 = 4;
    /// An Bindung 9 haengt ein Eintrag des Detail-Caches (N5 Task 3).
    pub const DETAIL: u32 = 8;
}

/// Uniform-Puffer fuer `develop.wgsl` (`struct Params`), 160 Byte. Layout
/// nach den WGSL-Uniform-Regeln: Skalare 4-Byte-,
/// `array<vec4<f32>, 2>` 16-Byte-ausgerichtet. Der Test
/// `uniform_layout_wie_wgsl` vergleicht jeden Offset per naga mit dem Shader.
/// Seit N5 (Ruling 1) stehen die Schalter als Bitfeld `flags` (`flag::*`)
/// an Byte 44, die Detail-Regler an 48..56; `target_size` (seit N4
/// ungenutzt) entfaellt.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Uniforms {
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    pub temperature: f32,
    pub tint: f32,
    pub vibrance: f32,
    pub saturation: f32,
    pub process_version: u32,
    /// Schalter-Bits `flag::*`. `new` setzt `TONE_CURVE` und `BYPASS` aus
    /// den Parametern; `MASK_EFFECT` und `DETAIL` haengen am gebundenen
    /// Cache-Eintrag und setzt `Developer::encode` per `mit_masken_wirkung`
    /// bzw. `mit_detail_cache`.
    pub flags: u32,
    /// Stufe 7c2 Lichterrettung (`shaders.ts:373`), aktiv bei > 0,001.
    pub highlight_recovery: f32,
    /// Stufe 7d Schaerfen (N5 Task 3), aktiv bei > 0,001.
    pub sharpness: f32,
    /// Stufe 7e lokaler Kontrast (N5 Task 3), aktiv bei |x| > 0,001.
    pub local_contrast: f32,
    /// Immer 0 (Ausrichtung der HSL-Arrays auf 16 Byte).
    pub _reserve: u32,
    /// HSL-Regler je Achse, Kanal i in `[i / 4][i % 4]` (`HslChannel::ALL`).
    pub hsl_hue: [[f32; 4]; 2],
    pub hsl_sat: [[f32; 4]; 2],
    pub hsl_lum: [[f32; 4]; 2],
}

/// 8 Kanaele einer HSL-Achse als zwei vec4 (Reihenfolge `HslChannel::ALL`).
fn axis_vec4(axis: &HslAxis) -> [[f32; 4]; 2] {
    let v = axis.to_array();
    let mut out = [[0.0; 4]; 2];
    for (i, x) in v.iter().enumerate() {
        out[i / 4][i % 4] = *x as f32;
    }
    out
}

impl Uniforms {
    /// f64 -> f32; `hsl: None` -> alle HSL-Felder 0 (wie WebGL bei null).
    pub fn new(p: &DevelopParams) -> Uniforms {
        let a = &p.adjustments;
        let (hsl_hue, hsl_sat, hsl_lum) = match &a.hsl {
            Some(h) => (
                axis_vec4(&h.hue),
                axis_vec4(&h.saturation),
                axis_vec4(&h.luminance),
            ),
            None => ([[0.0; 4]; 2], [[0.0; 4]; 2], [[0.0; 4]; 2]),
        };
        Uniforms {
            exposure: a.exposure as f32,
            contrast: a.contrast as f32,
            highlights: a.highlights as f32,
            shadows: a.shadows as f32,
            whites: a.whites as f32,
            blacks: a.blacks as f32,
            temperature: a.temperature as f32,
            tint: a.tint as f32,
            vibrance: a.vibrance as f32,
            saturation: a.saturation as f32,
            process_version: u32::from(u8::from(normalize_process_version(a.process_version))),
            flags: setze(0, flag::TONE_CURVE, a.tone_curve.is_some())
                | setze(0, flag::BYPASS, p.bypass),
            highlight_recovery: a.highlight_recovery as f32,
            sharpness: a.sharpness as f32,
            local_contrast: a.local_contrast as f32,
            _reserve: 0,
            hsl_hue,
            hsl_sat,
            hsl_lum,
        }
    }

    /// Bit `flag::MASK_EFFECT`: `true`, wenn an Bindung 8 ein Eintrag der
    /// Masken-Wirkung gebunden ist (E3 a).
    #[must_use]
    pub fn mit_masken_wirkung(self, an: bool) -> Uniforms {
        Uniforms {
            flags: setze(self.flags, flag::MASK_EFFECT, an),
            ..self
        }
    }

    /// Bit `flag::DETAIL`: `true`, wenn an Bindung 9 ein Eintrag des
    /// Detail-Caches gebunden ist (N5 Task 3).
    #[must_use]
    pub fn mit_detail_cache(self, an: bool) -> Uniforms {
        Uniforms {
            flags: setze(self.flags, flag::DETAIL, an),
            ..self
        }
    }
}

/// `flags` mit gesetztem (`an`) bzw. geloeschtem Bit `bit`.
fn setze(flags: u32, bit: u32, an: bool) -> u32 {
    if an { flags | bit } else { flags & !bit }
}

/// Eintraege der HSL-Mischer-Tabelle ueber den Farbtonkreis (F10).
pub const HSL_LUT_SIZE: usize = 512;

/// Center-Hues der 8 Kanaele (Reihenfolge `HslChannel::ALL`), wie die
/// Literale in `shaders.ts`.
pub const HSL_CENTERS: [f32; 8] = [0.0, 0.0833, 0.1667, 0.3333, 0.5, 0.6667, 0.75, 0.8333];

/// Tabelle des HSL-Mischers fuer `develop.wgsl` (Binding 3): Eintrag `i`
/// gilt fuer Farbton `i / HSL_LUT_SIZE` und haelt die gewichteten Anteile
/// `(d_hue, d_sat, d_lum) / w_sum` sowie 1.0, wenn `w_sum > 1e-4` (sonst 0).
/// Ersetzt 8 Gauss-Gewichte pro Pixel (UHD 630: 2,6 ms je Frame).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct HslLut {
    pub e: [[f32; 4]; HSL_LUT_SIZE],
}

impl HslLut {
    /// Gleiche Formel wie die Schleife in `shaders.ts`, in f32.
    pub fn new(u: &Uniforms) -> HslLut {
        let inv_s2 = 1.0 / (HSL_SIGMA as f32 * HSL_SIGMA as f32);
        let mut e = [[0.0f32; 4]; HSL_LUT_SIZE];
        for (n, eintrag) in e.iter_mut().enumerate() {
            let h = n as f32 / HSL_LUT_SIZE as f32;
            let mut acc = [0.0f32; 4];
            for (i, c) in HSL_CENTERS.iter().enumerate() {
                let mut dx = (h - c).abs();
                dx = dx.min(1.0 - dx);
                let w = (-(dx * dx) * inv_s2).exp();
                acc[0] += w * u.hsl_hue[i >> 2][i & 3];
                acc[1] += w * u.hsl_sat[i >> 2][i & 3];
                acc[2] += w * u.hsl_lum[i >> 2][i & 3];
                acc[3] += w;
            }
            *eintrag = if acc[3] > 1e-4 {
                [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3], 1.0]
            } else {
                [0.0; 4]
            };
        }
        HslLut { e }
    }
}

/// Schwelle, ab der `shaders.ts` eine Detail-Stufe ausfuehrt (`> 0.001`,
/// lokaler Kontrast `abs(...) > 0.001`).
pub const STAGE_THRESHOLD: f64 = 0.001;

/// `true`, wenn Schaerfen oder lokaler Kontrast aktiv ist (Schwellen wie im
/// GLSL); dann braucht Develop den Detail-Cache (N5 Task 3).
pub fn detail_active(a: &Adjustments) -> bool {
    a.sharpness > STAGE_THRESHOLD || a.local_contrast.abs() > STAGE_THRESHOLD
}

/// `true`, wenn das Entrauschen (Luminanz oder Farbe) aktiv ist (Schwelle
/// wie die Detail-Stufen, `> 0.001`); `noiseReductionDetail` allein
/// schaltet nichts ein (N5 Task 5).
pub fn denoise_active(a: &Adjustments) -> bool {
    // Nicht endliche Regler zaehlen als 0 wie in `wirksame_regler` (Review
    // r2 GPU-2).
    let an = |v: f64| v.is_finite() && v > STAGE_THRESHOLD;
    an(a.noise_reduction) || an(a.noise_reduction_color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::adjustments::{
        Adjustments, HslAdjustments, HslChannel, ProcessVersion, ToneCurve, ToneCurvePoint,
    };
    use std::mem::{offset_of, size_of};

    /// Rust-Offsets je WGSL-Mitgliedsname (snake_case wie im Shader).
    fn rust_offsets() -> Vec<(&'static str, usize)> {
        vec![
            ("exposure", offset_of!(Uniforms, exposure)),
            ("contrast", offset_of!(Uniforms, contrast)),
            ("highlights", offset_of!(Uniforms, highlights)),
            ("shadows", offset_of!(Uniforms, shadows)),
            ("whites", offset_of!(Uniforms, whites)),
            ("blacks", offset_of!(Uniforms, blacks)),
            ("temperature", offset_of!(Uniforms, temperature)),
            ("tint", offset_of!(Uniforms, tint)),
            ("vibrance", offset_of!(Uniforms, vibrance)),
            ("saturation", offset_of!(Uniforms, saturation)),
            ("process_version", offset_of!(Uniforms, process_version)),
            ("flags", offset_of!(Uniforms, flags)),
            (
                "highlight_recovery",
                offset_of!(Uniforms, highlight_recovery),
            ),
            ("sharpness", offset_of!(Uniforms, sharpness)),
            ("local_contrast", offset_of!(Uniforms, local_contrast)),
            ("_reserve", offset_of!(Uniforms, _reserve)),
            ("hsl_hue", offset_of!(Uniforms, hsl_hue)),
            ("hsl_sat", offset_of!(Uniforms, hsl_sat)),
            ("hsl_lum", offset_of!(Uniforms, hsl_lum)),
        ]
    }

    #[test]
    fn uniform_layout_wie_wgsl() {
        let src = crate::shader::develop_wgsl();
        let module = naga::front::wgsl::parse_str(&src)
            .unwrap_or_else(|e| panic!("WGSL nicht lesbar:\n{}", e.emit_to_string(&src)));
        let globals: Vec<_> = module
            .global_variables
            .iter()
            .filter(|(_, g)| {
                g.space == naga::AddressSpace::Uniform
                    && g.binding.as_ref().is_some_and(|b| b.binding == 0)
            })
            .collect();
        assert_eq!(globals.len(), 1, "genau ein Params-Puffer erwartet");
        let ty = &module.types[globals[0].1.ty];
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("Uniform ist kein Struct: {:?}", ty.inner);
        };
        let wgsl: Vec<(String, usize)> = members
            .iter()
            .map(|m| (m.name.clone().unwrap_or_default(), m.offset as usize))
            .collect();
        let rust: Vec<(String, usize)> = rust_offsets()
            .into_iter()
            .map(|(n, o)| (n.to_owned(), o))
            .collect();
        assert_eq!(wgsl, rust);
        assert_eq!(*span as usize, size_of::<Uniforms>());
        assert_eq!(size_of::<Uniforms>(), 160);
        assert_eq!(offset_of!(Uniforms, process_version), 40);
        assert_eq!(offset_of!(Uniforms, flags), 44);
        assert_eq!(offset_of!(Uniforms, highlight_recovery), 48);
        assert_eq!(offset_of!(Uniforms, sharpness), 52);
        assert_eq!(offset_of!(Uniforms, local_contrast), 56);
        assert_eq!(offset_of!(Uniforms, hsl_hue), 64);
    }

    #[test]
    fn flags_bits() {
        // Ruling 1: ein Bit je Schalter, sonst 0.
        let basis = DevelopParams::from_adjustments(&Adjustments::new_image());
        let u = Uniforms::new(&basis);
        assert_eq!(u.flags, 0);
        assert_eq!(u._reserve, 0);
        let kurve = DevelopParams::from_adjustments(&mit(|a| a.tone_curve = Some(s_kurve())));
        assert_eq!(Uniforms::new(&kurve).flags, flag::TONE_CURVE);
        assert_eq!(flag::TONE_CURVE, 1);
        assert_eq!(
            Uniforms::new(&basis.clone().with_bypass(true)).flags,
            flag::BYPASS
        );
        assert_eq!(flag::BYPASS, 2);
        assert_eq!(u.mit_masken_wirkung(true).flags, flag::MASK_EFFECT);
        assert_eq!(flag::MASK_EFFECT, 4);
        assert_eq!(u.mit_detail_cache(true).flags, flag::DETAIL);
        assert_eq!(flag::DETAIL, 8);
        // Schalter sind unabhaengig: setzen und loeschen laesst die anderen Bits.
        let alle = Uniforms::new(&kurve.with_bypass(true))
            .mit_masken_wirkung(true)
            .mit_detail_cache(true);
        assert_eq!(alle.flags, 15);
        assert_eq!(alle.mit_masken_wirkung(false).flags, 11);
        assert_eq!(alle.mit_detail_cache(false).flags, 7);
    }

    #[test]
    fn detail_schwellen() {
        // Wie shaders.ts: Schaerfen bei > 0.001, lokaler Kontrast bei
        // abs(...) > 0.001.
        assert_eq!(STAGE_THRESHOLD, 0.001);
        assert!(!detail_active(&Adjustments::new_image()));
        assert!(!detail_active(&mit(|a| a.sharpness = 0.001)));
        assert!(detail_active(&mit(|a| a.sharpness = 0.0011)));
        assert!(!detail_active(&mit(|a| a.local_contrast = -0.001)));
        assert!(detail_active(&mit(|a| a.local_contrast = -0.0011)));
        assert!(detail_active(&mit(|a| a.local_contrast = 0.0011)));
        // Lichterrettung und Entrauschen lesen keinen Detail-Cache.
        assert!(!detail_active(&mit(|a| {
            a.highlight_recovery = 1.0;
            a.noise_reduction = 1.0;
        })));
    }

    #[test]
    fn entrauschen_schwellen() {
        // Wie die Detail-Stufen: aktiv bei > 0.001, Luminanz oder Farbe.
        assert!(!denoise_active(&Adjustments::new_image()));
        assert!(!denoise_active(&mit(|a| a.noise_reduction = 0.001)));
        assert!(denoise_active(&mit(|a| a.noise_reduction = 0.0011)));
        assert!(!denoise_active(&mit(|a| a.noise_reduction_color = 0.001)));
        assert!(denoise_active(&mit(|a| a.noise_reduction_color = 0.0011)));
        // Detail allein schaltet nichts ein.
        assert!(!denoise_active(&mit(|a| a.noise_reduction_detail = 1.0)));
        assert!(!denoise_active(&mit(|a| a.sharpness = 1.0)));
    }

    #[test]
    fn from_adjustments_ohne_rauschmodell() {
        let p = DevelopParams::from_adjustments(&mit(|a| a.noise_reduction = 0.5));
        assert_eq!(p.noise, None);
        let m = crate::denoise::NoiseModel {
            sigma: [[0.01; crate::denoise::NOISE_CLASSES]; 3],
            ref_long_edge: 6048,
        };
        let mit_modell = p.clone().with_noise(Some(m));
        assert_eq!(mit_modell.noise, Some(m));
        assert_eq!(mit_modell.adjustments, p.adjustments);
        assert_eq!(mit_modell.with_noise(None), p);
    }

    #[test]
    fn detail_regler_landen_im_puffer() {
        let u = Uniforms::new(&DevelopParams::from_adjustments(&mit(|a| {
            a.highlight_recovery = 0.75;
            a.sharpness = 0.5;
            a.local_contrast = -0.25;
        })));
        assert_eq!(
            [u.highlight_recovery, u.sharpness, u.local_contrast],
            [0.75, 0.5, -0.25]
        );
    }

    /// Rust-Offsets von `Geo` je WGSL-Mitgliedsname.
    fn geo_offsets() -> Vec<(String, usize)> {
        [
            ("uv_c0", offset_of!(Geo, uv_c0)),
            ("uv_c1", offset_of!(Geo, uv_c1)),
            ("uv_c2", offset_of!(Geo, uv_c2)),
            ("lens", offset_of!(Geo, lens)),
            ("flags", offset_of!(Geo, flags)),
            ("src_win", offset_of!(Geo, src_win)),
        ]
        .into_iter()
        .map(|(n, o)| (n.to_owned(), o))
        .collect()
    }

    #[test]
    fn geo_layout_wie_wgsl() {
        let src = crate::shader::develop_wgsl();
        let module = naga::front::wgsl::parse_str(&src)
            .unwrap_or_else(|e| panic!("WGSL nicht lesbar:\n{}", e.emit_to_string(&src)));
        let globals: Vec<_> = module
            .global_variables
            .iter()
            .filter(|(_, g)| {
                g.space == naga::AddressSpace::Uniform
                    && g.binding.as_ref().is_some_and(|b| b.binding == 5)
            })
            .collect();
        assert_eq!(globals.len(), 1, "genau ein Geo-Puffer an Bindung 5");
        let ty = &module.types[globals[0].1.ty];
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("Geo ist kein Struct: {:?}", ty.inner);
        };
        let wgsl: Vec<(String, usize)> = members
            .iter()
            .map(|m| (m.name.clone().unwrap_or_default(), m.offset as usize))
            .collect();
        assert_eq!(wgsl, geo_offsets());
        assert_eq!(*span as usize, size_of::<Geo>());
        assert_eq!(size_of::<Geo>(), 96);
    }

    #[test]
    fn masken_schalter_nur_mit_wirkung() {
        // E3 (a): `new` setzt den Schalter nie (er haengt am gebundenen
        // Cache-Eintrag, nicht an den Parametern); `mit_masken_wirkung`
        // setzt ihn auf genau 0 oder 1.
        let p = crate::frame_sets::frame_edit(DevelopParams::from_adjustments(
            &Adjustments::new_image(),
        ));
        let u = Uniforms::new(&p);
        assert_eq!(u.flags & flag::MASK_EFFECT, 0);
        assert_eq!(
            u.mit_masken_wirkung(true).flags & flag::MASK_EFFECT,
            flag::MASK_EFFECT
        );
        assert_eq!(u.mit_masken_wirkung(false).flags & flag::MASK_EFFECT, 0);
        let ohne_bit = |x: Uniforms| Uniforms {
            flags: x.flags & !flag::MASK_EFFECT,
            ..x
        };
        assert_eq!(ohne_bit(u.mit_masken_wirkung(true)), u);
    }

    fn mit_linse(lens: LensCorrection) -> DevelopParams {
        DevelopParams::from_adjustments(&Adjustments::new_image()).with_geometry(Geometry {
            lens,
            ..Geometry::default()
        })
    }

    #[test]
    fn tca_schwelle() {
        let tca = |r: f64, b: f64| {
            Geo::new(
                &mit_linse(LensCorrection {
                    tca_r: r,
                    tca_b: b,
                    ..LensCorrection::default()
                }),
                300,
                200,
            )
            .flags
        };
        assert_eq!(tca(0.0005, 0.0), [0, 0, 0, 0]);
        assert_eq!(tca(0.0, -0.0009), [0, 0, 0, 0]);
        assert_eq!(tca(0.002, 0.0), [1, 0, 1, 0]);
        assert_eq!(tca(0.0, -0.002), [1, 0, 1, 0]);
        assert_eq!(tca(0.0, 0.0), [0, 0, 0, 0]);
    }

    #[test]
    fn geo_matrix_und_linse() {
        let crop = CropRect {
            x0: 0.1,
            y0: 0.15,
            x1: 0.85,
            y1: 0.9,
        };
        let p =
            DevelopParams::from_adjustments(&Adjustments::new_image()).with_geometry(Geometry {
                crop,
                straighten_angle: 0.1,
                lens: LensCorrection {
                    distortion: 2.0,
                    vignette: f64::NAN,
                    tca_r: 0.0,
                    tca_b: 0.0,
                },
            });
        let g = Geo::new(&p, 3000, 2000);
        let m = uv_transform_matrix(&crop, 0.1, 1.5);
        assert_eq!(g.uv_c0, [m[0], m[1], m[2], 0.0]);
        assert_eq!(g.uv_c1, [m[3], m[4], m[5], 0.0]);
        assert_eq!(g.uv_c2, [m[6], m[7], m[8], 0.0]);
        // clamp_lens: 2 -> 1, NaN -> 0.
        assert_eq!(g.lens, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(g.flags, [1, 0, 0, 0]);
        let v = Geo::new(
            &mit_linse(LensCorrection {
                vignette: 0.3,
                ..LensCorrection::default()
            }),
            10,
            10,
        );
        assert_eq!(v.flags, [0, 1, 0, 0]);
        // Identitaet: Einheitsmatrix, keine Flags.
        let id = Geo::new(&mit_linse(LensCorrection::default()), 2560, 1706);
        assert_eq!(id.uv_c0, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(id.uv_c1, [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(id.uv_c2, [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(id.flags, [0; 4]);
    }

    #[test]
    fn bezug_ganz_wie_new() {
        let crop = CropRect {
            x0: 0.1,
            y0: 0.15,
            x1: 0.85,
            y1: 0.9,
        };
        let p =
            DevelopParams::from_adjustments(&Adjustments::new_image()).with_geometry(Geometry {
                crop,
                straighten_angle: 0.07,
                ..Geometry::default()
            });
        let out = output_size(3000, 2000, &p);
        let g = Geo::for_ref(&p, &RenderRef::whole(3000, 2000, out));
        assert_eq!(
            bytemuck::bytes_of(&g),
            bytemuck::bytes_of(&Geo::new(&p, 3000, 2000))
        );
        assert_eq!(g.src_win, SRC_WIN_IDENTITY);
    }

    /// Wendet die Spalten von `g` auf (u, v, 1) an (f64).
    fn abbilden(g: &Geo, u: f64, v: f64) -> [f64; 2] {
        let c = |a: [f32; 4], i: usize| f64::from(a[i]);
        [
            c(g.uv_c0, 0) * u + c(g.uv_c1, 0) * v + c(g.uv_c2, 0),
            c(g.uv_c0, 1) * u + c(g.uv_c1, 1) * v + c(g.uv_c2, 1),
        ]
    }

    #[test]
    fn kachel_matrix_wie_ausgabe() {
        let crop = CropRect {
            x0: 0.05,
            y0: 0.1,
            x1: 0.95,
            y1: 0.8,
        };
        let p =
            DevelopParams::from_adjustments(&Adjustments::new_image()).with_geometry(Geometry {
                crop,
                straighten_angle: -0.12,
                ..Geometry::default()
            });
        let out = output_size(4000, 3000, &p);
        let ganz = Geo::new(&p, 4000, 3000);
        let r = RenderRef {
            src_size: [4000, 3000],
            window: [0, 0, 4000, 3000],
            out_size: out,
            out_tile: [512, 300, 700, 400],
        };
        assert!(r.check().is_ok());
        let k = Geo::for_ref(&p, &r);
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.37, 0.81), (1.0, 1.0)] {
            let ou = (512.0 + u * 700.0) / f64::from(out[0]);
            let ov = (300.0 + v * 400.0) / f64::from(out[1]);
            let a = abbilden(&k, u, v);
            let b = abbilden(&ganz, ou, ov);
            assert!(
                (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
                "{a:?} {b:?}"
            );
        }
        assert_eq!(k.src_win, SRC_WIN_IDENTITY);
    }

    #[test]
    fn fenster_bildet_auf_textur_ab() {
        let p = DevelopParams::from_adjustments(&Adjustments::new_image());
        let r = RenderRef {
            src_size: [6000, 4000],
            window: [1000, 500, 2000, 1500],
            out_size: [6000, 4000],
            out_tile: [1064, 564, 1872, 1372],
        };
        assert!(r.check().is_ok());
        assert_eq!(r.src_long_edge(), 6000);
        let g = Geo::for_ref(&p, &r);
        let win = |u: f64, v: f64| {
            [
                f64::from(g.src_win[0]) + u * f64::from(g.src_win[2]),
                f64::from(g.src_win[1]) + v * f64::from(g.src_win[3]),
            ]
        };
        // Fensterecken in Quell-UV -> 0 bzw. 1 in Fenster-UV.
        let a = win(1000.0 / 6000.0, 500.0 / 4000.0);
        let b = win(3000.0 / 6000.0, 2000.0 / 4000.0);
        for (x, s) in a
            .into_iter()
            .zip([0.0, 0.0])
            .chain(b.into_iter().zip([1.0, 1.0]))
        {
            assert!((x - s).abs() < 1e-6, "{x} != {s}");
        }
    }

    #[test]
    fn bezug_ausserhalb_abgelehnt() {
        let mut r = RenderRef::whole(100, 80, [100, 80]);
        assert!(r.check().is_ok());
        r.window = [10, 0, 91, 80];
        assert!(r.check().is_err());
        r = RenderRef::whole(100, 80, [100, 80]);
        r.out_tile = [0, 0, 0, 80];
        assert!(r.check().is_err());
        r.out_tile = [50, 40, 50, 41];
        assert!(r.check().is_err());
    }

    #[test]
    fn ausgabegroesse_folgt_crop() {
        let crop = CropRect {
            x0: 0.1,
            y0: 0.15,
            x1: 0.85,
            y1: 0.9,
        };
        let p =
            DevelopParams::from_adjustments(&Adjustments::new_image()).with_geometry(Geometry {
                crop,
                ..Geometry::default()
            });
        let erwartet = crop_output_size(2560, 1706, &crop);
        assert_eq!(
            output_size(2560, 1706, &p),
            [erwartet.width, erwartet.height]
        );
        assert_ne!(output_size(2560, 1706, &p), [2560, 1706]);
        let identitaet = DevelopParams::from_adjustments(&Adjustments::new_image());
        assert_eq!(output_size(2560, 1706, &identitaet), [2560, 1706]);
    }

    #[test]
    fn from_adjustments_ohne_geometrie() {
        let p = DevelopParams::from_adjustments(&Adjustments::new_image());
        assert_eq!(p.geometry, Geometry::default());
        assert!(p.geometry.crop.is_identity());
        assert_eq!(p.geometry.straighten_angle, 0.0);
        assert_eq!(p.geometry.lens, LensCorrection::default());
        assert!(p.masks.is_empty());
        assert!(!p.bypass);
    }

    fn s_kurve() -> ToneCurve {
        ToneCurve {
            points: [(0.0, 0.0), (0.25, 0.18), (0.75, 0.85), (1.0, 1.0)]
                .into_iter()
                .map(|(x, y)| ToneCurvePoint { x, y })
                .collect(),
        }
    }

    #[test]
    fn kurve_aktiv_auch_bei_identitaet() {
        // Wie webgl.ts:736: aktiv bei jeder Kurve, auch der Identitaet.
        let aktiv = |kurve: Option<ToneCurve>| {
            let a = Adjustments {
                tone_curve: kurve,
                ..Adjustments::new_image()
            };
            Uniforms::new(&DevelopParams::from_adjustments(&a)).flags & flag::TONE_CURVE
        };
        assert_eq!(aktiv(None), 0);
        assert_eq!(aktiv(Some(ToneCurve::identity())), 1);
        assert_eq!(aktiv(Some(s_kurve())), 1);
    }

    #[test]
    fn hsl_null_ist_null() {
        let a = Adjustments::new_image();
        let u = Uniforms::new(&DevelopParams::from_adjustments(&a));
        assert_eq!(u.hsl_hue, [[0.0; 4]; 2]);
        assert_eq!(u.hsl_sat, [[0.0; 4]; 2]);
        assert_eq!(u.hsl_lum, [[0.0; 4]; 2]);
        assert_eq!(u.process_version, 2);
    }

    #[test]
    fn hsl_reihenfolge() {
        let mut hsl = HslAdjustments::default();
        hsl.hue.set(HslChannel::Red, 0.1);
        hsl.hue.set(HslChannel::Magenta, 0.8);
        hsl.saturation.set(HslChannel::Green, -0.5);
        hsl.luminance.set(HslChannel::Aqua, 0.25);
        let a = Adjustments {
            hsl: Some(hsl),
            ..Adjustments::new_image()
        };
        let u = Uniforms::new(&DevelopParams::from_adjustments(&a));
        assert_eq!(u.hsl_hue[0][0], 0.1);
        assert_eq!(u.hsl_hue[1][3], 0.8);
        assert_eq!(u.hsl_sat[0][3], -0.5);
        assert_eq!(u.hsl_lum[1][0], 0.25);
        // Reihenfolge = HslChannel::ALL (Index i -> [i / 4][i % 4]).
        for (i, c) in HslChannel::ALL.iter().enumerate() {
            assert_eq!(c.index(), i);
        }
        assert_eq!(
            HslChannel::ALL[0..4],
            [
                HslChannel::Red,
                HslChannel::Orange,
                HslChannel::Yellow,
                HslChannel::Green
            ]
        );
    }

    #[test]
    fn regler_landen_im_puffer() {
        let a = Adjustments {
            exposure: 0.7,
            contrast: 0.3,
            highlights: -0.6,
            shadows: 0.4,
            whites: 0.1,
            blacks: -0.2,
            temperature: 0.2,
            tint: -0.1,
            vibrance: 0.5,
            saturation: -0.25,
            ..Adjustments::new_image()
        };
        let u = Uniforms::new(&DevelopParams::from_adjustments(&a));
        assert_eq!(
            [
                u.exposure,
                u.contrast,
                u.highlights,
                u.shadows,
                u.whites,
                u.blacks,
                u.temperature,
                u.tint,
                u.vibrance,
                u.saturation
            ],
            [0.7, 0.3, -0.6, 0.4, 0.1, -0.2, 0.2, -0.1, 0.5, -0.25]
        );
    }

    fn mit(f: impl FnOnce(&mut Adjustments)) -> Adjustments {
        let mut a = Adjustments::new_image();
        f(&mut a);
        a
    }

    #[test]
    fn prozessversion_als_float_abgelehnt() {
        let float = serde_json::from_value::<Adjustments>(serde_json::json!({
            "processVersion": 2.0
        }));
        assert!(float.is_err(), "2.0 darf nicht als PV2 gelten: {float:?}");
        let a: Adjustments =
            serde_json::from_value(serde_json::json!({ "processVersion": 2 })).unwrap();
        let p = DevelopParams::from_adjustments(&a);
        assert_eq!(p.adjustments.process_version, Some(ProcessVersion::V2));
        assert_eq!(Uniforms::new(&p).process_version, 2);
        // Fehlend oder null = vor H1 bearbeitet = PV1.
        for v in [
            serde_json::json!({}),
            serde_json::json!({ "processVersion": null }),
        ] {
            let a: Adjustments = serde_json::from_value(v).unwrap();
            let p = DevelopParams::from_adjustments(&a);
            assert_eq!(p.adjustments.process_version, Some(ProcessVersion::V1));
            assert_eq!(Uniforms::new(&p).process_version, 1);
        }
    }
    /// Direkte Formel des HSL-Mischers (wie die Schleife in shaders.ts), f32.
    fn mischer_direkt(u: &Uniforms, h: f32) -> Option<[f32; 3]> {
        let mut acc = [0.0f32; 4];
        for (i, c) in HSL_CENTERS.iter().enumerate() {
            let mut dx = (h - c).abs();
            dx = dx.min(1.0 - dx);
            let w = (-(dx * dx) / (HSL_SIGMA as f32 * HSL_SIGMA as f32)).exp();
            acc[0] += w * u.hsl_hue[i >> 2][i & 3];
            acc[1] += w * u.hsl_sat[i >> 2][i & 3];
            acc[2] += w * u.hsl_lum[i >> 2][i & 3];
            acc[3] += w;
        }
        (acc[3] > 1e-4).then(|| [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3]])
    }

    /// Lineare Interpolation wie in develop.wgsl (`hsl_mix`).
    fn lut_lesen(l: &HslLut, h: f32) -> [f32; 4] {
        let x = h * HSL_LUT_SIZE as f32;
        let i0 = (x.floor() as usize) % HSL_LUT_SIZE;
        let i1 = (i0 + 1) % HSL_LUT_SIZE;
        let f = x - x.floor();
        let mut out = [0.0; 4];
        for (k, o) in out.iter_mut().enumerate() {
            *o = l.e[i0][k] + (l.e[i1][k] - l.e[i0][k]) * f;
        }
        out
    }

    #[test]
    fn hsl_lut_trifft_direkte_formel() {
        // F10: der Shader liest die Mischer-Anteile aus einer Tabelle statt
        // 8 Gauss-Gewichte pro Pixel zu rechnen. Abweichung << 1/255.
        let mut hsl = HslAdjustments::default();
        hsl.hue.set(HslChannel::Red, 1.0);
        hsl.hue.set(HslChannel::Blue, -1.0);
        hsl.saturation.set(HslChannel::Green, -1.0);
        hsl.saturation.set(HslChannel::Orange, 0.7);
        hsl.luminance.set(HslChannel::Aqua, 1.0);
        hsl.luminance.set(HslChannel::Magenta, -0.6);
        let a = Adjustments {
            hsl: Some(hsl),
            ..Adjustments::new_image()
        };
        let u = Uniforms::new(&DevelopParams::from_adjustments(&a));
        let lut = HslLut::new(&u);
        let mut max_fehler = 0.0f32;
        for n in 0..=4096u32 {
            let h = n as f32 / 4096.0;
            let direkt = mischer_direkt(&u, h).expect("w_sum > 1e-4 auf dem ganzen Kreis");
            let t = lut_lesen(&lut, h);
            assert_eq!(t[3], 1.0, "Gewicht gueltig bei h = {h}");
            for k in 0..3 {
                max_fehler = max_fehler.max((t[k] - direkt[k]).abs());
            }
        }
        assert!(max_fehler < 2e-3, "max. Abweichung {max_fehler}");
    }

    #[test]
    fn hsl_lut_null_ohne_hsl() {
        let u = Uniforms::new(&DevelopParams::from_adjustments(&Adjustments::new_image()));
        let lut = HslLut::new(&u);
        assert!(lut.e.iter().all(|e| e[..3] == [0.0; 3] && e[3] == 1.0));
        assert_eq!(size_of::<HslLut>(), HSL_LUT_SIZE * 16);
    }
}
