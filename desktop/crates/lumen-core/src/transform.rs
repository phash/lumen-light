//! UV-Transform-Mathematik fuer Zuschnitt und Begradigung (Port von
//! `frontend/src/editor/transform.ts`).
//!
//! Output-Pixel (UV in 0..1) wird in Quell-UV transformiert:
//!   src_uv = T_cropCenter · S_cropSize · R(-angle) · (uv - 0.5)
//!
//! Die Matrizen rechnen in f64 wie JS und werden beim Speichern auf f32
//! gerundet wie ein `Float32Array` (Builder-Ruling 3). `Math.max`/`Math.min`
//! laufen ueber `js::max`/`js::min`.

use serde::{Deserialize, Serialize};

use crate::js;

/// Standard-Mindestgroesse von `clampCropRect` (Anteil der Bildkante).
pub const DEFAULT_MIN_CROP_SIZE: f64 = 0.05;
/// `isIdentityCrop`: Toleranz je Kante (strikt kleiner).
pub const IDENTITY_EPS: f64 = 1e-6;
/// `invertUvTransform`: darunter gilt die Matrix als singulaer.
pub const SINGULAR_DET_EPS: f64 = 1e-12;
/// `cropOutputSize`: Mindestausdehnung des Zuschnitts.
const MIN_OUTPUT_EXTENT: f64 = 0.05;

/// Zuschnitt in normalisierten Quell-UV. Wire-Form wie Pydantic `CropRect`
/// (alle vier Felder Pflicht, keine fremden Schluessel).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CropRect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Default for CropRect {
    /// `defaultCropRect`: kein Zuschnitt.
    fn default() -> Self {
        Self {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        }
    }
}

impl CropRect {
    /// `isIdentityCrop`: alle Kanten innerhalb 1e-6 von 0/0/1/1 (NaN -> false).
    pub fn is_identity(&self) -> bool {
        self.x0.abs() < IDENTITY_EPS
            && self.y0.abs() < IDENTITY_EPS
            && (self.x1 - 1.0).abs() < IDENTITY_EPS
            && (self.y1 - 1.0).abs() < IDENTITY_EPS
    }
}

/// `clampCropRect`: nicht-finite Kanten fallen auf die Identitaet zurueck
/// (auch +Unendlich, nicht 1), dann Klemmen auf [0,1] mit Mindestgroesse.
/// x0/y0 gewinnen: liegt x1 vor x0, wird x1 auf x0 + min_size geschoben.
/// `min_size` hat wie in TS keinen Guard.
pub fn clamp_crop_rect(rect: CropRect, min_size: f64) -> CropRect {
    let f = |v: f64, fallback: f64| if v.is_finite() { v } else { fallback };
    let x0 = js::max(0.0, js::min(f(rect.x0, 0.0), 1.0 - min_size));
    let y0 = js::max(0.0, js::min(f(rect.y0, 0.0), 1.0 - min_size));
    let x1 = js::max(x0 + min_size, js::min(f(rect.x1, 1.0), 1.0));
    let y1 = js::max(y0 + min_size, js::min(f(rect.y1, 1.0), 1.0));
    CropRect { x0, y0, x1, y1 }
}

/// Ausgabegroesse in Pixeln.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

/// Ausdehnung fuer `cropOutputSize`: `Math.max(0.05, d)`. Nicht-endliche
/// Werte (in TS NaN bzw. Unendlich im Ergebnis) gelten als Minimum.
fn output_extent(d: f64) -> f64 {
    if d.is_finite() {
        js::max(MIN_OUTPUT_EXTENT, d)
    } else {
        MIN_OUTPUT_EXTENT
    }
}

/// `max(1, round(px * extent))`; `as u32` saettigt bei Werten ueber u32::MAX.
fn output_pixels(px: u32, extent: f64) -> u32 {
    js::max(1.0, js::round(px as f64 * extent)) as u32
}

