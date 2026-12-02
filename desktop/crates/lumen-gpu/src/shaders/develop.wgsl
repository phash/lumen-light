// WGSL-Port des Fragment-Shaders aus frontend/src/editor/shaders.ts (GLSL ES 3.00).
//
// Umfang (N4): UV aus dem Vertex-Shader (Crop/Rotation) -> Verzeichnung ->
// Quelle lesen (mit TCA) -> lokale Masken -> Weissabgleich -> Belichtung ->
// toneProcessV1 bzw. toneProcessV2 -> Saettigung/Dynamik/HSL-Mischer (7/7b)
// -> Tonkurve (7c) -> Vignette -> sRGB-Ausgabe. Reihenfolge, Klemmungen und
// Konstanten 1:1 wie im GLSL. Ausgelassene Stufen sind mit "N5:" markiert;
// mit ihren Neutralwerten sind sie im GLSL ohne Wirkung. Bypass (u.bypass)
// gibt die Quelle zurueck (nach Linse und TCA, ohne Masken und Vignette).
//
// Der Shader schreibt sRGB-kodierte Werte in ein Unorm-Ziel (kein *Srgb-
// Format), wie WebGL in den RGBA8-Drawingbuffer.
//
// Konstanten aus lumen-core (TM_*, TEMP_GAIN, TINT_GAIN, HSL_*, Masken-
// Limits, Linsen-Gains) deklariert diese Datei NICHT selbst: die Pipeline
// nutzt lumen_gpu::shader::develop_wgsl() = generiertes Prelude + diese
// Datei. Allein ist sie daher kein gueltiges Modul.

struct Params {
  exposure: f32,
  contrast: f32,
  highlights: f32,
  shadows: f32,
  whites: f32,
  blacks: f32,
  temperature: f32,
  tint: f32,
  // Dynamik, Saettigung, HSL-Mischer (Stufe 7/7b).
  vibrance: f32,
  saturation: f32,
  process_version: u32,
  // 1 = Stufe 7c aktiv (toneCurve gesetzt, auch Identitaet).
  tone_curve_active: u32,
  target_size: vec2<f32>,
  // 1 = Original anzeigen: Ausgabe = Quelle (shaders.ts:283).
  bypass: u32,
  _pad1b: u32,
  // 8 Kanaele je Achse (Reihenfolge HslChannel::ALL), Kanal i = [i / 4][i % 4].
  hsl_hue: array<vec4<f32>, 2>,
  hsl_sat: array<vec4<f32>, 2>,
  hsl_lum: array<vec4<f32>, 2>,
}

// Test-Schalter fuer Stufe 7/7b (Developer::__with_overrides). Produktion
// setzt ihn nie; false gibt es nur im Rundreise-Test.
override HSL_STAGE: bool = true;

// Pipeline-Varianten (N4, `Variant` in variant.rs): die Produktion setzt
// alle drei je Pipeline. Aus = Stufe faellt weg; korrekt nur, wenn die
// Parameter sie nicht brauchen (`Variant::for_params`).
override MASK_STAGE: bool = true;
override TCA_STAGE: bool = true;
// Linse (Leiter Stufe 5): Verzeichnung und Vignette. Aus = ohne beide
// Zweige und ohne dc/dr2 (das N3-Set hat keine Linse).
override LENS_STAGE: bool = true;

@group(0) @binding(0) var<uniform> u: Params;

