// Starlet-Entrauschen als Fragment-Vorpass (N5 Task 6, Spec „Entrauschen
// (neu)“, Rulings 4, 5, 16; geprueft aus spikes/n5-denoise/src/denoise.wgsl,
// Runde-2-Modell, ohne Soft-Threshold und ohne Variante B).
//
// Stufe i = 1..5, Schrittweite s = 2^(i-1). Pro Stufe:
//   fs_h (Stufe 1: fs_h1)  horizontal B3 [1,4,6,4,1]/16, liest c_{i-1}, schreibt T;
//   fs_v (Stufe 1: fs_v1)  vertikal, liest T und c_{i-1}; schreibt c_i (Ping-
//                          Pong) und d_i' = garrote(c_{i-1} - c_i) per
//                          additivem Blending in den Akkumulator; Stufe 1
//                          zusaetzlich Y(c_1) (linear) nach class_y (R16Float).
// Danach fs_compose: c_5 + Summe d_i' -> RGB -> sRGB nach denoised, Alpha aus
// der Quelle. Stufe 1 liest die Quelle (sRGB-kodiert) und rechnet beim Laden
// sRGB -> linear -> YCbCr (BT.709 linear, wie denoise.rs::rgb_to_ycbcr).
// Indizes immer auf das Bild geklemmt.
//
// Schwelle (Ruling 16): nicht-negative Garrote d - t²/d fuer |d| > t, sonst 0.
// Luma t = gains.x * s_Y, Chroma t = gains.y * s_C * m mit der
// kantengefuehrten Abschwaechung m = 1 - smoothstep(E0, 2 E0, E) aus vier
// Loads von c_{i-1} im Abstand +-2s. s_* = Stufentabelle der Stufe an Y(c_1),
// linear zwischen den Klassenmitten (Ruling 5). Faktoren, Gains und E0
// rechnet die CPU in das Stufen-Uniform (denoise.rs::level_uniforms).
//
// Modul = Prelude (NOISE_CLASSES, DENOISE_LEVELS) + diese Datei
// (lumen_gpu::shader::denoise_wgsl()).

struct DenoiseLevel {
  // (s_Y, s_Cb, s_Cr, 0) je Helligkeitsklasse dieser Stufe.
  sigma: array<vec4<f32>, NOISE_CLASSES>,
  // x: Luma-Faktor, y: Chroma-Faktor, z: k_i / g_i, w: E0.
  gains: vec4<f32>,
  step: u32,
  level: u32,
  _pad: vec2<u32>,
}

@group(0) @binding(0) var<uniform> lv: DenoiseLevel;
@group(0) @binding(1) var tex_a: texture_2d<f32>;
@group(0) @binding(2) var tex_b: texture_2d<f32>;
@group(0) @binding(3) var tex_c: texture_2d<f32>;

var<private> B3: array<f32, 5> = array<f32, 5>(0.0625, 0.25, 0.375, 0.25, 0.0625);
const WR: f32 = 0.2126;
const WG: f32 = 0.7152;
const WB: f32 = 0.0722;
const CB_DIV: f32 = 1.8556;
const CR_DIV: f32 = 1.5748;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
  return select(c / 12.92, pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c >= vec3<f32>(0.04045));
}

fn linear_to_srgb(c_in: vec3<f32>) -> vec3<f32> {
  let c = max(c_in, vec3<f32>(0.0));
  return select(c * 12.92, 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c >= vec3<f32>(0.0031308));
}

fn linear_to_srgb1(c_in: f32) -> f32 {
  let c = max(c_in, 0.0);
  return select(c * 12.92, 1.055 * pow(c, 1.0 / 2.4) - 0.055, c >= 0.0031308);
}

fn rgb_to_ycc(l: vec3<f32>) -> vec3<f32> {
  let y = WR * l.r + WG * l.g + WB * l.b;
  return vec3<f32>(y, (l.b - y) / CB_DIV, (l.r - y) / CR_DIV);
}