/// `cropOutputSize`: Pixelgroesse des Zuschnitts (Vorschau und Export).
/// Der Crop wird nicht auf <= 1 geklemmt (x1 - x0 = 1.5 ist moeglich).
pub fn crop_output_size(width: u32, height: u32, crop: &CropRect) -> PixelSize {
    PixelSize {
        width: output_pixels(width, output_extent(crop.x1 - crop.x0)),
        height: output_pixels(height, output_extent(crop.y1 - crop.y0)),
    }
}

/// 3x3-Matrix, column-major wie GLSL/WGSL `mat3x3`:
/// `[m0, m1, m2]` = X-Basis, `[m3, m4, m5]` = Y-Basis, `[m6, m7, m8]` = Translation + 1.
pub type UvMat3 = [f32; 9];

pub const IDENTITY_MAT3: UvMat3 = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

/// `uvTransformMatrix`: Output-UV -> Quell-UV. `angle` in Radiant, positiv =
/// Bild dreht im Uhrzeigersinn. `aspect` = Quell-Breite / Quell-Hoehe
/// (nicht endlich oder <= 0 -> 1; TS-Default 1). Die Rotation laeuft im
/// Pixelraum (D⁻¹ · R · D mit D = diag(aspect, 1)). Crop und Winkel werden
/// nicht geprueft (NaN-Winkel -> NaN-Matrix wie in TS).
pub fn uv_transform_matrix(crop: &CropRect, angle: f64, aspect: f64) -> UvMat3 {
    to_f32(uv_transform_matrix_f64(crop, angle, aspect))
}

/// Dieselbe Matrix in f64, vor dem Runden auf f32 (Ruling 11 N4). Reine
/// Mathematik (Anzeige-Rechteck, Overlays) rechnet hiermit; alles, was zum
/// Shader geht, ueber `uv_transform_matrix`.
pub type UvMat3F64 = [f64; 9];

/// `uv_transform_matrix` ohne die f32-Rundung (gleiche Rechnung, gleiche
/// Spaltenordnung).
pub fn uv_transform_matrix_f64(crop: &CropRect, angle: f64, aspect: f64) -> UvMat3F64 {
    let cw = crop.x1 - crop.x0;
    let ch = crop.y1 - crop.y0;
    let cx = (crop.x0 + crop.x1) / 2.0;
    let cy = (crop.y0 + crop.y1) / 2.0;
    let c = (-angle).cos();
    let s = (-angle).sin();
    let a = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    };

    // Lineare Spalten (D⁻¹ R D S) und Translation t = c - 0.5 * (col0 + col1)
    let m0 = c * cw;
    let m1 = s * a * cw;
    let m3 = (-s * ch) / a;
    let m4 = c * ch;
    let tx = cx - 0.5 * (m0 + m3);
    let ty = cy - 0.5 * (m1 + m4);

    [m0, m1, 0.0, m3, m4, 0.0, tx, ty, 1.0]
}

/// `apply_uv` fuer die f64-Matrix (m2, m5, m8 werden ignoriert).
pub fn apply_uv_f64(m: &UvMat3F64, u: f64, v: f64) -> (f64, f64) {
    (m[0] * u + m[3] * v + m[6], m[1] * u + m[4] * v + m[7])
}

/// Affine Inverse der f64-Matrix. `None` bei |det| < 1e-12 oder nicht
/// endlicher Determinante (anders als `invert_uv_transform`, das dann die
/// Identitaet liefert: der Aufrufer entscheidet selbst).
pub fn invert_uv_transform_f64(m: &UvMat3F64) -> Option<UvMat3F64> {
    let (a, b, c, d, tx, ty) = (m[0], m[1], m[3], m[4], m[6], m[7]);
    let det = a * d - b * c;
    if !det.is_finite() || det.abs() < SINGULAR_DET_EPS {
        return None;
    }
    let inv = 1.0 / det;
    let ai = d * inv;
    let bi = -b * inv;
    let ci = -c * inv;
    let di = a * inv;
    let txi = -(ai * tx + ci * ty);
    let tyi = -(bi * tx + di * ty);
    Some([ai, bi, 0.0, ci, di, 0.0, txi, tyi, 1.0])
}

