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
    await client.listPresets();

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
    await expect(client.deletePreset("abc")).rejects.toMatchObject({
      status: 404,
      message: "nicht gefunden",
      code: "PRESET_NOT_FOUND",
    });
    await expect(client.deletePreset("abc")).rejects.toBeInstanceOf(ApiError);
  });

  it("liefert undefined bei 204 (z. B. DELETE)", async () => {
    const { fetchImpl } = makeFetchMock(204);
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    const result = await client.deletePreset("abc");
    expect(result).toBeUndefined();
  });

  it("encodiert IDs in Pfadsegmenten (kein Path-Steering)", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, { url: "x", expiresIn: 1 });
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await client.getImageUrl("../admin/users?x=");
    expect(calls[0]?.url).toBe(
      "http://api.test/api/v1/images/..%2Fadmin%2Fusers%3Fx%3D/url",
    );
  });

  it("getImageEdit liefert null bei 404 (kein gespeicherter Stand)", async () => {
    const { fetchImpl } = makeFetchMock(404, { detail: "Kein Stand." });
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await expect(client.getImageEdit("img-1")).resolves.toBeNull();
  });

  it("getImageEdit reicht Nicht-404-Fehler durch", async () => {
    const { fetchImpl } = makeFetchMock(500, { detail: "boom" });
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await expect(client.getImageEdit("img-1")).rejects.toBeInstanceOf(ApiError);
  });

  it("putImageEdit schickt PUT auf den Edit-Endpoint", async () => {
    const { fetchImpl, calls } = makeFetchMock(204);
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await client.putImageEdit("img-1", {
      adjustments: {
        exposure: 0, contrast: 0, highlights: 0, shadows: 0, whites: 0,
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
    });
    expect(calls).toHaveLength(1);
    expect(calls[0]!.url).toBe("http://api.test/api/v1/images/img-1/edit?revision=0");
    expect(calls[0]!.init.method).toBe("PUT");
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
    await expect(client.listPresets()).rejects.toMatchObject({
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
    await expect(client.listPresets()).rejects.toMatchObject({
      status: 500,
      message: "Internal Server Error",
    });
  });

  it("liefert bei Nicht-JSON-500 ohne statusText eine sinnvolle Meldung", async () => {
    const fetchImpl: typeof fetch = () =>
      Promise.resolve(new Response("<html>Bad Gateway</html>", { status: 502, statusText: "" }));
    const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
    const err: unknown = await client.listPresets().catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).status).toBe(502);
    expect((err as ApiError).message).toContain("502");
  });

  it("wandelt Netzwerkfehler in ApiError mit Status 0", async () => {
    const fetchImpl: typeof fetch = () => Promise.reject(new TypeError("Failed to fetch"));
    const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
    const err: unknown = await client.listPresets().catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).status).toBe(0);
    expect((err as ApiError).message).toMatch(/Netzwerk/);
  });

  it("reicht AbortError unveraendert durch", async () => {
    const abort = new DOMException("aborted", "AbortError");
    const fetchImpl: typeof fetch = () => Promise.reject(abort);
    const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
    await expect(client.listPresets()).rejects.toBe(abort);
  });

  it("putImageEdit setzt keepalive auf Wunsch", async () => {
    const { fetchImpl, calls } = makeFetchMock(204);
    const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
    await client.putImageEdit(
      "img-1",
      {
        adjustments: {
          exposure: 0, contrast: 0, highlights: 0, shadows: 0, whites: 0,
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
      },
      { keepalive: true },
    );
    expect(calls[0]!.init.keepalive).toBe(true);
  });

  it("putImageThumbnail schickt Multipart mit Feld file ohne JSON-Content-Type", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, { id: "img-1", thumbUrl: "u" });
    const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
    const jpeg = new Blob([new Uint8Array([0xff, 0xd8, 0xff])], { type: "image/jpeg" });
    const out = await client.putImageThumbnail("img 1", jpeg);
    expect(out.thumbUrl).toBe("u");
    expect(calls[0]!.url).toBe("http://x/images/img%201/thumbnail");
    expect(calls[0]!.init.method).toBe("PUT");
    const body = calls[0]!.init.body;
    expect(body).toBeInstanceOf(FormData);
    expect((body as FormData).get("file")).toBeInstanceOf(Blob);
    expect(new Headers(calls[0]!.init.headers).has("Content-Type")).toBe(false);
  });
});

