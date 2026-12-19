import { describe, expect, it, vi } from "vitest";

import { ApiError, createApiClient } from "../src/api/client";
import type { User as OidcUser } from "oidc-client-ts";

function urlString(input: RequestInfo | URL): string {
  if (typeof input === "string") return input;
  if (input instanceof URL) return input.toString();
  return input.url;
}

function makeFetchMock(
  status: number,
  body: unknown = {},
): {
  fetchImpl: typeof fetch;
  calls: Array<{ url: string; init: RequestInit }>;
} {
  const calls: Array<{ url: string; init: RequestInit }> = [];
  const fetchImpl: typeof fetch = (input, init) => {
    calls.push({ url: urlString(input), init: init ?? {} });
    const response = new Response(
      status === 204 ? null : JSON.stringify(body),
      { status, headers: { "Content-Type": "application/json" } },
    );
    return Promise.resolve(response);
  };
  return { fetchImpl, calls };
}

describe("createApiClient", () => {
  it("setzt Authorization-Header wenn ein User vorhanden ist", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, {
      id: "u",
      email: "a@b",
      createdAt: "x",
    });
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () =>
        ({ access_token: "abc123" } as unknown as OidcUser),
      fetch: fetchImpl,
    });
    await client.me();

    expect(calls).toHaveLength(1);
    const headers = new Headers(calls[0]!.init.headers);
    expect(headers.get("Authorization")).toBe("Bearer abc123");
  });

  it("setzt keinen Authorization-Header wenn User null ist", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, []);
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await client.getPublishedPresets();

    const headers = new Headers(calls[0]!.init.headers);
    expect(headers.has("Authorization")).toBe(false);
  });

  it("wirft ApiError mit detail bei 4xx", async () => {
    const { fetchImpl } = makeFetchMock(404, {
      detail: "nicht gefunden",
      code: "PRESET_NOT_FOUND",
    });
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await expect(client.withdrawPreset("abc")).rejects.toMatchObject({
      status: 404,
      message: "nicht gefunden",
      code: "PRESET_NOT_FOUND",
    });
    await expect(client.withdrawPreset("abc")).rejects.toBeInstanceOf(ApiError);
  });

  it("liefert undefined bei 204 (z. B. DELETE)", async () => {
    const { fetchImpl } = makeFetchMock(204);
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    const result = await client.withdrawPreset("abc");
    expect(result).toBeUndefined();
  });

  it("encodiert IDs in Pfadsegmenten (kein Path-Steering)", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, {});
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await client.downloadMarketplacePreset("../admin/users?x=");
    expect(calls[0]?.url).toBe(
      "http://api.test/api/v1/marketplace/presets/..%2Fadmin%2Fusers%3Fx%3D/download",
    );
  });

  it("fasst 422-detail-Array zu lesbarer Meldung zusammen", async () => {
    const { fetchImpl } = makeFetchMock(422, {
      detail: [
        { loc: ["body", "name"], msg: "Feld fehlt" },
        { loc: ["body", "x"], msg: "zu gross" },
      ],
    });
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await expect(client.getPublishedPresets()).rejects.toMatchObject({
      status: 422,
      message: "Feld fehlt; zu gross",
    });
  });

  it("faellt bei fehlendem detail auf statusText zurueck", async () => {
    const fetchImpl: typeof fetch = () =>
      Promise.resolve(
        new Response(JSON.stringify({}), { status: 500, statusText: "Internal Server Error" }),
      );
    const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
    await expect(client.getPublishedPresets()).rejects.toMatchObject({
      status: 500,
      message: "Internal Server Error",
    });
  });

  it("liefert bei Nicht-JSON-500 ohne statusText eine sinnvolle Meldung", async () => {
    const fetchImpl: typeof fetch = () =>
      Promise.resolve(new Response("<html>Bad Gateway</html>", { status: 502, statusText: "" }));
    const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
    const err: unknown = await client.getPublishedPresets().catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).status).toBe(502);
    expect((err as ApiError).message).toContain("502");
  });

  it("wandelt Netzwerkfehler in ApiError mit Status 0", async () => {
    const fetchImpl: typeof fetch = () => Promise.reject(new TypeError("Failed to fetch"));
    const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
    const err: unknown = await client.getPublishedPresets().catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).status).toBe(0);
    expect((err as ApiError).message).toMatch(/Netzwerk/);
  });

  it("reicht AbortError unveraendert durch", async () => {
    const abort = new DOMException("aborted", "AbortError");
    const fetchImpl: typeof fetch = () => Promise.reject(abort);
    const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
    await expect(client.getPublishedPresets()).rejects.toBe(abort);
  });
});

