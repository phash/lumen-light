import {
  ADJUSTMENTS,
  defaultAdjustments,
  defaultHslAdjustments,
  type Adjustments,
  type AdjustmentKey,
} from "../src/editor/adjustments";

import type { CropRectWire, LensCorrectionWire, PresetMask } from "../src/api/client";

/** Geometrie und Masken eines Sets in Wire-Form wie `ImageEditState`
 *  (fehlende Felder = Identitaet: kein Zuschnitt, Winkel 0, Linse 0, keine Masken). */
export interface GoldenEdit {
  readonly crop?: CropRectWire;
  /** Begradigung in Radiant. */
  readonly straightenAngle?: number;
  readonly lensCorrection?: LensCorrectionWire;
  readonly masks?: PresetMask[];
}

export interface GoldenSet {
  readonly id: string;
  /** true = Ton-Grundregler fuer den Spike (S2), false = spaetere Meilensteine. */
  readonly spike: boolean;
  readonly adjustments: Adjustments;
  /** N4: Zuschnitt, Winkel, Linse, Masken; ohne `edit` rendert der Harness wie bisher. */
  readonly edit?: GoldenEdit;
}

/** Grenzwert eines Reglers aus ADJUSTMENTS (nie hart codiert). */
function limit(key: AdjustmentKey, which: "min" | "max"): number {
  const def = ADJUSTMENTS.find((a) => a.key === key);
  if (!def) throw new Error(`Unbekanntes Adjustment: ${key}`);
  return def[which];
}

/** Nur diese Fixtures (Dateiname ohne Endung) bekommen alle Sets; Groessenbudget. */
export const fullFixtures: readonly string[] = ["Nikon_D7100", "Nikon_1_S2_portrait"];

/** Set-Ids, die jedes uebrige Fixture bekommt. */
export const reducedSetIds: readonly string[] = ["neutral-pv2", "neutral-pv1", "combo-pv2"];

/** Sets fuer ein Fixture (Stem): alle fuer fullFixtures, sonst die reduzierte Auswahl. */
export function setsForFixture(stem: string): GoldenSet[] {
  const all = goldenSets();
  return fullFixtures.includes(stem) ? all : all.filter((s) => reducedSetIds.includes(s.id));
}

function make(patch: Partial<Adjustments>): Adjustments {
  return { ...defaultAdjustments(), ...patch };
}

const COMBO = {
  exposure: 0.7,
  contrast: 30 / 100,
  highlights: -60 / 100,
  shadows: 40 / 100,
  temperature: 20 / 100,
} as const;

function lens(distortion: number, vignette: number, tcaR = 0, tcaB = 0): LensCorrectionWire {
  return { distortion, vignette, tcaR, tcaB };
}

function linear(
  p1: [number, number],
  p2: [number, number],
  feather: number,
  local: [number, number, number, number],
): PresetMask {
  return {
    type: "linear",
    mask: { p1: { u: p1[0], v: p1[1] }, p2: { u: p2[0], v: p2[1] }, feather },
    localAdj: { exposure: local[0], contrast: local[1], saturation: local[2], temperature: local[3] },
  };
}

function radial(
  center: [number, number],
  rx: number,
  ry: number,
  feather: number,
  local: [number, number, number, number],
): PresetMask {
  return {
    type: "radial",
    mask: { center: { u: center[0], v: center[1] }, rx, ry, feather },
    localAdj: { exposure: local[0], contrast: local[1], saturation: local[2], temperature: local[3] },
  };
}

