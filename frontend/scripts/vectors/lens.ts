// Referenzvektoren fuer frontend/src/editor/lens.ts und lensProfile.ts.
// Rust-Gegenstuecke: desktop/crates/lumen-core/src/lens.rs und lens_profile.rs.
import {
  applyDistortion,
  clampLens,
  defaultLensCorrection,
  DISTORTION_GAIN,
  type LensCorrection,
  TCA_GAIN,
  VIGNETTE_GAIN,
  vignetteMultiplier,
} from "../../src/editor/lens";
import {
  findLensProfile,
  type LensProfile,
  PROFILES,
  profileToCorrection,
} from "../../src/editor/lensProfile";
import type { Case } from "./encode";

// Bezeichner, der -0 sichtbar macht (String(-0) waere "0").
function label(x: number): string {
  return Object.is(x, -0) ? "-0" : String(x);
}

function lc(distortion: number, vignette: number, tcaR: number, tcaB: number): LensCorrection {
  return { distortion, vignette, tcaR, tcaB };
}

// 9x9-Raster in UV, inkl. Werten ausserhalb von 0..1.
const GRID: readonly number[] = [-0.1, 0, 0.125, 0.25, 0.5, 0.75, 0.875, 1, 1.1];
const DISTORTIONS: readonly number[] = [-1, -0.5, 0, 0.3, 0.7, 1, 2, NaN];
const VIGNETTES: readonly number[] = [-1, -0.5, 0, 0.5, 1, 1.5, NaN];

// Testliste aus frontend/tests/lensProfile.test.ts (x-tele bewusst vor x-mid).
const SAMPLE: LensProfile[] = [
  { id: "x-wide", make: "Sony", modelMatch: "ILCE-7", focalMax: 35, k1: -0.2, vignette: 0.3 },
  { id: "x-tele", make: "Sony", modelMatch: "ILCE-7", focalMin: 80, k1: 0.05, vignette: 0.1 },
  {
    id: "x-mid",
    make: "Sony",
    modelMatch: "ILCE-7",
    focalMin: 35,
    focalMax: 80,
    k1: -0.05,
    vignette: 0.2,
  },
  { id: "fuji-wide", make: "Fujifilm", modelMatch: "X-Pro", focalMax: 24, k1: -0.22, vignette: 0.35 },
];

type Lookup = readonly [string | null | undefined, string | null | undefined, number | null | undefined];

// Grenzfaelle gegen die echte Profilliste (Inventar, Referenzvektor-Eingaben).
const LOOKUPS: readonly Lookup[] = [
  ["Canon", "EOS 600D", 25],
  ["Canon", "EOS R", 70],
  ["Sony", "ILCE-7M3", 32],
  ["Nikon", "D7100", 135],
  ["Fujifilm", "X-Pro1", 24],
  ["Olympus", "E-M5", 38],
  ["Panasonic", "DC-G9", 25],
  ["Canon", "Canon EOS 600D", 29.9],
  ["Canon", "Canon EOS 600D", 30],
  ["Canon", "Canon EOS 600D", 30.1],
  ["Canon", "Canon EOS 600D", 70],
  ["Canon", "Canon EOS 600D", 70.1],
  ["Canon", "EOS R", 35],
  ["Canon", "EOS R", 80],
  ["Sony", "ILCE-7M3", 35],
  ["Sony", "ILCE-7M3", 85],
  ["Nikon", "NIKON D7100", 35],
  ["Nikon", "NIKON D7100", 105],
  ["Fujifilm", "X-Pro1", 60],
  ["Fujifilm", "X-Pro1", 61],
  ["Olympus", "E-M5", 24],
  ["Olympus", "E-M5", 60],
  ["Olympus", "E-M5", 61],
  ["Panasonic", "DC-G9", 60],
  ["Panasonic", "DC-G9", 61],
  ["Canon", "EOS 600D", null],
  ["Canon", "EOS 600D", undefined],
  ["Canon", "EOS 600D", NaN],
  ["Canon", "EOS 600D", Infinity],
  ["Canon", "EOS 600D", -Infinity],
  ["Canon", "EOS 600D", -0],
  ["Canon", "EOS RP", 50],
  ["Canon", "EOS R5", 100],
  ["Canon", "Canon EOS Rebel T3i", 18],
  ["Canon", "EOS Rebel T7", 50],
  ["Canon", "EOS 600D ", 50],
  ["CANON", "eos 600d", 50],
  ["canon", "EOS 600D", 50],
  [" Canon", "EOS 600D", 50],
  ["Canon ", "EOS 600D", 50],
  ["", "EOS 600D", 50],
  [null, "EOS 600D", 50],
  [undefined, "EOS 600D", 50],
  ["Canon", "", 50],
  ["Canon", null, 50],
  ["Canon", undefined, 50],
  [null, null, null],
  ["", "", NaN],
  ["Hasselblad", "X1D", 50],
  ["Unbekannt", "Irgendwas", 50],
  ["Sony", "ILCE-7RM4", 50],
];

