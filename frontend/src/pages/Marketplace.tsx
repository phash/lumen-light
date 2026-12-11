/**
 * Preset-Marketplace (F1).
 *
 * Liste oeffentlicher Presets mit Genre-Filter, Suche, Sort, Pagination.
 * Karten-Klick oeffnet Detail-Modal mit Anwenden / Zu-Presets-Kopieren /
 * Melden. Anwenden merkt das Preset fuer das naechste Bild vor
 * (editor/pendingPreset.ts) und kehrt in den Editor zurueck — zum Bild,
 * von dem der Editor-Link kam, sonst in den leeren Editor.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { useAuth } from "react-oidc-context";
import { useLocation, useNavigate } from "react-router-dom";

import {
  ApiError,
  type MarketplaceDetail,
  type MarketplaceListItem,
  type PresetGenre,
} from "../api/client";
import { useApi } from "../api/use-api";
import AutoFocusButton from "../components/AutoFocusButton";
import Modal from "../components/Modal";
import { useFocusRequest } from "../hooks/useFocusRequest";
import { usePageMeta } from "../hooks/usePageMeta";
import { CONTENT } from "../i18n/content";
import { defaultAdjustments } from "../editor/adjustments";
import { wireToMasks } from "../editor/maskSerializer";
import { setPendingPreset } from "../editor/pendingPreset";
import { useEditorStore } from "../editor/store";

import { ALL_GENRES, GENRE_LABEL } from "../editor/genreLabel";
import MarketplaceIntro from "./MarketplaceIntro";

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** Bibliotheksbild aus dem Router-State des Editor-Links (nur UUIDs). */
function readReturnImageId(state: unknown): string | null {
  if (!state || typeof state !== "object") return null;
  const { returnImageId } = state as Record<string, unknown>;
  return typeof returnImageId === "string" && UUID_RE.test(returnImageId)
    ? returnImageId
    : null;
}

