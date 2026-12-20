import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { afterEach, beforeEach, describe, expect, it } from "vitest";

const SKRIPT = join(import.meta.dirname, "..", "scripts", "check-releases.mjs");

const DATEIEN = [
  { platform: "linux", kind: "appimage", name: "Lumen-0.1.0-x86_64.AppImage", inhalt: "app-image" },
  { platform: "linux", kind: "deb", name: "lumen_0.1.0_amd64.deb", inhalt: "debian" },
  { platform: "windows", kind: "nsis", name: "Lumen-0.1.0-setup.exe", inhalt: "setup" },
];

let ordner = "";

function schreibeOrdner(manipuliere?: (files: Record<string, unknown>[]) => void): string {
  const files = DATEIEN.map((d) => {
    writeFileSync(join(ordner, d.name), d.inhalt);
    return {
      platform: d.platform,
      kind: d.kind,
      name: d.name,
      size: Buffer.byteLength(d.inhalt),
      sha256: createHash("sha256").update(d.inhalt).digest("hex"),
    };
  });
  manipuliere?.(files);
  const pfad = join(ordner, "releases.json");
  writeFileSync(pfad, JSON.stringify({ version: "0.1.0", date: "2026-12-20", files }));
  return pfad;
}

function lauf(json: string): number {
  try {
    execFileSync("node", [SKRIPT, json, ordner], { stdio: "pipe" });
    return 0;
  } catch (e) {
    return (e as { status?: number }).status ?? -1;
  }
}

beforeEach(() => {
  ordner = mkdtempSync(join(tmpdir(), "check-releases-"));
});
afterEach(() => {
  rmSync(ordner, { recursive: true, force: true });
});

describe("check-releases.mjs", () => {
  it("gueltige Ablage ergibt Exit 0", () => {
    expect(lauf(schreibeOrdner())).toBe(0);
  });

  it("falsche Groesse ergibt Exit ungleich 0", () => {
    const j = schreibeOrdner((f) => {
      f[1]!.size = 999;
    });
    expect(lauf(j)).not.toBe(0);
  });

  it("falsche Pruefsumme ergibt Exit ungleich 0", () => {
    const j = schreibeOrdner((f) => {
      f[0]!.sha256 = "0".repeat(64);
    });
    expect(lauf(j)).not.toBe(0);
  });

  it("fehlende Datei ergibt Exit ungleich 0", () => {
    const j = schreibeOrdner();
    rmSync(join(ordner, "lumen_0.1.0_amd64.deb"));
    expect(lauf(j)).not.toBe(0);
  });

  it("ungueltiges JSON ergibt Exit ungleich 0", () => {
    const pfad = join(ordner, "releases.json");
    writeFileSync(pfad, "{ kaputt");
    expect(lauf(pfad)).not.toBe(0);
  });

  it("vom Parser abgelehnte Datei ergibt Exit ungleich 0", () => {
    const j = schreibeOrdner((f) => {
      f[0]!.sha256 = "ABC";
    });
    expect(lauf(j)).not.toBe(0);
  });
});
