import { readFileSync } from "node:fs";

import { test, expect } from "@playwright/test";

import { seedPublishedPreset, setHandle } from "./api-helper";
import { apiTokenFor, cleanupUser, loginAsNewUser } from "./auth-helper";

/**
 * E2E fuer den Marketplace (F1, N9). Setup:
 * - User A (Creator) bekommt per ROPC einen Backend-Token und
 *   veroeffentlicht ueber die API wie die Desktop-App (Multipart mit JPEG).
 * - Besucher ohne Konto bzw. User B pruefen Liste, Filter, Detail,
 *   YAML-Download und Melden.
 */
// Cookies leeren: KC-Sessions leaken sonst zwischen Tests.
test.beforeEach(async ({ context }) => {
  await context.clearCookies();
});

async function seed(creator: Awaited<ReturnType<typeof loginAsNewUser>>, name: string, genre: string) {
  const token = await apiTokenFor(creator);
  await setHandle(token, `creator-${Date.now()}`);
  return seedPublishedPreset(token, {
    name,
    description: "Smoke-Test-Preset fuer den Marketplace-E2E-Roundtrip.",
    genre,
    exposure: 0.7,
  });
}

test.describe("Marketplace", () => {
  test("Empty-State sichtbar wenn keine Presets veroeffentlicht", async ({
    page,
  }) => {
    const user = await loginAsNewUser(page);
    try {
      // Frischer Test-User, frische DB-Snapshot — niemand hat publiziert.
      // Hinweis: in der Test-DB koennen Presets aus parallelen Test-Files
      // sichtbar sein. Daher fragen wir nicht "0 Items", sondern den
      // Filter-Reset-Pfad: ein nicht existierendes Genre liefert leer.
      await page.goto("/marketplace");
      await expect(page.getByTestId("page-marketplace")).toBeVisible();

      // Nach einem strikten Genre-Klick + zufaelligem Suchbegriff sollte
      // der Empty-State auftauchen.
      await page.getByTestId("marketplace-search").fill(
        `nonexistent-${Date.now()}`,
      );
      await expect(page.getByTestId("marketplace-empty")).toBeVisible({
        timeout: 5_000,
      });

      // Reset-Button im Empty-State raeumt Filter weg.
      await page.getByTestId("marketplace-empty-reset").click();
      await expect(page.getByTestId("marketplace-search")).toHaveValue("");
    } finally {
      await cleanupUser(user);
    }
  });

  test("Browse ohne Konto → Detail → YAML-Download", async ({ page }) => {
    const creator = await loginAsNewUser(page);
    try {
      const name = `MP-Test ${Date.now()}`;
      const seeded = await seed(creator, name, "portrait");

      await page.getByRole("button", { name: "Logout" }).click();
      await page
        .getByTestId("auth-login-button")
        .waitFor({ state: "visible", timeout: 15_000 });

      await page.goto("/marketplace");
      const card = page.getByTestId(`marketplace-card-${seeded.presetId}`);
      await expect(card).toBeVisible({ timeout: 10_000 });
      await page.getByTestId("marketplace-genre-portrait").click();
      await expect(card).toBeVisible();

      await card.click();
      const modal = page.getByTestId("marketplace-detail-modal");
      await expect(modal).toBeVisible();
      await expect(modal).toContainText("Downloads");
      await expect(page.getByTestId("marketplace-apply")).toHaveCount(0);
      await expect(page.getByTestId("marketplace-report-reason")).toHaveCount(0);

      const download = page.waitForEvent("download");
      await page.getByTestId("marketplace-download-yaml").click();
      const file = await download;
      expect(file.suggestedFilename()).toBe(`${name}.yaml`);
      const path = await file.path();
      const text = readFileSync(path, "utf8");
      expect(text).toContain("lumenProfile: 1");
      expect(text).toContain("exposure: 0.7");
    } finally {
      await cleanupUser(creator);
    }
  });

  test("Report sendet Meldung und feedbackt", async ({ page }) => {
    const creator = await loginAsNewUser(page);
    let consumer: Awaited<ReturnType<typeof loginAsNewUser>> | null = null;
    try {
      const seeded = await seed(creator, `MP-Report ${Date.now()}`, "other");

      await page.getByRole("button", { name: "Logout" }).click();
      await page
        .getByTestId("auth-login-button")
        .waitFor({ state: "visible", timeout: 15_000 });
      consumer = await loginAsNewUser(page);

      await page.goto("/marketplace");
      await page.getByTestId(`marketplace-card-${seeded.presetId}`).click();
      await page.getByTestId("marketplace-detail-modal").getByText("Melden").click();
      await page.getByTestId("marketplace-report-reason").fill("Spam-Test im E2E-Lauf");
      await page.getByTestId("marketplace-report-submit").click();
      await expect(page.getByTestId("marketplace-detail-modal")).toContainText(
        /Meldung gesendet/i,
      );
    } finally {
      if (consumer) await cleanupUser(consumer);
      await cleanupUser(creator);
    }
  });

  test("Creator zieht Preset im Konto zurueck", async ({ page }) => {
    const creator = await loginAsNewUser(page);
    try {
      const seeded = await seed(creator, `MP-Withdraw ${Date.now()}`, "nature");
      await page.goto("/account");
      await page.getByTestId(`account-unpublish-${seeded.presetId}`).click();
      await page.getByTestId(`account-unpublish-confirm-${seeded.presetId}`).click();
      await expect(page.getByTestId(`account-published-${seeded.presetId}`)).toHaveCount(0);

      await page.goto("/marketplace");
      await expect(page.getByTestId("page-marketplace")).toBeVisible();
      await expect(page.getByTestId(`marketplace-card-${seeded.presetId}`)).toHaveCount(0);
    } finally {
      await cleanupUser(creator);
    }
  });
});
