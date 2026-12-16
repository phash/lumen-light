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
// - fs_heat: Heatmap Rg16Float je Block (r = gueltig * t, g = gueltig; t =
//   logarithmische, absolute Skala HEAT_LO..HEAT_HI, auf der CPU gerechnet,
//   gueltig = 0 fuer „keine Struktur“). Ein textureSampleLevel (linear,
//   Clamp-to-Edge, Bindung 2) an der Mitte des getroffenen Quellpixels liefert
//   bilinear zwischen Blockmitten Summe(w * gueltig * t) und Summe(w *
//   gueltig): Farbe cividis(r / g) mit HEAT_ALPHA, der ungueltige Anteil 1 - g
//   mischt das Grau „keine Struktur“ dazu (Fix-Runde 1: ein Lesezugriff statt
//   vier, kein log im Shader).
//
// Modul = Prelude (lumen_gpu::shader::wgsl_prelude) + shared.wgsl +
// Overlay-Konstanten (OV_*, sharpness_overlay::overlay_consts) + diese Datei
// (lumen_gpu::shader::sharpness_overlay_wgsl). Allein kein gueltiges Modul.

// Beide Lookups rechnen in Quellpixeln: px = floor(uv * src_px) ist
// ganzzahlig und in Kachel und Ganzem gleich, solange die UV gleich ist
// (Fix-Runde 1: keine normierten Fensterfaktoren mehr, die an Texelgrenzen
// anders runden). Kanten-Texel = floor((px - edge_origin) * edge_scale)
// (Kachelmaske: Fensterursprung, Faktor 1; ganze gepoolte Maske: Ursprung 0,
// Faktor edges_size / src_size); inv_block = 1 / Blockgroesse.
struct Ov {
  src_px: vec2<f32>,
  edge_origin: vec2<f32>,
  edge_scale: vec2<f32>,
  inv_block: f32,
  _reserve: f32,
  // edges_size - 1 und 1 / Heatmap-Groesse: ersetzen textureDimensions je
  // Pixel (Optimierungsrunde N7 Task 16).
  edges_max: vec2<f32>,
  heat_inv_size: vec2<f32>,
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
  let px = floor(uv * ov.src_px);
  let e = floor((px - ov.edge_origin) * ov.edge_scale);
  let p = vec2<i32>(clamp(e, vec2<f32>(0.0), ov.edges_max));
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

// Heatmap (Optimierungsrunde N7 Task 16): dieselbe Abbildung wie
//   t = clamp(r / g, 0, 1), c = cividis(t) (stueckweise linear),
//   rgb = c * HEAT_ALPHA * g + GRAU * (1 - g), a = HEAT_ALPHA * g + GRAU_A * (1 - g)
// algebraisch umgestellt, ohne Division und ohne Verzweigung:
//   g * t = clamp(r, 0, g), Abschnitt t < 0.5 <=> r < 0.5 * g,
//   rgb = GRAU + g * P + (g * t) * Q mit P, Q je Abschnitt (Konstanten),
//   bei g = 0 exakt GRAU wie das fruehere fruehe return.
// Auf UHD 630 ist der Pass ALU-gebunden: Heatmap 1,86 -> 1,48 ms (Ledger Task 16).
const OV_GRAU_RGB: vec3<f32> = vec3<f32>(OV_GRAY * OV_GRAY_ALPHA);
const OV_HP_LO: vec3<f32> = OV_CIVIDIS_0 * OV_HEAT_ALPHA - OV_GRAU_RGB;
const OV_HQ_LO: vec3<f32> = 2.0 * OV_HEAT_ALPHA * (OV_CIVIDIS_1 - OV_CIVIDIS_0);
const OV_HP_HI: vec3<f32> = (2.0 * OV_CIVIDIS_1 - OV_CIVIDIS_2) * OV_HEAT_ALPHA - OV_GRAU_RGB;
const OV_HQ_HI: vec3<f32> = 2.0 * OV_HEAT_ALPHA * (OV_CIVIDIS_2 - OV_CIVIDIS_1);

@fragment
fn fs_heat(vin: VsOut) -> @location(0) vec4<f32> {
  let uv = lens_uv(vin.uv, true);
  if (!in_quelle(uv)) {
    return vec4<f32>(0.0);
  }
  // Mitte des getroffenen Quellpixels in Blockeinheiten (Blockmitten bei
  // k + 0.5), dann Textur-UV. Eingerastet wie die Kanten: Kachel und Ganzes
  // bei Identitaet bitgleich.
  let pos = (floor(uv * ov.src_px) + 0.5) * ov.inv_block;
  let rg = textureSampleLevel(heat, src_sampler, pos * ov.heat_inv_size, 0.0).rg;
  // Half-Interpolation kann knapp ueber 1 bzw. r knapp ueber g liefern.
  let g = clamp(rg.g, 0.0, 1.0);
  let gt = clamp(rg.r, 0.0, g);
  let unten = rg.r < 0.5 * g;
  let p = select(OV_HP_HI, OV_HP_LO, unten);
  let q = select(OV_HQ_HI, OV_HQ_LO, unten);
  let a = OV_GRAY_ALPHA + g * (OV_HEAT_ALPHA - OV_GRAY_ALPHA);
  return vec4<f32>(OV_GRAU_RGB + g * p + gt * q, a);
}
