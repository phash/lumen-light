// Referenzvektoren fuer frontend/src/editor/profileYaml.ts (yaml@2.9.1).
// Rust-Gegenstueck: desktop/crates/lumen-core/src/profile_yaml.rs.
//
// Zusaetzlich die Gegenprobe "TS liest Rust" (Plan Task 12, Schritt 3): der
// Rust-Test schreibt unter LUMEN_BLESS=1 tests/fixtures/profile_yaml.rust-out.json
// (Rust-YAML der PROFILES); hier muss parseProfileYaml daraus genau das
// Eingabeprofil zurueckgeben. Fehlt die Datei, bricht nur der Pruefmodus ab.
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";

import type { Adjustments, HslAxisWire, PresetGeometryWire, PresetMask } from "../../src/api/client";
import { defaultAdjustments } from "../../src/editor/adjustments";
import { type ProfileFile, parseProfileYaml, serializeProfileYaml } from "../../src/editor/profileYaml";
import type { Case } from "./encode";

const LOCAL0 = { exposure: 0, contrast: 0, saturation: 0, temperature: 0 };

const LINEAR: PresetMask = {
  type: "linear",
  mask: { p1: { u: 0.1, v: 0.2 }, p2: { u: 0.9, v: 0.8 }, feather: 0.3 },
  localAdj: { ...LOCAL0, exposure: 0.5, temperature: -0.25 },
};

const RADIAL: PresetMask = {
  type: "radial",
  mask: { center: { u: 0.5, v: 0.4 }, rx: 0.3, ry: 0.2, feather: 0.6 },
  localAdj: { ...LOCAL0, contrast: -0.3, saturation: 0.7 },
};

const GEOMETRY: PresetGeometryWire = {
  crop: { x0: 0.1, y0: 0.05, x1: 0.9, y1: 0.95 },
  straightenAngle: 0.05,
  lensCorrection: { distortion: 0.12, vignette: -0.3, tcaR: 0.01, tcaB: -0.02 },
  lensProfileId: "nikon-z-24-70-f4",
  manualLensOverride: true,
};

function adj(over: Partial<Adjustments>): Adjustments {
  return { ...defaultAdjustments(), ...over };
}

function axis(red: number): HslAxisWire {
  return { red, orange: 0, yellow: 0.1, green: 0, aqua: 0, blue: -0.2, violet: 0, magenta: 0 };
}

// Volle Formen (alle Felder gesetzt), damit der Rust-Leser mit seinen
// Standardwerten dasselbe Objekt zurueckgibt.
export const PROFILES: Record<string, ProfileFile> = {
  leere_masken: { name: "Mein Look", adjustments: adj({ contrast: 0.3 }), masks: [] },
  linear_und_radial: {
    name: "Masken",
    adjustments: adj({ exposure: 0.4, processVersion: 2 }),
    masks: [LINEAR, RADIAL],
    geometry: null,
  },
  geometrie_gesetzt: {
    name: "Geometrie",
    adjustments: adj({ processVersion: 1, temperature: -0.2 }),
    masks: [],
    geometry: GEOMETRY,
  },
  geometrie_ohne_zuschnitt: {
    name: "Nur Objektiv",
    adjustments: adj({}),
    masks: [RADIAL],
    geometry: { ...GEOMETRY, crop: null, lensCorrection: null, lensProfileId: null, manualLensOverride: false },
  },
  pv_null_hsl_kurve: {
    name: "Ohne Version",
    adjustments: adj({
      processVersion: null,
      hsl: { hue: axis(0.3), saturation: axis(-0.4), luminance: axis(0.05) },
      toneCurve: {
        points: [
          { x: 0, y: 0.05 },
          { x: 0.25, y: 0.2 },
          { x: 0.75, y: 0.85 },
          { x: 1, y: 1 },
        ],
      },
    }),
    masks: [],
  },
  name_sonderzeichen: { name: 'Mein Look: "x" #1', adjustments: adj({}), masks: [] },
  name_umlaute: { name: "Größe – Äpfel, Öl & Übermaß", adjustments: adj({ shadows: 0.2 }), masks: [] },
  name_yes: { name: "yes", adjustments: adj({}), masks: [] },
  name_zahl: { name: "123", adjustments: adj({}), masks: [] },
  name_lang: {
    name:
      "Ein sehr langer Profilname, der deutlich über achtzig Zeichen hinausgeht und  doppelte Leerzeichen enthält ",
    adjustments: adj({}),
    masks: [],
  },
  zahlen_rand: {
    name: "Zahlen",
    adjustments: adj({
      exposure: -0,
      contrast: 1e-7,
      highlights: 0.30000000000000004,
      shadows: 5e-324,
      whites: -1,
      blacks: 1,
    }),
    masks: [],
  },
  // 1e21 liegt ausserhalb jedes Reglerbereichs: Rust liest den Wert exakt,
  // lehnt ihn aber bei der Validierung ab (Ruling 9).
  zahl_riesig: { name: "Riesig", adjustments: adj({ temperature: 1e21 }), masks: [] },
};

