import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeEach, describe, expect, it, vi, type Mock } from "vitest";

import * as useApiModule from "../src/api/use-api";
import {
  ApiError,
  type ApiClient,
  type Preset,
  type Profile,
} from "../src/api/client";
import { defaultAdjustments } from "../src/editor/adjustments";
import Account from "../src/pages/Account";
import * as clearCachesModule from "../src/auth/clearCaches";
import {
  getSingleKeyShortcutsEnabled,
  setSingleKeyShortcutsEnabled,
} from "../src/editor/shortcutPrefs";
import {
  REAUTH_MAX_AGE_MS,
  REAUTH_STORAGE_KEY,
  RESUME_DELETE_ACCOUNT,
  beginReauth,
  clearPendingReauth,
} from "../src/auth/reauth";
import { getOnboardingState, markOnboardingDismissed } from "../src/onboarding/state";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

interface FakeApi extends ApiClient {
  me: Mock;
  getProfile: Mock;
  updateProfile: Mock;
  listPublishedPresets: Mock;
  updatePreset: Mock;
  deleteMe: Mock;
  exportMe: Mock;
}

function makeFakeApi(): FakeApi {
  return {
    me: vi.fn().mockResolvedValue({
      id: "u-1",
      email: "manuel@example.com",
      createdAt: "x",
    }),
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
    getProfile: vi.fn().mockResolvedValue({
      id: "u-1",
      handle: null,
      bio: null,
    } satisfies Profile),
    updateProfile: vi.fn(),
    listPublishedPresets: vi.fn().mockResolvedValue([]),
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

function makePreset(overrides: Partial<Preset> = {}): Preset {
  return {
    id: "p-1",
    name: "Mein Public",
    adjustments: defaultAdjustments(),
    masks: [],
    geometry: null,
    visibility: "public",
    genre: "portrait",
    description: "x",
    previewImageId: "img-1",
    publishedAt: "2026-04-28T00:00:00Z",
    applyCount: 5,
    reportCount: 0,
    createdAt: "x",
    updatedAt: "x",
    ...overrides,
  };
}

function render(api: FakeApi) {
  vi.spyOn(useApiModule, "useApi").mockReturnValue(api);
  return renderWithAuth(<Account />, {
    auth: makeFakeAuth({ isAuthenticated: true, user: makeFakeUser() }),
    wrapper: (c) => <MemoryRouter>{c}</MemoryRouter>,
  });
}

/** Vormerkung wie vor dem Redirect anlegen, liefert die Nonce. */
function pendingNonce(sub: string): string {
  return (beginReauth(sub, "/account", RESUME_DELETE_ACCOUNT).state as { nonce: string })
    .nonce;
}

/** Account wie nach der Rueckkehr vom Callback rendern. */
function renderResumed(
  api: FakeApi,
  nonce: string,
  user: ReturnType<typeof makeFakeUser>,
  authOverrides: Parameters<typeof makeFakeAuth>[0] = {},
) {
  vi.spyOn(useApiModule, "useApi").mockReturnValue(api);
  return renderWithAuth(<Account />, {
    auth: makeFakeAuth({ isAuthenticated: true, user, ...authOverrides }),
    wrapper: (c) => (
      <MemoryRouter
        initialEntries={[
          { pathname: "/account", state: { resume: RESUME_DELETE_ACCOUNT, nonce } },
        ]}
      >
        {c}
      </MemoryRouter>
    ),
  });
}

describe("Account", () => {
  beforeEach(() => clearPendingReauth());

  it("Einwilligungstext nennt den eigenen Server statt Google", () => {
    render(makeFakeApi());
    const section = screen.getByTestId("account-smart-suggestion");
    expect(section).toHaveTextContent("vom Lumen-Server");
    expect(section).toHaveTextContent("keine Daten an Dritte übermittelt");
    expect(section).not.toHaveTextContent(/Google|TensorFlow-CDN|USA|Art\. 49/);
  });

  it("Toggle schaltet Einzeltasten-Kuerzel ab und wieder an", async () => {
    setSingleKeyShortcutsEnabled(true);
    render(makeFakeApi());
    const toggle = screen.getByRole("checkbox", {
      name: "Einzeltasten-Kürzel aktivieren",
    });
    expect(toggle).toBeChecked();
    await userEvent.click(toggle);
    expect(toggle).not.toBeChecked();
    expect(getSingleKeyShortcutsEnabled()).toBe(false);
    await userEvent.click(toggle);
    expect(getSingleKeyShortcutsEnabled()).toBe(true);
  });

  it("laedt me + Profil + published-presets beim Mount", async () => {
    const api = makeFakeApi();
    render(api);
    await waitFor(() => {
      expect(api.me).toHaveBeenCalled();
      expect(api.getProfile).toHaveBeenCalled();
      expect(api.listPublishedPresets).toHaveBeenCalled();
    });
    expect(screen.getByText("manuel@example.com")).toBeInTheDocument();
  });

  it("Profil-Felder werden mit Backend-Werten vorbefuellt", async () => {
    const api = makeFakeApi();
    api.getProfile.mockResolvedValue({
      id: "u-1",
      handle: "anna",
      bio: "Photographer",
    });
    render(api);
    const handle = await screen.findByTestId<HTMLInputElement>("account-handle");
    await waitFor(() => expect(handle.value).toBe("anna"));
    const bio = screen.getByTestId<HTMLTextAreaElement>("account-bio");
    expect(bio.value).toBe("Photographer");
  });

  it("Profil-Save sendet handle/bio (leer -> null)", async () => {
    const api = makeFakeApi();
    api.updateProfile.mockResolvedValue({
      id: "u-1",
      handle: "anna",
      bio: null,
    });
    render(api);
    const handle = await screen.findByTestId("account-handle");
    await userEvent.type(handle, "anna");
    await userEvent.click(screen.getByTestId("account-profile-save"));
    await waitFor(() =>
      expect(api.updateProfile).toHaveBeenCalledWith({
        handle: "anna",
        bio: null,
      }),
    );
    expect(
      await screen.findByTestId("account-profile-feedback"),
    ).toHaveTextContent("Gespeichert.");
  });

  it("Profil-Save 409 zeigt 'bereits vergeben'-Hinweis", async () => {
    const api = makeFakeApi();
    api.updateProfile.mockRejectedValue(new ApiError(409, "duplicate"));
    render(api);
    await userEvent.type(await screen.findByTestId("account-handle"), "anna");
    await userEvent.click(screen.getByTestId("account-profile-save"));
    expect(
      await screen.findByTestId("account-profile-feedback"),
    ).toHaveTextContent(/bereits vergeben/);
  });

  it("Ungueltiger Handle wird clientseitig abgefangen (aria-describedby)", async () => {
    const api = makeFakeApi();
    render(api);
    const handle = await screen.findByTestId("account-handle");
    await userEvent.type(handle, "Anna_X");
    await userEvent.tab();
    const err = await screen.findByTestId("account-handle-error");
    expect(err).toHaveTextContent(/3.{1,2}40/);
    expect(handle).toHaveAttribute("aria-describedby", "account-handle-error");
    expect(handle).toHaveAttribute("aria-invalid", "true");
    await userEvent.click(screen.getByTestId("account-profile-save"));
    expect(api.updateProfile).not.toHaveBeenCalled();
  });

  it("Profil-Save 422 zeigt Format-Hinweis", async () => {
    const api = makeFakeApi();
    api.updateProfile.mockRejectedValue(new ApiError(422, "invalid"));
    render(api);
    await userEvent.type(await screen.findByTestId("account-handle"), "anna");
    await userEvent.click(screen.getByTestId("account-profile-save"));
    expect(
      await screen.findByTestId("account-profile-feedback"),
    ).toHaveTextContent(/3.{1,2}40/);
  });

  it("Empty-State wenn keine Public-Presets", async () => {
    const api = makeFakeApi();
    render(api);
    expect(
      await screen.findByText(/keine Presets im Marketplace/),
    ).toBeInTheDocument();
  });

  it("Listet veroeffentlichte Presets mit applyCount", async () => {
    const api = makeFakeApi();
    api.listPublishedPresets.mockResolvedValue([
      makePreset({ id: "a", name: "Look A", applyCount: 12 }),
      makePreset({ id: "b", name: "Look B", applyCount: 0 }),
    ]);
    render(api);
    expect(await screen.findByText("Look A")).toBeInTheDocument();
    expect(screen.getByText("Look B")).toBeInTheDocument();
    expect(screen.getByText(/12 Anwendungen/)).toBeInTheDocument();
  });

  it("Zurueckziehen ruft updatePreset mit visibility=private", async () => {
    const api = makeFakeApi();
    const preset = makePreset({ id: "a", name: "Look A" });
    api.listPublishedPresets.mockResolvedValue([preset]);
    api.updatePreset.mockResolvedValue(preset);
    render(api);
    await userEvent.click(await screen.findByTestId("account-unpublish-a"));
    await waitFor(() =>
      expect(api.updatePreset).toHaveBeenCalledWith(
        "a",
        expect.objectContaining({ visibility: "private", name: "Look A" }),
      ),
    );
    // Eintrag verschwindet aus der Liste.
    await waitFor(() =>
      expect(screen.queryByTestId("account-published-a")).not.toBeInTheDocument(),
    );
  });

  it("Zurueckziehen behaelt Geometrie, Genre, Beschreibung und Vorschaubild", async () => {
    const api = makeFakeApi();
    const geometry = {
      crop: { x: 0.1, y: 0.1, w: 0.8, h: 0.8, aspect: "free" as const },
      straightenAngle: 0.1,
      lensCorrection: { distortion: 0.2, vignette: 0.1, tcaRed: 0, tcaBlue: 0 },
      lensProfileId: null,
      manualLensOverride: true,
    };
    const preset = makePreset({
      id: "a",
      name: "Look A",
      geometry: geometry as unknown as Preset["geometry"],
      genre: "landscape",
      description: "Weite Landschaften",
      previewImageId: "img-9",
    });
    api.listPublishedPresets.mockResolvedValue([preset]);
    api.updatePreset.mockResolvedValue(preset);
    render(api);
    await userEvent.click(await screen.findByTestId("account-unpublish-a"));
    await waitFor(() =>
      expect(api.updatePreset).toHaveBeenCalledWith("a", {
        name: "Look A",
        adjustments: preset.adjustments,
        masks: preset.masks,
        geometry: preset.geometry,
        genre: "landscape",
        description: "Weite Landschaften",
        previewImageId: "img-9",
        visibility: "private",
      }),
    );
  });

  it("Tour starten setzt das Onboarding zurueck und wechselt in den Editor", async () => {
    markOnboardingDismissed();
    const api = makeFakeApi();
    vi.spyOn(useApiModule, "useApi").mockReturnValue(api);
    renderWithAuth(
      <Routes>
        <Route path="/account" element={<Account />} />
        <Route path="/editor" element={<div data-testid="editor-probe">editor</div>} />
      </Routes>,
      {
        auth: makeFakeAuth({ isAuthenticated: true, user: makeFakeUser() }),
        wrapper: (c) => <MemoryRouter initialEntries={["/account"]}>{c}</MemoryRouter>,
      },
    );
    await userEvent.click(await screen.findByTestId("account-tour-restart"));
    expect(await screen.findByTestId("editor-probe")).toBeInTheDocument();
    expect(getOnboardingState()).toBe("none");
    expect(screen.queryByTestId("onboarding-modal")).not.toBeInTheDocument();
  });

  it("zeigt Genre-Label statt Slug bei veroeffentlichten Presets", async () => {
    const api = makeFakeApi();
    api.listPublishedPresets.mockResolvedValue([
      makePreset({ id: "a", genre: "landscape" }),
    ]);
    render(api);
    expect(await screen.findByText(/Landschaft/)).toBeInTheDocument();
  });

  it("Konto loeschen: Bestaetigung -> deleteMe -> signoutRedirect", async () => {
    const api = makeFakeApi();
    api.deleteMe.mockResolvedValue(undefined);
    vi.spyOn(clearCachesModule, "clearOfflineCaches").mockResolvedValue(undefined);
    const signoutRedirect = vi.fn().mockResolvedValue(undefined);
    const auth = makeFakeAuth({
      isAuthenticated: true,
      user: makeFakeUser(),
      signoutRedirect,
    });
    vi.spyOn(useApiModule, "useApi").mockReturnValue(api);
    renderWithAuth(<Account />, {
      auth,
      wrapper: (c) => <MemoryRouter>{c}</MemoryRouter>,
    });
    await userEvent.click(await screen.findByTestId("account-delete-trigger"));
    expect(api.deleteMe).not.toHaveBeenCalled();
    const confirm = screen.getByTestId("account-delete-confirm");
    // Fokus springt auf die Bestaetigung.
    expect(confirm).toHaveFocus();
    await userEvent.click(confirm);
    await waitFor(() => expect(api.deleteMe).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(signoutRedirect).toHaveBeenCalled());
  });

  it("Konto loeschen: reauth_required leitet zur erneuten Anmeldung weiter", async () => {
    const api = makeFakeApi();
    api.deleteMe.mockRejectedValue(
      new ApiError(401, "Bitte melde dich erneut an.", "reauth_required"),
    );
    const signinRedirect = vi.fn().mockResolvedValue(undefined);
    const signoutRedirect = vi.fn().mockResolvedValue(undefined);
    vi.spyOn(useApiModule, "useApi").mockReturnValue(api);
    renderWithAuth(<Account />, {
      auth: makeFakeAuth({
        isAuthenticated: true,
        user: makeFakeUser(),
        signinRedirect,
        signoutRedirect,
      }),
      wrapper: (c) => <MemoryRouter>{c}</MemoryRouter>,
    });
    await userEvent.click(await screen.findByTestId("account-delete-trigger"));
    await userEvent.click(screen.getByTestId("account-delete-confirm"));
    await waitFor(() =>
      expect(signinRedirect).toHaveBeenCalledWith({
        prompt: "login",
        max_age: 0,
        state: {
          returnTo: "/account",
          resume: "delete-account",
          nonce: expect.stringMatching(/^[0-9a-f]{32}$/) as unknown,
        },
      }),
    );
    expect(api.deleteMe).toHaveBeenCalledTimes(1);
    expect(signoutRedirect).not.toHaveBeenCalled();
    // Vormerkung haelt den erwarteten User fest.
    const stored = JSON.parse(window.sessionStorage.getItem(REAUTH_STORAGE_KEY) ?? "{}") as {
      sub?: string;
    };
    expect(stored.sub).toBe("test-sub");
  });

  it("nach der Re-Anmeldung wird erst nach erneuter Bestaetigung geloescht", async () => {
    const api = makeFakeApi();
    api.deleteMe.mockResolvedValue(undefined);
    vi.spyOn(clearCachesModule, "clearOfflineCaches").mockResolvedValue(undefined);
    const signoutRedirect = vi.fn().mockResolvedValue(undefined);
    const signinRedirect = vi.fn().mockResolvedValue(undefined);
    renderResumed(api, pendingNonce("test-sub"), makeFakeUser(), {
      signoutRedirect,
      signinRedirect,
    });
    expect(await screen.findByTestId("account-delete-notice")).toHaveTextContent(
      "Anmeldung bestätigt",
    );
    // Kein automatisches Loeschen.
    await screen.findByTestId("account-delete-confirm");
    expect(api.deleteMe).not.toHaveBeenCalled();
    // Vormerkung ist verbraucht.
    expect(window.sessionStorage.getItem(REAUTH_STORAGE_KEY)).toBeNull();

    await userEvent.click(screen.getByTestId("account-delete-confirm"));
    await waitFor(() => expect(api.deleteMe).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(signoutRedirect).toHaveBeenCalled());
    expect(signinRedirect).not.toHaveBeenCalled();
  });

  it("anderer User nach der Re-Anmeldung: keine Fortsetzung, kein Loeschen", async () => {
    const api = makeFakeApi();
    api.deleteMe.mockResolvedValue(undefined);
    const other = makeFakeUser({
      profile: {
        sub: "anderer-sub",
        email: "x@example.com",
      } as ReturnType<typeof makeFakeUser>["profile"],
    });
    renderResumed(api, pendingNonce("test-sub"), other);
    expect(await screen.findByTestId("account-error")).toHaveTextContent(
      "nicht bestätigt",
    );
    expect(screen.queryByTestId("account-delete-confirm")).not.toBeInTheDocument();
    expect(screen.getByTestId("account-delete-trigger")).toBeInTheDocument();
    expect(api.deleteMe).not.toHaveBeenCalled();
    expect(window.sessionStorage.getItem(REAUTH_STORAGE_KEY)).toBeNull();
  });

  it("Replay des Fortsetzungs-Hinweises loescht nichts", async () => {
    const api = makeFakeApi();
    api.deleteMe.mockResolvedValue(undefined);
    const nonce = pendingNonce("test-sub");
    // Erster Durchlauf verbraucht die Vormerkung.
    const first = renderResumed(api, nonce, makeFakeUser());
    await screen.findByTestId("account-delete-notice");
    first.unmount();
    // Gleicher Router-State noch einmal (Zurueck/Reload/abgefangener state).
    renderResumed(api, nonce, makeFakeUser());
    expect(await screen.findByTestId("account-error")).toHaveTextContent(
      "nicht bestätigt",
    );
    expect(screen.queryByTestId("account-delete-confirm")).not.toBeInTheDocument();
    expect(api.deleteMe).not.toHaveBeenCalled();
  });

  it("falsche Nonce oder abgelaufene Vormerkung: kein Loeschen", async () => {
    const api = makeFakeApi();
    pendingNonce("test-sub");
    const view = renderResumed(api, "gefaelschte-nonce", makeFakeUser());
    expect(await screen.findByTestId("account-error")).toHaveTextContent("nicht bestätigt");
    view.unmount();

    const old = beginReauth(
      "test-sub",
      "/account",
      RESUME_DELETE_ACCOUNT,
      Date.now() - REAUTH_MAX_AGE_MS - 1,
    );
    renderResumed(api, (old.state as { nonce: string }).nonce, makeFakeUser());
    expect(await screen.findByTestId("account-error")).toHaveTextContent("nicht bestätigt");
    expect(api.deleteMe).not.toHaveBeenCalled();
  });

  it("zweites reauth_required nach der Re-Anmeldung zeigt Fehler statt Schleife", async () => {
    const api = makeFakeApi();
    api.deleteMe.mockRejectedValue(
      new ApiError(401, "Bitte melde dich erneut an.", "reauth_required"),
    );
    const signinRedirect = vi.fn().mockResolvedValue(undefined);
    renderResumed(api, pendingNonce("test-sub"), makeFakeUser(), { signinRedirect });
    await userEvent.click(await screen.findByTestId("account-delete-confirm"));
    expect(await screen.findByTestId("account-error")).toHaveTextContent(
      "Erneute Anmeldung",
    );
    expect(signinRedirect).not.toHaveBeenCalled();
    expect(api.deleteMe).toHaveBeenCalledTimes(1);
  });

  it("reauth_required mit veralteter Anmeldung startet erneut die Re-Anmeldung", async () => {
    const api = makeFakeApi();
    api.deleteMe.mockRejectedValue(
      new ApiError(401, "Bitte melde dich erneut an.", "reauth_required"),
    );
    const signinRedirect = vi.fn().mockResolvedValue(undefined);
    // Re-Anmeldung liegt laenger als die Backend-Grenze (300 s) zurueck.
    const stale = makeFakeUser({
      profile: {
        sub: "test-sub",
        email: "test@example.com",
        auth_time: Math.floor(Date.now() / 1000) - 400,
      } as ReturnType<typeof makeFakeUser>["profile"],
    });
    renderResumed(api, pendingNonce("test-sub"), stale, { signinRedirect });
    await userEvent.click(await screen.findByTestId("account-delete-confirm"));
    await waitFor(() =>
      expect(signinRedirect).toHaveBeenCalledWith(
        expect.objectContaining({ prompt: "login", max_age: 0 }),
      ),
    );
    expect(screen.queryByText(/Erneute Anmeldung hat nicht gereicht/)).not.toBeInTheDocument();
  });

  it("reauth_required trotz frischer Anmeldung bleibt beim Fehler", async () => {
    const api = makeFakeApi();
    api.deleteMe.mockRejectedValue(
      new ApiError(401, "Bitte melde dich erneut an.", "reauth_required"),
    );
    const signinRedirect = vi.fn().mockResolvedValue(undefined);
    const fresh = makeFakeUser({
      profile: {
        sub: "test-sub",
        email: "test@example.com",
        auth_time: Math.floor(Date.now() / 1000) - 10,
      } as ReturnType<typeof makeFakeUser>["profile"],
    });
    renderResumed(api, pendingNonce("test-sub"), fresh, { signinRedirect });
    await userEvent.click(await screen.findByTestId("account-delete-confirm"));
    expect(await screen.findByTestId("account-error")).toHaveTextContent(
      "Erneute Anmeldung",
    );
    expect(signinRedirect).not.toHaveBeenCalled();
  });

  it("ohne Fortsetzungs-Hinweis wird beim Laden nichts geloescht", async () => {
    const api = makeFakeApi();
    render(api);
    await screen.findByTestId("account-delete-trigger");
    expect(api.deleteMe).not.toHaveBeenCalled();
  });

  it("Abbrechen der Loesch-Bestaetigung gibt den Fokus an den Ausloeser zurueck", async () => {
    const api = makeFakeApi();
    render(api);
    await userEvent.click(await screen.findByTestId("account-delete-trigger"));
    await userEvent.click(screen.getByTestId("account-delete-cancel"));
    await waitFor(() =>
      expect(screen.getByTestId("account-delete-trigger")).toHaveFocus(),
    );
    expect(api.deleteMe).not.toHaveBeenCalled();
  });

  it("Export laedt JSON als Datei herunter", async () => {
    const api = makeFakeApi();
    api.exportMe.mockResolvedValue({ id: "u-1", presets: [], images: [] });
    const createUrl = vi.fn().mockReturnValue("blob:export");
    const revokeUrl = vi.fn();
    // Property-Deskriptoren sichern statt Methoden-Referenzen (unbound-method).
    const origCreate = Object.getOwnPropertyDescriptor(URL, "createObjectURL");
    const origRevoke = Object.getOwnPropertyDescriptor(URL, "revokeObjectURL");
    Object.defineProperty(URL, "createObjectURL", { value: createUrl, configurable: true, writable: true });
    Object.defineProperty(URL, "revokeObjectURL", { value: revokeUrl, configurable: true, writable: true });
    const clickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, "click")
      .mockImplementation(() => undefined);
    render(api);
    await userEvent.click(await screen.findByTestId("account-export"));
    await waitFor(() => expect(api.exportMe).toHaveBeenCalled());
    await waitFor(() => expect(clickSpy).toHaveBeenCalled());
    expect(createUrl).toHaveBeenCalled();
    expect(revokeUrl).toHaveBeenCalledWith("blob:export");
    clickSpy.mockRestore();
    if (origCreate) Object.defineProperty(URL, "createObjectURL", origCreate);
    else Reflect.deleteProperty(URL, "createObjectURL");
    if (origRevoke) Object.defineProperty(URL, "revokeObjectURL", origRevoke);
    else Reflect.deleteProperty(URL, "revokeObjectURL");
  });
});
