import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { parse } from "yaml";

import * as useApiModule from "../src/api/use-api";
import { ApiError, type MarketplacePreset } from "../src/api/client";
import { presetYamlFile } from "../src/marketplace/downloadYaml";
import { serializeProfileYaml } from "../src/marketplace/profileYaml";
import Marketplace from "../src/pages/Marketplace";
import {
  DETAIL_FIXTURE,
  DOWNLOAD_FIXTURE,
  LIST_FIXTURE,
  makeFakeApi,
  type FakeApi,
} from "./fake-api";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

const ID = DETAIL_FIXTURE.id;

function item(overrides: Partial<MarketplacePreset> = {}): MarketplacePreset {
  return { ...DETAIL_FIXTURE, ...overrides };
}

function render(api: FakeApi, { loggedIn = true } = {}) {
  vi.spyOn(useApiModule, "useApi").mockReturnValue(api);
  return renderWithAuth(
    <Routes>
      <Route path="/marketplace" element={<Marketplace />} />
      <Route path="/login" element={<div data-testid="login-page">login</div>} />
    </Routes>,
    {
      auth: loggedIn
        ? makeFakeAuth({ isAuthenticated: true, user: makeFakeUser() })
        : makeFakeAuth({ isAuthenticated: false, user: null }),
      wrapper: (c) => <MemoryRouter initialEntries={["/marketplace"]}>{c}</MemoryRouter>,
    },
  );
}

function apiWithFixture(): FakeApi {
  const api = makeFakeApi();
  api.listMarketplace.mockResolvedValue(LIST_FIXTURE);
  api.getMarketplacePreset.mockResolvedValue(DETAIL_FIXTURE);
  api.downloadMarketplacePreset.mockResolvedValue(DOWNLOAD_FIXTURE);
  return api;
}

