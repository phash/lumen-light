import { useLayoutEffect, useMemo, useState } from "react";
import { type AuthContextProps, useAuth } from "react-oidc-context";

import { getUserManager } from "../auth/userManager";
import { RUNTIME_CONFIG } from "../runtime-config";
import { createApiClient, type ApiClient } from "./client";

/** Aktueller Auth-Stand ausserhalb des Render-Zyklus (fuer getUser). */
interface AuthBox {
  readonly get: () => AuthContextProps;
  readonly set: (auth: AuthContextProps) => void;
}

function makeAuthBox(initial: AuthContextProps): AuthBox {
  let current = initial;
  return {
    get: () => current,
    set: (auth) => {
      current = auth;
    },
  };
}

/**
 * Ein ApiClient pro angemeldetem Benutzer. Ein stiller Token-Renew liefert
 * ein neues User-Objekt, darf aber KEINEN neuen Client erzeugen: der Client
 * haelt die Edit-Revisionen pro Bild (sonst naechster PUT mit revision=0 ->
 * 409 und die letzte Aenderung geht verloren) und [api]-Effekte wuerden neu
 * laden. Das Token kommt daher ueber eine Box mit dem aktuellen Auth-Stand,
 * der Client wechselt nur mit dem `sub` (Ab-/Anmelden, Benutzerwechsel).
 */
export function useApi(): ApiClient {
  const auth = useAuth();
  const [box] = useState(() => makeAuthBox(auth));
  useLayoutEffect(() => {
    box.set(auth);
  });
  const sub = auth.user?.profile.sub ?? null;
  return useMemo(
    () =>
      createApiClient({
        baseUrl: RUNTIME_CONFIG.API_BASE,
        getUser: () => box.get().user,
        // Abgelaufenes Token (verpasster Renew, Laptop im Ruhezustand): einmal
        // still erneuern; scheitert das, kommt der 401 beim Aufrufer an.
        // Direkt am UserManager, nicht ueber den Kontext: dessen signinSilent
        // setzt isLoading und RequireAuth wuerde die Seite unmounten.
        onUnauthorized: async () => {
          const renewed = await getUserManager().signinSilent();
          // Nur fuer denselben Benutzer wiederholen.
          return renewed && renewed.profile.sub === sub ? renewed : null;
        },
      }),
    [box, sub],
  );
}
