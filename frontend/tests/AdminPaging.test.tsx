import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi, type Mock } from "vitest";

import * as useApiModule from "../src/api/use-api";
import type { AdminFeedback, AdminUser, ApiClient } from "../src/api/client";
import Admin, { ADMIN_PAGE_SIZE, appendUnique } from "../src/pages/Admin";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

interface FakeApi {
  adminStats: Mock;
  adminListUsers: Mock;
  adminListFeedback: Mock;
  adminListReportedPresets: Mock;
}

function user(id: string): AdminUser {
  return {
    id,
    email: `${id}@example.com`,
    handle: null,
    isDisabled: false,
    presetCount: 0,
    publishedPresetCount: 0,
    imageCount: 0,
    feedbackCount: 0,
    createdAt: "2026-10-01T00:00:00Z",
  };
}

function feedback(id: string): AdminFeedback {
  return {
    id,
    userId: null,
    userEmail: null,
    kind: "idea",
    message: `Nachricht ${id}`,
    page: null,
    status: "new",
    adminNotes: null,
    createdAt: "2026-10-01T00:00:00Z",
    updatedAt: "2026-10-01T00:00:00Z",
  };
}

function makeFakeApi(): FakeApi {
  return {
    adminStats: vi.fn().mockResolvedValue({
      userCount: 2,
      userDisabledCount: 0,
      presetCount: 0,
      presetPublishedCount: 0,
      imageCount: 0,
      feedbackOpenCount: 0,
      reportOpenCount: 0,
    }),
    adminListUsers: vi.fn(),
    adminListFeedback: vi.fn(),
    adminListReportedPresets: vi.fn().mockResolvedValue([]),
  };
}

function render(api: FakeApi) {
  vi.spyOn(useApiModule, "useApi").mockReturnValue(api as unknown as ApiClient);
  return renderWithAuth(<Admin />, {
    auth: makeFakeAuth({ isAuthenticated: true, user: makeFakeUser() }),
    wrapper: (c) => <MemoryRouter>{c}</MemoryRouter>,
  });
}

