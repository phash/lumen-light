/**
 * Re-Authentifizierung fuer sensible Aktionen (Audit 2026-11-28).
 *
 * DELETE /me verlangt eine frische Anmeldung (Backend prueft auth_time,
 * sonst 401 mit code "reauth_required"). Die SPA meldet dann per
 * prompt=login/max_age=0 neu an; das Ziel, die fortzusetzende Aktion und
 * eine Nonce reisen im OIDC-state mit und kommen im Callback als
 * `user.state` zurueck.
 *
 * Runde 2: Vor dem Redirect merkt sich der Tab in sessionStorage, WER die
 * Aktion angestossen hat (sub), eine Zufalls-Nonce und den Zeitpunkt. Die
 * Fortsetzung gilt nur, wenn derselbe User zurueckkommt, die Nonce passt,
 * die Vormerkung juenger als 10 Minuten ist — und nur einmal: die Zielseite
 * loescht die Vormerkung sofort (kein Replay per Reload/Zurueck/Callback).
 */
import type { SigninRedirectArgs } from "oidc-client-ts";

export const REAUTH_REQUIRED_CODE = "reauth_required";
export const RESUME_DELETE_ACCOUNT = "delete-account";
export const REAUTH_STORAGE_KEY = "lumen.reauth.v1";
export const REAUTH_MAX_AGE_MS = 10 * 60 * 1000;
/** Backend-Grenze fuer auth_time bei DELETE /me (REAUTH_MAX_AGE_SECONDS). */
export const REAUTH_BACKEND_MAX_AGE_S = 300;

export interface ReauthState {
  returnTo: string;
  resume: string;
  nonce: string;
}

/** Vormerkung in sessionStorage (ueberlebt den Redirect, nur dieser Tab). */
interface PendingReauth {
  sub: string;
  nonce: string;
  resume: string;
  createdAt: number;
}

function randomNonce(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/**
 * Merkt die Re-Anmeldung vor und liefert die Argumente fuer
 * signinRedirect (erzwingt die Passwort-Abfrage).
 */
export function beginReauth(
  expectedSub: string,
  returnTo: string,
  resume: string,
  now: number = Date.now(),
): SigninRedirectArgs {
  const nonce = randomNonce();
  const pending: PendingReauth = { sub: expectedSub, nonce, resume, createdAt: now };
  try {
    window.sessionStorage.setItem(REAUTH_STORAGE_KEY, JSON.stringify(pending));
  } catch {
    /* Storage gesperrt: die Fortsetzung schlaegt dann sicher fehl */
  }
  const state: ReauthState = { returnTo, resume, nonce };
  return { prompt: "login", max_age: 0, state };
}

/** Vormerkung verwerfen (nach jeder Pruefung, egal mit welchem Ergebnis). */
export function clearPendingReauth(): void {
  try {
    window.sessionStorage.removeItem(REAUTH_STORAGE_KEY);
  } catch {
    /* nichts zu tun */
  }
}

function readPending(): PendingReauth | null {
  let raw: string | null;
  try {
    raw = window.sessionStorage.getItem(REAUTH_STORAGE_KEY);
  } catch {
    return null;
  }
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return null;
    const { sub, nonce, resume, createdAt } = parsed as Record<string, unknown>;
    if (
      typeof sub !== "string" ||
      typeof nonce !== "string" ||
      typeof resume !== "string" ||
      typeof createdAt !== "number"
    ) {
      return null;
    }
    return { sub, nonce, resume, createdAt };
  } catch {
    return null;
  }
}

/**
 * Prueft (ohne zu loeschen), ob die Fortsetzung zur Vormerkung passt:
 * gleicher User, gleiche Nonce, gleiche Aktion, juenger als 10 Minuten.
 * Der Aufrufer verwirft die Vormerkung danach mit clearPendingReauth().
 */
export function verifyPendingReauth(
  check: { sub: string | undefined; nonce: string | undefined; resume: string },
  now: number = Date.now(),
): boolean {
  const pending = readPending();
  if (!pending || !check.sub || !check.nonce) return false;
  if (pending.sub !== check.sub) return false;
  if (pending.nonce !== check.nonce) return false;
  if (pending.resume !== check.resume) return false;
  const age = now - pending.createdAt;
  return age >= 0 && age < REAUTH_MAX_AGE_MS;
}

/** Nur interne Pfade (kein Open-Redirect): "/..." aber nicht "//..." oder "/\\...". */
export function safeInternalPath(value: unknown): string | null {
  if (typeof value !== "string") return null;
  if (!value.startsWith("/") || value.startsWith("//") || value.startsWith("/\\")) {
    return null;
  }
  return value;
}

/** Liest den mitgereisten state; nur interne Pfade (kein Open-Redirect). */
export function readReauthState(state: unknown): ReauthState | null {
  if (!state || typeof state !== "object") return null;
  const { returnTo, resume, nonce } = state as Record<string, unknown>;
  if (typeof returnTo !== "string" || typeof resume !== "string") return null;
  if (typeof nonce !== "string" || nonce === "") return null;
  if (safeInternalPath(returnTo) === null) return null;
  return { returnTo, resume, nonce };
}

/** OIDC-state einer normalen Anmeldung: Ruecksprung zum Deep-Link. */
export interface LoginReturnState {
  returnTo: string;
}

/** Ruecksprung einer normalen Anmeldung lesen (nur interne Pfade). */
export function readLoginReturnTo(state: unknown): string | null {
  if (!state || typeof state !== "object") return null;
  return safeInternalPath((state as Record<string, unknown>).returnTo);
}

/**
 * Ist die Anmeldung fuer DELETE /me zu alt? `auth_time` in Sekunden aus
 * dem ID-Token-Profil. Fehlt sie, gilt die Anmeldung nicht als veraltet
 * (sonst droht eine Re-Anmelde-Schleife).
 */
export function isAuthTimeStale(authTime: unknown, now: number = Date.now()): boolean {
  if (typeof authTime !== "number") return false;
  return now / 1000 - authTime >= REAUTH_BACKEND_MAX_AGE_S;
}

/** Router-State fuer die Zielseite nach der Re-Anmeldung. */
export interface ResumeLocationState {
  resume?: string;
  nonce?: string;
}
