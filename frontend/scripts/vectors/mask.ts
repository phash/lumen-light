// Referenzvektoren fuer frontend/src/editor/mask.ts und maskSerializer.ts
// (Ueberlauf-Kappung aus store.ts applyMasks).
// Rust-Gegenstuecke: desktop/crates/lumen-core/src/mask.rs und mask_serializer.rs.
import type { PresetMask } from "../../src/api/client";
import {
  clampFeather,
  clampLocalAdjustment,
  clampRadius,
  clampUv,
  computeLinearMaskFactor,
  computeRadialMaskFactor,
  defaultLinearMask,
  defaultLocalAdjustments,
  defaultRadialMask,
  LOCAL_ADJUSTMENT_LIMITS,
  type LinearMask,
  type LocalAdjustments,
  MAX_LINEAR_MASKS,
  MAX_RADIAL_MASKS,
  type MaskInstance,
  type PointUv,
  type RadialMask,
} from "../../src/editor/mask";
import {
  maskInstanceToWire,
  masksToWire,
  wireToMaskInstance,
  wireToMasks,
} from "../../src/editor/maskSerializer";
import { useEditorStore } from "../../src/editor/store";
import type { Case } from "./encode";

// Bezeichner, der -0 sichtbar macht (String(-0) waere "0").
function label(x: number): string {
  return Object.is(x, -0) ? "-0" : String(x);
}

// 9x9-Raster, Zeilen = v, Spalten = u (Ausgabe zeilenweise).
const GRID: readonly number[] = [-0.2, 0, 0.125, 0.25, 0.5, 0.75, 0.875, 1, 1.2];
const FEATHERS: readonly number[] = [0, 0.0001, 0.05, 0.5, 0.95, 1, 2.5, NaN];

function linear(p1: PointUv, p2: PointUv, feather: number): LinearMask {
  return { type: "linear", p1, p2, feather };
}

function radial(center: PointUv, rx: number, ry: number, feather: number): RadialMask {
  return { type: "radial", center, rx, ry, feather };
}

// Geometrie ohne das innere "type" (Rust-Form, gleich dem Wire-Objekt "mask").
function geometry(m: LinearMask | RadialMask): unknown {
  if (m.type === "linear") return { p1: m.p1, p2: m.p2, feather: m.feather };
  return { center: m.center, rx: m.rx, ry: m.ry, feather: m.feather };
}

const LINEAR_SHAPES: ReadonlyArray<readonly [string, PointUv, PointUv]> = [
  ["senkrecht", { u: 0, v: 0 }, { u: 0, v: 1 }],
  ["standard", { u: 0.5, v: 0 }, { u: 0.5, v: 1 }],
  ["diagonal", { u: 0.2, v: 0.1 }, { u: 0.8, v: 0.9 }],
  ["p1 gleich p2", { u: 0.3, v: 0.3 }, { u: 0.3, v: 0.3 }],
  // len2 = 0.5e-8 (unter der Schwelle) und 2e-8 (knapp darueber)
  ["fast entartet 0.5e-8", { u: 0.5, v: 0.5 }, { u: 0.5 + Math.sqrt(0.5e-8), v: 0.5 }],
  ["fast entartet 2e-8", { u: 0.5, v: 0.5 }, { u: 0.5 + Math.sqrt(2e-8), v: 0.5 }],
];

const RADIAL_SHAPES: ReadonlyArray<readonly [string, PointUv, number, number]> = [
  ["kreis r0.2", { u: 0.5, v: 0.5 }, 0.2, 0.2],
  ["ellipse 0.4x0.1", { u: 0.5, v: 0.5 }, 0.4, 0.1],
  ["rx 0 (Untergrenze 0.001)", { u: 0.5, v: 0.5 }, 0, 0.3],
  ["rx 0.02 (Minimum)", { u: 0.5, v: 0.5 }, 0.02, 0.02],
  ["aussermittig", { u: 0.1, v: 0.9 }, 1, 0.3],
  ["rx NaN", { u: 0.5, v: 0.5 }, NaN, 0.3],
];

function gridFactors(f: (uv: PointUv) => number): number[] {
  const out: number[] = [];
  for (const v of GRID) for (const u of GRID) out.push(f({ u, v }));
  return out;
}

