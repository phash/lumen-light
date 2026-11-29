/**
 * Review 2026-11 (Bereich Bibliothek): ueberlappende Meta-Aenderungen,
 * veraltete Vorschauen nach Batch-Apply, Mehrfach-Upload, Batch-Grenzen,
 * frische Vorschau nach Rueckkehr aus dem Editor.
 */
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Image, Preset } from "../src/api/client";
import * as uploadModule from "../src/api/upload";
import { defaultAdjustments } from "../src/editor/adjustments";
import { setSingleKeyShortcutsEnabled } from "../src/editor/shortcutPrefs";
import * as thumbnailModule from "../src/editor/thumbnail";
import { IMAGE_META_BATCH_MAX, chunked } from "../src/library/meta";
import { createMetaSync } from "../src/library/metaSync";
import { resetStaleThumbs } from "../src/library/staleThumbs";
import { emitThumbnailUpdated } from "../src/library/thumbnailEvents";
import { setLibraryView } from "../src/library/viewPrefs";
import { IMG_A, makeFakeLibraryApi, renderLibraryAt } from "./library-fakes";

interface Deferred<T> {
  readonly promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  const d: Deferred<T> = {
    promise: undefined as unknown as Promise<T>,
    resolve: () => undefined,
    reject: () => undefined,
  };
  (d as { promise: Promise<T> }).promise = new Promise<T>((resolve, reject) => {
    d.resolve = resolve;
    d.reject = reject;
  });
  return d;
}

/** Promise aufloesen und die Folge-Updates in act() abwarten. */
async function settle(fn: () => void) {
  await act(async () => {
    fn();
    await Promise.resolve();
  });
}

const IMG_C: Image ={ ...IMG_A, id: "i-c", originalFilename: "c.jpg", thumbUrl: "https://s3.test/c-400.jpg" };

function pressed(testId: string): string | null {
  return screen.getByTestId(testId).getAttribute("aria-pressed");
}

async function pressOnTile(id: string, key: string) {
  const tile = await screen.findByTestId(`image-tile-${id}`);
  act(() => tile.focus());
  await userEvent.keyboard(key);
}

beforeEach(() => {
  setLibraryView("grid");
  setSingleKeyShortcutsEnabled(true);
  resetStaleThumbs();
});

afterEach(() => vi.restoreAllMocks());

