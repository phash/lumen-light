import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";

import Login from "../src/pages/Login";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

function Probe() {
  const location = useLocation();
  return (
    <div data-testid="probe">
      {location.pathname}
      {location.search}
    </div>
  );
}

function renderLogin(auth: ReturnType<typeof makeFakeAuth>, from?: object) {
  return renderWithAuth(
    <MemoryRouter initialEntries={[{ pathname: "/login", state: from ? { from } : null }]}>
      <Routes>
        <Route path="/login" element={<Login />} />
        <Route path="*" element={<Probe />} />
      </Routes>
    </MemoryRouter>,
    { auth },
  );
}

describe("Login", () => {
  it("signinRedirect bekommt den Ruecksprung inklusive Suchparameter", async () => {
    const signinRedirect = vi.fn();
    const auth = makeFakeAuth({ signinRedirect });
    renderLogin(auth, { pathname: "/library", search: "?minRating=4", hash: "" });
    await userEvent.click(screen.getByRole("button", { name: /Mit Keycloak anmelden/ }));
    expect(signinRedirect).toHaveBeenCalledWith({
      state: { returnTo: "/library?minRating=4" },
    });
  });

  it("ohne Herkunft gibt es keinen Ruecksprung im state", async () => {
    const signinRedirect = vi.fn();
    const auth = makeFakeAuth({ signinRedirect });
    renderLogin(auth);
    await userEvent.click(screen.getByRole("button", { name: /Mit Keycloak anmelden/ }));
    expect(signinRedirect).toHaveBeenCalledWith(undefined);
  });

  it("externer Ruecksprung wird nicht mitgegeben", async () => {
    const signinRedirect = vi.fn();
    const auth = makeFakeAuth({ signinRedirect });
    renderLogin(auth, { pathname: "//evil.example", search: "" });
    await userEvent.click(screen.getByRole("button", { name: /Mit Keycloak anmelden/ }));
    expect(signinRedirect).toHaveBeenCalledWith(undefined);
  });

  it("bereits angemeldet: weiter zum Ziel inklusive Suchparameter", async () => {
    const auth = makeFakeAuth({ isAuthenticated: true, user: makeFakeUser() });
    renderLogin(auth, { pathname: "/editor", search: "?image=abc" });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/editor?image=abc");
  });
});
