// Referenzvektoren fuer applyProfileGroups aus frontend/src/editor/store.ts
// (N7, Preset im Editor anwenden). Rust-Gegenstueck:
// desktop/crates/lumen-core/src/editor/actions.rs (`apply_profile_groups`),
// Test tests/editor_presets.rs.
//
// Ablauf je Fall unter vi.useFakeTimers() gegen den echten Store:
//   t=0    resetForNewImage, optional Startstand laden (wie applyStoredEdit in
//          Editor.tsx), optional Maske waehlen (selectMask, kein Verlauf)
//   t=100  applyProfileGroups(profile, groups)
//   t=400  Uhr weiter (Schub committet) -> Ausgabe "nach"
//   t=500  undo -> Ausgabe "zurueck"
// Ausgabe: { nach, auswahl, past, future, zurueck, pastZurueck, futureZurueck }
//   nach/zurueck = toEditState (Wire, Masken ohne IDs), auswahl = Index der
//   gewaehlten Maske oder null.
import { vi } from "vitest";

import type { ImageEditState } from "../../src/api/client";
import { defaultHslAdjustments } from "../../src/editor/adjustments";
import { defaultLensCorrection } from "../../src/editor/lens";
import { masksToWire, wireToMasks } from "../../src/editor/maskSerializer";
import { selectedMask, useEditorStore } from "../../src/editor/store";
import { defaultCropRect } from "../../src/editor/transform";
import type { Case } from "./encode";

type Store = ReturnType<typeof useEditorStore.getState>;

// Wie editor_store.ts (Inline-Kopie von toEditState aus Editor.tsx).
function toEditState(f: Store): ImageEditState {
  return {
    adjustments: f.adjustments,
    masks: masksToWire(f.masks),
    crop: f.cropRect,
    straightenAngle: f.straightenAngle,
    lensCorrection: f.lensCorrection,
    lensProfileId: f.lensProfileId,
    manualLensOverride: f.manualLensOverride,
  };
}

