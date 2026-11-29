import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";

import { useApi } from "../api/use-api";
import type { Image, ImageMetaPatch } from "../api/client";
import { UPLOAD_PICKER_ACCEPT, uploadImage } from "../api/upload";
import ShortcutCheatsheet from "../editor/ShortcutCheatsheet";
import { getSingleKeyShortcutsEnabled } from "../editor/shortcutPrefs";
import { thumbnailFromFile } from "../editor/thumbnail";
import { TITLE_SUFFIX, usePageMeta } from "../hooks/usePageMeta";
import { useFocusRequest } from "../hooks/useFocusRequest";
import CompareView from "../library/CompareView";
import FilterBar, {
  DEFAULT_FILTER,
  isFilterActive,
  toListQuery,
  type LibraryFilter,
} from "../library/FilterBar";
import LibraryGrid from "../library/LibraryGrid";
import LibraryList from "../library/LibraryList";
import { filterFromParams, filterToParams } from "../library/filterUrl";
import Loupe from "../library/Loupe";
import { ColorLabelPicker, FlagButtons, StarRating } from "../library/MetaControls";
import { isShortcutBlocked, libraryKeyAction } from "../library/libraryKeys";
import { IMAGE_META_BATCH_MAX, announcePatch, chunked } from "../library/meta";
import { createMetaSync, type MetaSender } from "../library/metaSync";
import { markThumbsStale, pruneStaleThumbs } from "../library/staleThumbs";
import { subscribeThumbnailUpdated } from "../library/thumbnailEvents";
import { getLibraryView, setLibraryView, type LibraryView } from "../library/viewPrefs";
import BatchApplyModal from "./BatchApplyModal";

/** Fortschritt der Upload-Warteschlange (`done` von `total`). */
interface UploadProgress {
  readonly done: number;
  readonly total: number;
}

function uploadPendingText(p: UploadProgress): string {
  return p.total > 1 ? `Wird hochgeladen … (${p.done + 1} von ${p.total})` : "Wird hochgeladen …";
}

