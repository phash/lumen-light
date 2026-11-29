import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi, type Mock } from "vitest";

import * as useApiModule from "../src/api/use-api";
import { ApiError, type ApiClient, type Preset } from "../src/api/client";
import { defaultAdjustments } from "../src/editor/adjustments";
import BatchApplyModal from "../src/pages/BatchApplyModal";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

interface FakeApi {
  listPresets: Mock;
  applyPresetBatch: Mock;
}

function makePreset(overrides: Partial<Preset> = {}): Preset {
  return {
    id: "p-1",
    name: "Warm",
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
    ...overrides,
  };
}

function renderModal(api: FakeApi, imageIds: string[] = ["img-1", "img-2"]) {
  vi.spyOn(useApiModule, "useApi").mockReturnValue(api as unknown as ApiClient);
  const onClose = vi.fn();
  const onApplied = vi.fn();
  renderWithAuth(
    <BatchApplyModal imageIds={imageIds} onClose={onClose} onApplied={onApplied} />,
    { auth: makeFakeAuth({ isAuthenticated: true, user: makeFakeUser() }) },
  );
  return { onClose, onApplied };
}

async function pickPreset() {
  const select = await screen.findByTestId("batch-preset-select");
  await screen.findByRole("option", { name: "Warm" });
  await userEvent.selectOptions(select, "p-1");
}

describe("BatchApplyModal", () => {
  afterEach(() => vi.restoreAllMocks());

  it("crop und lens sind standardmaessig nicht angehakt", async () => {
    const api: FakeApi = {
      listPresets: vi.fn().mockResolvedValue([makePreset()]),
      applyPresetBatch: vi.fn(),
    };
    renderModal(api);
    await pickPreset();
    expect(screen.getByTestId("step-crop")).not.toBeChecked();
    expect(screen.getByTestId("step-lens")).not.toBeChecked();
    expect(screen.getByTestId("step-tone")).toBeChecked();
  });

  it("Preset-Auswahl hat ein zugaengliches Label", async () => {
    const api: FakeApi = {
      listPresets: vi.fn().mockResolvedValue([makePreset()]),
      applyPresetBatch: vi.fn(),
    };
    renderModal(api);
    expect(await screen.findByLabelText("Preset")).toBeInTheDocument();
  });

  it("Submit sendet groups und imageIds und meldet applied/total", async () => {
    const api: FakeApi = {
      listPresets: vi.fn().mockResolvedValue([makePreset()]),
      applyPresetBatch: vi.fn().mockResolvedValue({ applied: 2, total: 2 }),
    };
    const { onApplied, onClose } = renderModal(api);
    await pickPreset();
    await userEvent.click(screen.getByTestId("batch-apply-confirm"));
    await waitFor(() => expect(api.applyPresetBatch).toHaveBeenCalledTimes(1));
    const [id, payload] = api.applyPresetBatch.mock.calls[0] as [
      string,
      { imageIds: string[]; groups: string[] },
    ];
    expect(id).toBe("p-1");
    expect(payload.imageIds).toEqual(["img-1", "img-2"]);
    expect(payload.groups).toContain("tone");
    expect(payload.groups).not.toContain("crop");
    expect(payload.groups).not.toContain("lens");
    expect(onApplied).toHaveBeenCalledWith(2, 2, ["img-1", "img-2"], []);
    expect(onClose).toHaveBeenCalled();
  });

  it("400-Fehler wird als Alert angezeigt und Modal bleibt offen", async () => {
    const api: FakeApi = {
      listPresets: vi.fn().mockResolvedValue([makePreset()]),
      applyPresetBatch: vi
        .fn()
        .mockRejectedValue(new ApiError(400, "Ungueltige Gruppen")),
    };
    const { onApplied, onClose } = renderModal(api);
    await pickPreset();
    await userEvent.click(screen.getByTestId("batch-apply-confirm"));
    const err = await screen.findByTestId("batch-error");
    expect(err).toHaveAttribute("role", "alert");
    expect(err.textContent).not.toBe("");
    expect(onApplied).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("mehr als 200 Bilder gehen in Teilen raus und werden summiert", async () => {
    const ids = Array.from({ length: 250 }, (_, i) => `img-${i}`);
    const api: FakeApi = {
      listPresets: vi.fn().mockResolvedValue([makePreset()]),
      applyPresetBatch: vi.fn((_id: string, p: { imageIds: string[] }) =>
        Promise.resolve({ applied: p.imageIds.length, total: p.imageIds.length }),
      ),
    };
    const { onApplied, onClose } = renderModal(api, ids);
    await pickPreset();
    await userEvent.click(screen.getByTestId("batch-apply-confirm"));
    await waitFor(() => expect(onApplied).toHaveBeenCalledTimes(1));
    const sizes = api.applyPresetBatch.mock.calls.map(
      (c) => (c[1] as { imageIds: string[] }).imageIds.length,
    );
    expect(sizes).toEqual([200, 50]);
    expect(onApplied).toHaveBeenCalledWith(250, 250, ids, []);
    expect(onClose).toHaveBeenCalled();
  });

  it("Fehler im zweiten Teil meldet den angewendeten Teil und bleibt offen", async () => {
    const ids = Array.from({ length: 201 }, (_, i) => `img-${i}`);
    const api: FakeApi = {
      listPresets: vi.fn().mockResolvedValue([makePreset()]),
      applyPresetBatch: vi
        .fn()
        .mockResolvedValueOnce({ applied: 200, total: 200 })
        .mockRejectedValueOnce(new Error("Rate-Limit")),
    };
    const { onApplied, onClose } = renderModal(api, ids);
    await pickPreset();
    await userEvent.click(screen.getByTestId("batch-apply-confirm"));
    const alert = await screen.findByTestId("batch-error");
    expect(alert).toHaveTextContent("200 von 201 angewendet – Rest fehlgeschlagen: Rate-Limit");
    expect(onApplied).toHaveBeenCalledWith(200, 201, ids.slice(0, 200), ids.slice(200));
    expect(onClose).not.toHaveBeenCalled();
  });

  it("ohne Bilder bleibt Anwenden gesperrt", async () => {
    const api: FakeApi = {
      listPresets: vi.fn().mockResolvedValue([makePreset()]),
      applyPresetBatch: vi.fn(),
    };
    renderModal(api, []);
    await pickPreset();
    expect(screen.getByTestId("batch-apply-confirm")).toBeDisabled();
  });
});