describe("Audit 2026-11-28: Admin-Pagination und Re-Auth-Code", () => {
  function pagedFetch(body: unknown, total: string | null) {
    const calls: string[] = [];
    const fetchImpl: typeof fetch = (input) => {
      calls.push(urlString(input));
      const headers: Record<string, string> = { "Content-Type": "application/json" };
      if (total !== null) headers["X-Total-Count"] = total;
      return Promise.resolve(new Response(JSON.stringify(body), { status: 200, headers }));
    };
    return { fetchImpl, calls };
  }

  function client(fetchImpl: typeof fetch) {
    return createApiClient({ baseUrl: "http://api.test", getUser: () => null, fetch: fetchImpl });
  }

  it("adminListUsers schickt limit/offset und liest X-Total-Count", async () => {
    const { fetchImpl, calls } = pagedFetch([{ id: "u-1" }], "250");
    const page = await client(fetchImpl).adminListUsers({ limit: 100, offset: 200 });
    expect(calls[0]).toBe("http://api.test/admin/users?limit=100&offset=200");
    expect(page.total).toBe(250);
    expect(page.items).toHaveLength(1);
  });

  it("fehlender X-Total-Count faellt auf offset plus Seitenlaenge zurueck", async () => {
    const { fetchImpl } = pagedFetch([{ id: "a" }, { id: "b" }], null);
    const page = await client(fetchImpl).adminListUsers({ offset: 10 });
    expect(page.total).toBe(12);
  });

  it("deleteMe reicht code reauth_required als ApiError.code durch", async () => {
    const { fetchImpl } = makeFetchMock(401, {
      detail: "Bitte melde dich erneut an, um dein Konto zu löschen.",
      code: "reauth_required",
    });
    const err = await client(fetchImpl)
      .deleteMe()
      .catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).status).toBe(401);
    expect((err as ApiError).code).toBe("reauth_required");
  });

  it("401 ruft onUnauthorized genau einmal und wiederholt mit dem neuen Token", async () => {
    const calls: Array<{ url: string; init: RequestInit }> = [];
    const statuses = [401, 401, 200];
    const fetchImpl: typeof fetch = (input, init) => {
      calls.push({ url: urlString(input), init: init ?? {} });
      const status = statuses.shift() ?? 500;
      return Promise.resolve(
        new Response(JSON.stringify(status === 200 ? [] : { detail: "abgelaufen" }), {
          status,
          headers: { "Content-Type": "application/json" },
        }),
      );
    };
    const onUnauthorized = vi.fn(() =>
      Promise.resolve({ access_token: "neu" } as unknown as OidcUser),
    );
    const api = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => ({ access_token: "alt" }) as unknown as OidcUser,
      fetch: fetchImpl,
      onUnauthorized,
    });
    // Zweiter 401 nach dem Renew: kein weiterer Versuch, Fehler kommt an.
    await expect(api.getPublishedPresets()).rejects.toMatchObject({ status: 401 });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
    expect(calls).toHaveLength(2);
    expect(new Headers(calls[1]!.init.headers).get("Authorization")).toBe("Bearer neu");
    // Naechster Request: wieder normal (Fetch 3 liefert 200).
    await expect(api.getPublishedPresets()).resolves.toEqual([]);
  });

  it("401 ohne erneuerten User wird nicht wiederholt", async () => {
    const { fetchImpl, calls } = makeFetchMock(401, { detail: "abgelaufen" });
    const onUnauthorized = vi.fn(() => Promise.resolve(null));
    const api = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
      onUnauthorized,
    });
    await expect(api.getPublishedPresets()).rejects.toMatchObject({ status: 401 });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
    expect(calls).toHaveLength(1);
  });

  it("401 reauth_required loest keinen stillen Renew aus", async () => {
    const { fetchImpl, calls } = makeFetchMock(401, {
      detail: "Bitte melde dich erneut an.",
      code: "reauth_required",
    });
    const onUnauthorized = vi.fn(() => Promise.resolve(null));
    const api = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
      onUnauthorized,
    });
    await expect(api.deleteMe()).rejects.toMatchObject({ code: "reauth_required" });
    expect(onUnauthorized).not.toHaveBeenCalled();
    expect(calls).toHaveLength(1);
  });
  it("gescheiterter Renew: kein neuer Versuch fuer dasselbe Token, Code session_expired", async () => {
    const { fetchImpl, calls } = makeFetchMock(401, { detail: "abgelaufen" });
    const onUnauthorized = vi.fn(() => Promise.resolve(null));
    let token = "alt";
    const api = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => ({ access_token: token }) as unknown as OidcUser,
      fetch: fetchImpl,
      onUnauthorized,
    });
    await expect(api.getPublishedPresets()).rejects.toMatchObject({
      status: 401,
      code: "session_expired",
    });
    await expect(api.getPublishedPresets()).rejects.toMatchObject({
      status: 401,
      code: "session_expired",
    });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
    expect(calls).toHaveLength(2);
    // Neues Token (z. B. Neuanmeldung in anderem Tab): Renew wieder erlaubt.
    token = "neu";
    await expect(api.getPublishedPresets()).rejects.toMatchObject({ status: 401 });
    expect(onUnauthorized).toHaveBeenCalledTimes(2);
  });

  it("geworfener Renew zaehlt als gescheitert", async () => {
    const { fetchImpl } = makeFetchMock(401, { detail: "abgelaufen" });
    const onUnauthorized = vi.fn(() => Promise.reject(new Error("login_required")));
    const api = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => ({ access_token: "alt" }) as unknown as OidcUser,
      fetch: fetchImpl,
      onUnauthorized,
    });
    await expect(api.getPublishedPresets()).rejects.toMatchObject({ code: "session_expired" });
    await expect(api.getPublishedPresets()).rejects.toMatchObject({ code: "session_expired" });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });
});

