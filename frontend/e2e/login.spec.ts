import { test, expect } from "@playwright/test";

import { cleanupUser, loginAsNewUser } from "./auth-helper";

// Cookies leeren: KC-Session leakt sonst zwischen Tests.
test.beforeEach(async ({ context }) => {
  await context.clearCookies();
});

test.describe("Login-Flow gegen Keycloak", () => {
  test("ohne Login: /account redirected auf /login", async ({ page }) => {
    await page.goto("/account");
    await expect(page.getByTestId("page-login")).toBeVisible();
  });

  test("alter Editor-Link landet im Marketplace", async ({ page }) => {
    await page.goto("/editor?image=abc");
    await expect(page).toHaveURL(/\/marketplace$/);
    await expect(page.getByTestId("page-marketplace")).toBeVisible();
  });

  test("Login-Roundtrip: Klick → Keycloak → zurueck im Frontend", async ({ page }) => {
    const user = await loginAsNewUser(page);
    try {
      // Email steht im Header
      await expect(page.getByTestId("auth-email")).toHaveText(user.username);

      // Geschuetzte Routen jetzt erreichbar
      await page.goto("/account");
      await expect(page.getByTestId("page-account")).toBeVisible();
    } finally {
      await cleanupUser(user);
    }
  });

  test("Logout fuehrt zurueck auf Landing", async ({ page }) => {
    const user = await loginAsNewUser(page);
    try {
      await page.getByRole("button", { name: "Logout" }).click();
      // Nach Logout-Redirect landet man wieder auf der App
      await expect(page.getByTestId("auth-login-button")).toBeVisible({ timeout: 15_000 });
    } finally {
      await cleanupUser(user);
    }
  });
});