describe("Bibliothek: ueberlappende Meta-Aenderungen", () => {
  it("ueberlappende Aenderungen behalten den Server-Stand", async () => {
    const api = makeFakeLibraryApi([IMG_A]);
    const a = deferred<Image>();
    const b = deferred<Image>();
    api.updateImage.mockReturnValueOnce(a.promise).mockReturnValueOnce(b.promise);
    renderLibraryAt(api);
    await pressOnTile("i-a", "3");
    await userEvent.keyboard("p");
    // Pro Bild nacheinander: B geht erst raus, wenn A beantwortet ist.
    expect(api.updateImage).toHaveBeenCalledTimes(1);
    await settle(() => a.resolve({ ...IMG_A, rating: 3, flag: "none" }));
    await waitFor(() => expect(api.updateImage).toHaveBeenCalledTimes(2));
    expect(api.updateImage).toHaveBeenLastCalledWith("i-a", { flag: "pick" });
    // A's Antwort (flag none) darf das optimistische Pick nicht ueberschreiben.
    expect(pressed("tile-i-a-pick")).toBe("true");
    expect(pressed("tile-i-a-star-3")).toBe("true");
    await settle(() => b.resolve({ ...IMG_A, rating: 3, flag: "pick" }));
    expect(pressed("tile-i-a-star-3")).toBe("true");
    expect(pressed("tile-i-a-pick")).toBe("true");
  });

  it("Fehler einer spaeteren Aenderung setzt eine parallele andere nicht zurueck", async () => {
    const api = makeFakeLibraryApi([IMG_A]);
    const d1 = deferred<Image>();
    api.updateImage
      .mockReturnValueOnce(d1.promise)
      .mockRejectedValueOnce(new Error("429"));
    renderLibraryAt(api);
    await pressOnTile("i-a", "p");
    await userEvent.keyboard("5");
    await settle(() => d1.resolve({ ...IMG_A, flag: "pick", rating: 0 }));
    await waitFor(() =>
      expect(screen.getByTestId("library-error")).toHaveTextContent("Änderung nicht gespeichert"),
    );
    expect(pressed("tile-i-a-pick")).toBe("true");
    expect(pressed("tile-i-a-star-5")).toBe("false");
  });

  it("gleiches Feld zweimal: die juengere Eingabe gewinnt auch in der Anzeige", async () => {
    const api = makeFakeLibraryApi([IMG_A]);
    const a = deferred<Image>();
    const b = deferred<Image>();
    api.updateImage.mockReturnValueOnce(a.promise).mockReturnValueOnce(b.promise);
    renderLibraryAt(api);
    await pressOnTile("i-a", "3");
    await userEvent.keyboard("5");
    await settle(() => a.resolve({ ...IMG_A, rating: 3 }));
    expect(pressed("tile-i-a-star-5")).toBe("true");
    await waitFor(() => expect(api.updateImage).toHaveBeenCalledTimes(2));
    await settle(() => b.resolve({ ...IMG_A, rating: 5 }));
    expect(pressed("tile-i-a-star-5")).toBe("true");
  });

  it("eine vor dem PATCH gestartete Liste ueberschreibt den neuen Stand nicht", async () => {
    const api = makeFakeLibraryApi([IMG_A]);
    renderLibraryAt(api);
    await screen.findByTestId("image-tile-i-a");
    const list = deferred<Image[]>();
    api.listImages.mockReturnValueOnce(list.promise);
    await userEvent.selectOptions(screen.getByTestId("filter-sort"), "name_asc");
    await pressOnTile("i-a", "3");
    await waitFor(() => expect(api.updateImage).toHaveBeenCalledTimes(1));
    // Liste kommt nach dem PATCH zurueck, aber mit dem alten Stand.
    await settle(() => list.resolve([{ ...IMG_A, rating: 0 }]));
    expect(pressed("tile-i-a-star-3")).toBe("true");
  });

  it("laufende Aenderung bleibt beim Neuladen der Liste sichtbar", async () => {
    const api = makeFakeLibraryApi([IMG_A]);
    const a = deferred<Image>();
    api.updateImage.mockReturnValueOnce(a.promise);
    renderLibraryAt(api);
    await pressOnTile("i-a", "4");
    await userEvent.selectOptions(screen.getByTestId("filter-sort"), "name_asc");
    await waitFor(() => expect(api.listImages).toHaveBeenCalledTimes(2));
    expect(pressed("tile-i-a-star-4")).toBe("true");
    await settle(() => a.resolve({ ...IMG_A, rating: 4 }));
    expect(pressed("tile-i-a-star-4")).toBe("true");
  });

  it("Batch-Aenderungen ueber 500 Bilder werden in Teile geschnitten", () => {
    // 501 Kacheln einzeln anzuklicken ist in jsdom zu langsam -> die
    // Teilung (Library.changeMeta) und die Teil-Verarbeitung getrennt pruefen.
    const ids = Array.from({ length: 501 }, (_, i) => `m-${i}`);
    expect(chunked(ids, IMAGE_META_BATCH_MAX).map((p) => p.length)).toEqual([500, 1]);
    expect(chunked([], IMAGE_META_BATCH_MAX)).toEqual([]);
  });

  it("Fehler eines Teils rollt nur dessen Bilder zurueck", async () => {
    let state: Image[] = [
      { ...IMG_A, id: "x1" },
      { ...IMG_A, id: "x2" },
    ];
    const sync = createMetaSync((fn) => {
      state = fn(state);
    });
    sync.reconcile(state, sync.listToken());
    const onError = vi.fn();
    const ok = (ids: readonly string[]) =>
      Promise.resolve(ids.map((id) => ({ ...IMG_A, id, rating: 2 })));
    await Promise.all([
      sync.change(["x1"], { rating: 2 }, ok, onError),
      sync.change(["x2"], { rating: 2 }, () => Promise.reject(new Error("422")), onError),
    ]);
    expect(state.map((i) => i.rating)).toEqual([2, 0]);
    expect(onError).toHaveBeenCalledTimes(1);
  });
});

