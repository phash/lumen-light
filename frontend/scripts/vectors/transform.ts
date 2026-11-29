// Referenzvektoren fuer frontend/src/editor/transform.ts und overlayKeys.ts (nudgeDelta).
// Rust-Gegenstuecke: desktop/crates/lumen-core/src/transform.rs und overlay_keys.rs.
import { NUDGE_STEP, NUDGE_STEP_LARGE, nudgeDelta } from "../../src/editor/overlayKeys";
import {
  applyUv,
  type AspectRatio,
  aspectValue,
  clampCropRect,
  type CropHandle,
  type CropRect,
  cropOutputSize,
  defaultCropRect,
  invertUvTransform,
  isIdentityCrop,
  updateCropOnDrag,
  uvTransformMatrix,
} from "../../src/editor/transform";
import type { Case } from "./encode";

// Bezeichner, der -0 sichtbar macht (String(-0) waere "0").
function label(x: number): string {
  return Object.is(x, -0) ? "-0" : String(x);
}

function rect(x0: number, y0: number, x1: number, y1: number): CropRect {
  return { x0, y0, x1, y1 };
}

function rectLabel(r: CropRect): string {
  return `${label(r.x0)}/${label(r.y0)}/${label(r.x1)}/${label(r.y1)}`;
}

const DEG10 = (10 * Math.PI) / 180;

// Auswertpunkte fuer applyUv (Ecken, Mitte, innen, ausserhalb).
const POINTS: ReadonlyArray<readonly [number, number]> = [
  [0, 0],
  [1, 0],
  [0, 1],
  [1, 1],
  [0.5, 0.5],
  [0.3, 0.7],
  [0.2, 0.9],
  [-0.1, 1.1],
];

const MATRIX_CROPS: readonly CropRect[] = [
  rect(0, 0, 1, 1),
  rect(0.25, 0.25, 0.75, 0.75),
  rect(0.2, 0.3, 0.8, 0.7),
  rect(0.1, 0.2, 0.7, 0.9),
  // entartet: x0 == x1 -> Determinante 0 -> invertUvTransform gibt die Identitaet
  rect(0.4, 0.1, 0.4, 0.9),
];

const HANDLES: readonly CropHandle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
const RATIOS: readonly AspectRatio[] = ["free", "1:1", "3:2", "4:3", "16:9"];

