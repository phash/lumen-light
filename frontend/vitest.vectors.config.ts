import { defineConfig } from "vitest/config";

// Eigene Konfiguration fuer den Referenzvektor-Export (Node statt jsdom, ohne
// test-setup), damit `pnpm test` den Exporter nicht mitlaufen laesst.
export default defineConfig({
  test: {
    environment: "node",
    globals: false,
    include: ["scripts/vectors/run.vectors.ts"],
  },
});
