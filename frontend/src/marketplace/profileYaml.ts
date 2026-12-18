/**
 * YAML-Serialisierung fuer Bearbeitungs-Profile im Format `lumenProfile: 1`
 * (aus dem frueheren Web-Editor uebernommen, src/editor/profileYaml.ts).
 * Die Desktop-App importiert genau dieses Format. Das Web schreibt nur noch,
 * es liest kein YAML mehr.
 */
import { stringify } from "yaml";

const PROFILE_VERSION = 1;

export interface ProfileFile {
  name: string;
  adjustments: Record<string, unknown>;
  masks: unknown[];
  geometry?: unknown;
}

export function serializeProfileYaml(p: ProfileFile): string {
  return stringify({
    lumenProfile: PROFILE_VERSION,
    name: p.name,
    adjustments: p.adjustments,
    masks: p.masks,
    geometry: p.geometry ?? null,
  });
}
