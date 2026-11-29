import { describe, expect, it, vi, type Mock } from "vitest";

import type { ApiClient, Image, ImageInit } from "../src/api/client";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import {
  UPLOAD_ALLOWED_TYPES,
  UPLOAD_PICKER_ACCEPT,
  uploadContentType,
  uploadImage,
} from "../src/api/upload";

interface FakeApi extends ApiClient {
  initUpload: Mock;
  confirmUpload: Mock;
}

function makeFakeApi(): FakeApi {
  return {
    me: vi.fn(),
    deleteMe: vi.fn(),
    exportMe: vi.fn(),
    listPresets: vi.fn(),
    createPreset: vi.fn(),
    updatePreset: vi.fn(),
    deletePreset: vi.fn(),
    listImages: vi.fn(),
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

const fakeFile = new File([new Uint8Array([1, 2, 3, 4])], "photo.jpg", {
  type: "image/jpeg",
});

describe("uploadImage", () => {
  it("init -> POST an presigned -> confirm", async () => {
    const api = makeFakeApi();
    const init: ImageInit = {
      id: "img-1",
      uploadUrl: "https://garage.local/bucket",
      uploadFields: { key: "u/staging/img-1", policy: "p", "Content-Type": "image/jpeg" },
      expiresIn: 900,
    };
    const confirmed: Image = {
      id: "img-1",
      originalFilename: "photo.jpg",
      contentType: "image/jpeg",
      sizeBytes: 4,
      uploadState: "ready",
      createdAt: "now",
      confirmedAt: "now",
    };
    api.initUpload.mockResolvedValue(init);
    api.confirmUpload.mockResolvedValue(confirmed);

    const fetchMock = vi.fn(() =>
      Promise.resolve(new Response(null, { status: 200 })),
    );

    const result = await uploadImage(api, fakeFile, {
      fetch: fetchMock as unknown as typeof fetch,
    });

    expect(api.initUpload).toHaveBeenCalledWith("photo.jpg", "image/jpeg", 4);
    expect(fetchMock).toHaveBeenCalledWith(
      "https://garage.local/bucket",
      expect.objectContaining({ method: "POST" }),
    );
    const call = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    const form = call[1].body;
    expect(form).toBeInstanceOf(FormData);
    // Policy-Felder vor "file" — S3 ignoriert Felder nach der Datei.
    const names = [...(form as FormData).keys()];
    expect(names).toEqual(["key", "policy", "Content-Type", "file"]);
    expect((form as FormData).get("key")).toBe("u/staging/img-1");
    expect(api.confirmUpload).toHaveBeenCalledWith("img-1");
    expect(result).toEqual(confirmed);
  });

  it("wirft bei S3-POST-Fehler", async () => {
    const api = makeFakeApi();
    api.initUpload.mockResolvedValue({
      id: "img-1",
      uploadUrl: "u",
      uploadFields: {},
      expiresIn: 900,
    } satisfies ImageInit);
    const fetchMock = vi.fn(() =>
      Promise.resolve(new Response(null, { status: 403, statusText: "Forbidden" })),
    );

    await expect(
      uploadImage(api, fakeFile, { fetch: fetchMock as unknown as typeof fetch }),
    ).rejects.toThrow(/Upload nach S3 fehlgeschlagen/);
    expect(api.confirmUpload).not.toHaveBeenCalled();
  });

  it("propagiert init-Fehler vom Backend", async () => {
    const api = makeFakeApi();
    api.initUpload.mockRejectedValue(new Error("sizeBytes ueber Maximum"));
    const fetchMock = vi.fn();

    await expect(
      uploadImage(api, fakeFile, { fetch: fetchMock as unknown as typeof fetch }),
    ).rejects.toThrow("sizeBytes ueber Maximum");
    expect(fetchMock).not.toHaveBeenCalled();
  });
});

const TIFF_HEADER = new Uint8Array([0x49, 0x49, 0x2a, 0x00, 8, 0, 0, 0]);

function okInit(api: FakeApi) {
  api.initUpload.mockResolvedValue({
    id: "img-1",
    uploadUrl: "u",
    uploadFields: {},
    expiresIn: 900,
  } satisfies ImageInit);
  api.confirmUpload.mockResolvedValue({ id: "img-1" });
}

describe("Upload-Content-Type", () => {
  it("RAW ohne Browser-MIME schickt Content-Type aus der Endung", async () => {
    const api = makeFakeApi();
    okInit(api);
    const fetchMock = vi.fn(() => Promise.resolve(new Response(null, { status: 200 })));
    const raw = new File([TIFF_HEADER], "a.NEF", { type: "" });
    await uploadImage(api, raw, { fetch: fetchMock as unknown as typeof fetch });
    expect(api.initUpload).toHaveBeenCalledWith("a.NEF", "image/x-nikon-nef", TIFF_HEADER.length);
  });

  it("unbekannter Browser-MIME faellt auf die Endung zurueck", () => {
    expect(uploadContentType(new File([], "x.cr3", { type: "application/octet-stream" }))).toBe(
      "image/x-canon-cr3",
    );
    expect(uploadContentType(new File([], "x.dng", { type: "image/x-adobe-dng" }))).toBe(
      "image/x-adobe-dng",
    );
    expect(uploadContentType(new File([], "x.TIF", { type: "" }))).toBe("image/tiff");
  });

  it("nicht unterstuetzte Formate werden vor dem Init abgelehnt", async () => {
    const api = makeFakeApi();
    const orf = new File([TIFF_HEADER], "b.orf", { type: "image/x-olympus-orf" });
    expect(uploadContentType(orf)).toBeNull();
    await expect(uploadImage(api, orf, { fetch: vi.fn() })).rejects.toThrow(
      /wird im Cloud-Speicher nicht unterstützt/,
    );
    expect(api.initUpload).not.toHaveBeenCalled();
  });

  it("Datei-Auswahl und Backend-Allowlist sind synchron", () => {
    const schemas = readFileSync(resolve(process.cwd(), "../backend/app/schemas.py"), "utf8");
    const block = /ALLOWED_IMAGE_CONTENT_TYPES = \(([^)]*)\)/.exec(schemas)?.[1] ?? "";
    const backend = new Set([...block.matchAll(/"([^"]+)"/g)].map((m) => m[1]));
    expect(backend.size).toBeGreaterThan(5);
    expect(new Set(UPLOAD_ALLOWED_TYPES)).toEqual(backend);
    // Jede angebotene Endung muss auf einen erlaubten Typ abbilden.
    const accept = UPLOAD_PICKER_ACCEPT.split(",");
    expect(accept).not.toContain("image/*");
    for (const entry of accept) {
      if (entry.startsWith(".")) {
        expect(uploadContentType(new File([], `x${entry}`, { type: "" }))).not.toBeNull();
      } else {
        expect(backend.has(entry)).toBe(true);
      }
    }
  });
});
