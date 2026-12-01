// Referenzvektoren fuer die Aktionen von frontend/src/editor/store.ts (N3,
// Spec "Editor-Zustand und Undo"). Rust-Gegenstueck:
// desktop/crates/lumen-core/src/editor/{state,actions}.rs, Test tests/editor_store.rs.
//
// Wie history.ts: jedes Skript ist eine Befehlsfolge mit Zeitstempel in ms,
// gespielt unter vi.useFakeTimers() gegen den echten Store. Vor jedem Schritt
// laeuft die Uhr auf dessen t (faellige Timer feuern); in Rust entspricht das
// tick(t) vor jedem Befehl.
// Schritt-Kodierung (Arrays, Fixture-Budget):
//   ["set", t, key, v]          setAdjustment
//   ["resetAll", t]
//   ["apply", t, input]         applyAdjustments mit rohem JSON-Eingang
//   ["pv", t, v]                setProcessVersion
//   ["hsl", t, axis, ch, v]     setHslChannel
//   ["resetHsl", t]
//   ["curveSet", t, i, x, y] / ["curveAdd", t, x, y] / ["curveRemove", t, i]
//   ["resetCurve", t]
//   ["bypass", t, b]            setBypass
//   ["applyEdit", t, wire]      ImageEditState (Wire) ueber wireToMasks laden
//   ["newImage", t]             resetForNewImage
//   ["undo", t] / ["redo", t] / ["tick", t]
// Ausgabe je Schritt: [stand, bypass, past.length, future.length, ret]
//   stand = toEditState (Wire-Form, Masken ohne IDs) als Differenz zum
//   Grundstand (Fall "grundstand" = toEditState eines frischen Stores):
//   Objekte rekursiv nur mit den abweichenden Schluesseln, alles andere
//   (Zahlen, null, Listen) ganz. Ohne Differenz waere die Fixture ~100 KB statt
//   <= 64 KiB (Spec "Vektoren gegen TS"); der volle Stand ist eindeutig
//   rekonstruierbar. ret = Rueckgabe von addToneCurvePoint, sonst null.
import { vi } from "vitest";

import type { ImageEditState } from "../../src/api/client";
import {
  type AdjustmentKey,
  defaultHslAdjustments,
  type HslAxis,
  type HslChannel,
  type ProcessVersion,
} from "../../src/editor/adjustments";
import { defaultLensCorrection } from "../../src/editor/lens";
import { masksToWire, wireToMasks } from "../../src/editor/maskSerializer";
import { useEditorStore } from "../../src/editor/store";
import { defaultCropRect } from "../../src/editor/transform";
import type { Case } from "./encode";

type Step =
  | ["set", number, AdjustmentKey, number]
  | ["resetAll", number]
  | ["apply", number, Record<string, unknown>]
  | ["pv", number, ProcessVersion]
  | ["hsl", number, HslAxis, HslChannel, number]
  | ["resetHsl", number]
  | ["curveSet", number, number, number, number]
  | ["curveAdd", number, number, number]
  | ["curveRemove", number, number]
  | ["resetCurve", number]
  | ["bypass", number, boolean]
  | ["applyEdit", number, ImageEditState]
  | ["newImage", number]
  | ["undo", number]
  | ["redo", number]
  | ["tick", number];

type Out = [unknown, boolean, number, number, number | null];

function isObject(v: unknown): v is Record<string, unknown> {
  return v !== null && typeof v === "object" && !Array.isArray(v);
}

// Tiefe Gleichheit; Zahlen ueber Object.is (-0 ist nicht 0, NaN gleich NaN).
function same(a: unknown, b: unknown): boolean {
  if (Array.isArray(a) || Array.isArray(b)) {
    return Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((x, i) => same(x, b[i]));
  }
  if (isObject(a) && isObject(b)) {
    const ka = Object.keys(a);
    return ka.length === Object.keys(b).length && ka.every((k) => k in b && same(a[k], b[k]));
  }
  return Object.is(a, b);
}

// Objekt-Differenz zum Grundstand (Rust: tests/editor_store.rs `differenz`).
function diff(v: Record<string, unknown>, base: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [k, x] of Object.entries(v)) {
    const b = base[k];
    if (isObject(x) && isObject(b)) {
      const d = diff(x, b);
      if (Object.keys(d).length > 0) out[k] = d;
    } else if (!same(x, b)) {
      out[k] = x;
    }
  }
  return out;
}

function grundstand(): ImageEditState {
  useEditorStore.getState().resetForNewImage();
  return toEditState(useEditorStore.getState());
}

type Store = ReturnType<typeof useEditorStore.getState>;