// Laufzeit-Instanz in Rust-Form: ohne inneres mask.type, ids in Reihenfolge
// des Auftretens als "m0", "m1", ... (newMaskId ist zufaellig).
function instancesOut(list: readonly MaskInstance[]): unknown[] {
  const ids = new Map<string, string>();
  return list.map((m) => {
    if (m.mask.type !== m.type) throw new Error("mask.type passt nicht zu type");
    let id = ids.get(m.id);
    if (id === undefined) {
      id = `m${ids.size}`;
      ids.set(m.id, id);
    }
    return { id, type: m.type, mask: geometry(m.mask), localAdj: m.localAdj };
  });
}

function localAdj(exposure: number, contrast: number, saturation: number, temperature: number): LocalAdjustments {
  return { exposure, contrast, saturation, temperature };
}

function wireLinear(u: number, feather: number, exposure: number): PresetMask {
  return {
    type: "linear",
    mask: { p1: { u, v: 0 }, p2: { u, v: 1 }, feather },
    localAdj: localAdj(exposure, 0, 0, 0),
  };
}

function wireRadial(rx: number, feather: number, saturation: number): PresetMask {
  return {
    type: "radial",
    mask: { center: { u: 0.5, v: 0.5 }, rx, ry: 0.2, feather },
    localAdj: localAdj(0, 0, saturation, 0),
  };
}

// Aus maskSerializer.test.ts (Rundreise linear + radial).
const ROUNDTRIP_WIRE: PresetMask[] = [
  {
    type: "linear",
    mask: { p1: { u: 0.2, v: 0 }, p2: { u: 0.8, v: 1 }, feather: 0.3 },
    localAdj: localAdj(1.5, 0.2, -0.1, 0.05),
  },
  {
    type: "radial",
    mask: { center: { u: 0.5, v: 0.5 }, rx: 0.4, ry: 0.2, feather: 0.6 },
    localAdj: localAdj(-0.5, 0, 0.3, 0),
  },
];

const WIRE_LISTS: ReadonlyArray<readonly [string, PresetMask[]]> = [
  ["leer", []],
  ["linear und radial", ROUNDTRIP_WIRE],
  ["nur radial", [wireRadial(0.25, 0, 0), wireRadial(1, 1, -1)]],
  [
    "5 linear + 1 radial",
    [
      wireLinear(0.1, 0.1, 0.1),
      wireLinear(0.2, 0.2, 0.2),
      wireRadial(0.3, 0.5, 0.5),
      wireLinear(0.3, 0.3, 0.3),
      wireLinear(0.4, 0.4, 0.4),
      wireLinear(0.5, 0.5, 0.5),
    ],
  ],
  [
    "4 linear + 5 radial gemischt",
    [
      wireRadial(0.1, 0, 0.1),
      wireLinear(0.1, 0, 1),
      wireRadial(0.2, 0, 0.2),
      wireLinear(0.2, 0, 2),
      wireRadial(0.3, 0, 0.3),
      wireRadial(0.4, 0, 0.4),
      wireLinear(0.3, 0, 3),
      wireRadial(0.5, 0, 0.5),
      wireLinear(0.4, 0, -3),
    ],
  ],
];