// Wie applyStoredEdit in Editor.tsx.
function applyStoredEdit(store: Store, edit: ImageEditState): void {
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

type Input = {
  start: ImageEditState | null;
  select: number | null;
  profile: ImageEditState;
  groups: string[];
};

function play(input: Input): Record<string, unknown> {
  const store = () => useEditorStore.getState();
  vi.useFakeTimers();
  try {
    store().resetForNewImage();
    if (input.start !== null) applyStoredEdit(store(), input.start);
    if (input.select !== null) {
      const m = store().masks[input.select];
      if (m === undefined) throw new Error(`Maskenindex ${input.select} fehlt`);
      store().selectMask(m.id);
    }
    vi.advanceTimersByTime(100);
    store().applyProfileGroups(input.profile, new Set(input.groups));
    vi.advanceTimersByTime(300);
    const f = store();
    const sel = selectedMask(f);
    const auswahl = sel === null ? null : f.masks.findIndex((m) => m.id === sel.id);
    const nach = toEditState(f);
    const past = f.past.length;
    const future = f.future.length;
    vi.advanceTimersByTime(100);
    store().undo();
    const g = store();
    return {
      nach,
      auswahl,
      past,
      future,
      zurueck: toEditState(g),
      pastZurueck: g.past.length,
      futureZurueck: g.future.length,
    };
  } finally {
    store().resetForNewImage();
    vi.useRealTimers();
  }
}

const NEUTRAL_LOCAL = { exposure: 0, contrast: 0, saturation: 0, temperature: 0 };

const LINEAR = {
  type: "linear",
  mask: { p1: { u: 0.5, v: 0 }, p2: { u: 0.5, v: 0.6 }, feather: 0.3 },
  localAdj: { ...NEUTRAL_LOCAL, exposure: -0.8 },
};
const RADIAL = {
  type: "radial",
  mask: { center: { u: 0.4, v: 0.45 }, rx: 0.2, ry: 0.3, feather: 0.5 },
  localAdj: { ...NEUTRAL_LOCAL, saturation: 0.25, temperature: -0.1 },
};

type Over = Omit<Partial<ImageEditState>, "adjustments"> & { adjustments?: Record<string, unknown> };

// Bildstand (Startstand des Editors).
function bild(over: Over = {}): ImageEditState {
  const { adjustments, ...rest } = over;
  return {
    adjustments: {
      exposure: 0.4,
      contrast: 0.1,
      highlights: -0.2,
      shadows: 0.3,
      sharpness: 0.6,
      localContrast: -0.4,
      processVersion: 2,
      ...adjustments,
    },
    masks: [],
    crop: { x0: 0.1, y0: 0.05, x1: 0.9, y1: 0.95 },
    straightenAngle: 0.05,
    lensCorrection: { distortion: 0.2, vignette: -0.1, tcaR: 0, tcaB: 0 },
    lensProfileId: "nikon-z-24-70-f4",
    manualLensOverride: true,
    ...rest,
  } as unknown as ImageEditState;
}

// Profil wie profile_state(body): Adjustments normalisiert (alle Felder,
// PV nur wenn das Preset sie traegt), Geometrie-Defaults wie PresetDialog.
function profil(over: Over = {}): ImageEditState {
  const { adjustments, ...rest } = over;
  return {
    adjustments: {
      exposure: -0.3,
      contrast: 0.25,
      highlights: -0.35,
      shadows: 0.2,
      whites: 0.1,
      blacks: -0.1,
      temperature: 0.15,
      tint: -0.05,
      vibrance: 0.4,
      saturation: 0.1,
      sharpness: 0.2,
      noiseReduction: 0.3,
      highlightRecovery: 0.25,
      localContrast: 0.4,
      noiseReductionColor: 0.2,
      noiseReductionDetail: 0.7,
      processVersion: null,
      hsl: null,
      toneCurve: null,
      ...adjustments,
    },
    masks: [],
    crop: null,
    straightenAngle: 0,
    lensCorrection: null,
    lensProfileId: null,
    manualLensOverride: false,
    ...rest,
  };
}

const STANDARD = ["tone", "color", "hsl", "curve", "detail", "masks"];
const ALLE = [...STANDARD, "crop", "lens"];

const hsl = defaultHslAdjustments();
hsl.hue.red = 0.3;
hsl.luminance.blue = -0.5;

const FAELLE: Record<string, Input> = {
  // Frischer Store, Standardgruppen, Profil ohne PV: PV bleibt 2.
  frisch_standard: { start: null, select: null, profile: profil(), groups: STANDARD },
  // Alle Gruppen mit HSL, Kurve, Masken und Geometrie im Rahmen.
  alle_gruppen: {
    start: bild(),
    select: null,
    profile: profil({
      adjustments: { processVersion: 2, hsl, toneCurve: { points: [{ x: 0, y: 0 }, { x: 0.5, y: 0.6 }, { x: 1, y: 1 }] } },
      masks: [RADIAL] as unknown as ImageEditState["masks"],
      crop: { x0: 0.2, y0: 0.1, x1: 0.8, y1: 0.9 },
      straightenAngle: -0.1,
      lensCorrection: { distortion: -0.3, vignette: 0.2, tcaR: 0.1, tcaB: -0.1 },
      lensProfileId: "sony-fe-50-f18",
      manualLensOverride: true,
    }),
    groups: ALLE,
  },
  // Crop zu klein und am Rand: auf Mindestgroesse geklemmt.
  crop_geklemmt: {
    start: bild(),
    select: null,
    profile: profil({ crop: { x0: 0.98, y0: 0.5, x1: 0.99, y1: 0.51 } }),
    groups: ["crop"],
  },
  // Profil ohne Crop (null): Default-Crop statt null.
  crop_null_default: { start: bild(), select: null, profile: profil(), groups: ["crop"] },
  // Winkel ueber +-10 Grad: geklemmt.
  winkel_positiv_geklemmt: { start: bild(), select: null, profile: profil({ straightenAngle: 0.18 }), groups: ["crop"] },
  winkel_negativ_geklemmt: { start: bild(), select: null, profile: profil({ straightenAngle: -3 }), groups: ["crop"] },
  // Linse ausserhalb -1..1 geklemmt, Profil-ID und Override uebernommen.
  linse_geklemmt: {
    start: bild(),
    select: null,
    profile: profil({
      lensCorrection: { distortion: 1.5, vignette: -2, tcaR: 0.5, tcaB: -1.25 },
      lensProfileId: "canon-rf-35",
      manualLensOverride: true,
    }),
    groups: ["lens"],
  },
  // Profil ohne Linse (null): Default-Linse, Profil-ID null, Override aus.
  linse_null_default: { start: bild(), select: null, profile: profil(), groups: ["lens"] },
  // Startstand ohne PV (= PV1 beim Laden), Profil ohne PV: bleibt 1.
  pv1_bleibt_ohne_profil_pv: {
    start: bild({ adjustments: { processVersion: null } }),
    select: null,
    profile: profil(),
    groups: STANDARD,
  },
  // Profil PV1 mit "tone": Bild wird PV1.
  pv1_aus_profil_mit_tone: { start: bild(), select: null, profile: profil({ adjustments: { processVersion: 1 } }), groups: ["tone"] },
  // Profil PV1 ohne "tone": PV des Bildes bleibt.
  pv1_aus_profil_ohne_tone: { start: bild(), select: null, profile: profil({ adjustments: { processVersion: 1 } }), groups: ["color"] },
  // Masken ersetzt (auch durch leer), Auswahl weg.
  masken_ersetzt_auswahl_weg: {
    start: bild({ masks: [LINEAR, RADIAL] as unknown as ImageEditState["masks"] }),
    select: 1,
    profile: profil({ masks: [LINEAR] as unknown as ImageEditState["masks"] }),
    groups: ["masks"],
  },
  masken_leer: {
    start: bild({ masks: [LINEAR, RADIAL] as unknown as ImageEditState["masks"] }),
    select: 0,
    profile: profil(),
    groups: ["masks"],
  },
  // Masken nicht angehakt: Masken bleiben, Auswahl trotzdem weg.
  masken_bleiben_auswahl_weg: {
    start: bild({ masks: [LINEAR, RADIAL] as unknown as ImageEditState["masks"] }),
    select: 1,
    profile: profil(),
    groups: ["tone", "color"],
  },
  // Regler ausserhalb der Grenzen: applyProfileGroups klemmt sie nicht.
  regler_ungeklemmt: { start: bild(), select: null, profile: profil({ adjustments: { exposure: 7, vibrance: -3 } }), groups: ["tone", "color"] },
  // Keine Gruppe: Stand gleich, trotzdem ein Undo-Schritt.
  keine_gruppe: { start: bild(), select: null, profile: profil(), groups: [] },
};

export function cases(): Case[] {
  return Object.entries(FAELLE).map(([name, input]) => ({
    fn: "applyProfileGroups",
    name,
    input,
    output: play(input),
  }));
}
