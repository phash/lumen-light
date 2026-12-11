// Spike N5 Task 1: Compute-Variante des Starlet-Vorpasses (Ruling 4),
// Runde 2: Garrote (mode) ja, kantengefuehrter Chroma-Schutz nein (Compute ist
// seit Runde 1 verworfen, nur Diagnose).
// separiert mit Workgroup-Shared-Memory je Stufe. cs_h: 64x4-Kachel plus
// Rand 2*s links/rechts; cs_v: 4x64-Kachel plus Rand 2*s oben/unten
// (s <= 16 -> hoechstens 4 * 128 Texel). Der Akkumulator laeuft im
// Ping-Pong (kein read_write-Speicherformat fuer rgba16float im Kern), die
// Klasse Y(c_1) als r32float (r16float ist kein Speicherformat). Der
// Schluss (compose) bleibt der Fragment-Pass aus denoise.wgsl.

struct Level {
  // Runde 3: sigma[k] = (s_Y, s_Cb, s_Cr, 0) der Stufe fuer Klasse k.
  sigma: array<vec4<f32>, 8>,
  gains: vec4<f32>,
  step: u32,
  level: u32,
  // Runde 2: 1 = Garrote, 0 = Soft-Threshold.
  mode: u32,
  _p1: u32,
}

@group(0) @binding(0) var<uniform> lv: Level;
// cs_h: Eingang c_{i-1} (bzw. Quelle). cs_v: T.
@group(0) @binding(1) var tex_a: texture_2d<f32>;
// cs_v: c_{i-1} (bzw. Quelle in Stufe 1).
@group(0) @binding(2) var tex_b: texture_2d<f32>;
// cs_v ab Stufe 2: class_y (r32float).
@group(0) @binding(3) var tex_c: texture_2d<f32>;
// cs_v ab Stufe 2: Akkumulator-Eingang.
@group(0) @binding(4) var tex_d: texture_2d<f32>;
@group(0) @binding(5) var out_c: texture_storage_2d<rgba16float, write>;
@group(0) @binding(6) var out_acc: texture_storage_2d<rgba16float, write>;
@group(0) @binding(7) var out_cls: texture_storage_2d<r32float, write>;

var<private> B3: array<f32, 5> = array<f32, 5>(0.0625, 0.25, 0.375, 0.25, 0.0625);
const WR: f32 = 0.2126;
const WG: f32 = 0.7152;
const WB: f32 = 0.0722;
const CB_DIV: f32 = 1.8556;
const CR_DIV: f32 = 1.5748;

var<workgroup> tile: array<vec4<f32>, 512>;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
  return select(c / 12.92, pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c >= vec3<f32>(0.04045));
}

fn linear_to_srgb1(c_in: f32) -> f32 {
  let c = max(c_in, 0.0);
  return select(c * 12.92, 1.055 * pow(c, 1.0 / 2.4) - 0.055, c >= 0.0031308);
}

fn rgb_to_ycc(l: vec3<f32>) -> vec3<f32> {
  let y = WR * l.r + WG * l.g + WB * l.b;
  return vec3<f32>(y, (l.b - y) / CB_DIV, (l.r - y) / CR_DIV);
}

fn sig(ch: u32, k: u32) -> f32 {
  return lv.sigma[k][ch];
}

// Runde 2: mode 1 = nicht-negative Garrote d * max(0, 1 - t^2/d^2), 0 = Soft.
fn thresh(d: vec3<f32>, t: vec3<f32>) -> vec3<f32> {
  if (lv.mode == 1u) {
    return select(d - t * t / d, vec3<f32>(0.0), abs(d) <= t);
  }
  return sign(d) * max(abs(d) - t, vec3<f32>(0.0));
}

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
  return thresh(d, t);
}

