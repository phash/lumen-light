/**
 * Gemeinsame ApiClient-Attrappe fuer Komponententests: jede Methode ein
 * vi.fn(); Overrides gewinnen. Die Marketplace-Fixtures aus
 * schemas/fixtures/marketplace sind die Vorlage fuer Antworten.
 */
import { vi, type Mock } from "vitest";

import type {
  ApiClient,
  MarketplaceDownload,
  MarketplaceList,
  MarketplacePreset,
  PublishedPreset,
} from "../src/api/client";
import detailFixture from "../../schemas/fixtures/marketplace/detail.json";
import downloadFixture from "../../schemas/fixtures/marketplace/download.json";
import listFixture from "../../schemas/fixtures/marketplace/list.json";

export type FakeApi = { [K in keyof ApiClient]: Mock };

export function makeFakeApi(overrides: Partial<FakeApi> = {}): FakeApi {
  const api: FakeApi = {
    me: vi.fn(),
    deleteMe: vi.fn(),
    exportMe: vi.fn(),
    listMarketplace: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
    getMarketplacePreset: vi.fn(),
    downloadMarketplacePreset: vi.fn(),
    withdrawPreset: vi.fn(),
    reportPreset: vi.fn(),
    getProfile: vi.fn(),
    updateProfile: vi.fn(),
    getPublishedPresets: vi.fn(),
    adminListUsers: vi.fn(),
    adminPatchUser: vi.fn(),
    adminStats: vi.fn(),
    adminListReportedPresets: vi.fn(),
    adminClearPresetReports: vi.fn(),
  };
  return { ...api, ...overrides };
}

export const LIST_FIXTURE = listFixture as MarketplaceList;
export const DETAIL_FIXTURE = detailFixture as MarketplacePreset;
export const DOWNLOAD_FIXTURE = downloadFixture as MarketplaceDownload;

export function makePublished(overrides: Partial<PublishedPreset> = {}): PublishedPreset {
  return {
    id: "p-1",
    name: "Warmer Look",
    status: "public",
    genre: "portrait",
    description: null,
    schemaVersion: 1,
    groups: ["tone"],
    body: { adjustments: { exposure: 0.2 }, masks: [], geometry: null },
    downloadCount: 7,
    reportCount: 0,
    publishedAt: "2026-12-01T10:00:00Z",
    createdAt: "2026-12-01T10:00:00Z",
    updatedAt: "2026-12-01T10:00:00Z",
    ...overrides,
  };
}
