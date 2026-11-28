import { useEffect, useState } from "react";
import { hasAuthParams, useAuth } from "react-oidc-context";
import { useNavigate } from "react-router-dom";

import {
  clearPendingReauth,
  readReauthState,
  type ResumeLocationState,
} from "./reauth";

/**
 * Landing-Page nach OIDC-Code-Eintausch. react-oidc-context verarbeitet
 * den ?code-Parameter automatisch beim Mount; wir warten und navigieren
 * dann zur Landing- bzw. Editor-Page.
 */
export default function Callback() {
  const auth = useAuth();
  const navigate = useNavigate();
  // Beim ersten Render festhalten, ob die URL echte Auth-Parameter traegt:
  // der AuthProvider raeumt sie nach dem Code-Tausch per replaceState weg.
  // Ohne sie ist `user.state` nur ein Rest aus dem User-Store (Replay).
  const [hadAuthParams] = useState(
    () => typeof window !== "undefined" && hasAuthParams(window.location),
  );

  useEffect(() => {
    if (!auth.isLoading && auth.isAuthenticated) {
      // Re-Anmeldung fuer eine sensible Aktion: zurueck zur Ausgangsseite,
      // die Aktion wird dort nach Pruefung fortgesetzt (siehe auth/reauth.ts).
      const reauth = readReauthState(auth.user?.state);
      if (reauth && hadAuthParams) {
        const state: ResumeLocationState = { resume: reauth.resume, nonce: reauth.nonce };
        void navigate(reauth.returnTo, { replace: true, state });
        return;
      }
      // Kein frischer Code-Tausch: eine evtl. offene Vormerkung verwerfen.
      if (reauth) clearPendingReauth();
      void navigate("/editor", { replace: true });
    } else if (!auth.isLoading && auth.error) {
      void navigate("/login", { replace: true });
    }
  }, [auth.isLoading, auth.isAuthenticated, auth.error, auth.user, navigate, hadAuthParams]);

  return (
    <div data-testid="page-callback" className="p-8 text-stone-400">
      Anmeldung wird abgeschlossen …
    </div>
  );
}
