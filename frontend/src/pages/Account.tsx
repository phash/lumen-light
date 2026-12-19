import { useCallback, useEffect, useRef, useState } from "react";
import { useAuth } from "react-oidc-context";
import { useLocation, useNavigate } from "react-router-dom";

import { useApi } from "../api/use-api";
import {
  ApiError,
  type MeExport,
  type PublishedPreset,
  type User,
} from "../api/client";
import { clearOfflineCaches } from "../auth/clearCaches";
import {
  REAUTH_REQUIRED_CODE,
  RESUME_DELETE_ACCOUNT,
  beginReauth,
  clearPendingReauth,
  isAuthTimeStale,
  verifyPendingReauth,
  type ResumeLocationState,
} from "../auth/reauth";
import AutoFocusButton from "../components/AutoFocusButton";
import { TITLE_SUFFIX, usePageMeta } from "../hooks/usePageMeta";
import { useFocusRequest } from "../hooks/useFocusRequest";
import { genreLabel } from "../marketplace/genre";

// Backend-Regel fuer Handles (siehe schemas.py): 3–40 Zeichen, a-z 0-9 -.
const HANDLE_RE = /^[a-z0-9-]{3,40}$/;

/** Liefert eine Fehlermeldung fuer den Handle oder null, wenn gueltig/leer. */
export function validateHandle(handle: string): string | null {
  const h = handle.trim();
  if (h === "") return null;
  if (!HANDLE_RE.test(h)) return "Handle: 3–40 Zeichen, nur a–z, 0–9 und Bindestrich.";
  return null;
}