function makePreset(): Preset {
  return {
    id: "p-1",
    name: "SW",
    adjustments: defaultAdjustments(),
    masks: [],
    geometry: null,
    visibility: "private",
    genre: null,
    description: null,
    previewImageId: null,
    publishedAt: null,
    applyCount: 0,
    reportCount: 0,
    createdAt: "x",
    updatedAt: "x",
  };
}

describe("Bibliothek: Vorschau nach Batch-Apply", () => {
  it("markiert angewendete Bilder als veraltet und laedt die Liste neu", async () => {
    const api = makeFakeLibraryApi([IMG_A, IMG_C]);
    api.listPresets.mockResolvedValue([makePreset()]);
    api.applyPresetBatch.mockResolvedValue({ applied: 1, total: 1 });
    renderLibraryAt(api);
    await userEvent.click(await screen.findByTestId("image-select-i-a"));
    await userEvent.click(screen.getByTestId("batch-apply-open"));
    await screen.findByRole("option", { name: "SW" });
    await userEvent.selectOptions(screen.getByTestId("batch-preset-select"), "p-1");
    await userEvent.click(screen.getByTestId("batch-apply-confirm"));
    await waitFor(() => expect(api.listImages).toHaveBeenCalledTimes(2));
    expect(await screen.findByTestId("image-stale-i-a")).toHaveTextContent("Vorschau veraltet");
    expect(screen.queryByTestId("image-stale-i-c")).not.toBeInTheDocument();

    // Lupe zeigt den Hinweis ebenso.
    await userEvent.click(screen.getByTestId("image-loupe-i-a"));
    expect(screen.getByTestId("loupe-stale")).toBeInTheDocument();
    await userEvent.click(screen.getByTestId("loupe-close"));

    // Neue Vorschau (anderer Key) -> Hinweis verschwindet.
    api.listImages.mockResolvedValue([
      { ...IMG_A, thumbUrl: "https://s3.test/a-neu-400.jpg?X-Amz-Signature=1" },
      IMG_C,
    ]);
    await userEvent.selectOptions(screen.getByTestId("filter-sort"), "name_asc");
    await waitFor(() => expect(screen.queryByTestId("image-stale-i-a")).not.toBeInTheDocument());
  });

  it("neu signierte URL desselben Vorschaubilds bleibt veraltet", async () => {
    const api = makeFakeLibraryApi([IMG_A]);
    api.listPresets.mockResolvedValue([makePreset()]);
    api.applyPresetBatch.mockResolvedValue({ applied: 1, total: 1 });
    renderLibraryAt(api);
    await userEvent.click(await screen.findByTestId("image-select-i-a"));
    await userEvent.click(screen.getByTestId("batch-apply-open"));
    await screen.findByRole("option", { name: "SW" });
    await userEvent.selectOptions(screen.getByTestId("batch-preset-select"), "p-1");
    await userEvent.click(screen.getByTestId("batch-apply-confirm"));
    await screen.findByTestId("image-stale-i-a");
    api.listImages.mockResolvedValue([{ ...IMG_A, thumbUrl: `${IMG_A.thumbUrl}?X-Amz-Signature=2` }]);
    await userEvent.selectOptions(screen.getByTestId("filter-sort"), "name_asc");
    await waitFor(() => expect(api.listImages).toHaveBeenCalledTimes(3));
    expect(screen.getByTestId("image-stale-i-a")).toBeInTheDocument();
  });
});

