// Referenzvektoren fuer die JS-Zahlensemantik (Math.max/min, Math.round,
// toFixed, String). Rust-Gegenstueck: desktop/crates/lumen-core/src/js.rs.
import type { Case } from "./encode";

// Bezeichner, der -0 sichtbar macht (String(-0) waere "0").
function label(x: number): string {
  return Object.is(x, -0) ? "-0" : String(x);
}

const PAIRS: ReadonlyArray<readonly [number, number]> = [
  [NaN, 1],
  [1, NaN],
  [NaN, NaN],
  [Infinity, NaN],
  [0, -0],
  [-0, 0],
  [-0, -0],
  [0, 0],
  [Infinity, -Infinity],
  [-Infinity, 1],
  [1, 2],
  [-3, -2.5],
  [0.1, 0.30000000000000004],
];

const ROUND: readonly number[] = [
  -50.5, -0.5, -0.5000000000000001, -0.4, -0, 0, 0.4, 0.49999999999999994, 0.5, 1.5, 2.5, -2.5,
  -1.5, 28.999999999999996, 1e21, -1e21, 4503599627370495.5, 2 ** 53 + 2, NaN, Infinity,
  -Infinity,
];

const TO_FIXED_2: readonly number[] = [
  0.125, -0.125, 1.005, -0, 0, -0.001, 0.001, 0.005, 0.015, 1e21, -1e21, 1e20, 999.995, -2.5,
  123.456, 0.30000000000000004, 5e-324, NaN, Infinity, -Infinity,
];

// Weitere Stellenzahlen: Rundungs-Tie bei 0 Stellen, lange Expansion bei 20.
const TO_FIXED_OTHER: ReadonlyArray<readonly [number, number]> = [
  [0.5, 0],
  [1.5, 0],
  [2.5, 0],
  [-0.5, 0],
  [1.45, 1],
  [0.1, 20],
  [123.456, 5],
  [1e-10, 3],
];

const STRINGS: readonly number[] = [
  -0, 0, 0.1 + 0.2, 1e21, 1e-7, 123456789012345680000, 1e-6, 0.000001234, 1.5, -1.5e-10, 100,
  5e-324, 1.7976931348623157e308, 1e300, -1e21, 12345.678, NaN, Infinity, -Infinity,
];

export function cases(): Case[] {
  const out: Case[] = [];
  for (const [a, b] of PAIRS) {
    out.push({ fn: "Math.max", name: `max(${label(a)}, ${label(b)})`, input: { a, b }, output: Math.max(a, b) });
    out.push({ fn: "Math.min", name: `min(${label(a)}, ${label(b)})`, input: { a, b }, output: Math.min(a, b) });
  }
  for (const x of ROUND) {
    out.push({ fn: "Math.round", name: `round(${label(x)})`, input: { x }, output: Math.round(x) });
  }
  for (const x of TO_FIXED_2) {
    out.push({ fn: "toFixed", name: `${label(x)}.toFixed(2)`, input: { x, digits: 2 }, output: x.toFixed(2) });
  }
  for (const [x, digits] of TO_FIXED_OTHER) {
    out.push({
      fn: "toFixed",
      name: `${label(x)}.toFixed(${digits})`,
      input: { x, digits },
      output: x.toFixed(digits),
    });
  }
  for (const x of STRINGS) {
    out.push({ fn: "String", name: `String(${label(x)})`, input: { x }, output: String(x) });
  }
  return out;
}
