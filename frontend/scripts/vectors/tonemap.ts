// Referenzvektoren fuer frontend/src/editor/tonemap.ts.
// Rust-Gegenstueck: desktop/crates/lumen-core/src/tonemap.rs.
import {
  displayTransform,
  linearToSrgb,
  luminance,
  NEUTRAL_TONE_PARAMS,
  type Rgb,
  shoulder,
  smoothstep,
  srgbToLinear,
  TM_KNEE,
  TONEMAP_GLSL_CONSTANTS,
  toneRangeEv,
  type ToneParams,
  toneStage,
} from "../../src/editor/tonemap";
import type { Case } from "./encode";

function tp(p: Partial<ToneParams>): ToneParams {
  return { ...NEUTRAL_TONE_PARAMS, ...p };
}

function gray(v: number): Rgb {
  return [v, v, v];
}

// 64 Farben: Grauverlauf, fast Schwarz/Weiss, Primaer-/Sekundaerfarben,
// Testfarben aus tonemap.test.ts, Werte ausserhalb des Gamuts, Mischfarben.
// Kurze Dezimalwerte halten das Fixture klein.
const COLOURS: readonly Rgb[] = [
  ...Array.from({ length: 21 }, (_, k) => gray(k / 20)),
  gray(0.001),
  gray(0.002),
  gray(0.004),
  gray(0.98),
  gray(0.99),
  gray(0.995),
  gray(0.999),
  [1, 0, 0],
  [0, 1, 0],
  [0, 0, 1],
  [0.9, 0.1, 0.6],
  [1, 1, 0],
  [0, 1, 1],
  [1, 0, 1],
  [0.85, 0.2, 0.1],
  [0.7, 0.4, 0.2],
  [-0.05, 0.5, 1.2],
  gray(1.1),
  gray(-0.1),
  [1, 0.98, 0.95],
  [0.95, 0.97, 1],
  [0.01, 0.005, 0.002],
  [0.002, 0.01, 0.03],
  [0.8, 0.6, 0.5],
  [0.4, 0.6, 0.9],
  [0.2, 0.5, 0.15],
  [0.5, 0.25, 0.75],
  [0.3, 0.3, 0.35],
  [0.6, 0.55, 0.4],
  [0.15, 0.1, 0.05],
  [0.05, 0.1, 0.2],
  [0.9, 0.9, 0.1],
  [0.1, 0.9, 0.9],
  [0.95, 0.5, 0.05],
  [0.25, 0.75, 0.5],
  [0.33, 0.66, 0.99],
  gray(0.45),
  gray(0.55),
  gray(0.03),
  gray(0.07),
  [0.12, 0.34, 0.56],
  [0.78, 0.9, 0.12],
  [0.6, 0.2, 0.8],
];

// Die 12 Parametersaetze aus dem Plan (mehr sprengt das Fixture-Budget).
const PARAM_SETS: ReadonlyArray<readonly [string, ToneParams]> = [
  ["neutral", NEUTRAL_TONE_PARAMS],
  ["belichtung_minus3", tp({ exposure: -3 })],
  ["belichtung_plus3", tp({ exposure: 3 })],
  ["kontrast_minus05", tp({ contrast: -0.5 })],
  ["kontrast_plus06", tp({ contrast: 0.6 })],
  ["lichter_minus1", tp({ highlights: -1 })],
  ["tiefen_plus1", tp({ shadows: 1 })],
  ["weiss_plus1", tp({ whites: 1 })],
  ["schwarz_minus1", tp({ blacks: -1 })],
  ["temperatur_plus1_tint_minus1", tp({ temperature: 1, tint: -1 })],
  ["belichtung2_lichter_minus1", tp({ exposure: 2, highlights: -1 })],
  [
    "gpu_kombi",
    tp({ exposure: 0.7, contrast: 0.3, highlights: -0.6, shadows: 0.4, temperature: 0.2, tint: -0.1 }),
  ],
];

// Nicht endliche Eingaben (Review Focus 2): Farben und Regler.
const NON_FINITE_COLOURS: readonly Rgb[] = [
  [NaN, 0.5, 0.5],
  [Infinity, 0, 0],
  [-Infinity, 0.5, 0.5],
  gray(Infinity),
];
const NON_FINITE_SETS: ReadonlyArray<readonly [string, ToneParams]> = [
  ["neutral", NEUTRAL_TONE_PARAMS],
  ["belichtung_nan", tp({ exposure: NaN })],
  ["kontrast_unendlich", tp({ contrast: Infinity })],
  ["tiefen_nan", tp({ shadows: NaN })],
];

function grid<T>(count: number, f: (i: number) => T): T[] {
  return Array.from({ length: count }, (_, i) => f(i));
}

