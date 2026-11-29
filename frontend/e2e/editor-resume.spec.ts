import { expect, test, type Page, type Request } from "@playwright/test";

import { uploadTinyImage } from "./api-helper";
import { apiTokenFor, cleanupUser, loginAsNewUser } from "./auth-helper";
import type { CreatedUser } from "./keycloak-helper";

/**
 * C1 Ende-zu-Ende gegen das echte Backend (Review 2026-11, test-gaps-4):
 * Autosave, Wiederaufnahme nach Reload, Konflikt zwischen zwei Geraeten,
 * keepalive-Flush beim Verlassen. Prueft den Revisions-Vertrag
 * (`?revision=`, Antwort `{revision}`, 409) ueber den echten Proxy-Pfad.
 */

const API_BASE = process.env.LUMEN_API_BASE ?? "http://localhost:8000/api/v1";

test.beforeEach(async ({ page, context }) => {
  await context.clearCookies();
  await page.addInitScript(() => {
    window.localStorage.setItem(
      "lumen.onboarding.v1",
      JSON.stringify({ status: "dismissed" }),
    );
  });
});

function isEditPut(req: Request): boolean {
  return req.method() === "PUT" && /\/images\/[^/]+\/edit\?/.test(req.url());
}

/** Zaehlt die Edit-PUTs einer Seite. */
function trackEditPuts(page: Page): Request[] {
  const puts: Request[] = [];
  page.on("request", (req) => {
    if (isEditPut(req)) puts.push(req);
  });
  return puts;
}

/** Bestehenden Test-User in einer weiteren Seite (zweites Geraet) anmelden. */
async function loginExisting(page: Page, user: CreatedUser): Promise<void> {
  await page.addInitScript(() => {
    window.localStorage.setItem(
      "lumen.onboarding.v1",
      JSON.stringify({ status: "dismissed" }),
    );
  });
  await page.goto("/");
  await page.getByTestId("auth-login-button").waitFor({ state: "visible", timeout: 15_000 });
  await page.getByTestId("auth-login-button").click();
  await page.locator("input[name='username']").fill(user.username);
  await page.locator("input[name='password']").fill(user.password);
  await page.locator("#kc-login").click();
  await page.getByTestId("auth-email").waitFor({ state: "visible", timeout: 15_000 });
}

async function openInEditor(page: Page, imageId: string): Promise<void> {
  await page.goto(`/editor?image=${imageId}`);
  await expect(page.getByTestId("editor-bypass")).toBeVisible({ timeout: 15_000 });
}

/** Belichtung per Tastatur um `steps` x 0.01 erhoehen. */
async function nudgeExposure(page: Page, steps: number): Promise<void> {
  const slider = page.getByTestId("slider-exposure").getByRole("slider");
  await slider.focus();
  for (let i = 0; i < steps; i++) await slider.press("ArrowRight");
}

async function waitForSavedPut(page: Page): Promise<void> {
  const res = await page.waitForResponse((r) => isEditPut(r.request()), { timeout: 10_000 });
  expect(res.status()).toBe(200);
}

async function storedExposure(token: string, imageId: string): Promise<number | null> {
  const res = await fetch(`${API_BASE}/images/${imageId}/edit`, {
    headers: { Authorization: `Bearer ${token}` },
  });
  if (res.status === 404) return null;
  const body = (await res.json()) as { adjustments: { exposure: number } };
  return body.adjustments.exposure;
}

test.describe("Editor Wiederaufnahme (C1)", () => {
  test("Oeffnen speichert nichts, Aenderungen ueberleben den Reload", async ({ page }) => {
    const user = await loginAsNewUser(page);
    try {
      const token = await apiTokenFor(user);
      const { id } = await uploadTinyImage(token, "resume.jpg");
      const puts = trackEditPuts(page);

      await openInEditor(page, id);
      // Nur Oeffnen: auch nach dem Debounce kein PUT.
      await page.waitForTimeout(2500);
      expect(puts).toHaveLength(0);

      await nudgeExposure(page, 5);
      await waitForSavedPut(page);
      await page.getByTestId("editor-radial-mask-toggle").click();
      await waitForSavedPut(page);

      await page.reload();
      await expect(page.getByTestId("editor-bypass")).toBeVisible({ timeout: 15_000 });
      await expect(page.getByTestId("slider-exposure-value")).toHaveText(/\+0\.05/);
      await expect(page.getByTestId("mask-list")).toContainText("Masken (1)");
    } finally {
      await cleanupUser(user);
    }
  });

  test("Konflikt zwischen zwei Geraeten laedt den neueren Stand", async ({ page, browser }) => {
    const user = await loginAsNewUser(page);
    const deviceB = await browser.newContext();
    try {
      const token = await apiTokenFor(user);
      const { id } = await uploadTinyImage(token, "konflikt.jpg");
      const pageB = await deviceB.newPage();
      await loginExisting(pageB, user);

      await openInEditor(page, id);
      await openInEditor(pageB, id);

      // Geraet B speichert zuerst.
      await nudgeExposure(pageB, 7);
      await waitForSavedPut(pageB);

      // Geraet A aendert auf alter Revision -> 409, Hinweis, B-Stand geladen.
      await nudgeExposure(page, 3);
      const res = await page.waitForResponse((r) => isEditPut(r.request()), {
        timeout: 10_000,
      });
      expect(res.status()).toBe(409);
      await expect(page.getByTestId("autosave-status")).toContainText(
        "an anderer Stelle geändert",
      );
      await expect(page.getByTestId("slider-exposure-value")).toHaveText(/\+0\.07/);
      expect(await storedExposure(token, id)).toBeCloseTo(0.07);
    } finally {
      await deviceB.close();
      await cleanupUser(user);
    }
  });

  test("Verlassen vor dem Debounce sichert den Stand per keepalive", async ({ page }) => {
    const user = await loginAsNewUser(page);
    try {
      const token = await apiTokenFor(user);
      const { id } = await uploadTinyImage(token, "keepalive.jpg");

      await openInEditor(page, id);
      await nudgeExposure(page, 4);
      // Sofort weg (vor AUTOSAVE_DEBOUNCE_MS) -> pagehide-Flush.
      await page.goto("/library");
      await expect.poll(() => storedExposure(token, id), { timeout: 10_000 }).toBeCloseTo(0.04);

      await openInEditor(page, id);
      await expect(page.getByTestId("slider-exposure-value")).toHaveText(/\+0\.04/);
    } finally {
      await cleanupUser(user);
    }
  });
});
