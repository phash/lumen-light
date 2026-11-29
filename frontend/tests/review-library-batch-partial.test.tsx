/**
 * Review 2026-11 (Bereich Bibliothek): Teilerfolg beim Batch-Apply. Die
 * Teilgroesse ist hier auf 2 verkleinert (statt 200), damit jsdom nicht
 * 201 Kacheln rendern muss — die Logik ist dieselbe.
 */
import { fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Image, Preset } from "../src/api/client";
import { defaultAdjustments } from "../src/editor/adjustments";
import { resetStaleThumbs } from "../src/library/staleThumbs";
import { setLibraryView } from "../src/library/viewPrefs";
import { IMG_A, makeFakeLibraryApi, renderLibraryAt } from "./library-fakes";

vi.mock("../src/library/meta", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../src/library/meta")>()),
  PRESET_APPLY_BATCH_MAX: 2,
}));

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

beforeEach(() => {
  setLibraryView("grid");
  resetStaleThumbs();
});

afterEach(() => vi.restoreAllMocks());

describe("Bibliothek: Batch-Apply mit Teilerfolg", () => {
  it("Fehler im zweiten Teil: Rest bleibt ausgewaehlt und laesst sich erneut anwenden", async () => {
    const many: Image[] = ["b-0", "b-1", "b-2"].map((id) => ({
      ...IMG_A,
      id,
      originalFilename: `${id}.jpg`,
    }));
    const api = makeFakeLibraryApi(many);
    api.listPresets.mockResolvedValue([makePreset()]);
    api.applyPresetBatch
      .mockResolvedValueOnce({ applied: 2, total: 2 })
      .mockRejectedValueOnce(new Error("503"))
      .mockResolvedValueOnce({ applied: 1, total: 1 });
    renderLibraryAt(api);
    await screen.findByTestId("image-tile-b-0");
    for (const img of many) fireEvent.click(screen.getByTestId(`image-select-${img.id}`));
    await userEvent.click(screen.getByTestId("batch-apply-open"));
    await screen.findByRole("option", { name: "SW" });
    await userEvent.selectOptions(screen.getByTestId("batch-preset-select"), "p-1");
    await userEvent.click(screen.getByTestId("batch-apply-confirm"));
    expect(await screen.findByTestId("batch-error")).toHaveTextContent(
      "2 von 3 angewendet – Rest fehlgeschlagen",
    );
    // Der fehlgeschlagene Rest bleibt die Auswahl des offenen Dialogs.
    expect(screen.getByTestId("batch-apply-modal")).toHaveTextContent("Preset auf 1 Bild anwenden");
    expect(screen.getByTestId("batch-apply-confirm")).toBeEnabled();
    await userEvent.click(screen.getByTestId("batch-apply-confirm"));
    await waitFor(() => expect(api.applyPresetBatch).toHaveBeenCalledTimes(3));
    expect(api.applyPresetBatch).toHaveBeenLastCalledWith("p-1", {
      imageIds: ["b-2"],
      groups: expect.any(Array) as unknown,
    });
    await waitFor(() =>
      expect(screen.queryByTestId("batch-apply-modal")).not.toBeInTheDocument(),
    );
    expect(screen.getByText("1 von 1 angewendet")).toBeInTheDocument();
  });
});