/// Rechteck des Crops in Anzeige-UV des Crop-Modus (Identitaets-Crop, Winkel).
/// Im Crop-Modus bildet `F = uv_transform_matrix_f64(IDENTITY, angle, aspect)`
/// Anzeige-UV auf Quell-UV ab, `F(p) = 0.5 + L (p - 0.5)` mit `L = D⁻¹RD`.
/// Der Crop-Bereich `{c + L d}` ist in Anzeige-UV genau das achsenparallele
/// Rechteck mit Mitte `F⁻¹(c)` und unveraenderter Groesse. Es darf bei
/// Drehung teilweise ausserhalb [0,1] liegen (gueltiger Quell-Crop).
/// Ist `F` nicht invertierbar (NaN-Winkel), kommt der Crop unveraendert zurueck.
pub fn crop_display_rect(crop: &CropRect, angle: f64, aspect: f64) -> CropRect {
    let f = uv_transform_matrix_f64(&CropRect::default(), angle, aspect);
    let Some(inv) = invert_uv_transform_f64(&f) else {
        return *crop;
    };
    let w = crop.x1 - crop.x0;
    let h = crop.y1 - crop.y0;
    let (mx, my) = apply_uv_f64(&inv, (crop.x0 + crop.x1) / 2.0, (crop.y0 + crop.y1) / 2.0);
    CropRect {
        x0: mx - w / 2.0,
        y0: my - h / 2.0,
        x1: mx + w / 2.0,
        y1: my + h / 2.0,
    }
}

/// Verschiebung der Anzeige-Mitte -> Verschiebung der Quell-Mitte
/// (linearer Teil `L = D⁻¹RD` von `F`). Bei `angle = 0` die Identitaet.
pub fn display_delta_to_source(du: f64, dv: f64, angle: f64, aspect: f64) -> (f64, f64) {
    let f = uv_transform_matrix_f64(&CropRect::default(), angle, aspect);
    (f[0] * du + f[3] * dv, f[1] * du + f[4] * dv)
}

/// Rundung beim Speichern in ein `Float32Array`.
fn to_f32(m: [f64; 9]) -> UvMat3 {
    m.map(|x| x as f32)
}

/// `applyUv`: die f32-Elemente werden auf f64 erweitert, gerechnet wird in f64.
/// m2, m5 und m8 werden ignoriert.
pub fn apply_uv(m: &UvMat3, u: f64, v: f64) -> (f64, f64) {
    let e = |i: usize| f64::from(m[i]);
    let x = e(0) * u + e(3) * v + e(6);
    let y = e(1) * u + e(4) * v + e(7);
    (x, y)
}

/// `invertUvTransform`: affine Inverse; bei |det| < 1e-12 exakt die Identitaet.
pub fn invert_uv_transform(m: &UvMat3) -> UvMat3 {
    let e = |i: usize| f64::from(m[i]);
    let (a, b, c, d, tx, ty) = (e(0), e(1), e(3), e(4), e(6), e(7));
    let det = a * d - b * c;
    if det.abs() < SINGULAR_DET_EPS {
        // Entarteter Zuschnitt: Identitaet, sonst liefert der Picker Unendlich.
        return IDENTITY_MAT3;
    }
    let inv = 1.0 / det;
    let ai = d * inv;
    let bi = -b * inv;
    let ci = -c * inv;
    let di = a * inv;
    let txi = -(ai * tx + ci * ty);
    let tyi = -(bi * tx + di * ty);
    to_f32([ai, bi, 0.0, ci, di, 0.0, txi, tyi, 1.0])
}

/// Griff des Zuschnitt-Rahmens; serde = TS-String (`"nw"`, `"n"`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CropHandle {
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
}

impl CropHandle {
    pub const ALL: [CropHandle; 8] = [
        CropHandle::Nw,
        CropHandle::N,
        CropHandle::Ne,
        CropHandle::E,
        CropHandle::Se,
        CropHandle::S,
        CropHandle::Sw,
        CropHandle::W,
    ];

    /// `handle.includes("n")`
    pub fn has_n(self) -> bool {
        matches!(self, CropHandle::Nw | CropHandle::N | CropHandle::Ne)
    }