export default function Marketplace() {
  usePageMeta(CONTENT.de.marketplace.title);
  const api = useApi();
  const navigate = useNavigate();
  const location = useLocation();
  const returnImageId = readReturnImageId(location.state);
  const [genre, setGenre] = useState<PresetGenre | "">("");
  const [q, setQ] = useState("");
  const [debouncedQ, setDebouncedQ] = useState("");
  const [sort, setSort] = useState<"new" | "popular">("new");
  const [items, setItems] = useState<MarketplaceListItem[]>([]);
  const [cursor, setCursor] = useState<string | null>(null);
  // Initial true: zwischen Mount und erstem Fetch sehen wir sonst den
  // Empty-State faelschlich.
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<MarketplaceDetail | null>(null);
  // ID der Karte, deren Detail gerade geladen wird (Lade-Feedback).
  const [detailLoadingId, setDetailLoadingId] = useState<string | null>(null);
  // Welcher Ladevorgang fehlschlug — steuert „Erneut versuchen".
  const [failed, setFailed] = useState<"list" | "more" | null>(null);
  // Erhoehen erzwingt ein Neuladen der Liste (Retry).
  const [reloadKey, setReloadKey] = useState(0);

  // Debounce-Suche, damit jede Tastatur-Eingabe nicht das Backend trifft.
  useEffect(() => {
    const t = window.setTimeout(() => setDebouncedQ(q), 300);
    return () => window.clearTimeout(t);
  }, [q]);

  const reqIdRef = useRef(0);
  useEffect(() => {
    const reqId = ++reqIdRef.current;
    // Datenfetch beim Filter-/Sort-Wechsel — set-state-in-effect ist hier
    // beabsichtigt (Loading/Error-Synchronisation). Spaeter ggf. TanStack Query.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setLoading(true);
    setError(null);
    setFailed(null);
    api
      .listMarketplacePresets({
        genre: genre || undefined,
        q: debouncedQ || undefined,
        sort,
      })
      .then((res) => {
        if (reqId !== reqIdRef.current) return;
        setItems(res.items);
        setCursor(res.nextCursor);
      })
      .catch((err: unknown) => {
        if (reqId !== reqIdRef.current) return;
        setError(err instanceof Error ? err.message : "Laden fehlgeschlagen");
        setFailed("list");
      })
      .finally(() => {
        if (reqId === reqIdRef.current) setLoading(false);
      });
  }, [api, genre, debouncedQ, sort, reloadKey]);

  const onLoadMore = useCallback(() => {
    if (!cursor) return;
    const reqId = ++reqIdRef.current;
    setLoading(true);
    setError(null);
    setFailed(null);
    api
      .listMarketplacePresets({
        genre: genre || undefined,
        q: debouncedQ || undefined,
        sort,
        cursor,
      })
      .then((res) => {
        if (reqId !== reqIdRef.current) return;
        setItems((prev) => [...prev, ...res.items]);
        setCursor(res.nextCursor);
      })
      .catch((err: unknown) => {
        if (reqId !== reqIdRef.current) return;
        setError(err instanceof Error ? err.message : "Laden fehlgeschlagen");
        setFailed("more");
      })
      .finally(() => {
        if (reqId === reqIdRef.current) setLoading(false);
      });
  }, [api, cursor, genre, debouncedQ, sort]);

  const onRetry = () => {
    if (failed === "more") onLoadMore();
    else setReloadKey((k) => k + 1);
  };

  const openDetail = useCallback(
    async (id: string) => {
      setDetailLoadingId(id);
      try {
        const detail = await api.getMarketplacePreset(id);
        setSelected(detail);
      } catch (err) {
        setError(err instanceof Error ? err.message : "Detail-Laden fehlgeschlagen");
      } finally {
        setDetailLoadingId(null);
      }
    },
    [api],
  );

  return (
    <section data-testid="page-marketplace" className="px-8 py-8 max-w-6xl mx-auto">
      <MarketplaceIntro lang="de" />
      <h2 className="text-3xl text-stone-100">Marketplace</h2>
      <p className="mt-2 text-sm text-stone-400">
        Öffentliche Presets aus der Community — anwenden, zu deinen Presets
        kopieren oder melden.
      </p>

      <div className="mt-6 flex flex-wrap items-center gap-2">
        <button
          type="button"
          data-testid="marketplace-genre-all"
          onClick={() => setGenre("")}
          aria-pressed={genre === ""}
          className={genreBtn(genre === "")}
        >
          Alle
        </button>
        {ALL_GENRES.map((g) => (
          <button
            key={g}
            type="button"
            data-testid={`marketplace-genre-${g}`}
            onClick={() => setGenre(g)}
            aria-pressed={genre === g}
            className={genreBtn(genre === g)}
          >
            {GENRE_LABEL[g]}
          </button>
        ))}
        <div className="flex-1" />
        <select
          value={sort}
          onChange={(e) => setSort(e.target.value as "new" | "popular")}
          data-testid="marketplace-sort"
          aria-label="Sortierung"
          className="bg-stone-900 border border-stone-700 text-stone-300 text-sm px-2 py-1.5"
        >
          <option value="new">Neu</option>
          <option value="popular">Beliebt</option>
        </select>
        <input
          type="search"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          placeholder="Suche …"
          aria-label="Presets durchsuchen"
          data-testid="marketplace-search"
          className="bg-stone-900 border border-stone-700 text-stone-200 text-sm px-3 py-1.5 w-48"
        />
      </div>

      {error && (
        <div className="mt-4 flex flex-wrap items-center gap-3 px-3 py-2 bg-red-900/40 border border-red-800 text-sm">
          <span className="text-red-200" data-testid="marketplace-error" role="alert">
            {error}
          </span>
          {failed && (
            <button
              type="button"
              onClick={onRetry}
              disabled={loading}
              data-testid="marketplace-retry"
              className="px-3 py-1 text-xs uppercase tracking-[0.2em] border border-red-700 text-red-100 hover:bg-red-900/40 disabled:opacity-50"
            >
              Erneut versuchen
            </button>
          )}
        </div>
      )}

      <p role="status" className="sr-only" data-testid="marketplace-status">
        {detailLoadingId
          ? "Preset wird geöffnet …"
          : loading
            ? "Presets werden geladen …"
            : failed
              ? ""
              : `${items.length} ${items.length === 1 ? "Preset" : "Presets"} gefunden`}
      </p>

      <div className="mt-6 grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 gap-4">
        {items.map((item) => (
          <MarketplaceCard
            key={item.id}
            item={item}
            busy={detailLoadingId === item.id}
            onClick={() => void openDetail(item.id)}
          />
        ))}
        {items.length === 0 && loading && (
          <>
            {Array.from({ length: 8 }).map((_, i) => (
              <div
                key={i}
                data-testid="marketplace-skeleton"
                className="bg-stone-900/70 border border-stone-800 overflow-hidden animate-pulse motion-reduce:animate-none"
              >
                <div className="w-full aspect-square bg-stone-800/60" />
                <div className="p-3 space-y-2">
                  <div className="h-3 bg-stone-800 rounded w-3/4" />
                  <div className="h-2 bg-stone-800/60 rounded w-1/2" />
                </div>
              </div>
            ))}
          </>
        )}
        {items.length === 0 && !loading && (
          <div
            className="col-span-full text-stone-400 text-sm py-12 text-center"
            data-testid="marketplace-empty"
          >
            Noch keine Presets in diesem Filter.
            {(genre || q) && (
              <button
                type="button"
                onClick={() => {
                  setGenre("");
                  setQ("");
                }}
                data-testid="marketplace-empty-reset"
                className="ml-2 underline text-amber-200 hover:text-amber-100"
              >
                Alle anzeigen
              </button>
            )}
          </div>
        )}
      </div>

      {cursor && (
        <div className="mt-8 flex justify-center">
          <button
            type="button"
            onClick={onLoadMore}
            disabled={loading}
            data-testid="marketplace-load-more"
            className="px-6 py-2 text-xs uppercase tracking-[0.2em] border border-stone-700 text-stone-300 hover:border-amber-300/40 disabled:opacity-50"
          >
            {loading ? "Lädt …" : "Mehr laden"}
          </button>
        </div>
      )}

      {selected && (
        <DetailModal
          detail={selected}
          onClose={() => setSelected(null)}
          returnImageId={returnImageId}
          onApplied={() => {
            void navigate(
              returnImageId
                ? `/editor?image=${encodeURIComponent(returnImageId)}`
                : "/editor",
            );
          }}
        />
      )}
    </section>
  );
}

