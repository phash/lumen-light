// Referenzvektoren fuer frontend/src/editor/toneCurve.ts.
// Rust-Gegenstueck: desktop/crates/lumen-core/src/tone_curve.rs.
import type { ToneCurve, ToneCurvePoint } from "../../src/editor/adjustments";
import {
  computeToneCurveLut,
  evaluateToneCurve,
  TONE_CURVE_LUT_SIZE,
  tangents,
} from "../../src/editor/toneCurve";
import type { Case } from "./encode";

function pts(...xy: ReadonlyArray<readonly [number, number]>): ToneCurvePoint[] {
  return xy.map(([x, y]) => ({ x, y }));
}

// Zickzack nach Plan: 8 Punkte, x gleichmaessig, y abwechselnd 0.1/0.9.
const ZICKZACK = pts(...Array.from({ length: 8 }, (_, i) => [i / 7, i % 2 === 0 ? 0.1 : 0.9] as const));

// [Name, Punkte, Rasterschritte]. 1000 Schritte = 1 001 x-Werte (Plan-Kurven),
// die Zusatzkurven aus dem Inventar laufen mit 100 Schritten (Fixture-Budget).
const CURVES: ReadonlyArray<readonly [string, ToneCurvePoint[], number]> = [
  ["identitaet", pts([0, 0], [1, 1]), 1000],
  ["s_kurve", pts([0, 0], [0.25, 0.15], [0.75, 0.85], [1, 1]), 1000],
  [
    "acht_punkte",
    pts([0, 0], [0.1, 0.05], [0.25, 0.2], [0.4, 0.42], [0.55, 0.6], [0.7, 0.75], [0.85, 0.9], [1, 1]),
    1000,
  ],
  ["kurve_doppelte_x", pts([0, 0], [0.5, 0.2], [0.5, 0.8], [1, 1]), 1000],
  ["kurve_zickzack", ZICKZACK, 1000],
  ["gipfel", pts([0, 0], [0.5, 0.8], [1, 0.2]), 1000],
  ["tal", pts([0, 1], [0.5, 0.3], [1, 0.6]), 1000],
  // Stuetzpunkte innerhalb von 0..1: x davor/danach wird auf die Enden geklemmt.
  ["klemm", pts([0.2, 0.3], [0.8, 0.7]), 1000],
  ["fc_steil", pts([0, 0], [0.1, 0], [0.15, 0.9], [1, 1]), 100],
  ["plateau", pts([0, 0], [0.3, 0.5], [0.7, 0.5], [1, 1]), 100],
  ["fast_doppelte_x", pts([0, 0], [0.5, 0.2], [0.5 + 5e-10, 0.8], [1, 1]), 100],
  [
    "zickzack_gemischt",
    pts([0, 0.1], [0.14, 0.9], [0.28, 0.2], [0.42, 0.7], [0.57, 0.3], [0.71, 0.95], [0.85, 0.05], [1, 1]),
    100,
  ],
  ["ein_punkt", pts([0.4, 0.6]), 100],
  ["invertiert", pts([0, 1], [1, 0]), 100],
  // Kniepunkte nicht genau auf 0/1 und mit y ausserhalb des Wire-Bereichs.
  ["y_ausserhalb", pts([0, -0.2], [0.5, 1.3], [1, 0.9]), 100],
];

// Zusaetzliche x-Werte je Kurve: ausserhalb von 0..1, nicht endlich, -0 und die
// Stuetzstellen selbst samt direkten Nachbarn.
function extraXs(points: ReadonlyArray<ToneCurvePoint>): number[] {
  const xs = [-1, -0.1, -1e-12, -0, 1 + 1e-12, 1.1, 2, NaN, Infinity, -Infinity];
  for (const p of points) xs.push(p.x, p.x - 1e-12, p.x + 1e-12);
  return xs;
}

export function cases(): Case[] {
  const out: Case[] = [];

  out.push({ fn: "constants", name: "Konstanten", input: {}, output: { TONE_CURVE_LUT_SIZE } });

  for (const [name, points, steps] of CURVES) {
    const curve: ToneCurve = { points };
    out.push({ fn: "tangents", name, input: { points }, output: tangents(points) });
    const grid: number[] = [];
    for (let i = 0; i <= steps; i++) grid.push(evaluateToneCurve(curve, i / steps));
    // NaN bei einem Punkt laeuft in TS in die Segmentsuche und wirft (pts[1] fehlt).
    const extra = extraXs(points).filter((x) => points.length >= 2 || !Number.isNaN(x));
    out.push({
      fn: "evaluateToneCurve",
      name,
      // x im Raster = i / steps fuer i = 0..=steps.
      input: { curve, steps, extra },
      output: { grid, extra: extra.map((x) => evaluateToneCurve(curve, x)) },
    });
    out.push({ fn: "computeToneCurveLut", name, input: { curve }, output: computeToneCurveLut(curve) });
  }

  // Leere Kurve: evaluate klemmt x, die LUT wirft in TS (Rust: Identitaet).
  const empty: ToneCurve = { points: [] };
  out.push({ fn: "tangents", name: "leer", input: { points: [] }, output: tangents([]) });
  const extra = extraXs([]).concat([0, 0.25, 0.5, 1]);
  out.push({
    fn: "evaluateToneCurve",
    name: "leer",
    input: { curve: empty, steps: 100, extra },
    output: {
      grid: Array.from({ length: 101 }, (_, i) => evaluateToneCurve(empty, i / 100)),
      extra: extra.map((x) => evaluateToneCurve(empty, x)),
    },
  });

  return out;
}
