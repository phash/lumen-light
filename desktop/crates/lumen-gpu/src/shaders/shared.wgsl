// Gemeinsamer Deklarationsblock von develop.wgsl und mask_effect.wgsl
// (N4 Task 10, Manuel E2 = A): Bindungen 2, 5, 6, 7 und der Vertex-Shader;
// seit N7 Task 7b auch sharpness_overlay.wgsl und die Linsenabbildung
// lens_uv.
// Beide Pipelines rechnen v_uv damit textgleich; der Masken-Pass liefert so
// genau die Maskenwerte, die Develop frueher an derselben Pixelmitte
// gerechnet hat. lumen_gpu::shader setzt ihn hinter das Prelude und vor den
// jeweiligen Koerper; allein ist er kein gueltiges Modul.

// Sampler (Bindung 2): Develop liest damit die Quelle; im Masken-Pass
// spaeter fuer Rastermasken (KI-Masken nach N9).
@group(0) @binding(2) var src_sampler: sampler;

// Geometrie (N4, `Geo` in params.rs): UV-Matrix Ziel-UV -> Quell-UV der
// ganzen Quelle (Spalten, w = 0), Linse (distortion, vignette, tca_r, tca_b),
// Flags (x: Verzeichnung rechnen, y: Vignette, z: TCA ueber der
// Web-Schwelle) und Quell-Fenster (N8 Task 5): Quell-Texturen werden bei
// src_win.xy + uv * src_win.zw gelesen, Identitaet (0, 0, 1, 1). v_uv,
// Masken, Linse und Vignette bleiben in UV der ganzen Quelle.
struct Geo {
  uv_c0: vec4<f32>,
  uv_c1: vec4<f32>,
  uv_c2: vec4<f32>,
  lens: vec4<f32>,
  flags: vec4<u32>,
  src_win: vec4<f32>,
}
@group(0) @binding(5) var<uniform> geo: Geo;

// Lokale Masken (N4, `pack_masks` in masks.rs). Koeffizienten rechnet die
// CPU; linear: x = clamp(dot(uv, geom.xy) + geom.z), radial: q = uv *
// geom.xy + geom.zw, x = clamp(dot(q, q) * ramp.x + ramp.y). local =
// (exposure, contrast, saturation, temperature).
struct MaskSlot {
  geom: vec4<f32>,
  ramp: vec4<f32>,
  local: vec4<f32>,
}
// counts: x linear (ab LINEAR_BASE), y radial (ab RADIAL_BASE), z raster
// (reserviert, N4 immer 0), w reserviert.
struct Masks {
  counts: vec4<u32>,
  slots: array<MaskSlot, MASK_SLOTS>,
}
@group(0) @binding(6) var<uniform> masks: Masks;

// Raster-Naht (N4, Bindung 7): spaeter die Rastermasken (KI-Masken nach N9)
// als Layer, Plaetze ab RASTER_BASE, gelesen bei src_uv. In N4 ein
// 1x1x1-R8Unorm-Platzhalter (Wert 0), deklariert, aber nicht gelesen.
@group(0) @binding(7) var mask_raster: texture_2d_array<f32>;

struct VsOut {
  @builtin(position) pos: vec4<f32>,
  // v_uv (Quell-UV vor der Verzeichnung), wie im WebGL-Vertex-Shader.
  @location(0) uv: vec2<f32>,
}

// Fullscreen-Triangle: (-1,-1), (3,-1), (-1,3). uv01 = Ecke als UV mit
// Zeile 0 oben (wie das WebGL-Quad), dann v_uv = M * (uv01, 1) mit der
// UV-Matrix aus geo (affin, also exakt interpoliert).
@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
  let x = f32(i32(i & 1u) * 4 - 1);
  let y = f32(i32(i >> 1u) * 4 - 1);
  let uv01 = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
  let m = mat3x3<f32>(geo.uv_c0.xyz, geo.uv_c1.xyz, geo.uv_c2.xyz);
  var out: VsOut;
  out.pos = vec4<f32>(x, y, 0.0, 1.0);
  out.uv = (m * vec3<f32>(uv01, 1.0)).xy;
  return out;
}

// Linsenabbildung (N7 Task 7b, aus develop.wgsl verschoben): v_uv (Quell-UV
// vor der Verzeichnung) -> Quell-UV nach Brown-Conrady 1-Term mit dem
// Faktor fuer G (ohne TCA). Ohne Verzeichnung (geo.flags.x == 0 oder
// lens_on false) v_uv. lens_on = Variantenschalter LENS_STAGE in Develop,
// true im Schaerfe-Overlay. Uniformer Zweig.
fn lens_uv(v_uv: vec2<f32>, lens_on: bool) -> vec2<f32> {
  let dc = v_uv - 0.5;
  let dr2 = dot(dc, dc);
  let kg = geo.lens.x * DISTORTION_GAIN;
  var src_uv = v_uv;
  if (lens_on && geo.flags.x != 0u) {
    src_uv = dc * (1.0 + kg * dr2) + 0.5;
  }
  return src_uv;
}
