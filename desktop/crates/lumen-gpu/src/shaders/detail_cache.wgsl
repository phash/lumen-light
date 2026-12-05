// Detail-Cache (N5 Task 3, Spec „Detail-Cache“, Manuel 3): schreibt je
// Texel der Eingangstextur (Quelle bzw. ab Task 6 das Entrauschen-Ergebnis)
// die beiden Nachbarschaftsfilter, die Schaerfen (7d) und lokaler Kontrast
// (7e) in develop.wgsl brauchen:
//   rgb = avg4 = (n + s + w + e) * 0.25          (shaders.ts:397-401)
//   a   = gauss5x5(Y), Gewichte exp(-r²/4.5),
//         normiert mit max(wsum, 1e-4)          (shaders.ts:408-418)
// Taps per textureLoad an ganzen Texeln, Indizes auf [0, size-1] geklemmt
// (CLAMP_TO_EDGE an Texelmitten). Ziel Rgba32Float, je Seite DETAIL_BORDER
// (= 2) Texel groesser als die Eingangstextur (N5 Task 8b, Manuel 1):
// Ausgabetexel j + DETAIL_BORDER = Filter am Eingangstexel j, auch fuer
// j = -2, -1, size, size + 1. Develop liest bilinear (Hardware oder 4
// textureLoad, detail_at_*.wgsl) mit geklemmten Cache-Indizes; das ist
// ueberall gleich dem direkten Filter mit geklemmten Taps, weil der Cache
// ausserhalb des Randes konstant ist.
//
// Modul = Prelude + diese Datei (lumen_gpu::shader::detail_cache_wgsl());
// eigener Vertex-Shader ohne Geo, Ausgabepixel = Eingangstexel + Rand.

@group(0) @binding(0) var detail_src: texture_2d<f32>;

// Luminanz Rec.709 wie in develop.wgsl.
fn luminance(c: vec3<f32>) -> f32 {
  return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Fullscreen-Triangle: (-1,-1), (3,-1), (-1,3).
@vertex
fn vs_detail(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
  let x = f32(i32(i & 1u) * 4 - 1);
  let y = f32(i32(i >> 1u) * 4 - 1);
  return vec4<f32>(x, y, 0.0, 1.0);
}

// Texel an p + o, Index geklemmt.
fn tap(p: vec2<i32>, o: vec2<i32>, hi: vec2<i32>) -> vec3<f32> {
  return textureLoad(detail_src, clamp(p + o, vec2<i32>(0), hi), 0).rgb;
}

@fragment
fn fs_detail(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let hi = vec2<i32>(textureDimensions(detail_src)) - 1;
  let p = vec2<i32>(pos.xy) - i32(DETAIL_BORDER);
  let cn = tap(p, vec2<i32>(0, -1), hi);
  let cs = tap(p, vec2<i32>(0, 1), hi);
  let cw = tap(p, vec2<i32>(-1, 0), hi);
  let ce = tap(p, vec2<i32>(1, 0), hi);
  let avg = (cn + cs + cw + ce) * 0.25;
  var y_blur = 0.0;
  var wsum = 0.0;
  for (var oy = -2; oy <= 2; oy++) {
    for (var ox = -2; ox <= 2; ox++) {
      let w = exp(-f32(ox * ox + oy * oy) / 4.5);
      y_blur += luminance(tap(p, vec2<i32>(ox, oy), hi)) * w;
      wsum += w;
    }
  }
  return vec4<f32>(avg, y_blur / max(wsum, 1e-4));
}
