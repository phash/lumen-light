/**
 * Gemeinsamer UserManager fuer AuthProvider und ApiClient.
 *
 * Der 401-Renew im ApiClient darf NICHT die signinSilent-Methode aus
 * react-oidc-context nehmen: die dispatcht NAVIGATOR_INIT (isLoading=true),
 * RequireAuth unmountet dann die ganze Seite (Undo-Historie, dekodiertes RAW
 * weg), und ein gescheiterter Renew endet in einer Remount-Schleife. Direkt
 * am UserManager feuert ein Renew nur userLoaded -> USER_LOADED.
 *
 * Lazy: das Modul wird auch beim Prerendern (Node, ohne window) importiert.
 */
import { UserManager, WebStorageStateStore } from "oidc-client-ts";

import { RUNTIME_CONFIG } from "../runtime-config";

let instance: UserManager | null = null;

export function getUserManager(): UserManager {
  instance ??= new UserManager({
    authority: RUNTIME_CONFIG.KEYCLOAK_AUTHORITY,
    client_id: RUNTIME_CONFIG.KEYCLOAK_CLIENT_ID,
    redirect_uri: `${window.location.origin}/callback`,
    post_logout_redirect_uri: window.location.origin,
    response_type: "code",
    scope: "openid profile email",
    // sessionStorage statt localStorage: Refresh-Token ist nur fuer den
    // aktuellen Tab gueltig — minimiert Token-Leak-Window beim Browser-Crash.
    userStore: new WebStorageStateStore({ store: window.sessionStorage }),
  });
  return instance;
}
