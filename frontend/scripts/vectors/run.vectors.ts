// Ein vitest-Lauf exportiert alle Module unter scripts/vectors/ (export function cases()).
// Aufruf: pnpm vectors (schreiben) bzw. LUMEN_VECTORS_CHECK=1 pnpm vectors (Drift-Pruefung).
import { expect, test } from "vitest";

import { type Case, pngPixelsEqual, writeFixture, writeSidecar } from "./encode";

// sidecars(): optionale Binaer-Beilagen, geschrieben als <module>-<name>.rgba;
// Namen mit Endung ".png" (fertig kodiert, Ruling 13b) als <module>-<name>,
// verglichen ueber die Pixel statt ueber die Bytes.
type VectorModule = { cases: () => Case[]; sidecars?: () => Record<string, Uint8Array> };

const modules = import.meta.glob<VectorModule>(["./*.ts", "!./run.vectors.ts", "!./encode.ts"], {
  eager: true,
});

test("Referenzvektoren", () => {
  const entries = Object.entries(modules).sort(([a], [b]) => a.localeCompare(b));
  expect(entries.length).toBeGreaterThan(0);
  for (const [path, mod] of entries) {
    const module = path.replace(/^\.\//, "").replace(/\.ts$/, "");
    writeFixture(module, mod.cases());
    for (const [name, bytes] of Object.entries(mod.sidecars?.() ?? {})) {
      if (name.endsWith(".png")) writeSidecar(`${module}-${name}`, bytes, pngPixelsEqual);
      else writeSidecar(`${module}-${name}.rgba`, bytes);
    }
  }
});
