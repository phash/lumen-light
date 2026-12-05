// Referenzvektoren fuer frontend/src/editor/profileGroups.ts und die reinen
// Edit-State-Teile von store.ts (applyEditState mit der Abbildung aus
// pages/Editor.tsx, applyProfileGroups).
// Rust-Gegenstuecke: desktop/crates/lumen-core/src/profile_groups.rs und edit_state.rs.
import type { ImageEditState, PresetMask } from "../../src/api/client";
import { defaultAdjustments } from "../../src/editor/adjustments";
import { defaultLensCorrection } from "../../src/editor/lens";
import { masksToWire, wireToMasks } from "../../src/editor/maskSerializer";
import { defaultEnabledGroups, GROUPS, mergeGroups } from "../../src/editor/profileGroups";
import { MAX_STRAIGHTEN_RADIANS, useEditorStore } from "../../src/editor/store";
import { defaultCropRect } from "../../src/editor/transform";
import type { Case } from "./encode";

const LOCAL0 = { exposure: 0, contrast: 0, saturation: 0, temperature: 0 };

function linearMask(u: number, feather: number): PresetMask {
  return {
    type: "linear",
    mask: { p1: { u, v: 0.1 }, p2: { u, v: 0.9 }, feather },
    localAdj: { ...LOCAL0, exposure: 0.5 },
  };
}

function radialMask(u: number, rx: number): PresetMask {
  return {
    type: "radial",
    mask: { center: { u, v: 0.5 }, rx, ry: 0.2, feather: 0.4 },
    localAdj: { ...LOCAL0, contrast: -0.3, temperature: 0.2 },
  };
}

function hslWith(red: number): NonNullable<ImageEditState["adjustments"]["hsl"]> {
  const axis = () => ({
    red: 0,
    orange: 0,
    yellow: 0,
    green: 0,
    aqua: 0,
    blue: 0,
    violet: 0,
    magenta: 0,
  });
  return { hue: { ...axis(), red }, saturation: axis(), luminance: { ...axis(), blue: -red } };
}

// Jeder Regler hat in Basis und Profil einen anderen Wert, damit jedes Feld
// im Ergebnis zeigt, woher es kam.
function scalars(offset: number): Omit<ImageEditState["adjustments"], "processVersion" | "hsl" | "toneCurve"> {
  return {
    exposure: 0.1 + offset,
    contrast: 0.11 + offset,
    highlights: -0.12 - offset,
    shadows: 0.13 + offset,
    whites: -0.14 - offset,
    blacks: 0.15 + offset,
    temperature: 0.16 + offset,
    tint: -0.17 - offset,
    vibrance: 0.18 + offset,
    saturation: -0.19 - offset,
    sharpness: 0.2 + offset,
    noiseReduction: 0.21 + offset,
    highlightRecovery: 0.22 + offset,
    localContrast: -0.23 - offset,
    noiseReductionColor: 0.24 + offset,
    noiseReductionDetail: 0.25 + offset,
  };
}

// Paar mit optional eingeschraenkten Gruppen-Mengen (Namen aus ENABLED), damit
// die N5-Paare das Fixture-Budget schonen.
type Pair = { name: string; base: ImageEditState; profile: ImageEditState; sets?: readonly string[] };

// N5 (Ruling 6): Profil-Stand mit nur den Standard-Reglern und ohne Geometrie.
function plainState(adjustments: ImageEditState["adjustments"]): ImageEditState {
  return {
    adjustments,
    masks: [],
    crop: null,
    straightenAngle: 0,
    lensCorrection: null,
    lensProfileId: null,
    manualLensOverride: false,
  };
}

// Profil ohne die zwei Desktop-Felder (alte Presets): fehlend = Standardwert.
const PROFIL_OHNE_DESKTOP: Record<string, unknown> = { ...defaultAdjustments(), sharpness: 0.4 };
delete PROFIL_OHNE_DESKTOP.noiseReductionColor;
delete PROFIL_OHNE_DESKTOP.noiseReductionDetail;

