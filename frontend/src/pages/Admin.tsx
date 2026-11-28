/**
 * Admin-Bereich (MVP).
 *
 * Drei Sub-Views per Tab: Users (Liste mit Disable-Toggle), Feedback
 * (Inbox mit Status-Workflow) und Meldungen (gemeldete Marketplace-Presets:
 * Meldungen verwerfen oder Creator sperren). Stats oben als Strip.
 *
 * Keine Re-Auth in dieser Page — Schutz erfolgt ueber `RequireAdmin`
 * (Frontend) und `current_admin` (Backend); Layered defense.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { useApi } from "../api/use-api";
import AutoFocusButton from "../components/AutoFocusButton";
import { TITLE_SUFFIX, usePageMeta } from "../hooks/usePageMeta";
import { useFocusRequest } from "../hooks/useFocusRequest";
import type {
  AdminFeedback,
  AdminFeedbackStatus,
  AdminReportedPreset,
  AdminStats,
  AdminUser,
} from "../api/client";

type Tab = "users" | "feedback" | "reports";

/** Seitengroesse der Admin-Listen (Backend-Default, max 500). */
export const ADMIN_PAGE_SIZE = 100;

/** Haengt eine Seite an und verwirft Eintraege, die schon da sind (Offset-
 *  Paging verschiebt sich, wenn zwischen zwei Seiten Eintraege dazukommen). */
export function appendUnique<T extends { id: string }>(prev: readonly T[], next: readonly T[]): T[] {
  const seen = new Set(prev.map((x) => x.id));
  return [...prev, ...next.filter((x) => !seen.has(x.id))];
}

const TABS: ReadonlyArray<{ id: Tab; label: string }> = [
  { id: "users", label: "Nutzer" },
  { id: "feedback", label: "Feedback" },
  { id: "reports", label: "Meldungen" },
];

export default function Admin() {
  usePageMeta(`Admin${TITLE_SUFFIX}`);
  const api = useApi();
  const [tab, setTab] = useState<Tab>("users");
  const [stats, setStats] = useState<AdminStats | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reloadStats = useCallback(() => {
    api
      .adminStats()
      .then(setStats)
      .catch((err: unknown) =>
        setError(err instanceof Error ? err.message : "Stats laden fehlgeschlagen"),
      );
  }, [api]);

  useEffect(() => {
    reloadStats();
  }, [reloadStats]);

  return (
    <section
      data-testid="page-admin"
      className="px-8 py-8 max-w-5xl mx-auto text-stone-200"
    >
      <h1 className="text-3xl">Admin</h1>
      <p className="mt-2 text-sm text-stone-400">
        Nutzerverwaltung, Feedback-Inbox und Moderation. Änderungen wirken sofort.
      </p>

      {stats && (
        <div
          data-testid="admin-stats"
          className="mt-6 grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-7 gap-3 text-xs"
        >
          <Stat label="Nutzer" value={stats.userCount} />
          <Stat label="Gesperrt" value={stats.userDisabledCount} />
          <Stat label="Presets" value={stats.presetCount} />
          <Stat label="Öffentlich" value={stats.presetPublishedCount} />
          <Stat label="Bilder" value={stats.imageCount} />
          <Stat label="Feedback offen" value={stats.feedbackOpenCount} />
          <Stat label="Meldungen offen" value={stats.reportOpenCount} />
        </div>
      )}

      {error && (
        <div
          data-testid="admin-error"
          role="alert"
          className="mt-4 px-3 py-2 bg-red-900/40 border border-red-800 text-red-200 text-sm"
        >
          {error}
        </div>
      )}

      <div
        role="tablist"
        aria-label="Admin-Bereiche"
        className="mt-6 flex gap-1 border-b border-stone-800"
        onKeyDown={(e) => {
          // Pfeiltasten wechseln den Tab (WAI-ARIA Tabs-Pattern).
          if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
          e.preventDefault();
          const idx = TABS.findIndex((t) => t.id === tab);
          const delta = e.key === "ArrowRight" ? 1 : -1;
          const next = TABS[(idx + delta + TABS.length) % TABS.length];
          if (!next) return;
          setTab(next.id);
          document.getElementById(`admin-tab-${next.id}`)?.focus();
        }}
      >
        {TABS.map((t) => (
          <TabButton
            key={t.id}
            id={`admin-tab-${t.id}`}
            active={tab === t.id}
            onClick={() => setTab(t.id)}
            testId={`admin-tab-${t.id}`}
          >
            {t.label}
          </TabButton>
        ))}
      </div>

      <div
        className="mt-6 outline-none"
        role="tabpanel"
        id="admin-tabpanel"
        data-testid="admin-tabpanel"
        tabIndex={-1}
        aria-labelledby={`admin-tab-${tab}`}
      >
        {tab === "users" && <UsersTab onChange={reloadStats} />}
        {tab === "feedback" && <FeedbackTab onChange={reloadStats} />}
        {tab === "reports" && <ReportsTab onChange={reloadStats} />}
      </div>
    </section>
  );
}

