// Prueft das Web-YAML gegen die eingefrorenen Desktop-Vektoren
// (lumen-core liest dieses Format). Die Fixture liegt ausserhalb von
// frontend/ und ist nur fuer Tests: tsconfig.app.json (Prod-Build) schliesst
// tests/ aus.
import { describe, expect, it } from "vitest";

import fixture from "../../desktop/crates/lumen-core/tests/fixtures/profile_yaml.json";
import { type ProfileFile, serializeProfileYaml } from "../src/marketplace/profileYaml";

interface SerializeCase {
  fn: string;
  name: string;
  input: { profile: ProfileFile };
  output: string;
}

const cases = (fixture.cases as unknown as SerializeCase[]).filter(
  (c) => c.fn === "serializeProfileYaml",
);

// Vektor-Konvention (lumen-core tests/common::num): -0, NaN und Infinity
// stehen als Zeichenketten im JSON. Nur in Zahlenbereichen zurueckwandeln,
// nicht im Namen.
const SPECIAL: Record<string, number> = {
  "-0": -0,
  NaN: Number.NaN,
  Infinity: Number.POSITIVE_INFINITY,
  "-Infinity": Number.NEGATIVE_INFINITY,
};

function decodeNumbers(v: unknown): unknown {
  if (typeof v === "string") return v in SPECIAL ? SPECIAL[v] : v;
  if (Array.isArray(v)) return v.map(decodeNumbers);
  if (v !== null && typeof v === "object") {
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, decodeNumbers(x)]));
  }
  return v;
}

function decodeProfile(p: ProfileFile): ProfileFile {
  return {
    name: p.name,
    adjustments: decodeNumbers(p.adjustments) as Record<string, unknown>,
    masks: decodeNumbers(p.masks) as unknown[],
    ...(p.geometry === undefined ? {} : { geometry: decodeNumbers(p.geometry) }),
  };
}

describe("serializeProfileYaml gegen Desktop-Vektoren", () => {
  it("Fixture enthaelt die zwoelf Serialisierungsfaelle", () => {
    expect(cases).toHaveLength(12);
  });

  it.each(cases.map((c) => [c.name, c] as const))("Fall %s ist bytegleich", (_name, c) => {
    expect(serializeProfileYaml(decodeProfile(c.input.profile))).toBe(c.output);
  });
});
