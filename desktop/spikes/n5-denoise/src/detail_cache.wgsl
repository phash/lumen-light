// Spike N5 Task 1: Detail-Cache-Prototyp (Spec „Detail-Cache“, Manuel 3):
// Rgba32Float in Quellgroesse, rgb = avg4 (N/S/W/O), a = gauss5x5(Y) mit
// Gewichten exp(-r^2/4.5) normiert wie shaders.ts:408-418, Y = Rec.709 auf
// den sRGB-Werten wie Develop. Taps per textureLoad, Indizes geklemmt.

@group(0) @binding(0) var src: texture_2d<f32>;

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

fn ld(p: vec2<i32>) -> vec3<f32> {
  let d = vec2<i32>(textureDimensions(src));
  return textureLoad(src, clamp(p, vec2<i32>(0), d - 1), 0).rgb;
}

fn luminance(c: vec3<f32>) -> f32 {
  return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

@fragment
fn fs_detail(vin: VsOut) -> @location(0) vec4<f32> {
  let p = vec2<i32>(vin.pos.xy);
  let avg4 = (ld(p + vec2<i32>(0, -1)) + ld(p + vec2<i32>(0, 1)) + ld(p + vec2<i32>(-1, 0))
    + ld(p + vec2<i32>(1, 0))) * 0.25;
  var yb = 0.0;
  var ws = 0.0;
  for (var oy = -2; oy <= 2; oy++) {
    for (var ox = -2; ox <= 2; ox++) {
      let w = exp(-f32(ox * ox + oy * oy) / 4.5);
      yb += luminance(ld(p + vec2<i32>(ox, oy))) * w;
      ws += w;
    }
  }
  return vec4<f32>(avg4, yb / max(ws, 1e-4));
}
