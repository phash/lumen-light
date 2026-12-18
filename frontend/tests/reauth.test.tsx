import { screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import Callback from "../src/auth/Callback";
import {
  clearSigninCallbackProcessed,
  oidcConfig,
  wasSigninCallbackProcessed,
} from "../src/auth/config";
import {
  REAUTH_MAX_AGE_MS,
  REAUTH_STORAGE_KEY,
  RESUME_DELETE_ACCOUNT,
  beginReauth,
  clearPendingReauth,
  readReauthState,
  verifyPendingReauth,
} from "../src/auth/reauth";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

function nonceOf(args: ReturnType<typeof beginReauth>): string {
  return (args.state as { nonce: string }).nonce;
}

describe("reauth", () => {
  beforeEach(() => clearPendingReauth());

  it("beginReauth erzwingt eine frische Anmeldung und merkt Ziel und Nonce", () => {
    const args = beginReauth("sub-1", "/account", RESUME_DELETE_ACCOUNT);
    expect(args).toMatchObject({
      prompt: "login",
      max_age: 0,
      state: { returnTo: "/account", resume: RESUME_DELETE_ACCOUNT },
    });
    expect(nonceOf(args)).toMatch(/^[0-9a-f]{32}$/);
    const stored = JSON.parse(window.sessionStorage.getItem(REAUTH_STORAGE_KEY) ?? "{}") as {
      sub?: string;
      nonce?: string;
    };
    expect(stored.sub).toBe("sub-1");
    expect(stored.nonce).toBe(nonceOf(args));
  });

  it("jede Vormerkung bekommt eine neue Nonce", () => {
    const a = nonceOf(beginReauth("sub-1", "/account", RESUME_DELETE_ACCOUNT));
    const b = nonceOf(beginReauth("sub-1", "/account", RESUME_DELETE_ACCOUNT));
    expect(a).not.toBe(b);
  });

  it("verifyPendingReauth prueft User, Nonce, Aktion und Alter", () => {
    const now = 1_000_000;
    const nonce = nonceOf(beginReauth("sub-1", "/account", RESUME_DELETE_ACCOUNT, now));
    const ok = { sub: "sub-1", nonce, resume: RESUME_DELETE_ACCOUNT };
    expect(verifyPendingReauth(ok, now + 1000)).toBe(true);
    expect(verifyPendingReauth({ ...ok, sub: "sub-2" }, now)).toBe(false);
    expect(verifyPendingReauth({ ...ok, sub: undefined }, now)).toBe(false);
    expect(verifyPendingReauth({ ...ok, nonce: "falsch" }, now)).toBe(false);
    expect(verifyPendingReauth({ ...ok, nonce: undefined }, now)).toBe(false);
    expect(verifyPendingReauth({ ...ok, resume: "anderes" }, now)).toBe(false);
    expect(verifyPendingReauth(ok, now + REAUTH_MAX_AGE_MS)).toBe(false);
    expect(verifyPendingReauth(ok, now - 1)).toBe(false);
    clearPendingReauth();
    expect(verifyPendingReauth(ok, now)).toBe(false);
  });

  it("readReauthState akzeptiert nur interne Pfade mit Nonce", () => {
    expect(
      readReauthState({ returnTo: "/account", resume: "delete-account", nonce: "n" }),
    ).toEqual({ returnTo: "/account", resume: "delete-account", nonce: "n" });
    expect(readReauthState({ returnTo: "/account", resume: "delete-account" })).toBeNull();
    expect(readReauthState({ returnTo: "//evil.example", resume: "x", nonce: "n" })).toBeNull();
    expect(
      readReauthState({ returnTo: "https://evil.example", resume: "x", nonce: "n" }),
    ).toBeNull();
    expect(readReauthState({ returnTo: "/account" })).toBeNull();
    expect(readReauthState("kaputt")).toBeNull();
    expect(readReauthState(undefined)).toBeNull();
  });
});

function LocationProbe() {
  const location = useLocation();
  const state = location.state as { resume?: string; nonce?: string } | null;
  return (
    <>
      <div data-testid="probe">
        {location.pathname}|{state?.resume ?? "-"}|{state?.nonce ?? "-"}
      </div>
      <div data-testid="search">{location.search}</div>
    </>
  );
}

function renderCallback(userState: unknown) {
  return renderWithAuth(
    <MemoryRouter initialEntries={["/callback"]}>
      <Routes>
        <Route path="/callback" element={<Callback />} />
        <Route path="*" element={<LocationProbe />} />
      </Routes>
    </MemoryRouter>,
    {
      auth: makeFakeAuth({
        isAuthenticated: true,
        user: makeFakeUser({ state: userState }),
      }),
    },
  );
}

describe("Callback nach Re-Auth", () => {
  const originalUrl = window.location.href;
  afterEach(() => {
    window.history.replaceState({}, "", originalUrl);
    clearPendingReauth();
    clearSigninCallbackProcessed();
  });

  /** Echter Code-Tausch: der AuthProvider ruft onSigninCallback, das die
   *  Auth-Parameter per replaceState aus der URL raeumt. */
  async function withAuthParams() {
    window.history.replaceState({}, "", "/callback?code=abc&state=xyz");
    await oidcConfig.onSigninCallback?.(undefined);
  }

  it("onSigninCallback merkt den Code-Tausch und raeumt die URL", async () => {
    expect(wasSigninCallbackProcessed()).toBe(false);
    await withAuthParams();
    expect(wasSigninCallbackProcessed()).toBe(true);
    expect(window.location.search).toBe("");
  });

  it("Auth-Parameter in der URL ohne verarbeiteten Callback geben keine Fortsetzung", async () => {
    window.history.replaceState({}, "", "/callback?code=abc&state=xyz");
    renderCallback({ returnTo: "/account", resume: RESUME_DELETE_ACCOUNT, nonce: "n-1" });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/marketplace|-|-");
  });

  it("der Merker gilt nur fuer einen Callback", async () => {
    await withAuthParams();
    const first = renderCallback({
      returnTo: "/account",
      resume: RESUME_DELETE_ACCOUNT,
      nonce: "n-1",
    });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/account|delete-account|n-1");
    first.unmount();
    expect(wasSigninCallbackProcessed()).toBe(false);
    renderCallback({ returnTo: "/account", resume: RESUME_DELETE_ACCOUNT, nonce: "n-1" });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/marketplace|-|-");
  });

  it("kehrt mit Fortsetzungs-Hinweis und Nonce zum gemerkten Ziel zurueck", async () => {
    await withAuthParams();
    renderCallback({ returnTo: "/account", resume: RESUME_DELETE_ACCOUNT, nonce: "n-1" });
    expect(await screen.findByTestId("probe")).toHaveTextContent(
      "/account|delete-account|n-1",
    );
  });

  it("ohne echte Auth-Parameter (Replay) gibt es keine Fortsetzung", async () => {
    const nonce = nonceOf(beginReauth("test-sub", "/account", RESUME_DELETE_ACCOUNT));
    renderCallback({ returnTo: "/account", resume: RESUME_DELETE_ACCOUNT, nonce });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/marketplace|-|-");
    // Vormerkung verworfen.
    expect(window.sessionStorage.getItem(REAUTH_STORAGE_KEY)).toBeNull();
  });

  it("ohne gemerktes Ziel geht es wie bisher in den Editor", async () => {
    await withAuthParams();
    renderCallback(undefined);
    expect(await screen.findByTestId("probe")).toHaveTextContent("/marketplace|-|-");
  });

  it("normale Anmeldung kehrt zum gemerkten Deep-Link zurueck", async () => {
    await withAuthParams();
    renderCallback({ returnTo: "/library?minRating=4" });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/library|-|-");
    expect(screen.getByTestId("search")).toHaveTextContent("?minRating=4");
  });

  it("Deep-Link mit externem Ziel faellt auf den Editor zurueck", async () => {
    await withAuthParams();
    renderCallback({ returnTo: "//evil.example/x" });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/marketplace|-|-");
  });

  it("Deep-Link ohne frischen Code-Tausch wird nicht verwendet", async () => {
    renderCallback({ returnTo: "/library" });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/marketplace|-|-");
  });

  it("externes Ziel wird ignoriert", async () => {
    await withAuthParams();
    renderCallback({ returnTo: "//evil.example", resume: RESUME_DELETE_ACCOUNT, nonce: "n" });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/marketplace|-|-");
  });
});