// Inline-Kopie von toEditState aus frontend/src/pages/Editor.tsx:138-148 (dort
// nicht exportiert, die React-Seite laesst sich im Node-Runner nicht laden).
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

// Wie applyStoredEdit in frontend/src/pages/Editor.tsx:151-161.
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

function play(steps: Step[]): Out[] {
  const store = () => useEditorStore.getState();
  const base = grundstand() as unknown as Record<string, unknown>;
  vi.useFakeTimers();
  try {
    store().resetForNewImage();
    let now = 0;
    const out: Out[] = [];
    for (const step of steps) {
      const t = step[1];
      if (t < now) throw new Error(`Zeit laeuft rueckwaerts: ${t} < ${now}`);
      vi.advanceTimersByTime(t - now);
      now = t;
      let ret: number | null = null;
      const s = store();
      switch (step[0]) {
        case "set":
          s.setAdjustment(step[2], step[3]);
          break;
        case "resetAll":
          s.resetAll();
          break;
        case "apply":
          s.applyAdjustments(step[2]);
          break;
        case "pv":
          s.setProcessVersion(step[2]);
          break;
        case "hsl":
          s.setHslChannel(step[2], step[3], step[4]);
          break;
        case "resetHsl":
          s.resetHsl();
          break;
        case "curveSet":
          s.setToneCurvePoint(step[2], step[3], step[4]);
          break;
        case "curveAdd":
          ret = s.addToneCurvePoint(step[2], step[3]);
          break;
        case "curveRemove":
          s.removeToneCurvePoint(step[2]);
          break;
        case "resetCurve":
          s.resetToneCurve();
          break;
        case "bypass":
          s.setBypass(step[2]);
          break;
        case "applyEdit":
          applyStoredEdit(s, step[2]);
          break;
        case "newImage":
          s.resetForNewImage();
          break;
        case "undo":
          s.undo();
          break;
        case "redo":
          s.redo();
          break;
        case "tick":
          break;
      }
      const f = store();
      const stand = toEditState(f) as unknown as Record<string, unknown>;
      out.push([diff(stand, base), f.bypass, f.past.length, f.future.length, ret]);
    }
    return out;
  } finally {
    store().resetForNewImage();
    vi.useRealTimers();
  }
}

const NEUTRAL_LOCAL = { exposure: 0, contrast: 0, saturation: 0, temperature: 0 };

// Vollstaendiger Wire-Stand; einzelne Skripte ueberschreiben Felder.
type WireOver = Omit<Partial<ImageEditState>, "adjustments"> & { adjustments?: Record<string, unknown> };

function wire(over: WireOver): ImageEditState {
  const full = {
    adjustments: {
      exposure: 0.4,
      contrast: 0.1,
      highlights: -0.2,
      shadows: 0.3,
      whites: 0,
      blacks: 0,
      temperature: 0,
      tint: 0,
      vibrance: 0,
      saturation: 0,
      sharpness: 0.6,
      noiseReduction: 0.3,
      highlightRecovery: 0.5,
      localContrast: -0.4,
      processVersion: 2,
      hsl: null,
      toneCurve: null,
    },
    masks: [],
    crop: { x0: 0.1, y0: 0.05, x1: 0.9, y1: 0.95 },
    straightenAngle: 0.05,
    lensCorrection: { distortion: 0.2, vignette: -0.1, tcaR: 0, tcaB: 0 },
    lensProfileId: "nikon-z-24-70-f4",
    manualLensOverride: true,
    ...over,
  };
  return full as unknown as ImageEditState;
}

const MIT_MASKEN = wire({
  masks: [
    {
      type: "linear",
      mask: { p1: { u: 0.5, v: 0 }, p2: { u: 0.5, v: 0.6 }, feather: 0.3 },
      localAdj: { ...NEUTRAL_LOCAL, exposure: -0.8 },
    },
    {
      type: "radial",
      mask: { center: { u: 0.4, v: 0.45 }, rx: 0.2, ry: 0.3, feather: 0.5 },
      localAdj: { ...NEUTRAL_LOCAL, saturation: 0.25, temperature: -0.1 },
    },
  ],
});

// Zehn Regler-Schritte im Abstand dt ab t0 (Werte 0.1 .. 1.0).
function zug(t0: number, dt: number): Step[] {
  return Array.from({ length: 10 }, (_, i): Step => ["set", t0 + i * dt, "exposure", (i + 1) / 10]);
}

