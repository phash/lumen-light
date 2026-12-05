// WGSL-Port des Fragment-Shaders aus frontend/src/editor/shaders.ts (GLSL ES 3.00).
//
// Umfang (N4): UV aus dem Vertex-Shader (Crop/Rotation) -> Verzeichnung ->
// Quelle lesen (mit TCA) -> lokale Masken -> Weissabgleich -> Belichtung ->
// toneProcessV1 bzw. toneProcessV2 -> Saettigung/Dynamik/HSL-Mischer (7/7b)
// -> Tonkurve (7c) -> Lichterrettung (7c2, N5) -> Schaerfen (7d, N5) ->
// lokaler Kontrast (7e, N5) -> Vignette -> sRGB-Ausgabe.
// Reihenfolge, Klemmungen und Konstanten 1:1 wie im GLSL. Ausgelassene
// Stufen (Rauschminderung, N5 Task 6) sind mit "N5:" markiert; mit ihren
// Neutralwerten sind sie im GLSL ohne Wirkung. Bypass (Bit FLAG_BYPASS in u.flags) gibt die Quelle zurueck
// (nach Linse und TCA, ohne Masken und Vignette).
//
// Der Shader schreibt sRGB-kodierte Werte in ein Unorm-Ziel (kein *Srgb-
// Format), wie WebGL in den RGBA8-Drawingbuffer.
//
// Konstanten aus lumen-core (TM_*, TEMP_GAIN, TINT_GAIN, HSL_*, Masken-
// Limits, Linsen-Gains, FLAG_*) deklariert diese Datei NICHT selbst, ebenso wenig
// Geo/Masks/Raster/Sampler und vs_main: die Pipeline nutzt
// lumen_gpu::shader::develop_wgsl() = generiertes Prelude + shared.wgsl +
// diese Datei. Allein ist sie daher kein gueltiges Modul.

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
  // Schalter-Bits (N5 Ruling 1, Werte per Codegen aus params::flag):
  // FLAG_TONE_CURVE = Stufe 7c aktiv (toneCurve gesetzt, auch Identitaet);
  // FLAG_BYPASS = Original anzeigen, Ausgabe = Quelle (shaders.ts:283);
  // FLAG_MASK_EFFECT = an Bindung 8 haengt ein Eintrag der Masken-Wirkung,
  // nicht der 1x1-Platzhalter (E3 a, setzt Developer::encode);
  // FLAG_DETAIL = an Bindung 9 haengt ein Detail-Cache-Eintrag (Task 3).
  flags: u32,
  // Stufe 7c2 Lichterrettung, 7d Schaerfen, 7e lokaler Kontrast (N5).
  highlight_recovery: f32,
  sharpness: f32,
  local_contrast: f32,
  // Immer 0 (HSL-Arrays 16-Byte-ausgerichtet).
  _reserve: u32,
  // 8 Kanaele je Achse (Reihenfolge HslChannel::ALL), Kanal i = [i / 4][i % 4].
  hsl_hue: array<vec4<f32>, 2>,
  hsl_sat: array<vec4<f32>, 2>,
  hsl_lum: array<vec4<f32>, 2>,
}

// Test-Schalter fuer Stufe 7/7b (Developer::__with_overrides). Produktion
// setzt ihn nie; false gibt es nur im Rundreise-Test.
override HSL_STAGE: bool = true;

// Pipeline-Varianten (N4, `Variant` in variant.rs): die Produktion setzt
// alle vier je Pipeline. Aus = Stufe faellt weg; korrekt nur, wenn die
// Parameter sie nicht brauchen (`Variant::for_params`).
override MASK_STAGE: bool = true;
override TCA_STAGE: bool = true;
// Linse (Leiter Stufe 5): Verzeichnung und Vignette. Aus = ohne beide
// Zweige und ohne dc/dr2 (das N3-Set hat keine Linse).
override LENS_STAGE: bool = true;
// Schaerfen/lokaler Kontrast ueber den Detail-Cache (N5 Task 3, Builder-
// Ruling 10): aus = ohne Stufen 7d/7e und ohne detail_at.
override DETAIL_STAGE: bool = true;

@group(0) @binding(0) var<uniform> u: Params;


// HSL-Mischer-Tabelle (F10, `HslLut` in params.rs): Eintrag i gilt fuer
// Farbton i / 512, xyz = (d_hue, d_sat, d_lum) / w_sum, w = 1 wenn w_sum > 1e-4.
struct HslLut {
  e: array<vec4<f32>, 512>,
}
@group(0) @binding(3) var<uniform> hsl_lut: HslLut;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
// Tonkurven-LUT (lumen_core::tone_curve::compute_tone_curve_lut) gepackt als
// 257x1 Rg8Unorm: Texel k = (lut[clamp(k-1)], lut[clamp(k)]), siehe
// pipeline.rs packed_curve_lut. Stufe 7c liest per textureLoad und
// interpoliert in f32. Ohne Kurve: Identitaet.
@group(0) @binding(4) var curve_lut: texture_2d<f32>;