// Fehlerfaelle und Randfaelle fuer parseProfileYaml. Die Ausgabe ist
// {ok: ProfileFile} oder {error: Meldung}.
const HEAD = "lumenProfile: 1\nname: x\n";
const BOMB = [
  "lumenProfile: 1",
  "name: x",
  "a: &a [1,1,1,1,1,1,1,1,1]",
  "b: &b [*a,*a,*a,*a,*a,*a,*a,*a,*a]",
  "c: &c [*b,*b,*b,*b,*b,*b,*b,*b,*b]",
  "d: &d [*c,*c,*c,*c,*c,*c,*c,*c,*c]",
  "adjustments: {x: [*d,*d,*d,*d,*d,*d,*d,*d,*d]}",
].join("\n");

const PARSE_INPUTS: Record<string, string> = {
  // profile-yaml.test.ts
  falsche_version: "lumenProfile: 99\nname: x\nadjustments: {}\n",
  ohne_name: "lumenProfile: 1\nadjustments: {}\n",
  syntaxfehler: "a: [1, 2\n",
  wurzel_skalar: "42",
  wurzel_liste: "- lumenProfile: 1\n",
  anpassungen_liste: `${HEAD}adjustments: []\n`,
  masken_text: `${HEAD}adjustments: {}\nmasks: x\n`,
  ohne_masken: `${HEAD}adjustments: {}\n`,
  alias_bombe: BOMB,
  proto_schluessel: `${HEAD}adjustments:\n  __proto__: {polluted: 1}\n`,
  // Randfaelle aus der Bestandsaufnahme
  leer: "",
  tilde: "~",
  nur_kommentar: "# nur ein Kommentar\n",
  leere_liste: "[]",
  text_wurzel: "hallo",
  version_float: "lumenProfile: 1.0\nname: x\nadjustments: {}\n",
  version_text: "lumenProfile: '1'\nname: x\nadjustments: {}\n",
  version_2: "lumenProfile: 2\nname: x\nadjustments: {}\n",
  version_fehlt: "name: x\nadjustments: {}\n",
  version_hex: "lumenProfile: 0x1\nname: x\nadjustments: {}\n",
  version_null_eins: "lumenProfile: 01\nname: x\nadjustments: {}\n",
  name_leerzeichen: 'lumenProfile: 1\nname: "  "\nadjustments: {}\n',
  name_zahl_ungequotet: "lumenProfile: 1\nname: 5\nadjustments: {}\n",
  name_null: "lumenProfile: 1\nname: ~\nadjustments: {}\n",
  name_nbsp_bom: 'lumenProfile: 1\nname: "\\u00a0\\ufeff\\t"\nadjustments: {}\n',
  name_nel: 'lumenProfile: 1\nname: "\\x85"\nadjustments: {}\n',
  name_nicht_getrimmt: 'lumenProfile: 1\nname: "  Look  "\nadjustments: {}\n',
  name_yes_ungequotet: "lumenProfile: 1\nname: yes\nadjustments: {}\n",
  anpassungen_null: `${HEAD}adjustments: ~\n`,
  anpassungen_fehlen: HEAD,
  anpassungen_text: `${HEAD}adjustments: x\n`,
  pv_3: `${HEAD}adjustments: {processVersion: 3}\n`,
  pv_text: `${HEAD}adjustments: {processVersion: "2"}\n`,
  pv_2_5: `${HEAD}adjustments: {processVersion: 2.5}\n`,
  pv_null: `${HEAD}adjustments: {processVersion: null, exposure: 0.5}\n`,
  pv_1: `${HEAD}adjustments: {processVersion: 1}\n`,
  pv_float: `${HEAD}adjustments: {processVersion: 1.0}\n`,
  masken_objekt: `${HEAD}adjustments: {}\nmasks: {a: 1}\n`,
  masken_tilde: `${HEAD}adjustments: {}\nmasks: ~\n`,
  masken_zahl: `${HEAD}adjustments: {}\nmasks: 0\n`,
  pv_vor_masken: `${HEAD}adjustments: {processVersion: 7}\nmasks: x\n`,
  name_vor_anpassungen: "lumenProfile: 1\nname: ''\nadjustments: []\n",
  version_vor_name: "lumenProfile: 3\nname: ''\n",
  geometrie_null: `${HEAD}adjustments: {}\ngeometry: ~\n`,
  geometrie_zahl: `${HEAD}adjustments: {}\ngeometry: 5\n`,
  geometrie_teilweise: `${HEAD}adjustments: {}\ngeometry: {straightenAngle: 0.1}\n`,
  geometrie_yes: `${HEAD}adjustments: {}\ngeometry: {manualLensOverride: yes}\n`,
  mehrere_dokumente: `${HEAD}adjustments: {}\n---\na: 1\n`,
  doppelter_schluessel: `${HEAD}name: y\nadjustments: {}\n`,
  harmloser_alias: `${HEAD}base: &k 0.25\nadjustments: {contrast: *k, exposure: *k}\n`,
  merge_schluessel: `${HEAD}base: &b {exposure: 0.5}\nadjustments: {<<: *b}\n`,
  fremde_schluessel_oben: `${HEAD}adjustments: {}\nkommentar: hallo\nversion: 3\n`,
  flow_dokument: "{lumenProfile: 1, name: x, adjustments: {exposure: -0.5}}",
  bom_am_anfang: `\ufeff${HEAD}adjustments: {}\n`,
  tab_einrueckung: `${HEAD}adjustments:\n\texposure: 1\n`,
  zahlen_formen: `${HEAD}adjustments: {exposure: .5, contrast: -1e-1, shadows: +0.25, whites: 0x0}\n`,
  str_tag: `lumenProfile: 1\nname: !!str 3\nadjustments: {}\n`,
  // Review Focus 1: TS laesst durch (Backend haette geprueft), Rust lehnt ab.
  wert_als_text: `${HEAD}adjustments: {exposure: "0.5"}\n`,
  fremder_schluessel: `${HEAD}adjustments: {foo: 1}\n`,
  wert_nan: `${HEAD}adjustments: {exposure: .nan}\n`,
  wert_unendlich: `${HEAD}adjustments: {contrast: -.inf}\n`,
  wert_bool: `${HEAD}adjustments: {exposure: true}\n`,
  ausser_bereich: `${HEAD}adjustments: {exposure: 7}\n`,
  maske_kaputt: `${HEAD}adjustments: {}\nmasks: [{type: linear}]\n`,
  maske_typ_unbekannt: `${HEAD}adjustments: {}\nmasks: [{type: kreis, mask: {}, localAdj: {}}]\n`,
  maske_zahl: `${HEAD}adjustments: {}\nmasks: [5]\n`,
  maske_nan: `${HEAD}adjustments: {}\nmasks:\n  - type: radial\n    mask: {center: {u: .nan, v: 0.5}, rx: 0.2, ry: 0.2, feather: 0.5}\n    localAdj: {}\n`,
  fuenf_lineare_masken: `${HEAD}adjustments: {}\nmasks: [${Array(5)
    .fill("{type: linear, mask: {p1: {u: 0, v: 0}, p2: {u: 1, v: 1}, feather: 0.2}, localAdj: {}}")
    .join(", ")}]\n`,
  geometrie_ausser_bereich: `${HEAD}adjustments: {}\ngeometry: {straightenAngle: 0.5}\n`,
  hsl_falsch: `${HEAD}adjustments: {hsl: {hue: {rot: 1}}}\n`,
  kurve_ein_punkt: `${HEAD}adjustments: {toneCurve: {points: [{x: 0, y: 0}]}}\n`,
};