const SCRIPTS: Record<string, Step[]> = {
  // Klemmen, NaN -> Standard, -0 bleibt, jeder Aufruf ein eigener Schub.
  regler_einzeln: [
    ["set", 0, "exposure", 1.5],
    ["tick", 250],
    ["set", 300, "contrast", 7],
    ["set", 600, "exposure", NaN],
    ["set", 900, "highlights", -0],
    ["set", 1200, "sharpness", -3],
    ["tick", 1450],
    ["undo", 1500],
    ["undo", 1510],
    ["redo", 1520],
  ],
  // 10 Schritte 30 ms auseinander = ein Undo-Schritt.
  zug_ein_schritt: [...zug(0, 30), ["tick", 519], ["tick", 520], ["undo", 600], ["redo", 610]],
  // Derselbe Zug mit einer Pause > 250 ms nach dem fuenften Schritt = zwei Schritte.
  zug_mit_pause: [
    ...zug(0, 30).slice(0, 5),
    ...zug(270, 30).slice(5),
    ["tick", 1000],
    ["undo", 1100],
    ["undo", 1110],
    ["redo", 1120],
  ],
  // Druck ohne Bewegung: ein Schritt ohne Aenderung.
  gleicher_wert: [["set", 0, "exposure", 0], ["tick", 250], ["undo", 300], ["redo", 310]],
  // Pipette: zwei Aktionen zur selben Zeit = ein Schritt.
  pipette_ein_schub: [
    ["set", 100, "temperature", 0.3],
    ["set", 100, "tint", -0.2],
    ["tick", 350],
    ["undo", 400],
  ],
  // Alles zuruecksetzen: N5-Felder und PV auf Standard, Masken und Geometrie bleiben.
  alles_zuruecksetzen: [
    ["applyEdit", 0, { ...MIT_MASKEN, adjustments: { ...MIT_MASKEN.adjustments, processVersion: 1 } }],
    ["hsl", 10, "hue", "red", 0.4],
    ["curveAdd", 20, 0.5, 0.7],
    ["tick", 300],
    ["resetAll", 400],
    ["tick", 650],
    ["undo", 700],
    ["undo", 710],
  ],
  // applyAdjustments: Start bei Standard, PV nur explizit, hsl/toneCurve nur wenn vorhanden.
  regler_uebernehmen: [
    ["pv", 0, 1],
    ["set", 300, "whites", 0.5],
    ["apply", 600, { exposure: 1, contrast: 7, sharpness: 0.2, hsl: { ...defaultHslAdjustments(), hue: { ...defaultHslAdjustments().hue, red: 0.5 } } }],
    ["apply", 900, { exposure: 0.5 }],
    ["apply", 1200, { hsl: null, toneCurve: { points: [{ x: 0, y: 0.1 }, { x: 1, y: 0.9 }] }, processVersion: 2 }],
    ["apply", 1500, { processVersion: 3, blacks: -2, tint: null }],
    ["apply", 1800, { toneCurve: null, processVersion: 1, noiseReduction: 0.7, localContrast: 0.3 }],
    ["tick", 2050],
    ["undo", 2100],
    ["undo", 2110],
  ],
  // Gleiche Version = nichts, auch kein Schnappschuss.
  prozessversion: [
    ["pv", 0, 2],
    ["tick", 250],
    ["pv", 300, 1],
    ["tick", 550],
    ["pv", 600, 1],
    ["tick", 850],
    ["undo", 900],
    ["pv", 1000, 2],
  ],
  // HSL: Klemmen, NaN -> 0, zurueck zu neutral -> null, resetHsl.
  hsl: [
    ["hsl", 0, "hue", "red", 0.5],
    ["hsl", 10, "saturation", "blue", 3],
    ["hsl", 20, "luminance", "green", NaN],
    ["tick", 270],
    ["hsl", 300, "hue", "red", 0],
    ["hsl", 310, "saturation", "blue", 0.00005],
    ["tick", 560],
    ["hsl", 600, "luminance", "magenta", -1.5],
    ["resetHsl", 900],
    ["resetHsl", 1200],
    ["tick", 1450],
    ["undo", 1500],
    ["undo", 1510],
    ["undo", 1520],
  ],
  // Kurvenpunkte setzen: Endpunkte x fest, innere x mit Abstand 1/255, NaN -> 0,
  // ungueltiger Index (99) nimmt nur den Schnappschuss, Identitaet -> null.
  kurve_setzen: [
    ["curveSet", 0, 99, 0.5, 0.5],
    ["tick", 250],
    ["curveSet", 300, 1, 0.3, 0.8],
    ["curveSet", 310, 1, 0.3, 1],
    ["tick", 560],
    ["curveAdd", 600, 0.5, 0.6],
    ["curveSet", 610, 1, 0, 0.7],
    ["curveSet", 620, 1, 2, 0.7],
    ["curveSet", 630, 0, 0.5, 0.1],
    ["curveSet", 640, 2, 0.3, 1.2],
    ["curveSet", 650, 1, NaN, NaN],
    ["curveSet", 660, 99, 0.5, 0.5],
    ["tick", 910],
    ["undo", 1000],
    ["undo", 1010],
  ],
  // Punkte einfuegen: sortiert, ohne groesseres x vor dem letzten Punkt, max 8,
  // NaN bleibt (wie TS), entfernen mit Fruehausstiegen, zurueck zur Identitaet.
  kurve_punkte: [
    ["curveRemove", 0, 1],
    ["curveAdd", 10, 0.5, 0.5],
    ["curveAdd", 20, 1, 0.9],
    ["curveAdd", 30, 2, -1],
    ["curveAdd", 40, 0.25, 0.2],
    ["curveAdd", 50, 0, 0.05],
    ["curveAdd", 60, 0.75, 0.8],
    ["curveAdd", 70, 0.6, 0.65],
    ["curveAdd", 80, 0.1, 0.1],
    ["tick", 330],
    ["curveRemove", 400, 0],
    ["curveRemove", 410, 7],
    ["curveRemove", 420, 3],
    ["curveRemove", 430, 1],
    ["tick", 680],
    ["resetCurve", 700],
    ["curveAdd", 1000, 0.4, 0.4],
    ["curveRemove", 1010, 1],
    ["curveRemove", 1020, 1],
    ["tick", 1270],
    ["curveAdd", 1300, NaN, NaN],
    ["tick", 1550],
    ["undo", 1600],
    ["undo", 1610],
    ["undo", 1620],
  ],
  // Bypass ist kein Verlauf; neues Bild setzt ihn zurueck, applyEdit nicht.
  bypass: [
    ["bypass", 0, true],
    ["set", 10, "exposure", 1],
    ["bypass", 20, false],
    ["bypass", 30, true],
    ["tick", 260],
    ["undo", 300],
    ["applyEdit", 400, wire({})],
    ["newImage", 500],
  ],
  // applyEdit: Verlauf leer, Pending verworfen, PV fehlt -> 1, Geometrie geklemmt, Masken.
  stand_laden: [
    ["set", 0, "exposure", 1],
    ["tick", 250],
    ["set", 300, "exposure", 2],
    ["applyEdit", 400, wire({ adjustments: { exposure: 0.7, contrast: -0.3, hsl: null, toneCurve: null } })],
    ["tick", 700],
    ["undo", 800],
    ["applyEdit", 900, wire({ crop: { x0: -0.2, y0: 0, x1: 1.4, y1: 1 }, straightenAngle: 1, lensCorrection: { distortion: 3, vignette: -2, tcaR: 0.5, tcaB: -0.5 }, lensProfileId: null, manualLensOverride: false })],
    ["applyEdit", 1000, MIT_MASKEN],
    ["set", 1100, "exposure", -1],
    ["tick", 1350],
    ["undo", 1400],
    ["redo", 1410],
  ],
  // Neues Bild mit laufendem Schub: Schub verworfen, Verlauf leer.
  neues_bild_mit_pending: [
    ["set", 0, "exposure", 1],
    ["tick", 250],
    ["set", 300, "contrast", 0.5],
    ["newImage", 400],
    ["tick", 1000],
    ["undo", 1100],
  ],
  // Undo/Redo-Ketten, redo nach neuem Schub ist No-Op, undo mitten im Schub.
  undo_redo_ketten: [
    ["set", 0, "exposure", 1],
    ["set", 300, "contrast", 0.5],
    ["hsl", 600, "hue", "orange", 0.2],
    ["tick", 850],
    ["undo", 900],
    ["undo", 910],
    ["redo", 920],
    ["set", 930, "saturation", 0.4],
    ["redo", 940],
    ["undo", 950],
    ["undo", 960],
    ["redo", 970],
    ["redo", 980],
    ["curveAdd", 990, 0.3, 0.4],
    ["undo", 1000],
    ["undo", 1010],
    ["undo", 1020],
    ["undo", 1030],
    ["redo", 1040],
  ],
};

export function cases(): Case[] {
  const out: Case[] = [{ fn: "grundstand", name: "grundstand", input: {}, output: grundstand() }];
  for (const [name, steps] of Object.entries(SCRIPTS)) {
    out.push({ fn: "editorScript", name, input: { steps }, output: play(steps) });
  }
  return out;
}