export function cases(): Case[] {
  const out: Case[] = [];

  out.push({
    fn: "constants",
    name: "Konstanten und Standardwerte",
    input: {},
    output: { NUDGE_STEP, NUDGE_STEP_LARGE, defaultCropRect: defaultCropRect() },
  });

  // ----- clampCropRect -----
  const clampInputs: ReadonlyArray<readonly [CropRect, number | undefined]> = [
    [rect(0, 0, 1, 1), undefined],
    [rect(-0.5, -0.5, 0.5, 0.5), undefined],
    [rect(0.5, 0.5, 1.5, 1.5), undefined],
    [rect(0.5, 0.5, 0.51, 0.51), undefined],
    [rect(0.8, 0.8, 0.2, 0.2), undefined],
    [rect(0.97, 0, 1, 1), undefined],
    [rect(0.97, 0.97, 1, 1), 0.1],
    [rect(0.2, 0.2, 0.25, 0.25), 0.1],
    [rect(0.3, 0.3, 0.3, 0.3), undefined],
    [rect(0.3, 0.3, 0.3, 0.3), 0],
    [rect(-0, -0, 1, 1), undefined],
    [rect(-1e-9, 0, 1 + 1e-9, 1), undefined],
    [rect(NaN, NaN, NaN, NaN), undefined],
    [rect(Infinity, -Infinity, Infinity, -Infinity), undefined],
    [rect(-Infinity, Infinity, -Infinity, Infinity), undefined],
    [rect(0.2, NaN, 0.8, 0.9), undefined],
    [rect(0.2, 0.3, NaN, Infinity), undefined],
  ];
  for (const [r, minSize] of clampInputs) {
    out.push({
      fn: "clampCropRect",
      name: `${rectLabel(r)} min ${minSize === undefined ? "default" : label(minSize)}`,
      input: minSize === undefined ? { rect: r } : { rect: r, minSize },
      output: minSize === undefined ? clampCropRect(r) : clampCropRect(r, minSize),
    });
  }

  // ----- isIdentityCrop -----
  for (const r of [
    rect(0, 0, 1, 1),
    rect(1e-7, 0, 1, 1),
    rect(1e-6, 0, 1, 1),
    rect(-9.99e-7, 0, 1, 1),
    rect(0, 0, 1 - 1e-7, 1),
    rect(0, 0, 1, 1 + 1e-6),
    rect(0.1, 0, 1, 1),
    rect(-0, -0, 1, 1),
    rect(NaN, 0, 1, 1),
  ]) {
    out.push({ fn: "isIdentityCrop", name: rectLabel(r), input: { rect: r }, output: isIdentityCrop(r) });
  }

  // ----- aspectValue -----
  for (const ratio of RATIOS) {
    out.push({ fn: "aspectValue", name: ratio, input: { ratio }, output: aspectValue(ratio) });
  }

  // ----- cropOutputSize (ohne nicht-finite Crops, siehe transform.rs) -----
  const sizeCrops: readonly CropRect[] = [
    rect(0, 0, 1, 1),
    rect(0.25, 0.25, 0.75, 0.75),
    rect(0.1, 0.2, 0.7, 0.9),
    rect(0.5, 0.5, 0.5, 0.5),
    rect(0.8, 0.8, 0.2, 0.2),
    rect(0, 0, 1.5, 1),
    rect(0.333, 0.111, 0.999, 0.777),
  ];
  const sizes: ReadonlyArray<readonly [number, number]> = [
    [6000, 4000],
    [4000, 6000],
    [3000, 2000],
    [2000, 3000],
  ];
  for (const [w, h] of sizes) {
    for (const crop of sizeCrops) {
      out.push({
        fn: "cropOutputSize",
        name: `${w}x${h} ${rectLabel(crop)}`,
        input: { width: w, height: h, crop },
        output: cropOutputSize(w, h, crop),
      });
    }
  }
  for (const [w, h, crop] of [
    [101, 101, rect(0, 0, 0.5, 0.5)],
    [101, 103, rect(0.25, 0.25, 0.75, 0.75)],
    [1, 1, rect(0, 0, 0.01, 0.01)],
    [1, 1, rect(0, 0, 1, 1)],
    [10, 10, rect(0, 0, 0.05, 0.05)],
    [9, 9, rect(0, 0, 0.0555555, 0.0555555)],
  ] as const) {
    out.push({
      fn: "cropOutputSize",
      name: `${w}x${h} ${rectLabel(crop)} (Rundungskante)`,
      input: { width: w, height: h, crop },
      output: cropOutputSize(w, h, crop),
    });
  }

  // ----- uvTransformMatrix, invertUvTransform, applyUv -----
  // Vollraster: 5 Crops x 5 Winkel x 3 Seitenverhaeltnisse. applyUv hin und zurueck nur
  // fuer aspect 1.5 und den aussermittigen Crop (Fixture-Budget).
  const fullAngles: readonly number[] = [0, 0.1, -0.1, DEG10, -DEG10];
  const fullAspects: readonly number[] = [1, 1.5, 0.5625];
  type MatrixCase = { crop: CropRect; angle: number; aspect: number | undefined; points: boolean };
  const matrixCases: MatrixCase[] = [];
  for (const [i, crop] of MATRIX_CROPS.entries()) {
    for (const angle of fullAngles) {
      for (const aspect of fullAspects) {
        matrixCases.push({ crop, angle, aspect, points: aspect === 1.5 || i === 3 });
      }
    }
  }
  // Weitere Winkel (Auto-Begradigung, rechte Winkel) und Seitenverhaeltnisse.
  for (const angle of [0.05, -0.05, 0.08, 0.12, -0.15, Math.PI / 2, -Math.PI / 4]) {
    for (const aspect of [1, 3, 2 / 3]) {
      matrixCases.push({ crop: rect(0.1, 0.2, 0.7, 0.9), angle, aspect, points: false });
    }
  }
  // Guard fuer das Seitenverhaeltnis (nicht endlich oder <= 0 -> 1) und Default-Parameter.
  for (const aspect of [0, -1, -0, NaN, Infinity, -Infinity, undefined]) {
    matrixCases.push({ crop: rect(0.2, 0.3, 0.8, 0.7), angle: 0.1, aspect, points: false });
  }
  // Nicht geklemmte Crops und NaN-Winkel laufen ungefiltert durch.
  matrixCases.push({ crop: rect(-0.2, 0.1, 1.3, 0.9), angle: 0.1, aspect: 1.5, points: false });
  matrixCases.push({ crop: rect(0, 0, 1, 1), angle: NaN, aspect: 1, points: false });

  for (const { crop, angle, aspect, points } of matrixCases) {
    const name = `${rectLabel(crop)} winkel ${label(angle)} aspect ${aspect === undefined ? "default" : label(aspect)}`;
    const m = aspect === undefined ? uvTransformMatrix(crop, angle) : uvTransformMatrix(crop, angle, aspect);
    out.push({
      fn: "uvTransformMatrix",
      name,
      input: aspect === undefined ? { crop, angle } : { crop, angle, aspect },
      output: m,
    });
    const inv = invertUvTransform(m);
    out.push({ fn: "invertUvTransform", name, input: { m }, output: inv });
    if (points) {
      const fwd = POINTS.map(([u, v]) => {
        const p = applyUv(m, u, v);
        return [p.x, p.y] as const;
      });
      out.push({ fn: "applyUv", name: `${name} hin`, input: { m, points: POINTS }, output: fwd });
      const back = fwd.map(([u, v]) => {
        const p = applyUv(inv, u, v);
        return [p.x, p.y] as const;
      });
      out.push({ fn: "applyUv", name: `${name} zurueck`, input: { m: inv, points: fwd }, output: back });
    }
  }
  // Entartete Matrix aus transform.test.ts und knapp ueber/unter der Schwelle 1e-12.
  for (const [name, m] of [
    ["entartet", new Float32Array([0, 0, 0, 0, 0, 0, 0.5, 0.5, 1])],
    ["det 1e-13", new Float32Array([1e-6, 0, 0, 0, 1e-7, 0, 0.2, 0.3, 1])],
    ["det 1e-11", new Float32Array([1e-5, 0, 0, 0, 1e-6, 0, 0.2, 0.3, 1])],
    ["gedreht", new Float32Array([0.6, -0.8, 0, 0.8, 0.6, 0, 0.1, 0.2, 1])],
  ] as const) {
    out.push({ fn: "invertUvTransform", name, input: { m }, output: invertUvTransform(m) });
  }

  // ----- updateCropOnDrag -----
  const inner = rect(0.2, 0.2, 0.8, 0.8);
  // Bildformat -> Zuege (Fixture-Budget: alle drei Zuege nur fuer 3:2).
  const innerDrags: ReadonlyArray<readonly [number, ReadonlyArray<readonly [number, number]>]> = [
    [1, [[0.1, 0.05]]],
    [
      1.5,
      [
        [-0.1, -0.2],
        [0.1, 0.05],
        [0.9, 0.9],
      ],
    ],
    [2 / 3, [[-0.1, -0.2]]],
  ];
  for (const handle of HANDLES) {
    for (const aspect of RATIOS) {
      for (const [imageAspect, drags] of innerDrags) {
        for (const [dx, dy] of drags) {
          const input = { current: inner, handle, dx, dy, aspect, imageAspect };
          out.push({
            fn: "updateCropOnDrag",
            name: `${handle} ${aspect} bild ${label(imageAspect)} d ${label(dx)}/${label(dy)}`,
            input,
            output: updateCropOnDrag(input),
          });
        }
      }
      for (const [dx, dy] of [
        [-0.4, 0],
        [0, -0.3],
      ] as const) {
        const input = { current: defaultCropRect(), handle, dx, dy, aspect, imageAspect: 1.5 };
        out.push({
          fn: "updateCropOnDrag",
          name: `${handle} ${aspect} voll d ${label(dx)}/${label(dy)}`,
          input,
          output: updateCropOnDrag(input),
        });
      }
    }
  }
  // imageAspect 0 ohne Guard: Division durch 0 faengt erst clampCropRect ab.
  for (const handle of ["n", "e", "se"] as const) {
    const input = { current: inner, handle, dx: 0.05, dy: 0.05, aspect: "4:3" as const, imageAspect: 0 };
    out.push({
      fn: "updateCropOnDrag",
      name: `${handle} 4:3 bild 0`,
      input,
      output: updateCropOnDrag(input),
    });
  }

  // ----- nudgeDelta -----
  for (const key of ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "arrowleft", "a", "Enter", " ", ""]) {
    for (const shiftKey of [false, true]) {
      out.push({
        fn: "nudgeDelta",
        name: `${JSON.stringify(key)}${shiftKey ? " + Shift" : ""}`,
        input: { key, shiftKey },
        output: nudgeDelta({ key, shiftKey }),
      });
    }
  }

  return out;
}
