// Spike N5 Task 1: Starlet-Entrauschen als Fragment-Paesse (Ruling 4).
// Stufe i = 1..5, Schrittweite 2^(i-1). Pro Stufe fs_h (horizontal, liest
// c_{i-1}, schreibt T) und fs_v (vertikal, liest T und c_{i-1}, schreibt c_i
// und d_i' per additivem Blending in den Akkumulator, Stufe 1 zusaetzlich
// Y(c_1) nach class_y, Ruling 5), dann fs_compose. Stufe 1 liest die Quelle
// (sRGB) und rechnet sRGB -> linear -> YCbCr (BT.709) beim Laden.
// Indizes immer auf das Bild geklemmt.

struct Level {
  // Y, Cb, Cr je 8 Klassen: Eintrag ch * 8 + k = sigma[(ch*8+k)/4][(ch*8+k)%4].
  sigma: array<vec4<f32>, 6>,
  // x: Luma-Faktor (nr * LG * k_i * Detailfaktor), y: Chroma-Faktor (nrc * CG * k_i).
  gains: vec4<f32>,
  step: u32,
  level: u32,
  _p0: u32,
  _p1: u32,
}

@group(0) @binding(0) var<uniform> lv: Level;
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

fn src_ycc(t: texture_2d<f32>, p: vec2<i32>) -> vec3<f32> {
  return rgb_to_ycc(srgb_to_linear(textureLoad(t, clamp_px(t, p), 0).rgb));
}

fn sig(ch: u32, k: u32) -> f32 {
  let i = ch * 8u + k;
  return lv.sigma[i / 4u][i % 4u];
}

// sigma (Y, Cb, Cr) linear zwischen den Klassenmitten (Ruling 5).
fn sigma3(yc: f32) -> vec3<f32> {
  let pos = clamp(clamp(linear_to_srgb1(yc), 0.0, 1.0) * 8.0 - 0.5, 0.0, 7.0);
  let fi = floor(pos);
  let i0 = u32(fi);
  let i1 = min(i0 + 1u, 7u);
  let f = pos - fi;
  return vec3<f32>(
    mix(sig(0u, i0), sig(0u, i1), f),
    mix(sig(1u, i0), sig(1u, i1), f),
    mix(sig(2u, i0), sig(2u, i1), f),
  );
}

fn shrink_s(d: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
  let t = vec3<f32>(lv.gains.x * s.x, lv.gains.y * s.y, lv.gains.y * s.z);
  return sign(d) * max(abs(d) - t, vec3<f32>(0.0));
}

// Soft-Threshold mit sigma linear zwischen den Klassenmitten (Ruling 5).
fn shrink(d: vec3<f32>, yc: f32) -> vec3<f32> {
  let pos = clamp(clamp(linear_to_srgb1(yc), 0.0, 1.0) * 8.0 - 0.5, 0.0, 7.0);
  let fi = floor(pos);
  let i0 = u32(fi);
  let i1 = min(i0 + 1u, 7u);
  let f = pos - fi;
  let s = vec3<f32>(
    mix(sig(0u, i0), sig(0u, i1), f),
    mix(sig(1u, i0), sig(1u, i1), f),
    mix(sig(2u, i0), sig(2u, i1), f),
  );
  let t = vec3<f32>(lv.gains.x * s.x, lv.gains.y * s.y, lv.gains.y * s.z);
  return sign(d) * max(abs(d) - t, vec3<f32>(0.0));
}

struct VsOut {
  @builtin(position) pos: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
  let x = f32(i32(i & 1u) * 4 - 1);
  let y = f32(i32(i >> 1u) * 4 - 1);
  var out: VsOut;
  out.pos = vec4<f32>(x, y, 0.0, 1.0);
  return out;
}

@fragment
fn fs_h1(vin: VsOut) -> @location(0) vec4<f32> {
  let p = vec2<i32>(vin.pos.xy);
  let s = i32(lv.step);
  var acc = vec3<f32>(0.0);
  for (var t = 0; t < 5; t++) {
    acc += B3[t] * src_ycc(tex_a, p + vec2<i32>((t - 2) * s, 0));
  }
  return vec4<f32>(acc, 0.0);
}

