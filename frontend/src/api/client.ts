import type { User as OidcUser } from "oidc-client-ts";

export class ApiError extends Error {
  constructor(
    public readonly status: number,
    message: string,
    public readonly code?: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

/**
 * FastAPI liefert `detail` als String (HTTPException), als Array von
 * `{msg, loc}`-Objekten (RequestValidationError, 422) oder im Fehlerformat
 * der App als `{code, message}` (N9, u. a. 429 `rate_limited`, 413
 * `too_large`). Hier immer zu lesbarem Text fuer den Nutzer.
 */
function formatErrorDetail(detail: unknown): string | null {
  if (typeof detail === "string") return detail;
  if (detail && typeof detail === "object" && !Array.isArray(detail)) {
    const { message } = detail as { message?: unknown };
    if (typeof message === "string" && message !== "") return message;
  }
  if (Array.isArray(detail)) {
    const msgs = detail
      .map((e) =>
        e && typeof e === "object" && "msg" in e
          ? String((e as { msg: unknown }).msg)
          : null,
      )
      .filter((m): m is string => m !== null);
    if (msgs.length > 0) return msgs.join("; ");
  }
  return null;
}

/** Fehlercode aus `{"code"}` (z. B. reauth_required) oder `{"detail": {"code"}}`. */
function errorCode(body: { detail?: unknown; code?: unknown }): string | undefined {
  if (typeof body.code === "string") return body.code;
  const d = body.detail;
  if (d && typeof d === "object" && !Array.isArray(d)) {
    const { code } = d as { code?: unknown };
    if (typeof code === "string") return code;
  }
  return undefined;
}

export interface User {
  id: string;
  email: string;
  createdAt: string;
}

export type PresetGenre =
  | "portrait"
  | "landscape"
  | "city"
  | "nature"
  | "animals"
  | "sports"
  | "blackandwhite"
  | "other";

/** N9: Status eines Marketplace-Presets. `withdrawn` ist endgueltig. */
export type PresetStatus = "public" | "hidden" | "withdrawn";

/** Inhalt eines Presets (`lumen_core::presets::PresetBody`). Das Web liest
 *  ihn nur durch (YAML-Download), deshalb ohne feste Feldtypen. */
export interface PresetBody {
  adjustments: Record<string, unknown>;
  masks: unknown[];
  geometry: unknown;
}

export interface PresetAuthor {
  displayName: string;
}

/** Marketplace-Preset ohne Inhalt (Liste und Detail),
 *  schemas/fixtures/marketplace/{list,detail}.json. */
export interface MarketplacePreset {
  id: string;
  name: string;
  genre: PresetGenre | null;
  description: string | null;
  author: PresetAuthor;
  publishedAt: string;
  downloads: number;
  schemaVersion: number;
  groups: string[];
  previewUrl: string;
}

export interface MarketplaceList {
  items: MarketplacePreset[];
  nextCursor: string | null;
}

/** GET /marketplace/presets/{id}/download (zaehlt den Download). */
export interface MarketplaceDownload extends MarketplacePreset {
  body: PresetBody;
}

/** Eigenes veroeffentlichtes Preset (GET /auth/me/published-presets). */
export interface PublishedPreset {
  id: string;
  name: string;
  status: PresetStatus;
  genre: PresetGenre | null;
  description: string | null;
  schemaVersion: number;
  groups: string[];
  body: PresetBody;
  downloadCount: number;
  reportCount: number;
  publishedAt: string;
  createdAt: string;
  updatedAt: string;
}

export type GetUserFn = () => OidcUser | null | undefined;

export interface MeExport {
  id: string;
  email: string;
  handle: string | null;
  bio: string | null;
  createdAt: string;
  presets: unknown[];
  submittedReports: unknown[];
}

export interface Profile {
  id: string;
  handle: string | null;
  bio: string | null;
}

export interface ProfilePayload {
  handle?: string | null;
  bio?: string | null;
}

export interface MarketplaceListQuery {
  genre?: PresetGenre;
  q?: string;
  sort?: "new" | "popular";
  cursor?: string;
  limit?: number;
}

export interface ApiClient {
  me(): Promise<User>;
  deleteMe(): Promise<void>;
  exportMe(): Promise<MeExport>;

  listMarketplace(query?: MarketplaceListQuery): Promise<MarketplaceList>;
  getMarketplacePreset(id: string): Promise<MarketplacePreset>;
  downloadMarketplacePreset(id: string): Promise<MarketplaceDownload>;
  /** Zurueckziehen (Autor): 204, wiederholbar. */
  withdrawPreset(id: string): Promise<void>;
  reportPreset(id: string, reason: string): Promise<void>;

  getProfile(): Promise<Profile>;
  updateProfile(payload: ProfilePayload): Promise<Profile>;
  getPublishedPresets(): Promise<PublishedPreset[]>;

  // Admin
  /** Eine Seite der Nutzerliste; `total` aus X-Total-Count. */
  adminListUsers(page?: PageQuery): Promise<Paged<AdminUser>>;
  adminPatchUser(id: string, isDisabled: boolean): Promise<AdminUser>;
  adminStats(): Promise<AdminStats>;
  adminListReportedPresets(): Promise<AdminReportedPreset[]>;
  adminClearPresetReports(id: string): Promise<PublishedPreset>;
}

/** Seitenauswahl fuer paginierte Listen (Backend: limit/offset). */
export interface PageQuery {
  limit?: number;
  offset?: number;
}

/** Eine Seite plus Gesamtzahl (Header X-Total-Count). */
export interface Paged<T> {
  items: T[];
  total: number;
}

export interface AdminUser {
  id: string;
  email: string;
  handle: string | null;
  isDisabled: boolean;
  presetCount: number;
  publishedPresetCount: number;
  createdAt: string;
}

export interface AdminStats {
  userCount: number;
  userDisabledCount: number;
  presetCount: number;
  presetPublishedCount: number;
  presetsByStatus: Partial<Record<PresetStatus, number>>;
  downloadsTotal: number;
  downloadsToday: number;
  reportOpenCount: number;
}

export interface AdminReport {
  reason: string;
  createdAt: string;
}

export interface AdminReportedPreset {
  id: string;
  name: string;
  description: string | null;
  genre: PresetGenre | null;
  status: PresetStatus;
  reportCount: number;
  ownerId: string;
  ownerEmail: string;
  ownerIsDisabled: boolean;
  updatedAt: string;
  reports: AdminReport[];
}

/** ApiError.code bei 401, wenn der stille Renew gescheitert ist: die Sitzung
 *  ist abgelaufen, nur eine Neuanmeldung hilft. */
export const SESSION_EXPIRED_CODE = "session_expired";

export interface ApiClientOptions {
  baseUrl: string;
  getUser: GetUserFn;
  fetch?: typeof fetch;
  /** 401 (ausser `reauth_required`): Token still erneuern. Liefert den
   *  erneuerten User (dann genau ein Wiederholungsversuch) oder null. */
  onUnauthorized?: () => Promise<OidcUser | null | undefined>;
}

export function createApiClient(options: ApiClientOptions): ApiClient {
  const fetchImpl = options.fetch ?? fetch;
  const base = options.baseUrl.replace(/\/$/, "");

  async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
    const res = await send(path, init);
    if (res.status === 204) {
      return undefined as T;
    }
    return (await res.json()) as T;
  }

  /** GET einer paginierten Liste: Seite + Gesamtzahl aus X-Total-Count.
   *  Fehlt der Header, ist die Seite die letzte (offset + Laenge). */
  async function requestPage<T>(
    path: string,
    params: URLSearchParams,
    page: PageQuery,
  ): Promise<Paged<T>> {
    if (page.limit !== undefined) params.set("limit", String(page.limit));
    if (page.offset !== undefined) params.set("offset", String(page.offset));
    const qs = params.toString();
    const res = await send(`${path}${qs ? `?${qs}` : ""}`);
    const items = (await res.json()) as T[];
    const header = Number.parseInt(res.headers.get("X-Total-Count") ?? "", 10);
    const total = Number.isFinite(header) ? header : (page.offset ?? 0) + items.length;
    return { items, total };
  }

  // Laufender stiller Renew: parallele 401er teilen sich einen Versuch.
  let renewing: Promise<OidcUser | null | undefined> | null = null;
  // Token, fuer das ein Renew gescheitert ist (Sitzung abgelaufen). Solange
  // getUser() dasselbe Token liefert, kein weiterer Renew-Versuch — sonst
  // loeste jeder Retry einen kompletten Refresh/iframe-Versuch aus.
  // Ein neues Token (USER_LOADED, z. B. Neuanmeldung) hebt die Sperre auf.
  let expiredToken: string | null = null;
  function renewOnce(): Promise<OidcUser | null | undefined> {
    const hook = options.onUnauthorized;
    if (!hook) return Promise.resolve(null);
    renewing ??= hook()
      .catch(() => null)
      .finally(() => {
        renewing = null;
      });
    return renewing;
  }

  async function send(
    path: string,
    init: RequestInit = {},
    renewedUser?: OidcUser,
  ): Promise<Response> {
    const headers = new Headers(init.headers);
    const user = renewedUser ?? options.getUser();
    if (user?.access_token) {
      headers.set("Authorization", `Bearer ${user.access_token}`);
    }
    // FormData: Browser setzt Content-Type samt Multipart-Boundary selbst.
    if (init.body && !(init.body instanceof FormData) && !headers.has("Content-Type")) {
      headers.set("Content-Type", "application/json");
    }

    let res: Response;
    try {
      res = await fetchImpl(`${base}${path}`, { ...init, headers });
    } catch (err) {
      // Abbruch durch den Aufrufer unveraendert weiterreichen.
      if (err instanceof DOMException && err.name === "AbortError") throw err;
      // Netzwerkfehler (offline, DNS, CORS) -> einheitlicher ApiError mit
      // Status 0, damit Aufrufer nicht auf „Failed to fetch" angewiesen sind.
      throw new ApiError(0, "Netzwerkfehler – Server nicht erreichbar.", "NETWORK_ERROR");
    }

    if (!res.ok) {
      // HTTP/2 liefert oft keinen statusText -> Status-Code als Fallback.
      const fallback = res.statusText || `Serverfehler (HTTP ${res.status})`;
      const raw: unknown = await res.json().catch(() => null);
      const body =
        raw && typeof raw === "object" ? (raw as { detail?: unknown; code?: unknown }) : {};
      // Abgelaufenes Token (z. B. stiller Renew verpasst): einmal erneuern und
      // wiederholen. reauth_required braucht eine echte Anmeldung (DELETE /me).
      let code = errorCode(body);
      if (
        res.status === 401 &&
        renewedUser === undefined &&
        body.code !== "reauth_required" &&
        options.onUnauthorized
      ) {
        const sentToken = user?.access_token ?? "";
        if (expiredToken !== sentToken) {
          const renewed = await renewOnce();
          if (renewed?.access_token) return send(path, init, renewed);
          expiredToken = sentToken;
        }
        code = SESSION_EXPIRED_CODE;
      }
      throw new ApiError(res.status, formatErrorDetail(body.detail) ?? fallback, code);
    }
    return res;
  }

  return {
    me: () => request<User>("/auth/me"),
    deleteMe: () => request<void>("/auth/me", { method: "DELETE" }),
    exportMe: () => request<MeExport>("/auth/me/export"),

    listMarketplace: (query = {}) => {
      const p = new URLSearchParams();
      if (query.genre) p.set("genre", query.genre);
      if (query.q) p.set("q", query.q);
      if (query.sort) p.set("sort", query.sort);
      if (query.cursor) p.set("cursor", query.cursor);
      if (query.limit !== undefined) p.set("limit", String(query.limit));
      const qs = p.toString();
      return request<MarketplaceList>(`/marketplace/presets${qs ? `?${qs}` : ""}`);
    },
    getMarketplacePreset: (id) =>
      request<MarketplacePreset>(`/marketplace/presets/${encodeURIComponent(id)}`),
    downloadMarketplacePreset: (id) =>
      request<MarketplaceDownload>(`/marketplace/presets/${encodeURIComponent(id)}/download`),
    withdrawPreset: (id) =>
      request<void>(`/marketplace/presets/${encodeURIComponent(id)}`, { method: "DELETE" }),
    reportPreset: (id, reason) =>
      request<void>(`/marketplace/presets/${encodeURIComponent(id)}/report`, {
        method: "POST",
        body: JSON.stringify({ reason }),
      }),

    getProfile: () => request<Profile>("/auth/me/profile"),
    updateProfile: (payload) =>
      request<Profile>("/auth/me/profile", {
        method: "PATCH",
        body: JSON.stringify(payload),
      }),
    getPublishedPresets: () => request<PublishedPreset[]>("/auth/me/published-presets"),

    adminListUsers: (page = {}) =>
      requestPage<AdminUser>("/admin/users", new URLSearchParams(), page),
    adminPatchUser: (id, isDisabled) =>
      request<AdminUser>(`/admin/users/${encodeURIComponent(id)}`, {
        method: "PATCH",
        body: JSON.stringify({ isDisabled }),
      }),
    adminStats: () => request<AdminStats>("/admin/stats"),
    adminListReportedPresets: () =>
      request<AdminReportedPreset[]>("/admin/presets/reported"),
    adminClearPresetReports: (id) =>
      request<PublishedPreset>(`/admin/presets/${encodeURIComponent(id)}/clear-reports`, {
        method: "POST",
      }),
  };
}