fn h_pass(conv: bool, wg: vec3<u32>, lid: vec3<u32>, li: u32) {
  let s = i32(lv.step);
  let halo = 2 * s;
  let tw = 64 + 2 * halo;
  let dims = vec2<i32>(textureDimensions(tex_a));
  let x0 = i32(wg.x) * 64 - halo;
  let y0 = i32(wg.y) * 4;
  for (var i = i32(li); i < 4 * tw; i += 256) {
    let r = i / tw;
    let col = i % tw;
    let p = clamp(vec2<i32>(x0 + col, y0 + r), vec2<i32>(0), dims - 1);
    var v = textureLoad(tex_a, p, 0);
    if (conv) {
      v = vec4<f32>(rgb_to_ycc(srgb_to_linear(v.rgb)), 0.0);
    }
    tile[r * tw + col] = v;
  }
  workgroupBarrier();
  let gx = i32(wg.x) * 64 + i32(lid.x);
  let gy = y0 + i32(lid.y);
  if (gx >= dims.x || gy >= dims.y) {
    return;
  }
  var acc = vec3<f32>(0.0);
  for (var t = 0; t < 5; t++) {
    acc += B3[t] * tile[i32(lid.y) * tw + i32(lid.x) + halo + (t - 2) * s].rgb;
  }
  textureStore(out_c, vec2<i32>(gx, gy), vec4<f32>(acc, 0.0));
}

@compute @workgroup_size(64, 4)
fn cs_h1(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>,
         @builtin(local_invocation_index) li: u32) {
  h_pass(true, wg, lid, li);
}

@compute @workgroup_size(64, 4)
fn cs_h(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>,
        @builtin(local_invocation_index) li: u32) {
  h_pass(false, wg, lid, li);
}

fn v_pass(first: bool, wg: vec3<u32>, lid: vec3<u32>, li: u32) {
  let s = i32(lv.step);
  let halo = 2 * s;
  let th = 64 + 2 * halo;
  let dims = vec2<i32>(textureDimensions(tex_a));
  let x0 = i32(wg.x) * 4;
  let y0 = i32(wg.y) * 64 - halo;
  for (var i = i32(li); i < 4 * th; i += 256) {
    let r = i / 4;
    let col = i % 4;
    let p = clamp(vec2<i32>(x0 + col, y0 + r), vec2<i32>(0), dims - 1);
    tile[i] = textureLoad(tex_a, p, 0);
  }
  workgroupBarrier();
  let gx = x0 + i32(lid.x);
  let gy = i32(wg.y) * 64 + i32(lid.y);
  if (gx >= dims.x || gy >= dims.y) {
    return;
  }
  let p = vec2<i32>(gx, gy);
  var ci = vec3<f32>(0.0);
  for (var t = 0; t < 5; t++) {
    ci += B3[t] * tile[(i32(lid.y) + halo + (t - 2) * s) * 4 + i32(lid.x)].rgb;
  }
  var cp: vec3<f32>;
  var yc: f32;
  var acc_in = vec3<f32>(0.0);
  if (first) {
    cp = rgb_to_ycc(srgb_to_linear(textureLoad(tex_b, p, 0).rgb));
    yc = ci.x;
    textureStore(out_cls, p, vec4<f32>(yc, 0.0, 0.0, 0.0));
  } else {
    cp = textureLoad(tex_b, p, 0).rgb;
    yc = textureLoad(tex_c, p, 0).r;
    acc_in = textureLoad(tex_d, p, 0).rgb;
  }
  textureStore(out_c, p, vec4<f32>(ci, 0.0));
  textureStore(out_acc, p, vec4<f32>(acc_in + shrink(cp - ci, yc), 0.0));
}

@compute @workgroup_size(4, 64)
fn cs_v1(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>,
         @builtin(local_invocation_index) li: u32) {
  v_pass(true, wg, lid, li);
}

@compute @workgroup_size(4, 64)
fn cs_v(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>,
        @builtin(local_invocation_index) li: u32) {
  v_pass(false, wg, lid, li);
}
