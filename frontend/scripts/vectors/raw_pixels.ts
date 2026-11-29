// Referenzvektoren fuer frontend/src/editor/rawPixels.ts (boxDownscaleRgb16).
// Rust-Gegenstueck: desktop/crates/lumen-raw/src/downscale.rs, gelesen in
// desktop/crates/lumen-raw/tests/downscale.rs (bitgleich, kein Toleranzband).
//
// Kleine verrauschte Bilder: Bruchteil-Gewichte auf beiden Achsen, 1xN, Nx1,
// Ziel 1x1 und Zeilen, die zu zwei Zielzeilen gehoeren (Zeilen-Cache).
import { boxDownscaleRgb16, type Rgb16Image } from "../../src/editor/rawPixels";
import type { Case } from "./encode";

// mulberry32: deterministisches Rauschen ohne Math.random.
function noise(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function image(width: number, height: number, seed: number, lo = 0, hi = 65535): Rgb16Image {
  const rnd = noise(seed);
  const data = new Uint16Array(width * height * 3);
  for (let i = 0; i < data.length; i++) data[i] = lo + Math.floor(rnd() * (hi - lo + 1));
  return { kind: "rgb16", data, width, height };
}

// Zielgroesse wie frontend/golden/harness.ts:targetSize (Rust: box_downscale nimmt
// die lange Kante und rundet genauso).
function harnessTarget(width: number, height: number, long: number): [number, number] {
  const l = Math.max(width, height);
  if (l <= long) return [width, height];
  const s = long / l;
  return [Math.max(1, Math.round(width * s)), Math.max(1, Math.round(height * s))];
}

const CASES: ReadonlyArray<{ name: string; w: number; h: number; tw: number; th: number; lo?: number; hi?: number }> = [
  { name: "7x5 auf 3x2, Bruchteile beide Achsen", w: 7, h: 5, tw: 3, th: 2 },
  { name: "1x9 auf 1x4", w: 1, h: 9, tw: 1, th: 4 },
  { name: "9x1 auf 4x1", w: 9, h: 1, tw: 4, th: 1 },
  { name: "6x4 auf 1x1", w: 6, h: 4, tw: 1, th: 1 },
  { name: "5x7 auf 2x3, Randzeilen geteilt", w: 5, h: 7, tw: 2, th: 3 },
  { name: "13x11 auf 5x4", w: 13, h: 11, tw: 5, th: 4 },
  { name: "64x48 auf 13x10", w: 64, h: 48, tw: 13, th: 10 },
  { name: "7x7 auf 3x3 nahe Weiss", w: 7, h: 7, tw: 3, th: 3, lo: 65000 },
];

export function cases(): Case[] {
  return CASES.map((c, i) => {
    const maxLongEdge = Math.max(c.tw, c.th);
    const [tw, th] = harnessTarget(c.w, c.h, maxLongEdge);
    if (tw !== c.tw || th !== c.th) throw new Error(`Zielgroesse ${c.name}: ${tw}x${th}`);
    const src = image(c.w, c.h, 0x1000 + i, c.lo, c.hi);
    const out = boxDownscaleRgb16(src, c.tw, c.th);
    return {
      fn: "boxDownscaleRgb16",
      name: c.name,
      input: { width: c.w, height: c.h, data: src.data, targetWidth: c.tw, targetHeight: c.th, maxLongEdge },
      output: { width: out.width, height: out.height, data: out.data },
    };
  });
}