const PAIRS: readonly Pair[] = [
  {
    // Profil ohne Version (null), mit Masken; Basis PV1 mit Zuschnitt.
    name: "profil_pv_null_mit_masken",
    base: {
      adjustments: { ...scalars(0), processVersion: 1, hsl: null, toneCurve: null },
      masks: [linearMask(0.3, 0.2)],
      crop: { x0: 0.2, y0: 0.2, x1: 0.8, y1: 0.8 },
      straightenAngle: 0.02,
      lensCorrection: { distortion: 0.3, vignette: -0.2, tcaR: 0.1, tcaB: -0.1 },
      lensProfileId: "basis",
      manualLensOverride: false,
    },
    profile: {
      adjustments: {
        ...scalars(0.4),
        processVersion: null,
        hsl: hslWith(0.5),
        toneCurve: {
          points: [
            { x: 0, y: 0 },
            { x: 0.4, y: 0.3 },
            { x: 1, y: 1 },
          ],
        },
      },
      masks: [radialMask(0.4, 0.3), radialMask(0.6, 0.25)],
      crop: { x0: 0.1, y0: 0.1, x1: 0.9, y1: 0.9 },
      straightenAngle: 0.05,
      lensCorrection: { distortion: 0.5, vignette: -0.5, tcaR: 0.2, tcaB: -0.2 },
      lensProfileId: "x",
      manualLensOverride: true,
    },
  },
  {
    // Profil PV1 ohne Zuschnitt/Objektiv (null); Basis PV2 mit HSL und Kurve.
    name: "profil_pv1_ohne_geometrie",
    base: {
      adjustments: {
        ...scalars(0.05),
        processVersion: 2,
        hsl: hslWith(-0.3),
        toneCurve: {
          points: [
            { x: 0, y: 0.1 },
            { x: 1, y: 0.9 },
          ],
        },
      },
      masks: [],
      crop: { x0: 0.05, y0: 0.1, x1: 0.95, y1: 0.85 },
      straightenAngle: -0.1,
      lensCorrection: { distortion: -0.4, vignette: 0.3, tcaR: 0, tcaB: 0.05 },
      lensProfileId: null,
      manualLensOverride: true,
    },
    profile: {
      adjustments: { ...scalars(-0.3), processVersion: 1, hsl: null, toneCurve: null },
      masks: [linearMask(0.7, 0)],
      crop: null,
      straightenAngle: 0,
      lensCorrection: null,
      lensProfileId: null,
      manualLensOverride: false,
    },
  },
  {
    // Profil PV2 ohne Masken, Geometrie ausserhalb der Grenzen (Store klemmt);
    // Basis PV1 ohne Zuschnitt.
    name: "profil_pv2_geometrie_ausserhalb",
    base: {
      adjustments: { ...scalars(0.2), processVersion: 1, hsl: null, toneCurve: null },
      masks: [linearMask(0.2, 0.1), radialMask(0.5, 0.5)],
      crop: null,
      straightenAngle: 0,
      lensCorrection: null,
      lensProfileId: "basis",
      manualLensOverride: false,
    },
    profile: {
      adjustments: { ...scalars(0.6), processVersion: 2, hsl: hslWith(1), toneCurve: null },
      masks: [],
      crop: { x0: -1, y0: 0.97, x1: 2, y1: 0.5 },
      straightenAngle: 3,
      lensCorrection: { distortion: 9, vignette: -9, tcaR: 9, tcaB: -9 },
      lensProfileId: "y",
      manualLensOverride: true,
    },
  },
  {
    // N5: Gruppe detail uebernimmt Farbe und Detail aus dem Profil.
    name: "detail_mit_farbe_und_detail",
    base: plainState({ ...defaultAdjustments(), noiseReductionColor: 0.3, noiseReductionDetail: 0.8 }),
    profile: plainState({
      ...defaultAdjustments(),
      noiseReduction: 0.6,
      noiseReductionColor: 0.7,
      noiseReductionDetail: 0.2,
    }),
    sets: ["detail", "alle", "keine"],
  },
  {
    // N5: Profil-JSON ohne die zwei Schluessel -> Ergebnis 0 / 0,5 (wie Rust mit serde-Default).
    name: "profil_ohne_desktop_felder",
    base: plainState({ ...defaultAdjustments(), noiseReductionColor: 0.3, noiseReductionDetail: 0.8 }),
    profile: plainState(PROFIL_OHNE_DESKTOP as unknown as ImageEditState["adjustments"]),
    sets: ["detail", "alle", "keine"],
  },
];