// Geometrie (N4, `Geo` in params.rs): UV-Matrix Ausgabe-UV -> Quell-UV
// (Spalten, w = 0), Linse (distortion, vignette, tca_r, tca_b) und Flags
// (x: Verzeichnung rechnen, y: Vignette, z: TCA ueber der Web-Schwelle).
struct Geo {
  uv_c0: vec4<f32>,
  uv_c1: vec4<f32>,
  uv_c2: vec4<f32>,
  lens: vec4<f32>,
  flags: vec4<u32>,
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

// HSL-Mischer-Tabelle (F10, `HslLut` in params.rs): Eintrag i gilt fuer
// Farbton i / 512, xyz = (d_hue, d_sat, d_lum) / w_sum, w = 1 wenn w_sum > 1e-4.
struct HslLut {
  e: array<vec4<f32>, 512>,
}
@group(0) @binding(3) var<uniform> hsl_lut: HslLut;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_sampler: sampler;
// Tonkurven-LUT (lumen_core::tone_curve::compute_tone_curve_lut) gepackt als
// 257x1 Rg8Unorm: Texel k = (lut[clamp(k-1)], lut[clamp(k)]), siehe
// pipeline.rs packed_curve_lut. Stufe 7c liest per textureLoad und
// interpoliert in f32. Ohne Kurve: Identitaet.
@group(0) @binding(4) var curve_lut: texture_2d<f32>;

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

// GLSL-smoothstep nach Spezifikation (t = clamp((x-e0)/(e1-e0))), auch fuer
// e0 > e1 wie in toneProcessV1. Das WGSL-Builtin verbietet das bei Konstanten.
fn ss(e0: f32, e1: f32, x: f32) -> f32 {
  let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
  return t * t * (3.0 - 2.0 * t);
}

// GLSL mix(a, b, step(edge, c)) als select: gleiches Ergebnis, aber ohne
// NaN-Durchschlag, falls pow(0, y) auf einem Treiber NaN liefert.
fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
  return select(c / 12.92, pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c >= vec3<f32>(0.04045));
}

fn linear_to_srgb(c_in: vec3<f32>) -> vec3<f32> {
  let c = max(c_in, vec3<f32>(0.0));
  return select(
    c * 12.92,
    1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055,
    c >= vec3<f32>(0.0031308),
  );
}

