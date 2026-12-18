/**
 * Preset-Marketplace (F1, N9).
 *
 * Liste oeffentlicher Presets mit Genre-Filter, Suche, Sortierung und
 * Cursor-Paginierung. Karten-Klick oeffnet das Detail mit „Als YAML
 * herunterladen“ (Format `lumenProfile: 1`, Import in der Desktop-App) und,
 * nur angemeldet, „Melden“. Anwenden gibt es nur noch in der App.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { useAuth } from "react-oidc-context";
import { Link, useLocation } from "react-router-dom";

import {
  type MarketplacePreset,
  type PresetGenre,
} from "../api/client";
import { useApi } from "../api/use-api";
import Modal from "../components/Modal";
import { usePageMeta } from "../hooks/usePageMeta";
import { CONTENT } from "../i18n/content";
import { presetYamlFile, saveYamlFile } from "../marketplace/downloadYaml";
import { ALL_GENRES, GENRE_LABEL, genreLabel, groupLabel } from "../marketplace/genre";
import { resolvePreviewUrl } from "../marketplace/previewUrl";
import { RUNTIME_CONFIG } from "../runtime-config";
import MarketplaceIntro from "./MarketplaceIntro";

/** Fehlertext fuer den Nutzer: Server-Meldung (ApiError.message) oder Rueckfall. */
function errorText(err: unknown, fallback: string): string {
  return err instanceof Error && err.message ? err.message : fallback;
}

/** Veroeffentlichungsdatum als TT.MM.JJJJ (UTC, wie vom Server geliefert). */
function formatDate(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return new Intl.DateTimeFormat("de-DE", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    timeZone: "UTC",
  }).format(d);
}

function previewSrc(previewUrl: string): string {
  return resolvePreviewUrl(RUNTIME_CONFIG.API_BASE, previewUrl);
}

export default function Marketplace() {
  usePageMeta(CONTENT.de.marketplace.title);
  const api = useApi();
  const [genre, setGenre] = useState<PresetGenre | "">("");
  const [q, setQ] = useState("");
  const [debouncedQ, setDebouncedQ] = useState("");
  const [sort, setSort] = useState<"new" | "popular">("new");
  const [items, setItems] = useState<MarketplacePreset[]>([]);
  const [cursor, setCursor] = useState<string | null>(null);
  // Initial true: zwischen Mount und erstem Fetch sehen wir sonst den
  // Empty-State faelschlich.
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<MarketplacePreset | null>(null);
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
      .listMarketplace({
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
        setError(errorText(err, "Laden fehlgeschlagen"));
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
      .listMarketplace({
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
        setError(errorText(err, "Laden fehlgeschlagen"));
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
        setError(errorText(err, "Detail-Laden fehlgeschlagen"));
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
        Öffentliche Presets aus der Community — als YAML herunterladen und in
        der Lumen-Desktop-App importieren.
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
        <DetailModal detail={selected} onClose={() => setSelected(null)} />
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
}: {
  detail: MarketplacePreset;
  onClose: () => void;
}) {
  const api = useApi();
  const auth = useAuth();
  const location = useLocation();
  const [busy, setBusy] = useState<"download" | "report" | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [reportReason, setReportReason] = useState("");

  const onDownload = async () => {
    setBusy("download");
    setFeedback(null);
    try {
      const dl = await api.downloadMarketplacePreset(detail.id);
      saveYamlFile(presetYamlFile(dl));
    } catch (err) {
      setFeedback(errorText(err, "Herunterladen fehlgeschlagen"));
    } finally {
      setBusy(null);
    }
  };

  const onReport = async () => {
    const reason = reportReason.trim();
    if (reason.length < 1) return;
    setBusy("report");
    setFeedback(null);
    try {
      await api.reportPreset(detail.id, reason);
      setFeedback("Meldung gesendet — danke.");
    } catch (err) {
      setFeedback(errorText(err, "Melden fehlgeschlagen"));
    } finally {
      setBusy(null);
    }
  };

  const published = formatDate(detail.publishedAt);

  return (
    <Modal
      onClose={onClose}
      testId="marketplace-detail-modal"
      labelledBy="marketplace-detail-title"
      backdropClassName="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4"
      cardClassName="bg-stone-950 border border-stone-700 max-w-2xl w-full max-h-[90vh] overflow-y-auto"
    >
      <img
        src={previewSrc(detail.previewUrl)}
        alt={`Vorschau: ${detail.name}`}
        className="w-full h-64 object-contain bg-stone-900"
      />
      <div className="p-5 space-y-3 text-stone-300">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 id="marketplace-detail-title" className="text-xl text-stone-100">
              {detail.name}
            </h2>
            <p className="text-sm text-stone-400">
              {detail.author.displayName}
              {detail.genre ? ` · ${genreLabel(detail.genre)}` : ""}
              {published ? ` · ${published}` : ""}
            </p>
          </div>
          <span className="text-xs text-stone-400 tabular-nums">
            {detail.downloads} {detail.downloads === 1 ? "Download" : "Downloads"}
          </span>
        </div>
        {detail.description && (
          <p className="text-sm whitespace-pre-wrap">{detail.description}</p>
        )}
        {detail.groups.length > 0 && (
          <div>
            <h3 className="text-xs uppercase tracking-[0.2em] text-stone-400">
              Setzt
            </h3>
            <ul
              className="mt-1 flex flex-wrap gap-1 text-xs"
              data-testid="marketplace-detail-groups"
            >
              {detail.groups.map((g) => (
                <li key={g} className="px-2 py-0.5 border border-stone-700 text-stone-300">
                  {groupLabel(g)}
                </li>
              ))}
            </ul>
          </div>
        )}

        <div role="status" className="text-xs text-amber-200" data-testid="marketplace-detail-feedback">
          {feedback}
        </div>

        <div className="flex flex-wrap gap-2 pt-2">
          <button
            type="button"
            disabled={busy !== null}
            onClick={() => void onDownload()}
            data-testid="marketplace-download-yaml"
            className="px-4 py-2 text-xs uppercase tracking-[0.2em] bg-amber-200/15 border border-amber-300 text-amber-200 hover:bg-amber-200/25 disabled:opacity-50"
          >
            {busy === "download" ? "Lädt …" : "Als YAML herunterladen"}
          </button>
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-2 text-xs uppercase tracking-[0.2em] text-stone-400 hover:text-stone-200"
          >
            Schließen
          </button>
        </div>
        <p className="text-xs text-stone-400">
          Die Datei lässt sich in der{" "}
          <Link to="/download" className="underline hover:text-amber-200">
            Lumen-Desktop-App
          </Link>{" "}
          importieren.
        </p>

        {auth.isAuthenticated ? (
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
        ) : (
          <p className="pt-2 text-xs text-amber-200/80" data-testid="marketplace-anon-hint">
            Zum Melden bitte{" "}
            <Link
              to="/login"
              state={{ from: location }}
              data-testid="marketplace-login-to-report"
              className="underline hover:text-amber-100"
            >
              anmelden
            </Link>
            .
          </p>
        )}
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
  item: MarketplacePreset;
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
      <img
        src={previewSrc(item.previewUrl)}
        alt=""
        className="w-full aspect-square object-cover bg-stone-900"
        loading="lazy"
      />
      <div className="p-3 space-y-1">
        <div className="text-stone-200 truncate" title={item.name}>
          {item.name}
        </div>
        <div className="flex items-center justify-between text-[11px] text-stone-400">
          <span className="truncate">{item.author.displayName}</span>
          <span className="tabular-nums" title="Downloads">
            {item.downloads}↓
          </span>
        </div>
      </div>
    </button>
  );
}
