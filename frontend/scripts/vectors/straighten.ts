// Referenzvektoren fuer frontend/src/editor/autoStraighten.ts.
// Rust-Gegenstueck: desktop/crates/lumen-core/src/auto_straighten.rs.
//
// analyzeStraightenAngle braucht genau 256x256 RGBA8. Rohe Beilagen waeren
// 256 KB pro Bild und sprengen das Fixture-Budget, daher verlustfreie PNGs
// straighten-<name>.png (Ruling 13b).
import { ANALYSIS_SIZE, analyzeStraightenAngle, BIN_COUNT, BIN_DEG, MAX_TILT_DEG } from "../../src/editor/autoStraighten";
import { type Case, encodePng } from "./encode";

const N = ANALYSIS_SIZE;

// tan(deg * PI / 180) als feste Literale: Math.tan haengt je nach Node-Build an
// der libm (siehe Ruling zu Task 7), die Beilagen-Bytes sollen ueberall gleich
// sein. Werte aus Node 26.13.1, Math.tan(d * Math.PI / 180).
const SLOPE: Record<string, number> = {
  "-8": -0.14054083470239145,
  "-6": -0.10510423526567646,
  "-4.5": -0.07870170682461844,
  "-3": -0.0524077792830412,
  "-2": -0.03492076949174773,
  "-1.5": -0.026185921569186928,
  "0": 0,
  "0.25": 0.004363350820701567,
  "0.5": 0.00872686779075879,
  "2": 0.03492076949174773,
  "3": 0.0524077792830412,
  "3.5": 0.061162620150484306,
  "5": 0.08748866352592401,
  "9.9": 0.1745279388943651,
  "30": 0.5773502691896257,
};

function slope(deg: string): number {
  const s = SLOPE[deg];
  if (s === undefined) throw new Error(`Steigung fehlt: ${deg}`);
  return s;
}

type Rgb = readonly [number, number, number];

// Bild aus einer Funktion (x, y) -> [r, g, b]; Alpha konstant.
function image(f: (x: number, y: number) => Rgb, alpha = 255): Uint8Array {
  const buf = new Uint8Array(N * N * 4);
  for (let y = 0; y < N; y++) {
    for (let x = 0; x < N; x++) {
      const [r, g, b] = f(x, y);
      const i = (y * N + x) * 4;
      buf[i] = r;
      buf[i + 1] = g;
      buf[i + 2] = b;
      buf[i + 3] = alpha;
    }
  }
  return buf;
}

// Kantenanteil wie drawTiltedEdge in tests/autoStraighten.test.ts:
// 2-Pixel-Uebergang um yEdge = yc + s * (x - N/2); 0 = oben, 1 = unten.
function edgeAlpha(s: number, yc: number, x: number, y: number): number {
  const d = y - (yc + s * (x - N / 2));
  if (d <= -1) return 0;
  if (d >= 1) return 1;
  return (d + 1) / 2;
}

function gray(v: number): Rgb {
  return [v, v, v];
}

// Hell (200) oben, schwarz unten, wie im Vitest-Helfer.
function horizon(deg: string, alpha = 255): Uint8Array {
  const s = slope(deg);
  return image((x, y) => gray(Math.round(200 * (1 - edgeAlpha(s, N / 2, x, y)))), alpha);
}

function mix(top: Rgb, bottom: Rgb, a: number): Rgb {
  const ch = (t: number, b: number) => Math.round(t * (1 - a) + b * a);
  return [ch(top[0], bottom[0]), ch(top[1], bottom[1]), ch(top[2], bottom[2])];
}

// Dunkles Rechteck w x h auf Grau 200 (achsparallele Kanten, Tilt 0).
function block(w: number, h: number): Uint8Array {
  return image((x, y) => gray(x >= 100 && x < 100 + w && y >= 100 && y < 100 + h ? 0 : 200));
}

// Faecher: 8 Baender a 32 Zeilen, je eine Kante mit eigenem Tilt; Polaritaet
// wechselt, damit die Bandgrenzen keine Kanten bilden. Die Kanten-Samples
// streuen breit, so liegt die Confidence unter 1 (sonst immer geklemmt).
const FAN_TILTS = ["-6", "-4.5", "-3", "-1.5", "0.5", "2", "3.5", "5"];

function fan(contrast: (band: number) => number): Uint8Array {
  return image((x, y) => {
    const k = Math.floor(y / 32);
    let a = edgeAlpha(slope(FAN_TILTS[k] ?? "0"), 32 * k + 16, x, y);
    if (k % 2 === 1) a = 1 - a;
    const lo = 200 - contrast(k);
    return gray(Math.round(200 * (1 - a) + lo * a));
  });
}

