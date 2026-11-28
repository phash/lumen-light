/**
 * Re-Authentifizierung fuer sensible Aktionen (Audit 2026-11-28).
 *
 * DELETE /me verlangt eine frische Anmeldung (Backend prueft auth_time,
 * sonst 401 mit code "reauth_required"). Die SPA meldet dann per
 * prompt=login/max_age=0 neu an; das Ziel und die fortzusetzende Aktion
 * reisen im OIDC-state mit und kommen im Callback als `user.state` zurueck.
 */
import type { SigninRedirectArgs } from "oidc-client-ts";

export const REAUTH_REQUIRED_CODE = "reauth_required";
export const RESUME_DELETE_ACCOUNT = "delete-account";

export interface ReauthState {
  returnTo: string;
  resume: string;
}

/** Argumente fuer signinRedirect: erzwingt die Passwort-Abfrage. */
export function reauthSigninArgs(returnTo: string, resume: string): SigninRedirectArgs {
  const state: ReauthState = { returnTo, resume };
  return { prompt: "login", max_age: 0, state };
}

/** Liest den mitgereisten state; nur interne Pfade (kein Open-Redirect). */
export function readReauthState(state: unknown): ReauthState | null {
  if (!state || typeof state !== "object") return null;
  const { returnTo, resume } = state as Record<string, unknown>;
  if (typeof returnTo !== "string" || typeof resume !== "string") return null;
  if (!returnTo.startsWith("/") || returnTo.startsWith("//")) return null;
  return { returnTo, resume };
}

/** Router-State fuer die Zielseite nach der Re-Anmeldung. */
export interface ResumeLocationState {
  resume?: string;
}
