/**
 * Security-Audit 2026-11: das Face-Detection-Modell wird selbst unter
 * /models/ ausgeliefert, nicht mehr von tfhub.dev/kaggle/googleapis. Damit
 * entfallen die drei Hosts in der CSP (connect-src) und der Drittland-
 * transfer beim Laden des Modells.
 */
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

import { describe, expect, it, vi } from "vitest";

const createDetector = vi.fn();

vi.mock("@tensorflow/tfjs-backend-webgl", () => ({}));
vi.mock("@tensorflow/tfjs-core", () => ({
  setBackend: vi.fn().mockResolvedValue(true),
  ready: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("@tensorflow-models/face-detection", () => ({
  SupportedModels: { MediaPipeFaceDetector: "MediaPipeFaceDetector" },
  createDetector: (...args: unknown[]): unknown => {
    createDetector(...args);
    return Promise.resolve({ estimateFaces: vi.fn().mockResolvedValue([]), dispose: vi.fn() });
  },
}));

import { FACE_MODEL_URL, getFaceDetector } from "../src/editor/faceDetector";

describe("Face-Modell selbst gehostet", () => {
  it("createDetector bekommt die eigene Modell-URL", async () => {
    await getFaceDetector();
    expect(createDetector).toHaveBeenCalledTimes(1);
    const config = createDetector.mock.calls[0]![1] as { detectorModelUrl?: string; runtime?: string };
    expect(config.runtime).toBe("tfjs");
    expect(config.detectorModelUrl).toBe(FACE_MODEL_URL);
    expect(FACE_MODEL_URL).toMatch(/^\/models\//);
  });

  it("model.json und alle Gewichts-Shards liegen in public/", () => {
    const modelPath = resolve(process.cwd(), "public", FACE_MODEL_URL.replace(/^\//, ""));
    expect(existsSync(modelPath)).toBe(true);
    const model = JSON.parse(readFileSync(modelPath, "utf8")) as {
      format: string;
      weightsManifest: { paths: string[] }[];
    };
    expect(model.format).toBe("graph-model");
    const dir = resolve(modelPath, "..");
    for (const group of model.weightsManifest) {
      for (const p of group.paths) {
        expect(existsSync(resolve(dir, p))).toBe(true);
      }
    }
    expect(existsSync(resolve(dir, "SOURCE.txt"))).toBe(true);
  });
});