describe("Bibliothek: frische Vorschau aus dem Editor", () => {
  it("ein gemeldetes Vorschaubild ersetzt die Kachel ohne Neuladen", async () => {
    const api = makeFakeLibraryApi([IMG_A]);
    renderLibraryAt(api);
    expect(await screen.findByTestId("image-thumb-i-a")).toHaveAttribute("src", IMG_A.thumbUrl);
    act(() =>
      emitThumbnailUpdated({
        ...IMG_A,
        thumbUrl: "https://s3.test/a-neu-400.jpg",
        previewUrl: "https://s3.test/a-neu-1600.jpg",
      }),
    );
    expect(screen.getByTestId("image-thumb-i-a")).toHaveAttribute(
      "src",
      "https://s3.test/a-neu-400.jpg",
    );
  });

  it("Meldung vor dem Eintreffen der Liste geht nicht verloren", async () => {
    const api = makeFakeLibraryApi([IMG_A]);
    const list = deferred<Image[]>();
    api.listImages.mockReturnValueOnce(list.promise);
    renderLibraryAt(api);
    act(() => emitThumbnailUpdated({ ...IMG_A, thumbUrl: "https://s3.test/a-neu-400.jpg" }));
    await settle(() => list.resolve([IMG_A]));
    expect(await screen.findByTestId("image-thumb-i-a")).toHaveAttribute(
      "src",
      "https://s3.test/a-neu-400.jpg",
    );
  });
});

describe("Bibliothek: Upload mehrerer Dateien", () => {
  function file(name: string): File {
    return new File([new Uint8Array([0xff, 0xd8, 0xff])], name, { type: "image/jpeg" });
  }

  it("mehrere abgelegte Dateien werden nacheinander hochgeladen", async () => {
    vi.spyOn(thumbnailModule, "thumbnailFromFile").mockResolvedValue(null);
    const ds = [deferred<Image>(), deferred<Image>(), deferred<Image>()];
    let n = 0;
    const spy = vi.spyOn(uploadModule, "uploadImage").mockImplementation(() => {
      const d = ds[n++];
      if (!d) throw new Error("zu viele Uploads");
      return d.promise;
    });
    const api = makeFakeLibraryApi([IMG_A]);
    renderLibraryAt(api);
    await screen.findByTestId("image-tile-i-a");
    expect(screen.getByTestId("upload-input")).toHaveAttribute("multiple");
    fireEvent.drop(screen.getByTestId("upload-dropzone"), {
      dataTransfer: { files: [file("1.jpg"), file("2.jpg"), file("3.jpg")] },
    });
    await waitFor(() => expect(spy).toHaveBeenCalledTimes(1));
    await settle(() => ds[0]?.resolve({ ...IMG_A, id: "n1" }));
    await waitFor(() => expect(spy).toHaveBeenCalledTimes(2));
    expect(screen.getByTestId("upload-pending")).toBeInTheDocument();
    await settle(() => ds[1]?.reject(new Error("kaputt")));
    await waitFor(() => expect(spy).toHaveBeenCalledTimes(3));
    expect(screen.getByTestId("upload-pending")).toBeInTheDocument();
    await settle(() => ds[2]?.resolve({ ...IMG_A, id: "n3" }));
    await waitFor(() => expect(screen.queryByTestId("upload-pending")).not.toBeInTheDocument());
    expect(screen.getByTestId("library-error")).toHaveTextContent("2.jpg: kaputt");
  });

  it("Upload waehrend eines laufenden Uploads reiht sich ein", async () => {
    vi.spyOn(thumbnailModule, "thumbnailFromFile").mockResolvedValue(null);
    const first = deferred<Image>();
    const spy = vi
      .spyOn(uploadModule, "uploadImage")
      .mockReturnValueOnce(first.promise)
      .mockRejectedValueOnce(new Error("zweiter kaputt"));
    const api = makeFakeLibraryApi([IMG_A]);
    renderLibraryAt(api);
    await screen.findByTestId("image-tile-i-a");
    await userEvent.upload(screen.getByTestId("upload-input"), file("1.jpg"));
    await userEvent.upload(screen.getByTestId("upload-input"), file("2.jpg"));
    expect(spy).toHaveBeenCalledTimes(1);
    await settle(() => first.resolve({ ...IMG_A, id: "n1" }));
    await waitFor(() => expect(spy).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.queryByTestId("upload-pending")).not.toBeInTheDocument());
    // Der Fehler des zweiten bleibt stehen, das Neuladen loescht ihn nicht.
    expect(screen.getByTestId("library-error")).toHaveTextContent("zweiter kaputt");
  });

  it("neues Bild ausserhalb des aktiven Filters wird gemeldet", async () => {
    vi.spyOn(thumbnailModule, "thumbnailFromFile").mockResolvedValue(null);
    vi.spyOn(uploadModule, "uploadImage").mockResolvedValue({ ...IMG_A, id: "n1" });
    const api = makeFakeLibraryApi([{ ...IMG_A, rating: 4 }]);
    renderLibraryAt(api, "/library?minRating=3");
    await screen.findByTestId("image-tile-i-a");
    await userEvent.upload(screen.getByTestId("upload-input"), file("neu.jpg"));
    expect(await screen.findByTestId("upload-hidden-notice")).toHaveTextContent(
      "1 hochgeladenes Bild ist durch den Filter ausgeblendet",
    );
  });
});