let sidecarCache: Record<string, Uint8Array> | null = null;

// Pixel je Beilage (ohne Endung), vor dem PNG-Kodieren.
function images(): Record<string, Uint8Array> {
  const s3 = slope("3");
  const plus3At = (x: number, y: number, yc: number) => gray(Math.round(200 * (1 - edgeAlpha(s3, yc, x, y))));
  return {
    horizont_minus8: horizon("-8"),
    // Farbig: prueft die Luminanzgewichte.
    horizont_minus2_farbig: image((x, y) => mix([110, 160, 220], [70, 100, 40], edgeAlpha(slope("-2"), N / 2, x, y))),
    horizont_0: horizon("0"),
    // Alpha wird ignoriert.
    horizont_plus0_25: horizon("0.25", 128),
    horizont_plus3: horizon("3"),
    horizont_plus9_9: horizon("9.9"),
    ohne_kanten: image(() => gray(200)),
    // Zwei gleich starke Horizonte +3 und -3 Grad: obere Haelfte gespiegelt.
    // Exakter Gleichstand entsteht nicht (f32-Summen in anderer Reihenfolge),
    // der Sieger haengt an der Rundung und prueft so die Bit-Treue.
    zwei_horizonte: image((x, y) => (y < N / 2 ? plus3At(x, y, 64) : plus3At(x, N - 1 - y, 64))),
    // Dach: links +3, rechts gespiegelt -3.
    dach: image((x, y) => (x < N / 2 ? plus3At(x, y, N / 2) : plus3At(N - 1 - x, y, N / 2))),
    // Senkrechte Kante um 2 Grad gekippt (Faltung bei +-90 Grad).
    vertikal_plus2: image((x, y) => gray(Math.round(200 * (1 - edgeAlpha(slope("2"), N / 2, y, x))))),
    // Ausserhalb +-10 Grad: wird ignoriert.
    steil_30: horizon("30"),
    faecher_kontrast_30: fan(() => 30),
    faecher_kontrast_110: fan(() => 110),
    faecher_band5_staerker: fan((k) => (k === 5 ? 140 : 110)),
    // Schwelle 200 Kanten-Samples: 26x27 liegt darunter, 27x27 genau darauf.
    block_26x27: block(26, 27),
    block_27x27: block(27, 27),
  };
}

export function sidecars(): Record<string, Uint8Array> {
  if (sidecarCache) return sidecarCache;
  sidecarCache = Object.fromEntries(
    Object.entries(images()).map(([name, data]) => [`${name}.png`, encodePng({ width: N, height: N, data })]),
  );
  return sidecarCache;
}

function result(data: Uint8Array) {
  const r = analyzeStraightenAngle(data);
  return r === null ? null : { angleRad: r.angleRad, confidence: r.confidence, edgePixels: r.edgePixels };
}

export function cases(): Case[] {
  sidecars();
  const out: Case[] = [];
  out.push({
    fn: "constants",
    name: "Konstanten",
    input: {},
    output: { ANALYSIS_SIZE, MAX_TILT_DEG, BIN_DEG, BIN_COUNT },
  });

  for (const [name, data] of Object.entries(images())) {
    out.push({
      fn: "analyzeStraightenAngle",
      name,
      input: { sidecar: `straighten-${name}.png`, width: N, height: N },
      output: result(data),
    });
  }

  // Pufferlaengen: ein Byte zu kurz -> null; laenger -> nur die ersten 256x256 Pixel.
  const base = images().horizont_plus3;
  if (!base) throw new Error("horizont_plus3 fehlt");
  out.push({
    fn: "analyzeStraightenAngle",
    name: "ein_byte_zu_kurz",
    input: { sidecar: "straighten-horizont_plus3.png", width: N, height: N, truncate: 1 },
    output: result(base.subarray(0, base.length - 1)),
  });
  const padded = new Uint8Array(base.length + 4096).fill(77);
  padded.set(base);
  out.push({
    fn: "analyzeStraightenAngle",
    name: "laenger_als_noetig",
    input: { sidecar: "straighten-horizont_plus3.png", width: N, height: N, pad: 4096, padByte: 77 },
    output: result(padded),
  });
  out.push({ fn: "analyzeStraightenAngle", name: "leer", input: { data: "" }, output: result(new Uint8Array(0)) });
  return out;
}
