/**
 * Download-Seite (N9 Task 7): liest /downloads/releases.json. Fehlt die
 * Datei, ist sie leer oder ungueltig, zeigt die Seite einen Hinweis statt
 * einer erfundenen Version.
 */
import { render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { parseReleases } from "../src/download/releases";
import Download from "../src/pages/Download";

const SHA_LINUX = "a".repeat(64);
const SHA_WIN = "0123456789abcdef".repeat(4);

const VALID = {
  version: "0.1.0",
  date: "2026-12-18",
  files: [
    {
      platform: "linux",
      kind: "appimage",
      name: "Lumen-0.1.0-x86_64.AppImage",
      size: 84_213_760,
      sha256: SHA_LINUX,
    },
    {
      platform: "windows",
      kind: "nsis",
      name: "Lumen-0.1.0-setup.exe",
      size: 61_500_000,
      sha256: SHA_WIN,
    },
  ],
};

function mockFetch(response: Response | Error) {
  const fn = vi.fn(() =>
    response instanceof Error ? Promise.reject(response) : Promise.resolve(response),
  );
  vi.stubGlobal("fetch", fn);
  return fn;
}

function renderPage() {
  return render(<Download />, { wrapper: MemoryRouter });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("parseReleases", () => {
  it("liest das gueltige Format", () => {
    const r = parseReleases(VALID);
    expect(r?.version).toBe("0.1.0");
    expect(r?.files.map((f) => f.platform)).toEqual(["linux", "windows"]);
  });

  it.each([
    ["null", null],
    ["leeres Objekt", {}],
    ["ohne Dateien", { ...VALID, files: [] }],
    ["Version kein Semver", { ...VALID, version: "latest" }],
    ["Datum ungueltig", { ...VALID, date: "18.12.2026" }],
    ["Pruefsumme zu kurz", { ...VALID, files: [{ ...VALID.files[0], sha256: "abc" }] }],
    ["Groesse negativ", { ...VALID, files: [{ ...VALID.files[0], size: -1 }] }],
    ["Dateiname mit Pfad", { ...VALID, files: [{ ...VALID.files[0], name: "../etc/passwd" }] }],
    ["Dateiname ohne Version", { ...VALID, files: [{ ...VALID.files[0], name: "Lumen.AppImage" }] }],
    ["Version nur als Teilstring", { ...VALID, files: [{ ...VALID.files[0], name: "Lumen-10.1.0-x86_64.AppImage" }] }],
    ["Version mit Anhang", { ...VALID, files: [{ ...VALID.files[0], name: "Lumen-0.1.01-x86_64.AppImage" }] }],
  ])("lehnt ab: %s", (_label, input) => {
    expect(parseReleases(input)).toBeNull();
  });

  it("ignoriert unbekannte Plattformen, braucht aber eine bekannte", () => {
    const mac = { ...VALID.files[0], platform: "macos", name: "Lumen-0.1.0.dmg" };
    expect(parseReleases({ ...VALID, files: [...VALID.files, mac] })?.files).toHaveLength(2);
    expect(parseReleases({ ...VALID, files: [mac] })).toBeNull();
  });
});

describe("Download deb", () => {
  it("zeigt Hinweis und Installationsbefehl fuer das deb-Paket", async () => {
    const deb = {
      platform: "linux",
      kind: "deb",
      name: "lumen_0.1.0_amd64.deb",
      size: 70_000_000,
      sha256: "b".repeat(64),
    };
    mockFetch(
      new Response(JSON.stringify({ ...VALID, files: [VALID.files[0], deb, VALID.files[1]] }), {
        status: 200,
      }),
    );
    renderPage();
    const linux = await screen.findByTestId("download-platform-linux");
    expect(within(linux).getByText("Paket für Debian/Ubuntu (amd64).")).toBeTruthy();
    expect(within(linux).getByText("sudo apt install ./lumen_0.1.0_amd64.deb")).toBeTruthy();
    expect(within(linux).getByText(/Installieren mit:/)).toBeTruthy();
  });

  it("nennt den Update-Check als Fall mit Netz und als Opt-in", async () => {
    mockFetch(new Response(JSON.stringify(VALID), { status: 200 }));
    renderPage();
    await screen.findByTestId("download-version");
    const text = document.body.textContent ?? "";
    expect(text).toMatch(/Update-Check/);
    expect(text).toMatch(/\/downloads\/releases\.json/);
  });

  it("nennt im Kasten Updates die manuelle Suche im Hilfe-Menue", async () => {
    mockFetch(new Response(JSON.stringify(VALID), { status: 200 }));
    renderPage();
    await screen.findByTestId("download-version");
    const kasten = screen.getByRole("heading", { name: "Updates" }).parentElement;
    expect(kasten?.textContent).toMatch(/Hilfe › Nach Updates suchen …/);
  });
});

describe("Download-Seite", () => {
  it("ohne releases.json zeigt Noch keine Version verfuegbar. (404)", async () => {
    const fetchFn = mockFetch(new Response("not found", { status: 404 }));
    renderPage();
    expect(await screen.findByTestId("download-none")).toHaveTextContent(
      "Noch keine Version verfügbar.",
    );
    expect(fetchFn).toHaveBeenCalledWith("/downloads/releases.json", expect.anything());
    expect(screen.queryByTestId("download-platform-linux")).not.toBeInTheDocument();
  });

  it("ohne releases.json zeigt Noch keine Version verfuegbar. (leere Datei)", async () => {
    mockFetch(new Response("", { status: 200 }));
    renderPage();
    expect(await screen.findByTestId("download-none")).toHaveTextContent(
      "Noch keine Version verfügbar.",
    );
  });

  it("ungueltiges JSON zeigt Noch keine Version verfuegbar.", async () => {
    mockFetch(new Response("{ version: kaputt", { status: 200 }));
    renderPage();
    expect(await screen.findByTestId("download-none")).toHaveTextContent(
      "Noch keine Version verfügbar.",
    );
  });

  it("Netzfehler zeigt einen Hinweis ohne Version", async () => {
    mockFetch(new TypeError("Failed to fetch"));
    renderPage();
    expect(await screen.findByTestId("download-error")).toBeInTheDocument();
    expect(screen.queryByTestId("download-version")).not.toBeInTheDocument();
  });

  it("zeigt Version, Dateiname, Groesse, SHA-256 je Plattform", async () => {
    mockFetch(new Response(JSON.stringify(VALID), { status: 200 }));
    renderPage();
    expect(await screen.findByTestId("download-version")).toHaveTextContent("0.1.0");

    const linux = screen.getByTestId("download-platform-linux");
    const linuxLink = within(linux).getByTestId("download-file-linux");
    expect(linuxLink).toHaveAttribute("href", "/downloads/Lumen-0.1.0-x86_64.AppImage");
    expect(linuxLink).toHaveTextContent("Lumen-0.1.0-x86_64.AppImage");
    expect(within(linux).getByTestId("download-size-linux")).toHaveTextContent("84,2 MB");
    expect(within(linux).getByTestId("download-sha256-linux")).toHaveTextContent(SHA_LINUX);

    const win = screen.getByTestId("download-platform-windows");
    expect(within(win).getByTestId("download-file-windows")).toHaveAttribute(
      "href",
      "/downloads/Lumen-0.1.0-setup.exe",
    );
    expect(within(win).getByTestId("download-size-windows")).toHaveTextContent("61,5 MB");
    expect(within(win).getByTestId("download-sha256-windows")).toHaveTextContent(SHA_WIN);
  });

  it("Windows-Hinweis SmartScreen sichtbar", async () => {
    mockFetch(new Response(JSON.stringify(VALID), { status: 200 }));
    renderPage();
    const hint = await screen.findByTestId("download-smartscreen");
    expect(hint).toBeVisible();
    expect(hint).toHaveTextContent(/SmartScreen/);
    expect(hint).toHaveTextContent(/nicht signiert/);
  });

  it("Datei-Links sind vom Matomo-Link-Tracking ausgenommen", async () => {
    mockFetch(new Response(JSON.stringify(VALID), { status: 200 }));
    renderPage();
    expect(await screen.findByTestId("download-file-linux")).toHaveClass("matomo_ignore");
    expect(screen.getByTestId("download-file-windows")).toHaveClass("matomo_ignore");
  });

  it("zeigt alle Dateien einer Plattform", async () => {
    const portable = {
      ...VALID.files[1],
      kind: "zip",
      name: "Lumen-0.1.0-windows-x64.zip",
      sha256: "b".repeat(64),
    };
    mockFetch(
      new Response(JSON.stringify({ ...VALID, files: [...VALID.files, portable] }), { status: 200 }),
    );
    renderPage();
    const win = await screen.findByTestId("download-platform-windows");
    expect(within(win).getByTestId("download-file-windows")).toHaveTextContent("Lumen-0.1.0-setup.exe");
    expect(within(win).getByTestId("download-file-windows-1")).toHaveAttribute(
      "href",
      "/downloads/Lumen-0.1.0-windows-x64.zip",
    );
    expect(within(win).getByTestId("download-sha256-windows-1")).toHaveTextContent("b".repeat(64));
    expect(within(win).getByTestId("download-file-windows-1")).toHaveClass("matomo_ignore");
  });

  it("zeigt nur Plattformen, fuer die es eine Datei gibt", async () => {
    mockFetch(
      new Response(JSON.stringify({ ...VALID, files: [VALID.files[0]] }), { status: 200 }),
    );
    renderPage();
    expect(await screen.findByTestId("download-platform-linux")).toBeInTheDocument();
    expect(screen.queryByTestId("download-platform-windows")).not.toBeInTheDocument();
  });
});
