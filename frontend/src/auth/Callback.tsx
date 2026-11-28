import { useEffect } from "react";
import { useAuth } from "react-oidc-context";
import { useNavigate } from "react-router-dom";

import { readReauthState, type ResumeLocationState } from "./reauth";

/**
 * Landing-Page nach OIDC-Code-Eintausch. react-oidc-context verarbeitet
 * den ?code-Parameter automatisch beim Mount; wir warten und navigieren
 * dann zur Landing- bzw. Editor-Page.
 */
export default function Callback() {
  const auth = useAuth();
  const navigate = useNavigate();

  useEffect(() => {
    if (!auth.isLoading && auth.isAuthenticated) {
      // Re-Anmeldung fuer eine sensible Aktion: zurueck zur Ausgangsseite,
      // die Aktion wird dort fortgesetzt (siehe auth/reauth.ts).
      const reauth = readReauthState(auth.user?.state);
      if (reauth) {
        const state: ResumeLocationState = { resume: reauth.resume };
        void navigate(reauth.returnTo, { replace: true, state });
        return;
      }
      void navigate("/editor", { replace: true });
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
