import { render } from "@testing-library/react";
import { useEffect } from "react";
import { MemoryRouter, useNavigate } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import MatomoRouteTracker from "../src/analytics/MatomoRouteTracker";

function NavigateTo({ to }: { to: string }) {
  const navigate = useNavigate();
  useEffect(() => {
    void navigate(to);
  }, [navigate, to]);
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
});
