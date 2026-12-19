/**
 * N9: Web ohne Editor und Bibliothek. Alte Links auf /editor und /library
 * landen im Marketplace; keine Seite fuehrt mehr in den Editor.
 */
import { screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import * as useApiModule from "../src/api/use-api";
import { AppRoutes } from "../src/App";
import Callback from "../src/auth/Callback";
import RequireAdmin from "../src/auth/RequireAdmin";
import * as useIsAdminModule from "../src/auth/useIsAdmin";
import Header from "../src/components/Header";
import Account from "../src/pages/Account";
import Landing from "../src/pages/Landing";
import Login from "../src/pages/Login";
import { makeFakeApi } from "./fake-api";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

function Probe() {
  const location = useLocation();
  return <div data-testid="probe">{location.pathname}</div>;
}

function renderAt(path: string, ui: ReactNode, loggedIn = true) {
  vi.spyOn(useApiModule, "useApi").mockReturnValue(
    makeFakeApi({
      me: vi.fn().mockResolvedValue({ id: "u", email: "a@b.c", createdAt: "2026-01-01T00:00:00Z" }),
      getProfile: vi.fn().mockResolvedValue({ id: "u", handle: null, bio: null }),
      getPublishedPresets: vi.fn().mockResolvedValue([]),
    }),
  );
  return renderWithAuth(<>{ui}</>, {
    auth: loggedIn
      ? makeFakeAuth({ isAuthenticated: true, user: makeFakeUser() })
      : makeFakeAuth({ isAuthenticated: false }),
    wrapper: (c) => <MemoryRouter initialEntries={[path]}>{c}</MemoryRouter>,
  });
}

function hrefs(root: HTMLElement): string[] {
  return within(root)
    .queryAllByRole("link")
    .map((a) => a.getAttribute("href") ?? "");
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("Routen ohne Editor", () => {
  it("/editor und /library leiten auf /marketplace", async () => {
    for (const path of ["/editor", "/editor?image=abc", "/library"]) {
      const { unmount } = renderAt(
        path,
        <>
          <AppRoutes />
          <Routes>
            <Route path="*" element={<Probe />} />
          </Routes>
        </>,
      );
      expect(await screen.findByTestId("page-marketplace")).toBeInTheDocument();
      expect(screen.getByTestId("probe")).toHaveTextContent("/marketplace");
      unmount();
    }
  });

  it("Kopfzeile verlinkt Marketplace, Download und Konto, nicht Editor/Bibliothek", () => {
    const { container } = renderAt("/", <Header />);
    const links = hrefs(container);
    expect(links).toEqual(expect.arrayContaining(["/marketplace", "/download", "/account"]));
    expect(links).not.toContain("/editor");
    expect(links).not.toContain("/library");
    expect(screen.queryByTestId("header-feedback")).not.toBeInTheDocument();
  });

  it("Startseite verlinkt nicht mehr den Editor", () => {
    for (const loggedIn of [true, false]) {
      const { container, unmount } = renderAt("/", <Landing />, loggedIn);
      expect(hrefs(container).filter((h) => h.startsWith("/editor"))).toEqual([]);
      unmount();
    }
  });

  it("Login ohne Ziel fuehrt in den Marketplace", () => {
    renderAt(
      "/login",
      <Routes>
        <Route path="/login" element={<Login />} />
        <Route path="*" element={<Probe />} />
      </Routes>,
    );
    expect(screen.getByTestId("probe")).toHaveTextContent("/marketplace");
  });

  it("Callback ohne Ziel fuehrt in den Marketplace", () => {
    renderAt(
      "/callback",
      <Routes>
        <Route path="/callback" element={<Callback />} />
        <Route path="*" element={<Probe />} />
      </Routes>,
    );
    expect(screen.getByTestId("probe")).toHaveTextContent("/marketplace");
  });

  it("Nicht-Admins landen im Marketplace statt im Editor", () => {
    vi.spyOn(useIsAdminModule, "useIsAdmin").mockReturnValue(false);
    renderAt(
      "/admin",
      <Routes>
        <Route
          path="/admin"
          element={
            <RequireAdmin>
              <div data-testid="admin-content" />
            </RequireAdmin>
          }
        />
        <Route path="*" element={<Probe />} />
      </Routes>,
    );
    expect(screen.getByTestId("probe")).toHaveTextContent("/marketplace");
  });

  it("Konto hat keine Tour, keine Einwilligung und keine Editor-Tasten", async () => {
    renderAt("/account", <Account />);
    expect(await screen.findByTestId("page-account")).toBeInTheDocument();
    expect(screen.queryByTestId("account-tour-restart")).not.toBeInTheDocument();
    expect(screen.queryByTestId("account-face-consent")).not.toBeInTheDocument();
    expect(screen.queryByTestId("account-single-key-shortcuts")).not.toBeInTheDocument();
  });
});
