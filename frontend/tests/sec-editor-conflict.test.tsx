import { act, render, screen, waitFor } from "@testing-library/react";
import { forwardRef, useImperativeHandle } from "react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError, type ImageEditState } from "../src/api/client";
import type { CanvasHandle } from "../src/editor/Canvas";
import { useEditorStore } from "../src/editor/store";

// --- Mocks -----------------------------------------------------------------

interface CanvasProps {
  readonly onError: (msg: string) => void;
  readonly onRecovered?: () => void;
}

const canvasState: {
  props: CanvasProps | null;
  loadFile: (file: File) => Promise<{ width: number; height: number } | null>;
} = {
  props: null,
  loadFile: () => Promise.resolve({ width: 100, height: 50 }),
};

vi.mock("../src/editor/Canvas", async (importOriginal) => {
  const orig = await importOriginal<typeof import("../src/editor/Canvas")>();
  const FakeCanvas = forwardRef<CanvasHandle, CanvasProps>(function FakeCanvas(props, ref) {
    canvasState.props = props;
    useImperativeHandle(ref, () => ({
      loadFile: (file: File) => canvasState.loadFile(file),
      loadBitmap: () => undefined,
      loadRgb16: () => undefined,
      render: () => undefined,
      takeBypassSnapshot: () => null,
      exportFullResCanvas: () => null,
      renderThumbnail: () => null,
    }));
    return <canvas data-testid="editor-canvas" />;
  });
  return { ...orig, default: FakeCanvas };
});

vi.mock("../src/editor/raw", async (importOriginal) => {
  const orig = await importOriginal<typeof import("../src/editor/raw")>();
  return { ...orig, isRawFile: () => Promise.resolve(false) };
});

vi.mock("../src/onboarding/state", async (importOriginal) => {
  const orig = await importOriginal<typeof import("../src/onboarding/state")>();
  return { ...orig, getOnboardingState: () => "completed" as const };
});

const IMAGE_ID = "11111111-2222-3333-4444-555555555555";

const fakeApi = {
  listImages: vi.fn(),
  getImageUrl: vi.fn(),
  getImageEdit: vi.fn(),
  putImageEdit: vi.fn(),
  putImageThumbnail: vi.fn(),
  updateImage: vi.fn(),
  updateImages: vi.fn(),
  listPresets: vi.fn(),
};

vi.mock("../src/api/use-api", () => ({ useApi: () => fakeApi }));

// Import nach den Mocks.
const { AUTOSAVE_DEBOUNCE_MS, default: Editor } = await import("../src/pages/Editor");

// --- Helpers ---------------------------------------------------------------

function editOf(exposure: number): ImageEditState {
  return {
    adjustments: {
      ...useEditorStore.getState().adjustments,
      exposure,
    },
    masks: [],
    crop: null,
    straightenAngle: 0,
    lensCorrection: null,
    lensProfileId: null,
    manualLensOverride: false,
  };
}

function renderEditor(path = "/editor") {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path="/editor" element={<Editor />} />
        <Route path="/marketplace" element={<p>MARKET</p>} />
      </Routes>
    </MemoryRouter>,
  );
}

beforeEach(() => {
  useEditorStore.getState().resetForNewImage();
  canvasState.props = null;
  canvasState.loadFile = () => Promise.resolve({ width: 100, height: 50 });
  fakeApi.listImages.mockResolvedValue([
    { id: IMAGE_ID, originalFilename: "a.jpg", contentType: "image/jpeg" },
  ]);
  fakeApi.getImageUrl.mockResolvedValue({ url: "http://s3/a.jpg" });
  fakeApi.getImageEdit.mockResolvedValue(null);
  fakeApi.putImageEdit.mockResolvedValue(undefined);
  fakeApi.listPresets.mockResolvedValue([]);
  vi.stubGlobal(
    "fetch",
    vi.fn(() =>
      Promise.resolve({ ok: true, blob: () => Promise.resolve(new Blob(["x"])) }),
    ),
  );
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

// --- Tests -----------------------------------------------------------------

// Security-Audit 2026-11: 409 beim Autosave laedt den neueren Server-Stand.
describe("Editor Edit-Konflikt", () => {
  it("Oeffnen ohne Aenderung sendet keinen PUT, eine echte Aenderung genau einen", async () => {
    fakeApi.getImageEdit.mockResolvedValueOnce({ ...editOf(0.2), revision: 4 });
    renderEditor(`/editor?image=${IMAGE_ID}`);
    await waitFor(() => expect(useEditorStore.getState().adjustments.exposure).toBe(0.2));
    await act(async () => {
      await new Promise((r) => setTimeout(r, AUTOSAVE_DEBOUNCE_MS + 300));
    });
    expect(fakeApi.putImageEdit).not.toHaveBeenCalled();
    act(() => {
      useEditorStore.getState().setAdjustment("exposure", 0.5);
    });
    await waitFor(() => expect(fakeApi.putImageEdit).toHaveBeenCalledTimes(1), {
      timeout: 4000,
    });
    expect(fakeApi.putImageEdit.mock.calls[0]![1]).toMatchObject({
      adjustments: { exposure: 0.5 },
    });
  });

  it("frisches Bild ohne gespeicherten Stand wird beim Oeffnen nicht gespeichert", async () => {
    renderEditor(`/editor?image=${IMAGE_ID}`);
    await waitFor(() => expect(screen.getByTestId("editor-bypass")).toBeInTheDocument());
    await act(async () => {
      await new Promise((r) => setTimeout(r, AUTOSAVE_DEBOUNCE_MS + 300));
    });
    expect(fakeApi.putImageEdit).not.toHaveBeenCalled();
  });

  it("409 nach echter Aenderung laedt den neueren Stand, zeigt den Hinweis und schickt kein Echo", async () => {
    fakeApi.getImageEdit
      .mockResolvedValueOnce({ ...editOf(0.2), revision: 1 })
      .mockResolvedValueOnce({ ...editOf(0.8), revision: 3 });
    fakeApi.putImageEdit
      .mockRejectedValueOnce(new ApiError(409, "geändert"))
      .mockResolvedValue(undefined);
    renderEditor(`/editor?image=${IMAGE_ID}`);
    await waitFor(() => expect(useEditorStore.getState().adjustments.exposure).toBe(0.2));
    act(() => {
      useEditorStore.getState().setAdjustment("exposure", 0.4);
    });
    await waitFor(() => expect(fakeApi.getImageEdit).toHaveBeenCalledTimes(2), {
      timeout: 4000,
    });
    await waitFor(() => expect(useEditorStore.getState().adjustments.exposure).toBe(0.8));
    expect(screen.getByTestId("autosave-status")).toHaveTextContent(
      "der neuere Stand wurde geladen",
    );
    await act(async () => {
      await new Promise((r) => setTimeout(r, AUTOSAVE_DEBOUNCE_MS + 300));
    });
    expect(fakeApi.putImageEdit).toHaveBeenCalledTimes(1);
  });
});
