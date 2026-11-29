// Referenzvektoren fuer frontend/src/editor/histogram.ts und autoAdjust.ts
// sowie die WB-Pipette aus pages/Editor.tsx (onCanvasClickForWb).
// Rust-Gegenstueck: desktop/crates/lumen-core/src/{histogram,auto_adjust}.rs.
//
// Pixelpuffer bis 64x64 stehen als base64 im JSON, die 80x80-Analysebilder als
// Beilagen analysis-<name>.rgba (RGBA8, Zeile fuer Zeile).
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { type Adjustments, clampAdjustment, defaultAdjustments } from "../../src/editor/adjustments";
import { analyzePixels, computeAutoTone, computeAutoWb, type HistogramStats } from "../../src/editor/autoAdjust";
import { computeHistogram, HISTOGRAM_BIN_COUNT } from "../../src/editor/histogram";
import { NEUTRAL_TONE_PARAMS, type Rgb, linearToSrgb, srgbToLinear, toneStage } from "../../src/editor/tonemap";
import { decodePng } from "../../tests/pngFixture";
import type { Case } from "./encode";

// Bewusst 80 statt ANALYSIS_SIZE (200, privat in autoAdjust.ts): sechs
// 200x200-Beilagen waeren ~960 KB und sprengen das Fixture-Budget von 2 MB
// (Plan, Ruling 13a). analyzePixels haengt nicht von der Bildgroesse ab.
const SIDE = 80;

function b64(bytes: Uint8Array): string {
  return Buffer.from(bytes).toString("base64");
}

function rgba(pixels: ReadonlyArray<readonly [number, number, number, number?]>): Uint8Array {
  const out = new Uint8Array(pixels.length * 4);
  pixels.forEach(([r, g, b, a], i) => {
    out[i * 4] = r;
    out[i * 4 + 1] = g;
    out[i * 4 + 2] = b;
    out[i * 4 + 3] = a ?? 255;
  });
  return out;
}

function solid(n: number, v: number): Uint8Array {
  return rgba(Array.from({ length: n }, () => [v, v, v] as const));
}

// Deterministischer Zufall (mulberry32); Rust liest nur die Bytes.
function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const HERE = dirname(fileURLToPath(import.meta.url));
const GRADIENT_PNG = join(HERE, "..", "..", "..", "tests-fixtures", "test-samples", "gradient.png");

// gradient.png (200x100) per naechstem Nachbarn auf 80x80.
function gradient80(): Uint8Array {
  const img = decodePng(GRADIENT_PNG);
  const out = new Uint8Array(SIDE * SIDE * 4);
  for (let y = 0; y < SIDE; y++) {
    for (let x = 0; x < SIDE; x++) {
      const sx = Math.floor((x * img.width) / SIDE);
      const sy = Math.floor((y * img.height) / SIDE);
      const s = (sy * img.width + sx) * 4;
      const d = (y * SIDE + x) * 4;
      for (let c = 0; c < 4; c++) out[d + c] = img.data[s + c] ?? 0;
    }
  }
  return out;
}

// Abwandlungen nur mit exakter Arithmetik (kein pow), damit die Bytes auf
// jedem Node-Build gleich sind.
function mapRgb(src: Uint8Array, f: (v: number, c: number, px: number) => number): Uint8Array {
  const out = new Uint8Array(src);
  for (let i = 0; i < src.length; i += 4) {
    for (let c = 0; c < 3; c++) out[i + c] = f(src[i + c] ?? 0, c, i / 4);
  }
  return out;
}

let sidecarCache: Record<string, Uint8Array> | null = null;

export function sidecars(): Record<string, Uint8Array> {
  if (sidecarCache) return sidecarCache;
  const verlauf = gradient80();
  const rnd = mulberry32(0x1d2a3b4c);
  const rauschen = new Uint8Array(SIDE * SIDE * 4);
  // Alpha ebenfalls zufaellig: beide Funktionen ignorieren es.
  for (let i = 0; i < rauschen.length; i++) rauschen[i] = Math.floor(rnd() * 256);
  // Farbstich warm, oberste 5 Zeilen (6.25 %) ausgebrannt weiss (Trim).
  const blownPx = 5 * SIDE;
  sidecarCache = {
    verlauf,
    dunkel: mapRgb(verlauf, (v) => Math.round(v * 0.3)),
    hell: mapRgb(verlauf, (v) => Math.min(255, v + 80)),
    flau: mapRgb(verlauf, (v) => 80 + Math.round(v * 0.35)),
    farbstich: mapRgb(verlauf, (v, c, px) =>
      px < blownPx ? 255 : c === 0 ? Math.min(255, v + 30) : c === 1 ? Math.round(v * 0.9) : Math.round(v * 0.65),
    ),
    rauschen,
  };
  return sidecarCache;
}

