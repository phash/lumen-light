import { useEffect, useRef } from "react";
import { useAuth } from "react-oidc-context";
import { useNavigate } from "react-router-dom";

import { clearSigninCallbackProcessed, wasSigninCallbackProcessed } from "./config";
import {
  clearPendingReauth,
  readLoginReturnTo,
  readReauthState,
  type ResumeLocationState,
} from "./reauth";

/**
 * Landing-Page nach OIDC-Code-Eintausch. react-oidc-context verarbeitet
 * den ?code-Parameter automatisch beim Mount; wir warten und navigieren
 * dann zum Deep-Link bzw. in den Marketplace.
 */
export default function Callback() {
  const auth = useAuth();
  const navigate = useNavigate();
  // Ob gerade ein echter Code-Tausch lief, sagt der Merker aus
  // config.ts:onSigninCallback — nicht window.location: die Auth-Parameter
  // raeumt der AuthProvider per replaceState weg, je nach Mount-Zeitpunkt
  // schon vor dem ersten Render. Ohne Code-Tausch ist `user.state` nur ein
  // Rest aus dem User-Store (Replay). Callback bleibt trotzdem statisch in
  // App.tsx importiert (kein lazy): die Login-Rueckkehr soll ohne weiteren
  // Chunk-Download sofort rendern.
  // Ref statt lokaler Variable: der Merker wird genau einmal verbraucht,
  // ein erneuter Effekt-Lauf (StrictMode, neues auth.user) sieht denselben Wert.
  const freshRef = useRef<boolean | null>(null);

  useEffect(() => {
    if (!auth.isLoading && auth.isAuthenticated) {
      if (freshRef.current === null) {
        freshRef.current = wasSigninCallbackProcessed();
        clearSigninCallbackProcessed();
      }
      const fresh = freshRef.current;
      // Re-Anmeldung fuer eine sensible Aktion: zurueck zur Ausgangsseite,
      // die Aktion wird dort nach Pruefung fortgesetzt (siehe auth/reauth.ts).
      const reauth = readReauthState(auth.user?.state);
      if (reauth && fresh) {
        const state: ResumeLocationState = { resume: reauth.resume, nonce: reauth.nonce };
        void navigate(reauth.returnTo, { replace: true, state });
        return;
      }
      // Kein frischer Code-Tausch: eine evtl. offene Vormerkung verwerfen.
      if (reauth) clearPendingReauth();
      // Normale Anmeldung: zurueck zum Deep-Link, von dem Login kam
      // (Login.tsx gibt ihn im OIDC-state mit). Nur nach frischem
      // Code-Tausch — sonst ist user.state ein Rest aus dem User-Store.
      const returnTo = fresh && !reauth ? readLoginReturnTo(auth.user?.state) : null;
      void navigate(returnTo ?? "/marketplace", { replace: true });
    } else if (!auth.isLoading && auth.error) {
      void navigate("/login", { replace: true });
    }
  }, [auth.isLoading, auth.isAuthenticated, auth.error, auth.user, navigate]);

  return (
    <div data-testid="page-callback" className="p-8 text-stone-400">
      Anmeldung wird abgeschlossen …
    </div>
  );
}
