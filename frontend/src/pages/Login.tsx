import { useEffect } from "react";
import { useAuth } from "react-oidc-context";
import { useLocation, useNavigate } from "react-router-dom";

import { type LoginReturnState, safeInternalPath } from "../auth/reauth";
import { TITLE_SUFFIX, usePageMeta } from "../hooks/usePageMeta";

interface LocationState {
  from?: { pathname?: string; search?: string; hash?: string };
}

/** Ziel aus RequireAuth/RequireAdmin/Marketplace inkl. Suchparametern. */
function fromTarget(state: LocationState | null): string | null {
  const from = state?.from;
  if (!from?.pathname) return null;
  return safeInternalPath(`${from.pathname}${from.search ?? ""}${from.hash ?? ""}`);
}

export default function Login() {
  usePageMeta(`Anmelden${TITLE_SUFFIX}`);
  const auth = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const fromState = location.state as LocationState | null;

  useEffect(() => {
    if (auth.isAuthenticated) {
      void navigate(fromTarget(fromState) ?? "/marketplace", { replace: true });
    }
  }, [auth.isAuthenticated, fromState, navigate]);

  const onLogin = () => {
    // Deep-Link ueber den Keycloak-Umweg retten: Callback.tsx liest ihn
    // aus user.state und navigiert dorthin statt immer in den Marketplace.
    const returnTo = fromTarget(fromState);
    const state: LoginReturnState | undefined = returnTo ? { returnTo } : undefined;
    void auth.signinRedirect(state ? { state } : undefined);
  };

  return (
    <section data-testid="page-login" className="p-8">
      <h1 className="text-3xl">Anmelden</h1>
      <p className="mt-2 text-stone-400">
        Lumen nutzt Keycloak (Realm <code className="text-amber-200">lumen</code>) für
        Single-Sign-On. Klick auf „Mit Keycloak anmelden&ldquo; leitet dich zum
        Keycloak-Login weiter und nach erfolgreicher Anmeldung zurück.
      </p>
      {auth.error && (
        <p
          data-testid="login-error"
          role="alert"
          className="mt-4 text-sm text-red-400"
        >
          Anmeldung fehlgeschlagen — bitte erneut versuchen.
        </p>
      )}
      <button
        type="button"
        onClick={onLogin}
        className="mt-4 border border-stone-700 px-4 py-2 hover:border-amber-300/50 hover:text-amber-200"
      >
        Mit Keycloak anmelden
      </button>
    </section>
  );
}