function sidecarName(name: string): string {
  return `analysis-${name}.rgba`;
}

function bins(h: ReturnType<typeof computeHistogram>) {
  return { r: Array.from(h.r), g: Array.from(h.g), b: Array.from(h.b), max: h.max };
}

function histogramError(data: Uint8Array, binCount: number): { error: string; message: string } {
  try {
    computeHistogram(data, binCount);
  } catch (e) {
    const message = (e as Error).message;
    return { error: message.startsWith("binCount") ? "binCount" : "rgba", message };
  }
  throw new Error("computeHistogram haette werfen muessen");
}

// Kleine Puffer fuer analyzePixels (base64 im JSON).
function smallBuffers(): Array<readonly [string, Uint8Array]> {
  const ramp = rgba(Array.from({ length: 256 }, (_, i) => [i, i, i] as const));
  const twoTone = rgba(
    Array.from({ length: 100 }, (_, i): readonly [number, number, number] => (i < 50 ? [0, 0, 0] : [255, 255, 255])),
  );
  // 7 Pixel: alle Quantil-Schwellen gebrochen (7 * 0.005 = 0.035 ...).
  const seven = rgba([
    [10, 20, 30],
    [200, 10, 10],
    [10, 200, 10],
    [10, 10, 200],
    [128, 128, 128],
    [250, 240, 230],
    [0, 0, 0],
  ]);
  // Luminanz genau auf .5-Grenzen: 0.2126*r+0.7152*g+0.0722*b.
  const ties = rgba([
    [1, 0, 0],
    [0, 0, 7],
    [3, 0, 0],
    [0, 1, 1],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
  ]);
  // 200 Pixel: jede Quantil-Schwelle (1, 10, 100, 190, 199) wird genau
  // erreicht, prueft ">=" gegen ">".
  const exact: Array<readonly [number, number, number]> = [];
  for (const [count, v] of [[1, 5], [9, 20], [90, 60], [90, 120], [9, 180], [1, 250]] as const) {
    for (let k = 0; k < count; k++) exact.push([v, v, v]);
  }
  // sum / n / 255 != sum / (n * 255) fuer n = 3, Summe 97/103/109.
  const meanOrder = rgba([
    [97, 103, 109],
    [0, 0, 0],
    [0, 0, 0],
  ]);
  return [
    ["schwellen_genau", rgba(exact)],
    ["mittel_rundung", meanOrder],
    ["leer", new Uint8Array(0)],
    ["drei_bytes", new Uint8Array([1, 2, 3])],
    ["ein_pixel", rgba([[200, 100, 50, 0]])],
    ["zwei_pixel", rgba([[0, 0, 0], [255, 255, 255]])],
    ["zweiton_50_50", twoTone],
    ["grau_128", solid(16, 128)],
    ["schwarz", solid(16, 0)],
    ["weiss", solid(16, 255)],
    ["rampe_256", ramp],
    ["sieben_pixel", seven],
    ["luminanz_grenzen", ties],
  ];
}

// --- Pipette: Orakel-Kopie von pages/Editor.tsx onCanvasClickForWb ---
// Kein eigenes TS-Modul; die Zeilen sind 1:1 uebernommen (Byte / 255, dann
// dieselbe Formel wie computeAutoWb), setAdjustment klemmt ueber
// clampAdjustment. Bei Aenderungen in Editor.tsx hier nachziehen.
function pipetteOracle(px: readonly [number, number, number], cur: Adjustments) {
  const r = px[0] / 255;
  const g = px[1] / 255;
  const b = px[2] / 255;
  const sumRb = Math.max(0.001, r + b);
  const dTempK = (b - r) / sumRb;
  const rEff = r * (1 + dTempK);
  const bEff = b * (1 - dTempK);
  const meanRb = (rEff + bEff) / 2;
  const dTintK = meanRb / Math.max(0.001, g) - 1;
  const dTempSlider = dTempK / 0.4;
  const dTintSlider = dTintK / 0.3;
  return {
    temperature: clampAdjustment("temperature", cur.temperature + dTempSlider),
    tint: clampAdjustment("tint", cur.tint + dTintSlider),
  };
}

