import { act, render, renderHook, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError, createApiClient, type ImageEditState } from "../src/api/client";
import { AutosaveIndicator, useEditAutosave } from "../src/pages/Editor";

// Security-Audit 2026-11: Edit-State mit Revision. Der Client merkt sich die
// Revision pro Bild, ein 409 laesst den Editor den neueren Stand laden.

function editState(exposure: number): ImageEditState {
  return {
    adjustments: {
      exposure, contrast: 0, highlights: 0, shadows: 0, whites: 0,
      blacks: 0, temperature: 0, tint: 0, vibrance: 0, saturation: 0,
      sharpness: 0, noiseReduction: 0, highlightRecovery: 0, localContrast: 0,
      processVersion: 2, hsl: null, toneCurve: null,
    },
    masks: [],
    crop: null,
    straightenAngle: 0,
    lensCorrection: null,
    lensProfileId: null,
    manualLensOverride: false,
  };
}

interface Call {
  url: string;
  init: RequestInit;
}

/** fetch-Mock mit einer Antwort-Warteschlange (status, body). */
function queuedFetch(responses: Array<[number, unknown]>) {
  const calls: Call[] = [];
  const fetchImpl: typeof fetch = (input, init) => {
    const url =
      typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
    calls.push({ url, init: init ?? {} });
    const [status, body] = responses.shift() ?? [500, { detail: "leer" }];
    return Promise.resolve(
      new Response(status === 204 ? null : JSON.stringify(body), {
        status,
        headers: { "Content-Type": "application/json" },
      }),
    );
  };
  const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
  return { client, calls };
}

describe("ApiClient Edit-Revision", () => {
  it("unbekanntes Bild speichert mit revision=0 und merkt sich die Antwort", async () => {
    const { client, calls } = queuedFetch([
      [200, { revision: 1 }],
      [200, { revision: 2 }],
    ]);
    await client.putImageEdit("img-1", editState(0.1));
    await client.putImageEdit("img-1", editState(0.2));
    expect(calls.map((c) => c.url)).toEqual([
      "http://x/images/img-1/edit?revision=0",
      "http://x/images/img-1/edit?revision=1",
    ]);
  });

  it("getImageEdit liefert die Revision und der naechste PUT nutzt sie", async () => {
    const { client, calls } = queuedFetch([
      [200, { ...editState(0.4), revision: 7 }],
      [200, { revision: 8 }],
    ]);
    const edit = await client.getImageEdit("img-1");
    expect(edit?.revision).toBe(7);
    await client.putImageEdit("img-1", editState(0.5));
    expect(calls[1]?.url).toBe("http://x/images/img-1/edit?revision=7");
  });

  it("404 beim Laden setzt die Revision auf 0", async () => {
    const { client, calls } = queuedFetch([
      [200, { ...editState(0.4), revision: 3 }],
      [404, { detail: "Kein Stand" }],
      [200, { revision: 1 }],
    ]);
    await client.getImageEdit("img-1");
    await expect(client.getImageEdit("img-1")).resolves.toBeNull();
    await client.putImageEdit("img-1", editState(0.5));
    expect(calls[2]?.url).toBe("http://x/images/img-1/edit?revision=0");
  });

  it("laufender PUT: ein zweiter (keepalive-Flush) nutzt die erwartete Folgerevision", async () => {
    const { client: seeded, calls: seededCalls } = queuedFetch([
      [200, { ...editState(0), revision: 4 }],
      [200, { revision: 5 }],
      [200, { revision: 6 }],
    ]);
    await seeded.getImageEdit("img-1");
    const first = seeded.putImageEdit("img-1", editState(0.1));
    const second = seeded.putImageEdit("img-1", editState(0.2), { keepalive: true });
    await Promise.all([first, second]);
    expect(seededCalls[1]?.url).toBe("http://x/images/img-1/edit?revision=4");
    expect(seededCalls[2]?.url).toBe("http://x/images/img-1/edit?revision=5");
  });

  it("409 kommt als ApiError mit Status 409 an", async () => {
    const { client } = queuedFetch([[409, { detail: "geändert" }]]);
    await expect(client.putImageEdit("img-1", editState(0.1))).rejects.toMatchObject({
      status: 409,
    });
  });
});

describe("useEditAutosave Konflikt", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("409 ruft onConflict, zeigt den Konflikt und wiederholt nicht", async () => {
    const putImageEdit = vi
      .fn<(id: string, s: ImageEditState) => Promise<void>>()
      .mockRejectedValue(new ApiError(409, "geändert"));
    const onConflict = vi.fn();
    const st = editState(0.3);
    const { result } = renderHook(() =>
      useEditAutosave({ putImageEdit }, "img-1", st, undefined, onConflict),
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1200);
    });
    expect(putImageEdit).toHaveBeenCalledTimes(1);
    expect(onConflict).toHaveBeenCalledWith("img-1");
    expect(result.current.status).toBe("conflict");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(60_000);
    });
    expect(putImageEdit).toHaveBeenCalledTimes(1);
  });

  it("Konflikt-Hinweis bleibt beim Speichern des neu geladenen Stands stehen", async () => {
    const putImageEdit = vi
      .fn<(id: string, s: ImageEditState) => Promise<void>>()
      .mockRejectedValueOnce(new ApiError(409, "geändert"))
      .mockResolvedValue(undefined);
    const { result, rerender } = renderHook(
      ({ st }: { st: ImageEditState }) =>
        useEditAutosave({ putImageEdit }, "img-1", st, undefined, () => undefined),
      { initialProps: { st: editState(0.3) } },
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1200);
    });
    expect(result.current.status).toBe("conflict");
    // Editor wendet den Server-Stand an -> neuer Autosave mit diesem Stand.
    rerender({ st: editState(0.9) });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1200);
    });
    expect(putImageEdit).toHaveBeenCalledTimes(2);
    expect(result.current.status).toBe("conflict");
    // Naechste echte Aenderung -> normaler Status.
    rerender({ st: editState(1.0) });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1200);
    });
    expect(result.current.status).toBe("saved");
  });

  it("Indikator zeigt den Konflikt-Hinweis auf Deutsch", () => {
    render(<AutosaveIndicator status="conflict" />);
    expect(screen.getByTestId("autosave-status")).toHaveTextContent(
      "an anderer Stelle geändert – der neuere Stand wurde geladen",
    );
  });
});
