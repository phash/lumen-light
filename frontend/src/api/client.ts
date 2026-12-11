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
 * FastAPI liefert `detail` als String (HTTPException) ODER als Array von
 * `{msg, loc}`-Objekten (RequestValidationError, 422). Letzteres wuerde sonst
 * als „[object Object]" in der Fehlermeldung landen — hier zu lesbarem Text
 * zusammenfassen (relevant z.B. beim YAML-Import).
 */
function formatErrorDetail(detail: unknown): string | null {
  if (typeof detail === "string") return detail;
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

export interface User {
  id: string;
  email: string;
  createdAt: string;
}

export interface HslAxisWire {
  red: number;
  orange: number;
  yellow: number;
  green: number;
  aqua: number;
  blue: number;
  violet: number;
  magenta: number;
}

export interface HslAdjustmentsWire {
  hue: HslAxisWire;
  saturation: HslAxisWire;
  luminance: HslAxisWire;
}

export interface ToneCurveWire {
  points: ReadonlyArray<{ x: number; y: number }>;
}

export interface Adjustments {
  exposure: number;
  contrast: number;
  highlights: number;
  shadows: number;
  whites: number;
  blacks: number;
  temperature: number;
  tint: number;
  vibrance: number;
  saturation: number;
  sharpness: number;
  noiseReduction: number;
  // Phase G — muessen mit backend/schemas/adjustments.schema.json und
  // src/editor/adjustments.ts synchron bleiben (Sync-Test:
  // tests/adjustments-wire-sync.test.ts).
  highlightRecovery: number;
  localContrast: number;
  // N5: nur Desktop (Entrauschen Farbe/Detail), optional mit Default 0 / 0.5.
  noiseReductionColor?: number;
  noiseReductionDetail?: number;
  // H1: 1 = Display-Raum-Pipeline, 2 = szenenbezogen. null/fehlend =
  // nicht gesetzt (Lightroom-Semantik): Presets ohne Version lassen die
  // Version des Bildes unangetastet. Edit-States liefert das Backend immer
  // mit konkreter Version (fehlt = 1).
  processVersion?: 1 | 2 | null;
  hsl: HslAdjustmentsWire | null;
  toneCurve: ToneCurveWire | null;
}

export interface PresetMaskLocalAdjustments {
  exposure: number;
  contrast: number;
  saturation: number;
  temperature: number;
}

export interface PresetMaskLinearGeometry {
  p1: { u: number; v: number };
  p2: { u: number; v: number };
  feather: number;
}

export interface PresetMaskRadialGeometry {
  center: { u: number; v: number };
  rx: number;
  ry: number;
  feather: number;
}

export interface PresetMaskLinear {
  type: "linear";
  mask: PresetMaskLinearGeometry;
  localAdj: PresetMaskLocalAdjustments;
}

export interface PresetMaskRadial {
  type: "radial";
  mask: PresetMaskRadialGeometry;
  localAdj: PresetMaskLocalAdjustments;
}

export type PresetMask = PresetMaskLinear | PresetMaskRadial;

export type PresetVisibility = "private" | "public";

export type PresetGenre =
  | "portrait"
  | "landscape"
  | "city"
  | "nature"
  | "animals"
  | "sports"
  | "blackandwhite"
  | "other";

export interface Preset {
  id: string;
  name: string;
  adjustments: Adjustments;
  masks: PresetMask[];
  geometry: PresetGeometryWire | null;
  visibility: PresetVisibility;
  genre: PresetGenre | null;
  description: string | null;
  previewImageId: string | null;
  publishedAt: string | null;
  applyCount: number;
  reportCount: number;
  createdAt: string;
  updatedAt: string;
}

export interface PresetWritePayload {
  name: string;
  adjustments: Adjustments;
  masks?: PresetMask[];
  geometry?: PresetGeometryWire | null;
  visibility?: PresetVisibility;
  genre?: PresetGenre | null;
  description?: string | null;
  previewImageId?: string | null;
}

export type UploadState = "pending" | "ready" | "failed";

export interface Image {
  id: string;
  originalFilename: string;
  contentType: string;
  sizeBytes: number | null;
  uploadState: UploadState;
  createdAt: string;
  confirmedAt: string | null;
  /** H2a: signierte URL des 400-px-Vorschaubilds; null = noch keins. */
  thumbUrl?: string | null;
  /** H2a: signierte URL des 1600-px-Vorschaubilds; null = noch keins. */
  previewUrl?: string | null;
  /** H2b: 0 = unbewertet, sonst 1..5 Sterne. Fehlt bei alten Fixtures -> 0. */
  rating?: number;
  /** H2b: Farblabel; null = keins. */
  colorLabel?: ColorLabel | null;
  /** H2b: Markierung (Pick/Reject). */
  flag?: ImageFlag;
}

/** H2b: Farblabels (Backend-CHECK in Migration 014). */
export type ColorLabel = "red" | "yellow" | "green" | "blue" | "purple";
/** H2d: Filterwert fuer GET /images; "none" = Bilder ohne Farblabel. */
export type ColorLabelFilter = ColorLabel | "none";
/** H2b: Markierung eines Bildes. */
export type ImageFlag = "none" | "pick" | "reject";

/** H2b: PATCH-Body fuer Bewertung/Label/Markierung. Nur gesetzte Felder
 *  aendern sich; `colorLabel: null` loescht das Label. */
export interface ImageMetaPatch {
  rating?: number;
  colorLabel?: ColorLabel | null;
  flag?: ImageFlag;
}

export type ImageSort = "created_desc" | "created_asc" | "rating_desc" | "name_asc";

/** H2b: serverseitige Filter/Sortierung fuer GET /images. */
export interface ImageListQuery {
  minRating?: number;
  colorLabels?: readonly ColorLabelFilter[];
  flag?: ImageFlag;
  sort?: ImageSort;
}

/** Query-String-Teil (ohne state/limit/offset) fuer GET /images. */
export function imageListParams(query: ImageListQuery = {}): URLSearchParams {
  const p = new URLSearchParams();
  if (query.minRating) p.set("minRating", String(query.minRating));
  for (const label of query.colorLabels ?? []) p.append("colorLabel", label);
  if (query.flag) p.set("flag", query.flag);
  if (query.sort && query.sort !== "created_desc") p.set("sort", query.sort);
  return p;
}

export interface ImageInit {
  id: string;
  /** Pre-Signed POST: multipart/form-data mit allen uploadFields + "file". */
  uploadUrl: string;
  uploadFields: Record<string, string>;
  expiresIn: number;
}

export interface ImageUrl {
  url: string;
  expiresIn: number;
}

// Persistierter Editor-Bearbeitungsstand (C1, Multi-Device). Spiegelt das
// Backend-Schema `ImageEditState`. Crop/Lens-Geometrie wird vom Backend
// opak (JSONB) durchgereicht — die Pixel-Logik lebt im Frontend.
export interface CropRectWire {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

export interface LensCorrectionWire {
  distortion: number;
  vignette: number;
  tcaR: number;
  tcaB: number;
}

export interface PresetGeometryWire {
  crop: CropRectWire | null;
  straightenAngle: number;
  lensCorrection: LensCorrectionWire | null;
  lensProfileId: string | null;
  manualLensOverride: boolean;
}

export interface ImageEditState {
  adjustments: Adjustments;
  masks: PresetMask[];
  crop: CropRectWire | null;
  straightenAngle: number;
  lensCorrection: LensCorrectionWire | null;
  lensProfileId: string | null;
  manualLensOverride: boolean;
}

/** GET /images/{id}/edit: gespeicherter Stand plus Revision (optimistisches
 *  Locking, Security-Audit 2026-11). */
export interface StoredImageEdit extends ImageEditState {
  revision: number;
}

export type GetUserFn = () => OidcUser | null | undefined;

export type ImageStateFilter = "ready" | "pending" | "all";

export interface MeExportReport {
  id: string;
  presetId: string;
  reason: string;
  createdAt: string;
}

export interface MeExport {
  id: string;
  email: string;
  handle: string | null;
  bio: string | null;
  createdAt: string;
  presets: Preset[];
  images: Array<Image & { downloadUrl: string; downloadUrlExpiresIn: number }>;
  submittedReports: MeExportReport[];
}

export interface MarketplaceListItem {
  id: string;
  name: string;
  genre: PresetGenre | null;
  description: string | null;
  creatorHandle: string | null;
  applyCount: number;
  publishedAt: string;
  previewUrl: string | null;
}

export interface MarketplaceList {
  items: MarketplaceListItem[];
  nextCursor: string | null;
}

export interface MarketplaceDetail extends MarketplaceListItem {
  creatorBio: string | null;
}

export interface MarketplaceApply {
  adjustments: Adjustments;
  masks: PresetMask[];
}

export interface BatchApplyResult {
  applied: number;
  total: number;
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
  listPresets(): Promise<Preset[]>;
  createPreset(payload: PresetWritePayload): Promise<Preset>;
  updatePreset(id: string, payload: PresetWritePayload): Promise<Preset>;
  deletePreset(id: string): Promise<void>;
  applyPresetBatch(
    id: string,
    payload: { imageIds: string[]; groups: string[] },
  ): Promise<BatchApplyResult>;

  /** Sammelt alle Seiten ein; `query` (H2b) wird an jede Seite gereicht. */
  listImages(state?: ImageStateFilter, query?: ImageListQuery): Promise<Image[]>;
  /** H2b: Bewertung/Label/Markierung eines Bildes setzen. */
  updateImage(id: string, patch: ImageMetaPatch): Promise<Image>;
  /** H2b: dasselbe fuer bis zu 500 Bilder; alles oder nichts (404). */
  updateImages(ids: readonly string[], patch: ImageMetaPatch): Promise<Image[]>;
  initUpload(filename: string, contentType: string, sizeBytes: number): Promise<ImageInit>;
  confirmUpload(id: string): Promise<Image>;
  getImageUrl(id: string): Promise<ImageUrl>;
  deleteImage(id: string): Promise<void>;
  /** Gespeicherten Bearbeitungsstand laden; null wenn keiner existiert (404).
   *  Merkt sich die Revision fuer den naechsten putImageEdit. */
  getImageEdit(id: string): Promise<StoredImageEdit | null>;
  /** Bearbeitungsstand speichern — debounced Autosave aus dem Editor.
   *  Schickt die zuletzt bekannte Revision mit (0 = noch kein Stand); hat
   *  jemand anderes inzwischen gespeichert, kommt ApiError 409 und der
   *  Aufrufer laedt per getImageEdit neu.
   *  Saves pro Bild laufen nacheinander: ein neuer PUT wartet auf den
   *  laufenden und nutzt dessen Revision (nie geraten).
   *  `keepalive` laesst den Request das Entladen der Seite ueberleben
   *  (Flush bei Unmount/Bildwechsel). `unloading` (pagehide): sofort mit
   *  der zuletzt bestaetigten Revision senden statt zu warten; ein 409 ist
   *  dann hingenommen, der naechste Load zeigt den Server-Stand. */
  putImageEdit(
    id: string,
    state: ImageEditState,
    options?: { keepalive?: boolean; unloading?: boolean },
  ): Promise<void>;
  /** H2a: Vorschaubild (JPEG, max. 1 MB) hochladen; der Server kodiert es
   *  neu (400/1600 px) und ersetzt den bisherigen Satz. */
  putImageThumbnail(id: string, jpeg: Blob): Promise<Image>;

  listMarketplacePresets(query?: MarketplaceListQuery): Promise<MarketplaceList>;
  getMarketplacePreset(id: string): Promise<MarketplaceDetail>;
  applyMarketplacePreset(id: string): Promise<MarketplaceApply>;
  forkMarketplacePreset(id: string): Promise<Preset>;
  reportMarketplacePreset(id: string, reason: string): Promise<void>;

  getProfile(): Promise<Profile>;
  updateProfile(payload: ProfilePayload): Promise<Profile>;
  listPublishedPresets(): Promise<Preset[]>;

  // Feedback (user-facing)
  submitFeedback(payload: FeedbackPayload): Promise<{ id: string | null }>;

  // Admin
  /** Eine Seite der Nutzerliste; `total` aus X-Total-Count. */
  adminListUsers(page?: PageQuery): Promise<Paged<AdminUser>>;
  adminPatchUser(id: string, isDisabled: boolean): Promise<AdminUser>;
  adminStats(): Promise<AdminStats>;
  adminListFeedback(
    status?: AdminFeedbackStatus,
    page?: PageQuery,
  ): Promise<Paged<AdminFeedback>>;
  adminPatchFeedback(id: string, payload: AdminFeedbackPatch): Promise<AdminFeedback>;
  adminListReportedPresets(): Promise<AdminReportedPreset[]>;
  adminClearPresetReports(id: string): Promise<Preset>;
}

export type FeedbackKind = "bug" | "idea" | "other";
export type AdminFeedbackStatus = "new" | "triaged" | "closed";

export interface FeedbackPayload {
  kind: FeedbackKind;
  message: string;
  page?: string | null;
  /** Honeypot — UI laesst leer, Bots fuellen. Wird vom Backend silent
   *  verworfen, falls nicht-leer. */
  website?: string;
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
  imageCount: number;
  feedbackCount: number;
  createdAt: string;
}

export interface AdminStats {
  userCount: number;
  userDisabledCount: number;
  presetCount: number;
  presetPublishedCount: number;
  imageCount: number;
  feedbackOpenCount: number;
  reportOpenCount: number;
}

export interface AdminFeedback {
  id: string;
  userId: string | null;
  userEmail: string | null;
  kind: FeedbackKind;
  message: string;
  page: string | null;
  status: AdminFeedbackStatus;
  adminNotes: string | null;
  createdAt: string;
  updatedAt: string;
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
  visibility: PresetVisibility;
  reportCount: number;
  ownerId: string;
  ownerEmail: string;
  ownerIsDisabled: boolean;
  updatedAt: string;
  reports: AdminReport[];
}

export interface AdminFeedbackPatch {
  status?: AdminFeedbackStatus;
  adminNotes?: string | null;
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

/** Seitengroesse fuer GET /images (= Backend-Maximum). */
const IMAGE_PAGE_LIMIT = 500;

export function createApiClient(options: ApiClientOptions): ApiClient {
  const fetchImpl = options.fetch ?? fetch;
  const base = options.baseUrl.replace(/\/$/, "");
  // Edit-Revisionen pro Bild (Security-Audit 2026-11, Runde 3): zuletzt
  // bestaetigte Revision und die Kette der laufenden PUTs. Revisionen werden
  // nie geraten: ein neuer PUT wartet auf den laufenden und nimmt dessen
  // zurueckgegebene Revision; scheitert der, nimmt er dieselbe Revision wie
  // der gescheiterte (bei 409 also sicher wieder 409 — ein dazwischen
  // speicherndes Geraet X wird nie still ueberschrieben).
  const editRevisions = new Map<string, number>();
  // Ende der Kette pro Bild: liefert die Revision fuer den naechsten PUT.
  const editChains = new Map<string, Promise<number>>();
  // Lade-Generation pro Bild: jedes Laden zaehlt hoch. Ein PUT, der vor dem
  // Laden eingereiht wurde, darf die bestaetigte Revision danach nicht mehr
  // anheben (sein Stand ist nicht der geladene).
  const editLoadGen = new Map<string, number>();

  /** Ein PUT mit fester Revision. Liefert die neue Revision (alter Server
   *  ohne Body: die gesendete). */
  async function sendImageEdit(
    id: string,
    state: ImageEditState,
    revision: number,
    keepalive: boolean,
    loadGen: number,
  ): Promise<number> {
    // undefined: alter Server (204 ohne Body) — dann bleibt die Revision.
    const saved = await request<{ revision: number } | undefined>(
      `/images/${encodeURIComponent(id)}/edit?revision=${revision}`,
      {
        method: "PUT",
        body: JSON.stringify(state),
        ...(keepalive ? { keepalive: true } : {}),
      },
    );
    if (!saved) return revision;
    // Antworten koennen sich ueberholen: nie auf eine aeltere zurueck. Nach
    // einem Laden zaehlt nur noch die geladene Revision.
    if (
      loadGen === (editLoadGen.get(id) ?? 0) &&
      saved.revision > (editRevisions.get(id) ?? 0)
    ) {
      editRevisions.set(id, saved.revision);
    }
    return saved.revision;
  }

  /** Haengt `tail` als neues Kettenende an und raeumt es danach weg. */
  function setEditChain(id: string, tail: Promise<number>): void {
    editChains.set(id, tail);
    void tail.then(() => {
      if (editChains.get(id) === tail) editChains.delete(id);
    });
  }

  /** Nach einem Laden: PUTs, die danach kommen, bauen GENAU auf dem
   *  geladenen Stand auf. Schon eingereihte PUTs behalten ihre Basis (sie
   *  enthalten den alten Stand), spaetere warten auf sie und senden dann die
   *  geladene Revision. Landet ein eingereihter PUT erst nach dem Laden, ist
   *  sein Stand nicht im Editor: der naechste Save bekommt 409, statt ihn
   *  still zu ueberschreiben. War er schon vor dem Laden fertig, enthaelt
   *  die geladene Revision ihn ohnehin. */
  function rebaseEditRevision(id: string, loaded: number): void {
    editLoadGen.set(id, (editLoadGen.get(id) ?? 0) + 1);
    editRevisions.set(id, loaded);
    const prev = editChains.get(id);
    if (prev) setEditChain(id, prev.then(() => loaded));
  }

  function putImageEditChained(
    id: string,
    state: ImageEditState,
    opts: { keepalive?: boolean; unloading?: boolean } | undefined,
  ): Promise<void> {
    const keepalive = opts?.keepalive ?? false;
    const prev = editChains.get(id);
    const confirmed = editRevisions.get(id) ?? 0;
    const loadGen = editLoadGen.get(id) ?? 0;
    // Ausgang eines PUT fuer die Kette: neue Revision oder null (gescheitert).
    const outcome = (put: Promise<number>) =>
      put.then(
        (rev) => rev,
        () => null,
      );
    if (opts?.unloading) {
      // pagehide: warten geht nicht mehr, die Seite ist gleich weg. Sofort
      // mit der zuletzt BESTAETIGTEN Revision senden; hat ein laufender Save
      // inzwischen geklappt, kommt 409 und der Server behaelt den neueren
      // Stand — der naechste Load zeigt ihn (Konflikt statt Raten).
      const put = sendImageEdit(id, state, confirmed, keepalive, loadGen);
      // Lebt die Seite doch weiter (bfcache), warten spaetere PUTs auf beide.
      setEditChain(
        id,
        Promise.all([prev ?? Promise.resolve(confirmed), outcome(put)]).then(
          ([prevRev, own]) => (own === null ? prevRev : Math.max(own, prevRev)),
        ),
      );
      return put.then(() => undefined);
    }
    // Sonst: auf den laufenden PUT warten und dessen Revision nehmen (bei
    // dessen Scheitern dieselbe Revision, die er selbst geschickt hat).
    // Ohne laufenden PUT sofort (synchron) senden, damit die Reihenfolge
    // der Requests der Aufrufreihenfolge entspricht.
    const base = prev ?? Promise.resolve(confirmed);
    const put = prev
      ? prev.then((revision) => sendImageEdit(id, state, revision, keepalive, loadGen))
      : sendImageEdit(id, state, confirmed, keepalive, loadGen);
    setEditChain(
      id,
      Promise.all([base, outcome(put)]).then(([baseRev, own]) => own ?? baseRev),
    );
    return put.then(() => undefined);
  }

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
  // loeste jeder Autosave-Retry einen kompletten Refresh/iframe-Versuch aus.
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
      let code = typeof body.code === "string" ? body.code : undefined;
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
    listPresets: () => request<Preset[]>("/presets"),
    createPreset: (payload) =>
      request<Preset>("/presets", {
        method: "POST",
        body: JSON.stringify({ masks: [], ...payload }),
      }),
    updatePreset: (id, payload) =>
      request<Preset>(`/presets/${encodeURIComponent(id)}`, {
        method: "PUT",
        body: JSON.stringify({ masks: [], ...payload }),
      }),
    deletePreset: (id) =>
      request<void>(`/presets/${encodeURIComponent(id)}`, { method: "DELETE" }),
    applyPresetBatch: (id, payload) =>
      request<BatchApplyResult>(`/presets/${encodeURIComponent(id)}/apply`, {
        method: "POST",
        body: JSON.stringify(payload),
      }),

    listImages: async (state = "ready", query = {}) => {
      // Backend paginiert (max 500 pro Seite) -> alle Seiten einsammeln.
      // Filter/Sortierung gehen an jede Seite (sonst mischt Seite 2 fremde
      // Treffer ein); die Sortierung ist serverseitig per id stabil.
      // Offset-Seiten verschieben sich, wenn zwischen zwei Seiten ein Bild
      // dazukommt (anderer Tab/Geraet) -> doppelte IDs verwerfen, die erste
      // Fundstelle gewinnt. Ausgelassene Bilder zeigt das naechste Laden.
      const all = new Map<string, Image>();
      for (let offset = 0; ; offset += IMAGE_PAGE_LIMIT) {
        const p = imageListParams(query);
        p.set("state", state);
        p.set("limit", String(IMAGE_PAGE_LIMIT));
        p.set("offset", String(offset));
        const page = await request<Image[]>(`/images?${p.toString()}`);
        for (const img of page) if (!all.has(img.id)) all.set(img.id, img);
        if (page.length < IMAGE_PAGE_LIMIT) return [...all.values()];
      }
    },
    updateImage: (id, patch) =>
      request<Image>(`/images/${encodeURIComponent(id)}`, {
        method: "PATCH",
        body: JSON.stringify(patch),
      }),
    updateImages: (ids, patch) =>
      request<Image[]>("/images", {
        method: "PATCH",
        body: JSON.stringify({ ids, ...patch }),
      }),
    initUpload: (filename, contentType, sizeBytes) =>
      request<ImageInit>("/images", {
        method: "POST",
        body: JSON.stringify({ filename, contentType, sizeBytes }),
      }),
    confirmUpload: (id) =>
      request<Image>(`/images/${encodeURIComponent(id)}/confirm`, { method: "POST" }),
    getImageUrl: (id) => request<ImageUrl>(`/images/${encodeURIComponent(id)}/url`),
    deleteImage: (id) =>
      request<void>(`/images/${encodeURIComponent(id)}`, { method: "DELETE" }),
    getImageEdit: async (id) => {
      try {
        const edit = await request<StoredImageEdit>(`/images/${encodeURIComponent(id)}/edit`);
        rebaseEditRevision(id, edit.revision);
        return edit;
      } catch (err) {
        // 404 = noch kein gespeicherter Stand -> Editor startet frisch.
        if (err instanceof ApiError && err.status === 404) {
          rebaseEditRevision(id, 0);
          return null;
        }
        throw err;
      }
    },
    putImageEdit: (id, state, opts) => putImageEditChained(id, state, opts),
    putImageThumbnail: (id, jpeg) => {
      const form = new FormData();
      form.append("file", jpeg, "thumbnail.jpg");
      return request<Image>(`/images/${encodeURIComponent(id)}/thumbnail`, {
        method: "PUT",
        body: form,
      });
    },

    listMarketplacePresets: (query = {}) => {
      const p = new URLSearchParams();
      if (query.genre) p.set("genre", query.genre);
      if (query.q) p.set("q", query.q);
      if (query.sort) p.set("sort", query.sort);
      if (query.cursor) p.set("cursor", query.cursor);
      if (query.limit !== undefined) p.set("limit", String(query.limit));
      const qs = p.toString();
      return request<MarketplaceList>(
        `/marketplace/presets${qs ? `?${qs}` : ""}`,
      );
    },
    getMarketplacePreset: (id) =>
      request<MarketplaceDetail>(`/marketplace/presets/${encodeURIComponent(id)}`),
    applyMarketplacePreset: (id) =>
      request<MarketplaceApply>(`/marketplace/presets/${encodeURIComponent(id)}/apply`, {
        method: "POST",
      }),
    forkMarketplacePreset: (id) =>
      request<Preset>(`/marketplace/presets/${encodeURIComponent(id)}/fork`, { method: "POST" }),
    reportMarketplacePreset: (id, reason) =>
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
    listPublishedPresets: () => request<Preset[]>("/auth/me/published-presets"),

    submitFeedback: (payload) =>
      request<{ id: string | null }>("/feedback", {
        method: "POST",
        body: JSON.stringify(payload),
      }),

    adminListUsers: (page = {}) =>
      requestPage<AdminUser>("/admin/users", new URLSearchParams(), page),
    adminPatchUser: (id, isDisabled) =>
      request<AdminUser>(`/admin/users/${encodeURIComponent(id)}`, {
        method: "PATCH",
        body: JSON.stringify({ isDisabled }),
      }),
    adminStats: () => request<AdminStats>("/admin/stats"),
    adminListFeedback: (status, page = {}) => {
      const p = new URLSearchParams();
      if (status) p.set("status_filter", status);
      return requestPage<AdminFeedback>("/admin/feedback", p, page);
    },
    adminPatchFeedback: (id, payload) =>
      request<AdminFeedback>(`/admin/feedback/${encodeURIComponent(id)}`, {
        method: "PATCH",
        body: JSON.stringify(payload),
      }),
    adminListReportedPresets: () =>
      request<AdminReportedPreset[]>("/admin/presets/reported"),
    adminClearPresetReports: (id) =>
      request<Preset>(`/admin/presets/${encodeURIComponent(id)}/clear-reports`, {
        method: "POST",
      }),
  };
}