fn ycc_to_rgb(c: vec3<f32>) -> vec3<f32> {
  let r = c.x + CR_DIV * c.z;
  let b = c.x + CB_DIV * c.y;
  let g = (c.x - WR * r - WB * b) / WG;
  return vec3<f32>(r, g, b);
}

fn clamp_px(t: texture_2d<f32>, p: vec2<i32>) -> vec2<i32> {
  let d = vec2<i32>(textureDimensions(t));
  return clamp(p, vec2<i32>(0), d - 1);
}

fn ld(t: texture_2d<f32>, p: vec2<i32>) -> vec3<f32> {
  return textureLoad(t, clamp_px(t, p), 0).rgb;
}

// Quelltexel (sRGB-kodiert) als YCbCr linear.
fn src_ycc(t: texture_2d<f32>, p: vec2<i32>) -> vec3<f32> {
  return rgb_to_ycc(srgb_to_linear(ld(t, p)));
}

// Stufentabelle an der linearen Helligkeit yc: Klasse ueber sRGB, linear
// zwischen den Klassenmitten, kein Stufenrand (Ruling 5).
fn sigma3(yc: f32) -> vec3<f32> {
  let n = f32(NOISE_CLASSES);
  let v = clamp(linear_to_srgb1(yc), 0.0, 1.0);
  let pos = clamp(v * n - 0.5, 0.0, n - 1.0);
  let fi = floor(pos);
  let i0 = u32(fi);
  let i1 = min(i0 + 1u, NOISE_CLASSES - 1u);
  return mix(lv.sigma[i0].xyz, lv.sigma[i1].xyz, pos - fi);
}

// Nicht-negative Garrote je Kanal (denoise.rs::garrote).
fn thresh(d: vec3<f32>, t: vec3<f32>) -> vec3<f32> {
  return select(d - t * t / d, vec3<f32>(0.0), abs(d) <= t);
}

fn shrink(d: vec3<f32>, s: vec3<f32>, m: f32) -> vec3<f32> {
  let t = vec3<f32>(lv.gains.x * s.x, lv.gains.y * s.y * m, lv.gains.y * s.z * m);
  return thresh(d, t);
}

// Kantenfuehrung der Chroma-Schwelle (Ruling 16): Differenzen von c_{i-1}
// im Abstand +-2s, je Kanal mit s_ch normiert (gains.z = k_i/g_i; Kanaele mit
// s_ch = 0 zaehlen nicht), E = Maximum, m = 1 - smoothstep(E0, 2 E0, E).
fn guide_m(l: vec3<f32>, r: vec3<f32>, u: vec3<f32>, dn: vec3<f32>, s: vec3<f32>) -> f32 {
  let dx = r - l;
  let dy = dn - u;
  let n = sqrt(dx * dx + dy * dy) * lv.gains.z;
  let e3 = select(vec3<f32>(0.0), n / max(s, vec3<f32>(1e-30)), s > vec3<f32>(0.0));
  let e = max(e3.x, max(e3.y, e3.z));
  let e0 = lv.gains.w;
  if (e0 <= 0.0) {
    return 1.0;
  }
  let t = clamp((e - e0) / e0, 0.0, 1.0);
  return 1.0 - t * t * (3.0 - 2.0 * t);
}

// Fuehrung fuer Stufe 1 (t = Quelle, sRGB).
fn guide_src(t: texture_2d<f32>, p: vec2<i32>, s: vec3<f32>) -> f32 {
  let o = i32(lv.step) * 2;
  return guide_m(
    src_ycc(t, p - vec2<i32>(o, 0)), src_ycc(t, p + vec2<i32>(o, 0)),
    src_ycc(t, p - vec2<i32>(0, o)), src_ycc(t, p + vec2<i32>(0, o)), s);
}

