import { describe, expect, it } from "vitest";

import { parseReleases } from "../src/download/releases";

// Gleiche Vektoren wie der Rust-Test (schemas/fixtures/releases/README.md).
const VECTORS = import.meta.glob<unknown>("../../schemas/fixtures/releases/*/*.json", {
  eager: true,
  import: "default",
});

const MIN_VALID = 4;
const MIN_INVALID = 12;

function group(dir: string): [string, unknown][] {
  return Object.entries(VECTORS).filter(([p]) => p.includes(`/releases/${dir}/`));
}

describe("releases.json Vektoren", () => {
  it("es gibt genug Vektoren", () => {
    expect(group("valid").length).toBeGreaterThanOrEqual(MIN_VALID);
    expect(group("invalid").length).toBeGreaterThanOrEqual(MIN_INVALID);
  });

  for (const [path, json] of group("valid")) {
    it(`gueltig: ${path}`, () => {
      expect(parseReleases(json)).not.toBeNull();
    });
  }

  for (const [path, json] of group("invalid")) {
    it(`ungueltig: ${path}`, () => {
      expect(parseReleases(json)).toBeNull();
    });
  }
});
