/**
 * Routen, auf denen KEIN Tracking laeuft (Security-Audit 2026-11, B-2):
 * angemeldete App-Bereiche (Tokens im sessionStorage) und der OIDC-Callback
 * (URL traegt ?code/&state). public/analytics.js laedt dort den Tracker gar
 * nicht erst, MatomoRouteTracker meldet SPA-Wechsel dorthin nicht.
 * public/analytics.js ist ein klassisches Script und kann nicht importieren —
 * die Liste steht dort als `UNTRACKED = [...]` ein zweites Mal
 * (Sync-Test: tests/analytics.test.ts).
 */
export const UNTRACKED_PREFIXES: readonly string[] = [
  "/editor",
  "/library",
  "/account",
  "/admin",
  "/callback",
];

/**
 * true, wenn der Pfad eine der Routen oder ein Unterpfad davon ist.
 * Vergleich ohne Gross-/Kleinschreibung (/Library, /EDITOR) — der Router
 * matcht case-insensitiv, die Praefixe sind klein geschrieben.
 * Vorher wird die Prozent-Kodierung aufgeloest (/%6Cibrary = /library, der
 * Router dekodiert ebenfalls); kaputte Kodierung (/%E0%A4%A) faellt auf den
 * Rohpfad zurueck statt zu werfen.
 */
export function isUntrackedPath(pathname: string): boolean {
  let decoded = pathname;
  try {
    decoded = decodeURIComponent(pathname);
  } catch {
    // URIError: Rohpfad vergleichen
  }
  const lower = decoded.toLowerCase();
  return UNTRACKED_PREFIXES.some((p) => lower === p || lower.startsWith(p + "/"));
}
