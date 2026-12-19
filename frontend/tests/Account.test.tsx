import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";

import * as useApiModule from "../src/api/use-api";
import { ApiError, type Profile } from "../src/api/client";
import Account from "../src/pages/Account";
import * as clearCachesModule from "../src/auth/clearCaches";
import {
  REAUTH_MAX_AGE_MS,
  REAUTH_STORAGE_KEY,
  RESUME_DELETE_ACCOUNT,
  beginReauth,
  clearPendingReauth,
} from "../src/auth/reauth";
import { makeFakeApi as makeBaseApi, makePublished, type FakeApi } from "./fake-api";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

function makeFakeApi(): FakeApi {
  return makeBaseApi({
    me: vi.fn().mockResolvedValue({
      id: "u-1",
      email: "manuel@example.com",
      createdAt: "x",
    }),
    getProfile: vi.fn().mockResolvedValue({
      id: "u-1",
      handle: null,
      bio: null,
    } satisfies Profile),
    getPublishedPresets: vi.fn().mockResolvedValue([]),
  });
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

  it("laedt me + Profil + published-presets beim Mount", async () => {
    const api = makeFakeApi();
    render(api);
    await waitFor(() => {
      expect(api.me).toHaveBeenCalled();
      expect(api.getProfile).toHaveBeenCalled();
      expect(api.getPublishedPresets).toHaveBeenCalled();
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

  it("Profil-Save 422 invalid_handle zeigt Format-Hinweis", async () => {
    const api = makeFakeApi();
    api.updateProfile.mockRejectedValue(
      new ApiError(422, "Der Name im Marketplace braucht 3–40 Zeichen", "invalid_handle"),
    );
    render(api);
    await userEvent.type(await screen.findByTestId("account-handle"), "anna");
    await userEvent.click(screen.getByTestId("account-profile-save"));
    expect(
      await screen.findByTestId("account-profile-feedback"),
    ).toHaveTextContent(/3.{1,2}40/);
  });

  it("Profil-Save 422 invalid_bio zeigt Server-Text", async () => {
    const api = makeFakeApi();
    api.updateProfile.mockRejectedValue(
      new ApiError(422, "Die Bio darf höchstens 280 Zeichen lang sein.", "invalid_bio"),
    );
    render(api);
    await userEvent.type(await screen.findByTestId("account-handle"), "anna");
    await userEvent.click(screen.getByTestId("account-profile-save"));
    expect(
      await screen.findByTestId("account-profile-feedback"),
    ).toHaveTextContent("Die Bio darf höchstens 280 Zeichen lang sein.");
  });

  it("Empty-State wenn keine Public-Presets", async () => {
    const api = makeFakeApi();
    render(api);
    expect(
      await screen.findByText(/keine Presets im Marketplace/),
    ).toBeInTheDocument();
  });

  it("Listet veroeffentlichte Presets mit Downloads und Status", async () => {
    const api = makeFakeApi();
    api.getPublishedPresets.mockResolvedValue([
      makePublished({ id: "a", name: "Look A", downloadCount: 12 }),
      makePublished({ id: "b", name: "Look B", status: "hidden" }),
    ]);
    render(api);
    expect(await screen.findByText("Look A")).toBeInTheDocument();
    expect(screen.getByText("Look B")).toBeInTheDocument();
    expect(screen.getByTestId("account-published-a")).toHaveTextContent("12 Downloads");
    expect(screen.getByTestId("account-published-b")).toHaveTextContent("versteckt");
  });

  it("Zurueckziehen entfernt Preset aus Liste", async () => {
    const api = makeFakeApi();
    api.getPublishedPresets.mockResolvedValue([
      makePublished({ id: "a", name: "Look A" }),
      makePublished({ id: "b", name: "Look B" }),
    ]);
    api.withdrawPreset.mockResolvedValue(undefined);
    render(api);
    await userEvent.click(await screen.findByTestId("account-unpublish-a"));
    // Endgueltig: erst nach Bestaetigung.
    expect(api.withdrawPreset).not.toHaveBeenCalled();
    await userEvent.click(screen.getByTestId("account-unpublish-confirm-a"));
    await waitFor(() => expect(api.withdrawPreset).toHaveBeenCalledWith("a"));
    await waitFor(() =>
      expect(screen.queryByTestId("account-published-a")).not.toBeInTheDocument(),
    );
    expect(screen.getByTestId("account-published-b")).toBeInTheDocument();
  });

  it("Zurueckziehen abbrechen laesst das Preset stehen", async () => {
    const api = makeFakeApi();
    api.getPublishedPresets.mockResolvedValue([makePublished({ id: "a" })]);
    render(api);
    await userEvent.click(await screen.findByTestId("account-unpublish-a"));
    await userEvent.click(screen.getByTestId("account-unpublish-cancel-a"));
    expect(api.withdrawPreset).not.toHaveBeenCalled();
    expect(screen.getByTestId("account-published-a")).toBeInTheDocument();
  });

  it("Zurueckziehen-Fehler zeigt die Meldung des Servers", async () => {
    const api = makeFakeApi();
    api.getPublishedPresets.mockResolvedValue([makePublished({ id: "a", name: "Look A" })]);
    api.withdrawPreset.mockRejectedValue(
      new ApiError(429, "Zu viele Anfragen. Bitte versuche es später erneut.", "rate_limited"),
    );
    render(api);
    await userEvent.click(await screen.findByTestId("account-unpublish-a"));
    await userEvent.click(screen.getByTestId("account-unpublish-confirm-a"));
    expect(await screen.findByTestId("account-published-feedback")).toHaveTextContent(
      "Look A: Zu viele Anfragen. Bitte versuche es später erneut.",
    );
    expect(screen.getByTestId("account-published-a")).toBeInTheDocument();
  });

  it("zeigt Genre-Label statt Slug bei veroeffentlichten Presets", async () => {
    const api = makeFakeApi();
    api.getPublishedPresets.mockResolvedValue([makePublished({ id: "a", genre: "landscape" })]);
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
