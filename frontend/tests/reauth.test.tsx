import { screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { describe, expect, it } from "vitest";

import Callback from "../src/auth/Callback";
import {
  RESUME_DELETE_ACCOUNT,
  readReauthState,
  reauthSigninArgs,
} from "../src/auth/reauth";
import { makeFakeAuth, makeFakeUser, renderWithAuth } from "./test-utils";

describe("reauth", () => {
  it("reauthSigninArgs erzwingt eine frische Anmeldung und merkt das Ziel", () => {
    expect(reauthSigninArgs("/account", RESUME_DELETE_ACCOUNT)).toEqual({
      prompt: "login",
      max_age: 0,
      state: { returnTo: "/account", resume: RESUME_DELETE_ACCOUNT },
    });
  });

  it("readReauthState akzeptiert nur interne Pfade", () => {
    expect(readReauthState({ returnTo: "/account", resume: "delete-account" })).toEqual({
      returnTo: "/account",
      resume: "delete-account",
    });
    expect(readReauthState({ returnTo: "//evil.example", resume: "x" })).toBeNull();
    expect(readReauthState({ returnTo: "https://evil.example", resume: "x" })).toBeNull();
    expect(readReauthState({ returnTo: "/account" })).toBeNull();
    expect(readReauthState("kaputt")).toBeNull();
    expect(readReauthState(undefined)).toBeNull();
  });
});

function LocationProbe() {
  const location = useLocation();
  const state = location.state as { resume?: string } | null;
  return (
    <div data-testid="probe">
      {location.pathname}|{state?.resume ?? "-"}
    </div>
  );
}

function renderCallback(userState: unknown) {
  return renderWithAuth(
    <MemoryRouter initialEntries={["/callback"]}>
      <Routes>
        <Route path="/callback" element={<Callback />} />
        <Route path="*" element={<LocationProbe />} />
      </Routes>
    </MemoryRouter>,
    {
      auth: makeFakeAuth({
        isAuthenticated: true,
        user: makeFakeUser({ state: userState }),
      }),
    },
  );
}

describe("Callback nach Re-Auth", () => {
  it("kehrt mit Fortsetzungs-Hinweis zum gemerkten Ziel zurueck", async () => {
    renderCallback({ returnTo: "/account", resume: RESUME_DELETE_ACCOUNT });
    expect(await screen.findByTestId("probe")).toHaveTextContent(
      "/account|delete-account",
    );
  });

  it("ohne gemerktes Ziel geht es wie bisher in den Editor", async () => {
    renderCallback(undefined);
    expect(await screen.findByTestId("probe")).toHaveTextContent("/editor|-");
  });

  it("externes Ziel wird ignoriert", async () => {
    renderCallback({ returnTo: "//evil.example", resume: RESUME_DELETE_ACCOUNT });
    expect(await screen.findByTestId("probe")).toHaveTextContent("/editor|-");
  });
});
