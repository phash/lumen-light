// Masken-Pass (N4 Task 10, Manuel E2 = A): schreibt je Ausgabepixel die
// gemeinsame Wirkung aller gepackten Masken, Summe(m * local) als vec4
// (Belichtung, Kontrast, Saettigung, Temperatur), ohne die globalen Werte,
// in die Masken-Wirkungs-Textur (Rgba16Float, Zielgroesse). Develop liest sie
// an Bindung 8 (develop.wgsl).
//
// Die Schleifen sind die aus develop.wgsl nach Leiter-Stufe 2 unveraendert:
// Koeffizienten von der CPU (`pack_masks`), linear vor radial, in
// Listenreihenfolge, konstante Schleifengrenze mit uniformem Zweig je
// Durchlauf. v_uv kommt aus demselben vs_main (shared.wgsl).
//
// Raster-Naht: Rastermasken (KI-Masken nach N9) wuerden hier bei src_uv aus
// Bindung 7 gelesen und mit aufsummiert; in N4 ist counts.z immer 0.
//
// Modul = Prelude + shared.wgsl + diese Datei (lumen_gpu::shader::
// mask_effect_wgsl()).

@fragment
fn fs_mask(vin: VsOut) -> @location(0) vec4<f32> {
  let v_uv = vin.uv;
  var eff = vec4<f32>(0.0);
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
  return eff;
}