// Masken-Wirkung (N4 Task 10, Manuel E2 = A, Bindung 8): je Ausgabepixel
// Summe(m * local) aller gepackten Masken als Rgba16Float in Zielgroesse,
// gerendert vom Masken-Pass (mask_effect.wgsl) nur bei geaenderten Masken,
// Crop/Begradigen oder Zielgroesse. Ohne Maske ein 1x1-Nullplatzhalter.
@group(0) @binding(8) var mask_effect: texture_2d<f32>;

// Detail-Cache (N5 Task 3, Bindung 9, Manuel 3): je Quelltexel rgb = avg4,
// a = gauss5x5(Y) als Rgba32Float in Quellgroesse (detail_cache.wgsl), nur
// bei neuer Quelle gerendert. Ohne Schaerfen/lokalen Kontrast ein
// 1x1-Nullplatzhalter (Bit FLAG_DETAIL aus). Nicht filterbar: Develop
// interpoliert selbst (detail_at).
@group(0) @binding(9) var detail_cache: texture_2d<f32>;

// Test-Schalter fuer die Paritaet Cache <-> direkt (N5 Ruling 14,
// Developer::__with_overrides). 0 = Produktion: Cache, im Randband direkt
// mit textureSampleLevel wie GLSL; 1 = ueberall direkt mit
// textureSampleLevel; 2 = ueberall direkt mit eigener bilinearer
// Interpolation aus 4 textureLoad je Tap (exakt wie der Cache).
override DETAIL_DIRECT: u32 = 0u;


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

// Bilineare Interpolation aus 4 textureLoad an x (Texelraum, x = uv * dims
// - 0.5): Indizes floor(x) und floor(x) + 1 auf [0, hi] geklemmt, Gewichte
// fract(x). Wie LINEAR + CLAMP_TO_EDGE, aber in f32 (Detail-Cache ist nicht
// filterbar, Manuel 3).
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

// avg4 (rgb) und gauss5x5(Y) (a) direkt aus der Quelle wie shaders.ts:394-418:
// Taps bei src_uv + off * px; `eigen` = eigene bilineare Interpolation
// (DETAIL_DIRECT 2), sonst textureSampleLevel (Hardware-Bilinear wie GLSL).
// Die 4 Taps von avg4 sind eine Teilmenge der 25 Gauss-Taps.
fn detail_direkt(uv: vec2<f32>, dims: vec2<f32>, hi: vec2<i32>, eigen: bool) -> vec4<f32> {
  let px = 1.0 / dims;
  let x = uv * dims - 0.5;
  var avg = vec3<f32>(0.0);
  var y_blur = 0.0;
  var wsum = 0.0;
  for (var oy = -2; oy <= 2; oy++) {
    for (var ox = -2; ox <= 2; ox++) {
      let off = vec2<f32>(f32(ox), f32(oy));
      var sn: vec3<f32>;
      if (eigen) {
        sn = bilinear_load(src_tex, x + off, hi).rgb;
      } else {
        sn = textureSampleLevel(src_tex, src_sampler, uv + off * px, 0.0).rgb;
      }
      let w = exp(-f32(ox * ox + oy * oy) / 4.5);
      y_blur += luminance(sn) * w;
      wsum += w;
      if (abs(ox) + abs(oy) == 1) {
        avg += sn;
      }
    }
  }
  return vec4<f32>(avg * 0.25, y_blur / max(wsum, 1e-4));
}

