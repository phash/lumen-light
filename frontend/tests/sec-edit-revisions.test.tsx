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

  it("409 ohne laufenden PUT wird nicht wiederholt", async () => {
    const { client, calls } = queuedFetch([[409, { detail: "geändert" }]]);
    await expect(client.putImageEdit("img-1", editState(0.1))).rejects.toMatchObject({
      status: 409,
    });
    expect(calls).toHaveLength(1);
  });

  it("409 kommt als ApiError mit Status 409 an", async () => {
    const { client } = queuedFetch([[409, { detail: "geändert" }]]);
    await expect(client.putImageEdit("img-1", editState(0.1))).rejects.toMatchObject({
      status: 409,
    });
  });
});

/** fetch-Mock, dessen Antworten der Test einzeln freigibt. */
function deferredFetch() {
  const calls: Array<Call & { respond: (status: number, body: unknown) => void }> = [];
  const fetchImpl: typeof fetch = (input, init) =>
    new Promise<Response>((resolve) => {
      const url =
        typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
      calls.push({
        url,
        init: init ?? {},
        respond: (status, body) =>
          resolve(
            new Response(status === 204 ? null : JSON.stringify(body), {
              status,
              headers: { "Content-Type": "application/json" },
            }),
          ),
      });
    });
  const client = createApiClient({ baseUrl: "http://x", getUser: () => null, fetch: fetchImpl });
  return { client, calls };
}

type DeferredCalls = ReturnType<typeof deferredFetch>["calls"];

/** Mikrotasks abarbeiten lassen (Promise-Ketten im Client). */
async function settle() {
  for (let i = 0; i < 20; i++) await Promise.resolve();
}

function call(calls: DeferredCalls, i: number) {
  const c = calls[i];
  if (!c) throw new Error(`Request ${i} fehlt`);
  return c;
}

async function loadedAt(revision: number) {
  const fx = deferredFetch();
  const load = fx.client.getImageEdit("img-1");
  await settle();
  call(fx.calls, 0).respond(200, { ...editState(0), revision });
  await load;
  return fx;
}

