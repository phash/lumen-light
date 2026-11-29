// Gemeinsames Fixture-Format der Referenzvektoren (siehe N1-Plan, "Fixture format").
// Schreibt desktop/crates/lumen-core/tests/fixtures/<module>.json; mit
// LUMEN_VECTORS_CHECK=1 wird nur verglichen und bei Abweichung geworfen.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync, inflateSync } from "node:zlib";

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

// Ein Fall pro Zeile, kompakt (Fixture-Budget, Ruling 13): Diffs bleiben pro
// Fall lesbar, die Einrueckung frisst kein Budget. Das Format fuer den
// Rust-Leser aendert sich nicht.
function layout(plain: { generator: unknown; module: unknown; cases: unknown[] }): string {
  const rows = plain.cases.map((c) => `    ${JSON.stringify(c)}`).join(",\n");
  return `{\n  "generator": ${JSON.stringify(plain.generator)},\n  "module": ${JSON.stringify(plain.module)},\n  "cases": [\n${rows}\n  ]\n}\n`;
}

type Plain = { generator: unknown; module: unknown; cases: unknown[] };

export function encodeFixture(module: string, cases: Case[]): string {
  // Erst ueber JSON.stringify normalisieren (Replacer, undefined weg, toJSON).
  const plain = JSON.parse(
    JSON.stringify({ generator: "frontend/scripts/vectors", module, cases }, replacer),
  ) as Plain;
  return layout(plain);
}

// Bestehende Datei ins aktuelle Layout bringen, ohne ihre Zahlen anzufassen
// (sonst kippt das letzte Bit je nach Node-Build, siehe NUM_REL_TOL).
export function relayoutFixture(text: string): string {
  return layout(JSON.parse(text) as Plain);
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
  // Gleichwertige Datei behaelt ihre Zahlen, sonst kippt jeder Lauf auf einem
  // anderen Rechner das letzte Bit im Commit hin und her; nur das Layout wird
  // nachgezogen.
  const next = same && current !== null ? relayoutFixture(current) : text;
  if (next === current) return;
  mkdirSync(dir, { recursive: true });
  writeFileSync(path, next);
}

// Binaere Beilage (z. B. RGBA8-Puffer ueber 64x64, Builder-Ruling 13) neben den
// Fixtures. Nur ganze Bytes, daher exakter Vergleich im Pruefmodus.
function bytesEqual(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

// `equal` vergleicht die bestehende Datei mit der neuen (Default: Byte fuer Byte).
export function writeSidecar(
  file: string,
  bytes: Uint8Array,
  equal: (current: Uint8Array, next: Uint8Array) => boolean = bytesEqual,
): void {
  if (bytes.length === 0) throw new Error(`Beilage leer: ${file}`);
  const dir = fixtureDir();
  const path = `${dir}${file}`;
  const current = existsSync(path) ? new Uint8Array(readFileSync(path)) : null;
  const same = current !== null && equal(current, bytes);
  if (process.env.LUMEN_VECTORS_CHECK === "1") {
    if (!same) throw new Error(`Beilage veraltet: ${file}`);
    return;
  }
  if (same) return;
  mkdirSync(dir, { recursive: true });
  writeFileSync(path, bytes);
}

// --- PNG-Beilagen (Ruling 13b) ---
// Verlustfreies RGBA8-PNG, nur Filter 0, ein IDAT. Gross genug fuer 256x256,
// klein genug fuer das Fixture-Budget (synthetische Bilder komprimieren gut).

export type RgbaImage = { width: number; height: number; data: Uint8Array };

const PNG_SIGNATURE = Uint8Array.of(0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a);

function pngChunk(type: string, body: Uint8Array): Uint8Array {
  const out = new Uint8Array(12 + body.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, body.length);
  for (let i = 0; i < 4; i++) out[4 + i] = type.charCodeAt(i);
  out.set(body, 8);
  view.setUint32(8 + body.length, crc32(out.subarray(4, 8 + body.length)));
  return out;
}

export function encodePng(img: RgbaImage): Uint8Array {
  const { width, height, data } = img;
  if (data.length !== width * height * 4) throw new Error("PNG: Puffer passt nicht zur Groesse");
  const ihdr = new Uint8Array(13);
  const hv = new DataView(ihdr.buffer);
  hv.setUint32(0, width);
  hv.setUint32(4, height);
  ihdr.set([8, 6, 0, 0, 0], 8); // 8 bit, RGBA, deflate, Filter-Methode 0, ohne Interlace
  const stride = width * 4;
  const raw = new Uint8Array((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (stride + 1)] = 0; // Filter 0 (None)
    raw.set(data.subarray(y * stride, (y + 1) * stride), y * (stride + 1) + 1);
  }
  const idat = new Uint8Array(deflateSync(raw, { level: 9 }));
  const parts = [PNG_SIGNATURE, pngChunk("IHDR", ihdr), pngChunk("IDAT", idat), pngChunk("IEND", new Uint8Array(0))];
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let off = 0;
  for (const p of parts) {
    out.set(p, off);
    off += p.length;
  }
  return out;
}

// Gegenstueck nur fuer PNGs aus encodePng (RGBA8, Filter 0).
export function decodeOwnPng(bytes: Uint8Array): RgbaImage {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (!bytesEqual(bytes.subarray(0, 8), PNG_SIGNATURE)) throw new Error("PNG: Signatur fehlt");
  let off = 8;
  let width = 0;
  let height = 0;
  const idat: Uint8Array[] = [];
  while (off + 8 <= bytes.length) {
    const len = view.getUint32(off);
    const type = String.fromCharCode(...bytes.subarray(off + 4, off + 8));
    const body = bytes.subarray(off + 8, off + 8 + len);
    if (type === "IHDR") {
      width = view.getUint32(off + 8);
      height = view.getUint32(off + 12);
      if (!bytesEqual(body.subarray(8, 13), Uint8Array.of(8, 6, 0, 0, 0))) throw new Error("PNG: Format nicht RGBA8");
    } else if (type === "IDAT") {
      idat.push(body);
    } else if (type === "IEND") {
      break;
    }
    off += 12 + len;
  }
  const all = new Uint8Array(idat.reduce((n, p) => n + p.length, 0));
  let o = 0;
  for (const p of idat) {
    all.set(p, o);
    o += p.length;
  }
  const raw = new Uint8Array(inflateSync(all));
  const stride = width * 4;
  if (raw.length !== (stride + 1) * height) throw new Error("PNG: Datenlaenge falsch");
  const data = new Uint8Array(stride * height);
  for (let y = 0; y < height; y++) {
    if (raw[y * (stride + 1)] !== 0) throw new Error("PNG: nur Filter 0 erwartet");
    data.set(raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1)), y * stride);
  }
  return { width, height, data };
}

// zlib-Builds (Node-eigen, System-zlib, zlib-ng) komprimieren verschieden: PNGs
// gelten als gleich, wenn Groesse und Pixel gleich sind.
export function pngPixelsEqual(a: Uint8Array, b: Uint8Array): boolean {
  try {
    const x = decodeOwnPng(a);
    const y = decodeOwnPng(b);
    return x.width === y.width && x.height === y.height && bytesEqual(x.data, y.data);
  } catch {
    return false;
  }
}