// Detail-Werte am Abfragepunkt src_uv (Spec „Detail-Cache“): im Inneren
// bilinear aus dem Cache (filter(bilinear) == bilinear(filter)); liegt
// x = uv * dims - 0.5 ausserhalb [0, dims - 1] (halber Texel am Rand,
// Verzeichnung/Rotation ausserhalb des Bildes), direkt aus der Quelle, weil
// dort der direkte Pfad jeden Tap einzeln klemmt.
fn detail_at(uv: vec2<f32>) -> vec4<f32> {
  let hi = vec2<i32>(textureDimensions(src_tex)) - 1;
  let dims = vec2<f32>(hi + 1);
  if (DETAIL_DIRECT == 2u) {
    return detail_direkt(uv, dims, hi, true);
  }
  let x = uv * dims - 0.5;
  let rand = any(x < vec2<f32>(0.0)) || any(x > dims - 1.0);
  if (DETAIL_DIRECT == 1u || rand) {
    return detail_direkt(uv, dims, hi, false);
  }
  return bilinear_load(detail_cache, x, hi);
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
  if ((u.flags & FLAG_BYPASS) != 0u) {
    return src;
  }

  // Lokale Masken: eff = global + Summe(m * local). Die Summe rechnet der
  // Masken-Pass (mask_effect.wgsl) in die Textur an Bindung 8; hier ein
  // textureLoad je Pixel an derselben Pixelposition. Variante MASK_STAGE.
  // Uniformer Zweig ueber das Bit FLAG_MASK_EFFECT (E3 a, statt der
  // Maskenzahl aus Bindung 6): ohne gepackte Maske ist nur der
  // 1x1-Platzhalter gebunden (Uber-Variante vor dem Hintergrundbau), ein
  // Load ausserhalb waere je nach Treiber nicht 0.
  var eff = vec4<f32>(u.exposure, u.contrast, u.saturation, u.temperature);
  if (MASK_STAGE && (u.flags & FLAG_MASK_EFFECT) != 0u) {
    eff += textureLoad(mask_effect, vec2<i32>(vin.pos.xy), 0);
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
  if ((u.flags & FLAG_TONE_CURVE) != 0u) {
    let curve_l = luminance(c);
    let curve_x = curve_l * 256.0 - 0.5;
    let curve_i = floor(curve_x);
    let curve_ab = textureLoad(curve_lut, vec2<u32>(u32(clamp(curve_i + 1.0, 0.0, 256.0)), 0u), 0);
    let curve_new_l = mix(curve_ab.r, curve_ab.g, curve_x - curve_i);
    if (curve_l > 1e-4) {
      c = clamp(c * curve_new_l / curve_l, vec3<f32>(0.0), vec3<f32>(1.0));
    }
  }
  // 7c2. Lichterrettung wie shaders.ts:373-389 (RawTherapee Blend-Modus,
  // vereinfacht): geklemmte Kanaele (>= 0.94, step) werden auf das Mittel
  // der ungeklemmten gezogen; bei 0 oder 3 geklemmten Kanaelen keine
  // Wirkung (echtes Weiss bleibt). Uniformer Zweig.
  if (u.highlight_recovery > 0.001) {
    let hr_clipped = step(vec3<f32>(0.94), c);
    let hr_n = hr_clipped.r + hr_clipped.g + hr_clipped.b;
    if (hr_n > 0.5 && hr_n < 2.5) {
      let hr_unclipped = c * (1.0 - hr_clipped);
      let hr_ref = (hr_unclipped.r + hr_unclipped.g + hr_unclipped.b) / max(0.001, 3.0 - hr_n);
      let hr_recovered = mix(c, vec3<f32>(hr_ref), hr_clipped);
      c = mix(c, hr_recovered, u.highlight_recovery);
    }
  }
  // 7d. Schaerfen und 7e. lokaler Kontrast wie shaders.ts:394-426, die
  // Nachbarn aus dem Detail-Cache (detail_at), das Zentrum src (nach TCA).
  // Variante DETAIL_STAGE, uniformer Zweig ueber FLAG_DETAIL (Cache
  // gebunden); jede Stufe nur ueber ihrer GLSL-Schwelle.
  if (DETAIL_STAGE && (u.flags & FLAG_DETAIL) != 0u) {
    let det = detail_at(src_uv);
    // 7d. Unsharp-Mask mit 4-Tap-Laplacian (avg4).
    if (u.sharpness > 0.001) {
      let hf = src.rgb - det.rgb;
      c = clamp(c + hf * u.sharpness * 1.5, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    // 7e. Unsharp-Mask im Y-Kanal (gauss5x5), als Y-Verhaeltnis auf c.
    if (abs(u.local_contrast) > 0.001) {
      let y_src = luminance(src.rgb);
      let delta_y = y_src - det.a;
      let gain = u.local_contrast * LOCAL_CONTRAST_GAIN;
      let y_target = y_src + delta_y * gain;
      let y_curr = luminance(c);
      if (y_curr > 1e-4 && y_target > 0.0) {
        let ratio = (y_curr + delta_y * gain) / y_curr;
        c = clamp(c * ratio, vec3<f32>(0.0), vec3<f32>(1.0));
      }
    }
  }

  // 8. Vignette mit dem unverzeichneten dc, vor der Schlussklemmung.
  // Uniformer Zweig: ohne Vignette bleibt nur die Klemmung.
  if (LENS_STAGE && geo.flags.y != 0u) {
    c *= 1.0 + geo.lens.y * VIGNETTE_GAIN * dr2;
  }
  c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));

  return vec4<f32>(c, src.a);
}
