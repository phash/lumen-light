// Gemeinsames Fixture-Format der Referenzvektoren (siehe N1-Plan, "Fixture format").
// Schreibt desktop/crates/lumen-core/tests/fixtures/<module>.json; mit
// LUMEN_VECTORS_CHECK=1 wird nur verglichen und bei Abweichung geworfen.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export type Case = { fn: string; name: string; input: unknown; output: unknown };

// Erst beim Schreiben aufloesen: unter jsdom (Unit-Test) ist import.meta.url
// keine file:-URL.
function fixtureDir(): string {
  return fileURLToPath(new URL("../../../desktop/crates/lumen-core/tests/fixtures/", import.meta.url));
}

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

// Wie JSON.stringify(_, _, 2), aber Arrays nur aus Zahlen/Strings/null/bool
// in einer Zeile: haelt das Fixture-Budget (Builder-Ruling 13) ein, ohne das
// Format fuer den Rust-Leser zu aendern.
function pretty(v: unknown, indent: string): string {
  if (v === null || typeof v !== "object") return JSON.stringify(v);
  const inner = `${indent}  `;
  if (Array.isArray(v)) {
    if (v.length === 0) return "[]";
    if (v.every((x) => x === null || typeof x !== "object")) {
      return `[${v.map((x) => JSON.stringify(x)).join(", ")}]`;
    }
    return `[\n${v.map((x) => inner + pretty(x, inner)).join(",\n")}\n${indent}]`;
  }
  const entries = Object.entries(v as Record<string, unknown>);
  if (entries.length === 0) return "{}";
  const body = entries.map(([k, x]) => `${inner}${JSON.stringify(k)}: ${pretty(x, inner)}`);
  return `{\n${body.join(",\n")}\n${indent}}`;
}

export function encodeFixture(module: string, cases: Case[]): string {
  // Erst ueber JSON.stringify normalisieren (Replacer, undefined weg, toJSON).
  const plain: unknown = JSON.parse(
    JSON.stringify({ generator: "frontend/scripts/vectors", module, cases }, replacer),
  );
  return `${pretty(plain, "")}\n`;
}

// Math.pow/Math.log2 runden je nach Node-Build (libm) im letzten Bit
// verschieden (CachyOS- vs. Ubuntu-Node, gleiche Version). Zahlen gelten
// daher bis auf diese relative Toleranz als gleich; Struktur, Strings und
// Sonderwerte ("NaN", "-0", ...) muessen exakt passen. Die Rust-Tests pruefen
// mit 1e-9, echte Aenderungen liegen weit darueber.
const NUM_REL_TOL = 1e-14;

function numbersClose(a: number, b: number): boolean {
  if (a === b) return true;
  return Math.abs(a - b) <= NUM_REL_TOL * Math.max(Math.abs(a), Math.abs(b));
}

function deepClose(a: unknown, b: unknown): boolean {
  if (typeof a === "number" && typeof b === "number") return numbersClose(a, b);
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    return a.every((x, i) => deepClose(x, b[i]));
  }
  if (a !== null && b !== null && typeof a === "object" && typeof b === "object") {
    const ra = a as Record<string, unknown>;
    const rb = b as Record<string, unknown>;
    const ka = Object.keys(ra);
    const kb = Object.keys(rb);
    if (ka.length !== kb.length || ka.some((k, i) => k !== kb[i])) return false;
    return ka.every((k) => deepClose(ra[k], rb[k]));
  }
  return a === b;
}

export function fixturesEquivalent(a: string, b: string): boolean {
  if (a === b) return true;
  return deepClose(JSON.parse(a), JSON.parse(b));
}

export function writeFixture(module: string, cases: Case[]): void {
  if (cases.length === 0) throw new Error(`Referenzvektoren leer: ${module}`);
  const text = encodeFixture(module, cases);
  const dir = fixtureDir();
  const path = `${dir}${module}.json`;
  const current = existsSync(path) ? readFileSync(path, "utf8") : null;
  const same = current !== null && fixturesEquivalent(current, text);
  if (process.env.LUMEN_VECTORS_CHECK === "1") {
    if (!same) throw new Error(`Referenzvektoren veraltet: ${module}`);
    return;
  }
  // Gleichwertige Datei stehen lassen, sonst kippt jeder Lauf auf einem
  // anderen Rechner das letzte Bit im Commit hin und her.
  if (same) return;
  mkdirSync(dir, { recursive: true });
  writeFileSync(path, text);
}

// Binaere Beilage (z. B. RGBA8-Puffer ueber 64x64, Builder-Ruling 13) neben den
// Fixtures. Nur ganze Bytes, daher exakter Vergleich im Pruefmodus.
export function writeSidecar(file: string, bytes: Uint8Array): void {
  if (bytes.length === 0) throw new Error(`Beilage leer: ${file}`);
  const dir = fixtureDir();
  const path = `${dir}${file}`;
  const current = existsSync(path) ? new Uint8Array(readFileSync(path)) : null;
  const same =
    current !== null && current.length === bytes.length && current.every((b, i) => b === bytes[i]);
  if (process.env.LUMEN_VECTORS_CHECK === "1") {
    if (!same) throw new Error(`Beilage veraltet: ${file}`);
    return;
  }
  if (same) return;
  mkdirSync(dir, { recursive: true });
  writeFileSync(path, bytes);
}
