// Schaerfe-Overlay der Lupe (N7 Task 7b, Spec „Schärfe-Overlay“ → „Zeichnen“).
//
// Eigener Pass `sharpness-overlay` nach dem Develop in eine RGBA8-Textur in
// Ausgabe- bzw. Kachelgroesse, vormultipliziertes Alpha, sRGB-kodierte
// Werte (wie die Develop-Ausgabe, Rgba8Unorm). Ausgabepixel -> Quell-UV mit
// derselben Geometrie wie Develop: vs_main und Geo (Bindung 5) aus
// shared.wgsl (UV-Matrix, bei einer Kachel mal Kachel-UV), Verzeichnung ueber
// lens_uv (TCA nicht: gemessen wird Y). Quell-UV ausserhalb von 0..1 hat
// keine Messung und bleibt durchsichtig.
//
// Zwei Einstiege, je Darstellung eine Pipeline:
// - fs_edges: Kanten-Maske R8 (Format sharpness.rs: 0 nichts, EDGE_RAND
//   dunkler Saum, EDGE_MIN..255 Kante mit Staerke (c - EDGE_MIN) / (255 -
//   EDGE_MIN)). Genau ein textureLoad je Pixel, nie gefiltert, kein
//   Nachbarzugriff (Task 1: 5 Zugriffe 1,91 ms, 1 Zugriff 1,64 ms).
// - fs_heat: Heatmap R16Float je Block (Wert = Gradient/T, < 0 = keine
//   Struktur), bilinear zwischen Blockmitten: die vier Nachbarbloecke per
//   textureLoad an der Mitte des getroffenen Quellpixels, gueltige Bloecke
//   als t (logarithmische, absolute Skala HEAT_LO..HEAT_HI) gewichtet
//   gemittelt und cividis-gefaerbt, der Anteil
//   ungueltiger Bloecke mischt das Grau „keine Struktur“ dazu.
//
// Modul = Prelude (lumen_gpu::shader::wgsl_prelude) + shared.wgsl +
// Overlay-Konstanten (OV_*, sharpness_overlay::overlay_consts) + diese Datei
// (lumen_gpu::shader::sharpness_overlay_wgsl). Allein kein gueltiges Modul.

// Fenster der Kanten-Textur in der ganzen Quelle wie Geo.src_win (Textur-UV
// = edge_win.xy + uv * edge_win.zw; ganze Maske (0, 0, 1, 1)); src_px =
// Quellgroesse in Pixeln, inv_block = 1 / Blockgroesse.
struct Ov {
  edge_win: vec4<f32>,
  src_px: vec2<f32>,
  inv_block: f32,
  _reserve: f32,
}
@group(0) @binding(10) var<uniform> ov: Ov;
@group(0) @binding(11) var edges: texture_2d<f32>;
@group(0) @binding(12) var heat: texture_2d<f32>;

// Quell-UV der ganzen Quelle nach Linse; false = ausserhalb der Quelle.
fn in_quelle(uv: vec2<f32>) -> bool {
  return all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
}

@fragment
fn fs_edges(vin: VsOut) -> @location(0) vec4<f32> {
  let uv = lens_uv(vin.uv, true);
  if (!in_quelle(uv)) {
    return vec4<f32>(0.0);
  }
  let e = ov.edge_win.xy + uv * ov.edge_win.zw;
  let dim = vec2<i32>(textureDimensions(edges));
  let p = clamp(vec2<i32>(floor(e * vec2<f32>(dim))), vec2<i32>(0), dim - 1);
  let c = u32(round(textureLoad(edges, p, 0).r * 255.0));
  if (c < OV_EDGE_RAND) {
    return vec4<f32>(0.0);
  }
  if (c < OV_EDGE_MIN) {
    return vec4<f32>(0.0, 0.0, 0.0, OV_RAND_ALPHA);
  }
  let a = f32(c - OV_EDGE_MIN) / f32(255u - OV_EDGE_MIN);
  return vec4<f32>(OV_EDGE_RGB * a, a);
}

// Farbskala „cividis“ (stueckweise linear durch drei Stuetzpunkte,
// OV_CIVIDIS_*), t in 0..1.
fn cividis(t: f32) -> vec3<f32> {
  if (t < 0.5) {
    return mix(OV_CIVIDIS_0, OV_CIVIDIS_1, t * 2.0);
  }
  return mix(OV_CIVIDIS_1, OV_CIVIDIS_2, t * 2.0 - 1.0);
}

// Blockwert -> Skala 0..1 (logarithmisch zwischen HEAT_LO und HEAT_HI).
fn heat_t(h: f32) -> f32 {
  return clamp((log(h) - OV_LOG_LO) / (OV_LOG_HI - OV_LOG_LO), 0.0, 1.0);
}

@fragment
fn fs_heat(vin: VsOut) -> @location(0) vec4<f32> {
  let uv = lens_uv(vin.uv, true);
  if (!in_quelle(uv)) {
    return vec4<f32>(0.0);
  }
  // Blockkoordinate der Mitte des getroffenen Quellpixels (Blockmitten bei
  // ganzen Zahlen). Erst auf das Quellpixel einrasten wie die Kanten: so
  // haengt der Wert nicht an ULP-Unterschieden der UV (Kachel und Ganzes
  // bei Identitaet bitgleich, N7 Task 7b).
  let pos = (floor(uv * ov.src_px) + 0.5) * ov.inv_block - 0.5;
  let i0 = floor(pos);
  let f = pos - i0;
  let dim = vec2<i32>(textureDimensions(heat));
  let a = clamp(vec2<i32>(i0), vec2<i32>(0), dim - 1);
  let b = clamp(vec2<i32>(i0) + 1, vec2<i32>(0), dim - 1);
  let h00 = textureLoad(heat, vec2<i32>(a.x, a.y), 0).r;
  let h10 = textureLoad(heat, vec2<i32>(b.x, a.y), 0).r;
  let h01 = textureLoad(heat, vec2<i32>(a.x, b.y), 0).r;
  let h11 = textureLoad(heat, vec2<i32>(b.x, b.y), 0).r;
  let w00 = (1.0 - f.x) * (1.0 - f.y);
  let w10 = f.x * (1.0 - f.y);
  let w01 = (1.0 - f.x) * f.y;
  let w11 = f.x * f.y;
  // Gewichtssumme und gewichtetes t der gueltigen Bloecke (Wert > 0).
  var gueltig = 0.0;
  var t = 0.0;
  if (h00 > 0.0) {
    gueltig += w00;
    t += w00 * heat_t(h00);
  }
  if (h10 > 0.0) {
    gueltig += w10;
    t += w10 * heat_t(h10);
  }
  if (h01 > 0.0) {
    gueltig += w01;
    t += w01 * heat_t(h01);
  }
  if (h11 > 0.0) {
    gueltig += w11;
    t += w11 * heat_t(h11);
  }
  let grau = vec4<f32>(vec3<f32>(OV_GRAY * OV_GRAY_ALPHA), OV_GRAY_ALPHA);
  if (gueltig <= 0.0) {
    return grau;
  }
  let farbe = vec4<f32>(cividis(t / gueltig) * OV_HEAT_ALPHA, OV_HEAT_ALPHA);
  return farbe * gueltig + grau * (1.0 - gueltig);
}
