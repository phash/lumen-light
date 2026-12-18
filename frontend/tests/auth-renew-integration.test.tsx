import { act, render, screen, waitFor } from "@testing-library/react";
import { User, UserManager } from "oidc-client-ts";
import { useEffect } from "react";
import { AuthProvider } from "react-oidc-context";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useApi } from "../src/api/use-api";
import { oidcConfig } from "../src/auth/config";
import RequireAuth from "../src/auth/RequireAuth";
import { RUNTIME_CONFIG } from "../src/runtime-config";

// Review 2026-11 (fe-editor Blocker): ein 401 erneuert das Token still. Das
// darf die geschuetzte Seite nicht unmounten (Undo-Historie, dekodiertes RAW)
// und ein gescheiterter Renew darf keine Unmount/Remount-Schleife ausloesen.
// Echter AuthProvider + echter UserManager, nur signinSilent und fetch sind
// ersetzt.

const STORE_KEY = `oidc.user:${RUNTIME_CONFIG.KEYCLOAK_AUTHORITY}:${RUNTIME_CONFIG.KEYCLOAK_CLIENT_ID}`;

function makeUser(token: string): User {
  return new User({
    access_token: token,
    token_type: "Bearer",
    id_token: "id",
    profile: { sub: "u1", iss: "iss", aud: "aud", exp: 0, iat: 0 },
    expires_at: Math.floor(Date.now() / 1000) + 3600,
  });
}

/** Renew braucht in echt Netzzeit (Refresh-Token/iframe) — ohne Verzoegerung
 *  wuerde React alle Dispatches in einen Render buendeln. */
function netDelay(): Promise<void> {
  return new Promise((r) => setTimeout(r, 20));
}

let mounts = 0;

function Child() {
  const api = useApi();
  useEffect(() => {
    mounts += 1;
    api.getPublishedPresets().catch(() => undefined);
  }, [api]);
  return <div data-testid="protected">Geschuetzt</div>;
}

function renderApp() {
  return render(
    <AuthProvider {...oidcConfig}>
      <MemoryRouter initialEntries={["/editor"]}>
        <Routes>
          <Route
            path="/editor"
            element={
              <RequireAuth>
                <Child />
              </RequireAuth>
            }
          />
          <Route path="/login" element={<div data-testid="login-page" />} />
        </Routes>
      </MemoryRouter>
    </AuthProvider>,
  );
}

function stubFetch(statuses: number[]): string[] {
  const auths: string[] = [];
  vi.stubGlobal("fetch", (_input: RequestInfo | URL, init?: RequestInit) => {
    auths.push(new Headers(init?.headers).get("Authorization") ?? "");
    const status = statuses.length > 1 ? statuses.shift()! : (statuses[0] ?? 401);
    return Promise.resolve(
      new Response(JSON.stringify(status === 200 ? [] : { detail: "abgelaufen" }), {
        status,
        headers: { "Content-Type": "application/json" },
      }),
    );
  });
  return auths;
}

beforeEach(() => {
  mounts = 0;
  window.sessionStorage.setItem(STORE_KEY, makeUser("t-alt").toStorageString());
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.sessionStorage.clear();
});

describe("401-Renew mit echtem AuthProvider", () => {
  it("erfolgreicher Renew laesst die geschuetzte Seite gemountet", async () => {
    const auths = stubFetch([401, 200]);
    const renewed = makeUser("t-neu");
    const silent = vi
      .spyOn(UserManager.prototype, "signinSilent")
      .mockImplementation(async function (this: UserManager) {
        await netDelay();
        await this.storeUser(renewed);
        await this.events.load(renewed);
        return renewed;
      });
    renderApp();
    await waitFor(() => expect(auths).toHaveLength(2));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 50));
    });
    expect(silent).toHaveBeenCalledTimes(1);
    expect(auths[1]).toBe("Bearer t-neu");
    expect(mounts).toBe(1);
    expect(screen.getByTestId("protected")).toBeInTheDocument();
  });

  it("gescheiterter Renew fuehrt zu keiner Remount-Schleife", async () => {
    const auths = stubFetch([401]);
    const silent = vi
      .spyOn(UserManager.prototype, "signinSilent")
      .mockImplementation(async () => {
        await netDelay();
        throw new Error("login_required");
      });
    renderApp();
    await waitFor(() => expect(auths.length).toBeGreaterThanOrEqual(1));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 300));
    });
    expect(silent).toHaveBeenCalledTimes(1);
    expect(mounts).toBe(1);
    expect(auths).toHaveLength(1);
    expect(screen.getByTestId("protected")).toBeInTheDocument();
  });
});
