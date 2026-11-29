// Referenzvektoren fuer frontend/src/editor/suggestPreset.ts und genreLabel.ts.
// Rust-Gegenstuecke: desktop/crates/lumen-core/src/suggest_preset.rs und genre_label.rs.
// Ohne faceCount: der Desktop schlaegt ohne Gesichter vor (Spec).
import { ALL_GENRES, GENRE_LABEL, genreLabel } from "../../src/editor/genreLabel";
import { suggestGenre } from "../../src/editor/suggestPreset";
import type { Case } from "./encode";

// Brennweiten: Plan-Liste {null, 14, 30, 31, 85, 199, 200, 400} plus die
// Grenzen aus dem Inventar und nicht endliche Werte.
const FOCALS: readonly (number | null)[] = [
  null,
  NaN,
  -Infinity,
  -0,
  0,
  14,
  18,
  24,
  30,
  30.0001,
  31,
  49,
  49.9999,
  50,
  85,
  135,
  135.5,
  136,
  199,
  199.9999,
  200,
  300,
  400,
  Infinity,
];

type Profile = readonly [string, number, number, number, number];

const E = 1e-9;

// [Name, meanR, meanG, meanB, p500]; jede Regelgrenze einmal knapp drunter/drueber.
const PROFILES: readonly Profile[] = [
  // Faelle aus frontend/tests/suggestPreset.test.ts
  ["neutral", 0.5, 0.5, 0.5, 0.5],
  ["gruen_tiere", 0.4, 0.55, 0.4, 0.5],
  ["blaugrau_stadt", 0.45, 0.5, 0.55, 0.5],
  ["warm_landschaft", 0.5, 0.6, 0.45, 0.5],
  ["haut_portrait", 0.6, 0.55, 0.5, 0.55],
  ["gruen_natur", 0.4, 0.55, 0.4, 0.45],
  // Tiere: meanG - meanB > 0.05 (0.55 - 0.5 = 0.050000000000000044)
  ["tiere_gb_gleitkomma", 0.4, 0.55, 0.5, 0.5],
  ["tiere_gb_knapp_drueber", 0.4, 0.5 + 0.05 + E, 0.5, 0.5],
  ["tiere_gb_knapp_drunter", 0.4, 0.5 + 0.05 - E, 0.5, 0.5],
  ["tiere_g_gleich_r", 0.55, 0.55, 0.4, 0.5],
  // Stadt: meanB - meanR > 0.05 und sat < 0.15
  ["stadt_br_gleitkomma", 0.5, 0.52, 0.55, 0.5],
  ["stadt_br_knapp_drunter", 0.5, 0.52, 0.55 - E, 0.5],
  ["stadt_sat_knapp_drunter", 0.4, 0.45, 0.55 - E, 0.5],
  ["stadt_sat_knapp_drueber", 0.4, 0.45, 0.55 + E, 0.5],
  ["stadt_sat_gleitkomma", 0.4, 0.45, 0.55, 0.5],
  // Portrait: 0.35 < p500 < 0.7, meanR > meanG, meanR - meanB > 0.03
  ["portrait_p500_035", 0.6, 0.55, 0.5, 0.35],
  ["portrait_p500_knapp_drueber_035", 0.6, 0.55, 0.5, 0.3500001],
  ["portrait_p500_knapp_drunter_07", 0.6, 0.55, 0.5, 0.6999999],
  ["portrait_p500_07", 0.6, 0.55, 0.5, 0.7],
  ["portrait_rb_knapp_drueber", 0.6, 0.55, 0.6 - 0.03 - E, 0.5],
  ["portrait_rb_knapp_drunter", 0.6, 0.55, 0.6 - 0.03 + E, 0.5],
  ["portrait_r_gleich_g", 0.6, 0.6, 0.5, 0.5],
  // Natur: meanG - max(meanR, meanB) > 0.08
  ["natur_r_max_knapp_drueber", 0.45, 0.45 + 0.08 + E, 0.4, 0.5],
  ["natur_r_max_knapp_drunter", 0.45, 0.45 + 0.08 - E, 0.4, 0.5],
  ["natur_b_max_knapp_drueber", 0.4, 0.45 + 0.08 + E, 0.45, 0.5],
  ["natur_b_max_knapp_drunter", 0.4, 0.45 + 0.08 - E, 0.45, 0.5],
  // Portrait faellt durch zu Natur (G dominant, p500 im Fenster)
  ["portrait_faellt_zu_natur", 0.4, 0.6, 0.3, 0.5],
  // Nicht endliche Mittel (Review Focus 2)
  ["mittel_nan_r", NaN, 0.6, 0.3, 0.5],
  ["mittel_nan_b", 0.3, 0.5, NaN, 0.5],
  ["mittel_nan_g", 0.6, NaN, 0.3, 0.5],
  // Stadt-Bedingung ohne G erfuellt: NaN in sat muss wie Math.max durchschlagen.
  ["stadt_sat_nan", 0.45, NaN, 0.55, 0.5],
  ["p500_nan", 0.6, 0.55, 0.5, NaN],
  ["mittel_unendlich_g", 0.4, Infinity, 0.4, 0.5],
  ["mittel_minus_unendlich_r", -Infinity, 0.5, 0.6, 0.5],
  ["schwarz", 0, 0, 0, 0],
  ["weiss", 1, 1, 1, 1],
];

function suggestCases(): Case[] {
  return PROFILES.map(([name, meanR, meanG, meanB, p500]) => ({
    fn: "suggestGenre",
    name,
    input: { focalLens: FOCALS, meanR, meanG, meanB, p500 },
    output: FOCALS.map((focalLen) => suggestGenre({ focalLen, meanR, meanG, meanB, p500 })),
  }));
}

// undefined = fehlender Schluessel "value"; Prototyp-Schluessel wie "toString"
// bewusst nicht (TS liefert dort eine Funktion statt eines Strings).
const LABEL_INPUTS: readonly (readonly [string, string | null | undefined])[] = [
  ...ALL_GENRES.map((g) => [g, g] as const),
  ["unbekannt", "macro"],
  ["gross_geschrieben", "Portrait"],
  ["versal", "PORTRAIT"],
  ["mit_leerzeichen", " portrait"],
  ["umlaut", "schwarzweiß"],
  ["leer", ""],
  ["null", null],
  ["undefined", undefined],
];

function labelCases(): Case[] {
  return [
    ...LABEL_INPUTS.map(([name, value]) => ({
      fn: "genreLabel",
      name,
      input: value === undefined ? {} : { value },
      output: genreLabel(value),
    })),
    {
      fn: "genreTable",
      name: "ALL_GENRES und GENRE_LABEL",
      input: null,
      output: ALL_GENRES.map((g) => [g, GENRE_LABEL[g]]),
    },
  ];
}

export function cases(): Case[] {
  return [...suggestCases(), ...labelCases()];
}
