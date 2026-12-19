import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi, type Mock } from "vitest";

import * as useApiModule from "../src/api/use-api";
import type { AdminUser, ApiClient } from "../src/api/client";
import Admin, { ADMIN_PAGE_SIZE, appendUnique } from "../src/pages/Admin";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

interface FakeApi {
  adminStats: Mock;
  adminListUsers: Mock;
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
    createdAt: "2026-10-01T00:00:00Z",
  };
}

function makeFakeApi(): FakeApi {
  return {
    adminStats: vi.fn().mockResolvedValue({
      userCount: 2,
      userDisabledCount: 0,
      presetCount: 0,
      presetPublishedCount: 0,
      presetsByStatus: { public: 0, hidden: 0, withdrawn: 0 },
      downloadsTotal: 0,
      downloadsToday: 0,
      reportOpenCount: 0,
    }),
    adminListUsers: vi.fn(),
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

});

describe("appendUnique", () => {
  it("haengt nur neue ids an und behaelt die Reihenfolge", () => {
    expect(
      appendUnique([{ id: "a" }, { id: "b" }], [{ id: "b" }, { id: "c" }]).map((x) => x.id),
    ).toEqual(["a", "b", "c"]);
  });
});