@fragment
fn fs_h(vin: VsOut) -> @location(0) vec4<f32> {
  let p = vec2<i32>(vin.pos.xy);
  let s = i32(lv.step);
  var acc = vec3<f32>(0.0);
  for (var t = 0; t < 5; t++) {
    acc += B3[t] * textureLoad(tex_a, clamp_px(tex_a, p + vec2<i32>((t - 2) * s, 0)), 0).rgb;
  }
  return vec4<f32>(acc, 0.0);
}

fn vertical(p: vec2<i32>) -> vec3<f32> {
  let s = i32(lv.step);
  var acc = vec3<f32>(0.0);
  for (var t = 0; t < 5; t++) {
    acc += B3[t] * textureLoad(tex_a, clamp_px(tex_a, p + vec2<i32>(0, (t - 2) * s)), 0).rgb;
  }
  return acc;
}

struct V1Out {
  @location(0) c: vec4<f32>,
  @location(1) d: vec4<f32>,
  @location(2) cls: f32,
}

@fragment
fn fs_v1(vin: VsOut) -> V1Out {
  let p = vec2<i32>(vin.pos.xy);
  let c1 = vertical(p);
  let c0 = src_ycc(tex_b, p);
  var o: V1Out;
  o.c = vec4<f32>(c1, 0.0);
  o.d = vec4<f32>(shrink(c0 - c1, c1.x), 0.0);
  o.cls = c1.x;
  return o;
}

struct VOut {
  @location(0) c: vec4<f32>,
  @location(1) d: vec4<f32>,
}

@fragment
fn fs_v(vin: VsOut) -> VOut {
  let p = vec2<i32>(vin.pos.xy);
  let ci = vertical(p);
  let cp = textureLoad(tex_b, p, 0).rgb;
  let yc = textureLoad(tex_c, p, 0).r;
  var o: VOut;
  o.c = vec4<f32>(ci, 0.0);
  o.d = vec4<f32>(shrink(cp - ci, yc), 0.0);
  return o;
}

// tex_a = c_5, tex_b = Akkumulator, tex_c = Quelle (Alpha).
@fragment
fn fs_compose(vin: VsOut) -> @location(0) vec4<f32> {
  let p = vec2<i32>(vin.pos.xy);
  let c = textureLoad(tex_a, p, 0).rgb + textureLoad(tex_b, p, 0).rgb;
  let rgb = linear_to_srgb(ycc_to_rgb(c));
  return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), textureLoad(tex_c, p, 0).a);
}

// Variante B (Messung): Stufe 1 schreibt das interpolierte sigma (Y, Cb, Cr)
// je Pixel statt Y(c_1) (gleiche Rechnung, nur einmal statt je Stufe).
struct V1bOut {
  @location(0) c: vec4<f32>,
  @location(1) d: vec4<f32>,
  @location(2) s: vec4<f32>,
}

@fragment
fn fs_v1b(vin: VsOut) -> V1bOut {
  let p = vec2<i32>(vin.pos.xy);
  let c1 = vertical(p);
  let c0 = src_ycc(tex_b, p);
  let s = sigma3(c1.x);
  var o: V1bOut;
  o.c = vec4<f32>(c1, 0.0);
  o.d = vec4<f32>(shrink_s(c0 - c1, s), 0.0);
  o.s = vec4<f32>(s, 0.0);
  return o;
}

@fragment
fn fs_vb(vin: VsOut) -> VOut {
  let p = vec2<i32>(vin.pos.xy);
  let ci = vertical(p);
  let cp = textureLoad(tex_b, p, 0).rgb;
  let s = textureLoad(tex_c, p, 0).rgb;
  var o: VOut;
  o.c = vec4<f32>(ci, 0.0);
  o.d = vec4<f32>(shrink_s(cp - ci, s), 0.0);
  return o;
}