export function cases(): Case[] {
  const out: Case[] = [];

  out.push({
    fn: "constants",
    name: "Konstanten",
    input: {},
    output: {
      TONEMAP_GLSL_CONSTANTS: Object.entries(TONEMAP_GLSL_CONSTANTS),
      NEUTRAL_TONE_PARAMS,
    },
  });

  // Raster x = i / div fuer i = 0..count-1, dazu Zusatzwerte.
  const srgbExtra = [-0.1, -0, 0.0031308, 0.0031308 - 1e-9, 0.0031308 + 1e-9, 0.04045];
  srgbExtra.push(0.04045 - 1e-9, 0.04045 + 1e-9, 0.18, 1.5, 2, NaN, Infinity, -Infinity);
  for (const [fnName, f] of [
    ["srgbToLinear", srgbToLinear],
    ["linearToSrgb", linearToSrgb],
  ] as const) {
    out.push({
      fn: fnName,
      name: "raster_256",
      input: { div: 256, count: 257, extra: srgbExtra },
      output: { grid: grid(257, (i) => f(i / 256)), extra: srgbExtra.map(f) },
    });
  }

  const shoulderExtra = [-0.5, -0, 1e-6, 0.01, 0.18, 0.5, 0.9549999, TM_KNEE, TM_KNEE + 1e-6];
  shoulderExtra.push(0.96, 1.5, 1e3, 1e6, NaN, Infinity, -Infinity);
  out.push({
    fn: "shoulder",
    name: "raster_0_64",
    input: { div: 4, count: 257, extra: shoulderExtra },
    output: { grid: grid(257, (i) => shoulder(i / 4)), extra: shoulderExtra.map(shoulder) },
  });

  // displayTransform: Raster [x, x/2, x/4] mit x = i / 8 (0..32) plus Inventar-Faelle.
  const dtExtra: Rgb[] = [
    [0, 0, 0],
    [1e-7, 1e-7, 1e-7],
    [1e-6, 0, 0],
    [0.5, 0.5, 0.5],
    [1, 1, 1],
    [2, 1, 0.5],
    [8, 2, 1],
    [31.9, 1, 1],
    [32, 4, 1],
    [64, 64, 64],
    [6.8, 0.32, 0.08],
    [-1, 0.5, 0.2],
    [NaN, 0.5, 0.5],
    [Infinity, 1, 1],
  ];
  out.push({
    fn: "displayTransform",
    name: "raster_0_32",
    input: { div: 8, count: 257, extra: dtExtra },
    output: {
      grid: grid(257, (i) => {
        const x = i / 8;
        return displayTransform([x, x / 2, x / 4]);
      }),
      extra: dtExtra.map(displayTransform),
    },
  });

  // smoothstep: x = -6 + i / 4 (i = 0..48), Kanten wie in tonemap.ts, die
  // umgedrehte GLSL-Form und gleiche Kanten (0/0 = NaN).
  const edges: ReadonlyArray<readonly [number, number]> = [
    [0, 0.55],
    [0.55, 0],
    [-3, 0.5],
    [0, 5],
    [1, 1],
  ];
  for (const [e0, e1] of edges) {
    const extra = [e0, e1, NaN, Infinity, -Infinity];
    out.push({
      fn: "smoothstep",
      name: `kanten_${e0}_${e1}`,
      input: { edge0: e0, edge1: e1, start: -6, div: 4, count: 49, extra },
      output: {
        grid: grid(49, (i) => smoothstep(e0, e1, -6 + i / 4)),
        extra: extra.map((x) => smoothstep(e0, e1, x)),
      },
    });
  }

  const lumInputs: Rgb[] = [[0, 0, 0], [1, 1, 1], [1, 0, 0], [0, 1, 0], [0, 0, 1], [0.85, 0.2, 0.1]];
  lumInputs.push([-1, 2, 0.5], [NaN, 0, 0]);
  out.push({ fn: "luminance", name: "farben", input: { colours: lumInputs }, output: lumInputs.map(luminance) });

  // toneRangeEv: ev = -12 + i / 2 (i = 0..36) je Reglersatz.
  const rangeSets: ReadonlyArray<readonly [string, ToneParams]> = [
    ["tiefen_plus1", tp({ shadows: 1 })],
    ["tiefen_minus1", tp({ shadows: -1 })],
    ["lichter_plus1", tp({ highlights: 1 })],
    ["lichter_minus1", tp({ highlights: -1 })],
    ["schwarz_plus1", tp({ blacks: 1 })],
    ["schwarz_minus1", tp({ blacks: -1 })],
    ["weiss_plus1", tp({ whites: 1 })],
    ["weiss_minus1", tp({ whites: -1 })],
    ["alle_halb", tp({ shadows: 0.5, highlights: 0.5, blacks: 0.5, whites: 0.5 })],
  ];
  const evExtra = [NaN, Infinity, -Infinity, -0];
  for (const [name, p] of rangeSets) {
    out.push({
      fn: "toneRangeEv",
      name,
      input: { params: p, start: -12, div: 2, count: 37, extra: evExtra },
      output: {
        grid: grid(37, (i) => toneRangeEv(-12 + i / 2, p)),
        extra: evExtra.map((ev) => toneRangeEv(ev, p)),
      },
    });
  }

  // toneStage: ein Fall je Reglersatz mit beiden Prozessversionen. Die 64
  // Farben stehen einmal im Fall "toneStageColours" (Fixture-Budget); input
  // ohne colours heisst: diese Liste.
  out.push({ fn: "toneStageColours", name: "farben_64", input: {}, output: COLOURS });
  for (const [name, p] of PARAM_SETS) {
    out.push({
      fn: "toneStage",
      name,
      input: { params: p },
      output: { pv1: COLOURS.map((c) => toneStage(c, p, 1)), pv2: COLOURS.map((c) => toneStage(c, p, 2)) },
    });
  }
  for (const [name, p] of NON_FINITE_SETS) {
    out.push({
      fn: "toneStage",
      name: `nicht_endlich_${name}`,
      input: { params: p, colours: NON_FINITE_COLOURS },
      output: {
        pv1: NON_FINITE_COLOURS.map((c) => toneStage(c, p, 1)),
        pv2: NON_FINITE_COLOURS.map((c) => toneStage(c, p, 2)),
      },
    });
  }

  return out;
}
