import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vitest";
import { screen, waitFor, act } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

import PresetDialog from "../src/editor/PresetDialog";
import * as useApiModule from "../src/api/use-api";
import {
  ApiError,
  type ApiClient,
  type Preset,
  type PresetWritePayload,
} from "../src/api/client";
import { defaultAdjustments } from "../src/editor/adjustments";
import { useEditorStore } from "../src/editor/store";
import { defaultLensCorrection } from "../src/editor/lens";
import { defaultCropRect } from "../src/editor/transform";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

interface FakeApi extends ApiClient {
  listPresets: Mock;
  createPreset: Mock;
  updatePreset: Mock;
  deletePreset: Mock;
  listImages: Mock;
  getImageUrl: Mock;
}

function makeFakeApi(presets: Preset[] = []): FakeApi {
  return {
    me: vi.fn(),
    deleteMe: vi.fn(),
    exportMe: vi.fn(),
    listPresets: vi.fn().mockResolvedValue(presets),
    createPreset: vi.fn(),
    updatePreset: vi.fn(),
    deletePreset: vi.fn().mockResolvedValue(undefined),
    listImages: vi.fn().mockResolvedValue([]),
    initUpload: vi.fn(),
    confirmUpload: vi.fn(),
    getImageUrl: vi.fn(),
    deleteImage: vi.fn(),
    getImageEdit: vi.fn(),
    putImageEdit: vi.fn(),
    putImageThumbnail: vi.fn(),
    updateImage: vi.fn(),
    updateImages: vi.fn(),
    listMarketplacePresets: vi.fn(),
    getMarketplacePreset: vi.fn(),
    applyMarketplacePreset: vi.fn(),
    forkMarketplacePreset: vi.fn(),
    reportMarketplacePreset: vi.fn(),
    getProfile: vi.fn(),
    updateProfile: vi.fn(),
    listPublishedPresets: vi.fn(),
    submitFeedback: vi.fn(),
    adminListUsers: vi.fn(),
    adminPatchUser: vi.fn(),
    adminStats: vi.fn(),
    adminListFeedback: vi.fn(),
    adminPatchFeedback: vi.fn(),
    adminListReportedPresets: vi.fn(),
    adminClearPresetReports: vi.fn(),
    applyPresetBatch: vi.fn(),
  };
}

const ZERO_ADJ = defaultAdjustments();
const ZERO_LOCAL_ADJ = {
  exposure: 0, contrast: 0, saturation: 0, temperature: 0,
};

function makePreset(overrides: Partial<Preset> = {}): Preset {
  return {
    id: "p-1",
    name: "Mein Look",
    adjustments: ZERO_ADJ,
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
    ...overrides,
  };
}

interface RenderOptions {
  presets?: Preset[];
  loadedPresetId?: string | null;
}

function renderDialog(api: FakeApi, opts: RenderOptions = {}) {
  vi.spyOn(useApiModule, "useApi").mockReturnValue(api);
  const onClose = vi.fn();
  const onLoadedPresetIdChange = vi.fn();
  const utils = renderWithAuth(
    <PresetDialog
      open
      onClose={onClose}
      loadedPresetId={opts.loadedPresetId ?? null}
      onLoadedPresetIdChange={onLoadedPresetIdChange}
    />,
    {
      auth: makeFakeAuth({ isAuthenticated: true, user: makeFakeUser() }),
    },
  );
  return { ...utils, onClose, onLoadedPresetIdChange };
}

