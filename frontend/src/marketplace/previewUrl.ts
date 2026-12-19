/**
 * Der Server liefert `previewUrl` als Pfad (`/api/v1/marketplace/...`). In
 * Produktion liegen Web und API auf demselben Ursprung; lokal zeigt API_BASE
 * auf einen anderen Port. Deshalb gegen den Ursprung von API_BASE aufloesen.
 */
export function resolvePreviewUrl(apiBase: string, previewUrl: string): string {
  if (!previewUrl.startsWith("/")) return previewUrl;
  try {
    const origin =
      typeof window !== "undefined" ? window.location.origin : "http://localhost";
    return new URL(previewUrl, new URL(apiBase, origin)).toString();
  } catch {
    return previewUrl;
  }
}
