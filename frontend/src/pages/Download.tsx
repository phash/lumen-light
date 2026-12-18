import { TITLE_SUFFIX, usePageMeta } from "../hooks/usePageMeta";

/**
 * Download-Seite der Desktop-App. N9 Task 6: nur Platzhalter, damit Kopf und
 * Startseite schon verlinken koennen; Versionen aus releases.json folgen in
 * Task 7.
 */
export default function Download() {
  usePageMeta(`Download${TITLE_SUFFIX}`);
  return (
    <section data-testid="page-download" className="p-8 max-w-2xl">
      <h1 className="text-3xl">Download</h1>
      <p className="mt-2 text-stone-400">Noch keine Version verfügbar.</p>
    </section>
  );
}
