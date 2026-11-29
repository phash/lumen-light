/**
 * Einmal-Vormerkung eines Marketplace-Presets fuer das naechste Bild.
 *
 * Der Marketplace ist eine eigene Route: der Editor wird beim Zurueck-
 * kehren neu gemountet und jeder Bild-Load setzt den Store zurueck
 * (`resetForNewImage`). Ein direkt in den Store geschriebenes Preset ging
 * dabei verloren. Deshalb merkt sich der Marketplace das Preset hier, und
 * der Editor wendet es nach dem naechsten erfolgreichen Load (nach dem
 * gespeicherten Stand) genau einmal an.
 *
 * Modul-Variable statt localStorage: die Vormerkung soll einen Reload
 * nicht ueberleben (dann waere unklar, auf welches Bild sie gehoert).
 */
import type { MaskInstance } from "./mask";
import type { AdjustmentsInput } from "./store";

export interface PendingPreset {
  readonly name: string;
  readonly adjustments: AdjustmentsInput;
  readonly masks: ReadonlyArray<MaskInstance>;
}

let pending: PendingPreset | null = null;

export function setPendingPreset(preset: PendingPreset): void {
  pending = preset;
}

export function peekPendingPreset(): PendingPreset | null {
  return pending;
}

/** Liefert die Vormerkung und verwirft sie (einmalig). */
export function takePendingPreset(): PendingPreset | null {
  const p = pending;
  pending = null;
  return p;
}

export function clearPendingPreset(): void {
  pending = null;
}
