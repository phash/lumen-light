/**
 * Drift-Detector fuer infra/caddy (Security-Audit 2026-11):
 * - lumen.caddyfile setzt die Security-Header selbst (Block zwischen den
 *   BEGIN/END-Markern) und der Block ist textgleich mit dem Referenz-Snippet
 *   security_headers.snippet.caddy. Kein `import security_headers` mehr —
 *   das globale Snippet im Cluster-Caddyfile war unbemerkt abgedriftet
 *   (X-Frame-Options SAMEORIGIN, geolocation=(self)).
 * - App-CSP: kein Fremd-Script (B-2), keine Google-/Kaggle-Hosts fuer das
 *   Face-Modell (selbst gehostet unter /models/). Seit N9 (Web ohne Editor,
 *   ohne Garage) kein 'wasm-unsafe-eval', keine blob:-Worker/-Medien und
 *   kein S3-Pfad mehr.
 * - check-live-headers.sh prueft die App-CSP live gegen lumen.caddyfile.
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { describe, expect, it } from "vitest";

const CADDY_DIR = resolve(process.cwd(), "../infra/caddy");
const LUMEN = readFileSync(resolve(CADDY_DIR, "lumen.caddyfile"), "utf8");
const SNIPPET = readFileSync(resolve(CADDY_DIR, "security_headers.snippet.caddy"), "utf8");
const LIVE_CHECK = readFileSync(resolve(CADDY_DIR, "check-live-headers.sh"), "utf8");

/** Header-Zeilen zwischen den Markern, ohne Kommentare/Einrueckung. */
function headerBlock(text: string): string[] {
  const m = text.match(/# BEGIN security_headers\n([\s\S]*?)# END security_headers/);
  if (!m) return [];
  return m[1]!
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l !== "" && !l.startsWith("#"));
}

function appCsp(): string {
  const m = LUMEN.match(/Content-Security-Policy "(default-src 'self';[^"]*)"/);
  return m?.[1] ?? "";
}

function directive(csp: string, name: string): string[] {
  const part = csp
    .split(";")
    .map((d) => d.trim())
    .find((d) => d.startsWith(name + " "));
  return part ? part.split(/\s+/).slice(1) : [];
}

describe("Caddy Security-Header", () => {
  it("lumen.caddyfile importiert nicht mehr das globale Snippet", () => {
    expect(LUMEN).not.toMatch(/^\s*import\s+security_headers\s*$/m);
  });

  it("Header-Block in lumen.caddyfile und Referenz-Snippet sind gleich", () => {
    const fromLumen = headerBlock(LUMEN);
    const fromSnippet = headerBlock(SNIPPET);
    expect(fromLumen.length).toBeGreaterThan(3);
    expect(fromLumen).toEqual(fromSnippet);
  });

  it("verbietet Framing und Geolocation", () => {
    const block = headerBlock(LUMEN).join("\n");
    expect(block).toContain('X-Frame-Options "DENY"');
    expect(block).toMatch(/Permissions-Policy "[^"]*geolocation=\(\)/);
    expect(block).toMatch(/Strict-Transport-Security "max-age=\d+; includeSubDomains; preload"/);
  });
});

describe("App-CSP", () => {
  it("script-src erlaubt nur die eigene Origin", () => {
    const scriptSrc = directive(appCsp(), "script-src");
    expect(scriptSrc).toEqual(["'self'"]);
  });

  it("kennt kein wasm-unsafe-eval mehr", () => {
    expect(appCsp()).not.toContain("wasm-unsafe-eval");
  });

  it("erlaubt keine blob:-Worker und keine blob:-Medien", () => {
    expect(directive(appCsp(), "worker-src")).not.toContain("blob:");
    expect(directive(appCsp(), "media-src")).not.toContain("blob:");
  });

  it("enthaelt keinen S3-Pfad", () => {
    expect(appCsp()).not.toMatch(/lumen-images|garage|s3/i);
  });

  it("connect-src kennt keine Google-/Kaggle-Hosts mehr", () => {
    const connect = directive(appCsp(), "connect-src").join(" ");
    expect(connect).not.toMatch(/tfhub\.dev|kaggle\.com|googleapis\.com/);
    expect(directive(appCsp(), "connect-src")).toEqual([
      "'self'",
      "https://musikersuche.org/matomo/matomo.php",
    ]);
  });

  it("img-src erlaubt bei Matomo nur den Tracker-Endpunkt", () => {
    expect(directive(appCsp(), "img-src")).toEqual([
      "'self'",
      "blob:",
      "data:",
      "https://musikersuche.org/matomo/matomo.php",
    ]);
  });

  it("behaelt die strengen Grundregeln", () => {
    const csp = appCsp();
    expect(directive(csp, "default-src")).toEqual(["'self'"]);
    expect(directive(csp, "frame-ancestors")).toEqual(["'none'"]);
    expect(directive(csp, "base-uri")).toEqual(["'self'"]);
    expect(directive(csp, "object-src")).toEqual(["'none'"]);
  });
});

describe("Caddy ohne Garage", () => {
  it("lumen.caddyfile hat keinen S3-Matcher mehr", () => {
    expect(LUMEN).not.toMatch(/@s3/);
    expect(LUMEN).not.toMatch(/lumen-images|lumen-garage/);
  });
});

describe("Live-Pruefung", () => {
  it("check-live-headers.sh vergleicht die App-CSP aus lumen.caddyfile", () => {
    expect(LIVE_CHECK).toContain("lumen.caddyfile");
    expect(LIVE_CHECK).toContain("Content-Security-Policy");
  });
});