function Stat({ label, value }: { label: string; value: number }) {
  return (
    <div className="bg-stone-900/70 border border-stone-800 px-3 py-2">
      <div className="text-stone-400 uppercase tracking-[0.2em] text-[10px]">
        {label}
      </div>
      <div className="text-stone-100 tabular-nums text-lg">{value}</div>
    </div>
  );
}

function TabButton({
  id,
  active,
  onClick,
  testId,
  children,
}: {
  id: string;
  active: boolean;
  onClick: () => void;
  testId: string;
  children: string;
}) {
  return (
    <button
      type="button"
      id={id}
      role="tab"
      aria-selected={active}
      aria-controls="admin-tabpanel"
      tabIndex={active ? 0 : -1}
      onClick={onClick}
      data-testid={testId}
      className={`px-4 py-2 text-xs uppercase tracking-[0.2em] border-b-2 ${
        active
          ? "border-amber-300 text-amber-200"
          : "border-transparent text-stone-400 hover:text-stone-200"
      }`}
    >
      {children}
    </button>
  );
}

function UsersTab({ onChange }: { onChange: () => void }) {
  const api = useApi();
  const requestFocus = useFocusRequest();
  const [users, setUsers] = useState<AdminUser[]>([]);
  const [total, setTotal] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  // Sperren ist zweistufig (Fehlklick-Schutz), Entsperren einstufig.
  const [confirmId, setConfirmId] = useState<string | null>(null);

  // Generation: jeder Neustart (offset 0) macht aeltere, noch laufende
  // Seiten-Antworten ungueltig — sie werden verworfen statt angehaengt.
  const generation = useRef(0);

  // offset 0 ersetzt die Liste, sonst wird die naechste Seite angehaengt.
  const loadPage = useCallback(
    (offset: number) => {
      if (offset === 0) generation.current += 1;
      const gen = generation.current;
      api
        .adminListUsers({ limit: ADMIN_PAGE_SIZE, offset })
        .then((page) => {
          if (gen !== generation.current) return;
          setUsers((prev) => (offset === 0 ? page.items : appendUnique(prev, page.items)));
          setTotal(page.total);
        })
        .catch((e: unknown) => {
          if (gen !== generation.current) return;
          setErr(e instanceof Error ? e.message : "Laden fehlgeschlagen");
        })
        .finally(() => {
          if (gen !== generation.current) return;
          setLoaded(true);
          setLoadingMore(false);
        });
    },
    [api],
  );

  useEffect(() => loadPage(0), [loadPage]);

  const onLoadMore = () => {
    setLoadingMore(true);
    setErr(null);
    loadPage(users.length);
  };

  const onToggle = async (u: AdminUser) => {
    if (busy === u.id) return;
    setConfirmId(null);
    setBusy(u.id);
    setErr(null);
    // Nach Abschluss (oder Fehler) zurueck auf den wiederhergestellten Toggle,
    // sonst faellt der Fokus mit dem Confirm-Button in den Body.
    requestFocus(`admin-user-toggle-${u.id}`);
    try {
      const updated = await api.adminPatchUser(u.id, !u.isDisabled);
      setUsers((prev) => prev.map((x) => (x.id === updated.id ? updated : x)));
      onChange();
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Update fehlgeschlagen");
    } finally {
      setBusy(null);
    }
  };

  return (
    <div data-testid="admin-users">
      {err && (
        <div
          data-testid="admin-users-error"
          role="alert"
          className="mb-3 px-3 py-2 bg-red-900/40 border border-red-800 text-red-200 text-sm"
        >
          {err}
        </div>
      )}
      {/* Scroll-Container per Tastatur erreichbar (horizontal scrollbar). */}
      <div
        className="overflow-x-auto border border-stone-800 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber-300"
        tabIndex={0}
        role="region"
        aria-label="Nutzertabelle"
      >
        <table className="w-full text-sm">
          <caption className="sr-only">
            Registrierte Nutzer mit Presets, Bildern, Feedback und Sperrstatus
          </caption>
          <thead className="bg-stone-900 text-stone-400 text-[11px] uppercase tracking-[0.15em]">
            <tr>
              <th className="text-left px-3 py-2">E-Mail</th>
              <th className="text-left px-3 py-2">Handle</th>
              <th className="text-right px-3 py-2">Presets</th>
              <th className="text-right px-3 py-2">Öffentlich</th>
              <th className="text-right px-3 py-2">Bilder</th>
              <th className="text-right px-3 py-2">Feedback</th>
              <th className="text-left px-3 py-2">Erstellt</th>
              <th className="text-left px-3 py-2">Status</th>
            </tr>
          </thead>
          <tbody>
            {users.map((u) => (
              <tr
                key={u.id}
                data-testid={`admin-user-row-${u.id}`}
                className="border-t border-stone-800"
              >
                <td className="px-3 py-2 text-stone-200">{u.email}</td>
                <td className="px-3 py-2 text-stone-400">
                  {u.handle ?? "—"}
                </td>
                <td className="px-3 py-2 text-right tabular-nums">
                  {u.presetCount}
                </td>
                <td className="px-3 py-2 text-right tabular-nums">
                  {u.publishedPresetCount}
                </td>
                <td className="px-3 py-2 text-right tabular-nums">
                  {u.imageCount}
                </td>
                <td className="px-3 py-2 text-right tabular-nums">
                  {u.feedbackCount}
                </td>
                <td className="px-3 py-2 text-stone-400">
                  {u.createdAt.slice(0, 10)}
                </td>
                <td className="px-3 py-2">
                  {confirmId === u.id ? (
                    <span className="flex items-center gap-2 whitespace-nowrap">
                      <span className="text-xs text-stone-300">Nutzer sperren?</span>
                      <AutoFocusButton
                        onClick={() => void onToggle(u)}
                        aria-disabled={busy === u.id}
                        aria-label={`${u.email} sperren`}
                        data-testid={`admin-user-toggle-confirm-${u.id}`}
                        className="px-2 py-1 text-[10px] uppercase tracking-[0.2em] border border-red-700 text-red-300 hover:bg-red-900/30 aria-disabled:opacity-50"
                      >
                        Sperren
                      </AutoFocusButton>
                      <button
                        type="button"
                        onClick={() => {
                          setConfirmId(null);
                          requestFocus(`admin-user-toggle-${u.id}`);
                        }}
                        data-testid={`admin-user-toggle-cancel-${u.id}`}
                        className="px-2 py-1 text-[10px] uppercase tracking-[0.2em] text-stone-400 hover:text-stone-200"
                      >
                        Abbrechen
                      </button>
                    </span>
                  ) : (
                    <button
                      type="button"
                      onClick={() => {
                        // aria-disabled statt disabled: Button bleibt
                        // fokussierbar, der Fokus geht waehrend busy nicht verloren.
                        if (busy === u.id) return;
                        if (u.isDisabled) void onToggle(u);
                        else setConfirmId(u.id);
                      }}
                      aria-disabled={busy === u.id}
                      aria-label={
                        u.isDisabled
                          ? `${u.email}: Gesperrt — Aktivieren`
                          : `${u.email} sperren`
                      }
                      data-testid={`admin-user-toggle-${u.id}`}
                      className={`px-2 py-1 text-[10px] uppercase tracking-[0.2em] border ${
                        u.isDisabled
                          ? "border-red-700 text-red-300 hover:bg-red-900/30"
                          : "border-stone-700 text-stone-400 hover:border-amber-300/50"
                      } aria-disabled:opacity-50`}
                    >
                      {u.isDisabled ? "Gesperrt — Aktivieren" : "Sperren"}
                    </button>
                  )}
                </td>
              </tr>
            ))}
            {!loaded && (
              <tr>
                <td
                  colSpan={8}
                  role="status"
                  data-testid="admin-users-loading"
                  className="px-3 py-6 text-center text-stone-400"
                >
                  Lädt …
                </td>
              </tr>
            )}
            {loaded && !err && users.length === 0 && (
              <tr>
                <td
                  colSpan={8}
                  className="px-3 py-6 text-center text-stone-400"
                >
                  Keine Nutzer.
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
      {loaded && users.length > 0 && (
        <LoadMore
          testIdPrefix="admin-users"
          shown={users.length}
          total={total}
          loading={loadingMore}
          onLoadMore={onLoadMore}
        />
      )}
    </div>
  );
}

/** Zaehler „x von y" plus „Weitere laden", solange Eintraege fehlen. */
function LoadMore({
  testIdPrefix,
  shown,
  total,
  loading,
  onLoadMore,
}: {
  testIdPrefix: string;
  shown: number;
  total: number;
  loading: boolean;
  onLoadMore: () => void;
}) {
  return (
    <div className="mt-3 flex items-center gap-3 text-xs text-stone-400">
      <span data-testid={`${testIdPrefix}-count`} aria-live="polite">
        {shown} von {total}
      </span>
      {shown < total && (
        <button
          type="button"
          onClick={() => {
            if (!loading) onLoadMore();
          }}
          aria-disabled={loading}
          data-testid={`${testIdPrefix}-more`}
          className="px-2 py-1 uppercase tracking-[0.2em] border border-stone-700 text-stone-300 hover:border-amber-300/50 aria-disabled:opacity-50"
        >
          {loading ? "Lädt …" : "Weitere laden"}
        </button>
      )}
    </div>
  );
}

function FeedbackTab({ onChange }: { onChange: () => void }) {
  const api = useApi();
  const [items, setItems] = useState<AdminFeedback[]>([]);
  const [total, setTotal] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [filter, setFilter] = useState<AdminFeedbackStatus | "">("");
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [editingNotes, setEditingNotes] = useState<Record<string, string>>({});

  // Generation wie im Nutzer-Tab: ein Filterwechsel (offset 0) verwirft
  // noch laufende Seiten des alten Filters.
  const generation = useRef(0);

  // offset 0 ersetzt die Liste (auch beim Filterwechsel), sonst anhaengen.
  const loadPage = useCallback(
    (offset: number) => {
      if (offset === 0) generation.current += 1;
      const gen = generation.current;
      api
        .adminListFeedback(filter || undefined, { limit: ADMIN_PAGE_SIZE, offset })
        .then((page) => {
          if (gen !== generation.current) return;
          setItems((prev) => (offset === 0 ? page.items : appendUnique(prev, page.items)));
          setTotal(page.total);
        })
        .catch((e: unknown) => {
          if (gen !== generation.current) return;
          setErr(e instanceof Error ? e.message : "Laden fehlgeschlagen");
        })
        .finally(() => {
          if (gen !== generation.current) return;
          setLoaded(true);
          setLoadingMore(false);
        });
    },
    [api, filter],
  );

  useEffect(() => loadPage(0), [loadPage]);

  const onLoadMore = () => {
    setLoadingMore(true);
    setErr(null);
    loadPage(items.length);
  };

  const setStatus = async (id: string, status: AdminFeedbackStatus) => {
    setBusy(id);
    setErr(null);
    try {
      const updated = await api.adminPatchFeedback(id, { status });
      setItems((prev) => prev.map((x) => (x.id === id ? updated : x)));
      onChange();
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Update fehlgeschlagen");
    } finally {
      setBusy(null);
    }
  };

  const saveNotes = async (id: string) => {
    const next = editingNotes[id] ?? "";
    setBusy(id);
    setErr(null);
    try {
      const updated = await api.adminPatchFeedback(id, { adminNotes: next });
      setItems((prev) => prev.map((x) => (x.id === id ? updated : x)));
      setEditingNotes((m) => {
        const rest = { ...m };
        delete rest[id];
        return rest;
      });
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Update fehlgeschlagen");
    } finally {
      setBusy(null);
    }
  };

  const filterOptions = useMemo<Array<[string, string]>>(
    () => [
      ["", "Alle"],
      ["new", "Neu"],
      ["triaged", "In Bearbeitung"],
      ["closed", "Erledigt"],
    ],
    [],
  );

  return (
    <div data-testid="admin-feedback">
      <div className="flex items-center gap-2 mb-3 text-xs">
        <span className="text-stone-400">Filter:</span>
        {filterOptions.map(([value, label]) => (
          <button
            key={value || "all"}
            type="button"
            onClick={() => setFilter(value as AdminFeedbackStatus | "")}
            aria-pressed={filter === value}
            data-testid={`admin-feedback-filter-${value || "all"}`}
            className={`px-2 py-1 uppercase tracking-[0.2em] border ${
              filter === value
                ? "border-amber-300 text-amber-200"
                : "border-stone-700 text-stone-400 hover:border-amber-300/40"
            }`}
          >
            {label}
          </button>
        ))}
      </div>
      {err && (
        <div
          data-testid="admin-feedback-error"
          role="alert"
          className="mb-3 px-3 py-2 bg-red-900/40 border border-red-800 text-red-200 text-sm"
        >
          {err}
        </div>
      )}
      {!loaded ? (
        <p
          role="status"
          data-testid="admin-feedback-loading"
          className="text-stone-400 text-sm py-6 text-center"
        >
          Lädt …
        </p>
      ) : items.length === 0 ? (
        err ? null : (
          <p className="text-stone-400 text-sm py-6 text-center">
            Keine Einträge für diesen Filter.
          </p>
        )
      ) : (
        <ul className="space-y-3">
          {items.map((it) => {
            const draft = editingNotes[it.id];
            const showDraft = draft !== undefined;
            return (
              <li
                key={it.id}
                data-testid={`admin-feedback-item-${it.id}`}
                className="bg-stone-900/70 border border-stone-800 px-4 py-3"
              >
                <div className="flex items-start justify-between gap-3">
                  <div className="text-xs text-stone-400">
                    <span data-testid={`admin-feedback-kind-${it.id}`}>
                      {kindLabel(it.kind)}
                    </span>
                    {" · "}
                    {it.userEmail ?? "anonym"}
                    {it.page ? ` · ${it.page}` : ""}
                    {" · "}
                    {it.createdAt.slice(0, 16).replace("T", " ")}
                  </div>
                  <div className="flex gap-1">
                    {(["new", "triaged", "closed"] as const).map((s) => (
                      <button
                        key={s}
                        type="button"
                        onClick={() => void setStatus(it.id, s)}
                        disabled={busy === it.id || it.status === s}
                        data-testid={`admin-feedback-status-${it.id}-${s}`}
                        className={`px-2 py-1 text-[10px] uppercase tracking-[0.2em] border ${
                          it.status === s
                            ? "border-amber-300 text-amber-200 bg-amber-200/10"
                            : "border-stone-700 text-stone-400 hover:border-amber-300/50"
                        } disabled:opacity-40`}
                      >
                        {statusLabel(s)}
                      </button>
                    ))}
                  </div>
                </div>
                <p className="mt-2 text-stone-200 text-sm whitespace-pre-wrap">
                  {it.message}
                </p>
                <div className="mt-3 text-xs">
                  {showDraft ? (
                    <div className="space-y-2">
                      <textarea
                        aria-label="Admin-Notiz"
                        value={draft}
                        onChange={(e) =>
                          setEditingNotes((m) => ({ ...m, [it.id]: e.target.value }))
                        }
                        rows={2}
                        maxLength={2000}
                        data-testid={`admin-feedback-notes-${it.id}`}
                        className="w-full bg-stone-950 border border-stone-700 px-2 py-1 text-stone-200"
                      />
                      <div className="flex gap-2">
                        <button
                          type="button"
                          onClick={() => void saveNotes(it.id)}
                          disabled={busy === it.id}
                          data-testid={`admin-feedback-notes-save-${it.id}`}
                          className="px-2 py-1 uppercase tracking-[0.2em] border border-amber-300 text-amber-200 hover:bg-amber-200/10 disabled:opacity-40"
                        >
                          Speichern
                        </button>
                        <button
                          type="button"
                          onClick={() =>
                            setEditingNotes((m) => {
                              const rest = { ...m };
                              delete rest[it.id];
                              return rest;
                            })
                          }
                          className="px-2 py-1 uppercase tracking-[0.2em] text-stone-400 hover:text-stone-200"
                        >
                          Abbrechen
                        </button>
                      </div>
                    </div>
                  ) : (
                    <button
                      type="button"
                      data-testid={`admin-feedback-notes-edit-${it.id}`}
                      onClick={() =>
                        setEditingNotes((m) => ({
                          ...m,
                          [it.id]: it.adminNotes ?? "",
                        }))
                      }
                      className="text-stone-400 hover:text-amber-200"
                    >
                      {it.adminNotes
                        ? `Notiz: ${it.adminNotes}`
                        : "+ Notiz hinzufügen"}
                    </button>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {loaded && items.length > 0 && (
        <LoadMore
          testIdPrefix="admin-feedback"
          shown={items.length}
          total={total}
          loading={loadingMore}
          onLoadMore={onLoadMore}
        />
      )}
    </div>
  );
}

function ReportsTab({ onChange }: { onChange: () => void }) {
  const api = useApi();
  const requestFocus = useFocusRequest();
  const [items, setItems] = useState<AdminReportedPreset[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  // Creator sperren ist zweistufig, entsperren einstufig.
  const [confirmId, setConfirmId] = useState<string | null>(null);

  const load = useCallback(() => {
    api
      .adminListReportedPresets()
      .then((rows) => {
        setItems(rows);
        setLoaded(true);
      })
      .catch((e: unknown) =>
        setErr(e instanceof Error ? e.message : "Laden fehlgeschlagen"),
      );
  }, [api]);

  useEffect(load, [load]);

  const clearReports = async (p: AdminReportedPreset) => {
    if (busy === p.id) return;
    setBusy(p.id);
    setErr(null);
    // Fokus-Ziel nach dem Entfernen: naechster Eintrag, sonst vorheriger,
    // sonst das Tab-Panel.
    const idx = items.findIndex((x) => x.id === p.id);
    const neighbor = items[idx + 1] ?? items[idx - 1];
    try {
      await api.adminClearPresetReports(p.id);
      requestFocus(neighbor ? `admin-report-clear-${neighbor.id}` : "admin-tabpanel");
      // Ohne Meldungen faellt das Preset aus der Moderationsliste.
      setItems((prev) => prev.filter((x) => x.id !== p.id));
      onChange();
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Verwerfen fehlgeschlagen");
    } finally {
      setBusy(null);
    }
  };

  const toggleOwner = async (p: AdminReportedPreset) => {
    if (busy === p.id) return;
    setConfirmId(null);
    setBusy(p.id);
    setErr(null);
    requestFocus(`admin-report-owner-toggle-${p.id}`);
    try {
      const updated = await api.adminPatchUser(p.ownerId, !p.ownerIsDisabled);
      setItems((prev) =>
        prev.map((x) =>
          x.ownerId === updated.id ? { ...x, ownerIsDisabled: updated.isDisabled } : x,
        ),
      );
      onChange();
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Update fehlgeschlagen");
    } finally {
      setBusy(null);
    }
  };

  return (
    <div data-testid="admin-reports">
      {err && (
        <div
          data-testid="admin-reports-error"
          role="alert"
          className="mb-3 px-3 py-2 bg-red-900/40 border border-red-800 text-red-200 text-sm"
        >
          {err}
        </div>
      )}
      {!loaded && !err ? (
        <p
          role="status"
          data-testid="admin-reports-loading"
          className="text-stone-400 text-sm py-6 text-center"
        >
          Lädt …
        </p>
      ) : loaded && items.length === 0 ? (
        <p
          data-testid="admin-reports-empty"
          className="text-stone-400 text-sm py-6 text-center"
        >
          Keine gemeldeten Presets.
        </p>
      ) : (
        <ul className="space-y-3">
          {items.map((p) => (
            <li
              key={p.id}
              data-testid={`admin-report-item-${p.id}`}
              className="bg-stone-900/70 border border-stone-800 px-4 py-3"
            >
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div>
                  <div className="text-stone-100">{p.name}</div>
                  <div className="mt-1 text-xs text-stone-400">
                    {p.ownerEmail}
                    {p.ownerIsDisabled ? " (gesperrt)" : ""}
                    {" · "}
                    {p.visibility === "public" ? "öffentlich" : "privat (ausgeblendet)"}
                    {" · "}
                    <span data-testid={`admin-report-count-${p.id}`}>
                      {p.reportCount} {p.reportCount === 1 ? "Meldung" : "Meldungen"}
                    </span>
                  </div>
                </div>
                <div className="flex gap-1">
                  <button
                    type="button"
                    onClick={() => void clearReports(p)}
                    aria-disabled={busy === p.id}
                    data-testid={`admin-report-clear-${p.id}`}
                    title="Meldungen verwerfen — der Creator darf das Preset wieder veröffentlichen."
                    className="px-2 py-1 text-[10px] uppercase tracking-[0.2em] border border-stone-700 text-stone-300 hover:border-amber-300/50 aria-disabled:opacity-40"
                  >
                    Meldungen verwerfen
                  </button>
                  {confirmId === p.id ? (
                    <>
                      <span className="self-center text-xs text-stone-300">
                        Creator sperren?
                      </span>
                      <AutoFocusButton
                        onClick={() => void toggleOwner(p)}
                        aria-disabled={busy === p.id}
                        aria-label={`${p.ownerEmail} sperren`}
                        data-testid={`admin-report-owner-confirm-${p.id}`}
                        className="px-2 py-1 text-[10px] uppercase tracking-[0.2em] border border-red-700 text-red-300 hover:bg-red-900/30 aria-disabled:opacity-40"
                      >
                        Sperren
                      </AutoFocusButton>
                      <button
                        type="button"
                        onClick={() => {
                          setConfirmId(null);
                          requestFocus(`admin-report-owner-toggle-${p.id}`);
                        }}
                        data-testid={`admin-report-owner-cancel-${p.id}`}
                        className="px-2 py-1 text-[10px] uppercase tracking-[0.2em] text-stone-400 hover:text-stone-200"
                      >
                        Abbrechen
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      onClick={() => {
                        if (busy === p.id) return;
                        if (p.ownerIsDisabled) void toggleOwner(p);
                        else setConfirmId(p.id);
                      }}
                      aria-disabled={busy === p.id}
                      data-testid={`admin-report-owner-toggle-${p.id}`}
                      className={`px-2 py-1 text-[10px] uppercase tracking-[0.2em] border ${
                        p.ownerIsDisabled
                          ? "border-red-700 text-red-300 hover:bg-red-900/30"
                          : "border-stone-700 text-stone-400 hover:border-red-700"
                      } aria-disabled:opacity-40`}
                    >
                      {p.ownerIsDisabled ? "Creator entsperren" : "Creator sperren"}
                    </button>
                  )}
                </div>
              </div>
              {p.description && (
                <p className="mt-2 text-sm text-stone-300 whitespace-pre-wrap">
                  {p.description}
                </p>
              )}
              <ul className="mt-2 space-y-1 text-xs text-stone-400">
                {p.reports.map((r, i) => (
                  <li key={`${r.createdAt}-${i}`}>
                    <span className="text-stone-400">
                      {r.createdAt.slice(0, 16).replace("T", " ")}
                    </span>{" "}
                    {r.reason}
                  </li>
                ))}
              </ul>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function kindLabel(k: AdminFeedback["kind"]): string {
  return k === "bug" ? "Bug" : k === "idea" ? "Idee" : "Sonstiges";
}

function statusLabel(s: AdminFeedbackStatus): string {
  return s === "new" ? "Neu" : s === "triaged" ? "In Bearbeitung" : "Erledigt";
}