export function cases(): Case[] {
  const out: Case[] = [];

  out.push({
    fn: "constants",
    name: "Konstanten und Standardwerte",
    input: {},
    output: {
      MAX_LINEAR_MASKS,
      MAX_RADIAL_MASKS,
      LOCAL_ADJUSTMENT_LIMITS,
      defaultLinearMask: geometry(defaultLinearMask()),
      defaultRadialMask: geometry(defaultRadialMask()),
      defaultLocalAdjustments: defaultLocalAdjustments(),
    },
  });

  for (const [shape, p1, p2] of LINEAR_SHAPES) {
    for (const feather of FEATHERS) {
      const mask = linear(p1, p2, feather);
      out.push({
        fn: "computeLinearMaskFactor",
        name: `linear ${shape}, feather ${label(feather)}`,
        input: { mask: geometry(mask), grid: GRID },
        output: gridFactors((uv) => computeLinearMaskFactor(mask, uv)),
      });
    }
  }
  for (const [shape, center, rx, ry] of RADIAL_SHAPES) {
    for (const feather of FEATHERS) {
      const mask = radial(center, rx, ry, feather);
      out.push({
        fn: "computeRadialMaskFactor",
        name: `radial ${shape}, feather ${label(feather)}`,
        input: { mask: geometry(mask), grid: GRID },
        output: gridFactors((uv) => computeRadialMaskFactor(mask, uv)),
      });
    }
  }

  // Punkte genau auf den Kanten: linear t = 0.5 und 0.5 +- halfFeather,
  // radial dist2 = 1 und 1 +- halfFeather (u-Richtung, Kreis r = 0.5).
  for (const feather of [0, 0.2, 1]) {
    const hf = Math.max(0.001, feather * 0.5);
    const lin = linear({ u: 0, v: 0 }, { u: 0, v: 1 }, feather);
    const linPoints = [0.5, 0.5 - hf, 0.5 + hf, 0.5 - hf / 2, 0.5 + hf / 2].map((v) => ({ u: 0.3, v }));
    out.push({
      fn: "computeLinearMaskFactor",
      name: `linear Kantenpunkte, feather ${feather}`,
      input: { mask: geometry(lin), points: linPoints },
      output: linPoints.map((uv) => computeLinearMaskFactor(lin, uv)),
    });
    const rad = radial({ u: 0.5, v: 0.5 }, 0.5, 0.5, feather);
    const radPoints = [1, 1 - hf, 1 + hf, 1 - hf / 2, 1 + hf / 2].map((d2) => ({
      u: 0.5 + 0.5 * Math.sqrt(Math.max(0, d2)),
      v: 0.5,
    }));
    out.push({
      fn: "computeRadialMaskFactor",
      name: `radial Kantenpunkte, feather ${feather}`,
      input: { mask: geometry(rad), points: radPoints },
      output: radPoints.map((uv) => computeRadialMaskFactor(rad, uv)),
    });
  }

  for (const r of [-1, 0, 0.01, 0.02, 0.3, 1, 99, Infinity, -Infinity, NaN, -0]) {
    out.push({ fn: "clampRadius", name: `clampRadius(${label(r)})`, input: { value: r }, output: clampRadius(r) });
  }
  for (const f of [-1, 0, 0.5, 1, 2, Infinity, -Infinity, NaN, -0]) {
    out.push({ fn: "clampFeather", name: `clampFeather(${label(f)})`, input: { value: f }, output: clampFeather(f) });
  }
  const uvs: PointUv[] = [
    { u: -1, v: 2 },
    { u: 0.5, v: 0.5 },
    { u: 1.0000001, v: -0.0000001 },
    { u: NaN, v: 0.5 },
    { u: Infinity, v: -Infinity },
    { u: -0, v: 1 },
  ];
  for (const uv of uvs) {
    out.push({
      fn: "clampUv",
      name: `clampUv(${label(uv.u)}, ${label(uv.v)})`,
      input: { value: uv },
      output: clampUv(uv),
    });
  }
  for (const key of Object.keys(LOCAL_ADJUSTMENT_LIMITS) as Array<keyof LocalAdjustments>) {
    const [min, max] = LOCAL_ADJUSTMENT_LIMITS[key];
    for (const value of [-99, min, -0, 0, 0.25, max, 99, NaN, Infinity, -Infinity]) {
      out.push({
        fn: "clampLocalAdjustment",
        name: `clampLocalAdjustment(${key}, ${label(value)})`,
        input: { key, value },
        output: clampLocalAdjustment(key, value),
      });
    }
  }

  // Serialisierung: Instanzen bekommen feste ids, Ausgabe ohne id.
  for (const [name, wire] of WIRE_LISTS) {
    const instances = wireToMasks(wire);
    out.push({ fn: "wireToMasks", name, input: { wire }, output: instancesOut(instances) });
    const withIds = instancesOut(instances);
    out.push({ fn: "masksToWire", name, input: { masks: withIds }, output: masksToWire(instances) });
    out.push({
      fn: "masksToWire(wireToMasks)",
      name: `Rundreise ${name}`,
      input: { wire },
      output: masksToWire(wireToMasks(wire)),
    });
    // Kappung beim Laden (store.applyMasks): die ersten 4 je Art, Reihenfolge bleibt.
    useEditorStore.getState().applyMasks(wireToMasks(wire));
    out.push({
      fn: "applyMasks(wireToMasks)",
      name: `Kappung ${name}`,
      input: { wire },
      output: instancesOut(useEditorStore.getState().masks),
    });
  }
  for (const w of ROUNDTRIP_WIRE) {
    const inst = wireToMaskInstance(w);
    out.push({ fn: "wireToMaskInstance", name: w.type, input: { wire: w }, output: instancesOut([inst])[0] });
    out.push({ fn: "maskInstanceToWire", name: w.type, input: { mask: instancesOut([inst])[0] }, output: maskInstanceToWire(inst) });
  }

  return out;
}
