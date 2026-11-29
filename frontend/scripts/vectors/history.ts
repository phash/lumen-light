// Referenzvektoren fuer frontend/src/editor/history.ts samt der Verlaufslogik in
// store.ts (pushPast mit MAX_HISTORY, undo/redo mit Flush vorab,
// resetForNewImage verwirft den laufenden Burst).
// Rust-Gegenstueck: desktop/crates/lumen-core/src/history.rs.
//
// Jedes Skript ist eine Befehlsfolge mit Zeitstempel in ms, gespielt unter
// vi.useFakeTimers() gegen den echten Store. Der Zustand ist nur
// adjustments.exposure (setAdjustment = Snapshot vor der Aenderung + Wert setzen).
// Vor jedem Schritt laeuft die Uhr auf dessen t (faellige Timer feuern); in Rust
// entspricht das tick(t) vor jedem Befehl, wie es die App pro Frame aufruft.
// Schritt-Kodierung (Arrays, damit die Fixture klein bleibt):
//   ["capture", t, s]  setAdjustment("exposure", s) zur Zeit t
//   ["tick", t]        nur die Uhr auf t stellen (Timer feuern)
//   ["undo", t] / ["redo", t]
//   ["flush", t]       Burst sofort committen. Der Store hat kein oeffentliches
//                      flush; redo() ist flushPending + No-Op, solange ein Burst
//                      laeuft oder future leer ist. Nur dann ist der Schritt erlaubt.
//   ["clear", t]       resetForNewImage() (Burst verwerfen, past/future leeren, exposure 0)
// Ausgabe je Schritt: [past.length, future.length, exposure, extra] mit
//   extra = committed (bool) bei tick, wiederhergestellte exposure oder null bei
//   undo/redo, sonst null.
import { vi } from "vitest";

import { MAX_HISTORY } from "../../src/editor/history";
import { useEditorStore } from "../../src/editor/store";
import { type Case, encodeNum } from "./encode";

type Step =
  | ["capture", number, number]
  | ["tick", number]
  | ["undo", number]
  | ["redo", number]
  | ["flush", number]
  | ["clear", number];

type Out = [number, number, number | string, boolean | number | string | null];

function play(steps: Step[]): Out[] {
  const store = () => useEditorStore.getState();
  vi.useFakeTimers();
  try {
    store().resetForNewImage();
    let now = 0;
    const out: Out[] = [];
    for (const step of steps) {
      const t = step[1];
      if (t < now) throw new Error(`Zeit laeuft rueckwaerts: ${t} < ${now}`);
      const pendingBefore = vi.getTimerCount() > 0;
      vi.advanceTimersByTime(t - now);
      now = t;
      let extra: Out[3] = null;
      const adjBefore = store().adjustments;
      switch (step[0]) {
        case "capture":
          store().setAdjustment("exposure", step[2]);
          break;
        case "tick":
          extra = pendingBefore && vi.getTimerCount() === 0;
          break;
        case "undo":
        case "redo": {
          if (step[0] === "undo") store().undo();
          else store().redo();
          // undo/redo setzen adjustments auf das Objekt aus einer Snapshot-Kopie;
          // ein No-Op laesst die Identitaet stehen.
          const s = store();
          extra = s.adjustments !== adjBefore ? encodeNum(s.adjustments.exposure) : null;
          break;
        }
        case "flush": {
          const s = store();
          if (!(vi.getTimerCount() > 0 || s.future.length === 0)) {
            throw new Error("flush nur mit laufendem Burst oder leerem future");
          }
          s.redo();
          if (store().adjustments !== adjBefore) throw new Error("flush hat redo ausgefuehrt");
          break;
        }
        case "clear":
          store().resetForNewImage();
          break;
      }
      const s = store();
      out.push([s.past.length, s.future.length, encodeNum(s.adjustments.exposure), extra]);
    }
    return out;
  } finally {
    store().resetForNewImage();
    vi.useRealTimers();
  }
}

// n Aenderungen im Abstand von 300 ms: die Uhr vor jedem Schritt feuert den
// Timer der vorigen, ein Tick nach der letzten committet auch sie.
function commits(n: number, t0: number, value: (i: number) => number): Step[] {
  const steps: Step[] = [];
  for (let i = 0; i < n; i++) steps.push(["capture", t0 + i * 300, value(i)]);
  steps.push(["tick", t0 + (n - 1) * 300 + 250]);
  return steps;
}

function repeat(op: "undo" | "redo", n: number, t0: number): Step[] {
  return Array.from({ length: n }, (_, i): Step => [op, t0 + i]);
}