async function openDetail(api: FakeApi, opts?: { loggedIn?: boolean }) {
  render(api, opts);
  await userEvent.click(await screen.findByTestId(`marketplace-card-${ID}`));
  return screen.findByTestId("marketplace-detail-modal");
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("Marketplace Liste", () => {
  it("Status meldet die Anzahl gefundener Presets", async () => {
    render(apiWithFixture());
    await waitFor(() =>
      expect(screen.getByTestId("marketplace-status")).toHaveTextContent("2 Presets gefunden"),
    );
  });

  it("Karten zeigen Autor und Downloads aus dem Wire-Format", async () => {
    render(apiWithFixture());
    const card = await screen.findByTestId(`marketplace-card-${ID}`);
    expect(card).toHaveTextContent("Macro Frisch");
    expect(card).toHaveTextContent("Manuel");
    expect(card).toHaveTextContent("42");
  });

  it("Vorschaubild kommt von der API, nicht von der Web-Seite", async () => {
    render(apiWithFixture());
    const card = await screen.findByTestId(`marketplace-card-${ID}`);
    const img = card.querySelector("img");
    expect(img?.getAttribute("src")).toContain(
      `/api/v1/marketplace/presets/${ID}/preview.jpg?v=0123456789abcdef`,
    );
  });

  it("Ladefehler bietet Erneut versuchen an", async () => {
    const api = makeFakeApi();
    api.listMarketplace
      .mockRejectedValueOnce(new ApiError(429, "Zu viele Anfragen. Bitte versuche es später erneut.", "rate_limited"))
      .mockResolvedValue({ items: [item({ id: "p-a" })], nextCursor: null });
    render(api);
    expect(await screen.findByTestId("marketplace-error")).toHaveTextContent(
      "Zu viele Anfragen. Bitte versuche es später erneut.",
    );
    await userEvent.click(screen.getByTestId("marketplace-retry"));
    expect(await screen.findByTestId("marketplace-card-p-a")).toBeInTheDocument();
    expect(screen.queryByTestId("marketplace-error")).not.toBeInTheDocument();
  });

  it("zeigt Empty-State wenn keine Presets gelistet sind", async () => {
    render(makeFakeApi());
    expect(await screen.findByTestId("marketplace-empty")).toBeInTheDocument();
  });

  it("Genre-Filter ruft API mit genre-Parameter", async () => {
    const api = makeFakeApi();
    render(api);
    await waitFor(() => expect(api.listMarketplace).toHaveBeenCalled());
    api.listMarketplace.mockClear();
    await userEvent.click(screen.getByTestId("marketplace-genre-portrait"));
    await waitFor(() =>
      expect(api.listMarketplace).toHaveBeenCalledWith(
        expect.objectContaining({ genre: "portrait" }),
      ),
    );
  });

  it("Mehr-laden uebergibt Cursor", async () => {
    const api = makeFakeApi();
    api.listMarketplace
      .mockResolvedValueOnce({ items: [item({ id: "p-1" })], nextCursor: "2" })
      .mockResolvedValueOnce({ items: [item({ id: "p-2" })], nextCursor: null });
    render(api);
    await screen.findByTestId("marketplace-card-p-1");
    await userEvent.click(screen.getByTestId("marketplace-load-more"));
    await waitFor(() =>
      expect(api.listMarketplace).toHaveBeenLastCalledWith(
        expect.objectContaining({ cursor: "2" }),
      ),
    );
    expect(await screen.findByTestId("marketplace-card-p-2")).toBeInTheDocument();
  });
});

describe("Marketplace Detail", () => {
  it("zeigt Genre, Gruppen, Datum und Downloads", async () => {
    const modal = await openDetail(apiWithFixture());
    expect(modal).toHaveTextContent("Natur");
    expect(modal).toHaveTextContent("Belichtung & Ton");
    expect(modal).toHaveTextContent("Masken");
    expect(modal).toHaveTextContent("42 Downloads");
    expect(modal).toHaveTextContent("01.12.2026");
  });

  it("kein Apply/Fork-Knopf", async () => {
    await openDetail(apiWithFixture());
    expect(screen.queryByTestId("marketplace-apply")).not.toBeInTheDocument();
    expect(screen.queryByTestId("marketplace-fork")).not.toBeInTheDocument();
    expect(screen.queryByText(/Anwenden/)).not.toBeInTheDocument();
  });

  it("YAML-Download erzeugt lumenProfile 1 mit Name und Body", async () => {
    const blobs: Blob[] = [];
    const names: string[] = [];
    Object.defineProperty(URL, "createObjectURL", {
      configurable: true,
      value: vi.fn((b: Blob) => {
        blobs.push(b);
        return "blob:test";
      }),
    });
    Object.defineProperty(URL, "revokeObjectURL", { configurable: true, value: vi.fn() });
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      names.push(this.download);
    });

    const api = apiWithFixture();
    await openDetail(api, { loggedIn: false });
    await userEvent.click(screen.getByTestId("marketplace-download-yaml"));

    await waitFor(() => expect(names).toEqual(["Macro Frisch.yaml"]));
    expect(api.downloadMarketplacePreset).toHaveBeenCalledWith(ID);
    const text = await blobs[0]!.text();
    expect(text).toBe(
      serializeProfileYaml({
        name: DOWNLOAD_FIXTURE.name,
        adjustments: DOWNLOAD_FIXTURE.body.adjustments,
        masks: DOWNLOAD_FIXTURE.body.masks,
        geometry: DOWNLOAD_FIXTURE.body.geometry,
      }),
    );
    const parsed = parse(text) as Record<string, unknown>;
    expect(parsed.lumenProfile).toBe(1);
    expect(parsed.name).toBe("Macro Frisch");
    expect(parsed.adjustments).toEqual(DOWNLOAD_FIXTURE.body.adjustments);
    expect(parsed.masks).toEqual(DOWNLOAD_FIXTURE.body.masks);
    expect(parsed.geometry).toBeNull();
  });

  it("Download-Fehler zeigt die Meldung des Servers", async () => {
    const api = apiWithFixture();
    api.downloadMarketplacePreset.mockRejectedValue(
      new ApiError(404, "Marketplace-Preset nicht gefunden."),
    );
    await openDetail(api);
    await userEvent.click(screen.getByTestId("marketplace-download-yaml"));
    expect(await screen.findByTestId("marketplace-detail-feedback")).toHaveTextContent(
      "Marketplace-Preset nicht gefunden.",
    );
  });

  it("Melden nur angemeldet sichtbar", async () => {
    await openDetail(apiWithFixture(), { loggedIn: false });
    expect(screen.queryByTestId("marketplace-report-reason")).not.toBeInTheDocument();
    expect(screen.queryByTestId("marketplace-report-submit")).not.toBeInTheDocument();
    expect(screen.getByTestId("marketplace-anon-hint")).toBeInTheDocument();
  });

  it("Anmelde-Link fuehrt zur Login-Seite", async () => {
    await openDetail(apiWithFixture(), { loggedIn: false });
    await userEvent.click(screen.getByTestId("marketplace-login-to-report"));
    expect(await screen.findByTestId("login-page")).toBeInTheDocument();
  });

  it("Melden sendet den Grund an die API", async () => {
    const api = apiWithFixture();
    api.reportPreset.mockResolvedValue(undefined);
    await openDetail(api);
    await userEvent.type(screen.getByTestId("marketplace-report-reason"), "Spam");
    await userEvent.click(screen.getByTestId("marketplace-report-submit"));
    await waitFor(() => expect(api.reportPreset).toHaveBeenCalledWith(ID, "Spam"));
    expect(await screen.findByTestId("marketplace-detail-feedback")).toHaveTextContent(
      "Meldung gesendet",
    );
  });

  it("Melden-Fehler zeigt die Meldung des Servers", async () => {
    const api = apiWithFixture();
    api.reportPreset.mockRejectedValue(
      new ApiError(409, "Du hast dieses Preset bereits gemeldet."),
    );
    await openDetail(api);
    await userEvent.type(screen.getByTestId("marketplace-report-reason"), "Spam");
    await userEvent.click(screen.getByTestId("marketplace-report-submit"));
    expect(await screen.findByTestId("marketplace-detail-feedback")).toHaveTextContent(
      "Du hast dieses Preset bereits gemeldet.",
    );
  });
});

describe("presetYamlFile", () => {
  it("ersetzt Pfadzeichen im Dateinamen", () => {
    const f = presetYamlFile({ ...DOWNLOAD_FIXTURE, name: "a/b:c" });
    expect(f.fileName).toBe("a_b_c.yaml");
  });
});
