/**
 * OIDC-Konfiguration fuer den AuthProvider.
 * Liest VITE_*-Env-Vars zur Build-Zeit. Production-Run-Time-Config
 * folgt in Iteration 7.
 */
import type { AuthProviderProps } from "react-oidc-context";

import { getUserManager } from "./userManager";

// Security-Audit 2026-11, Runde 3: merkt sich, dass der AuthProvider gerade
// echte Auth-Parameter (?code/state) eingetauscht hat. Gesetzt direkt vor dem
// replaceState, das sie aus der URL raeumt — danach kann `Callback` sie nicht
// mehr aus window.location lesen. Der AuthProvider ruft onSigninCallback vor
// dem Status-Wechsel auf "angemeldet", der Merker steht also schon, wenn
// `Callback` reagiert. Einmalig: `Callback` verbraucht ihn per
// clearSigninCallbackProcessed(), damit ein spaeterer /callback ohne neuen
// Code-Tausch (Replay aus dem User-Store) nicht als frisch gilt.
let signinCallbackProcessed = false;

export function wasSigninCallbackProcessed(): boolean {
  return signinCallbackProcessed;
}

export function clearSigninCallbackProcessed(): void {
  signinCallbackProcessed = false;
}

export const oidcConfig: AuthProviderProps = {
  // Gemeinsame Instanz mit dem ApiClient (stiller Renew bei 401, siehe
  // userManager.ts); Einstellungen inkl. sessionStorage-Store liegen dort.
  userManager: getUserManager(),
  // Nach erfolgreichem Code-Tausch History-State aufraeumen, kein /callback
  // im Browser-URL stehenlassen.
  onSigninCallback: () => {
    signinCallbackProcessed = true;
    window.history.replaceState({}, document.title, window.location.pathname);
  },
};
