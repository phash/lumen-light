/**
 * Veraltete Vorschaubilder nach Batch-Apply (Review 2026-11).
 *
 * Vorschaubilder entstehen nur im Browser-Editor (H2a); POST
 * /presets/{id}/apply aendert den Bearbeitungsstand, nicht die Vorschau.
 * Hier merkt sich die Bibliothek, welche Vorschau zum Zeitpunkt des Anwendens
 * aktuell war (Objekt-Pfad ohne Signatur). Solange ein Bild noch genau diese
 * Vorschau hat, gilt sie als veraltet; ein neuer Upload aus dem Editor hat
 * einen neuen Key und loescht die Markierung von selbst.
 *
 * Modul-Cache: ueberlebt den Weg Bibliothek -> Editor -> Bibliothek, nicht
 * aber ein Neuladen der Seite (serverseitiges Flag fehlt noch).
 */
import { useSyncExternalStore } from "react";

import type { Image } from "../api/client";

/** Bild-ID -> Pfad der Vorschau beim Anwenden (null = keine Vorschau). */
const stale = new Map<string, string | null>();
const listeners = new Set<() => void>();
let version = 0;

function notify() {
  version += 1;
  for (const l of [...listeners]) l();
}

/** Signierte URL -> stabiler Objekt-Pfad (Query mit Signatur weg). */
function thumbKey(url: string | null | undefined): string | null {
  if (!url) return null;
  const q = url.indexOf("?");
  return q < 0 ? url : url.slice(0, q);
}

export function markThumbsStale(images: readonly Image[]): void {
  for (const img of images) stale.set(img.id, thumbKey(img.thumbUrl));
  if (images.length > 0) notify();
}

/** Nach neuem Laden: Eintraege mit inzwischen neuer Vorschau verwerfen. */
export function pruneStaleThumbs(images: readonly Image[]): void {
  let changed = false;
  for (const img of images) {
    if (stale.has(img.id) && stale.get(img.id) !== thumbKey(img.thumbUrl)) {
      stale.delete(img.id);
      changed = true;
    }
  }
  if (changed) notify();
}

export function isThumbStale(image: Image): boolean {
  return stale.has(image.id) && stale.get(image.id) === thumbKey(image.thumbUrl);
}

/** Nur fuer Tests. */
export function resetStaleThumbs(): void {
  stale.clear();
  notify();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useThumbStale(image: Image): boolean {
  useSyncExternalStore(subscribe, () => version, () => version);
  return isThumbStale(image);
}

const STALE_TITLE = "Vorschau zeigt noch den Stand vor dem Preset – im Editor öffnen, um sie zu erneuern";

/** Kleiner Hinweis „Vorschau veraltet" fuer Kachel, Zeile, Lupe, Vergleich. */
export function StaleBadge({
  image,
  testId,
  className = "",
}: {
  readonly image: Image;
  readonly testId: string;
  readonly className?: string;
}) {
  const isStale = useThumbStale(image);
  if (!isStale) return null;
  return (
    <span
      data-testid={testId}
      title={STALE_TITLE}
      className={`border border-amber-300/50 bg-stone-950/85 px-1.5 py-0.5 text-[10px] uppercase tracking-[0.12em] text-amber-200 ${className}`}
    >
      Vorschau veraltet
    </span>
  );
}