// Fuehrung fuer Stufen 2-5 (t = c_{i-1}, YCbCr).
fn guide_c(t: texture_2d<f32>, p: vec2<i32>, s: vec3<f32>) -> f32 {
  let o = i32(lv.step) * 2;
  return guide_m(
    ld(t, p - vec2<i32>(o, 0)), ld(t, p + vec2<i32>(o, 0)),
    ld(t, p - vec2<i32>(0, o)), ld(t, p + vec2<i32>(0, o)), s);
}

// Fullscreen-Triangle: (-1,-1), (3,-1), (-1,3); Ausgabepixel = Texel.
@vertex
fn vs_denoise(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
  let x = f32(i32(i & 1u) * 4 - 1);
  let y = f32(i32(i >> 1u) * 4 - 1);
  return vec4<f32>(x, y, 0.0, 1.0);
}

// Stufe 1 horizontal: tex_a = Quelle.
@fragment
fn fs_h1(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let p = vec2<i32>(pos.xy);
  let s = i32(lv.step);
  var acc = vec3<f32>(0.0);
  for (var t = 0; t < 5; t++) {
    acc += B3[t] * src_ycc(tex_a, p + vec2<i32>((t - 2) * s, 0));
  }
  return vec4<f32>(acc, 0.0);
}

// Stufen 2-5 horizontal: tex_a = c_{i-1}.
@fragment
fn fs_h(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let p = vec2<i32>(pos.xy);
  let s = i32(lv.step);
  var acc = vec3<f32>(0.0);
  for (var t = 0; t < 5; t++) {
    acc += B3[t] * ld(tex_a, p + vec2<i32>((t - 2) * s, 0));
  }
  return vec4<f32>(acc, 0.0);
}

// Vertikal ueber T (tex_a).
fn vertical(p: vec2<i32>) -> vec3<f32> {
  let s = i32(lv.step);
  var acc = vec3<f32>(0.0);
  for (var t = 0; t < 5; t++) {
    acc += B3[t] * ld(tex_a, p + vec2<i32>(0, (t - 2) * s));
  }
  return acc;
}

struct V1Out {
  @location(0) c: vec4<f32>,
  @location(1) d: vec4<f32>,
  @location(2) cls: f32,
}

// Stufe 1 vertikal: tex_a = T, tex_b = Quelle.
@fragment
fn fs_v1(@builtin(position) pos: vec4<f32>) -> V1Out {
  let p = vec2<i32>(pos.xy);
  let c1 = vertical(p);
  let c0 = src_ycc(tex_b, p);
  let s = sigma3(c1.x);
  var o: V1Out;
  o.c = vec4<f32>(c1, 0.0);
  o.d = vec4<f32>(shrink(c0 - c1, s, guide_src(tex_b, p, s)), 0.0);
  o.cls = c1.x;
  return o;
}

struct VOut {
  @location(0) c: vec4<f32>,
  @location(1) d: vec4<f32>,
}

// Stufen 2-5 vertikal: tex_a = T, tex_b = c_{i-1}, tex_c = class_y.
@fragment
fn fs_v(@builtin(position) pos: vec4<f32>) -> VOut {
  let p = vec2<i32>(pos.xy);
  let ci = vertical(p);
  let cp = textureLoad(tex_b, p, 0).rgb;
  let s = sigma3(textureLoad(tex_c, p, 0).r);
  var o: VOut;
  o.c = vec4<f32>(ci, 0.0);
  o.d = vec4<f32>(shrink(cp - ci, s, guide_c(tex_b, p, s)), 0.0);
  return o;
}

// tex_a = c_5, tex_b = Akkumulator, tex_c = Quelle (Alpha).
@fragment
fn fs_compose(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let p = vec2<i32>(pos.xy);
  let c = textureLoad(tex_a, p, 0).rgb + textureLoad(tex_b, p, 0).rgb;
  let rgb = linear_to_srgb(ycc_to_rgb(c));
  return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), textureLoad(tex_c, p, 0).a);
}
