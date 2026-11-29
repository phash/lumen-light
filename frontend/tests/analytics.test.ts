/**
 * Security-Audit 2026-11 B-2: public/analytics.js darf den Matomo-Tracker
 * nur von der eigenen Origin laden (gepinnte Kopie unter /vendor/) und auf
 * angemeldeten App-Routen gar nicht. analytics.js ist kein Modul, sondern
 * ein klassisches Script aus public/ — der Test fuehrt den Dateiinhalt im
 * jsdom-Fenster aus.
 */
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { isUntrackedPath, UNTRACKED_PREFIXES } from "../src/analytics/trackedPaths";

const PUBLIC_DIR = resolve(process.cwd(), "public");
const ANALYTICS_SRC = readFileSync(resolve(PUBLIC_DIR, "analytics.js"), "utf8");

type Paq = unknown[][];

function runAnalyticsAt(path: string): void {
  window.history.pushState({}, "", path);
  // analytics.js haengt das Tracker-Script vor das erste <script> im Dokument.
  const anchor = document.createElement("script");
  anchor.setAttribute("data-testid", "anchor");
  document.head.appendChild(anchor);
  // Klassisches Script im globalen Fenster ausfuehren (wie der Browser).
  // eslint-disable-next-line @typescript-eslint/no-implied-eval
  const run = new Function(ANALYTICS_SRC) as () => void;
  run();
}

function injectedTrackerScripts(): HTMLScriptElement[] {
  return Array.from(document.querySelectorAll("script")).filter(
    (s) => s.getAttribute("data-testid") !== "anchor",
  );
}

function paqCommands(): string[] {
  const paq = (window as Window & { _paq?: Paq })._paq ?? [];
  return paq.map((c) => String(c[0]));
}

beforeEach(() => {
  delete (window as Window & { _paq?: Paq })._paq;
  document.head.innerHTML = "";
  document.body.innerHTML = "";
});

afterEach(() => {
  window.history.pushState({}, "", "/");
});

describe("analytics.js (Matomo-Loader)", () => {
  it.each([
    "/editor",
    "/library",
    "/library/",
    "/account",
    "/admin",
    "/callback",
    "/Library",
    "/EDITOR",
    "/Admin/feedback",
    "/%6Cibrary",
    "/%65ditor/abc",
  ])(
    "laedt auf der App-Route %s keinen Tracker",
    (path) => {
      runAnalyticsAt(path);
      expect(injectedTrackerScripts()).toHaveLength(0);
      expect(paqCommands()).not.toContain("trackPageView");
    },
  );

  it("wirft bei kaputter Prozent-Kodierung nicht und trackt den Rohpfad", () => {
    expect(() => runAnalyticsAt("/%E0%A4%A")).not.toThrow();
    expect(paqCommands()).toContain("trackPageView");
  });

  it("laedt auf oeffentlichen Seiten die selbst gehostete Kopie", () => {
    runAnalyticsAt("/datenschutz");
    const scripts = injectedTrackerScripts();
    expect(scripts).toHaveLength(1);
    const src = scripts[0]!.getAttribute("src") ?? "";
    expect(src).toMatch(/^\/vendor\/matomo-[\w.-]+\.js$/);
    expect(paqCommands()).toContain("trackPageView");
  });

  it("verweist nie auf ein fremdes Script", () => {
    expect(ANALYTICS_SRC).not.toMatch(/matomo\/matomo\.js/);
    runAnalyticsAt("/");
    for (const s of injectedTrackerScripts()) {
      expect(s.getAttribute("src")).not.toMatch(/^(https?:)?\/\//);
    }
  });

  it("setzt die SRI-Pruefsumme der vendorten Datei", () => {
    runAnalyticsAt("/");
    const script = injectedTrackerScripts()[0]!;
    const rel = script.getAttribute("src")!.replace(/^\//, "");
    const file = resolve(PUBLIC_DIR, rel);
    expect(existsSync(file)).toBe(true);
    const expected = "sha384-" + createHash("sha384").update(readFileSync(file)).digest("base64");
    expect(script.getAttribute("integrity")).toBe(expected);
  });

  it("meldet an den Tracker-Endpunkt per https", () => {
    runAnalyticsAt("/");
    const paq = (window as Window & { _paq?: Paq })._paq ?? [];
    const trackerUrl = paq.find((c) => c[0] === "setTrackerUrl")?.[1];
    expect(trackerUrl).toBe("https://musikersuche.org/matomo/matomo.php");
  });

  it("vendorte Datei traegt Quelle, Version und Abrufdatum im Kopf", () => {
    const vendored = readdirSync(resolve(PUBLIC_DIR, "vendor")).filter((f) =>
      /^matomo-.*\.js$/.test(f),
    );
    expect(vendored).toHaveLength(1);
    const head = readFileSync(resolve(PUBLIC_DIR, "vendor", vendored[0]!), "utf8").slice(0, 800);
    expect(head).toMatch(/Quelle: https:\/\/musikersuche\.org\/matomo\/matomo\.js/);
    expect(head).toMatch(/Abgerufen: \d{4}-\d{2}-\d{2}/);
    expect(head).toMatch(/sha256/i);
  });

  it("Routenliste in analytics.js und trackedPaths.ts stimmen ueberein", () => {
    for (const prefix of UNTRACKED_PREFIXES) {
      expect(ANALYTICS_SRC).toContain(`"${prefix}"`);
    }
    const listed = ANALYTICS_SRC.match(/UNTRACKED\s*=\s*\[([^\]]*)\]/)?.[1] ?? "";
    const fromJs = listed.match(/"[^"]+"/g)?.map((s) => s.slice(1, -1)) ?? [];
    expect(fromJs.sort()).toEqual([...UNTRACKED_PREFIXES].sort());
  });
});

describe("isUntrackedPath", () => {
  it("erkennt App-Routen samt Unterpfaden", () => {
    expect(isUntrackedPath("/library")).toBe(true);
    expect(isUntrackedPath("/admin/feedback")).toBe(true);
    expect(isUntrackedPath("/editor")).toBe(true);
  });

  it("prueft Gross-/Kleinschreibung unabhaengig", () => {
    expect(isUntrackedPath("/Library")).toBe(true);
    expect(isUntrackedPath("/EDITOR")).toBe(true);
    expect(isUntrackedPath("/Admin/Feedback")).toBe(true);
    expect(isUntrackedPath("/Marketplace")).toBe(false);
  });

  it("laesst oeffentliche Seiten und Praefix-Aehnliche durch", () => {
    expect(isUntrackedPath("/")).toBe(false);
    expect(isUntrackedPath("/marketplace")).toBe(false);
    expect(isUntrackedPath("/libraryX")).toBe(false);
  });

  it("dekodiert Prozent-Kodierung vor dem Vergleich", () => {
    expect(isUntrackedPath("/%6Cibrary")).toBe(true);
    expect(isUntrackedPath("/%65ditor/abc")).toBe(true);
    expect(isUntrackedPath("/%4Cibrary")).toBe(true);
  });

  it("wirft bei kaputter Prozent-Kodierung nicht", () => {
    expect(() => isUntrackedPath("/%E0%A4%A")).not.toThrow();
    expect(isUntrackedPath("/%E0%A4%A")).toBe(false);
    expect(isUntrackedPath("/library/%E0%A4%A")).toBe(true);
  });
});
