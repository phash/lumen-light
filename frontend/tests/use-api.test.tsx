import { renderHook } from "@testing-library/react";
import type { User as OidcUser } from "oidc-client-ts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// Review 2026-11 (fe-editor-1/fe-flows-1): ein stiller Token-Renew liefert
// ein neues User-Objekt. Der ApiClient bleibt dabei derselbe (keine neuen
// [api]-Effekte), das Token kommt trotzdem frisch.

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
    await result.current.getPublishedPresets();
    expect(new Headers(calls[0]!.init.headers).get("Authorization")).toBe("Bearer t2");
  });

  it("Benutzerwechsel liefert einen neuen Client", () => {
    const { result, rerender } = renderHook(() => useApi());
    const first = result.current;
    authState.current = { ...authState.current, user: userOf("u2", "t9") };
    rerender();
    expect(result.current).not.toBe(first);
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
    await expect(result.current.getPublishedPresets()).resolves.toEqual([]);
    expect(signinSilent).toHaveBeenCalledTimes(1);
    expect(contextSilent).not.toHaveBeenCalled();
    expect(calls).toHaveLength(2);
    expect(new Headers(calls[1]!.init.headers).get("Authorization")).toBe("Bearer t-neu");
  });
});