function statsWith(p005: number, p500: number, p995: number): HistogramStats {
  // Mittelwerte spielen fuer computeAutoTone keine Rolle.
  return {
    p005,
    p500,
    p995,
    meanR: 0.5,
    meanG: 0.5,
    meanB: 0.5,
    trimmedMeanR: 0.5,
    trimmedMeanG: 0.5,
    trimmedMeanB: 0.5,
  };
}

function wbStats(r: number, g: number, b: number, raw?: readonly [number, number, number]): HistogramStats {
  return {
    p005: 0,
    p500: 0.5,
    p995: 1,
    meanR: raw?.[0] ?? r,
    meanG: raw?.[1] ?? g,
    meanB: raw?.[2] ?? b,
    trimmedMeanR: r,
    trimmedMeanG: g,
    trimmedMeanB: b,
  };
}

function adj(over: Partial<Adjustments>): Adjustments {
  return { ...defaultAdjustments(), ...over };
}

// Nur die Felder, die Auto-Ton/Auto-WB lesen; Rust startet bei new_image().
function currentOf(a: Adjustments): Record<string, number> {
  return {
    exposure: a.exposure,
    contrast: a.contrast,
    whites: a.whites,
    blacks: a.blacks,
    temperature: a.temperature,
    tint: a.tint,
  };
}

function toneRow(t: Partial<Adjustments>): Array<number | null> {
  return [t.exposure ?? null, t.whites ?? null, t.blacks ?? null, t.contrast ?? null];
}

// --- Auto-Ton-Abnahme aus tests/tonemap.test.ts (4 Varianten x 1/2 Klicks) ---
function gradientPixels(): Rgb[] {
  const img = decodePng(GRADIENT_PNG);
  const out: Rgb[] = [];
  for (let i = 0; i < img.data.length; i += 4) {
    out.push([(img.data[i] ?? 0) / 255, (img.data[i + 1] ?? 0) / 255, (img.data[i + 2] ?? 0) / 255]);
  }
  return out;
}

function variants(base: ReadonlyArray<Rgb>): Record<string, Rgb[]> {
  const mapLin = (f: (v: number) => number): Rgb[] =>
    base.map((px) => px.map((v) => Math.min(1, linearToSrgb(f(srgbToLinear(v))))) as unknown as Rgb);
  return {
    original: [...base],
    dunkel: mapLin((v) => v * 0.25),
    hell: mapLin((v) => Math.min(1, v * 1.8)),
    flau: base.map((px) => px.map((v) => 0.3 + v * 0.4) as unknown as Rgb),
  };
}

function acceptanceCases(): Case[] {
  const out: Case[] = [];
  for (const [name, pixels] of Object.entries(variants(gradientPixels()))) {
    for (const pv of [1, 2] as const) {
      for (const clicks of [1, 2]) {
        let a: Adjustments = { ...defaultAdjustments(), processVersion: pv };
        const render = () => {
          const tp = { ...NEUTRAL_TONE_PARAMS, ...a };
          const data = new Uint8Array(pixels.length * 4);
          pixels.forEach((px, i) => {
            const o = toneStage(px, tp, pv);
            data[i * 4] = Math.round(o[0] * 255);
            data[i * 4 + 1] = Math.round(o[1] * 255);
            data[i * 4 + 2] = Math.round(o[2] * 255);
            data[i * 4 + 3] = 255;
          });
          return data;
        };
        const steps = [];
        for (let k = 0; k < clicks; k++) {
          const stats = analyzePixels(render());
          if (!stats) throw new Error("Statistik fehlt");
          const result = computeAutoTone(stats, a);
          steps.push({ stats, current: currentOf(a), output: toneRow(result) });
          a = { ...a, ...result };
        }
        out.push({
          fn: "computeAutoTone",
          name: `abnahme_${name}_pv${pv}_${clicks}x`,
          input: { steps: steps.map(({ stats, current }) => ({ stats, current })) },
          output: steps.map((s) => s.output),
        });
      }
    }
  }
  return out;
}