describe("Bibliothek: Upload-Warteschlange liest aktuelle Einstellungen", () => {
  function file(name: string): File {
    return new File([new Uint8Array([0xff, 0xd8, 0xff])], name, { type: "image/jpeg" });
  }

  it("Neuladen nach Upload nutzt den waehrend der Warteschlange gewaehlten Filter", async () => {
    vi.spyOn(thumbnailModule, "thumbnailFromFile").mockResolvedValue(null);
    const first = deferred<Image>();
    vi.spyOn(uploadModule, "uploadImage")
      .mockReturnValueOnce(first.promise)
      .mockResolvedValueOnce({ ...IMG_A, id: "n2" });
    const api = makeFakeLibraryApi([IMG_A]);
    renderLibraryAt(api);
    await screen.findByTestId("image-tile-i-a");
    fireEvent.drop(screen.getByTestId("upload-dropzone"), {
      dataTransfer: { files: [file("1.jpg"), file("2.jpg")] },
    });
    await userEvent.selectOptions(screen.getByTestId("filter-sort"), "name_asc");
    await settle(() => first.resolve({ ...IMG_A, id: "n1" }));
    await waitFor(() => expect(screen.queryByTestId("upload-pending")).not.toBeInTheDocument());
    const calls = api.listImages.mock.calls as [string, { sort?: string }][];
    const last = calls[calls.length - 1];
    expect(last?.[1].sort).toBe("name_asc");
  });

  it("EXIF-Schalter waehrend der Warteschlange gilt fuer noch wartende Dateien", async () => {
    vi.spyOn(thumbnailModule, "thumbnailFromFile").mockResolvedValue(null);
    const first = deferred<Image>();
    const spy = vi
      .spyOn(uploadModule, "uploadImage")
      .mockReturnValueOnce(first.promise)
      .mockResolvedValueOnce({ ...IMG_A, id: "n2" });
    const api = makeFakeLibraryApi([IMG_A]);
    renderLibraryAt(api);
    await screen.findByTestId("image-tile-i-a");
    await userEvent.click(screen.getByTestId("upload-strip-exif"));
    fireEvent.drop(screen.getByTestId("upload-dropzone"), {
      dataTransfer: { files: [file("1.jpg"), file("2.jpg")] },
    });
    await waitFor(() => expect(spy).toHaveBeenCalledTimes(1));
    expect(spy.mock.calls[0]?.[2]).toEqual({ stripExif: false });
    await userEvent.click(screen.getByTestId("upload-strip-exif"));
    await settle(() => first.resolve({ ...IMG_A, id: "n1" }));
    await waitFor(() => expect(spy).toHaveBeenCalledTimes(2));
    expect(spy.mock.calls[1]?.[2]).toEqual({ stripExif: true });
  });
});