    /// `handle.includes("s")`
    pub fn has_s(self) -> bool {
        matches!(self, CropHandle::Sw | CropHandle::S | CropHandle::Se)
    }

    /// `handle.includes("e")`
    pub fn has_e(self) -> bool {
        matches!(self, CropHandle::Ne | CropHandle::E | CropHandle::Se)
    }

    /// `handle.includes("w")`
    pub fn has_w(self) -> bool {
        matches!(self, CropHandle::Nw | CropHandle::W | CropHandle::Sw)
    }
}

/// Seitenverhaeltnis des Zuschnitts; serde = TS-String.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AspectRatio {
    #[default]
    #[serde(rename = "free")]
    Free,
    #[serde(rename = "1:1")]
    Square,
    #[serde(rename = "3:2")]
    R3x2,
    #[serde(rename = "4:3")]
    R4x3,
    #[serde(rename = "16:9")]
    R16x9,
}

impl AspectRatio {
    /// `aspectValue`: Breite / Hoehe, `None` fuer frei.
    pub fn value(self) -> Option<f64> {
        match self {
            AspectRatio::Free => None,
            AspectRatio::Square => Some(1.0),
            AspectRatio::R3x2 => Some(3.0 / 2.0),
            AspectRatio::R4x3 => Some(4.0 / 3.0),
            AspectRatio::R16x9 => Some(16.0 / 9.0),
        }
    }
}

/// Argumente von `updateCropOnDrag`; `dx`/`dy` in normalisierten Quell-UV,
/// `image_aspect` = Quell-Breite / Quell-Hoehe.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CropDrag {
    pub current: CropRect,
    pub handle: CropHandle,
    pub dx: f64,
    pub dy: f64,
    pub aspect: AspectRatio,
    pub image_aspect: f64,
}

/// `updateCropOnDrag`: neuer Zuschnitt nach dem Ziehen eines Griffs. Mit
/// festem Verhaeltnis zieht die andere Achse mit (Lightroom-Verhalten): an
/// e/w um die Mitte in y, an n/s um die Mitte in x, an Ecken ist X fuehrend
/// und `dy` wird ignoriert. Endet immer mit `clamp_crop_rect(_, 0.05)`; das
/// Verhaeltnis wird danach bewusst nicht erneut erzwungen (Ruling 10).
pub fn update_crop_on_drag(d: &CropDrag) -> CropRect {
    let cur = d.current;
    let CropRect {
        mut x0,
        mut y0,
        mut x1,
        mut y1,
    } = cur;

    if d.handle.has_w() {
        x0 = cur.x0 + d.dx;
    }
    if d.handle.has_e() {
        x1 = cur.x1 + d.dx;
    }
    if d.handle.has_n() {
        y0 = cur.y0 + d.dy;
    }
    if d.handle.has_s() {
        y1 = cur.y1 + d.dy;
    }

    if let Some(ratio) = d.aspect.value() {
        // cropH = cropW * imageAspect / ratio (normalisierte UVs)
        let crop_w = x1 - x0;
        let target_crop_h = (crop_w * d.image_aspect) / ratio;
        match d.handle {
            CropHandle::E | CropHandle::W => {
                let cy = (cur.y0 + cur.y1) / 2.0;
                y0 = cy - target_crop_h / 2.0;
                y1 = cy + target_crop_h / 2.0;
            }
            CropHandle::N | CropHandle::S => {
                let crop_h = y1 - y0;
                let target_crop_w = (crop_h * ratio) / d.image_aspect;
                let cx = (cur.x0 + cur.x1) / 2.0;
                x0 = cx - target_crop_w / 2.0;
                x1 = cx + target_crop_w / 2.0;
            }
            CropHandle::Nw | CropHandle::Ne => {
                // Anker = gegenueberliegende Kante (y1)
                y0 = y1 - target_crop_h;
            }
            CropHandle::Se | CropHandle::Sw => {
                y1 = y0 + target_crop_h;
            }
        }
    }

    clamp_crop_rect(CropRect { x0, y0, x1, y1 }, DEFAULT_MIN_CROP_SIZE)
}