export default function Library() {
  usePageMeta(`Bibliothek${TITLE_SUFFIX}`);
  const api = useApi();
  const navigate = useNavigate();
  const requestFocus = useFocusRequest();
  const [images, setImages] = useState<Image[]>([]);
  // Erst nach dem ersten Laden zwischen "leer" und "laedt" unterscheiden.
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Upload-Warteschlange: mehrere Dateien nacheinander, auch nachgereichte.
  const [uploadProgress, setUploadProgress] = useState<UploadProgress | null>(null);
  const [uploadNotice, setUploadNotice] = useState<string | null>(null);
  const uploadQueue = useRef<File[]>([]);
  const uploadRunning = useRef(false);
  const [stripExif, setStripExif] = useState(true);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [batchOpen, setBatchOpen] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  // Zweistufiges Loeschen: erst Klick auf „Löschen" merkt sich die ID, der
  // zweite Klick auf das bestaetigende „Löschen" loescht tatsaechlich. Schuetzt vor
  // Fehlklick — das Original im Cloud-Speicher ist unwiderruflich weg.
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  // Nur Ladefehler bieten „Erneut versuchen" an (Upload/Delete nicht).
  const [loadFailed, setLoadFailed] = useState(false);
  // H2b/H2d: Filter/Sortierung (serverseitig) leben in der URL, damit
  // Neuladen und Zurueck aus dem Editor sie behalten; Ansicht (gemerkt) nicht.
  const [searchParams, setSearchParams] = useSearchParams();
  const paramsKey = searchParams.toString();
  const filter = useMemo(() => filterFromParams(new URLSearchParams(paramsKey)), [paramsKey]);
  // replace: Filterklicks fuellen den Verlauf nicht; die URL des Eintrags
  // traegt den Stand trotzdem (Zurueck aus dem Editor landet darauf).
  const setFilter = (next: LibraryFilter) =>
    setSearchParams((prev) => filterToParams(next, prev), { replace: true });
  const [view, setView] = useState<LibraryView>(() => getLibraryView());
  // aria-live-Ansage; `n` erzwingt eine neue Ansage bei gleichem Text.
  const [announcement, setAnnouncement] = useState<{ text: string; n: number }>({
    text: "",
    n: 0,
  });
  // H2c: Lupe (Start-Bild), Vergleich und Tastenkuerzel-Hilfe.
  const [loupeId, setLoupeId] = useState<string | null>(null);
  const [compareOpen, setCompareOpen] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  // Lupe per Taste geoeffnet -> Fokus beim Schliessen zurueck auf die Zeile.
  const loupeFromKey = useRef(false);

  // Nur die juengste Liste gewinnt (schnelles Umschalten der Filter).
  const loadSeq = useRef(0);
  // Optimistische Meta-Aenderungen: pro Bild eingereiht, pro Feld die
  // juengste Eingabe (Details in library/metaSync.ts).
  const [metaSync] = useState(() => createMetaSync(setImages));
  // Frische Vorschaubilder aus dem Editor (Meldung kann vor der Liste kommen).
  const freshThumbs = useRef(new Map<string, { image: Image; seq: number }>());
  const thumbSeq = useRef(0);

  const announce = (text: string) => setAnnouncement((a) => ({ text, n: a.n + 1 }));

  const toggleSelected = (id: string) => {
    setToast(null);
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  /** Liste laden; liefert die Liste (null bei Fehler/ueberholt). */
  const refresh = useCallback(async (): Promise<Image[] | null> => {
    const seq = ++loadSeq.current;
    const metaToken = metaSync.listToken();
    const thumbToken = thumbSeq.current;
    try {
      const raw = await api.listImages("ready", toListQuery(filter));
      if (seq !== loadSeq.current) return null;
      // Waehrend des Ladens gemeldete Vorschaubilder sind neuer als die Liste.
      const fresh = freshThumbs.current;
      const withThumbs = raw.map((img) => {
        const f = fresh.get(img.id);
        return f && f.seq > thumbToken
          ? { ...img, thumbUrl: f.image.thumbUrl, previewUrl: f.image.previewUrl }
          : img;
      });
      for (const [id, f] of fresh) if (f.seq <= thumbToken) fresh.delete(id);
      const list = metaSync.reconcile(withThumbs, metaToken);
      pruneStaleThumbs(list);
      setImages(list);
      // Auswahl bleibt eine Teilmenge des Sichtbaren: Batch-Aktionen sollen
      // keine weggefilterten Bilder treffen.
      const visible = new Set(list.map((i) => i.id));
      setSelected((prev) => {
        const next = new Set([...prev].filter((id) => visible.has(id)));
        return next.size === prev.size ? prev : next;
      });
      setError(null);
      setLoadFailed(false);
      return list;
    } catch (err) {
      if (seq !== loadSeq.current) return null;
      setError(err instanceof Error ? err.message : "Liste laden fehlgeschlagen");
      setLoadFailed(true);
      return null;
    } finally {
      if (seq === loadSeq.current) setLoaded(true);
    }
  }, [api, filter, metaSync]);

  // Vorschau-Upload aus dem Editor beendet -> Kachel sofort tauschen.
  useEffect(
    () =>
      subscribeThumbnailUpdated((image) => {
        freshThumbs.current.set(image.id, { image, seq: ++thumbSeq.current });
        pruneStaleThumbs([image]);
        setImages((prev) =>
          prev.map((img) =>
            img.id === image.id
              ? { ...img, thumbUrl: image.thumbUrl, previewUrl: image.previewUrl }
              : img,
          ),
        );
      }),
    [],
  );

  useEffect(() => {
    // Daten beim Mount und bei Filterwechsel laden.
    void refresh();
  }, [refresh]);

  const changeView = (next: LibraryView) => {
    setLibraryView(next);
    setView(next);
  };

  /** H2b: Bewertung/Label/Markierung optimistisch setzen; bei Fehler die
   *  betroffenen Felder auf den letzten bestaetigten Stand zurueck. Bilder,
   *  die nach der Aenderung nicht mehr zum Filter passen, bleiben bis zum
   *  naechsten Laden sichtbar (kein Wegspringen unter dem Cursor). Mehr als
   *  500 Bilder gehen in Teilen raus (Backend-Grenze). */
  const changeMeta = async (ids: readonly string[], patch: ImageMetaPatch) => {
    if (ids.length === 0) return;
    setError(null);
    announce(announcePatch(patch, ids.length));
    const single = ids.length === 1;
    const send: MetaSender = async (part, p) => {
      const [first] = part;
      return single && first !== undefined
        ? [await api.updateImage(first, p)]
        : api.updateImages(part, p);
    };
    const onFailed = (err: unknown) => {
      const reason = err instanceof Error ? err.message : "Unbekannter Fehler";
      setError(`Änderung nicht gespeichert: ${reason}`);
      announce("Änderung nicht gespeichert");
    };
    await Promise.all(
      chunked(ids, IMAGE_META_BATCH_MAX).map((part) => metaSync.change(part, patch, send, onFailed)),
    );
  };

  // Die Warteschlange laeuft ueber mehrere Renders: Filter (refresh) und
  // EXIF-Schalter muessen pro Datei aktuell gelesen werden, nicht aus dem
  // Render, in dem die Schleife gestartet wurde.
  const refreshRef = useRef(refresh);
  const stripExifRef = useRef(stripExif);
  useLayoutEffect(() => {
    refreshRef.current = refresh;
    stripExifRef.current = stripExif;
  });

  const uploadOne = async (file: File): Promise<Image> => {
    const uploaded = await uploadImage(api, file, { stripExif: stripExifRef.current });
    // H2a: Vorschaubild best effort — ein Fehler hier laesst den Upload
    // gelingen, die Zeile zeigt dann den Platzhalter.
    try {
      const thumb = await thumbnailFromFile(file);
      if (thumb) await api.putImageThumbnail(uploaded.id, thumb);
    } catch {
      // Platzhalter bis zum ersten Oeffnen im Editor.
    }
    return uploaded;
  };

  /** Warteschlange abarbeiten: eine Datei nach der anderen; Fehler einzelner
   *  Dateien werden gesammelt und am Ende gemeldet. */
  const runUploads = async () => {
    uploadRunning.current = true;
    setError(null);
    setUploadNotice(null);
    const failures: { name: string; reason: string }[] = [];
    const uploadedIds: string[] = [];
    let attempted = 0;
    let list: Image[] | null = null;
    for (let file = uploadQueue.current.shift(); file; file = uploadQueue.current.shift()) {
      attempted += 1;
      try {
        const uploaded = await uploadOne(file);
        uploadedIds.push(uploaded.id);
        list = await refreshRef.current();
      } catch (err) {
        const reason = err instanceof Error ? err.message : "Upload fehlgeschlagen";
        failures.push({ name: file.name, reason });
      }
      setUploadProgress((p) => (p ? { ...p, done: p.done + 1 } : p));
    }
    uploadRunning.current = false;
    setUploadProgress(null);
    // Nach dem letzten refresh() setzen — der loescht sonst die Meldung.
    const [onlyFailure] = failures;
    if (attempted === 1 && onlyFailure) setError(onlyFailure.reason);
    else if (failures.length > 0) {
      setError(
        `${failures.length} von ${attempted} Uploads fehlgeschlagen – ${failures
          .map((f) => `${f.name}: ${f.reason}`)
          .join("; ")}`,
      );
    }
    if (list) {
      const visible = new Set(list.map((i) => i.id));
      const hidden = uploadedIds.filter((id) => !visible.has(id)).length;
      if (hidden > 0) {
        setUploadNotice(
          hidden === 1
            ? "1 hochgeladenes Bild ist durch den Filter ausgeblendet."
            : `${hidden} hochgeladene Bilder sind durch den Filter ausgeblendet.`,
        );
      }
    }
  };

  const enqueueUploads = (files: readonly File[]) => {
    if (files.length === 0) return;
    uploadQueue.current.push(...files);
    setUploadProgress((p) => ({ done: p?.done ?? 0, total: (p?.total ?? 0) + files.length }));
    if (!uploadRunning.current) void runUploads();
  };

  const onDelete = async (id: string) => {
    setError(null);
    setConfirmDeleteId(null);
    // Fokus-Ziel nach dem Entfernen: naechstes Bild, sonst vorheriges,
    // sonst die Ueberschrift — sonst landet der Fokus im Body.
    const idx = images.findIndex((i) => i.id === id);
    const neighbor = images[idx + 1] ?? images[idx - 1];
    try {
      await api.deleteImage(id);
      requestFocus(neighbor ? `image-delete-${neighbor.id}` : "library-heading");
      await refresh();
    } catch (err) {
      requestFocus(`image-delete-${id}`);
      setError(err instanceof Error ? err.message : "Löschen fehlgeschlagen");
    }
  };

  const askDelete = (id: string) => {
    setError(null);
    setConfirmDeleteId(id);
  };
  const cancelDelete = (id: string) => {
    setConfirmDeleteId(null);
    requestFocus(`image-delete-${id}`);
  };
  // H2d: Original fuer den 1:1-Zoom der Lupe (signierte URL, nur bei Bedarf).
  const loadOriginalUrl = useCallback(
    async (id: string) => (await api.getImageUrl(id)).url,
    [api],
  );
  const openInEditor = (id: string) => void navigate(`/editor?image=${id}`);

  /** H2c/H2d: Lupe oeffnen; `fromKey` = per Enter auf Kachel/Zeile. */
  const openLoupe = (id: string, fromKey: boolean) => {
    loupeFromKey.current = fromKey;
    setLoupeId(id);
  };

  /** H2c: Lupe schliessen — Fokus auf die Kachel (Raster) bzw. in der
   *  Liste auf die Zeile (per Enter geoeffnet) oder den Lupen-Button des
   *  zuletzt gezeigten Bildes. */
  const closeLoupe = (currentId: string) => {
    setLoupeId(null);
    if (view === "grid") requestFocus(`image-tile-${currentId}`);
    else requestFocus(loupeFromKey.current ? `image-row-${currentId}` : `image-loupe-${currentId}`);
  };

  // Vergleich: genau zwei ausgewaehlte Bilder in Anzeige-Reihenfolge.
  const comparePair = images.filter((i) => selected.has(i.id));
  const pair: readonly [Image, Image] | null =
    comparePair.length === 2 && comparePair[0] && comparePair[1]
      ? [comparePair[0], comparePair[1]]
      : null;

  /** H2c/H2d: Einzeltasten auf einer Raster-Kachel oder Listen-Zeile.
   *  true = verarbeitet. */
  const onImageKey = (image: Image, event: KeyboardEvent<HTMLElement>): boolean => {
    if (!getSingleKeyShortcutsEnabled()) return false;
    if (isShortcutBlocked(event.target, document)) return false;
    const action = libraryKeyAction(event);
    switch (action?.kind) {
      case "meta":
        void changeMeta([image.id], action.patch);
        return true;
      case "loupe":
        openLoupe(image.id, true);
        return true;
      case "editor":
        openInEditor(image.id);
        return true;
      case "compare":
        if (pair) setCompareOpen(true);
        else announce("Zum Vergleichen genau zwei Bilder auswählen");
        return true;
      case "help":
        setHelpOpen(true);
        return true;
      default:
        return false;
    }
  };

  const onDrop = (event: React.DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    enqueueUploads([...event.dataTransfer.files]);
  };

  const onPick = (event: React.ChangeEvent<HTMLInputElement>) => {
    enqueueUploads([...(event.target.files ?? [])]);
    event.target.value = "";
  };

  const overlayOpen = loupeId !== null || (compareOpen && pair !== null);
  const liveRegion = (
    <div
      data-testid="library-announce"
      role="status"
      aria-live="polite"
      aria-atomic="true"
      className="sr-only"
    >
      <span key={announcement.n}>{announcement.text}</span>
    </div>
  );

  const filtered = isFilterActive(filter);
  const showFilterBar = loaded && (images.length > 0 || filtered);
  const selectedIds = [...selected];

  return (
    <section data-testid="page-library" className="px-4 py-8 sm:p-8">
      <div className="flex flex-wrap items-baseline justify-between gap-3">
        <h1 data-testid="library-heading" tabIndex={-1} className="text-3xl outline-none">
          Bibliothek
        </h1>
        {/* H2c: Tastenkuerzel-Hilfe (auch per „?" auf einer Kachel). */}
        <button
          type="button"
          data-testid="library-shortcuts-open"
          onClick={() => setHelpOpen(true)}
          className="flex items-center gap-2 text-xs text-stone-400 hover:text-amber-200"
        >
          <kbd
            aria-hidden="true"
            className="border border-stone-700 bg-stone-950 px-1.5 font-mono text-stone-300"
          >
            ?
          </kbd>
          Tastenkürzel
        </button>
      </div>
      <p className="mt-2 max-w-prose text-stone-400">
        Optionaler Cloud-Speicher: Bilder hier hochladen, um sie auf einem zweiten
        Gerät weiterzubearbeiten. Originale laufen direkt vom Browser zum
        Storage; nur kleine Vorschaubilder gehen zum Neu-Kodieren (ohne
        Metadaten) über den Server.
      </p>

      <div
        onDrop={onDrop}
        onDragOver={(e) => e.preventDefault()}
        className="mt-6 border border-dashed border-stone-700 p-6 text-stone-500 sm:p-8"
        data-testid="upload-dropzone"
      >
        <p>Bilder hierhin ziehen oder</p>
        {/* sr-only statt hidden: Input bleibt per Tab erreichbar, der
            Fokus-Ring wird ueber focus-within am Label sichtbar. */}
        <label className="mt-2 inline-block cursor-pointer text-amber-200 hover:underline focus-within:outline focus-within:outline-2 focus-within:outline-amber-300">
          Datei wählen
          <input
            type="file"
            accept={UPLOAD_PICKER_ACCEPT}
            multiple
            className="sr-only"
            onChange={onPick}
            data-testid="upload-input"
          />
        </label>
        <label className="mt-3 flex items-center gap-2 text-xs text-stone-400">
          <input
            type="checkbox"
            data-testid="upload-strip-exif"
            checked={stripExif}
            onChange={(e) => setStripExif(e.target.checked)}
            className="accent-amber-300"
          />
          EXIF/GPS aus JPEG entfernen (RAW behält Metadaten)
        </label>
        {uploadProgress && (
          <p data-testid="upload-pending" role="status" className="mt-2 text-amber-200/80">
            {uploadPendingText(uploadProgress)}
          </p>
        )}
        {uploadNotice && !uploadProgress && (
          <p data-testid="upload-hidden-notice" role="status" className="mt-2 text-stone-300">
            {uploadNotice}
          </p>
        )}
      </div>

      {error && (
        <div className="mt-4 flex flex-wrap items-center gap-3">
          <p data-testid="library-error" role="alert" className="text-red-400">
            {error}
          </p>
          {loadFailed && (
            <button
              type="button"
              data-testid="library-retry"
              onClick={() => void refresh()}
              className="text-xs uppercase tracking-[0.2em] border border-stone-700 px-3 py-1 text-stone-200 hover:border-amber-300/40 hover:text-amber-200"
            >
              Erneut versuchen
            </button>
          )}
        </div>
      )}

      {/* H2b: Ansage fuer Bewertungs-/Label-/Markierungs-Aenderungen.
          Waehrend Lupe/Vergleich offen sind, lebt sie im Dialog (aria-modal
          blendet den Rest der Seite fuer Screenreader aus). */}
      {!overlayOpen && liveRegion}

      {showFilterBar && (
        <FilterBar filter={filter} onChange={setFilter} view={view} onViewChange={changeView} />
      )}

      {images.length > 0 && (
        <div className="mt-4 flex flex-wrap items-center gap-x-4 gap-y-2 text-sm">
          <button
            type="button"
            data-testid="batch-apply-open"
            onClick={() => { setToast(null); setBatchOpen(true); }}
            disabled={selected.size === 0}
            className="text-amber-200 hover:underline disabled:opacity-40 disabled:no-underline"
          >
            Preset anwenden ({selected.size})
          </button>
          <button
            type="button"
            data-testid="compare-open"
            onClick={() => setCompareOpen(true)}
            disabled={pair === null}
            title={pair ? "Die zwei ausgewählten Bilder vergleichen (C)" : "Genau zwei Bilder auswählen"}
            className="text-amber-200 hover:underline disabled:opacity-40 disabled:no-underline"
          >
            Vergleichen
          </button>
          {selected.size > 0 && (
            <div
              role="group"
              aria-label={`Auswahl (${selected.size}) bewerten`}
              data-testid="batch-meta"
              className="flex flex-wrap items-center gap-x-3 gap-y-1 border-l border-stone-700 pl-4"
            >
              <span className="text-xs text-stone-400">Auswahl:</span>
              <StarRating
                value={null}
                testId="batch"
                showClear
                onChange={(p) => void changeMeta(selectedIds, p)}
              />
              <FlagButtons
                value={null}
                testId="batch"
                showNone
                onChange={(p) => void changeMeta(selectedIds, p)}
              />
              <ColorLabelPicker
                value={undefined}
                testId="batch"
                menuBelow
                triggerLabel="Farblabel für Auswahl"
                onChange={(p) => void changeMeta(selectedIds, p)}
              />
              <button
                type="button"
                data-testid="batch-clear-selection"
                onClick={() => setSelected(new Set())}
                className="text-xs text-stone-400 hover:text-stone-200"
              >
                Auswahl aufheben
              </button>
            </div>
          )}
          <span role="status" className="text-stone-400">
            {toast && <span data-testid="batch-toast">{toast}</span>}
          </span>
        </div>
      )}

      {!loaded && (
        <p data-testid="library-loading" role="status" className="mt-6 py-3 text-stone-400 italic">
          Lädt …
        </p>
      )}
      {loaded && images.length === 0 && !error && (
        filtered ? (
          <div data-testid="library-filter-empty" className="mt-6 py-6 text-stone-400">
            <p>Keine Bilder passen zu diesem Filter.</p>
            <button
              type="button"
              data-testid="library-filter-empty-reset"
              onClick={() => setFilter({ ...DEFAULT_FILTER, sort: filter.sort })}
              className="mt-2 text-amber-200 hover:underline"
            >
              Filter zurücksetzen
            </button>
          </div>
        ) : (
          <p className="mt-6 py-3 text-stone-400 italic">Noch keine Bilder hochgeladen.</p>
        )
      )}

      {view === "grid" ? (
        images.length > 0 && (
          <LibraryGrid
            images={images}
            selected={selected}
            confirmDeleteId={confirmDeleteId}
            onToggleSelect={toggleSelected}
            onMetaChange={(id, p) => void changeMeta([id], p)}
            onOpen={openInEditor}
            onLoupe={(id) => openLoupe(id, false)}
            onTileKey={onImageKey}
            onAskDelete={askDelete}
            onConfirmDelete={(id) => void onDelete(id)}
            onCancelDelete={cancelDelete}
          />
        )
      ) : (
        images.length > 0 && (
          <LibraryList
            images={images}
            selected={selected}
            confirmDeleteId={confirmDeleteId}
            onToggleSelect={toggleSelected}
            onMetaChange={(id, p) => void changeMeta([id], p)}
            onOpen={openInEditor}
            onLoupe={(id) => openLoupe(id, false)}
            onRowKey={onImageKey}
            onAskDelete={askDelete}
            onConfirmDelete={(id) => void onDelete(id)}
            onCancelDelete={cancelDelete}
          />
        )
      )}

      {loupeId !== null && (
        <Loupe
          images={images}
          startId={loupeId}
          onClose={closeLoupe}
          onMetaChange={(id, p) => void changeMeta([id], p)}
          onOpenEditor={openInEditor}
          announce={announce}
          loadOriginalUrl={loadOriginalUrl}
          liveRegion={liveRegion}
        />
      )}
      {compareOpen && pair && (
        <CompareView
          images={pair}
          onClose={() => setCompareOpen(false)}
          onMetaChange={(id, p) => void changeMeta([id], p)}
          onOpenEditor={openInEditor}
          liveRegion={liveRegion}
        />
      )}
      <ShortcutCheatsheet open={helpOpen} onClose={() => setHelpOpen(false)} context="library" />
      {batchOpen && (
        <BatchApplyModal
          imageIds={selectedIds}
          onClose={() => setBatchOpen(false)}
          onApplied={(applied, total, appliedIds, remainingIds) => {
            setToast(`${applied} von ${total} angewendet`);
            // Teilerfolg: der Rest bleibt ausgewaehlt, der offene Dialog
            // versucht beim naechsten „Anwenden" genau ihn erneut.
            setSelected(new Set(remainingIds));
            // Vorschauen zeigen noch den alten Look (nur der Editor rendert
            // sie neu) -> markieren und Liste neu laden.
            const ids = new Set(appliedIds);
            markThumbsStale(images.filter((i) => ids.has(i.id)));
            void refresh();
          }}
        />
      )}
    </section>
  );
}
