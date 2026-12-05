
// detail_at mit Hardware-Bilinear (N5 Task 8b, Manuel 1 ii): ein
// textureSampleLevel auf dem erweiterten Rgba32Float-Cache mit dem
// Develop-Sampler (LINEAR, CLAMP_TO_EDGE, ohne Mipmaps). Braucht
// FLOAT32_FILTERABLE (Bindung 9 filterbar). Quelltexel-Raum
// x = uv * dims - 0.5 liegt im Cache bei x + DETAIL_BORDER, also
// Cache-UV = (uv * dims + DETAIL_BORDER) / (dims + 2 * DETAIL_BORDER).
// CLAMP_TO_EDGE klemmt den Cache-Index; das ist exakt, weil der Cache
// ausserhalb des Randes konstant ist (detail_cache.wgsl).
fn detail_at(uv: vec2<f32>) -> vec4<f32> {
  let dims = vec2<f32>(textureDimensions(src_tex));
  let rand = f32(DETAIL_BORDER);
  let cache_uv = (uv * dims + rand) / (dims + 2.0 * rand);
  return textureSampleLevel(detail_cache, src_sampler, cache_uv, 0.0);
}
