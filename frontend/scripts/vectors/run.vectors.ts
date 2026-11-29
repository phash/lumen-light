// Ein vitest-Lauf exportiert alle Module unter scripts/vectors/ (export function cases()).
// Aufruf: pnpm vectors (schreiben) bzw. LUMEN_VECTORS_CHECK=1 pnpm vectors (Drift-Pruefung).
import { expect, test } from "vitest";

import { type Case, writeFixture } from "./encode";

type VectorModule = { cases: () => Case[] };

const modules = import.meta.glob<VectorModule>(["./*.ts", "!./run.vectors.ts", "!./encode.ts"], {
  eager: true,
});

test("Referenzvektoren", () => {
  const entries = Object.entries(modules).sort(([a], [b]) => a.localeCompare(b));
  expect(entries.length).toBeGreaterThan(0);
  for (const [path, mod] of entries) {
    const module = path.replace(/^\.\//, "").replace(/\.ts$/, "");
    writeFixture(module, mod.cases());
  }
});