// Modul-Ebene statt im Marketplace-Body: sonst bekommt das Modal bei jedem
// Parent-Render eine neue Komponenten-Identitaet -> React unmountet/remountet
// es und verliert busy/feedback/reportReason (M4-Review-Finding).
function DetailModal({
  detail,
  onClose,
  onApplied,
  returnImageId,
}: {
  detail: MarketplaceDetail;
  onClose: () => void;
  onApplied: () => void;
  /** Bild, auf das das Preset nach dem Zurueckkehren angewendet wird. */
  returnImageId: string | null;
}) {
    const api = useApi();
    const auth = useAuth();
    const navigate = useNavigate();
    const location = useLocation();
    const [busy, setBusy] = useState<"apply" | "fork" | "report" | null>(null);
    const [feedback, setFeedback] = useState<string | null>(null);
    const [reportReason, setReportReason] = useState("");
    // Inline-Rueckfrage statt window.confirm, wenn die aktuelle
    // Bearbeitung ueberschrieben wuerde.
    const [confirmOverwrite, setConfirmOverwrite] = useState(false);
    const requestFocus = useFocusRequest();

    // Browsen ist oeffentlich; Aktionen brauchen ein Konto. Anonyme User
    // werden zur Anmeldung geschickt (mit Rueck-Pfad wie in RequireAuth),
    // statt einen 401 zu provozieren.
    const requireLogin = (): boolean => {
      if (auth.isAuthenticated) return false;
      void navigate("/login", { state: { from: location } });
      return true;
    };

    const onApply = async (force = false) => {
      if (requireLogin()) return;
      // Schutz vor unbeabsichtigtem Verlust: kehrt "Anwenden" zu einem
      // bearbeiteten Bild zurueck (Editor-Link), vor dem Ueberschreiben
      // nachfragen. Der Store haelt dann noch dessen Stand.
      const current = useEditorStore.getState();
      const dirty =
        returnImageId !== null &&
        (current.masks.length > 0 ||
        Object.entries(current.adjustments).some(([k, v]) => {
          if (k === "hsl" || k === "toneCurve") return v !== null;
          // Prozessversion ist kein Regler, sondern Pipeline-Wahl.
          if (k === "processVersion") return false;
          // N5: gegen den Standardwert (noiseReductionDetail = 0.5), nicht gegen 0.
          const standard = (defaultAdjustments() as unknown as Record<string, unknown>)[k];
          return typeof v === "number" && Math.abs(v - (typeof standard === "number" ? standard : 0)) > 1e-4;
        }));
      if (dirty && !force) {
        setConfirmOverwrite(true);
        return;
      }
      setConfirmOverwrite(false);
      setBusy("apply");
      try {
        const res = await api.applyMarketplacePreset(detail.id);
        // Nicht direkt in den Store: der naechste Bild-Load setzt ihn zurueck.
        setPendingPreset({
          name: detail.name,
          adjustments: res.adjustments,
          masks: wireToMasks(res.masks),
        });
        onApplied();
      } catch (err) {
        setFeedback(err instanceof Error ? err.message : "Anwenden fehlgeschlagen");
      } finally {
        setBusy(null);
      }
    };

    const onFork = async () => {
      if (requireLogin()) return;
      setBusy("fork");
      try {
        await api.forkMarketplacePreset(detail.id);
        setFeedback("Zu deinen Presets hinzugefügt.");
      } catch (err) {
        setFeedback(err instanceof Error ? err.message : "Kopieren fehlgeschlagen");
      } finally {
        setBusy(null);
      }
    };

    const onReport = async () => {
      if (requireLogin()) return;
      const reason = reportReason.trim();
      if (reason.length < 1) return;
      setBusy("report");
      try {
        await api.reportMarketplacePreset(detail.id, reason);
        setFeedback("Meldung gesendet — danke.");
      } catch (err) {
        if (err instanceof ApiError && err.status === 409) {
          setFeedback("Du hast dieses Preset bereits gemeldet.");
        } else {
          setFeedback(err instanceof Error ? err.message : "Melden fehlgeschlagen");
        }
      } finally {
        setBusy(null);
      }
    };

    return (
      <Modal
        onClose={onClose}
        testId="marketplace-detail-modal"
        labelledBy="marketplace-detail-title"
        backdropClassName="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4"
        cardClassName="bg-stone-950 border border-stone-700 max-w-2xl w-full max-h-[90vh] overflow-y-auto"
      >
          {detail.previewUrl ? (
            <img
              src={detail.previewUrl}
              alt={`Vorschau: ${detail.name}`}
              className="w-full h-64 object-contain bg-stone-900"
            />
          ) : (
            <div className="w-full h-64 bg-stone-900" />
          )}
          <div className="p-5 space-y-3 text-stone-300">
            <div className="flex items-start justify-between gap-3">
              <div>
                <h2 id="marketplace-detail-title" className="text-xl text-stone-100">{detail.name}</h2>
                <p className="text-sm text-stone-400">
                  {detail.creatorHandle ? `@${detail.creatorHandle}` : "Anonym"}
                  {detail.genre ? ` · ${GENRE_LABEL[detail.genre]}` : ""}
                </p>
              </div>
              <span className="text-xs text-stone-400 tabular-nums">
                {detail.applyCount} Anwendungen
              </span>
            </div>
            {detail.description && (
              <p className="text-sm whitespace-pre-wrap">{detail.description}</p>
            )}
            {detail.creatorBio && (
              <p className="text-xs text-stone-400 italic">{detail.creatorBio}</p>
            )}

            <div role="status" className="text-xs text-amber-200">
              {feedback}
            </div>

            {confirmOverwrite && (
              <div
                data-testid="marketplace-overwrite-confirm"
                className="border border-amber-300/40 bg-amber-200/5 p-3 text-xs space-y-2"
              >
                <p className="text-stone-200">
                  Deine aktuelle Bearbeitung wird durch dieses Preset
                  überschrieben. Fortfahren?
                </p>
                <div className="flex gap-2">
                  <AutoFocusButton
                    data-testid="marketplace-overwrite-yes"
                    disabled={busy !== null}
                    onClick={() => void onApply(true)}
                    className="px-3 py-1 uppercase tracking-[0.2em] bg-amber-200/15 border border-amber-300 text-amber-200 hover:bg-amber-200/25 disabled:opacity-50"
                  >
                    Überschreiben
                  </AutoFocusButton>
                  <button
                    type="button"
                    data-testid="marketplace-overwrite-no"
                    onClick={() => {
                      setConfirmOverwrite(false);
                      requestFocus("marketplace-apply");
                    }}
                    className="px-3 py-1 uppercase tracking-[0.2em] text-stone-400 hover:text-stone-200"
                  >
                    Abbrechen
                  </button>
                </div>
              </div>
            )}

            {!auth.isAuthenticated && (
              <p
                className="text-xs text-amber-200/80"
                data-testid="marketplace-anon-hint"
              >
                Melde dich an, um dieses Preset anzuwenden, zu kopieren oder zu
                melden.
              </p>
            )}

            <div className="flex flex-wrap gap-2 pt-2">
              <button
                type="button"
                disabled={busy !== null}
                onClick={() => void onApply()}
                data-testid="marketplace-apply"
                className="px-4 py-2 text-xs uppercase tracking-[0.2em] bg-amber-200/15 border border-amber-300 text-amber-200 hover:bg-amber-200/25 disabled:opacity-50"
              >
                Anwenden
              </button>
              <button
                type="button"
                disabled={busy !== null}
                onClick={() => void onFork()}
                data-testid="marketplace-fork"
                className="px-4 py-2 text-xs uppercase tracking-[0.2em] border border-stone-700 text-stone-300 hover:border-amber-300/40 disabled:opacity-50"
              >
                Zu meinen Presets
              </button>
              <button
                type="button"
                onClick={onClose}
                className="px-4 py-2 text-xs uppercase tracking-[0.2em] text-stone-400 hover:text-stone-200"
              >
                Schließen
              </button>
            </div>

            <details className="pt-2 text-xs">
              <summary className="cursor-pointer text-stone-400 hover:text-stone-200">
                Melden
              </summary>
              <div className="mt-2 space-y-2">
                <label htmlFor="marketplace-report-reason" className="sr-only">
                  Grund der Meldung
                </label>
                <textarea
                  id="marketplace-report-reason"
                  value={reportReason}
                  onChange={(e) => setReportReason(e.target.value)}
                  rows={2}
                  maxLength={500}
                  placeholder="Grund — Spam, Plagiat, NSFW …"
                  className="w-full bg-stone-900 border border-stone-700 text-stone-200 p-2"
                  data-testid="marketplace-report-reason"
                />
                <button
                  type="button"
                  disabled={busy !== null || reportReason.trim().length === 0}
                  onClick={() => void onReport()}
                  data-testid="marketplace-report-submit"
                  className="px-3 py-1 uppercase tracking-[0.2em] border border-red-900 text-red-300 hover:bg-red-900/20 disabled:opacity-50"
                >
                  Senden
                </button>
              </div>
            </details>
          </div>
      </Modal>
    );
  }

