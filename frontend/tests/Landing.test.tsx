import { screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import { CONTENT } from "../src/i18n/content";
import Landing from "../src/pages/Landing";
import { makeFakeAuth, renderWithAuth } from "./test-utils";

function renderLanding(lang: "de" | "en" = "de") {
  return renderWithAuth(<Landing lang={lang} />, {
    auth: makeFakeAuth({ isAuthenticated: false }),
    wrapper: (c) => <MemoryRouter>{c}</MemoryRouter>,
  });
}

describe("Landing", () => {
  it("rendert die DE-H1 mit Kern-Keyword", () => {
    renderLanding("de");
    expect(
      screen.getByRole("heading", { level: 1, name: /Lightroom-Alternative/i }),
    ).toBeInTheDocument();
  });

  it("rendert die EN-H1 mit Kern-Keyword", () => {
    renderLanding("en");
    expect(
      screen.getByRole("heading", { level: 1, name: /Lightroom alternative/i }),
    ).toBeInTheDocument();
  });

  it.each(["de", "en"] as const)(
    "zeigt jede FAQ-Frage sichtbar (Sync mit JSON-LD-Quelle) — %s",
    (loc) => {
      renderLanding(loc);
      const faq = screen.getByTestId("landing-faq");
      for (const { q } of CONTENT[loc].faq) {
        expect(faq.textContent).toContain(q);
      }
    },
  );

  it.each(["de", "en"] as const)("kein Text RAW im Browser — %s", (loc) => {
    const { container } = renderLanding(loc);
    const text = container.textContent ?? "";
    expect(text).not.toMatch(/im Browser|in (your|the) browser|WebGL|libraw-wasm/i);
    expect(JSON.stringify(CONTENT[loc])).not.toMatch(/im Browser|in (your|the) browser|WebGL/i);
  });

  it.each(["de", "en"] as const)("Links zu /download und /marketplace — %s", (loc) => {
    renderLanding(loc);
    expect(screen.getByTestId("landing-cta-download")).toHaveAttribute("href", "/download");
    expect(screen.getByTestId("landing-cta-marketplace")).toHaveAttribute("href", "/marketplace");
  });

  it("nennt Linux und Windows", () => {
    const { container } = renderLanding("de");
    expect(container.textContent).toMatch(/Linux/);
    expect(container.textContent).toMatch(/Windows/);
  });

  it("rendert den Vergleichsblock mit beiden Produkten", () => {
    renderLanding("de");
    const compare = screen.getByTestId("landing-compare");
    expect(compare.textContent).toMatch(/Lightroom/);
    expect(compare.textContent).toMatch(/Lumen/);
  });
});
