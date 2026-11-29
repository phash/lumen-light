/**
 * Meldet frisch hochgeladene Vorschaubilder (Antwort von
 * PUT /images/{id}/thumbnail) an die Bibliothek.
 *
 * Hintergrund: Beim Verlassen des Editors laeuft der letzte Vorschau-Upload
 * oft noch, waehrend die Bibliothek schon ihre Liste geladen hat — ohne
 * Meldung zeigt die Kachel bis zum naechsten Laden die alte Vorschau.
 */
import type { Image } from "../api/client";

type Listener = (image: Image) => void;

const listeners = new Set<Listener>();

export function subscribeThumbnailUpdated(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function emitThumbnailUpdated(image: Image): void {
  for (const listener of [...listeners]) listener(image);
}