describe("N9 Marketplace-Endpunkte", () => {
  function client(fetchImpl: typeof fetch) {
    return createApiClient({ baseUrl: "http://api.test/api/v1", getUser: () => null, fetch: fetchImpl });
  }

  it("listMarketplace setzt Filter, Sortierung und Cursor", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, { items: [], nextCursor: null });
    await client(fetchImpl).listMarketplace({ genre: "nature", sort: "popular", cursor: "2" });
    expect(calls[0]!.url).toBe(
      "http://api.test/api/v1/marketplace/presets?genre=nature&sort=popular&cursor=2",
    );
  });

  it("downloadMarketplacePreset ruft den Download-Endpunkt", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, {});
    await client(fetchImpl).downloadMarketplacePreset("p-1");
    expect(calls[0]!.url).toBe("http://api.test/api/v1/marketplace/presets/p-1/download");
    expect(calls[0]!.init.method).toBeUndefined();
  });

  it("withdrawPreset schickt DELETE und liefert undefined bei 204", async () => {
    const { fetchImpl, calls } = makeFetchMock(204);
    await expect(client(fetchImpl).withdrawPreset("p-1")).resolves.toBeUndefined();
    expect(calls[0]!.url).toBe("http://api.test/api/v1/marketplace/presets/p-1");
    expect(calls[0]!.init.method).toBe("DELETE");
  });

  it("reportPreset schickt den Grund als JSON", async () => {
    const { fetchImpl, calls } = makeFetchMock(204);
    await client(fetchImpl).reportPreset("p-1", "Spam");
    expect(calls[0]!.url).toBe("http://api.test/api/v1/marketplace/presets/p-1/report");
    expect(calls[0]!.init.method).toBe("POST");
    expect(calls[0]!.init.body).toBe(JSON.stringify({ reason: "Spam" }));
  });

  it("getPublishedPresets liest die eigenen Presets", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, []);
    await client(fetchImpl).getPublishedPresets();
    expect(calls[0]!.url).toBe("http://api.test/api/v1/auth/me/published-presets");
  });

  it("Fehlerformat {detail: {code, message}} liefert message und code", async () => {
    const { fetchImpl } = makeFetchMock(429, {
      detail: { code: "rate_limited", message: "Zu viele Anfragen. Bitte versuche es später erneut." },
    });
    await expect(client(fetchImpl).downloadMarketplacePreset("p-1")).rejects.toMatchObject({
      status: 429,
      code: "rate_limited",
      message: "Zu viele Anfragen. Bitte versuche es später erneut.",
    });
  });

  it("413 too_large zeigt die Server-Meldung", async () => {
    const { fetchImpl } = makeFetchMock(413, {
      detail: { code: "too_large", message: "Anfrage zu groß." },
    });
    await expect(client(fetchImpl).reportPreset("p-1", "x")).rejects.toMatchObject({
      status: 413,
      code: "too_large",
      message: "Anfrage zu groß.",
    });
  });
});
