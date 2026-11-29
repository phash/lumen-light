import { useEffect, useRef } from "react";
import { useLocation } from "react-router-dom";

import { isUntrackedPath } from "./trackedPaths";

declare global {
  interface Window {
    _paq?: unknown[][];
  }
}

/**
 * Verwirft jede Tracker-Anfrage (Link-/Download-Klick, Pageview, Ping).
 * Matomo schickt eine Anfrage nur, wenn die Custom-Request-Processing-
 * Funktion einen nicht-leeren String liefert (Integrationstest gegen die
 * vendorte Kopie in tests/MatomoRouteTracker.test.tsx). Der gepinnte
 * Tracker kennt kein `disableLinkTracking` — ein Push darauf wirft einen
 * TypeError —, daher dieser Weg.
 */
function dropTrackerRequest(): string {
  return "";
}

/**
 * Meldet SPA-Navigationen an Matomo. Der initiale Pageview kommt bereits aus
 * public/analytics.js — daher wird der erste Render uebersprungen, damit der
 * Einstieg nicht doppelt gezaehlt wird. Cookieless/DNT-Setup steckt in
 * analytics.js; hier wird nur pro Routenwechsel ein trackPageView gepusht.
 * Nur der Pfad wird gemeldet — Query-Parameter (z.B. ?image=<id>) tragen
 * private Ressourcen-IDs und gehoeren nicht in Third-Party-Logs.
 * App-Routen (Editor, Bibliothek, Account, Admin, Callback) werden nie
 * gemeldet, auch nicht per SPA-Wechsel von einer oeffentlichen Seite aus.
 * Ist der Tracker dort schon geladen (Einstieg ueber eine oeffentliche
 * Seite), wird er beim Betreten stummgeschaltet — sonst wuerde das Link-
 * Tracking Klicks auf externe Links/Downloads im App-Bereich melden — und
 * auf oeffentlichen Seiten wieder freigegeben.
 */
export default function MatomoRouteTracker(): null {
  const location = useLocation();
  const isFirst = useRef(true);

  useEffect(() => {
    const paq = window._paq;
    const untracked = isUntrackedPath(location.pathname);
    // Bei jedem Wechsel setzen (idempotent): Stummschaltung VOR einem
    // eventuellen Pageview aufheben, sonst ginge er verloren.
    paq?.push(["setCustomRequestProcessing", untracked ? dropTrackerRequest : null]);
    if (isFirst.current) {
      isFirst.current = false;
      return;
    }
    if (!paq || untracked) return;
    paq.push(["setCustomUrl", window.location.origin + location.pathname]);
    paq.push(["setDocumentTitle", document.title]);
    paq.push(["trackPageView"]);
  }, [location.pathname]);

  return null;
}