// Jede Gruppe einzeln, alle, keine, die Voreinstellung und ein unbekannter
// Schluessel (TS ignoriert ihn still).
const ENABLED: ReadonlyArray<readonly [string, readonly string[]]> = [
  ...GROUPS.map((g) => [g.key, [g.key]] as const),
  ["alle", GROUPS.map((g) => g.key)],
  ["keine", []],
  ["voreinstellung", [...defaultEnabledGroups()]],
  ["ton_und_unbekannt", ["tone", "bogus"]],
];

// Gleichheit wie im Fixture (Object.is: NaN == NaN, -0 != 0).
function same(a: unknown, b: unknown): boolean {
  if (typeof a === "number" && typeof b === "number") return Object.is(a, b);
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return a === b;
  const ra = a as Record<string, unknown>;
  const rb = b as Record<string, unknown>;
  const ka = Object.keys(ra);
  if (ka.length !== Object.keys(rb).length) return false;
  return ka.every((k) => k in rb && same(ra[k], rb[k]));
}

function changed(before: Record<string, unknown>, after: Record<string, unknown>): Record<string, unknown> {
  for (const k of Object.keys(before)) {
    if (!(k in after)) throw new Error(`Schluessel ${k} fehlt im Ergebnis`);
  }
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(after)) {
    if (!(k in before) || !same(before[k], v)) out[k] = v;
  }
  return out;
}

// Fixture-Budget (Builder-Ruling 13b): das Ergebnis steht nur als Aenderung
// gegenueber `before` im Fixture, je Top-Level-Feld bzw. je Regler. Rust legt
// die Aenderung auf `before` und vergleicht dann den ganzen Stand.
function delta(before: ImageEditState, after: ImageEditState): Record<string, unknown> {
  const b = before as unknown as Record<string, unknown>;
  const a = after as unknown as Record<string, unknown>;
  const out = changed({ ...b, adjustments: null }, { ...a, adjustments: null });
  const adj = changed(
    before.adjustments as unknown as Record<string, unknown>,
    after.adjustments as unknown as Record<string, unknown>,
  );
  if (Object.keys(adj).length > 0) out.adjustments = adj;
  return out;
}

// Bild laden wie pages/Editor.tsx (null -> Identitaet), dann Store lesen.
function loadIntoStore(edit: ImageEditState): void {
  const store = useEditorStore.getState();
  store.resetForNewImage();
  store.applyEditState({
    adjustments: edit.adjustments,
    masks: wireToMasks(edit.masks),
    cropRect: edit.crop ?? defaultCropRect(),
    straightenAngle: edit.straightenAngle,
    lensCorrection: edit.lensCorrection ?? defaultLensCorrection(),
    lensProfileId: edit.lensProfileId,
    manualLensOverride: edit.manualLensOverride,
  });
}

function storeState(): ImageEditState {
  const s = useEditorStore.getState();
  return {
    adjustments: s.adjustments,
    masks: masksToWire(s.masks),
    crop: s.cropRect,
    straightenAngle: s.straightenAngle,
    lensCorrection: s.lensCorrection,
    lensProfileId: s.lensProfileId,
    manualLensOverride: s.manualLensOverride,
  };
}

function mergeCases(): Case[] {
  const out: Case[] = [];
  for (const pair of PAIRS) {
    out.push({ fn: "mergeGroupsPair", name: pair.name, input: pair, output: null });
    for (const [setName, enabled] of ENABLED.filter(([n]) => pair.sets?.includes(n) ?? true)) {
      out.push({
        fn: "mergeGroups",
        name: `${pair.name}/${setName}`,
        input: { pair: pair.name, enabled },
        output: delta(pair.base, mergeGroups(pair.base, pair.profile, new Set(enabled))),
      });
    }
  }
  return out;
}