const SCRIPTS: Record<string, Step[]> = {
  leer: [
    ["undo", 0],
    ["redo", 0],
    ["flush", 0],
    ["tick", 1000],
  ],
  // Frist genau 250 ms nach dem Aufruf: 249 noch nicht, 250 committet.
  einzelne_aenderung: [
    ["capture", 0, 1.5],
    ["tick", 249],
    ["tick", 250],
    ["tick", 251],
    ["undo", 300],
    ["redo", 301],
    ["undo", 302],
    ["undo", 303],
  ],
  // Fuenf Aufrufe im Burst: ein Eintrag, undo geht vor den Burst (0, nicht 0.4).
  burst_fuenf: [
    ["capture", 0, 0.1],
    ["capture", 10, 0.2],
    ["capture", 20, 0.3],
    ["capture", 30, 0.4],
    ["capture", 40, 0.5],
    ["tick", 289],
    ["tick", 290],
    ["undo", 300],
    ["redo", 310],
  ],
  // Gleitendes Fenster ohne Hoechstwartezeit: 0, 200, 449 committet erst bei 699.
  gleitendes_fenster: [
    ["capture", 0, 0.1],
    ["tick", 200],
    ["capture", 200, 0.2],
    ["tick", 449],
    ["capture", 449, 0.3],
    ["tick", 698],
    ["tick", 699],
    ["undo", 700],
  ],
  // Cmd+Z mitten im Burst: erst committen, dann zurueck; der Timer feuert danach nicht mehr.
  undo_waehrend_entprellung: [
    ["capture", 0, 0.7],
    ["tick", 300],
    ["capture", 400, 1.2],
    ["capture", 500, 1.4],
    ["undo", 600],
    ["tick", 1000],
    ["undo", 1100],
    ["redo", 1200],
    ["redo", 1300],
  ],
  // redo mit laufendem Burst: der Burst landet in past, future wird leer, redo ist No-Op.
  redo_waehrend_entprellung: [
    ["capture", 0, 0.5],
    ["tick", 250],
    ["capture", 300, 0.8],
    ["tick", 550],
    ["undo", 600],
    ["undo", 610],
    ["capture", 700, -0.3],
    ["redo", 800],
    ["tick", 2000],
    ["redo", 2100],
    ["undo", 2200],
  ],
  // Neue Aenderung nach undo leert future.
  neue_aenderung_leert_future: [
    ...commits(3, 0, (i) => (i + 1) * 0.25),
    ["undo", 1000],
    ["undo", 1010],
    ["capture", 1100, -1],
    ["tick", 1349],
    ["tick", 1350],
    ["redo", 1400],
    ["undo", 1500],
    ["undo", 1510],
    ["undo", 1520],
  ],
  // Auch ein Wert ohne Aenderung erzeugt einen Eintrag (setAdjustment snapshottet immer).
  gleicher_wert: [
    ["capture", 0, 0],
    ["tick", 250],
    ["capture", 300, 0],
    ["flush", 310],
    ["flush", 320],
    ["undo", 330],
    ["undo", 340],
    ["undo", 350],
  ],
  // 60 Aenderungen: past bleibt bei 50, die aeltesten 10 fallen weg (undo endet bei 0.1).
  // Danach 51 undo und 51 redo: redo nach der Kappe (Ueberlauf-Eigenheit, Ruling 10).
  sechzig_aenderungen: [
    ...commits(60, 0, (i) => (i + 1) / 100),
    ...repeat("undo", 51, 20000),
    ...repeat("redo", 51, 21000),
    ["capture", 22000, 2],
    ["tick", 22250],
  ],
  // Kappe mit laufendem Burst als 51. Eintrag beim undo.
  kappe_mit_burst: [
    ...commits(50, 0, (i) => -(i + 1) / 20),
    ["capture", 20000, 3],
    ["undo", 20100],
    ["undo", 20200],
    ["redo", 20300],
    ["redo", 20400],
    ["redo", 20500],
  ],
  // resetForNewImage verwirft den Burst, ohne ihn zu committen.
  leeren_verwirft_burst: [
    ...commits(2, 0, (i) => i + 1),
    ["capture", 1000, 4],
    ["clear", 1100],
    ["tick", 5000],
    ["undo", 5100],
    ["capture", 5200, 0.9],
    ["clear", 5300],
    ["capture", 5400, 1.1],
    ["tick", 5650],
    ["undo", 5700],
  ],
  // Gemischt: flush mitten im Burst, Bursts direkt hintereinander, undo/redo-Ketten.
  gemischt: [
    ["capture", 0, 0.2],
    ["capture", 100, 0.3],
    ["flush", 150],
    ["capture", 160, 0.4],
    ["tick", 410],
    ["capture", 410, 0.6],
    ["capture", 600, 0.65],
    ["tick", 850],
    ["undo", 900],
    ["undo", 910],
    ["undo", 920],
    ["redo", 930],
    ["capture", 940, -2],
    ["undo", 950],
    ["redo", 960],
    ["redo", 970],
    ["undo", 980],
    ["undo", 990],
    ["undo", 1000],
    ["undo", 1010],
    ["tick", 5000],
  ],
};

export function cases(): Case[] {
  const out: Case[] = [{ fn: "constants", name: "konstanten", input: {}, output: { MAX_HISTORY } }];
  // DEBOUNCE_MS ist in history.ts privat; die Skripte pinnen ihn ueber die Ticks bei 249/250.
  for (const [name, steps] of Object.entries(SCRIPTS)) {
    out.push({ fn: "historyScript", name, input: { steps }, output: play(steps) });
  }
  return out;
}