describe("listImages Paginierung", () => {
  it("laedt alle Seiten bis eine Seite kuerzer als das Limit ist", async () => {
    const urls: string[] = [];
    const total = 1203;
    const fetchImpl: typeof fetch = (input) => {
      const url = new URL(urlString(input));
      urls.push(url.pathname + url.search);
      const limit = Number(url.searchParams.get("limit"));
      const offset = Number(url.searchParams.get("offset"));
      const count = Math.max(0, Math.min(limit, total - offset));
      const page = Array.from({ length: count }, (_, i) => ({ id: `img-${offset + i}` }));
      return Promise.resolve(
        new Response(JSON.stringify(page), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      );
    };
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    const images = await client.listImages("all");
    expect(images).toHaveLength(total);
    expect(images[1202]?.id).toBe("img-1202");
    expect(urls).toEqual([
      "/api/v1/images?state=all&limit=500&offset=0",
      "/api/v1/images?state=all&limit=500&offset=500",
      "/api/v1/images?state=all&limit=500&offset=1000",
    ]);
  });
});

describe("listImages Paginierung bei verschobenen Seiten", () => {
  it("Duplikate durch einen Einschub zwischen zwei Seiten werden entfernt", async () => {
    const fetchImpl: typeof fetch = (input) => {
      const url = new URL(urlString(input));
      const offset = Number(url.searchParams.get("offset"));
      // Seite 2 ist um eins verschoben: ihr erstes Bild = letztes von Seite 1.
      const page =
        offset === 0
          ? Array.from({ length: 500 }, (_, i) => ({ id: `img-${i}` }))
          : [{ id: "img-499" }, { id: "img-500" }];
      return Promise.resolve(
        new Response(JSON.stringify(page), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      );
    };
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    const images = await client.listImages("ready");
    const ids = images.map((i) => i.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(ids).toHaveLength(501);
    expect(ids[499]).toBe("img-499");
    expect(ids[500]).toBe("img-500");
  });
});

describe("H2b Bewertung und Filter", () => {
  function pagedFetch(total: number, urls: string[]): typeof fetch {
    return (input) => {
      const url = new URL(urlString(input));
      urls.push(url.pathname + url.search);
      const limit = Number(url.searchParams.get("limit"));
      const offset = Number(url.searchParams.get("offset"));
      const count = Math.max(0, Math.min(limit, total - offset));
      const page = Array.from({ length: count }, (_, i) => ({ id: `img-${offset + i}` }));
      return Promise.resolve(
        new Response(JSON.stringify(page), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      );
    };
  }

  it("listImages reicht Filter und Sortierung an jede Seite weiter", async () => {
    const urls: string[] = [];
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: pagedFetch(600, urls),
    });
    await client.listImages("ready", {
      minRating: 3,
      colorLabels: ["red", "blue"],
      flag: "pick",
      sort: "rating_desc",
    });
    const filter = "minRating=3&colorLabel=red&colorLabel=blue&flag=pick&sort=rating_desc";
    expect(urls).toEqual([
      `/api/v1/images?${filter}&state=ready&limit=500&offset=0`,
      `/api/v1/images?${filter}&state=ready&limit=500&offset=500`,
    ]);
  });

  it("Default-Werte landen nicht in der URL", async () => {
    const urls: string[] = [];
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: pagedFetch(1, urls),
    });
    await client.listImages("ready", { minRating: 0, colorLabels: [], sort: "created_desc" });
    expect(urls).toEqual(["/api/v1/images?state=ready&limit=500&offset=0"]);
  });

  it("updateImage schickt PATCH mit den gesetzten Feldern", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, { id: "i-1", rating: 3 });
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await client.updateImage("i-1", { rating: 3, colorLabel: null });
    expect(calls[0]!.url).toBe("http://api.test/api/v1/images/i-1");
    expect(calls[0]!.init.method).toBe("PATCH");
    expect(JSON.parse(calls[0]!.init.body as string)).toEqual({ rating: 3, colorLabel: null });
  });

  it("updateImages schickt Batch-PATCH mit ids", async () => {
    const { fetchImpl, calls } = makeFetchMock(200, []);
    const client = createApiClient({
      baseUrl: "http://api.test/api/v1",
      getUser: () => null,
      fetch: fetchImpl,
    });
    await client.updateImages(["a", "b"], { flag: "reject" });
    expect(calls[0]!.url).toBe("http://api.test/api/v1/images");
    expect(calls[0]!.init.method).toBe("PATCH");
    expect(JSON.parse(calls[0]!.init.body as string)).toEqual({
      ids: ["a", "b"],
      flag: "reject",
    });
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

  it("adminListFeedback kombiniert Statusfilter und Seite", async () => {
    const { fetchImpl, calls } = pagedFetch([], "0");
    const page = await client(fetchImpl).adminListFeedback("new", { limit: 50, offset: 50 });
    expect(calls[0]).toBe(
      "http://api.test/admin/feedback?status_filter=new&limit=50&offset=50",
    );
    expect(page).toEqual({ items: [], total: 0 });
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
    await expect(api.listPresets()).rejects.toMatchObject({ status: 401 });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
    expect(calls).toHaveLength(2);
    expect(new Headers(calls[1]!.init.headers).get("Authorization")).toBe("Bearer neu");
    // Naechster Request: wieder normal (Fetch 3 liefert 200).
    await expect(api.listPresets()).resolves.toEqual([]);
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
    await expect(api.listPresets()).rejects.toMatchObject({ status: 401 });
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
    await expect(api.listPresets()).rejects.toMatchObject({
      status: 401,
      code: "session_expired",
    });
    await expect(api.listPresets()).rejects.toMatchObject({
      status: 401,
      code: "session_expired",
    });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
    expect(calls).toHaveLength(2);
    // Neues Token (z. B. Neuanmeldung in anderem Tab): Renew wieder erlaubt.
    token = "neu";
    await expect(api.listPresets()).rejects.toMatchObject({ status: 401 });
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
    await expect(api.listPresets()).rejects.toMatchObject({ code: "session_expired" });
    await expect(api.listPresets()).rejects.toMatchObject({ code: "session_expired" });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });
});
