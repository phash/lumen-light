// Gemeinsames Fixture-Format der Referenzvektoren (siehe N1-Plan, "Fixture format").
// Schreibt desktop/crates/lumen-core/tests/fixtures/<module>.json; mit
// LUMEN_VECTORS_CHECK=1 wird nur verglichen und bei Abweichung geworfen.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export type Case = { fn: string; name: string; input: unknown; output: unknown };

const FIXTURE_DIR = fileURLToPath(
  new URL("../../../desktop/crates/lumen-core/tests/fixtures/", import.meta.url),
);

// JSON kennt weder NaN/Infinity noch -0: diese Werte werden zu Strings.
export function encodeNum(x: number): number | string {
  if (Number.isNaN(x)) return "NaN";
  if (x === Infinity) return "Infinity";
  if (x === -Infinity) return "-Infinity";
  if (Object.is(x, -0)) return "-0";
  return x;
}

// JSON.stringify ruft den Replacer auch fuer die Elemente des zurueckgegebenen
// Arrays auf, Typed Arrays werden also elementweise kodiert.
function replacer(_key: string, value: unknown): unknown {
  if (typeof value === "number") return encodeNum(value);
  if (ArrayBuffer.isView(value) && !(value instanceof DataView)) {
    return Array.from(value as unknown as ArrayLike<number>);
  }
  return value;
}

export function encodeFixture(module: string, cases: Case[]): string {
  return `${JSON.stringify({ generator: "frontend/scripts/vectors", module, cases }, replacer, 2)}\n`;
}

export function writeFixture(module: string, cases: Case[]): void {
  if (cases.length === 0) throw new Error(`Referenzvektoren leer: ${module}`);
  const text = encodeFixture(module, cases);
  const path = `${FIXTURE_DIR}${module}.json`;
  if (process.env.LUMEN_VECTORS_CHECK === "1") {
    const current = existsSync(path) ? readFileSync(path, "utf8") : null;
    if (current !== text) throw new Error(`Referenzvektoren veraltet: ${module}`);
    return;
  }
  mkdirSync(FIXTURE_DIR, { recursive: true });
  writeFileSync(path, text);
}
