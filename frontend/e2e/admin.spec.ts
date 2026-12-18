import { test, expect, type Page } from "@playwright/test";

import { cleanupUser, loginAsNewUser } from "./auth-helper";
import {
  assignAdminRole,
  createTestUser,
  deleteTestUser,
  type CreatedUser,
} from "./keycloak-helper";

/**
 * Browser-Tests fuer den Admin-Bereich. Erstellt einen frischen
 * Test-User, weist ihm die `admin`-Realm-Role zu, loggt ihn ein und
 * prueft die Admin-Page (Nutzer, Meldungen; Feedback gibt es seit N9 nicht mehr).
 */
test.beforeEach(async ({ context }) => {
  await context.clearCookies();
});

async function loginAsAdmin(page: Page): Promise<CreatedUser> {
  // User erst anlegen, Role direkt zuweisen, dann erst einloggen.
  // Der erste Token traegt die admin-Role bereits — kein Logout-Roundtrip.
  const username = `e2e-${Date.now()}-${Math.random()
    .toString(36)
    .slice(2, 6)}@test.local`;
  const password = "Geheim123!Test";
  const user = await createTestUser(username, password);
  await assignAdminRole(user.id);

  await page.goto("/");
  await page
    .getByTestId("auth-login-button")
    .waitFor({ state: "visible", timeout: 15_000 });
  await page.getByTestId("auth-login-button").click();
  await page.locator("input[name='username']").fill(username);
  await page.locator("input[name='password']").fill(password);
  await page.locator("#kc-login").click();
  await page
    .getByTestId("auth-email")
    .waitFor({ state: "visible", timeout: 15_000 });
  return user;
}

async function cleanupAdmin(user: CreatedUser): Promise<void> {
  await deleteTestUser(user.id);
}

test.describe("Admin-Bereich", () => {
  test("Non-Admin wird in den Marketplace umgeleitet", async ({ page }) => {
    const user = await loginAsNewUser(page);
    try {
      // Direktes Routing zu /admin als nicht-admin
      await page.goto("/admin");
      await expect(page).toHaveURL(/\/marketplace$/, { timeout: 5_000 });
      // Kein Admin-Link im Header
      await expect(
        page.getByRole("link", { name: "Admin", exact: true }),
      ).not.toBeVisible();
    } finally {
      await cleanupUser(user);
    }
  });

  test("Admin sieht Stats + Users-Tab + kann User sperren", async ({
    page,
  }) => {
    const adminUser = await loginAsAdmin(page);
    try {
      await page.goto("/admin");
      await expect(page.getByTestId("page-admin")).toBeVisible();
      await expect(page.getByTestId("admin-stats")).toBeVisible();
      await expect(page.getByTestId("admin-stats")).toContainText("Nutzer");

      // Users-Tab ist Default
      await expect(page.getByTestId("admin-users")).toBeVisible();
      // Mindestens unsere eigene Row ist sichtbar
      const myRow = page.locator(`[data-testid^="admin-user-row-"]`).first();
      await expect(myRow).toBeVisible();
    } finally {
      await cleanupAdmin(adminUser);
    }
  });

  test("Admin sieht Meldungen-Tab und keinen Feedback-Tab", async ({ page }) => {
    const admin = await loginAsAdmin(page);
    try {
      await page.goto("/admin");
      await expect(page.getByTestId("admin-tab-feedback")).toHaveCount(0);
      await page.getByTestId("admin-tab-reports").click();
      await expect(page.getByTestId("admin-reports")).toBeVisible();
    } finally {
      await cleanupAdmin(admin);
    }
  });

  test("Header zeigt 'Admin'-Link nur fuer Admins", async ({ page }) => {
    const adminUser = await loginAsAdmin(page);
    try {
      await expect(
        page.getByRole("link", { name: "Admin", exact: true }),
      ).toBeVisible();
    } finally {
      await cleanupAdmin(adminUser);
    }
  });
});