function parseCase(name: string, text: string): Case {
  let output: unknown;
  try {
    output = { ok: parseProfileYaml(text) };
  } catch (e) {
    output = { error: (e as Error).message };
  }
  return { fn: "parseProfileYaml", name, input: { text }, output };
}

function rustOutPath(): string {
  return fileURLToPath(
    new URL("../../../desktop/crates/lumen-core/tests/fixtures/profile_yaml.rust-out.json", import.meta.url),
  );
}

type RustOut = { generator: string; profiles: { name: string; yaml: string }[] };

// TS liest Rust: jedes Rust-YAML muss genau das Eingabeprofil ergeben
// (geometry fehlt -> null, wie serializeProfileYaml schreibt).
function checkRustOutput(): void {
  const path = rustOutPath();
  if (!existsSync(path)) {
    if (process.env.LUMEN_VECTORS_CHECK === "1") throw new Error(`fehlt: ${path}`);
    console.warn(`profile_yaml: ${path} fehlt, Gegenprobe uebersprungen (LUMEN_BLESS=1 cargo test)`);
    return;
  }
  const out = JSON.parse(readFileSync(path, "utf8")) as RustOut;
  const names = out.profiles.map((p) => p.name).sort();
  if (!isDeepStrictEqual(names, Object.keys(PROFILES).sort())) {
    throw new Error(`profile_yaml.rust-out.json veraltet: ${names.join(", ")}`);
  }
  for (const { name, yaml } of out.profiles) {
    const want = { ...PROFILES[name], geometry: PROFILES[name]?.geometry ?? null };
    const got = parseProfileYaml(yaml);
    if (!isDeepStrictEqual(got, want)) {
      throw new Error(
        `TS liest Rust-YAML ${name} anders:\n${yaml}\n${JSON.stringify(got)}\n${JSON.stringify(want)}`,
      );
    }
  }
}

export function cases(): Case[] {
  checkRustOutput();
  const out: Case[] = [];
  for (const [name, profile] of Object.entries(PROFILES)) {
    out.push({ fn: "serializeProfileYaml", name, input: { profile }, output: serializeProfileYaml(profile) });
  }
  for (const [name, text] of Object.entries(PARSE_INPUTS)) out.push(parseCase(name, text));
  return out;
}
