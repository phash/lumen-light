
// detail_at mit eigener bilinearer Interpolation (N5 Task 8b, Rueckfall ohne
// FLOAT32_FILTERABLE): 4 textureLoad aus dem erweiterten Rgba32Float-Cache.
// Quelltexel-Raum x = uv * dims - 0.5 liegt im Cache bei x + DETAIL_BORDER.

// Bilineare Interpolation aus 4 textureLoad an x (Texelraum): Indizes
// floor(x) und floor(x) + 1 auf [0, hi] geklemmt, Gewichte fract(x). Wie
// LINEAR + CLAMP_TO_EDGE, aber in f32.
fn bilinear_load(t: texture_2d<f32>, x: vec2<f32>, hi: vec2<i32>) -> vec4<f32> {
  let x0 = floor(x);
  let f = x - x0;
  let i0 = clamp(vec2<i32>(x0), vec2<i32>(0), hi);
  let i1 = clamp(vec2<i32>(x0) + 1, vec2<i32>(0), hi);
  let a = textureLoad(t, i0, 0);
  let b = textureLoad(t, vec2<i32>(i1.x, i0.y), 0);
  let c = textureLoad(t, vec2<i32>(i0.x, i1.y), 0);
  let d = textureLoad(t, i1, 0);
  return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fn detail_at(uv: vec2<f32>) -> vec4<f32> {
  let dims = vec2<f32>(textureDimensions(src_tex));
  let hi = vec2<i32>(textureDimensions(detail_cache)) - 1;
  return bilinear_load(detail_cache, uv * dims - 0.5 + f32(DETAIL_BORDER), hi);
}
