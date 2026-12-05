// Referenzvektoren fuer frontend/src/editor/adjustments.ts.
// Rust-Gegenstueck: desktop/crates/lumen-core/src/adjustments.rs.
import {
  ADJUSTMENTS,
  adjustmentsByGroup,
  clampAdjustment,
  defaultAdjustments,
  defaultHslAdjustments,
  defaultToneCurve,
  DESKTOP_ADJUSTMENTS,
  explicitProcessVersion,
  formatAdjustmentValue,
  HSL_CHANNELS,
  type HslAdjustments,
  isAtDefault,
  isHslNeutral,
  isToneCurveIdentity,
  normalizeProcessVersion,
  type ToneCurve,
} from "../../src/editor/adjustments";
import type { Case } from "./encode";

// Bezeichner, der -0 sichtbar macht (String(-0) waere "0").
function label(x: number): string {
  return Object.is(x, -0) ? "-0" : String(x);
}

// Pro Regler: Grenzen und knapp daneben, nicht endliche Werte, -0, kleine Abweichung.
function clampInputs(min: number, max: number): number[] {
  return [
    min - 1, min, -0, 0, max, max + 1, NaN, Infinity, -Infinity, 1e-5, -1e-5, 0.00005, 0.0001,
    0.00009999, -0.0001, 0.4, -0.5,
  ].filter((x, i, all) => all.findIndex((y) => Object.is(x, y)) === i);
}

const FORMAT_INPUTS: readonly number[] = [
  0, -0, 0.125, -0.125, 0.005, -0.505, 0.29, 1, -1, NaN, Infinity, -Infinity, 1.5, -2.25, 1.005,
  4.999, -5, 0.004999, -0.001, 0.4, -0.5, -0.005, 0.555, 0.015, -0.004,
];

// undefined wird in JSON zur fehlenden Eigenschaft ("value" fehlt im input).
const PROCESS_VERSION_INPUTS: ReadonlyArray<readonly [string, unknown]> = [
  ["undefined", undefined],
  ["null", null],
  ["1", 1],
  ["2", 2],
  ["2.0", 2.0],
  ["3", 3],
  ["1.5", 1.5],
  ["0", 0],
  ['"2"', "2"],
  ['"1"', "1"],
  ["true", true],
  ["false", false],
];

function hslWith(axis: keyof HslAdjustments, channel: (typeof HSL_CHANNELS)[number], v: number): HslAdjustments {
  const base = defaultHslAdjustments();
  return { ...base, [axis]: { ...base[axis], [channel]: v } };
}

const HSL_INPUTS: ReadonlyArray<readonly [string, HslAdjustments | null]> = [
  ["null", null],
  ["neutral", defaultHslAdjustments()],
  ["saturation.red 0.5", hslWith("saturation", "red", 0.5)],
  ["hue.orange 1e-4", hslWith("hue", "orange", 1e-4)],
  ["hue.orange 1.0001e-4", hslWith("hue", "orange", 1.0001e-4)],
  ["luminance.magenta -0.0002", hslWith("luminance", "magenta", -0.0002)],
  ["luminance.magenta -1e-4", hslWith("luminance", "magenta", -1e-4)],
  ["saturation.aqua NaN", hslWith("saturation", "aqua", NaN)],
  ["hue.blue Infinity", hslWith("hue", "blue", Infinity)],
];

function curve(points: ReadonlyArray<readonly [number, number]>): ToneCurve {
  return { points: points.map(([x, y]) => ({ x, y })) };
}

const CURVE_INPUTS: ReadonlyArray<readonly [string, ToneCurve | null]> = [
  ["null", null],
  ["identitaet", defaultToneCurve()],
  ["drei Punkte auf der Diagonale", curve([[0, 0], [0.5, 0.5], [1, 1]])],
  ["ein Punkt", curve([[0, 0]])],
  ["Versatz 1e-5", curve([[1e-5, -1e-5], [1 - 1e-5, 1 + 1e-5]])],
  ["Versatz 9e-5", curve([[0.00009, 0.00009], [0.99991, 1.00009]])],
  ["Versatz 1e-4", curve([[1e-4, 0], [1, 1]])],
  ["Ende 0.9999", curve([[0, 0], [1, 0.9999]])],
  ["Ende 0.9998", curve([[0, 0], [1, 0.9998]])],
  ["vertauscht", curve([[1, 1], [0, 0]])],
  ["NaN", curve([[NaN, 0], [1, 1]])],
];

export function cases(): Case[] {
  const out: Case[] = [];

  out.push({ fn: "ADJUSTMENTS", name: "Definitionstabelle", input: {}, output: ADJUSTMENTS });
  out.push({
    fn: "DESKTOP_ADJUSTMENTS",
    name: "Desktop-Definitionstabelle",
    input: {},
    output: DESKTOP_ADJUSTMENTS,
  });

  // N5: die Desktop-Regler laufen durch dieselben Faelle.
  for (const def of [...ADJUSTMENTS, ...DESKTOP_ADJUSTMENTS]) {
    for (const value of clampInputs(def.min, def.max)) {
      const input = { key: def.key, value };
      out.push({
        fn: "clampAdjustment",
        name: `clampAdjustment(${def.key}, ${label(value)})`,
        input,
        output: clampAdjustment(def.key, value),
      });
      out.push({
        fn: "isAtDefault",
        name: `isAtDefault(${def.key}, ${label(value)})`,
        input,
        output: isAtDefault(def.key, value),
      });
    }
    for (const value of FORMAT_INPUTS) {
      out.push({
        fn: "formatAdjustmentValue",
        name: `formatAdjustmentValue(${def.key}, ${label(value)})`,
        input: { key: def.key, value },
        output: formatAdjustmentValue(def.key, value),
      });
    }
  }

  for (const [name, value] of PROCESS_VERSION_INPUTS) {
    out.push({
      fn: "normalizeProcessVersion",
      name: `normalizeProcessVersion(${name})`,
      input: { value },
      output: normalizeProcessVersion(value),
    });
    out.push({
      fn: "explicitProcessVersion",
      name: `explicitProcessVersion(${name})`,
      input: { value },
      // undefined als null, sonst fehlte "output" im JSON.
      output: explicitProcessVersion(value) ?? null,
    });
  }

  for (const [name, hsl] of HSL_INPUTS) {
    out.push({ fn: "isHslNeutral", name: `isHslNeutral(${name})`, input: { hsl }, output: isHslNeutral(hsl) });
  }

  for (const [name, c] of CURVE_INPUTS) {
    out.push({
      fn: "isToneCurveIdentity",
      name: `isToneCurveIdentity(${name})`,
      input: { curve: c },
      output: isToneCurveIdentity(c),
    });
  }

  out.push({ fn: "defaultAdjustments", name: "defaultAdjustments()", input: {}, output: defaultAdjustments() });
  out.push({ fn: "defaultToneCurve", name: "defaultToneCurve()", input: {}, output: defaultToneCurve() });
  out.push({
    fn: "defaultHslAdjustments",
    name: "defaultHslAdjustments()",
    input: {},
    output: defaultHslAdjustments(),
  });

  out.push({
    fn: "adjustmentsByGroup",
    name: "adjustmentsByGroup()",
    input: {},
    output: [...adjustmentsByGroup()].map(([group, defs]) => [group, defs.map((d) => d.key)]),
  });

  return out;
}