fn luminance(c: vec3<f32>) -> f32 {
  return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// GLSL mod(x, y) = x - y * floor(x / y). WGSL `%` auf f32 schneidet dagegen
// ab (Vorzeichen des Dividenden) und wird in dieser Datei nie benutzt.
fn glsl_mod(x: f32, y: f32) -> f32 {
  return x - y * floor(x / y);
}

// rgbToHsl aus shaders.ts: h, s, l in 0..1; Grau (d <= 1e-6) hat h = s = 0.
fn rgb_to_hsl(c: vec3<f32>) -> vec3<f32> {
  let mx = max(c.r, max(c.g, c.b));
  let mn = min(c.r, min(c.g, c.b));
  let l = (mx + mn) * 0.5;
  var h = 0.0;
  var s = 0.0;
  let d = mx - mn;
  if (d > 1e-6) {
    s = select(d / (mx + mn), d / (2.0 - mx - mn), l > 0.5);
    if (mx == c.r) {
      h = (c.g - c.b) / d + select(0.0, 6.0, c.g < c.b);
    } else if (mx == c.g) {
      h = (c.b - c.r) / d + 2.0;
    } else {
      h = (c.r - c.g) / d + 4.0;
    }
    h /= 6.0;
  }
  return vec3<f32>(h, s, l);
}

// hslToRgb aus shaders.ts, die drei h2r als ein vec3 ohne Verzweigung
// (Task 9, UHD 630): t einmal um 1 verschoben wie in h2r, dann
// p + (q - p) * clamp(min(6t, 4 - 6t), 0, 1) = die vier Abschnitte von h2r
// (6t bis 1/6, q bis 1/2, 6 (2/3 - t) bis 2/3, sonst p).
fn hsl_to_rgb(hsl: vec3<f32>) -> vec3<f32> {
  let h = hsl.x;
  let s = hsl.y;
  let l = hsl.z;
  let q = select(l + s - l * s, l * (1.0 + s), l < 0.5);
  let p = 2.0 * l - q;
  var t = vec3<f32>(h + 1.0 / 3.0, h, h - 1.0 / 3.0);
  t = select(t, t + 1.0, t < vec3<f32>(0.0));
  t = select(t, t - 1.0, t > vec3<f32>(1.0));
  let k = clamp(min(6.0 * t, 4.0 - 6.0 * t), vec3<f32>(0.0), vec3<f32>(1.0));
  return select(p + (q - p) * k, vec3<f32>(l), s < 1e-6);
}

// ----- Prozessversion 1: Tonwertarbeit im Display-Raum (toneProcessV1). -----
fn tone_process_v1(lin: vec3<f32>, eff_contrast: f32) -> vec3<f32> {
  // 4. Linear -> sRGB fuer perzeptive Tonwertarbeit
  var c = linear_to_srgb(lin);
  c = clamp(c, vec3<f32>(0.0), vec3<f32>(2.0));

  // 5. Tonwertbereiche via Luminanz-Masken
  let l = luminance(c);
  let shadow_mask = ss(0.55, 0.0, l);
  let highlight_mask = ss(0.45, 1.0, l);
  let black_mask = ss(0.25, 0.0, l);
  let white_mask = ss(0.75, 1.0, l);
  c += u.shadows * 0.30 * shadow_mask;
  c += u.highlights * 0.30 * highlight_mask;
  c += u.blacks * 0.25 * black_mask;
  c += u.whites * 0.25 * white_mask;

  // 6. Kontrast um 0.5
  c = (c - 0.5) * (1.0 + eff_contrast) + 0.5;
  c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
  return c;
}

// ----- Prozessversion 2: szenenbezogene Tonabbildung (toneProcessV2). -----
// Konstanten TM_* = TONEMAP_GLSL_CONSTANTS in frontend/src/editor/tonemap.ts;
// sie stehen im generierten Prelude (lumen_core::tonemap, shader.rs).

// Log-Belichtung relativ zu Mittelgrau ohne die TM_EPS-Klemme:
// tm_ev = max(tm_log_y, log2(TM_EPS / TM_PIVOT)), weil log2 monoton ist. 1e-30 haelt
// log2 bei Y = 0 endlich.
fn tm_log_y(lin: vec3<f32>) -> f32 {
  return log2(max(luminance(lin), 1e-30) / TM_PIVOT);
}

// Schulter: Identitaet bis zum Knie, danach C1-stetiger Potenz-Auslauf gegen 1.
fn tm_shoulder(x: f32) -> f32 {
  if (x <= TM_KNEE) {
    return x;
  }
  let w = 1.0 - TM_KNEE;
  return 1.0 - w * pow(1.0 + (x - TM_KNEE) / (TM_TAIL * w), -TM_TAIL);
}

fn tone_process_v2(lin_in: vec3<f32>, eff_contrast: f32) -> vec3<f32> {
  var lin = lin_in;
  // tm_ev(Y) = log2(max(Y, TM_EPS) / TM_PIVOT) als max(log_y, ev_min).
  let log_y = tm_log_y(lin);
  let ev_min = log2(TM_EPS / TM_PIVOT);
  let ev = max(log_y, ev_min);
  // Tonbereiche als Belichtungs-Gains im Log-Raum (ein Faktor fuer alle Kanaele).
  let tone_ev =
      u.shadows * TM_SHADOWS_GAIN * (1.0 - ss(TM_SHADOWS_LO, TM_SHADOWS_HI, ev))
    + u.highlights * TM_HIGHLIGHTS_GAIN * ss(TM_HIGHLIGHTS_LO, TM_HIGHLIGHTS_HI, ev)
    + u.blacks * TM_BLACKS_GAIN * (1.0 - ss(TM_BLACKS_LO, TM_BLACKS_HI, ev))
    + u.whites * TM_WHITES_GAIN * ss(TM_WHITES_LO, TM_WHITES_HI, ev);
  // Kontrast im Log-Raum um Mittelgrau, keine harte Begrenzung. Die
  // Luminanz nach dem Ton-Gain ist Y * 2^tone_ev, ihr tm_ev also
  // max(log_y + tone_ev, ev_min): kein zweites log2, und beide Gains in
  // einem exp2 (Task 9, UHD 630; gleich bis auf Rundung).
  let contrast_ev = max(log_y + tone_ev, ev_min);
  lin *= exp2(tone_ev + contrast_ev * eff_contrast);

  // Display-Transform: Schulter auf max(r,g,b), als Verhaeltnis angewandt.
  let n = max(lin.r, max(lin.g, lin.b));
  if (n <= 1e-6) {
    return vec3<f32>(0.0);
  }
  let f_n = tm_shoulder(n);
  var c = linear_to_srgb(lin * (f_n / n));
  // Path to white: ab Sensor-Weiss Richtung Weiss entsaettigen. Bei n <= 1
  // ist log2(n) <= 0, also d = 0 und mix(c, white, 0) = c: der Zweig
  // spart log2, pow und mix (Task 9, UHD 630), Ergebnis gleich.
  if (n > 1.0) {
    let d = ss(0.0, TM_PTW_EV, log2(n));
    // Skalar statt vec3 (F10): nur ein pow statt drei, gleiche Formel.
    let white = select(f_n * 12.92, 1.055 * pow(f_n, 1.0 / 2.4) - 0.055, f_n >= 0.0031308);
    c = mix(c, vec3<f32>(white), d);
  }
  return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(vin: VsOut) -> @location(0) vec4<f32> {
  // v_uv aus dem Vertex-Shader: Crop und Rotation stecken in der UV-Matrix.
  let v_uv = vin.uv;

  // Verzeichnung (Brown-Conrady 1-Term) vor dem Texture-Fetch. Uniformer
  // Zweig: ohne Verzeichnung und ohne TCA ist src_uv = v_uv.
  let dc = v_uv - 0.5;
  let dr2 = dot(dc, dc);
  let kg = geo.lens.x * DISTORTION_GAIN;
  var src_uv = v_uv;
  if (LENS_STAGE && geo.flags.x != 0u) {
    src_uv = dc * (1.0 + kg * dr2) + 0.5;
  }
  // TCA: R und B mit eigenem Verzeichnungsfaktor, G und A bei src_uv
  // (drei Fetches); sonst ein Fetch. Variante TCA_STAGE und Web-Schwelle.
  var src: vec4<f32>;
  if (TCA_STAGE && geo.flags.z != 0u) {
    let kr = kg + geo.lens.z * TCA_GAIN;
    let kb = kg + geo.lens.w * TCA_GAIN;
    let src_uv_r = dc * (1.0 + kr * dr2) + 0.5;
    let src_uv_b = dc * (1.0 + kb * dr2) + 0.5;
    let ga = textureSampleLevel(src_tex, src_sampler, src_uv, 0.0);
    let r_ch = textureSampleLevel(src_tex, src_sampler, src_uv_r, 0.0).r;
    let b_ch = textureSampleLevel(src_tex, src_sampler, src_uv_b, 0.0).b;
    src = vec4<f32>(r_ch, ga.g, b_ch, ga.a);
  } else {
    src = textureSampleLevel(src_tex, src_sampler, src_uv, 0.0);
  }

  // N5: Noise-Reduction (3x3 bilateral).

  // Bypass an der GLSL-Stelle (nach Linse, TCA, Rauschminderung): ohne
  // Ton, Farbe, HSL, Kurve, Masken und Vignette. Uniformer Zweig.
  if (u.bypass == 1u) {
    return src;
  }

  // Lokale Masken: eff = global + Summe(m * local), linear vor radial, in
  // Listenreihenfolge, ohne Klemmen. Konstante Schleifengrenze; jeder
  // Durchlauf prueft die Anzahl als uniformen Zweig statt `break` (Leiter
  // Stufe 2): feste Durchlaufzahl, der Treiber rollt die Schleife aus und
  // liest die Plaetze mit festem Offset. Gleiche Rechnung, gleiche Reihen-
  // folge wie im GLSL. Variante MASK_STAGE.
  var eff = vec4<f32>(u.exposure, u.contrast, u.saturation, u.temperature);
  if (MASK_STAGE) {
    for (var i = 0u; i < MAX_LINEAR_MASKS; i++) {
      if (i < masks.counts.x) {
        let s = masks.slots[LINEAR_BASE + i];
        let x = clamp(dot(v_uv, s.geom.xy) + s.geom.z, 0.0, 1.0);
        eff += (x * x * (3.0 - 2.0 * x)) * s.local;
      }
    }
    for (var i = 0u; i < MAX_RADIAL_MASKS; i++) {
      if (i < masks.counts.y) {
        let s = masks.slots[RADIAL_BASE + i];
        let q = v_uv * s.geom.xy + s.geom.zw;
        let x = clamp(dot(q, q) * s.ramp.x + s.ramp.y, 0.0, 1.0);
        eff += (1.0 - x * x * (3.0 - 2.0 * x)) * s.local;
      }
    }
  }
  let eff_exposure = eff.x;
  let eff_contrast = eff.y;
  let eff_temperature = eff.w;

  // 1. sRGB -> Linear
  var lin = srgb_to_linear(src.rgb);

  // 2. Weissabgleich (in linear): Temperatur shiftet R/B, Tint shiftet G vs M
  let temp_k = eff_temperature * TEMP_GAIN;
  let tint_k = u.tint * TINT_GAIN;
  // Ein vec3-Gain aus Uniforms statt fuenf Einzelmultiplikationen je Pixel
  // (Task 9, UHD 630; gleich bis auf Rundung).
  let tint_rb = 1.0 - tint_k * 0.5;
  lin *= vec3<f32>((1.0 + temp_k) * tint_rb, 1.0 + tint_k, (1.0 - temp_k) * tint_rb);

  // 3. Belichtung (linear)
  lin *= pow(2.0, eff_exposure);
  lin = max(lin, vec3<f32>(0.0));

  // 4.-6. Tonwertarbeit nach Prozessversion (uniformer Zweig).
  var c: vec3<f32>;
  if (u.process_version >= 2u) {
    c = tone_process_v2(lin, eff_contrast);
  } else {
    c = tone_process_v1(lin, eff_contrast);
  }

  // Saettigung mit den Masken-Anteilen.
  let eff_saturation = eff.z;

  // 7. Saettigung & Dynamik in HSL. Die Rundreise laeuft fuer jedes Pixel,
  // auch bei neutralen Reglern (wie im GLSL); HSL_STAGE = false nur im Test.
  if (HSL_STAGE) {
    var hsl = rgb_to_hsl(c);
    let vib_boost = u.vibrance * (1.0 - hsl.y) * (1.0 - hsl.y);
    hsl.y = clamp(hsl.y + vib_boost, 0.0, 1.0);
    hsl.y = clamp(hsl.y * (1.0 + eff_saturation), 0.0, 1.0);

    // 7b. HSL-Mischer: pro Farbtonbereich Hue/Saturation/Luminance shiften.
    // Gauss-Gewichte um die 8 Center-Hues (Reihenfolge HslChannel::ALL).
    // Die Gauss-Gewichte um die 8 Center-Hues stehen vorberechnet in
    // hsl_lut (F10); linear interpoliert, Kreis schliesst sich bei 1.
    let x = hsl.x * 512.0;
    let x0 = floor(x);
    let f = x - x0;
    let i0 = u32(x0) & 511u;
    let m = mix(hsl_lut.e[i0], hsl_lut.e[(i0 + 1u) & 511u], f);
    if (m.w > 0.5) {
      hsl.x = glsl_mod(hsl.x + m.x * HSL_HUE_GAIN + 1.0, 1.0);
      hsl.y = clamp(hsl.y * (1.0 + m.y), 0.0, 1.0);
      hsl.z = clamp(hsl.z + m.z * HSL_LUM_GAIN, 0.0, 1.0);
    }
    c = hsl_to_rgb(hsl);
  }
  // 7c. Tonkurve (Luminanz). Die LUT rechnet lumen-core (monotone Hermite).
  // Gelesen wird wie texture(u_toneCurveLut, vec2(L, 0.5)) mit LINEAR und
  // CLAMP_TO_EDGE (GLES-Formel), aber in f32 per textureLoad: llvmpipe
  // filtert R8 sonst auf 1/255 gerundet, und newL / L verstaerkt das in
  // dunklen Pixeln. Ein Load an floor(x) + 1 liefert beide Nachbarn
  // (r = lut[clamp(floor(x))], g = lut[clamp(floor(x) + 1)]).
  if (u.tone_curve_active == 1u) {
    let curve_l = luminance(c);
    let curve_x = curve_l * 256.0 - 0.5;
    let curve_i = floor(curve_x);
    let curve_ab = textureLoad(curve_lut, vec2<u32>(u32(clamp(curve_i + 1.0, 0.0, 256.0)), 0u), 0);
    let curve_new_l = mix(curve_ab.r, curve_ab.g, curve_x - curve_i);
    if (curve_l > 1e-4) {
      c = clamp(c * curve_new_l / curve_l, vec3<f32>(0.0), vec3<f32>(1.0));
    }
  }
  // N5: 7c2. Highlight-Recovery, 7d. Sharpening, 7e. Local Contrast.

  // 8. Vignette mit dem unverzeichneten dc, vor der Schlussklemmung.
  // Uniformer Zweig: ohne Vignette bleibt nur die Klemmung.
  if (LENS_STAGE && geo.flags.y != 0u) {
    c *= 1.0 + geo.lens.y * VIGNETTE_GAIN * dr2;
  }
  c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));

  return vec4<f32>(c, src.a);
}