describe("PresetDialog", () => {
  beforeEach(() => {
    useEditorStore.setState({
      adjustments: defaultAdjustments(),
      bypass: false,
      cropRect: defaultCropRect(),
      straightenAngle: 0,
      lensCorrection: defaultLensCorrection(),
      lensProfileId: null,
      manualLensOverride: false,
      masks: [],
      selectedMaskId: null,
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("ladet die Liste beim Oeffnen und zeigt Eintraege", async () => {
    const api = makeFakeApi([
      makePreset({ id: "a", name: "Neutral" }),
      makePreset({ id: "b", name: "Punchy" }),
    ]);
    renderDialog(api);
    await waitFor(() => {
      expect(api.listPresets).toHaveBeenCalled();
    });
    expect(screen.getByTestId("preset-item-a")).toBeInTheDocument();
    expect(screen.getByTestId("preset-item-b")).toBeInTheDocument();
    expect(screen.getByText("Neutral")).toBeInTheDocument();
    expect(screen.getByText("Punchy")).toBeInTheDocument();
  });

  it("zeigt Empty-State wenn keine Presets existieren", async () => {
    renderDialog(makeFakeApi([]));
    await waitFor(() => {
      expect(screen.getByText("Keine Presets gespeichert.")).toBeInTheDocument();
    });
  });

  it("Anwenden merged die Default-Gruppen in den Store und schliesst den Dialog", async () => {
    const linearWire = {
      type: "linear" as const,
      mask: { p1: { u: 0, v: 0 }, p2: { u: 1, v: 1 }, feather: 0.4 },
      localAdj: { ...ZERO_LOCAL_ADJ, exposure: 1.5 },
    };
    const api = makeFakeApi([
      makePreset({
        id: "a",
        name: "Mit Maske",
        adjustments: { ...ZERO_ADJ, contrast: 0.4 },
        masks: [linearWire],
      }),
    ]);
    const { onClose, onLoadedPresetIdChange } = renderDialog(api);
    await waitFor(() => screen.getByTestId("preset-item-a"));
    // Neuer Flow: Anwenden oeffnet das Schritt-Panel, Bestaetigen merged.
    await userEvent.click(screen.getByTestId("preset-apply-a"));
    await userEvent.click(screen.getByTestId("apply-confirm"));

    const s = useEditorStore.getState();
    expect(s.adjustments.contrast).toBe(0.4);
    expect(s.masks).toHaveLength(1);
    expect(s.masks[0]!.type).toBe("linear");
    if (s.masks[0]!.type === "linear") {
      expect(s.masks[0]!.localAdj.exposure).toBe(1.5);
    }
    expect(onLoadedPresetIdChange).toHaveBeenCalledWith("a");
    expect(onClose).toHaveBeenCalled();
  });

  it("Speichern ruft createPreset mit aktuellem Store-State", async () => {
    const api = makeFakeApi([]);
    api.createPreset = vi.fn().mockResolvedValue(
      makePreset({ id: "new", name: "Mein Look" }),
    );
    const { onLoadedPresetIdChange } = renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());

    // State praeparieren
    act(() => {
      useEditorStore.getState().setAdjustment("exposure", 0.5);
      useEditorStore.getState().addLinearMask();
    });

    await userEvent.type(screen.getByTestId("preset-save-name"), "Mein Look");
    await userEvent.click(screen.getByTestId("preset-save-confirm"));

    await waitFor(() => expect(api.createPreset).toHaveBeenCalledTimes(1));
    const calls = api.createPreset.mock.calls as Array<[PresetWritePayload]>;
    const payload = calls[0]![0];
    expect(payload.name).toBe("Mein Look");
    expect(payload.adjustments.exposure).toBe(0.5);
    // H1: neue Presets tragen die Prozessversion explizit.
    expect(payload.adjustments.processVersion).toBe(
      useEditorStore.getState().adjustments.processVersion,
    );
    expect([1, 2]).toContain(payload.adjustments.processVersion);
    expect(payload.masks).toHaveLength(1);
    expect(payload.masks?.[0]?.type).toBe("linear");
    expect(onLoadedPresetIdChange).toHaveBeenCalledWith("new");
  });

  it("Speichern: 409 zeigt Fehlermeldung 'bereits vergeben'", async () => {
    const api = makeFakeApi([]);
    api.createPreset = vi
      .fn()
      .mockRejectedValue(new ApiError(409, "duplicate"));
    renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());

    await userEvent.type(screen.getByTestId("preset-save-name"), "Punchy");
    await userEvent.click(screen.getByTestId("preset-save-confirm"));

    await waitFor(() => {
      expect(screen.getByTestId("preset-error").textContent).toContain(
        "bereits",
      );
    });
  });

  it("Speichern-Button ist disabled bei leerem Namen", async () => {
    renderDialog(makeFakeApi([]));
    await waitFor(() => {
      expect(screen.getByTestId("preset-save-confirm")).toBeDisabled();
    });
  });

  it("Loeschen ruft deletePreset und refresht Liste", async () => {
    const api = makeFakeApi([makePreset({ id: "x", name: "ToDelete" })]);
    renderDialog(api);
    await waitFor(() => screen.getByTestId("preset-item-x"));

    await userEvent.click(screen.getByTestId("preset-delete-x"));
    // Zweistufig: erst nach Bestaetigung wird geloescht.
    expect(api.deletePreset).not.toHaveBeenCalled();
    await userEvent.click(screen.getByTestId("preset-delete-confirm-x"));

    expect(api.deletePreset).toHaveBeenCalledWith("x");
    await waitFor(() => expect(api.listPresets).toHaveBeenCalledTimes(2));
  });

  it("Loeschen: Frage als Text, Verb als Button, Fokus danach auf der Ueberschrift", async () => {
    const api = makeFakeApi([makePreset({ id: "x", name: "ToDelete" })]);
    renderDialog(api);
    await waitFor(() => screen.getByTestId("preset-item-x"));
    await userEvent.click(screen.getByTestId("preset-delete-x"));
    expect(screen.getByText("Endgültig löschen?")).toBeInTheDocument();
    const confirm = screen.getByTestId("preset-delete-confirm-x");
    expect(confirm).toHaveTextContent(/^Löschen$/);
    await userEvent.click(confirm);
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByTestId("preset-dialog-title")),
    );
  });

  it("Loeschen eines oeffentlichen Presets warnt zusaetzlich", async () => {
    const api = makeFakeApi([makePreset({ id: "pub", visibility: "public" })]);
    renderDialog(api);
    await waitFor(() => screen.getByTestId("preset-item-pub"));
    await userEvent.click(screen.getByTestId("preset-delete-pub"));
    expect(screen.getByTestId("preset-delete-public-warning-pub")).toBeInTheDocument();
    expect(screen.getByTestId("preset-delete-confirm-pub")).toHaveFocus();
    await userEvent.click(screen.getByTestId("preset-delete-cancel-pub"));
    expect(api.deletePreset).not.toHaveBeenCalled();
    expect(screen.getByTestId("preset-delete-pub")).toBeInTheDocument();
  });

  it("Escape im Anwenden-Panel schliesst nur das Panel", async () => {
    const api = makeFakeApi([makePreset({ id: "a", name: "Neutral" })]);
    const { onClose } = renderDialog(api);
    await waitFor(() => screen.getByTestId("preset-item-a"));
    await userEvent.click(screen.getByTestId("preset-apply-a"));
    const panel = screen.getByTestId("apply-step-panel");
    expect(panel.querySelector('[role="dialog"]')).toHaveAttribute(
      "aria-labelledby",
      "apply-step-title",
    );
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByTestId("apply-step-panel")).not.toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("Loeschen des aktiven Presets cleart loadedPresetId", async () => {
    const api = makeFakeApi([makePreset({ id: "active" })]);
    const { onLoadedPresetIdChange } = renderDialog(api, {
      loadedPresetId: "active",
    });
    await waitFor(() => screen.getByTestId("preset-item-active"));

    await userEvent.click(screen.getByTestId("preset-delete-active"));
    await userEvent.click(screen.getByTestId("preset-delete-confirm-active"));

    expect(onLoadedPresetIdChange).toHaveBeenCalledWith(null);
  });

  it("Aktualisieren-Button erscheint nur wenn ein Preset geladen ist und ruft updatePreset", async () => {
    const api = makeFakeApi([
      makePreset({ id: "a", name: "Active Look" }),
      makePreset({ id: "b", name: "Other" }),
    ]);
    api.updatePreset = vi.fn().mockResolvedValue(makePreset({ id: "a" }));
    renderDialog(api, { loadedPresetId: "a" });
    await waitFor(() => screen.getByTestId("preset-item-a"));

    await userEvent.click(screen.getByTestId("preset-update"));

    expect(api.updatePreset).toHaveBeenCalledWith(
      "a",
      expect.objectContaining({ name: "Active Look" }),
    );
  });

  it("Ueberschreiben eines veroeffentlichten Presets behaelt visibility/genre/description/previewImageId", async () => {
    const api = makeFakeApi([
      makePreset({
        id: "a",
        name: "Public Look",
        visibility: "public",
        genre: "portrait",
        description: "Hauttoene weicher und waermer.",
        previewImageId: "img-7",
        publishedAt: "2026-04-28T00:00:00Z",
      }),
    ]);
    api.updatePreset = vi.fn().mockResolvedValue(makePreset({ id: "a" }));
    renderDialog(api, { loadedPresetId: "a" });
    await waitFor(() => screen.getByTestId("preset-item-a"));
    await userEvent.click(screen.getByTestId("preset-update"));
    expect(api.updatePreset).toHaveBeenCalledWith(
      "a",
      expect.objectContaining({
        name: "Public Look",
        visibility: "public",
        genre: "portrait",
        description: "Hauttoene weicher und waermer.",
        previewImageId: "img-7",
      }),
    );
  });

  it("Ueberschreiben eines privaten Presets behaelt Genre und Beschreibung", async () => {
    const api = makeFakeApi([
      makePreset({ id: "a", name: "Privat", genre: "landscape", description: "Notiz" }),
    ]);
    api.updatePreset = vi.fn().mockResolvedValue(makePreset({ id: "a" }));
    renderDialog(api, { loadedPresetId: "a" });
    await waitFor(() => screen.getByTestId("preset-item-a"));
    await userEvent.click(screen.getByTestId("preset-update"));
    expect(api.updatePreset).toHaveBeenCalledWith(
      "a",
      expect.objectContaining({
        visibility: "private",
        genre: "landscape",
        description: "Notiz",
        previewImageId: null,
      }),
    );
  });

  it("Ueberschreiben eines oeffentlichen Presets ohne Vorschaubild schickt nichts und bietet privat an", async () => {
    const api = makeFakeApi([
      makePreset({
        id: "a",
        name: "Public Look",
        visibility: "public",
        genre: "portrait",
        description: "Hauttoene weicher und waermer.",
        previewImageId: null,
        publishedAt: "2026-04-28T00:00:00Z",
      }),
    ]);
    api.updatePreset = vi.fn().mockResolvedValue(makePreset({ id: "a" }));
    renderDialog(api, { loadedPresetId: "a" });
    await waitFor(() => screen.getByTestId("preset-item-a"));
    await userEvent.click(screen.getByTestId("preset-update"));

    expect(api.updatePreset).not.toHaveBeenCalled();
    expect(screen.getByTestId("preset-error")).toHaveTextContent(/Vorschaubild fehlt/);
    await userEvent.click(screen.getByTestId("preset-update-private"));
    expect(api.updatePreset).toHaveBeenCalledWith(
      "a",
      expect.objectContaining({
        name: "Public Look",
        visibility: "private",
        genre: "portrait",
        description: "Hauttoene weicher und waermer.",
        previewImageId: null,
      }),
    );
    await waitFor(() =>
      expect(screen.queryByTestId("preset-update-private")).not.toBeInTheDocument(),
    );
  });

  it.each([
    [403, "Eines deiner Presets wurde wegen Meldungen zurückgezogen"],
    [400, "Vorschaubild für öffentliche Presets muss ein JPEG sein."],
    [422, "Public Preset benoetigt: previewImageId"],
  ])(
    "Ueberschreiben eines oeffentlichen Presets mit %i zeigt Hinweis und bietet privat an",
    async (status, detail) => {
      const api = makeFakeApi([
        makePreset({
          id: "a",
          name: "Public Look",
          visibility: "public",
          genre: "portrait",
          description: "Hauttoene weicher und waermer.",
          previewImageId: "img-7",
        }),
      ]);
      api.updatePreset = vi
        .fn()
        .mockRejectedValueOnce(new ApiError(status, detail))
        .mockResolvedValueOnce(makePreset({ id: "a" }));
      renderDialog(api, { loadedPresetId: "a" });
      await waitFor(() => screen.getByTestId("preset-item-a"));
      await userEvent.click(screen.getByTestId("preset-update"));

      const err = await screen.findByTestId("preset-error");
      expect(err).toHaveTextContent(detail);
      expect(err).toHaveTextContent(/zurückziehen/);
      await userEvent.click(screen.getByTestId("preset-update-private"));
      expect(api.updatePreset).toHaveBeenLastCalledWith(
        "a",
        expect.objectContaining({ visibility: "private", previewImageId: "img-7" }),
      );
    },
  );

  it("Fehler beim Ueberschreiben eines privaten Presets bietet keinen Privat-Rueckfall an", async () => {
    const api = makeFakeApi([makePreset({ id: "a", name: "Privat" })]);
    api.updatePreset = vi.fn().mockRejectedValue(new ApiError(400, "kaputt"));
    renderDialog(api, { loadedPresetId: "a" });
    await waitFor(() => screen.getByTestId("preset-item-a"));
    await userEvent.click(screen.getByTestId("preset-update"));
    await screen.findByTestId("preset-error");
    expect(screen.queryByTestId("preset-update-private")).not.toBeInTheDocument();
  });

  it("Aktualisieren-Button fehlt ohne loadedPresetId", async () => {
    renderDialog(makeFakeApi([makePreset({ id: "a" })]));
    await waitFor(() => screen.getByTestId("preset-item-a"));
    expect(screen.queryByTestId("preset-update")).not.toBeInTheDocument();
  });

  it("Schliessen ueber Backdrop-Klick", async () => {
    const { onClose } = renderDialog(makeFakeApi([]));
    await waitFor(() => expect(screen.getByTestId("preset-dialog")).toBeInTheDocument());
    // Backdrop = das Wurzelelement; Klick darauf schliesst
    await userEvent.click(screen.getByTestId("preset-dialog"));
    expect(onClose).toHaveBeenCalled();
  });

  it("Schliessen ueber ✕-Button", async () => {
    const { onClose } = renderDialog(makeFakeApi([]));
    await waitFor(() => expect(screen.getByTestId("preset-close")).toBeInTheDocument());
    await userEvent.click(screen.getByTestId("preset-close"));
    expect(onClose).toHaveBeenCalled();
  });

  it("zeigt Mask-Anzahl in der Liste", async () => {
    const api = makeFakeApi([
      makePreset({
        id: "x",
        name: "Mit Masken",
        masks: [
          { type: "linear", mask: { p1: { u: 0, v: 0 }, p2: { u: 1, v: 1 }, feather: 0.4 }, localAdj: ZERO_LOCAL_ADJ },
          { type: "radial", mask: { center: { u: 0.5, v: 0.5 }, rx: 0.25, ry: 0.25, feather: 0.4 }, localAdj: ZERO_LOCAL_ADJ },
        ],
      }),
    ]);
    renderDialog(api);
    await waitFor(() => screen.getByTestId("preset-item-x"));
    expect(screen.getByText("2 Masken")).toBeInTheDocument();
  });

  it("zeigt Singular bei genau 1 Maske", async () => {
    const api = makeFakeApi([
      makePreset({
        id: "y",
        masks: [
          { type: "linear", mask: { p1: { u: 0, v: 0 }, p2: { u: 1, v: 1 }, feather: 0.4 }, localAdj: ZERO_LOCAL_ADJ },
        ],
      }),
    ]);
    renderDialog(api);
    await waitFor(() => screen.getByTestId("preset-item-y"));
    expect(screen.getByText("1 Maske")).toBeInTheDocument();
  });

  // ---------- Apply-Panel Cancel + Import (neue Tests) ----------

  it("Apply-Panel oeffnen und Abbrechen wendet nicht an und schliesst nicht", async () => {
    const api = makeFakeApi([makePreset({ id: "a", name: "Neutral" })]);
    const { onClose } = renderDialog(api);
    await waitFor(() => screen.getByTestId("preset-item-a"));

    // Store-Zustand vor dem Apply merken
    const before = useEditorStore.getState().adjustments.contrast;

    await userEvent.click(screen.getByTestId("preset-apply-a"));
    expect(screen.getByTestId("apply-step-panel")).toBeInTheDocument();

    await userEvent.click(screen.getByTestId("apply-cancel"));

    expect(screen.queryByTestId("apply-step-panel")).not.toBeInTheDocument();
    expect(useEditorStore.getState().adjustments.contrast).toBe(before);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("YAML-Import Happy-Path: createPreset wird mit richtigem Namen aufgerufen", async () => {
    const api = makeFakeApi([]);
    api.createPreset = vi.fn().mockResolvedValue(
      makePreset({ id: "imported-1", name: "Importiert" }),
    );
    const { onLoadedPresetIdChange } = renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());

    const yaml = [
      "lumenProfile: 1",
      "name: Importiert",
      "adjustments: {}",
      "masks: []",
    ].join("\n");
    const file = new File([yaml], "p.yaml", { type: "application/yaml" });
    await userEvent.upload(screen.getByTestId("preset-import-input"), file);

    await waitFor(() => {
      expect(api.createPreset).toHaveBeenCalledWith(
        expect.objectContaining({ name: "Importiert" }),
      );
    });
    expect(onLoadedPresetIdChange).toHaveBeenCalledWith("imported-1");
  });

  it("YAML-Import 409: Fehlermeldung 'existiert bereits'", async () => {
    const api = makeFakeApi([]);
    api.createPreset = vi.fn().mockRejectedValue(new ApiError(409, "duplicate"));
    renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());

    const yaml = [
      "lumenProfile: 1",
      "name: Importiert",
      "adjustments: {}",
      "masks: []",
    ].join("\n");
    const file = new File([yaml], "p.yaml", { type: "application/yaml" });
    await userEvent.upload(screen.getByTestId("preset-import-input"), file);

    await waitFor(() => {
      expect(screen.getByTestId("preset-error").textContent).toContain(
        "existiert bereits",
      );
    });
  });

  // ---------- Publish-Flow (F1) ----------

  it("Publish-Toggle aus = listImages wird NICHT aufgerufen", async () => {
    const api = makeFakeApi([]);
    renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());
    expect(api.listImages).not.toHaveBeenCalled();
  });

  it("Publish-Toggle an = listImages wird aufgerufen", async () => {
    const api = makeFakeApi([]);
    api.listImages = vi.fn().mockResolvedValue([]);
    renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());
    await userEvent.click(screen.getByTestId("preset-publish-toggle"));
    await waitFor(() => expect(api.listImages).toHaveBeenCalledWith("ready"));
  });

  it("Publish ohne Genre/Description/Preview zeigt Validierungsfehler", async () => {
    const api = makeFakeApi([]);
    api.listImages = vi.fn().mockResolvedValue([]);
    api.createPreset = vi.fn();
    renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());
    await userEvent.click(screen.getByTestId("preset-publish-toggle"));
    await userEvent.type(screen.getByTestId("preset-save-name"), "Pub");
    await userEvent.click(screen.getByTestId("preset-save-confirm"));
    await waitFor(() =>
      expect(screen.getByTestId("preset-error").textContent).toContain("Genre"),
    );
    expect(api.createPreset).not.toHaveBeenCalled();
  });

  it("Vorschaubild-Auswahl zeigt nur JPEGs und nutzt thumbUrl", async () => {
    const api = makeFakeApi([]);
    api.listImages = vi.fn().mockResolvedValue([
      {
        id: "img-jpg",
        originalFilename: "cover.jpg",
        contentType: "image/jpeg",
        sizeBytes: 100,
        uploadState: "ready" as const,
        createdAt: "x",
        confirmedAt: "x",
        thumbUrl: "http://s3/thumb-jpg.jpg",
      },
      {
        id: "img-nef",
        originalFilename: "raw.nef",
        contentType: "image/x-nikon-nef",
        sizeBytes: 100,
        uploadState: "ready" as const,
        createdAt: "x",
        confirmedAt: "x",
        thumbUrl: "http://s3/thumb-nef.jpg",
      },
    ]);
    renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());
    await userEvent.click(screen.getByTestId("preset-publish-toggle"));
    const btn = await screen.findByTestId("preset-publish-preview-img-jpg");
    expect(btn.querySelector("img")?.getAttribute("src")).toBe("http://s3/thumb-jpg.jpg");
    expect(screen.queryByTestId("preset-publish-preview-img-nef")).not.toBeInTheDocument();
    expect(api.getImageUrl).not.toHaveBeenCalled();
  });

  it("Vorschaubild-Auswahl ohne JPEG zeigt Hinweis", async () => {
    const api = makeFakeApi([]);
    api.listImages = vi.fn().mockResolvedValue([
      {
        id: "img-nef",
        originalFilename: "raw.nef",
        contentType: "image/x-nikon-nef",
        sizeBytes: 100,
        uploadState: "ready" as const,
        createdAt: "x",
        confirmedAt: "x",
      },
    ]);
    renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());
    await userEvent.click(screen.getByTestId("preset-publish-toggle"));
    expect(await screen.findByTestId("preset-publish-no-jpeg")).toBeInTheDocument();
    expect(screen.queryByTestId("preset-publish-preview-img-nef")).not.toBeInTheDocument();
  });

  it("Publish mit allen Pflichtfeldern sendet visibility=public + Felder", async () => {
    const api = makeFakeApi([]);
    api.listImages = vi.fn().mockResolvedValue([
      {
        id: "img-1",
        originalFilename: "cover.jpg",
        contentType: "image/jpeg",
        sizeBytes: 100,
        uploadState: "ready" as const,
        createdAt: "x",
        confirmedAt: "x",
      },
    ]);
    api.createPreset = vi.fn().mockResolvedValue(
      makePreset({ id: "new", name: "Public Look" }),
    );
    renderDialog(api);
    await waitFor(() => expect(api.listPresets).toHaveBeenCalled());

    await userEvent.click(screen.getByTestId("preset-publish-toggle"));
    await waitFor(() => expect(api.listImages).toHaveBeenCalled());

    await userEvent.selectOptions(
      screen.getByTestId("preset-publish-genre"),
      "portrait",
    );
    await userEvent.type(
      screen.getByTestId("preset-publish-description"),
      "Hauttoene wirken weicher und etwas waermer.",
    );
    // Preview-Picker ist ein Thumbnail-Grid mit Buttons pro Bild.
    await waitFor(() =>
      expect(
        screen.getByTestId("preset-publish-preview-img-1"),
      ).toBeInTheDocument(),
    );
    await userEvent.click(screen.getByTestId("preset-publish-preview-img-1"));
    await userEvent.type(screen.getByTestId("preset-save-name"), "Public Look");
    await userEvent.click(screen.getByTestId("preset-save-confirm"));

    await waitFor(() => expect(api.createPreset).toHaveBeenCalledTimes(1));
    const calls = api.createPreset.mock.calls as Array<[PresetWritePayload]>;
    const payload = calls[0]![0];
    expect(payload.visibility).toBe("public");
    expect(payload.genre).toBe("portrait");
    expect(payload.description).toContain("Hauttoene");
    expect(payload.previewImageId).toBe("img-1");
  });
});