describe("Admin Pagination", () => {
  it("Nutzer: erste Seite, dann weitere nachladen bis alle da sind", async () => {
    const api = makeFakeApi();
    api.adminListUsers
      .mockResolvedValueOnce({ items: [user("u-1")], total: 2 })
      .mockResolvedValueOnce({ items: [user("u-2")], total: 2 });
    render(api);
    await screen.findByTestId("admin-user-row-u-1");
    expect(api.adminListUsers).toHaveBeenCalledWith({ limit: ADMIN_PAGE_SIZE, offset: 0 });
    expect(screen.getByTestId("admin-users-count")).toHaveTextContent("1 von 2");

    await userEvent.click(screen.getByTestId("admin-users-more"));
    await screen.findByTestId("admin-user-row-u-2");
    expect(api.adminListUsers).toHaveBeenLastCalledWith({
      limit: ADMIN_PAGE_SIZE,
      offset: 1,
    });
    expect(screen.getByTestId("admin-user-row-u-1")).toBeInTheDocument();
    expect(screen.getByTestId("admin-users-count")).toHaveTextContent("2 von 2");
    expect(screen.queryByTestId("admin-users-more")).not.toBeInTheDocument();
  });

  it("Nutzer: ohne weitere Seite gibt es keinen Nachladen-Button", async () => {
    const api = makeFakeApi();
    api.adminListUsers.mockResolvedValue({ items: [user("u-1")], total: 1 });
    render(api);
    await screen.findByTestId("admin-user-row-u-1");
    expect(screen.queryByTestId("admin-users-more")).not.toBeInTheDocument();
  });

  it("Feedback: nachladen haengt an, Filterwechsel startet wieder bei Seite 1", async () => {
    const api = makeFakeApi();
    api.adminListUsers.mockResolvedValue({ items: [], total: 0 });
    api.adminListFeedback
      .mockResolvedValueOnce({ items: [feedback("f-1")], total: 2 })
      .mockResolvedValueOnce({ items: [feedback("f-2")], total: 2 })
      .mockResolvedValueOnce({ items: [feedback("f-3")], total: 1 });
    render(api);
    await userEvent.click(screen.getByTestId("admin-tab-feedback"));
    await screen.findByTestId("admin-feedback-item-f-1");
    expect(api.adminListFeedback).toHaveBeenCalledWith(undefined, {
      limit: ADMIN_PAGE_SIZE,
      offset: 0,
    });

    await userEvent.click(screen.getByTestId("admin-feedback-more"));
    await screen.findByTestId("admin-feedback-item-f-2");
    expect(api.adminListFeedback).toHaveBeenLastCalledWith(undefined, {
      limit: ADMIN_PAGE_SIZE,
      offset: 1,
    });

    await userEvent.click(screen.getByTestId("admin-feedback-filter-new"));
    await screen.findByTestId("admin-feedback-item-f-3");
    expect(api.adminListFeedback).toHaveBeenLastCalledWith("new", {
      limit: ADMIN_PAGE_SIZE,
      offset: 0,
    });
    await waitFor(() =>
      expect(screen.queryByTestId("admin-feedback-item-f-1")).not.toBeInTheDocument(),
    );
    expect(screen.queryByTestId("admin-feedback-more")).not.toBeInTheDocument();
  });

  it("Nutzer: doppelte Eintraege aus der naechsten Seite werden verworfen", async () => {
    const api = makeFakeApi();
    api.adminListUsers
      .mockResolvedValueOnce({ items: [user("u-1"), user("u-2")], total: 3 })
      // Zwischen den Seiten kam ein Nutzer dazu: u-2 rutscht auf Seite 2.
      .mockResolvedValueOnce({ items: [user("u-2"), user("u-3")], total: 3 });
    render(api);
    await screen.findByTestId("admin-user-row-u-1");
    await userEvent.click(screen.getByTestId("admin-users-more"));
    await screen.findByTestId("admin-user-row-u-3");
    expect(screen.getAllByTestId("admin-user-row-u-2")).toHaveLength(1);
    expect(screen.getByTestId("admin-users-count")).toHaveTextContent("3 von 3");
  });

  it("Feedback: veraltete Seite nach Filterwechsel wird ignoriert", async () => {
    const api = makeFakeApi();
    api.adminListUsers.mockResolvedValue({ items: [], total: 0 });
    let resolveStale: (v: { items: AdminFeedback[]; total: number }) => void = () => undefined;
    api.adminListFeedback
      .mockResolvedValueOnce({ items: [feedback("f-1")], total: 2 })
      .mockReturnValueOnce(
        new Promise((resolve) => {
          resolveStale = resolve;
        }),
      )
      .mockResolvedValueOnce({ items: [feedback("f-3")], total: 1 });
    render(api);
    await userEvent.click(screen.getByTestId("admin-tab-feedback"));
    await screen.findByTestId("admin-feedback-item-f-1");
    // Seite 2 des alten Filters laeuft noch ...
    await userEvent.click(screen.getByTestId("admin-feedback-more"));
    // ... waehrend der Filter wechselt.
    await userEvent.click(screen.getByTestId("admin-feedback-filter-new"));
    await screen.findByTestId("admin-feedback-item-f-3");
    await act(async () => {
      resolveStale({ items: [feedback("f-2")], total: 2 });
      await Promise.resolve();
    });
    expect(screen.queryByTestId("admin-feedback-item-f-2")).not.toBeInTheDocument();
    expect(screen.getByTestId("admin-feedback-count")).toHaveTextContent("1 von 1");
  });
});

describe("appendUnique", () => {
  it("haengt nur neue ids an und behaelt die Reihenfolge", () => {
    expect(
      appendUnique([{ id: "a" }, { id: "b" }], [{ id: "b" }, { id: "c" }]).map((x) => x.id),
    ).toEqual(["a", "b", "c"]);
  });
});