export default function Account() {
  usePageMeta(`Konto${TITLE_SUFFIX}`);
  const api = useApi();
  const requestFocus = useFocusRequest();
  const auth = useAuth();
  const location = useLocation();
  const navigate = useNavigate();
  // Nach der Re-Anmeldung (Callback) steht im Router-State, dass die
  // Kontoloeschung fortgesetzt werden soll. Einmalig beim Mount gelesen und
  // gegen die Vormerkung aus sessionStorage geprueft (gleicher User, Nonce,
  // < 10 min). Ergebnis: null = keine Fortsetzung angefragt.
  const [resumeCheck] = useState<"ok" | "rejected" | null>(() => {
    const st = location.state as ResumeLocationState | null;
    if (st?.resume !== RESUME_DELETE_ACCOUNT) return null;
    return verifyPendingReauth({
      sub: auth.user?.profile.sub,
      nonce: st.nonce,
      resume: RESUME_DELETE_ACCOUNT,
    })
      ? "ok"
      : "rejected";
  });
  const resumedRef = useRef(false);
  // Frisch angemeldet und Vormerkung bestaetigt: der naechste Klick auf
  // „Ja, alles löschen" loescht ohne weitere Re-Anmeldung.
  const [reauthed, setReauthed] = useState(resumeCheck === "ok");
  const [me, setMe] = useState<User | null>(null);
  const [error, setError] = useState<string | null>(() =>
    resumeCheck === "rejected"
      ? "Die erneute Anmeldung konnte nicht bestätigt werden. Dein Konto wurde nicht gelöscht – starte die Löschung bitte noch einmal."
      : null,
  );
  const [deleteNotice, setDeleteNotice] = useState<string | null>(() =>
    resumeCheck === "ok"
      ? "Anmeldung bestätigt. Bitte bestätige die Löschung jetzt noch einmal."
      : null,
  );
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(resumeCheck === "ok");
  const [profileDraft, setProfileDraft] = useState<{ handle: string; bio: string }>(
    { handle: "", bio: "" },
  );
  const [profileFeedback, setProfileFeedback] = useState<string | null>(null);
  const [handleError, setHandleError] = useState<string | null>(null);
  const [published, setPublished] = useState<PublishedPreset[]>([]);
  const [publishedLoaded, setPublishedLoaded] = useState(false);
  // Nicht-blockierender Lade-Hinweis fuer Profil/veroeffentlichte Presets —
  // sonst sieht der User bei einem Backend-Ausfall leere Felder/Listen, ohne
  // zu wissen, dass das Laden fehlschlug.
  const [loadNotice, setLoadNotice] = useState<string | null>(null);
  // Zurueckziehen ist endgueltig: erst nach Rueckfrage (ID des Eintrags).
  const [confirmWithdrawId, setConfirmWithdrawId] = useState<string | null>(null);
  const [withdrawBusy, setWithdrawBusy] = useState<string | null>(null);
  const [publishedFeedback, setPublishedFeedback] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    api
      .me()
      .then((m) => {
        if (!cancelled) setMe(m);
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : "Konto laden fehlgeschlagen");
        }
      });
    return () => {
      cancelled = true;
    };
  }, [api]);

  useEffect(() => {
    let cancelled = false;
    void api
      .getProfile()
      .then((p) => {
        if (cancelled) return;
        setProfileDraft({ handle: p.handle ?? "", bio: p.bio ?? "" });
      })
      .catch(() => {
        // Nicht blockierend, aber sichtbar: der User soll wissen, dass das
        // Profil nicht geladen wurde (statt leerer Felder ohne Hinweis).
        if (!cancelled) setLoadNotice("Einige Kontodaten konnten nicht geladen werden.");
      });
    void api
      .getPublishedPresets()
      .then((list) => {
        if (!cancelled) setPublished(list);
      })
      .catch(() => {
        if (!cancelled) setLoadNotice("Einige Kontodaten konnten nicht geladen werden.");
      })
      .finally(() => {
        if (!cancelled) setPublishedLoaded(true);
      });
    return () => {
      cancelled = true;
    };
  }, [api]);

  const onProfileSave = async () => {
    setProfileFeedback(null);
    const invalid = validateHandle(profileDraft.handle);
    setHandleError(invalid);
    if (invalid) return;
    try {
      await api.updateProfile({
        handle: profileDraft.handle.trim() || null,
        bio: profileDraft.bio.trim() || null,
      });
      setProfileFeedback("Gespeichert.");
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        setProfileFeedback("Dieser Handle ist bereits vergeben.");
      } else if (
        err instanceof ApiError &&
        err.status === 422 &&
        err.code !== undefined &&
        err.code !== "invalid_handle"
      ) {
        // Fehlerformat der App ({code, message}, z. B. invalid_bio): Server-Text.
        setProfileFeedback(err.message);
      } else if (err instanceof ApiError && err.status === 422) {
        setProfileFeedback("Handle: 3–40 Zeichen, nur a–z, 0–9 und Bindestrich.");
      } else {
        setProfileFeedback(err instanceof Error ? err.message : "Speichern fehlgeschlagen");
      }
    }
  };

  const onWithdraw = async (p: PublishedPreset) => {
    if (withdrawBusy) return;
    setWithdrawBusy(p.id);
    setPublishedFeedback(null);
    try {
      // DELETE ist idempotent (204 auch fuer schon zurueckgezogene).
      await api.withdrawPreset(p.id);
      setConfirmWithdrawId(null);
      setPublished((list) => list.filter((x) => x.id !== p.id));
      setPublishedFeedback(`„${p.name}“ wurde zurückgezogen.`);
      requestFocus("account-published-heading");
    } catch (err) {
      setPublishedFeedback(
        `${p.name}: ${err instanceof Error && err.message ? err.message : "Zurückziehen fehlgeschlagen"}`,
      );
    } finally {
      setWithdrawBusy(null);
    }
  };

  const onExport = async () => {
    setBusy(true);
    setError(null);
    try {
      const data: MeExport = await api.exportMe();
      const blob = new Blob([JSON.stringify(data, null, 2)], {
        type: "application/json",
      });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `lumen-export-${data.id}.json`;
      document.body.appendChild(a);
      a.click();
      document.body.removeChild(a);
      URL.revokeObjectURL(url);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Export fehlgeschlagen");
    } finally {
      setBusy(false);
    }
  };

  const runDelete = useCallback(
    async (afterReauth: boolean) => {
      try {
        await api.deleteMe();
        await clearOfflineCaches();
        // Logout, damit das Token weg ist und der naechste Login JIT-frisch ist.
        await auth.signoutRedirect();
      } catch (err) {
        if (
          err instanceof ApiError &&
          err.status === 401 &&
          err.code === REAUTH_REQUIRED_CODE
        ) {
          const sub = auth.user?.profile.sub;
          // Nach der Re-Anmeldung zu lange gewartet (Backend akzeptiert
          // auth_time nur 300 s): einfach erneut anmelden statt Sackgasse.
          const stale = isAuthTimeStale(auth.user?.profile.auth_time);
          if ((!afterReauth || stale) && sub) {
            // Frische Anmeldung erzwingen, danach geht es hier weiter.
            await auth.signinRedirect(
              beginReauth(sub, "/account", RESUME_DELETE_ACCOUNT),
            );
            return;
          }
          // Keine Schleife: schon frisch angemeldet und trotzdem abgelehnt.
          setReauthed(false);
          setBusy(false);
          setError(
            "Erneute Anmeldung hat nicht gereicht — bitte melde dich ab, wieder an und versuche es noch einmal.",
          );
          return;
        }
        setBusy(false);
        setError(err instanceof Error ? err.message : "Löschen fehlgeschlagen");
      }
    },
    [api, auth],
  );

  const onDelete = () => {
    setBusy(true);
    setError(null);
    setDeleteNotice(null);
    void runDelete(reauthed);
  };

  // Rueckkehr von der Re-Anmeldung: Vormerkung sofort verbrauchen (one-shot,
  // auch wenn die Pruefung fehlschlug) und den Hinweis aus dem History-State
  // entfernen. Geloescht wird erst nach der erneuten Bestaetigung.
  useEffect(() => {
    if (resumeCheck === null || resumedRef.current) return;
    resumedRef.current = true;
    clearPendingReauth();
    void navigate(location.pathname, { replace: true, state: null });
  }, [resumeCheck, navigate, location.pathname]);

  return (
    <section data-testid="page-account" className="p-8 max-w-2xl">
      <h1 className="text-3xl">Konto</h1>
      {me && (
        <p className="mt-2 text-stone-400">
          Eingeloggt als <span className="text-stone-200">{me.email}</span>
        </p>
      )}

      {error && (
        <p data-testid="account-error" role="alert" className="mt-4 text-red-400 text-sm">
          {error}
        </p>
      )}

      <div className="mt-8 space-y-8">
        <section data-testid="account-profile">
          <h2 className="text-stone-300 italic">Profil</h2>
          <p className="mt-1 text-sm text-stone-400">
            Der Handle wird im Marketplace bei deinen Presets angezeigt. Die
            Bio wird nur in deinem Konto gespeichert und nicht öffentlich
            gezeigt. E-Mail bleibt privat.
          </p>
          <div className="mt-3 space-y-2 max-w-md">
            <label className="block text-xs text-stone-400">
              Handle (3–40 Zeichen, a–z 0–9 -)
              <input
                type="text"
                value={profileDraft.handle}
                onChange={(e) => {
                  setProfileDraft((s) => ({ ...s, handle: e.target.value }));
                  // Fehler erst beim Blur zeigen, beim Tippen aber wieder entfernen.
                  if (handleError) setHandleError(null);
                }}
                onBlur={() => setHandleError(validateHandle(profileDraft.handle))}
                aria-invalid={handleError ? true : undefined}
                aria-describedby={handleError ? "account-handle-error" : undefined}
                placeholder="anonyme-anna"
                maxLength={40}
                data-testid="account-handle"
                className="mt-1 w-full bg-stone-950 border border-stone-700 px-2 py-1 text-stone-200 text-sm aria-[invalid=true]:border-red-500"
              />
            </label>
            {handleError && (
              <p
                id="account-handle-error"
                data-testid="account-handle-error"
                className="text-xs text-red-400"
              >
                {handleError}
              </p>
            )}
            <label className="block text-xs text-stone-400">
              Bio (optional, max 280)
              <textarea
                value={profileDraft.bio}
                onChange={(e) =>
                  setProfileDraft((s) => ({ ...s, bio: e.target.value }))
                }
                rows={2}
                maxLength={280}
                data-testid="account-bio"
                className="mt-1 w-full bg-stone-950 border border-stone-700 px-2 py-1 text-stone-200 text-sm"
              />
            </label>
            <div role="status">
              {profileFeedback && (
                <p
                  className="text-xs text-amber-200"
                  data-testid="account-profile-feedback"
                >
                  {profileFeedback}
                </p>
              )}
            </div>
            <button
              type="button"
              onClick={() => void onProfileSave()}
              data-testid="account-profile-save"
              className="px-4 py-1.5 text-xs uppercase tracking-[0.2em] border border-amber-300/40 text-amber-200 hover:border-amber-300"
            >
              Profil speichern
            </button>
          </div>
        </section>

        <section data-testid="account-published">
          <h2
            id="account-published-heading"
            data-testid="account-published-heading"
            tabIndex={-1}
            className="text-stone-300 italic outline-none"
          >
            Meine veröffentlichten Presets
          </h2>
          <p className="mt-1 text-sm text-stone-400">
            Veröffentlichen geht in der Lumen-Desktop-App. Zurückziehen nimmt ein
            Preset endgültig aus dem Marketplace; deine lokale Kopie in der App
            bleibt.
          </p>
          {loadNotice && (
            <p data-testid="account-load-notice" role="status" className="mt-2 text-sm text-amber-200/80">
              {loadNotice}
            </p>
          )}
          <div role="status">
            {publishedFeedback && (
              <p data-testid="account-published-feedback" className="mt-2 text-sm text-amber-200">
                {publishedFeedback}
              </p>
            )}
          </div>
          {!publishedLoaded ? (
            <p data-testid="account-published-loading" role="status" className="mt-2 text-sm text-stone-400">
              Lädt …
            </p>
          ) : published.length === 0 ? (
            loadNotice ? null : (
              <p className="mt-2 text-sm text-stone-400">
                Du hast aktuell keine Presets im Marketplace.
              </p>
            )
          ) : (
            <ul className="mt-3 divide-y divide-stone-800 text-sm">
              {published.map((p) => (
                <li
                  key={p.id}
                  className="flex flex-wrap items-center justify-between gap-2 py-2"
                  data-testid={`account-published-${p.id}`}
                >
                  <div className="min-w-0">
                    <div className="text-stone-200 truncate">{p.name}</div>
                    <div className="text-[10px] uppercase tracking-wider text-stone-400">
                      {p.genre ? genreLabel(p.genre) : "–"} · {p.downloadCount}{" "}
                      {p.downloadCount === 1 ? "Download" : "Downloads"}
                      {p.status === "hidden" ? " · versteckt (gemeldet)" : ""}
                    </div>
                  </div>
                  {confirmWithdrawId === p.id ? (
                    <span className="flex items-center gap-2 whitespace-nowrap">
                      <span className="text-xs text-stone-300">Endgültig zurückziehen?</span>
                      <AutoFocusButton
                        onClick={() => void onWithdraw(p)}
                        aria-disabled={withdrawBusy === p.id}
                        aria-label={`„${p.name}“ endgültig zurückziehen`}
                        data-testid={`account-unpublish-confirm-${p.id}`}
                        className="px-2 py-1 text-[10px] uppercase tracking-[0.2em] border border-red-700 text-red-300 hover:bg-red-900/30 aria-disabled:opacity-50"
                      >
                        Zurückziehen
                      </AutoFocusButton>
                      <button
                        type="button"
                        onClick={() => {
                          setConfirmWithdrawId(null);
                          requestFocus(`account-unpublish-${p.id}`);
                        }}
                        data-testid={`account-unpublish-cancel-${p.id}`}
                        className="px-2 py-1 text-[10px] uppercase tracking-[0.2em] text-stone-400 hover:text-stone-200"
                      >
                        Abbrechen
                      </button>
                    </span>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setConfirmWithdrawId(p.id)}
                      data-testid={`account-unpublish-${p.id}`}
                      aria-label={`„${p.name}“ aus dem Marketplace zurückziehen`}
                      className="text-xs uppercase tracking-[0.2em] text-stone-400 hover:text-red-400"
                    >
                      Zurückziehen
                    </button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </section>

        <section>
          <h2 className="text-stone-300 italic">Daten exportieren</h2>
          <p className="mt-1 text-sm text-stone-400">
            Eine JSON-Datei mit deinem Profil, allen deinen Marketplace-Presets
            und deinen Meldungen. Erfüllt DSGVO Art. 15 + 20.
          </p>
          <button
            type="button"
            data-testid="account-export"
            onClick={() => void onExport()}
            disabled={busy}
            className="mt-3 px-4 py-2 text-xs uppercase tracking-[0.2em] border border-amber-300/40 text-amber-200 hover:border-amber-300 disabled:opacity-40"
          >
            JSON herunterladen
          </button>
        </section>

        <section>
          <h2 className="text-stone-300 italic">Konto löschen</h2>
          <p className="mt-1 text-sm text-stone-400">
            Entfernt dein Profil und alle deine Marketplace-Presets dauerhaft.
            Dein Login-Konto wird dabei ebenfalls gelöscht. Zur Sicherheit
            fragt Lumen vorher noch einmal nach deinem Passwort.
          </p>
          {!confirmDelete ? (
            <button
              type="button"
              data-testid="account-delete-trigger"
              onClick={() => setConfirmDelete(true)}
              className="mt-3 px-4 py-2 text-xs uppercase tracking-[0.2em] border border-stone-700 text-stone-400 hover:border-red-400 hover:text-red-400"
            >
              Kontodaten löschen …
            </button>
          ) : (
            <div className="mt-3 space-y-2">
              {deleteNotice && (
                <p
                  data-testid="account-delete-notice"
                  role="status"
                  className="text-sm text-amber-200"
                >
                  {deleteNotice}
                </p>
              )}
              <p className="text-sm text-red-400">
                Wirklich alle Daten löschen? Das lässt sich nicht rückgängig machen.
              </p>
              <div className="flex gap-2">
                <AutoFocusButton
                  data-testid="account-delete-confirm"
                  onClick={onDelete}
                  disabled={busy}
                  className="px-4 py-2 text-xs uppercase tracking-[0.2em] bg-red-500/20 border border-red-500 text-red-300 hover:bg-red-500/30 disabled:opacity-40"
                >
                  {busy ? "Lösche …" : "Ja, alles löschen"}
                </AutoFocusButton>
                <button
                  type="button"
                  data-testid="account-delete-cancel"
                  onClick={() => {
                    setConfirmDelete(false);
                    setDeleteNotice(null);
                    setReauthed(false);
                    requestFocus("account-delete-trigger");
                  }}
                  className="px-4 py-2 text-xs uppercase tracking-[0.2em] text-stone-400 hover:text-stone-200"
                >
                  Abbrechen
                </button>
              </div>
            </div>
          )}
        </section>
      </div>

    </section>
  );
}