// undefined wird als fehlender Schluessel kodiert (Rust liest es als null).
function lookupInput(make: Lookup[0], model: Lookup[1], focal: Lookup[2]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  if (make !== undefined) out.make = make;
  if (model !== undefined) out.model = model;
  if (focal !== undefined) out.focalLen = focal;
  return out;
}

function lookupName(make: Lookup[0], model: Lookup[1], focal: Lookup[2]): string {
  const s = (x: string | null | undefined) => (x === undefined ? "undefined" : JSON.stringify(x));
  const f = typeof focal === "number" ? label(focal) : String(focal);
  return `${s(make)} ${s(model)} @${f}`;
}

function lookupCase(list: "profiles" | "sample", l: Lookup): Case {
  const [make, model, focal] = l;
  const r = findLensProfile(make, model, focal, list === "sample" ? SAMPLE : PROFILES);
  return {
    fn: "findLensProfile",
    name: `${list}: ${lookupName(make, model, focal)}`,
    input: { list, ...lookupInput(make, model, focal) },
    output: { profileId: r.profile?.id ?? null, reason: r.reason },
  };
}

export function cases(): Case[] {
  const out: Case[] = [];

  out.push({
    fn: "constants",
    name: "Konstanten und Standardwerte",
    input: {},
    output: {
      DISTORTION_GAIN,
      VIGNETTE_GAIN,
      TCA_GAIN,
      defaultLensCorrection: defaultLensCorrection(),
    },
  });

  // ----- clampLens -----
  const clampInputs: readonly LensCorrection[] = [
    lc(99, -99, 5, -5),
    lc(0.5, -0.3, 0.1, -0.2),
    lc(1, -1, 1, -1),
    lc(1.0000001, -1.0000001, 0.9999999, -0.9999999),
    lc(0, -0, 0, -0),
    lc(NaN, 0.2, 0.3, 0.4),
    lc(0.1, NaN, 0.3, 0.4),
    lc(0.1, 0.2, NaN, 0.4),
    lc(0.1, 0.2, 0.3, NaN),
    lc(Infinity, -Infinity, NaN, Infinity),
    lc(-Infinity, Infinity, -Infinity, NaN),
    lc(Number.MAX_VALUE, -Number.MAX_VALUE, Number.MIN_VALUE, -Number.MIN_VALUE),
  ];
  for (const c of clampInputs) {
    out.push({
      fn: "clampLens",
      name: `${label(c.distortion)}/${label(c.vignette)}/${label(c.tcaR)}/${label(c.tcaB)}`,
      input: c,
      output: clampLens(c),
    });
  }

  // ----- applyDistortion (nicht geklemmt, auch ausserhalb von 0..1) -----
  for (const d of DISTORTIONS) {
    const points: number[][] = [];
    const result: number[][] = [];
    for (const u of GRID) {
      for (const v of GRID) {
        points.push([u, v]);
        const r = applyDistortion(u, v, d);
        result.push([r.u, r.v]);
      }
    }
    out.push({
      fn: "applyDistortion",
      name: `Raster 9x9, distortion ${label(d)}`,
      input: { distortion: d, points },
      output: result,
    });
  }
  const oddPoints: ReadonlyArray<readonly [number, number]> = [
    [NaN, 0.5],
    [0.5, Infinity],
    [-Infinity, 0],
  ];
  out.push({
    fn: "applyDistortion",
    name: "nicht-finite Punkte",
    input: { distortion: 0.5, points: oddPoints },
    output: oddPoints.map(([u, v]) => {
      const r = applyDistortion(u, v, 0.5);
      return [r.u, r.v];
    }),
  });

  // ----- vignetteMultiplier (nicht geklemmt) -----
  for (const g of VIGNETTES) {
    const points: number[][] = [];
    const result: number[] = [];
    for (const u of GRID) {
      for (const v of GRID) {
        points.push([u, v]);
        result.push(vignetteMultiplier(u, v, g));
      }
    }
    out.push({
      fn: "vignetteMultiplier",
      name: `Raster 9x9, vignette ${label(g)}`,
      input: { vignette: g, points },
      output: result,
    });
  }

  // ----- PROFILES (Bestand, Reihenfolge ist Semantik) -----
  out.push({
    fn: "PROFILES",
    name: "alle Profile aus infra/lensfun/profiles.json",
    input: {},
    output: PROFILES,
  });

  out.push({
    fn: "SAMPLE",
    name: "Testliste aus lensProfile.test.ts",
    input: {},
    output: SAMPLE,
  });

  // ----- findLensProfile -----
  // Jedes Profil mit focalMin/Mitte/focalMax (fehlende Grenze: 1 bzw. 1000).
  for (const p of PROFILES) {
    const lo = p.focalMin ?? 1;
    const hi = p.focalMax ?? 1000;
    for (const focal of [lo, (lo + hi) / 2, hi]) {
      out.push(lookupCase("profiles", [p.make, p.modelMatch, focal]));
    }
  }
  for (const l of LOOKUPS) out.push(lookupCase("profiles", l));
  const sampleLookups: readonly Lookup[] = [
    ["Sony", "ILCE-7M3", 24],
    ["Sony", "ILCE-7M3", 35],
    ["Sony", "ILCE-7M3", 35.5],
    ["Sony", "ILCE-7M3", 79],
    ["Sony", "ILCE-7M3", 80],
    ["Sony", "ILCE-7M3", 100],
    ["sony", "ilce-7m3", 24],
    [null, "x", 50],
    ["Sony", null, 50],
    ["Hasselblad", "X1D", 50],
    ["Sony", "ILCE-7M3", null],
    ["Sony", "ILCE-7M3", NaN],
    ["Fujifilm", "X-Pro2", 23],
    ["Fujifilm", "X-Pro2", 25],
  ];
  for (const l of sampleLookups) out.push(lookupCase("sample", l));

  // ----- profileToCorrection -----
  const extra: LensProfile[] = [
    { id: "extrem-1", make: "X", modelMatch: "Y", k1: -2, vignette: 99 },
    { id: "extrem-2", make: "X", modelMatch: "Y", k1: 0.4, vignette: -1.5 },
    { id: "extrem-3", make: "X", modelMatch: "Y", k1: 0.4000001, vignette: 1 },
    { id: "extrem-nan", make: "X", modelMatch: "Y", k1: NaN, vignette: NaN },
  ];
  for (const p of [...PROFILES, ...SAMPLE, ...extra]) {
    out.push({
      fn: "profileToCorrection",
      name: p.id,
      input: { k1: p.k1, vignette: p.vignette },
      output: profileToCorrection(p),
    });
  }

  return out;
}