function profileGroupsStoreCases(): Case[] {
  const out: Case[] = [];
  const sets = ENABLED.filter(([n]) => ["alle", "keine", "voreinstellung", "crop", "lens"].includes(n));
  // Die N5-Paare (mit `sets`) nur in mergeGroups, nicht im Store (Fixture-Budget).
  for (const pair of PAIRS.filter((p) => p.sets === undefined)) {
    for (const [setName, enabled] of sets) {
      loadIntoStore(pair.base);
      const loaded = storeState();
      useEditorStore.getState().applyProfileGroups(pair.profile, new Set(enabled));
      out.push({
        fn: "applyProfileGroups",
        name: `${pair.name}/${setName}`,
        input: { pair: pair.name, enabled },
        // Aenderung gegenueber dem geladenen Basis-Stand (applyEditState).
        output: delta(loaded, storeState()),
      });
    }
  }
  useEditorStore.getState().resetForNewImage();
  return out;
}

// Gespeicherte Stände wie vom Backend (PV fehlt/null/1/2, Geometrie null oder
// ausserhalb, Begradigung NaN/Unendlich), geladen wie im Editor.
function editStateCases(): Case[] {
  const adj = defaultAdjustments();
  const plain: ImageEditState = {
    adjustments: { ...adj, exposure: 0.5 },
    masks: [],
    crop: null,
    straightenAngle: 0,
    lensCorrection: null,
    lensProfileId: null,
    manualLensOverride: false,
  };
  // Stand von vor H1: Schluessel fehlt ganz (nicht null).
  const withoutPv: Record<string, unknown> = { ...plain.adjustments };
  delete withoutPv.processVersion;
  const inputs: ReadonlyArray<readonly [string, ImageEditState]> = [
    ["ohne_version", { ...plain, adjustments: withoutPv as unknown as ImageEditState["adjustments"] }],
    ["version_null", { ...plain, adjustments: { ...plain.adjustments, processVersion: null } }],
    ["version_1", { ...plain, adjustments: { ...plain.adjustments, processVersion: 1 } }],
    ["version_2", { ...plain, adjustments: { ...plain.adjustments, processVersion: 2 } }],
    [
      // Skalare ausserhalb werden NICHT geklemmt (nur die Geometrie).
      "regler_ausserhalb_bleiben",
      { ...plain, adjustments: { ...plain.adjustments, exposure: 9, contrast: -4, sharpness: 2 } },
    ],
    [
      "geometrie_ausserhalb",
      {
        ...plain,
        crop: { x0: -1, y0: 0.97, x1: 2, y1: 0.5 },
        straightenAngle: -3,
        lensCorrection: { distortion: 9, vignette: -9, tcaR: 0.5, tcaB: -2 },
        lensProfileId: "z",
        manualLensOverride: true,
      },
    ],
    ["begradigung_grenze", { ...plain, straightenAngle: MAX_STRAIGHTEN_RADIANS }],
    ["begradigung_nan", { ...plain, straightenAngle: NaN }],
    ["begradigung_unendlich", { ...plain, straightenAngle: Infinity }],
    [
      "nicht_endlich",
      {
        ...plain,
        crop: { x0: NaN, y0: -Infinity, x1: Infinity, y1: NaN },
        lensCorrection: { distortion: NaN, vignette: Infinity, tcaR: -Infinity, tcaB: -0 },
      },
    ],
    ["mit_masken", { ...plain, masks: [linearMask(0.3, 0.2), radialMask(0.5, 0.5)] }],
  ];
  const out: Case[] = inputs.map(([name, edit]) => {
    loadIntoStore(edit);
    return { fn: "applyEditState", name, input: edit, output: delta(edit, storeState()) };
  });
  useEditorStore.getState().resetForNewImage();
  return out;
}

export function cases(): Case[] {
  return [
    { fn: "GROUPS", name: "edit-groups.json", input: null, output: GROUPS },
    { fn: "defaultEnabledGroups", name: "voreinstellung", input: null, output: [...defaultEnabledGroups()] },
    { fn: "MAX_STRAIGHTEN_RADIANS", name: "konstante", input: null, output: MAX_STRAIGHTEN_RADIANS },
    ...mergeCases(),
    ...profileGroupsStoreCases(),
    ...editStateCases(),
  ];
}
