import { renderHook } from "@testing-library/react";
import type { User as OidcUser } from "oidc-client-ts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ImageEditState } from "../src/api/client";

// Review 2026-11 (fe-editor-1/fe-flows-1): ein stiller Token-Renew liefert
// ein neues User-Objekt. Der ApiClient muss dabei derselbe bleiben, sonst
// gehen die Edit-Revisionen verloren (naechster PUT mit revision=0 -> 409).

interface FakeAuth {
  user: OidcUser | null;
  signinSilent: () => Promise<OidcUser | null>;
}

const authState: { current: FakeAuth } = {
  current: { user: null, signinSilent: () => Promise.resolve(null) },
};

vi.mock("react-oidc-context", () => ({ useAuth: () => authState.current }));

const { useApi } = await import("../src/api/use-api");
const { getUserManager } = await import("../src/auth/userManager");

function userOf(sub: string, token: string): OidcUser {
  return { access_token: token, profile: { sub } } as unknown as OidcUser;
}

function editState(exposure: number): ImageEditState {
  return {
    adjustments: {
      exposure, contrast: 0, highlights: 0, shadows: 0, whites: 0,
      blacks: 0, temperature: 0, tint: 0, vibrance: 0, saturation: 0,
      sharpness: 0, noiseReduction: 0, highlightRecovery: 0, localContrast: 0,
      processVersion: 2, hsl: null, toneCurve: null,
    },
    masks: [],
    crop: null,
    straightenAngle: 0,
    lensCorrection: null,
    lensProfileId: null,
    manualLensOverride: false,
  };
}

interface Call {
  url: string;
  init: RequestInit;
}

function stubFetch(responses: Array<[number, unknown]>): Call[] {
  const calls: Call[] = [];
  vi.stubGlobal("fetch", (input: RequestInfo | URL, init?: RequestInit) => {
    const url =
      typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
    calls.push({ url, init: init ?? {} });
    const [status, body] = responses.shift() ?? [500, { detail: "leer" }];
    return Promise.resolve(
      new Response(JSON.stringify(body), {
        status,
        headers: { "Content-Type": "application/json" },
      }),
    );
  });
  return calls;
}

beforeEach(() => {
  authState.current = { user: userOf("u1", "t1"), signinSilent: () => Promise.resolve(null) };
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("useApi", () => {
  it("Token-Renew liefert denselben Client mit dem neuen Token", async () => {
    const calls = stubFetch([[200, []]]);
    const { result, rerender } = renderHook(() => useApi());
    const first = result.current;
    authState.current = { ...authState.current, user: userOf("u1", "t2") };
    rerender();
    expect(result.current).toBe(first);
    await result.current.listPresets();
    expect(new Headers(calls[0]!.init.headers).get("Authorization")).toBe("Bearer t2");
  });

  it("Benutzerwechsel liefert einen neuen Client", () => {
    const { result, rerender } = renderHook(() => useApi());
    const first = result.current;
    authState.current = { ...authState.current, user: userOf("u2", "t9") };
    rerender();
    expect(result.current).not.toBe(first);
  });

  it("Revision ueberlebt den Token-Renew", async () => {
    const calls = stubFetch([
      [200, { ...editState(0.2), revision: 5 }],
      [200, { revision: 6 }],
    ]);
    const { result, rerender } = renderHook(() => useApi());
    await result.current.getImageEdit("img-1");
    authState.current = { ...authState.current, user: userOf("u1", "t2") };
    rerender();
    await result.current.putImageEdit("img-1", editState(0.3));
    expect(calls[1]!.url).toContain("revision=5");
  });

  it("401 erneuert das Token still und wiederholt den Request einmal", async () => {
    const calls = stubFetch([
      [401, { detail: "Token abgelaufen" }],
      [200, []],
    ]);
    const renewed = userOf("u1", "t-neu");
    // Renew direkt am UserManager, NICHT ueber die Kontext-Methode (die setzt
    // isLoading und RequireAuth unmountet die Seite).
    const contextSilent = vi.fn(() => Promise.resolve(null));
    authState.current = { ...authState.current, signinSilent: contextSilent };
    const signinSilent = vi
      .spyOn(getUserManager(), "signinSilent")
      .mockImplementation(() => {
        authState.current = { ...authState.current, user: renewed };
        return Promise.resolve(renewed);
      });
    const { result } = renderHook(() => useApi());
    await expect(result.current.listPresets()).resolves.toEqual([]);
    expect(signinSilent).toHaveBeenCalledTimes(1);
    expect(contextSilent).not.toHaveBeenCalled();
    expect(calls).toHaveLength(2);
    expect(new Headers(calls[1]!.init.headers).get("Authorization")).toBe("Bearer t-neu");
  });
});
