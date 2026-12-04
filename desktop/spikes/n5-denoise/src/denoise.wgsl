// Spike N5 Task 1: Starlet-Entrauschen als Fragment-Paesse (Ruling 4).
// Stufe i = 1..5, Schrittweite 2^(i-1). Pro Stufe fs_h (horizontal, liest
// c_{i-1}, schreibt T) und fs_v (vertikal, liest T und c_{i-1}, schreibt c_i
// und d_i' per additivem Blending in den Akkumulator, Stufe 1 zusaetzlich
// Y(c_1) nach class_y, Ruling 5), dann fs_compose. Stufe 1 liest die Quelle
// (sRGB) und rechnet sRGB -> linear -> YCbCr (BT.709) beim Laden.
// Indizes immer auf das Bild geklemmt.

struct Level {
  // Runde 3: Stufentabelle, sigma[k] = (s_Y, s_Cb, s_Cr, 0) dieser Stufe fuer
  // Klasse k (s_i = Rauschstd von d_i; weisses Modell: sigma * k_i).
  sigma: array<vec4<f32>, 8>,
  // x: Luma-Faktor (nr * LG * Detailfaktor), y: Chroma-Faktor (nrc * CG),
  // z: k_i / g_i (Fuehrung), w: E0.
  gains: vec4<f32>,
  step: u32,
  level: u32,
  // Runde 2: 1 = Garrote, 0 = Soft-Threshold.
  mode: u32,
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

// sigma (Y, Cb, Cr) linear zwischen den Klassenmitten (Ruling 5), aus der
// sRGB-Position v = linear_to_srgb(Y(c_1)) (Variante B: einmal je Pixel).
fn sigma_v(v: f32) -> vec3<f32> {
  let pos = clamp(clamp(v, 0.0, 1.0) * 8.0 - 0.5, 0.0, 7.0);
  let fi = floor(pos);
  let i0 = u32(fi);
  let i1 = min(i0 + 1u, 7u);
  return mix(lv.sigma[i0].xyz, lv.sigma[i1].xyz, pos - fi);
}

fn sigma3(yc: f32) -> vec3<f32> {
  return sigma_v(linear_to_srgb1(yc));
}

// Runde 2: mode 1 = nicht-negative Garrote d * max(0, 1 - t^2/d^2), 0 = Soft.
fn thresh(d: vec3<f32>, t: vec3<f32>) -> vec3<f32> {
  if (lv.mode == 1u) {
    return select(d - t * t / d, vec3<f32>(0.0), abs(d) <= t);
  }
  return sign(d) * max(abs(d) - t, vec3<f32>(0.0));
}

// Runde 2: Schwellen je Kanal; Chroma mal Schutzfaktor m (Kantenfuehrung).
fn shrink_s(d: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
  return shrink_m(d, s, 1.0);
}

fn shrink_m(d: vec3<f32>, s: vec3<f32>, m: f32) -> vec3<f32> {
  let t = vec3<f32>(lv.gains.x * s.x, lv.gains.y * s.y * m, lv.gains.y * s.z * m);
  return thresh(d, t);
}

// Soft-Threshold/Garrote mit sigma linear zwischen den Klassenmitten (Ruling 5).
fn shrink(d: vec3<f32>, yc: f32) -> vec3<f32> {
  return shrink_s(d, sigma3(yc));
}

// Runde 2, Spec Punkt 5: kantengefuehrter Chroma-Schutz. Fuehrung = Differenz
// von c_{i-1} im Abstand +-2s (waagerecht, senkrecht), je Kanal normiert mit
// g_i * s_i / k_i (gains.z = k_i/g_i, Runde 3), E = Maximum ueber Y, Cb, Cr; Faktor
// 1 - smoothstep(E0, 2 E0, E) mit E0 = gains.w (0 = aus).
fn guide_m(l: vec3<f32>, r: vec3<f32>, u: vec3<f32>, dn: vec3<f32>, s: vec3<f32>) -> f32 {
  let dx = r - l;
  let dy = dn - u;
  let n = sqrt(dx * dx + dy * dy) * lv.gains.z;
  let e3 = select(vec3<f32>(0.0), n / max(s, vec3<f32>(1e-30)), s > vec3<f32>(0.0));
  let e = max(e3.x, max(e3.y, e3.z));
  let e0 = lv.gains.w;
  let t = clamp((e - e0) / e0, 0.0, 1.0);
  return 1.0 - t * t * (3.0 - 2.0 * t);
}

// Schutzfaktor fuer Stufe 1 (tex = Quelle, sRGB) bzw. Stufe > 1 (c_{i-1}).
fn guide_src(t: texture_2d<f32>, p: vec2<i32>, s: vec3<f32>) -> f32 {
  if (lv.gains.w <= 0.0) {
    return 1.0;
  }
  let o = i32(lv.step) * 2;
  return guide_m(
    src_ycc(t, p - vec2<i32>(o, 0)), src_ycc(t, p + vec2<i32>(o, 0)),
    src_ycc(t, p - vec2<i32>(0, o)), src_ycc(t, p + vec2<i32>(0, o)), s);
}

fn ld(t: texture_2d<f32>, p: vec2<i32>) -> vec3<f32> {
  return textureLoad(t, clamp_px(t, p), 0).rgb;
}

fn guide_c(t: texture_2d<f32>, p: vec2<i32>, s: vec3<f32>) -> f32 {
  if (lv.gains.w <= 0.0) {
    return 1.0;
  }
  let o = i32(lv.step) * 2;
  return guide_m(
    ld(t, p - vec2<i32>(o, 0)), ld(t, p + vec2<i32>(o, 0)),
    ld(t, p - vec2<i32>(0, o)), ld(t, p + vec2<i32>(0, o)), s);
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
  let s = sigma3(c1.x);
  var o: V1Out;
  o.c = vec4<f32>(c1, 0.0);
  o.d = vec4<f32>(shrink_m(c0 - c1, s, guide_src(tex_b, p, s)), 0.0);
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
  let s = sigma3(textureLoad(tex_c, p, 0).r);
  var o: VOut;
  o.c = vec4<f32>(ci, 0.0);
  o.d = vec4<f32>(shrink_m(cp - ci, s, guide_c(tex_b, p, s)), 0.0);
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

// Variante B (Runde 3, Plan-Pfad): Stufe 1 schreibt die sRGB-Position
// v = linear_to_srgb(Y(c_1)) (R16Float) statt Y(c_1); Stufen 2-5 lesen v und
// interpolieren nur noch in ihrer Stufentabelle (kein pow je Stufe).
struct V1bOut {
  @location(0) c: vec4<f32>,
  @location(1) d: vec4<f32>,
  @location(2) v: f32,
}

@fragment
fn fs_v1b(vin: VsOut) -> V1bOut {
  let p = vec2<i32>(vin.pos.xy);
  let c1 = vertical(p);
  let c0 = src_ycc(tex_b, p);
  let v = clamp(linear_to_srgb1(c1.x), 0.0, 1.0);
  let s = sigma_v(v);
  var o: V1bOut;
  o.c = vec4<f32>(c1, 0.0);
  o.d = vec4<f32>(shrink_m(c0 - c1, s, guide_src(tex_b, p, s)), 0.0);
  o.v = v;
  return o;
}

@fragment
fn fs_vb(vin: VsOut) -> VOut {
  let p = vec2<i32>(vin.pos.xy);
  let ci = vertical(p);
  let cp = textureLoad(tex_b, p, 0).rgb;
  let s = sigma_v(textureLoad(tex_c, p, 0).r);
  var o: VOut;
  o.c = vec4<f32>(ci, 0.0);
  o.d = vec4<f32>(shrink_m(cp - ci, s, guide_c(tex_b, p, s)), 0.0);
  return o;
}
