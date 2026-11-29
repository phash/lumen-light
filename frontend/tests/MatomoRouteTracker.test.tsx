import { act, render } from "@testing-library/react";
import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { useEffect } from "react";
import { MemoryRouter, useNavigate } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import MatomoRouteTracker from "../src/analytics/MatomoRouteTracker";

type NavFn = (to: string) => void;

function NavigateTo({ to }: { to: string }) {
  const navigate = useNavigate();
  useEffect(() => {
    void navigate(to);
  }, [navigate, to]);
  return null;
}

function NavHandle({ onReady }: { onReady: (nav: NavFn) => void }) {
  const navigate = useNavigate();
  useEffect(() => {
    onReady((to) => void navigate(to));
  }, [navigate, onReady]);
  return null;
}

function renderNavigation(from: string, to: string): unknown[][] {
  const paq: unknown[][] = [];
  window._paq = paq;
  render(
    <MemoryRouter initialEntries={[from]}>
      <MatomoRouteTracker />
      <NavigateTo to={to} />
    </MemoryRouter>,
  );
  return paq;
}

/** Rendert den Tracker und gibt eine Navigationsfunktion zurueck. */
function renderWithNav(from: string): NavFn {
  let nav: NavFn = () => undefined;
  render(
    <MemoryRouter initialEntries={[from]}>
      <MatomoRouteTracker />
      <NavHandle
        onReady={(n) => {
          nav = n;
        }}
      />
    </MemoryRouter>,
  );
  return (to) => act(() => nav(to));
}

/** Letzte setCustomRequestProcessing-Anweisung (Tracker-Stummschaltung). */
function lastProcessing(paq: unknown[][]): unknown {
  const cmds = paq.filter((c) => c[0] === "setCustomRequestProcessing");
  return cmds[cmds.length - 1]?.[1];
}

function lastIndexOf(paq: unknown[][], cmd: string): number {
  let idx = -1;
  paq.forEach((c, i) => {
    if (c[0] === cmd) idx = i;
  });
  return idx;
}

afterEach(() => {
  delete window._paq;
});

describe("MatomoRouteTracker", () => {
  it("meldet SPA-Wechsel auf oeffentliche Seiten", () => {
    const paq = renderNavigation("/", "/marketplace");
    expect(paq.map((c) => c[0])).toContain("trackPageView");
  });

  it("meldet SPA-Wechsel in die Bibliothek nicht", () => {
    const paq = renderNavigation("/marketplace", "/library");
    expect(paq.map((c) => c[0])).not.toContain("trackPageView");
  });

  it.each(["/library", "/editor", "/account", "/admin"])(
    "schaltet beim Wechsel nach %s alle Tracker-Anfragen stumm",
    (to) => {
      const paq = renderNavigation("/", to);
      const fn = lastProcessing(paq);
      expect(typeof fn).toBe("function");
      const drop = fn as (req: string) => string;
      // Link-/Download-Klicks und alles andere werden verworfen.
      expect(drop("link=https%3A%2F%2Fexample.org&idsite=8")).toBe("");
      expect(drop("download=x.zip&idsite=8")).toBe("");
      expect(drop("action_name=x&idsite=8")).toBe("");
    },
  );

  it("hebt die Stummschaltung auf oeffentlichen Seiten wieder auf", () => {
    const paq: unknown[][] = [];
    window._paq = paq;
    const nav = renderWithNav("/");
    nav("/library");
    expect(typeof lastProcessing(paq)).toBe("function");
    nav("/marketplace");
    expect(lastProcessing(paq)).toBeNull();
    // Erst entstummen, dann Pageview — sonst wuerde er verworfen.
    expect(lastIndexOf(paq, "setCustomRequestProcessing")).toBeLessThan(
      lastIndexOf(paq, "trackPageView"),
    );
  });

  it("ruft keine im gepinnten Tracker fehlende Methode auf", () => {
    // disableLinkTracking gibt es im vendorten Matomo nicht: der Push wuerde
    // einen TypeError werfen.
    const paq = renderNavigation("/", "/library");
    expect(paq.map((c) => c[0])).not.toContain("disableLinkTracking");
  });
});

// Integration mit der echten, vendorten Matomo-Kopie: Link-Klicks im
// App-Bereich duerfen keine Anfrage an matomo.php ausloesen (weder Link-
// noch Pageview-, Ping- oder sonstige Anfragen).
describe("MatomoRouteTracker mit vendortem Matomo", () => {
  const vendorDir = resolve(process.cwd(), "public", "vendor");
  const vendorFile = readdirSync(vendorDir).find((f) => /^matomo-.*\.js$/.test(f)) ?? "";
  const MATOMO_SRC = readFileSync(resolve(vendorDir, vendorFile), "utf8");

  it("sendet Outlink-Klicks nur auf oeffentlichen Seiten", () => {
    // Alle Transportwege des Trackers abfangen und den Request-Text merken.
    const sent: string[] = [];
    Object.defineProperty(navigator, "sendBeacon", {
      value: () => false,
      configurable: true,
    });
    const xhrSend = vi
      .spyOn(XMLHttpRequest.prototype, "send")
      .mockImplementation((body?: Document | XMLHttpRequestBodyInit | null) => {
        sent.push(typeof body === "string" ? body : "");
      });
    const xhrOpen = vi.spyOn(XMLHttpRequest.prototype, "open").mockImplementation(() => undefined);
    const xhrHeader = vi
      .spyOn(XMLHttpRequest.prototype, "setRequestHeader")
      .mockImplementation(() => undefined);
    const srcSpy = vi.spyOn(HTMLImageElement.prototype, "src", "set").mockImplementation((v) => {
      sent.push(v);
    });
    vi.useFakeTimers();

    try {
      window._paq = [
        ["disableCookies"],
        ["enableLinkTracking"],
        ["setTrackerUrl", "https://musikersuche.org/matomo/matomo.php"],
        ["setSiteId", "8"],
      ];
      // Klassisches Script im globalen Fenster ausfuehren (wie der Browser).
      // eslint-disable-next-line @typescript-eslint/no-implied-eval
      const run = new Function(MATOMO_SRC) as () => void;
      run();

      const link = document.createElement("a");
      link.href = "https://example.org/ziel";
      link.textContent = "extern";
      link.addEventListener("click", (e) => e.preventDefault());
      document.body.appendChild(link);
      const clickAndCount = (): number => {
        link.click();
        vi.runAllTimers();
        return sent.filter((s) => s.includes("link=")).length;
      };

      const nav = renderWithNav("/");
      expect(clickAndCount()).toBe(1);

      // Im App-Bereich geht gar nichts mehr raus: keine Anfrage jeder Art.
      const beforeApp = sent.length;
      nav("/library");
      expect(clickAndCount()).toBe(1);
      vi.advanceTimersByTime(60_000);
      expect(sent.length).toBe(beforeApp);

      nav("/marketplace");
      expect(clickAndCount()).toBe(2);
    } finally {
      vi.useRealTimers();
      xhrSend.mockRestore();
      xhrOpen.mockRestore();
      xhrHeader.mockRestore();
      srcSpy.mockRestore();
      document.body.innerHTML = "";
    }
  });
});