function genreBtn(active: boolean): string {
  return `px-3 py-1.5 text-xs uppercase tracking-[0.2em] border ${
    active
      ? "border-amber-300/60 text-amber-200 bg-amber-200/10"
      : "border-stone-800 text-stone-400 hover:border-amber-300/30"
  }`;
}

function MarketplaceCard({
  item,
  busy,
  onClick,
}: {
  item: MarketplaceListItem;
  busy: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-busy={busy}
      data-testid={`marketplace-card-${item.id}`}
      className={`text-left bg-stone-900/70 border border-stone-800 hover:border-amber-300/40 transition-colors overflow-hidden ${
        busy ? "opacity-60 cursor-progress" : ""
      }`}
    >
      {item.previewUrl ? (
        <img
          src={item.previewUrl}
          alt=""
          className="w-full aspect-square object-cover"
          loading="lazy"
        />
      ) : (
        <div className="w-full aspect-square bg-stone-900" />
      )}
      <div className="p-3 space-y-1">
        <div className="text-stone-200 truncate" title={item.name}>
          {item.name}
        </div>
        <div className="flex items-center justify-between text-[11px] text-stone-400">
          <span>{item.creatorHandle ? `@${item.creatorHandle}` : "Anonym"}</span>
          <span className="tabular-nums">{item.applyCount}×</span>
        </div>
      </div>
    </button>
  );
}
