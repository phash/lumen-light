/**
 * Adjustment-Definitionen — Single Source of Truth fuer Slider-UI und
 * Shader-Uniforms im Frontend. Synchron mit
 * backend/schemas/adjustments.schema.json (Backend-Schema-Sync-Test
 * verhindert Drift).
 */

export type AdjustmentKey =
  | "exposure"
  | "contrast"
  | "highlights"
  | "shadows"
  | "whites"
  | "blacks"
  | "temperature"
  | "tint"
  | "vibrance"
  | "saturation"
  | "sharpness"
  | "noiseReduction"
  | "highlightRecovery"
  | "localContrast";

/** N5: Regler, die nur die Desktop-App rendert. Optional im Wire-Typ (alte
 *  Edit-States/Presets bleiben gueltig), nie in `ADJUSTMENTS` (`webgl.ts`
 *  sucht sonst Uniforms, die es nicht gibt). */
export type DesktopAdjustmentKey = "noiseReductionColor" | "noiseReductionDetail";

export type ScalarAdjustments = Record<AdjustmentKey, number>;

// HSL: 8 Farbtonbereiche x 3 Achsen, Single Source of Truth fuer Backend +
// Shader. Reihenfolge muss mit HSL_CENTERS in shaders.ts und mit
// app.schemas.HSL_CHANNEL_NAMES uebereinstimmen.
export const HSL_CHANNELS = [
  "red",
  "orange",
  "yellow",
  "green",
  "aqua",
  "blue",
  "violet",
  "magenta",
] as const;

export type HslChannel = (typeof HSL_CHANNELS)[number];
export type HslAxis = "hue" | "saturation" | "luminance";

// HSL-Shader-Konstanten — Single-Source-of-Truth. Der GLSL-Shader hat
// dieselben Werte als `const float`-Literale; Sync-Test deckt das
// per Regex-Match ab.
export const HSL_SIGMA = 0.05;
export const HSL_HUE_GAIN = 0.1;
export const HSL_LUM_GAIN = 0.3;

// Local-Contrast-Shader-Konstante (Phase G2). Multiplikator zwischen
// Slider-Wert und tatsaechlich angewandter Unsharp-Verstaerkung. Sync-Test
// pinned das gegen den GLSL-Literal-Wert in shaders.ts.
export const LOCAL_CONTRAST_GAIN = 0.8;

export interface HslAdjustments {
  readonly hue: Record<HslChannel, number>;
  readonly saturation: Record<HslChannel, number>;
  readonly luminance: Record<HslChannel, number>;
}

export interface ToneCurvePoint {
  readonly x: number;
  readonly y: number;
}

export interface ToneCurve {
  // 2..8 Stuetzpunkte, sortiert nach x. Wireformat camelCase wegen
  // Backend-Konvention (siehe schemas.py: toneCurve).
  readonly points: ReadonlyArray<ToneCurvePoint>;
}

export const TONE_CURVE_MIN_POINTS = 2;
export const TONE_CURVE_MAX_POINTS = 8;

// H1: Prozessversion der Ton-Pipeline. 1 = Display-Raum (bis Phase G),
// 2 = szenenbezogen (linear + Schulter). Kein Slider — eigenes Feld wie
// hsl/toneCurve, damit es nicht in ADJUSTMENTS auftaucht.
export type ProcessVersion = 1 | 2;

/** Version fuer neue Bilder und "Alles zuruecksetzen". */
export const CURRENT_PROCESS_VERSION: ProcessVersion = 2;
/** Version gespeicherter Daten ohne Feld (vor H1). */
export const LEGACY_PROCESS_VERSION: ProcessVersion = 1;

/** Edit-State lesen: fehlt die Version (oder ist sie unbekannt), wurde
 *  das Bild vor H1 bearbeitet -> PV1, exakt der alte Look. */
export function normalizeProcessVersion(value: unknown): ProcessVersion {
  return value === 2 ? 2 : LEGACY_PROCESS_VERSION;
}

/** Preset/Profil lesen (Lightroom-Semantik): nur eine explizite Version
 *  zaehlt. undefined = nicht gesetzt -> beim Anwenden bleibt die Version
 *  des Bildes unangetastet. */
export function explicitProcessVersion(value: unknown): ProcessVersion | undefined {
  return value === 1 || value === 2 ? value : undefined;
}

