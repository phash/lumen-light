/**
 * Schritt-Gruppen fuer Bearbeitungs-Profile. Single Source ist
 * backend/schemas/edit-groups.json (das Backend liest dieselbe Datei zur
 * Laufzeit). Hier wird sie beim Build importiert — der Vite-Build-Context
 * ist das Repo-Root, daher ist der Cross-Pfad-Import zulaessig (gleiches
 * Muster wie lensProfile.ts mit infra/lensfun/profiles.json).
 */
import type { ImageEditState } from "../api/client";
import {
  ADJUSTMENTS,
  type AdjustmentKey,
  DESKTOP_ADJUSTMENTS,
  type DesktopAdjustmentKey,
  explicitProcessVersion,
  getAdjustment,
} from "./adjustments";
import groupsData from "../../../backend/schemas/edit-groups.json";

export interface EditGroup {
  readonly key: string;
  readonly label: string;
  readonly fields: ReadonlyArray<string>;
  readonly defaultEnabled: boolean;
}

export const GROUPS = groupsData as ReadonlyArray<EditGroup>;

export function defaultEnabledGroups(): Set<string> {
  return new Set(GROUPS.filter((g) => g.defaultEnabled).map((g) => g.key));
}

// Skalare Regler (Web + Desktop): fehlen sie im Profil, gilt ihr Standardwert.
const SCALAR_KEYS: ReadonlySet<string> = new Set<string>(
  [...ADJUSTMENTS, ...DESKTOP_ADJUSTMENTS].map((a) => a.key),
);

const TOPLEVEL_GEOMETRY = new Set([
  "crop",
  "straightenAngle",
  "lensCorrection",
  "lensProfileId",
  "manualLensOverride",
]);

/**
 * Baut einen neuen Edit-State: startet vom `base` des Bildes und
 * ueberschreibt fuer jede angehakte Gruppe deren Felder aus `profile`.
 * Nicht-angehakte Gruppen bleiben unveraendert. Reine Funktion.
 */
export function mergeGroups(
  base: ImageEditState,
  profile: ImageEditState,
  enabled: ReadonlySet<string>,
): ImageEditState {
  const adjustments = { ...base.adjustments };
  const next: ImageEditState = {
    adjustments,
    masks: base.masks,
    crop: base.crop,
    straightenAngle: base.straightenAngle,
    lensCorrection: base.lensCorrection,
    lensProfileId: base.lensProfileId,
    manualLensOverride: base.manualLensOverride,
  };
  for (const group of GROUPS) {
    if (!enabled.has(group.key)) continue;
    for (const field of group.fields) {
      if (field === "masks") {
        next.masks = profile.masks;
      } else if (TOPLEVEL_GEOMETRY.has(field)) {
        // Top-Level-Geometrie-Feld
        (next as unknown as Record<string, unknown>)[field] =
          (profile as unknown as Record<string, unknown>)[field];
      } else if (field === "processVersion") {
        // H1 (Lightroom-Semantik): nur ein Profil mit expliziter Version
        // setzt sie. Ohne Feld/null bleibt die Version des Bildes.
        const version = explicitProcessVersion(profile.adjustments.processVersion);
        if (version !== undefined) adjustments.processVersion = version;
      } else {
        // Adjustment-Skalar, hsl oder toneCurve. N5: ein Skalar, der im
        // Profil fehlt (alte Presets ohne Desktop-Felder), wird sein
        // Standardwert (wie Rust mit serde-Default).
        const value = (profile.adjustments as unknown as Record<string, unknown>)[field];
        (adjustments as unknown as Record<string, unknown>)[field] =
          value === undefined && SCALAR_KEYS.has(field)
            ? getAdjustment(field as AdjustmentKey | DesktopAdjustmentKey).default
            : value;
      }
    }
  }
  return next;
}