/** N4-Sets (Spec „Neue Sets"): Geometrie, Linse und Masken. */
function editSets(): GoldenSet[] {
  return [
    {
      id: "crop-rotate",
      spike: false,
      adjustments: make({}),
      edit: { crop: { x0: 0.1, y0: 0.15, x1: 0.85, y1: 0.9 }, straightenAngle: 0.06 },
    },
    {
      id: "lens-distortion-vignette",
      spike: false,
      adjustments: make({}),
      edit: { lensCorrection: lens(-0.7, 0.3) },
    },
    {
      id: "lens-tca",
      spike: false,
      adjustments: make({}),
      edit: { lensCorrection: lens(0.3, 0, 0.6, -0.6) },
    },
    {
      id: "mask-linear",
      spike: false,
      adjustments: make({}),
      edit: { masks: [linear([0.3, 0.2], [0.6, 0.7], 0, [1, 0, 0, -0.3])] },
    },
    {
      id: "mask-radial",
      spike: false,
      adjustments: make({}),
      edit: { masks: [radial([0.4, 0.45], 0.3, 0.2, 0.5, [-1, 0.3, 0.5, 0])] },
    },
    {
      id: "masks-max",
      spike: false,
      adjustments: make({ ...COMBO }),
      edit: {
        masks: [
          linear([0.1, 0.1], [0.4, 0.5], 0.2, [0.8, 0.2, -0.3, 0.2]),
          radial([0.25, 0.3], 0.2, 0.15, 0.3, [-0.8, 0.3, -0.5, 0.1]),
          linear([0.9, 0.2], [0.6, 0.6], 0.4, [-0.6, -0.2, 0.4, -0.3]),
          radial([0.75, 0.35], 0.15, 0.25, 0.5, [0.5, -0.3, 0.6, -0.2]),
          // lokale Werte 0: traegt nichts bei (Rust packt sie nicht)
          linear([0.5, 0.9], [0.5, 0.6], 0.8, [0, 0, 0, 0]),
          radial([0.3, 0.75], 0.3, 0.2, 0.7, [1.2, 0.1, -0.2, 0.4]),
          // entartet p1 = p2: Faktor 0
          linear([0.3, 0.7], [0.3, 0.7], 0.6, [1.5, 0.5, 0.5, 0.5]),
          radial([0.7, 0.7], 0.25, 0.25, 0.8, [-1.5, 0.4, 0.3, -0.5]),
        ],
      },
    },
    {
      id: "geo-combo-pv1",
      spike: false,
      adjustments: make({ ...COMBO, processVersion: 1 }),
      edit: {
        crop: { x0: 0.05, y0: 0.1, x1: 0.9, y1: 0.95 },
        straightenAngle: -0.04,
        lensCorrection: lens(-0.3, -0.4),
        masks: [
          linear([0.2, 0.1], [0.5, 0.6], 0.5, [0.6, 0.2, 0.1, -0.2]),
          radial([0.6, 0.5], 0.25, 0.3, 0.6, [-0.5, 0.2, -0.3, 0.2]),
        ],
      },
    },
  ];
}

export function goldenSets(): GoldenSet[] {
  const hsl = defaultHslAdjustments();
  const hslMix: Adjustments["hsl"] = {
    hue: { ...hsl.hue, red: 50 / 100 },
    saturation: { ...hsl.saturation, blue: -80 / 100 },
    luminance: { ...hsl.luminance, green: 40 / 100 },
  };
  return [
    { id: "neutral-pv2", spike: true, adjustments: make({}) },
    { id: "neutral-pv1", spike: true, adjustments: make({ processVersion: 1 }) },
    { id: "exposure-p2", spike: true, adjustments: make({ exposure: 2 }) },
    { id: "exposure-m2", spike: true, adjustments: make({ exposure: -2 }) },
    { id: "contrast-p100", spike: true, adjustments: make({ contrast: limit("contrast", "max") }) },
    { id: "contrast-m100", spike: true, adjustments: make({ contrast: limit("contrast", "min") }) },
    { id: "highlights-m100", spike: true, adjustments: make({ highlights: limit("highlights", "min") }) },
    { id: "shadows-p100", spike: true, adjustments: make({ shadows: limit("shadows", "max") }) },
    { id: "whites-p100", spike: true, adjustments: make({ whites: limit("whites", "max") }) },
    { id: "blacks-m100", spike: true, adjustments: make({ blacks: limit("blacks", "min") }) },
    { id: "temperature-p100", spike: true, adjustments: make({ temperature: limit("temperature", "max") }) },
    { id: "temperature-m100", spike: true, adjustments: make({ temperature: limit("temperature", "min") }) },
    { id: "tint-p100", spike: true, adjustments: make({ tint: limit("tint", "max") }) },
    { id: "combo-pv2", spike: true, adjustments: make({ ...COMBO }) },
    { id: "combo-pv1", spike: true, adjustments: make({ ...COMBO, processVersion: 1 }) },
    { id: "vibrance-p100", spike: false, adjustments: make({ vibrance: limit("vibrance", "max") }) },
    { id: "saturation-m100", spike: false, adjustments: make({ saturation: limit("saturation", "min") }) },
    { id: "sharpness-max", spike: false, adjustments: make({ sharpness: limit("sharpness", "max") }) },
    { id: "noise-max", spike: false, adjustments: make({ noiseReduction: limit("noiseReduction", "max") }) },
    { id: "local-contrast-max", spike: false, adjustments: make({ localContrast: limit("localContrast", "max") }) },
    {
      id: "highlight-recovery-max",
      spike: false,
      adjustments: make({ highlightRecovery: limit("highlightRecovery", "max") }),
    },
    { id: "hsl-mix", spike: false, adjustments: make({ hsl: hslMix }) },
    {
      id: "curve-s",
      spike: false,
      adjustments: make({
        toneCurve: {
          points: [
            { x: 0, y: 0 },
            { x: 0.25, y: 0.18 },
            { x: 0.75, y: 0.85 },
            { x: 1, y: 1 },
          ],
        },
      }),
    },
    ...editSets(),
  ];
}