export type Adjustments = ScalarAdjustments & {
  // N5: nur Desktop; fehlend = Standard (0 bzw. 0.5).
  readonly noiseReductionColor?: number;
  readonly noiseReductionDetail?: number;
  readonly processVersion: ProcessVersion;
  // null = HSL inaktiv (Speicher-Optimierung im Backend-JSONB).
  readonly hsl: HslAdjustments | null;
  // null = Tonkurve = Identitaet.
  readonly toneCurve: ToneCurve | null;
};

export type AdjustmentGroup = "Licht" | "Farbe" | "Detail";

export interface AdjustmentDefinition<K extends string = AdjustmentKey> {
  readonly key: K;
  readonly label: string;
  readonly group: AdjustmentGroup;
  readonly min: number;
  readonly max: number;
  readonly step: number;
  readonly default: number;
  /** Erklaerender Tooltip — wird im Slider als title-Attribut gesetzt
   *  und beim Hover gezeigt. Hilft Hobby-Fotografen mit Fachbegriffen. */
  readonly tooltip: string;
}

export const ADJUSTMENTS: ReadonlyArray<AdjustmentDefinition> = [
  { key: "exposure",    label: "Belichtung", group: "Licht", min: -5, max: 5, step: 0.01, default: 0,
    tooltip: "Globale Helligkeit in Blendenstufen. +1 = doppelt so hell." },
  { key: "contrast",    label: "Kontrast",   group: "Licht", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Spreizt Hell-Dunkel-Unterschiede um die Mitte. Negativ = flacher." },
  { key: "highlights",  label: "Lichter",    group: "Licht", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Korrigiert nur die hellen Bildbereiche. Negativ rettet überbelichtete Wolken/Haut." },
  { key: "shadows",     label: "Tiefen",     group: "Licht", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Korrigiert nur die dunklen Bildbereiche. Positiv hellt Schatten auf, ohne das Bild flach zu machen." },
  { key: "whites",      label: "Weiß",       group: "Licht", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Setzt den hellsten Punkt. Negativ verhindert Clip in den Lichtern." },
  { key: "blacks",      label: "Schwarz",    group: "Licht", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Setzt den dunkelsten Punkt. Negativ verstärkt tiefes Schwarz." },
  { key: "highlightRecovery", label: "Lichter retten", group: "Licht", min: 0, max: 1, step: 0.01, default: 0,
    tooltip: "Rettet ausgebrannte Bereiche, indem geclippte Farbkanäle auf den Mittelwert der unclipped Kanäle gezogen werden. Entfernt Magenta-Cast in der Sonne. (RawTherapee-Blend-Modus inspiriert.)" },
  { key: "temperature", label: "Temperatur", group: "Farbe", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Weißabgleich blau↔gelb. Positiv = wärmer." },
  { key: "tint",        label: "Tönung",     group: "Farbe", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Weißabgleich grün↔magenta. Korrigiert Farbstich bei Mischlicht." },
  { key: "vibrance",    label: "Dynamik",    group: "Farbe", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Sättigung, die schon-bunte Bereiche und Hauttöne schont. Sicherer als Sättigung." },
  { key: "saturation",  label: "Sättigung",  group: "Farbe", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Globale Farbintensität. Schnell übertrieben — mit Dynamik kombinieren." },
  { key: "sharpness",      label: "Schärfen",   group: "Detail", min: 0, max: 1, step: 0.01, default: 0,
    tooltip: "Unsharp-Mask. Hebt Kanten an. Mit Bedacht — Halos bei zu viel." },
  { key: "noiseReduction", label: "Rauschen",   group: "Detail", min: 0, max: 1, step: 0.01, default: 0,
    tooltip: "Bilateral-Filter glättet Rauschen, schont Kanten. Gut für ISO-hohe Aufnahmen." },
  { key: "localContrast",  label: "Klarheit",   group: "Detail", min: -1, max: 1, step: 0.01, default: 0,
    tooltip: "Mid-Frequenz-Kontrast. Positiv hebt Hauttextur und Wolkenstruktur, negativ glättet (Soft-Look). RawTherapee-Clarity-äquivalent." },
] as const;

/** N5: die zwei Desktop-Regler (Gruppe "Detail"). Das Web rendert sie nicht. */
export const DESKTOP_ADJUSTMENTS: ReadonlyArray<AdjustmentDefinition<DesktopAdjustmentKey>> = [
  { key: "noiseReductionColor",  label: "Farbe",  group: "Detail", min: 0, max: 1, step: 0.01, default: 0,
    tooltip: "Entfernt Farbrauschen (bunte Flecken), ohne Kanten zu verschmieren." },
  { key: "noiseReductionDetail", label: "Detail", group: "Detail", min: 0, max: 1, step: 0.01, default: 0.5,
    tooltip: "Schützt feine Strukturen beim Luminanz-Entrauschen. Höher = mehr Detail, aber auch mehr Restrauschen. Wirkt nur mit Luminanz über 0." },
] as const;

type AnyAdjustmentKey = AdjustmentKey | DesktopAdjustmentKey;

const ADJUSTMENT_BY_KEY: ReadonlyMap<AnyAdjustmentKey, AdjustmentDefinition<AnyAdjustmentKey>> = new Map<
  AnyAdjustmentKey,
  AdjustmentDefinition<AnyAdjustmentKey>
>([...ADJUSTMENTS, ...DESKTOP_ADJUSTMENTS].map((a) => [a.key, a]));

export function getAdjustment(key: AnyAdjustmentKey): AdjustmentDefinition<AnyAdjustmentKey> {
  const def = ADJUSTMENT_BY_KEY.get(key);
  if (!def) throw new Error(`Unbekanntes Adjustment: ${key}`);
  return def;
}

export function defaultAdjustments(): Adjustments {
  const result = {} as Record<AdjustmentKey, number>;
  for (const a of ADJUSTMENTS) {
    result[a.key] = a.default;
  }
  const desktop = {} as Record<DesktopAdjustmentKey, number>;
  for (const a of DESKTOP_ADJUSTMENTS) {
    desktop[a.key] = a.default;
  }
  return {
    ...result,
    ...desktop,
    processVersion: CURRENT_PROCESS_VERSION,
    hsl: null,
    toneCurve: null,
  };
}

export function defaultToneCurve(): ToneCurve {
  return {
    points: [
      { x: 0, y: 0 },
      { x: 1, y: 1 },
    ],
  };
}

export function isToneCurveIdentity(curve: ToneCurve | null): boolean {
  if (curve === null) return true;
  if (curve.points.length !== 2) return false;
  const [a, b] = curve.points;
  if (!a || !b) return false;
  return (
    Math.abs(a.x - 0) < 1e-4 &&
    Math.abs(a.y - 0) < 1e-4 &&
    Math.abs(b.x - 1) < 1e-4 &&
    Math.abs(b.y - 1) < 1e-4
  );
}

export function defaultHslAdjustments(): HslAdjustments {
  const make = (): Record<HslChannel, number> => {
    const o = {} as Record<HslChannel, number>;
    for (const ch of HSL_CHANNELS) o[ch] = 0;
    return o;
  };
  return { hue: make(), saturation: make(), luminance: make() };
}

export function isHslNeutral(hsl: HslAdjustments | null): boolean {
  if (hsl === null) return true;
  for (const axis of ["hue", "saturation", "luminance"] as const) {
    for (const ch of HSL_CHANNELS) {
      if (Math.abs(hsl[axis][ch]) > 1e-4) return false;
    }
  }
  return true;
}

export function clampAdjustment(key: AnyAdjustmentKey, value: number): number {
  const def = getAdjustment(key);
  if (Number.isNaN(value)) return def.default;
  return Math.max(def.min, Math.min(def.max, value));
}

export function isAtDefault(key: AnyAdjustmentKey, value: number): boolean {
  return Math.abs(value - getAdjustment(key).default) < 1e-4;
}

export function formatAdjustmentValue(key: AnyAdjustmentKey, value: number): string {
  if (key === "exposure") {
    return (value >= 0 ? "+" : "") + value.toFixed(2);
  }
  return Math.round(value * 100).toString();
}

export function adjustmentsByGroup(): ReadonlyMap<AdjustmentGroup, ReadonlyArray<AdjustmentDefinition>> {
  const map = new Map<AdjustmentGroup, AdjustmentDefinition[]>();
  for (const a of ADJUSTMENTS) {
    const list = map.get(a.group) ?? [];
    list.push(a);
    map.set(a.group, list);
  }
  return map;
}