describe("ApiClient Edit-Saves in Kette", () => {
  it("zweiter PUT wartet auf den laufenden und nutzt dessen Revision", async () => {
    const { client, calls } = await loadedAt(4);
    const first = client.putImageEdit("img-1", editState(0.1));
    const flush = client.putImageEdit("img-1", editState(0.2), { keepalive: true });
    await settle();
    // Flush geht erst nach der Antwort des ersten raus.
    expect(calls).toHaveLength(2);
    expect(call(calls, 1).url).toBe("http://x/images/img-1/edit?revision=4");
    call(calls, 1).respond(200, { revision: 5 });
    await first;
    await settle();
    expect(calls).toHaveLength(3);
    expect(call(calls, 2).url).toBe("http://x/images/img-1/edit?revision=5");
    expect(call(calls, 2).init.keepalive).toBe(true);
    call(calls, 2).respond(200, { revision: 6 });
    await flush;
  });

  it("Geraet X speichert dazwischen: der Folge-PUT bekommt 409 statt X zu ueberschreiben", async () => {
    const { client, calls } = await loadedAt(4);
    const first = client.putImageEdit("img-1", editState(0.1));
    const flush = client.putImageEdit("img-1", editState(0.2), { keepalive: true });
    await settle();
    // Geraet X hat inzwischen Revision 5 geschrieben. Ein paralleles Laden
    // (Bild erneut geoeffnet) liefert X' Revision, bevor der PUT antwortet ...
    const reload = client.getImageEdit("img-1");
    await settle();
    call(calls, 2).respond(200, { ...editState(0.9), revision: 5 });
    await reload;
    // ... dann scheitert der erste PUT mit 409.
    call(calls, 1).respond(409, { detail: "geändert" });
    await expect(first).rejects.toMatchObject({ status: 409 });
    await settle();
    // Der Flush basiert auf Revision 4 und darf X' Revision nicht nutzen.
    const puts = calls.filter((c) => c.init.method === "PUT");
    expect(puts).toHaveLength(2);
    expect(puts[1]?.url).toBe("http://x/images/img-1/edit?revision=4");
    // Ein Save auf dem neu geladenen Stand wartet auf den Flush ...
    const next = client.putImageEdit("img-1", editState(0.9));
    await settle();
    expect(calls.filter((c) => c.init.method === "PUT")).toHaveLength(2);
    puts[1]?.respond(409, { detail: "geändert" });
    await expect(flush).rejects.toMatchObject({ status: 409 });
    await settle();
    // ... und nutzt dann X' Revision aus dem Neuladen.
    const last = calls[calls.length - 1];
    expect(last?.url).toBe("http://x/images/img-1/edit?revision=5");
    last?.respond(200, { revision: 6 });
    await next;
  });

  it("laufender PUT scheitert ohne Konflikt: Folge-PUT nutzt die bestaetigte Revision", async () => {
    const { client, calls } = await loadedAt(4);
    const first = client.putImageEdit("img-1", editState(0.1));
    const flush = client.putImageEdit("img-1", editState(0.2), { keepalive: true });
    await settle();
    call(calls, 1).respond(500, { detail: "kaputt" });
    await expect(first).rejects.toMatchObject({ status: 500 });
    await settle();
    expect(call(calls, 2).url).toBe("http://x/images/img-1/edit?revision=4");
    call(calls, 2).respond(200, { revision: 5 });
    await expect(flush).resolves.toBeUndefined();
    expect(calls).toHaveLength(3);
  });

  it("pagehide mit laufendem PUT: Flush sofort mit bestaetigter Revision, 409 wird hingenommen", async () => {
    const { client, calls } = await loadedAt(4);
    const first = client.putImageEdit("img-1", editState(0.1));
    const flush = client.putImageEdit("img-1", editState(0.2), {
      keepalive: true,
      unloading: true,
    });
    await settle();
    // Nicht warten — die Seite ist gleich weg. Nie eine Revision raten.
    expect(calls).toHaveLength(3);
    expect(call(calls, 2).url).toBe("http://x/images/img-1/edit?revision=4");
    expect(call(calls, 2).init.keepalive).toBe(true);
    call(calls, 1).respond(200, { revision: 5 });
    await first;
    call(calls, 2).respond(409, { detail: "geändert" });
    await expect(flush).rejects.toMatchObject({ status: 409 });
    expect(calls).toHaveLength(3);
  });

  it("nach pagehide-Flush wartet ein spaeterer PUT auf beide", async () => {
    const { client, calls } = await loadedAt(4);
    const first = client.putImageEdit("img-1", editState(0.1));
    const flush = client.putImageEdit("img-1", editState(0.2), {
      keepalive: true,
      unloading: true,
    });
    const later = client.putImageEdit("img-1", editState(0.3));
    await settle();
    expect(calls).toHaveLength(3);
    call(calls, 1).respond(500, { detail: "kaputt" });
    await expect(first).rejects.toMatchObject({ status: 500 });
    await settle();
    expect(calls).toHaveLength(3);
    call(calls, 2).respond(200, { revision: 5 });
    await flush;
    await settle();
    expect(call(calls, 3).url).toBe("http://x/images/img-1/edit?revision=5");
    call(calls, 3).respond(200, { revision: 6 });
    await later;
  });

  it("PUT landet nach dem Laden: der naechste Save sendet die geladene Revision und bekommt 409", async () => {
    const { client, calls } = await loadedAt(4);
    const first = client.putImageEdit("img-1", editState(0.1));
    await settle();
    expect(call(calls, 1).url).toBe("http://x/images/img-1/edit?revision=4");
    // Neu laden, waehrend P1 laeuft: der Server antwortet noch mit 4 ...
    const reload = client.getImageEdit("img-1");
    await settle();
    call(calls, 2).respond(200, { ...editState(0), revision: 4 });
    await reload;
    // ... danach landet P1 mit Revision 5 (Stand ist nicht im Editor).
    call(calls, 1).respond(200, { revision: 5 });
    await first;
    await settle();
    // Der naechste Save baut auf dem geladenen Stand 4 auf -> 409 statt
    // P1 still zu ueberschreiben.
    const next = client.putImageEdit("img-1", editState(0.9));
    await settle();
    expect(call(calls, 3).url).toBe("http://x/images/img-1/edit?revision=4");
    call(calls, 3).respond(409, { detail: "geändert" });
    await expect(next).rejects.toMatchObject({ status: 409 });
  });

  it("PUT landet nach dem Laden: pagehide-Flush sendet die geladene Revision", async () => {
    const { client, calls } = await loadedAt(4);
    const first = client.putImageEdit("img-1", editState(0.1));
    await settle();
    const reload = client.getImageEdit("img-1");
    await settle();
    call(calls, 2).respond(200, { ...editState(0), revision: 4 });
    await reload;
    call(calls, 1).respond(200, { revision: 5 });
    await first;
    await settle();
    const flush = client.putImageEdit("img-1", editState(0.9), {
      keepalive: true,
      unloading: true,
    });
    await settle();
    expect(call(calls, 3).url).toBe("http://x/images/img-1/edit?revision=4");
    call(calls, 3).respond(409, { detail: "geändert" });
    await expect(flush).rejects.toMatchObject({ status: 409 });
  });

  it("PUT fertig vor dem Laden: der naechste Save nutzt die geladene Revision", async () => {
    const { client, calls } = await loadedAt(4);
    const first = client.putImageEdit("img-1", editState(0.1));
    await settle();
    call(calls, 1).respond(200, { revision: 5 });
    await first;
    await settle();
    const reload = client.getImageEdit("img-1");
    await settle();
    call(calls, 2).respond(200, { ...editState(0.1), revision: 5 });
    await reload;
    const next = client.putImageEdit("img-1", editState(0.9));
    await settle();
    expect(call(calls, 3).url).toBe("http://x/images/img-1/edit?revision=5");
    call(calls, 3).respond(200, { revision: 6 });
    await next;
  });

  it("pagehide ohne laufenden PUT sendet mit der bestaetigten Revision", async () => {
    const { client, calls } = queuedFetch([
      [200, { ...editState(0), revision: 4 }],
      [200, { revision: 5 }],
    ]);
    await client.getImageEdit("img-1");
    await client.putImageEdit("img-1", editState(0.2), { keepalive: true, unloading: true });
    expect(calls[1]?.url).toBe("http://x/images/img-1/edit?revision=4");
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

  it("Konflikt-Hinweis bleibt stehen, der neu geladene Stand wird nicht zurueckgeschickt", async () => {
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
    // Editor wendet den Server-Stand an und markiert ihn als Basis -> kein Echo-PUT.
    act(() => {
      result.current.markBaseline("img-1", editState(0.9));
    });
    rerender({ st: editState(0.9) });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(putImageEdit).toHaveBeenCalledTimes(1);
    expect(result.current.status).toBe("conflict");
    // Naechste echte Aenderung -> normaler Status.
    rerender({ st: editState(1.0) });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1200);
    });
    expect(putImageEdit).toHaveBeenCalledTimes(2);
    expect(result.current.status).toBe("saved");
  });

  it("Stand gleich der Basis wird nicht gespeichert, Rueckkehr zur Basis verwirft den Save", async () => {
    const putImageEdit = vi
      .fn<(id: string, s: ImageEditState) => Promise<void>>()
      .mockResolvedValue(undefined);
    const { result, rerender } = renderHook(
      ({ id, st }: { id: string | null; st: ImageEditState }) =>
        useEditAutosave({ putImageEdit }, id, st),
      { initialProps: { id: null as string | null, st: editState(0.2) } },
    );
    act(() => {
      result.current.markBaseline("img-1", editState(0.2));
    });
    rerender({ id: "img-1", st: editState(0.2) });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(putImageEdit).not.toHaveBeenCalled();
    // Aenderung und vor dem Debounce zurueck -> nichts senden.
    rerender({ id: "img-1", st: editState(0.4) });
    rerender({ id: "img-1", st: editState(0.2) });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(putImageEdit).not.toHaveBeenCalled();
    // Echte Aenderung -> genau ein PUT, danach ist sie die Basis.
    rerender({ id: "img-1", st: editState(0.5) });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1200);
    });
    expect(putImageEdit).toHaveBeenCalledTimes(1);
    rerender({ id: "img-1", st: editState(0.5) });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(putImageEdit).toHaveBeenCalledTimes(1);
  });

  it("Indikator zeigt den Konflikt-Hinweis auf Deutsch", () => {
    render(<AutosaveIndicator status="conflict" />);
    expect(screen.getByTestId("autosave-status")).toHaveTextContent(
      "an anderer Stelle geändert – der neuere Stand wurde geladen",
    );
  });
});

describe("useEditAutosave pagehide", () => {
  it("pagehide schickt den Flush als unloading, Unmount nicht", () => {
    const putImageEdit = vi.fn(() => Promise.resolve());
    const { rerender, unmount } = renderHook(
      ({ st }: { st: ImageEditState }) => useEditAutosave({ putImageEdit }, "img-1", st),
      { initialProps: { st: editState(0.1) } },
    );
    act(() => {
      window.dispatchEvent(new Event("pagehide"));
    });
    expect(putImageEdit).toHaveBeenLastCalledWith("img-1", editState(0.1), {
      keepalive: true,
      unloading: true,
    });
    rerender({ st: editState(0.2) });
    unmount();
    expect(putImageEdit).toHaveBeenLastCalledWith("img-1", editState(0.2), { keepalive: true });
  });
});