export function cases(): Case[] {
  const out: Case[] = [];
  const side = sidecars();

  out.push({ fn: "constants", name: "Konstanten", input: {}, output: { HISTOGRAM_BIN_COUNT } });

  // --- computeHistogram ---
  const ramp = rgba(Array.from({ length: 256 }, (_, i) => [i, 255 - i, (i * 7) & 255] as const));
  // Ein Fall fuer alle binCount-Werte (der Puffer steht nur einmal im JSON).
  const binCounts = [1, 2, 3, 4, 5, 7, 13, 64, 100, 128, 255, 256];
  out.push({
    fn: "computeHistogram",
    name: "rampe",
    input: { data: b64(ramp), binCounts },
    output: binCounts.map((n) => bins(computeHistogram(ramp, n))),
  });
  for (const [name, data] of [
    ["leer", new Uint8Array(0)],
    ["schwarz", solid(16, 0)],
    ["weiss", solid(16, 255)],
    ["grau_128", solid(16, 128)],
  ] as const) {
    out.push({
      fn: "computeHistogram",
      name,
      input: { data: b64(data), binCount: HISTOGRAM_BIN_COUNT },
      output: bins(computeHistogram(data)),
    });
  }
  for (const [name, data] of Object.entries(side)) {
    out.push({
      fn: "computeHistogram",
      name: `bild_${name}`,
      input: { sidecar: sidecarName(name), width: SIDE, height: SIDE, binCount: HISTOGRAM_BIN_COUNT },
      output: bins(computeHistogram(data)),
    });
  }
  const seven = new Uint8Array([1, 2, 3, 4, 5, 6, 7]);
  for (const [name, data, binCount] of [
    ["bins_0", solid(2, 0), 0],
    ["bins_257", solid(2, 0), 257],
    ["laenge_7", seven, 64],
    ["laenge_3", new Uint8Array([1, 2, 3]), 64],
    // Reihenfolge der Pruefung: binCount vor Laenge.
    ["bins_0_und_laenge_7", seven, 0],
  ] as const) {
    out.push({
      fn: "computeHistogram",
      name: `fehler_${name}`,
      input: { data: b64(data), binCount },
      output: histogramError(data, binCount),
    });
  }

  // --- analyzePixels ---
  for (const [name, data] of smallBuffers()) {
    out.push({ fn: "analyzePixels", name, input: { data: b64(data) }, output: analyzePixels(data) });
  }
  for (const [name, data] of Object.entries(side)) {
    out.push({
      fn: "analyzePixels",
      name: `bild_${name}`,
      input: { sidecar: sidecarName(name), width: SIDE, height: SIDE },
      output: analyzePixels(data),
    });
  }

  // --- computeAutoTone ---
  const zero = defaultAdjustments();
  // Faelle aus tests/autoAdjust.test.ts.
  for (const [name, stats, current] of [
    ["dunkel", statsWith(0, 0.15, 0.4), zero],
    ["hell", statsWith(0.3, 0.7, 0.95), zero],
    ["flau", statsWith(0.3, 0.5, 0.7), zero],
    ["voller_bereich", statsWith(0.02, 0.45, 0.92), zero],
    ["belichtung_klemmt_bei_5", statsWith(0, 0.05, 0.9), adj({ exposure: 4.5 })],
  ] as const) {
    out.push({
      fn: "computeAutoTone",
      name: `test_${name}`,
      input: { steps: [{ stats, current: currentOf(current) }] },
      output: [toneRow(computeAutoTone(stats, current))],
    });
  }
  // Raster (Inventar): alle Kombinationen bei Standard-Reglern, dazu ein
  // kleineres Raster mit Reglern nahe der Klemmgrenzen.
  const p005s = [0, 0.05, 0.15, 0.1500001, 0.3];
  const p500s = [0, 0.01, 0.02, 0.15, 0.45, 0.7, 1];
  const p995s = [0.4, 0.8499999, 0.85, 0.95, 1];
  const full: Array<[number, number, number]> = [];
  for (const a of p005s) for (const b of p500s) for (const c of p995s) full.push([a, b, c]);
  const small: Array<[number, number, number]> = [];
  for (const a of [0, 0.3]) for (const b of [0.01, 0.7]) for (const c of [0.4, 1]) small.push([a, b, c]);
  for (const [name, current, grid] of [
    ["raster_standard", zero, full],
    ["raster_hoch", adj({ exposure: 4.5, whites: 0.9, blacks: 0.9, contrast: 0.9 }), small],
    ["raster_tief", adj({ exposure: -4.9, whites: -0.9, blacks: -0.9, contrast: -0.9 }), small],
  ] as const) {
    out.push({
      fn: "computeAutoTone",
      name,
      input: { current: currentOf(current), means: 0.5, quantiles: grid },
      output: grid.map(([a, b, c]) => toneRow(computeAutoTone(statsWith(a, b, c), current))),
    });
  }
  // Ende zu Ende: Statistik der Bilder, Standard-Regler.
  for (const [name, data] of [...smallBuffers(), ...Object.entries(side)]) {
    const stats = analyzePixels(data);
    if (!stats) continue;
    out.push({
      fn: "computeAutoTone",
      name: `e2e_${name}`,
      input: { steps: [{ stats, current: currentOf(zero) }] },
      output: [toneRow(computeAutoTone(stats, zero))],
    });
    out.push({
      fn: "computeAutoWb",
      name: `e2e_${name}`,
      input: { stats, current: currentOf(zero) },
      output: computeAutoWb(stats, zero),
    });
  }
  out.push(...acceptanceCases());

  // --- computeAutoWb ---
  for (const [name, stats, current] of [
    ["warm", wbStats(0.6, 0.5, 0.4), zero],
    ["kalt", wbStats(0.4, 0.5, 0.6), zero],
    ["grau", wbStats(0.5, 0.5, 0.5), zero],
    ["getrimmt_neutral", wbStats(0.5, 0.5, 0.5, [0.7, 0.5, 0.5]), zero],
    ["rb_null", wbStats(0, 0.5, 0), zero],
    ["g_null", wbStats(0.5, 0, 0.5), zero],
    ["alles_null", wbStats(0, 0, 0), zero],
  ] as const) {
    out.push({
      fn: "computeAutoWb",
      name: `test_${name}`,
      input: { stats, current: currentOf(current) },
      output: computeAutoWb(stats, current),
    });
  }
  const levels = [0, 0.0005, 0.2, 0.5, 1];
  const colours: Array<[number, number, number]> = [];
  for (const r of levels) for (const g of levels) for (const b of levels) colours.push([r, g, b]);
  out.push({ fn: "computeAutoWbColours", name: "Farben", input: {}, output: colours });
  for (const [name, current] of [
    ["raster_standard", zero],
    ["raster_warm_magenta", adj({ temperature: 0.95, tint: -0.95 })],
    ["raster_kalt_gruen", adj({ temperature: -0.95, tint: 0.95 })],
  ] as const) {
    out.push({
      fn: "computeAutoWb",
      name,
      input: { current: currentOf(current) },
      output: colours.map(([r, g, b]) => {
        const res = computeAutoWb(wbStats(r, g, b), current);
        return [res.temperature, res.tint];
      }),
    });
  }

  // --- Pipette ---
  const pixels: Array<readonly [number, number, number]> = [
    [128, 128, 128],
    [200, 150, 100],
    [100, 150, 200],
    [120, 90, 120],
    [90, 160, 90],
    [0, 0, 0],
    [255, 255, 255],
    [255, 0, 0],
  ];
  for (const [name, current] of [
    ["standard", zero],
    ["vorher_verschoben", adj({ temperature: 0.5, tint: -0.3 })],
    ["am_rand", adj({ temperature: -0.95, tint: 0.95 })],
    ["nan", adj({ temperature: NaN, tint: NaN })],
  ] as const) {
    for (const px of pixels) {
      out.push({
        fn: "wbFromPixel",
        name: `${name}_${px.join("_")}`,
        input: { rgb: px, current: currentOf(current) },
        output: pipetteOracle(px, current),
      });
    }
  }
  return out;
}
